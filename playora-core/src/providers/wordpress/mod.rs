//! WordPress download-index providers (MoviesDrive / HDHub4U /
//! UHDMovies): one engine, per-site spec. Search via WP REST
//! (`/wp-json/wp/v2/search`, verified live on MoviesDrive
//! 2026-12-30) with HTML search fallback; details/releases parsed
//! from the post page download headings; mirrors resolved through
//! the shared HubCloud/HubDrive/GreenMotors extractors plus a
//! generic host-page extractor (GDFlix / DriveSeed / shorteners).
//! Domains rotate under blocking: a community domains.json is
//! consulted (brand-host validated), then hardcoded fallbacks, and
//! `provider_endpoints` config / env override wins over both.

use crate::providers::fourkhdhub::hubcloud;
use crate::providers::models::{
    CatalogItem, Episode, MediaDetails, MediaType, PlaybackSource, ProviderError, ProviderKind,
    ProviderMediaId, Release, ResolutionIntent, Season, SourceMirror,
};
use crate::providers::{Provider, ProviderCapabilities, ReleaseProvider};
use reqwest::Url;
use scraper::{Html, Selector};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

const DOMAINS_JSON: &str =
    "https://raw.githubusercontent.com/phisher98/TVVVV/refs/heads/main/domains.json";

/// domains.json cached 4 h, shared by all WP providers. It was
/// fetched on EVERY bases() call (every search variant/details/
/// streams), eating the race budget on mobile data (2026-12-30).
static DOMAINS_CACHE: LazyLock<Mutex<Option<(std::time::Instant, serde_json::Value)>>> =
    LazyLock::new(|| Mutex::new(None));
/// Single-flight guard + last failed fetch (negative cache 10 min):
/// every concurrent caller used to re-fetch on expiry (§5).
static DOMAINS_FETCH_LOCK: LazyLock<Arc<tokio::sync::Mutex<()>>> =
    LazyLock::new(|| Arc::new(tokio::sync::Mutex::new(())));
static DOMAINS_LAST_FAIL: LazyLock<Mutex<Option<std::time::Instant>>> =
    LazyLock::new(|| Mutex::new(None));
/// Per-domain cooldown after 403/429: a blocked domain was re-hit
/// on every call forever (§5). 5 min, then it may race again.
static DOMAIN_COOLDOWN: LazyLock<Mutex<HashMap<String, std::time::Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn domain_on_cooldown(base: &Url) -> bool {
    let Some(host) = base.host_str() else {
        return false;
    };
    DOMAIN_COOLDOWN
        .lock()
        .ok()
        .and_then(|lock| lock.get(host).copied())
        .is_some_and(|until| std::time::Instant::now() < until)
}

fn cool_down_domain(base: &Url) {
    // 2 min, was 5: one 403 on a single-base provider removed
    // it from every title for 5 min (2026-12-31 screenshots).
    cool_down_domain_secs(base, 120);
}

fn cool_down_domain_secs(base: &Url, secs: u64) {
    if let Some(host) = base.host_str()
        && let Ok(mut lock) = DOMAIN_COOLDOWN.lock()
    {
        lock.insert(
            host.to_string(),
            std::time::Instant::now() + std::time::Duration::from_secs(secs),
        );
    }
}

#[derive(Clone, Copy)]
pub struct WpSpec {
    pub kind: ProviderKind,
    pub key: &'static str,
    pub domains_key: &'static str,
    pub env_var: &'static str,
    pub brand: &'static str,
    pub bases: &'static [&'static str],
    pub rest_search: bool,
    pub path_search: bool,
}

pub const MOVIESDRIVE: WpSpec = WpSpec {
    kind: ProviderKind::MoviesDrive,
    key: "moviesdrive",
    domains_key: "moviesdrive",
    env_var: "MOVIEBOX_MOVIESDRIVE_URL",
    brand: "moviesdrive",
    // Live probe 2026-12-31: .pics NXDOMAIN, .beer redirects to
    // homepage dropping the search query (a fast homepage could
    // win the race and parse as search results). Only the
    // verified base stays; domains.json supplies rotation.
    bases: &["https://new8.moviesdrive.cyou/"],
    rest_search: true,
    path_search: false,
};

pub const HDHUB4U: WpSpec = WpSpec {
    kind: ProviderKind::HdHub4u,
    key: "hdhub4u",
    domains_key: "HDHUB4u",
    env_var: "MOVIEBOX_HDHUB4U_URL",
    brand: "hdhub4u",
    // Live probe 2026-12-31: wp-json returns 403 rest_disabled
    // (which wrongly parked the whole provider for 180s), and
    // /?s= 302-redirects to /?t=1 dropping the query. /search/<q>/
    // serves the real WordPress catalog HTML (200 OK).
    bases: &["https://new19.hdhub4u.cl/"],
    rest_search: false,
    path_search: true,
};

pub const UHDMOVIES: WpSpec = WpSpec {
    kind: ProviderKind::UhdMovies,
    key: "uhdmovies",
    domains_key: "UHDMovies",
    env_var: "MOVIEBOX_UHDMOVIES_URL",
    brand: "uhdmovies",
    // Live probe 2026-12-31: .ceo/.my/.beauty/.autos NXDOMAIN,
    // .email SSL error, .forum 403 (Cloudflare challenge).
    // Provider kept (domains.json may revive it) with only .forum.
    bases: &["https://uhdmovies.forum/"],
    rest_search: true,
    path_search: false,
};

pub const BOLLYFLIX: WpSpec = WpSpec {
    kind: ProviderKind::BollyFlix,
    key: "bollyflix",
    domains_key: "bollyflix",
    env_var: "MOVIEBOX_BOLLYFLIX_URL",
    brand: "bollyflix",
    // Live-verified 2026-12-31: WP-REST search 200 JSON with
    // Hindi/Dual posts, gdflix/fastdlserver/linksmod mirrors.
    bases: &["https://new.bollyflix.ng/"],
    rest_search: true,
    path_search: false,
};

#[derive(thiserror::Error, Debug)]
pub enum WpError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("invalid provider URL: {0}")]
    InvalidUrl(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("no playable mirrors: {0}")]
    NoPlayableMirror(String),
    /// HTTP 403/401 — domain blocked/challenged, rotate domain.
    #[error("blocked: {0}")]
    Blocked(String),
    /// HTTP 429 — back off, retry later.
    #[error("rate limited")]
    RateLimited(Option<u64>),
    /// HTTP 5xx — gateway/origin down, transient.
    #[error("gateway error: {0}")]
    Gateway(String),
}

impl WpError {
    /// Worth one retry round after a short backoff: timeouts,
    /// connect failures, gateway 5xx. Blocked/rate-limited/parse
    /// are not — retrying them instantly only hammers the domain.
    fn is_transient(&self) -> bool {
        match self {
            WpError::Gateway(_) => true,
            WpError::Network(e) => e.is_timeout() || e.is_connect() || e.is_request(),
            _ => false,
        }
    }
}

/// Classify an HTTP status into a provider error, so 403 (rotate
/// domain), 429 (back off) and 5xx (transient gateway) are never
/// collapsed into one opaque "network" (reliability, 2026-12-30).
fn classify_status(status: reqwest::StatusCode, retry_after: Option<u64>) -> Option<WpError> {
    match status.as_u16() {
        200..=299 => None,
        401 | 403 => Some(WpError::Blocked(format!("HTTP {status}"))),
        429 => Some(WpError::RateLimited(retry_after)),
        500..=599 => Some(WpError::Gateway(format!("HTTP {status}"))),
        _ => Some(WpError::Parse(format!("HTTP {status}"))),
    }
}

impl From<WpError> for ProviderError {
    fn from(err: WpError) -> Self {
        match err {
            WpError::Network(e) => ProviderError::Network(e.to_string()),
            WpError::InvalidUrl(u) => ProviderError::Parsing(format!("Invalid URL: {u}")),
            WpError::Parse(p) => ProviderError::Parsing(p),
            WpError::NoPlayableMirror(m) => ProviderError::Unavailable(m),
            WpError::Blocked(m) => ProviderError::Unavailable(format!("Blocked ({m})")),
            WpError::RateLimited(secs) => ProviderError::RateLimited(secs),
            WpError::Gateway(m) => ProviderError::Unavailable(format!("Gateway ({m})")),
        }
    }
}

impl From<crate::providers::fourkhdhub::FourKHdHubError> for WpError {
    fn from(err: crate::providers::fourkhdhub::FourKHdHubError) -> Self {
        use crate::providers::fourkhdhub::FourKHdHubError as E;
        match err {
            E::Network(e) => WpError::Network(e),
            E::InvalidUrl(u) => WpError::InvalidUrl(u),
            E::Parse(p) => WpError::Parse(p),
            E::NoPlayableMirror(m) => WpError::NoPlayableMirror(m),
        }
    }
}

/// Shared domains.json fetch (4h cache, single-flight,
/// stale-if-error, 10-min negative cache). Also used by
/// 4KHDHub for its "4khdhub" rotation key.
pub(crate) async fn domains_json(client: &reqwest::Client) -> Option<serde_json::Value> {
    // Non-blocking (2026-12-31): this used to await the fetch
    // (up to 3 s) with every WP caller queued on the lock,
    // inside a 5-6 s search cap on slow mobile data — the
    // rotation list ate the search it was meant to save.
    // Serve fresh/stale cache instantly, refresh in background;
    // hardcoded verified bases race meanwhile.
    let cached = DOMAINS_CACHE
        .lock()
        .ok()
        .and_then(|lock| lock.as_ref().map(|(ts, v)| (ts.elapsed(), v.clone())));
    let fresh = cached
        .as_ref()
        .is_some_and(|(age, _)| *age < std::time::Duration::from_secs(4 * 3600));
    if !fresh {
        let recently_failed = DOMAINS_LAST_FAIL
            .lock()
            .ok()
            .and_then(|lock| *lock)
            .is_some_and(|ts| ts.elapsed() < std::time::Duration::from_secs(600));
        if !recently_failed && let Ok(guard) = DOMAINS_FETCH_LOCK.clone().try_lock_owned() {
            let client = client.clone();
            tokio::spawn(async move {
                let _guard = guard;
                let fetched = async {
                    let resp = client
                        .get(DOMAINS_JSON)
                        .timeout(std::time::Duration::from_secs(3))
                        .send()
                        .await
                        .ok()?;
                    let text = resp.text().await.ok()?;
                    serde_json::from_str::<serde_json::Value>(&text).ok()
                }
                .await;
                match fetched {
                    Some(v) => {
                        if let Ok(mut lock) = DOMAINS_CACHE.lock() {
                            *lock = Some((std::time::Instant::now(), v));
                        }
                    }
                    None => {
                        if let Ok(mut lock) = DOMAINS_LAST_FAIL.lock() {
                            *lock = Some(std::time::Instant::now());
                        }
                    }
                }
            });
        }
    }
    cached.map(|(_, v)| v)
}

type PageCache = Arc<Mutex<Option<(String, std::time::Instant, String)>>>;

#[derive(Clone)]
pub struct WpClient {
    spec: WpSpec,
    client: reqwest::Client,
    working_base: Arc<Mutex<Option<Url>>>,
    page_cache: PageCache,
    /// Provider park: every base blocked/dead/non-catalog at once
    /// (UHDMovies 0/6, 2026-12-31) — fail fast as couldn't-check
    /// for 3 min instead of burning a walk slot every title.
    /// Success clears it; domains.json rotation revives it.
    parked_until: Arc<Mutex<Option<std::time::Instant>>>,
}

impl WpClient {
    pub fn new(spec: WpSpec) -> Self {
        Self {
            spec,
            client: crate::net::http_client_builder()
                .timeout(std::time::Duration::from_secs(20))
                .connect_timeout(std::time::Duration::from_secs(5))
                .user_agent(crate::net::DEFAULT_BROWSER_USER_AGENT)
                .redirect(reqwest::redirect::Policy::limited(8))
                .build()
                .unwrap_or_default(),
            working_base: Arc::new(Mutex::new(None)),
            page_cache: Arc::new(Mutex::new(None)),
            parked_until: Arc::new(Mutex::new(None)),
        }
    }

    pub fn kind(&self) -> ProviderKind {
        self.spec.kind
    }

    /// Referer sent to mirror hosts (preflight + playback +
    /// host-page fetches): several hosts 403 without one, and
    /// 4KHDHub already sent its base while WP sent none, so the
    /// same mirror worked there and failed here (phase 5).
    fn referer(&self) -> String {
        if let Ok(lock) = self.working_base.lock()
            && let Some(base) = lock.as_ref()
        {
            return base.as_str().trim_end_matches('/').to_string();
        }
        self.spec.bases[0].trim_end_matches('/').to_string()
    }

    /// Candidate bases in order: config/env override, last working,
    /// domains.json current, hardcoded fallbacks. Brand-host checked
    /// for the remote JSON so a poisoned entry can't redirect us.
    async fn bases(&self) -> Vec<Url> {
        let mut out: Vec<Url> = Vec::new();
        let push = |raw: &str, out: &mut Vec<Url>| {
            if let Ok(mut url) = Url::parse(raw)
                && url.scheme() == "https"
                && url.host_str().is_some()
            {
                if !url.path().ends_with('/') {
                    url.set_path(&format!("{}/", url.path()));
                }
                if !out.iter().any(|u| u.as_str() == url.as_str()) {
                    out.push(url);
                }
            }
        };
        if let Ok(env) = std::env::var(self.spec.env_var) {
            push(&env, &mut out);
        }
        let cfg = crate::config::load();
        if let Some(ep) = cfg.provider_endpoints.get(self.spec.key) {
            push(ep, &mut out);
        }
        if let Ok(lock) = self.working_base.lock()
            && let Some(base) = lock.as_ref()
        {
            push(base.as_str(), &mut out);
        }
        let cached_json = domains_json(&self.client).await;
        if let Some(json) = &cached_json
            && let Some(raw) = json.get(self.spec.domains_key).and_then(|v| v.as_str())
            && Url::parse(raw)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .is_some_and(|h| h.contains(self.spec.brand))
        {
            push(raw, &mut out);
        }
        for base in self.spec.bases {
            push(base, &mut out);
        }
        out
    }

    async fn fetch_text(&self, url: Url) -> Result<String, WpError> {
        let response = self
            .client
            .get(url)
            .header(reqwest::header::REFERER, self.referer())
            .timeout(std::time::Duration::from_millis(8000))
            .send()
            .await?;
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        if let Some(err) = classify_status(response.status(), retry_after) {
            return Err(err);
        }
        read_limited_text(response, 4 * 1024 * 1024).await
    }

    /// Bases race in parallel (was sequential: one dead/blocked
    /// domain ate the whole provider budget — UHDMovies
    /// "couldn't check" on every title, 2026-12-30). First
    /// *validated* success wins; a gateway/parked page returning
    /// 200 must not count as the catalog (HDHub4U "no sources"
    /// on every title was a gateway page parsed as empty).
    async fn fetch_via_bases_validated<F, V>(
        &self,
        make_url: F,
        validate: V,
    ) -> Result<(Url, String), WpError>
    where
        F: Fn(&Url) -> Option<Url>,
        V: Fn(&Url, &str) -> bool,
    {
        self.fetch_via_bases_validated_retry(true, make_url, validate)
            .await
    }

    async fn fetch_via_bases_validated_retry<F, V>(
        &self,
        allow_retry: bool,
        make_url: F,
        validate: V,
    ) -> Result<(Url, String), WpError>
    where
        F: Fn(&Url) -> Option<Url>,
        V: Fn(&Url, &str) -> bool,
    {
        use futures::stream::{FuturesUnordered, StreamExt};
        // One retry round with backoff when every base failed
        // transiently (timeout/connect/gateway): a bad network
        // moment must not read as "couldn't check" forever.
        // Blocked/rate-limited/parse failures never retry here.
        if let Ok(lock) = self.parked_until.lock()
            && lock.is_some_and(|until| std::time::Instant::now() < until)
        {
            return Err(WpError::Blocked(format!(
                "{} parked (all domains blocked/dead recently)",
                self.spec.kind.label()
            )));
        }
        for attempt in 0..2 {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            }
            let mut futs = FuturesUnordered::new();
            let all_bases = self.bases().await;
            let live_bases: Vec<Url> = all_bases
                .iter()
                .filter(|b| !domain_on_cooldown(b))
                .cloned()
                .collect();
            // All on cooldown: fail fast couldn't-check and
            // leave the slow link to priority providers, instead
            // of re-hitting blocked domains every walk/retry.
            if live_bases.is_empty() && !all_bases.is_empty() {
                return Err(WpError::Blocked(format!(
                    "{} domains cooling down after block/dead response",
                    self.spec.kind.label()
                )));
            }
            let race_bases = live_bases;
            for base in race_bases {
                let Some(url) = make_url(&base) else { continue };
                let client = self.clone();
                futs.push(async move {
                    let res = client.fetch_text(url).await;
                    (base, res)
                });
            }
            let mut last_err: Option<WpError> = None;
            let mut any_transient = false;
            let mut saw_dead = false;
            while let Some((base, res)) = futs.next().await {
                match res {
                    Ok(text) if validate(&base, &text) => {
                        if let Ok(mut lock) = self.working_base.lock() {
                            *lock = Some(base.clone());
                        }
                        if let Ok(mut lock) = self.parked_until.lock() {
                            *lock = None;
                        }
                        return Ok((base, text));
                    }
                    Ok(_) => {
                        // Parked/SEO/gateway 200: don't re-hit it
                        // on every walk (hdhub4u.md/.fans).
                        cool_down_domain_secs(&base, 900);
                        saw_dead = true;
                        last_err = Some(WpError::Parse(format!(
                            "{} returned a non-catalog page",
                            self.spec.kind.label()
                        )));
                    }
                    Err(e) => {
                        if matches!(e, WpError::Blocked(_) | WpError::RateLimited(_)) {
                            cool_down_domain(&base);
                            saw_dead = true;
                        }
                        if matches!(&e, WpError::Network(n) if n.is_connect()) {
                            // Only cool down after the final retry attempt so
                            // attempt 1 isn't blocked by attempt 0's cooldown.
                            if attempt == 1 || !allow_retry {
                                cool_down_domain_secs(&base, 90);
                                saw_dead = true;
                            }
                        }
                        any_transient |= e.is_transient();
                        last_err = Some(e);
                    }
                }
            }
            let err = last_err.unwrap_or_else(|| {
                WpError::NoPlayableMirror(format!("{} unreachable", self.spec.kind.label()))
            });
            if attempt == 0 && any_transient && allow_retry {
                continue;
            }
            if saw_dead && !any_transient {
                if let Ok(mut lock) = self.parked_until.lock() {
                    *lock = Some(std::time::Instant::now() + std::time::Duration::from_secs(180));
                }
            }
            return Err(err);
        }
        unreachable!("retry loop always returns")
    }

    pub async fn search(&self, query: &str) -> Result<Vec<CatalogItem>, WpError> {
        // WP REST first when enabled (fast, structured); HTML search fallback.
        // Sites like HDHub4U disable wp-json (403 rest_disabled) and redirect
        // /?s= to /?t=1, serving real results on /search/<query>/.
        let q = query.to_string();
        let mut rest_proven_empty = false;
        if self.spec.rest_search {
            let rest = self
                .fetch_via_bases_validated(
                    |base| {
                        let mut url = base.join("wp-json/wp/v2/search").ok()?;
                        url.query_pairs_mut()
                            .append_pair("search", &q)
                            .append_pair("per_page", "20")
                            .append_pair("_fields", "title,url,id");
                        Some(url)
                    },
                    |_base, text| {
                        serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_array())
                    },
                )
                .await;
            if let Ok((base, text)) = rest
                && let Ok(items) = parse_wp_search(self.spec.kind, &base, &text)
            {
                if !items.is_empty() {
                    return Ok(items);
                }
                rest_proven_empty = true;
            }
        }
        // HDHub4U Typesense backend (search.pingora.fyi, live-verified
        // 2026-12-31): small JSON vs 248KB HTML search page on slow
        // 4G. Primary only; ANY failure/empty falls through to the
        // /search/<q>/ HTML route — never fake none from pingora.
        if self.spec.kind == ProviderKind::HdHub4u
            && let Ok(items) = self.search_pingora(&q).await
            && !items.is_empty()
        {
            return Ok(items);
        }
        let path_search = self.spec.path_search;
        let encoded_q =
            percent_encoding::utf8_percent_encode(q.trim(), percent_encoding::NON_ALPHANUMERIC)
                .to_string();
        let html_res = self
            .fetch_via_bases_validated_retry(
                !rest_proven_empty,
                |base| {
                    if path_search {
                        base.join(&format!("search/{encoded_q}/")).ok()
                    } else {
                        let mut url = base.clone();
                        url.query_pairs_mut().append_pair("s", &q);
                        Some(url)
                    }
                },
                |base, html| is_catalog_html(base, html),
            )
            .await;
        match html_res {
            Ok((base, html)) => Ok(parse_html_search(self.spec.kind, &base, &html)),
            Err(e) => {
                if rest_proven_empty {
                    Ok(Vec::new())
                } else {
                    Err(e)
                }
            }
        }
    }

    async fn search_pingora(&self, query: &str) -> Result<Vec<CatalogItem>, WpError> {
        let mut url = Url::parse("https://search.pingora.fyi/collections/post/documents/search")
            .map_err(|e| WpError::InvalidUrl(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("query_by", "post_title,category,stars,director,imdb_id")
            .append_pair("query_by_weights", "4,2,2,2,4")
            .append_pair("sort_by", "sort_by_date:desc")
            .append_pair("limit", "15")
            .append_pair("highlight_fields", "none")
            .append_pair("use_cache", "true")
            .append_pair("page", "1");
        let resp = self
            .client
            .get(url)
            .header(
                reqwest::header::REFERER,
                format!("{}/search.html", self.referer()),
            )
            .timeout(std::time::Duration::from_secs(4))
            .send()
            .await?;
        if let Some(err) = classify_status(resp.status(), None) {
            return Err(err);
        }
        let text = read_limited_text(resp, 1024 * 1024).await?;
        // Relative permalinks join the current base (live-proven:
        // pingora also returns bare "/slug/" permalinks, which
        // Url::parse dropped, losing the whole hit).
        let base = Url::parse(&format!("{}/", self.referer()))
            .unwrap_or_else(|_| Url::parse(self.spec.bases[0]).expect("static base"));
        parse_pingora_search(&base, &text)
    }

    /// Latest posts (browse feed) via WP REST posts endpoint.
    pub async fn latest(&self, page: usize) -> Result<Vec<CatalogItem>, WpError> {
        let page = page.max(1).to_string();
        let (base, text) = self
            .fetch_via_bases_validated(
                |base| {
                    let mut url = base.join("wp-json/wp/v2/posts").ok()?;
                    url.query_pairs_mut()
                        .append_pair("per_page", "20")
                        .append_pair("page", &page)
                        .append_pair("_fields", "title,link");
                    Some(url)
                },
                |_base, text| {
                    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_array())
                },
            )
            .await?;
        parse_wp_posts(self.spec.kind, &base, &text)
    }

    async fn fetch_post(&self, id: &str) -> Result<String, WpError> {
        let path = id.trim_start_matches('/').to_string();
        if path.is_empty() || path.contains("..") {
            return Err(WpError::InvalidUrl(id.to_string()));
        }
        if let Ok(lock) = self.page_cache.lock()
            && let Some((key, ts, html)) = lock.as_ref()
            && key == &path
            && ts.elapsed() < std::time::Duration::from_secs(60)
        {
            return Ok(html.clone());
        }
        // Validated race: a fast gateway 200 must not beat the
        // real base and parse as empty releases (§1).
        let (_, html) = self
            .fetch_via_bases_validated(
                |base| base.join(&path).ok(),
                |base, html| is_post_html(base, html),
            )
            .await?;
        if let Ok(mut lock) = self.page_cache.lock() {
            *lock = Some((path, std::time::Instant::now(), html.clone()));
        }
        Ok(html)
    }

    pub async fn details(&self, id: &str) -> Result<MediaDetails, WpError> {
        let html = self.fetch_post(id).await?;
        parse_details(self.spec.kind, id, &html)
    }

    pub async fn releases(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, WpError> {
        let html = self.fetch_post(id).await?;
        Ok(parse_releases(self.spec.kind, &html, season, episode))
    }

    pub async fn resolve_release(
        &self,
        release: &Release,
        intent: ResolutionIntent,
    ) -> Result<PlaybackSource, WpError> {
        // Play deadline (2026-12-31, Detective Is Already Dead):
        // mirror hops (20s client timeout) + preflight waves
        // (8s x up to 4) could stack past 40s of silent
        // "preparing" before fallback switched source. Playback
        // resolve gets 12s total, then the fallback cascade
        // tries the next source with a visible switch message.
        // Downloads keep the long budget.
        let budget = match intent {
            ResolutionIntent::Playback => std::time::Duration::from_secs(12),
            ResolutionIntent::Download => std::time::Duration::from_secs(60),
        };
        tokio::time::timeout(budget, self.resolve_release_inner(release, intent))
            .await
            .map_err(|_| {
                WpError::NoPlayableMirror(format!(
                    "{} resolve timed out after {}s",
                    self.spec.kind.label(),
                    budget.as_secs()
                ))
            })?
    }

    async fn resolve_release_inner(
        &self,
        release: &Release,
        intent: ResolutionIntent,
    ) -> Result<PlaybackSource, WpError> {
        if release.provider != self.spec.kind {
            return Err(WpError::Parse("release belongs to another provider".into()));
        }
        let mut candidates: Vec<(String, String)> = Vec::new();
        let mut last_err: Option<WpError> = None;
        // Mirrors resolve in parallel (§4/§6): one dead host must
        // not eat the whole play budget sequentially.
        let mirror_results = futures::future::join_all(release.mirrors.iter().map(|mirror| {
            let client = self.clone();
            let mirror = mirror.clone();
            let release = release.clone();
            async move { client.resolve_mirror(&mirror, &release, intent).await }
        }))
        .await;
        for res in mirror_results {
            match res {
                Ok(list) => {
                    for (url, label) in list {
                        if !candidates.iter().any(|(u, _)| u == &url) {
                            candidates.push((url, label));
                        }
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }
        candidates.sort_by_key(|(url, label)| hubcloud::score(url, label, intent));
        // Preflight in parallel waves of 6 (phase 5): was top-6
        // once, so candidate 7+ (often the only working mirror)
        // was discarded and one flaky probe round failed Play.
        // Waves continue past the top 6 (cap 18 probed), then one
        // retry wave re-probes the best 3, then only a candidate
        // whose probe was inconclusive (timeout/connect) may be
        // handed to the player unverified. A proven-dead candidate
        // (HTML/archive, 403/404) is never returned — the fallback
        // cascade switching source beats a guaranteed dead Best.
        let referer = self.referer();
        let mut chosen: Option<(String, String)> = None;
        // Probe verdicts per candidate (dead-Best fix): proven
        // dead (HTML/archive content type, HTTP 403/404, invalid
        // URL) must never be handed to the player unverified —
        // that was a guaranteed dead Best. Only an inconclusive
        // probe (timeout/connect) may fall through unverified.
        let mut proven_dead: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut inconclusive: std::collections::HashSet<String> = std::collections::HashSet::new();
        for wave in candidates.chunks(6).take(3) {
            let (found, err, dead, incon) = self.probe_wave(wave, &referer).await;
            proven_dead.extend(dead);
            inconclusive.extend(incon);
            if err.is_some() {
                last_err = err;
            }
            if found.is_some() {
                chosen = found;
                break;
            }
        }
        if chosen.is_none() && !candidates.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let retry: Vec<(String, String)> = candidates.iter().take(3).cloned().collect();
            let (found, err, dead, incon) = self.probe_wave(&retry, &referer).await;
            // A later proven-dead verdict overrides an earlier
            // inconclusive one for the same candidate.
            proven_dead.extend(dead);
            inconclusive.extend(incon);
            if err.is_some() {
                last_err = err;
            }
            chosen = found;
        }
        let (url, label) = match chosen {
            Some(pair) => pair,
            None => match candidates.iter().find(|(url, _)| {
                inconclusive.contains(url)
                    && !proven_dead.contains(url)
                    && hubcloud::validate_playback_url(url).is_ok()
            }) {
                Some((url, label)) => (url.clone(), label.clone()),
                _ => {
                    return Err(last_err.unwrap_or_else(|| {
                        WpError::NoPlayableMirror(format!(
                            "no working {} mirrors found",
                            self.spec.kind.label()
                        ))
                    }));
                }
            },
        };
        Ok(PlaybackSource {
            provider: self.spec.kind,
            url,
            headers: vec![
                (
                    "User-Agent".to_string(),
                    crate::net::DEFAULT_BROWSER_USER_AGENT.to_string(),
                ),
                ("Referer".to_string(), referer),
            ],
            subtitle: None,
            source_label: label,
            max_height: None,
        })
    }

    /// One parallel preflight wave: highest-ranked seekable wins,
    /// else the highest-ranked playable. Failures are classified
    /// per candidate: proven dead vs inconclusive (timeout/
    /// connect), so the unverified last resort can tell them apart.
    async fn probe_wave(
        &self,
        wave: &[(String, String)],
        referer: &str,
    ) -> (
        Option<(String, String)>,
        Option<WpError>,
        Vec<String>,
        Vec<String>,
    ) {
        let results = futures::future::join_all(wave.iter().map(|(url, label)| {
            let client = self.clone();
            let url = url.clone();
            let label = label.clone();
            let referer = referer.to_string();
            async move {
                let res = client.preflight(&url, &referer).await;
                (url, label, res)
            }
        }))
        .await;
        let mut fallback: Option<(String, String)> = None;
        let mut last_err: Option<WpError> = None;
        let mut proven_dead: Vec<String> = Vec::new();
        let mut inconclusive: Vec<String> = Vec::new();
        for (url, label, res) in results {
            match res {
                Ok((final_url, seekable)) => {
                    if seekable {
                        return (
                            Some((final_url, label)),
                            last_err,
                            proven_dead,
                            inconclusive,
                        );
                    }
                    if fallback.is_none() {
                        fallback = Some((final_url, label));
                    }
                }
                Err(e) => {
                    if probe_proven_dead(&e) {
                        proven_dead.push(url);
                    } else if probe_inconclusive(&e) {
                        inconclusive.push(url);
                    } else {
                        // Unclassified failure: treat as proven —
                        // unverified fallback is only for the
                        // known-inconclusive timeout/connect case.
                        proven_dead.push(url);
                    }
                    last_err = Some(e);
                }
            }
        }
        (fallback, last_err, proven_dead, inconclusive)
    }

    async fn resolve_mirror(
        &self,
        mirror: &SourceMirror,
        release: &Release,
        intent: ResolutionIntent,
    ) -> Result<Vec<(String, String)>, WpError> {
        let url = mirror.resolver_url.clone();
        let host = Url::parse(&url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
            .unwrap_or_default();
        let strip = |list: Vec<(String, String, Vec<(String, String)>)>| {
            list.into_iter().map(|(u, l, _)| (u, l)).collect::<Vec<_>>()
        };
        // Season-pack folder (phase 5): exact episode inside or
        // this mirror fails — never the first file in the folder.
        // Parser stamps pack mirrors in their label, so a
        // single-episode mirror grouped under a pack heading is
        // not mistaken for a pack.
        let pack = hubcloud::is_season_pack_label(&mirror.label);
        if pack && !hubcloud::is_browsable_folder_host(&url) {
            return Err(WpError::NoPlayableMirror(
                "season pack on a non-browsable host".into(),
            ));
        }
        if host.contains("hubcloud.") {
            if hubcloud::is_search_recover_url(&url) {
                return Ok(strip(
                    hubcloud::resolve_search_recover(
                        &self.client,
                        &url,
                        intent,
                        release.season,
                        release.episode,
                    )
                    .await?,
                ));
            }
            if let (Some(season), Some(episode)) = (release.season, release.episode) {
                // Episode-folder fallthrough fix: when the page
                // lists episodes and none is the requested one,
                // fail this mirror instead of resolving the folder
                // URL (HubCloud then took the first file = wrong
                // episode). A page with no episode links is a
                // single-file page and resolves as before; a pack
                // must prove the exact episode, so no-links fails.
                match self.pick_episode_file(&url, season, episode).await? {
                    hubcloud::EpisodeFolderPick::Exact(file_url) => {
                        return Ok(strip(
                            hubcloud::resolve(&self.client, &file_url, intent).await?,
                        ));
                    }
                    hubcloud::EpisodeFolderPick::FolderWithoutEpisode => {
                        return Err(WpError::NoPlayableMirror(format!(
                            "episode S{season:02}E{episode:02} not in folder"
                        )));
                    }
                    hubcloud::EpisodeFolderPick::NotAFolder if pack => {
                        return Err(WpError::NoPlayableMirror(format!(
                            "episode S{season:02}E{episode:02} not in season pack"
                        )));
                    }
                    hubcloud::EpisodeFolderPick::NotAFolder => {}
                }
            } else if pack {
                return Err(WpError::NoPlayableMirror(
                    "season pack without a requested episode".into(),
                ));
            }
            return Ok(strip(hubcloud::resolve(&self.client, &url, intent).await?));
        }
        if host.contains("hubdrive.") {
            return Ok(strip(
                hubcloud::resolve_hubdrive(&self.client, &url, intent).await?,
            ));
        }
        if host.contains("greenmotors.") || host.contains("greenmountmotors.") {
            return Ok(strip(
                hubcloud::resolve_greenmotors(&self.client, &url, intent).await?,
            ));
        }
        if let Ok(direct) = hubcloud::validate_playback_url(&url)
            && is_media_url(&direct)
            && !pack
        {
            return Ok(vec![(direct, mirror.label.clone())]);
        }
        // GDFlix / DriveSeed / shortener / unknown host page:
        // generic extractor, one hop deep. Packs require the
        // exact episode inside (phase 5).
        self.resolve_host_page(&url, release, intent, 0, pack).await
    }

    /// Folder page -> exact-episode pick (shared with 4KHDHub).
    /// Fetch failure fails this mirror; other mirrors still try.
    async fn pick_episode_file(
        &self,
        url: &str,
        season: usize,
        episode: usize,
    ) -> Result<hubcloud::EpisodeFolderPick, WpError> {
        let parsed = Url::parse(url).map_err(|_| WpError::InvalidUrl(url.into()))?;
        let html = self.fetch_text(parsed).await?;
        // Sync extraction: Html is non-Send (Cell) and must never be
        // held across an await in these futures.
        Ok(hubcloud::pick_episode_from_folder(
            &html, url, season, episode,
        ))
    }
}

/// Probe failure that proves the candidate dead: HTML/archive
/// content type, HTTP 403/404 (or 401/410), invalid/archive URL.
/// Such a candidate must never be returned unverified.
fn probe_proven_dead(err: &WpError) -> bool {
    match err {
        WpError::InvalidUrl(_) | WpError::Blocked(_) => true,
        WpError::Network(e) => {
            matches!(e.status().map(|s| s.as_u16()), Some(401 | 403 | 404 | 410))
        }
        WpError::NoPlayableMirror(msg) => msg.contains("invalid media content type"),
        _ => false,
    }
}

/// Probe failure that proves nothing: timeout or connect error.
/// Only these may fall through to the player unverified.
fn probe_inconclusive(err: &WpError) -> bool {
    match err {
        WpError::Network(e) => e.is_timeout() || e.is_connect(),
        WpError::NoPlayableMirror(msg) => msg.contains("timed out"),
        _ => false,
    }
}

/// Navigation/promo hop on a generic folder page: provider
/// homepage domains (root/category/tag/search paths), login/
/// telegram/vpn/tutorial labels or hosts. Real mirror hosts
/// (hubcloud/gdflix/…) with a file path are never nav.
fn is_nav_hop(host: &str, path: &str, label: &str) -> bool {
    let label_lower = label.to_ascii_lowercase();
    let label_tokens: Vec<&str> = label_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    const NAV_LABELS: &[&str] = &[
        "home", "homepage", "login", "register", "signup", "telegram", "vpn", "tutorial", "join",
        "channel", "dmca", "contact", "about", "privacy",
    ];
    if !label_tokens.is_empty()
        && label_tokens.iter().all(|t| {
            NAV_LABELS.contains(t) || matches!(*t, "how" | "to" | "download" | "our" | "us")
        })
        && label_tokens.iter().any(|t| NAV_LABELS.contains(t))
    {
        return true;
    }
    if host == "t.me" || host.contains("telegram.") || host.contains("youtube.") {
        return true;
    }
    // Provider homepage domains: a hop back to the catalog site
    // itself (root or listing paths) is navigation, not a file.
    const PROVIDER_BRANDS: &[&str] = &[
        "moviesdrive",
        "hdhub4u",
        "bollyflix",
        "uhdmovies",
        "4khdhub",
    ];
    if PROVIDER_BRANDS.iter().any(|b| host.contains(b)) {
        let p = path.to_ascii_lowercase();
        if p == "/"
            || p.contains("/category/")
            || p.contains("/tag/")
            || p.contains("/search/")
            || p.contains("/page/")
            || p.contains("wp-login")
            || p.contains("/login")
        {
            return true;
        }
        // A post page on the provider site is also not a mirror
        // hop from a folder page (it loops back to the catalog).
        return true;
    }
    path.to_ascii_lowercase().contains("wp-login") || path.to_ascii_lowercase().contains("/login")
}

/// Many opaque hops with identical generic labels and no exact
/// episode marker: an episode list in disguise. Taking the first
/// hop plays episode 1 whatever was requested (AoT S2E5 -> E01).
fn opaque_episode_hops(hops: &[(String, String)]) -> bool {
    if hops.len() < 5 {
        return false;
    }
    let norm = |label: &str| {
        label
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
    };
    let host_of = |url: &str| {
        Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
            .unwrap_or_default()
    };
    let (host0, label0) = (host_of(&hops[0].0), norm(&hops[0].1));
    if label0.is_empty()
        || ["480", "720", "1080", "2160", "4k"]
            .iter()
            .any(|q| label0.contains(q))
    {
        return false;
    }
    hops.iter()
        .filter(|(h, l)| host_of(h) == host0 && norm(l) == label0)
        .count()
        >= 5
}

fn extract_host_page_links(
    html: &str,
    parsed: &Url,
    url: &str,
) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let doc = Html::parse_document(html);
    let mut out: Vec<(String, String)> = Vec::new();
    // Hops carry their link label: folder pages name the episode
    // in link text ("Show S01E03") while the href is opaque.
    let mut hops: Vec<(String, String)> = Vec::new();
    for node in doc.select(&SEL_LINKS) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let Ok(abs) = parsed.join(href) else { continue };
        if abs.scheme() != "https" {
            continue;
        }
        let label = text_of(Some(node)).unwrap_or_else(|| "Source".into());
        let host = abs.host_str().unwrap_or_default().to_ascii_lowercase();
        let abs_s = abs.to_string();
        // Nav hops (dead-Best fix): provider homepage/category/
        // login/telegram links on a folder page are not episode
        // hops, however download-ish their label reads. Following
        // one resolved the homepage as a "mirror".
        if is_nav_hop(&host, abs.path(), &label) {
            continue;
        }
        if is_media_url(&abs_s)
            && let Ok(valid) = hubcloud::validate_playback_url(&abs_s)
        {
            if !out.iter().any(|(u, _)| u == &valid) {
                out.push((valid, label));
            }
            continue;
        }
        let hop_host = host.contains("hubcloud.")
            || host.contains("hubdrive.")
            || host.contains("gdflix.")
            || host.contains("driveseed.")
            || host.contains("driveleech.")
            || host.contains("fxlinks.")
            || host.contains("pixeldrain.")
            || host.contains("drive.google.")
            || label.to_ascii_lowercase().contains("download")
            || label.to_ascii_lowercase().contains("direct")
            || label.to_ascii_lowercase().contains("drive");
        if hop_host && !hops.iter().any(|(h, _)| h == &abs_s) && abs_s != url {
            hops.push((abs_s, label));
        }
    }
    // Meta-refresh / script redirects (shorteners).
    for target in extract_redirect_targets(html) {
        if let Ok(abs) = parsed.join(&target)
            && abs.scheme() == "https"
            && !hops.iter().any(|(h, _)| h == abs.as_str())
        {
            hops.push((abs.to_string(), String::new()));
        }
    }
    (out, hops)
}

impl WpClient {
    async fn resolve_host_page(
        &self,
        url: &str,
        release: &Release,
        intent: ResolutionIntent,
        depth: usize,
        require_exact_episode: bool,
    ) -> Result<Vec<(String, String)>, WpError> {
        if depth > 2 {
            return Err(WpError::NoPlayableMirror("host chain too deep".into()));
        }
        let parsed = Url::parse(url).map_err(|_| WpError::InvalidUrl(url.into()))?;
        let html = self.fetch_text(parsed.clone()).await?;
        // Sync extraction into owned strings; Html dropped before
        // any await below (non-Send across await broke preview #139).
        let (out, hops) = extract_host_page_links(&html, &parsed, url);
        // Captcha-gated host (Turnstile/reCAPTCHA): never bypass,
        // drop gated hops, keep only ungated mirrors/direct files.
        let lower_html = html.to_ascii_lowercase();
        let captcha_gated = lower_html.contains("challenges.cloudflare.com/turnstile")
            || lower_html.contains("cf-turnstile")
            || lower_html.contains("g-recaptcha")
            || lower_html.contains("recaptcha/api.js");
        let (out, hops) = if captcha_gated {
            let ungated: Vec<(String, String)> = hops
                .into_iter()
                .filter(|(h, _)| {
                    let host = Url::parse(h)
                        .ok()
                        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
                        .unwrap_or_default();
                    host.contains("gofile.")
                        || host.contains("pixeldrain.")
                        || host.contains("drive.google.")
                        || host.contains("hubcloud.")
                        || host.contains("hubdrive.")
                })
                .collect();
            if out.is_empty() && ungated.is_empty() {
                return Err(WpError::NoPlayableMirror("captcha-gated host page".into()));
            }
            (out, ungated)
        } else {
            (out, hops)
        };
        // Exact-episode gate (phase 5): when this page lists
        // episode files, only the requested SxxExx may be taken —
        // never the first file. A season pack must prove the exact
        // episode even when no link carries SxxExx evidence.
        let (out, hops) = match (release.season, release.episode) {
            (Some(season), Some(episode)) => {
                let se_of = |text: &str| parse_season_episode(text);
                // Exact = SxxExx marker, or an episode-only label
                // ("Episode 5"/"EP05") with no contradicting
                // season marker — folder pages name episodes that
                // way while hrefs stay opaque.
                let exact_of = |label: &str, url: &str| {
                    let hay = format!("{label} {url}");
                    se_of(&hay) == Some((season, episode))
                        || (se_of(&hay).is_none() && parse_episode_label(label) == Some(episode))
                };
                let saw_of = |label: &str, url: &str| {
                    se_of(&format!("{label} {url}")).is_some()
                        || parse_episode_label(label).is_some()
                };
                let exact_out: Vec<(String, String)> = out
                    .iter()
                    .filter(|(u, l)| exact_of(l, u))
                    .cloned()
                    .collect();
                if !exact_out.is_empty() {
                    return Ok(exact_out);
                }
                let exact_hops: Vec<(String, String)> = hops
                    .iter()
                    .filter(|(h, l)| exact_of(l, h))
                    .cloned()
                    .collect();
                let saw_episode =
                    out.iter().any(|(u, l)| saw_of(l, u)) || hops.iter().any(|(h, l)| saw_of(l, h));
                if saw_episode && exact_hops.is_empty() {
                    return Err(WpError::NoPlayableMirror(format!(
                        "episode S{season:02}E{episode:02} not in folder"
                    )));
                }
                // Opaque episode hops (dead-Best fix): many
                // identical generic hops, ep>1, no exact marker —
                // the first hop is episode 1, not the requested
                // episode (AoT S2E5 -> E01). Fail this mirror.
                if episode > 1 && exact_hops.is_empty() && opaque_episode_hops(&hops) {
                    return Err(WpError::NoPlayableMirror(format!(
                        "episode S{season:02}E{episode:02} not identifiable in folder"
                    )));
                }
                if require_exact_episode && exact_hops.is_empty() {
                    return Err(WpError::NoPlayableMirror(format!(
                        "episode S{season:02}E{episode:02} not in season pack"
                    )));
                }
                if !exact_hops.is_empty() {
                    (Vec::new(), exact_hops)
                } else {
                    (out, hops)
                }
            }
            _ if require_exact_episode => {
                return Err(WpError::NoPlayableMirror(
                    "season pack without a requested episode".into(),
                ));
            }
            _ => (out, hops),
        };
        if !out.is_empty() {
            return Ok(out);
        }
        let mut last_err = None;
        for (hop, _hop_label) in hops.into_iter().take(6) {
            let mirror = SourceMirror {
                label: "Source".into(),
                resolver_url: hop.clone(),
                headers: Vec::new(),
                direct_file: false,
            };
            let host = Url::parse(&hop)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                .unwrap_or_default();
            let res = if host.contains("hubcloud.")
                || host.contains("hubdrive.")
                || host.contains("greenmotors.")
            {
                Box::pin(self.resolve_mirror(&mirror, release, intent)).await
            } else if host.contains("pixeldrain.") || host.contains("drive.google.") {
                match hubcloud::validate_playback_url(&hop) {
                    Ok(valid) => Ok(vec![(valid, "Drive".to_string())]),
                    Err(e) => Err(e.into()),
                }
            } else {
                Box::pin(self.resolve_host_page(&hop, release, intent, depth + 1, false)).await
            };
            match res {
                Ok(list) if !list.is_empty() => return Ok(list),
                Ok(_) => {}
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| {
            WpError::NoPlayableMirror(format!(
                "no playable link on {} host page",
                self.spec.kind.label()
            ))
        }))
    }

    async fn preflight(&self, url: &str, referer: &str) -> Result<(String, bool), WpError> {
        hubcloud::validate_playback_url(url)?;
        let probe = async {
            let response = self
                .client
                .get(url)
                .header(reqwest::header::REFERER, referer)
                .header(reqwest::header::RANGE, "bytes=0-8191")
                .send()
                .await?
                .error_for_status()?;
            let seekable = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
            let final_url = response.url().to_string();
            hubcloud::validate_playback_url(&final_url)?;
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if content_type.contains("text/html")
                || content_type.contains("application/zip")
                || content_type.contains("application/x-tar")
                || content_type.contains("application/x-rar")
                || content_type.contains("application/x-7z")
            {
                return Err(WpError::NoPlayableMirror(format!(
                    "invalid media content type: {content_type}"
                )));
            }
            Ok((final_url, seekable))
        };
        tokio::time::timeout(std::time::Duration::from_millis(8000), probe)
            .await
            .map_err(|_| WpError::NoPlayableMirror("mirror preflight timed out".into()))?
    }
}

impl Provider for WpClient {
    fn id(&self) -> ProviderKind {
        self.spec.kind
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_search: true,
            supports_pagination: false,
            supports_series: true,
            supports_subtitles: false,
            supports_homepage: true,
        }
    }
    async fn search(&self, query: &str, _page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        WpClient::search(self, query)
            .await
            .map_err(ProviderError::from)
    }
    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
        WpClient::details(self, id)
            .await
            .map_err(ProviderError::from)
    }
}

impl ReleaseProvider for WpClient {
    async fn episode_streams(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, ProviderError> {
        self.releases(id, season, episode)
            .await
            .map_err(ProviderError::from)
    }
}

async fn read_limited_text(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<String, WpError> {
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= max_bytes {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

// ---------- parsing ----------

static SEL_LINKS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a[href]").unwrap());
static SEL_H1: LazyLock<Selector> = LazyLock::new(|| Selector::parse("h1").unwrap());
static SEL_OG_IMAGE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("meta[property=\"og:image\"]").unwrap());
static SEL_OG_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("meta[property=\"og:title\"]").unwrap());
static SEL_BLOCKS: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("h2, h3, h4, h5, h6, p, li").unwrap());

fn text_of(node: Option<scraper::ElementRef<'_>>) -> Option<String> {
    node.map(|n| n.text().collect::<Vec<_>>().join(" "))
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| !t.is_empty())
}

fn decode_entities(s: &str) -> String {
    s.replace("&#038;", "&")
        .replace("&amp;", "&")
        .replace("&#8211;", "–")
        .replace("&#8217;", "'")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
}

/// Clean display title from a download-post title: strip the
/// "Download" prefix and everything from the year/season/quality/
/// bracket tags onward, keeping Part N identity.
pub fn clean_post_title(raw: &str) -> (String, Option<String>, bool) {
    let decoded = decode_entities(raw);
    let mut title = decoded.trim().to_string();
    for prefix in ["Download ", "download "] {
        if let Some(rest) = title.strip_prefix(prefix) {
            title = rest.trim().to_string();
        }
    }
    let year = {
        let y = crate::providers::models::extract_4digit_year(&title);
        (!y.is_empty()).then_some(y)
    };
    let lower = title.to_ascii_lowercase();
    let episodic = lower.contains("season")
        || lower.contains("episode")
        || lower.contains("web series")
        || lower.contains("web-series")
        || parse_season_episode(&title).is_some()
        || parse_season_number(&title).is_some();
    // Cut at first tag boundary.
    let mut cut = title.len();
    for marker in [
        " (19",
        " (20",
        " (Season",
        " (season",
        " (S0",
        " (S1",
        " (S2",
        " (S3",
        " [",
        " {",
        " –",
        " —",
        " |",
        " Season",
        " season",
        " S0",
        " S1",
        " S2",
        " S3",
        " 480p",
        " 720p",
        " 1080p",
        " 2160p",
        " Hindi",
        " Dual",
        " Multi",
        " WEB",
        " BluRay",
        " HDTC",
        " HDCAM",
        " CAMRip",
        " HDRip",
        " Complete",
    ] {
        if let Some(pos) = title.find(marker)
            && pos > 0
            && pos < cut
        {
            cut = pos;
        }
    }
    let mut clean = title[..cut]
        .trim()
        .trim_end_matches(['-', '–', ':', '(', ' '])
        .to_string();
    // Keep Part identity when the cut removed it after the year.
    if !clean.to_ascii_lowercase().contains("part")
        && let Some(part) = find_part(&title)
    {
        clean = format!("{clean} Part {part}");
    }
    if clean.is_empty() {
        clean = title.clone();
    }
    (clean, year, episodic)
}

/// Keep `"Season N"` on a WP search result's CatalogItem title when the
/// post clearly covers ONE season (no multi-season range like "Season 1 – 2"
/// or "S01-S02" or "All Seasons"). Prevents a Season 3 post from matching
/// a Season 1 query when clean_post_title stripped "Season 3".
fn attach_single_season(base_title: String, raw_title: &str) -> String {
    if parse_season_number(&base_title).is_some() {
        return base_title;
    }
    let decoded = decode_entities(raw_title).to_ascii_lowercase();
    if decoded.contains("all seasons")
        || decoded.contains("complete seasons")
        || decoded.contains("seasons ")
    {
        return base_title;
    }
    let Some(sn) = parse_season_number(&decoded) else {
        return base_title;
    };
    // Detect season range right after "season N" or "sNN" (e.g. 1-2, 1 – 2,
    // 1 to 2, 1 & 2, 1, 2, s01-s02, s01-02).
    let has_range = |rest: &str| -> bool {
        let trimmed = rest.trim_start();
        for sep in ["-", "–", "—", "to ", "&", ","] {
            if let Some(after) = trimmed.strip_prefix(sep) {
                let a = after.trim_start();
                let a = a.strip_prefix('s').unwrap_or(a);
                if a.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    return true;
                }
            }
        }
        false
    };
    if let Some(pos) = decoded.find("season") {
        let after_kw = decoded[pos + 6..].trim_start_matches([' ', ':', '-']);
        let digits: String = after_kw
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() && has_range(&after_kw[digits.len()..]) {
            return base_title;
        }
    }
    let bytes = decoded.as_bytes();
    for i in 0..bytes.len().saturating_sub(1) {
        if bytes[i] == b's'
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes[i + 1].is_ascii_digit()
        {
            let mut end = i + 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end - (i + 1) <= 2
                && (end == bytes.len() || !bytes[end].is_ascii_alphanumeric())
                && has_range(&decoded[end..])
            {
                return base_title;
            }
        }
    }
    format!("{base_title} Season {sn}")
}

fn find_part(title: &str) -> Option<u32> {
    let lower = title.to_ascii_lowercase();
    let pos = lower.find("part ")?;
    lower[pos + 5..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()
}

/// Catalog validation without requiring WordPress markers:
/// HDHub4U's real catalog (new19.hdhub4u.cl, verified
/// 2026-12-31) is custom HTML with no wp-content/wp-json, so
/// the old check rejected it 100%. Structure decides instead:
/// >=3 distinct same-host post links whose text carries release
/// signal (quality + year/language/source). The parked SEO
/// page on hdhub4u.md/.fans has one external link and no
/// release links, so the gateway guard still rejects it.
fn is_catalog_html(base: &Url, html: &str) -> bool {
    if html.contains("wp-content") || html.contains("wp-json") {
        return true;
    }
    let doc = Html::parse_document(html);
    let mut seen: Vec<String> = Vec::new();
    for node in doc.select(&SEL_LINKS) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let Ok(url) = base.join(href) else { continue };
        if url.host_str() != base.host_str() {
            continue;
        }
        let path = url.path();
        if path.len() < 9
            || path.contains("/category/")
            || path.contains("/tag/")
            || path.contains("/page/")
            || path.contains("wp-")
            || seen.iter().any(|p| p == path)
        {
            continue;
        }
        let Some(text) = text_of(Some(node)).filter(|t| t.len() > 8) else {
            continue;
        };
        let release_signal = detect_quality(&text).is_some()
            && (!crate::providers::models::extract_4digit_year(&text).is_empty()
                || detect_language(&text).is_some()
                || parse_season_number(&text).is_some());
        if release_signal {
            seen.push(path.to_string());
            if seen.len() >= 3 {
                return true;
            }
        }
    }
    false
}

/// Post-page validation: WP markers, or an h1 plus mirror/
/// download structure (custom-theme post pages).
fn is_post_html(base: &Url, html: &str) -> bool {
    if html.contains("wp-content") || html.contains("wp-json") {
        return true;
    }
    let doc = Html::parse_document(html);
    let has_h1 = doc
        .select(&SEL_H1)
        .any(|n| text_of(Some(n)).is_some_and(|t| t.len() > 8));
    if !has_h1 {
        return false;
    }
    let mut mirrors = 0usize;
    for node in doc.select(&SEL_LINKS) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let label = text_of(Some(node)).unwrap_or_default();
        if is_mirror_link(href, &label) {
            mirrors += 1;
            if mirrors >= 1 {
                return true;
            }
        }
    }
    let _ = base;
    // No mirror yet (details-only page): release headings count.
    doc.select(&SEL_BLOCKS)
        .filter_map(|b| text_of(Some(b)))
        .filter(|t| context_signal(t))
        .count()
        >= 2
}

fn parse_pingora_search(base: &Url, text: &str) -> Result<Vec<CatalogItem>, WpError> {
    let json: serde_json::Value =
        serde_json::from_str(text).map_err(|e| WpError::Parse(e.to_string()))?;
    let Some(hits) = json.get("hits").and_then(|v| v.as_array()) else {
        return Err(WpError::Parse("pingora search: no hits".into()));
    };
    let mut items = Vec::new();
    for hit in hits {
        let Some(doc) = hit.get("document") else {
            continue;
        };
        let (Some(raw_title), Some(permalink)) = (
            doc.get("post_title").and_then(|v| v.as_str()),
            doc.get("permalink").and_then(|v| v.as_str()),
        ) else {
            continue;
        };
        // Absolute permalink, protocol-relative, or bare path:
        // join against the base instead of dropping relative hits.
        let Ok(url) = base.join(permalink.trim()) else {
            continue;
        };
        // Permalink host rotates (new17/new18/...); id is path only,
        // fetch_post re-bases onto the current working base.
        if !url.host_str().is_some_and(|h| h.contains("hdhub4u")) {
            continue;
        }
        if url.path() == "/" {
            continue;
        }
        let (base_title, year, episodic) = clean_post_title(raw_title);
        if base_title.is_empty() || items.iter().any(|i: &CatalogItem| i.id.value == url.path()) {
            continue;
        }
        let mut ids = crate::crosswalk::CanonicalIds::default();
        if let Some(imdb) = doc.get("imdb_id").and_then(|v| v.as_str())
            && imdb.starts_with("tt")
        {
            ids.imdb = Some(imdb.to_string());
        }
        items.push(CatalogItem {
            id: ProviderMediaId {
                provider: ProviderKind::HdHub4u,
                value: url.path().to_string(),
            },
            title: attach_single_season(base_title, raw_title),
            media_type: if episodic {
                MediaType::Series
            } else {
                MediaType::Movie
            },
            year,
            poster_url: doc
                .get("post_thumbnail")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            season_count: parse_season_number(raw_title),
            alt_titles: Vec::new(),
            ids,
        });
    }
    Ok(items)
}

fn parse_wp_search(
    kind: ProviderKind,
    base: &Url,
    text: &str,
) -> Result<Vec<CatalogItem>, WpError> {
    let json: serde_json::Value =
        serde_json::from_str(text).map_err(|e| WpError::Parse(e.to_string()))?;
    let Some(rows) = json.as_array() else {
        return Err(WpError::Parse("wp search not a list".into()));
    };
    let mut items = Vec::new();
    for row in rows {
        let (Some(raw_title), Some(raw_url)) = (
            row.get("title").and_then(|v| v.as_str()),
            row.get("url").and_then(|v| v.as_str()),
        ) else {
            continue;
        };
        let Ok(url) = Url::parse(raw_url) else {
            continue;
        };
        let _ = base;
        let (base_title, year, episodic) = clean_post_title(raw_title);
        if base_title.is_empty() {
            continue;
        }
        let title = attach_single_season(base_title, raw_title);
        items.push(CatalogItem {
            id: ProviderMediaId {
                provider: kind,
                value: url.path().to_string(),
            },
            title,
            media_type: if episodic {
                MediaType::Series
            } else {
                MediaType::Movie
            },
            year,
            poster_url: None,
            season_count: parse_season_number(raw_title),
            alt_titles: Vec::new(),
            ids: Default::default(),
        });
    }
    Ok(items)
}

fn parse_wp_posts(kind: ProviderKind, base: &Url, text: &str) -> Result<Vec<CatalogItem>, WpError> {
    let json: serde_json::Value =
        serde_json::from_str(text).map_err(|e| WpError::Parse(e.to_string()))?;
    let Some(rows) = json.as_array() else {
        return Err(WpError::Parse("wp posts not a list".into()));
    };
    let _ = base;
    let mut items = Vec::new();
    for row in rows {
        let (Some(raw_title), Some(raw_url)) = (
            row.pointer("/title/rendered").and_then(|v| v.as_str()),
            row.get("link").and_then(|v| v.as_str()),
        ) else {
            continue;
        };
        let Ok(url) = Url::parse(raw_url) else {
            continue;
        };
        let (base_title, year, episodic) = clean_post_title(raw_title);
        if base_title.is_empty() {
            continue;
        }
        let title = attach_single_season(base_title, raw_title);
        items.push(CatalogItem {
            id: ProviderMediaId {
                provider: kind,
                value: url.path().to_string(),
            },
            title,
            media_type: if episodic {
                MediaType::Series
            } else {
                MediaType::Movie
            },
            year,
            poster_url: None,
            season_count: parse_season_number(raw_title),
            alt_titles: Vec::new(),
            ids: Default::default(),
        });
    }
    Ok(items)
}

fn parse_html_search(kind: ProviderKind, base: &Url, html: &str) -> Vec<CatalogItem> {
    static SEL_CARD_LINKS: LazyLock<Selector> = LazyLock::new(|| {
        Selector::parse("li.thumb a[href], article a[href], main a[href], .recent-movies a[href]")
            .unwrap()
    });
    static SEL_IMG: LazyLock<Selector> = LazyLock::new(|| Selector::parse("img").unwrap());

    let doc = Html::parse_document(html);
    let mut items: Vec<CatalogItem> = Vec::new();
    let collect_from = |sel: &Selector, out: &mut Vec<CatalogItem>| {
        for node in doc.select(sel) {
            let Some(href) = node.value().attr("href") else {
                continue;
            };
            let Ok(url) = base.join(href) else { continue };
            if url.host_str() != base.host_str() {
                continue;
            }
            let path = url.path();
            if path == "/"
                || path.contains("/category/")
                || path.contains("/tag/")
                || path.contains("/page/")
                || path.contains("/search/")
                || path.contains("/feed/")
                || path.contains("wp-")
            {
                continue;
            }
            let raw_opt = text_of(Some(node))
                .filter(|t| t.len() > 8)
                .or_else(|| {
                    node.value()
                        .attr("aria-label")
                        .or_else(|| node.value().attr("title"))
                        .map(|s| decode_entities(s).trim().to_string())
                        .filter(|t| t.len() > 8)
                })
                .or_else(|| {
                    node.select(&SEL_IMG)
                        .next()
                        .and_then(|img| img.value().attr("alt"))
                        .map(|s| decode_entities(s).trim().to_string())
                        .filter(|t| t.len() > 8)
                });
            let Some(raw) = raw_opt else {
                continue;
            };
            if out.iter().any(|i: &CatalogItem| i.id.value == path) {
                continue;
            }
            let (base_title, year, episodic) = clean_post_title(&raw);
            if base_title.is_empty() {
                continue;
            }
            let title = attach_single_season(base_title, &raw);
            out.push(CatalogItem {
                id: ProviderMediaId {
                    provider: kind,
                    value: path.to_string(),
                },
                title,
                media_type: if episodic {
                    MediaType::Series
                } else {
                    MediaType::Movie
                },
                year,
                poster_url: None,
                season_count: parse_season_number(&raw),
                alt_titles: Vec::new(),
                ids: Default::default(),
            });
            if out.len() >= 20 {
                break;
            }
        }
    };
    collect_from(&SEL_CARD_LINKS, &mut items);
    if items.is_empty() {
        collect_from(&SEL_LINKS, &mut items);
    }
    items
}

fn parse_details(kind: ProviderKind, id: &str, html: &str) -> Result<MediaDetails, WpError> {
    let doc = Html::parse_document(html);
    let raw_title = doc
        .select(&SEL_H1)
        .find_map(|n| text_of(Some(n)))
        .filter(|t| !t.is_empty())
        .or_else(|| {
            doc.select(&SEL_OG_TITLE)
                .next()
                .and_then(|n| n.value().attr("content"))
                .map(str::to_string)
        })
        .ok_or_else(|| WpError::Parse("title missing".into()))?;
    let (title, year, episodic) = clean_post_title(&raw_title);
    let poster_url = doc
        .select(&SEL_OG_IMAGE)
        .next()
        .and_then(|n| n.value().attr("content"))
        .map(str::to_string);
    let page_text = doc.root_element().text().collect::<Vec<_>>().join(" ");
    let year = year.or_else(|| {
        info_field(&page_text, "Released Year:")
            .or_else(|| info_field(&page_text, "Release Year:"))
            .map(|v| crate::providers::models::extract_4digit_year(&v))
            .filter(|y| !y.is_empty())
    });
    let genres = info_field(&page_text, "Genres:")
        .map(|g| {
            g.split(['|', ','])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s.len() < 30)
                .collect()
        })
        .unwrap_or_default();
    let audios = info_field(&page_text, "Language:").and_then(|v| detect_language(&v));
    let description =
        info_field(&page_text, "Storyline").map(|s| s.chars().take(600).collect::<String>());
    // Seasons/episodes from release headings.
    let mut seasons_map: BTreeMap<usize, BTreeMap<usize, Episode>> = BTreeMap::new();
    for block in doc.select(&SEL_BLOCKS) {
        let Some(text) = text_of(Some(block)) else {
            continue;
        };
        if let Some((season, episode)) = parse_season_episode(&text) {
            seasons_map
                .entry(season)
                .or_default()
                .entry(episode)
                .or_insert(Episode {
                    season,
                    number: episode,
                    title: None,
                    overview: None,
                });
        } else if let Some(season) = parse_season_number(&text)
            && episodic
        {
            seasons_map.entry(season).or_default();
        }
        if let Some((season, last)) = parse_episode_range(&text) {
            for ep in 1..=last.min(200) {
                seasons_map
                    .entry(season)
                    .or_default()
                    .entry(ep)
                    .or_insert(Episode {
                        season,
                        number: ep,
                        title: None,
                        overview: None,
                    });
            }
        }
    }
    let seasons = seasons_map
        .into_iter()
        .map(|(number, episodes)| Season {
            number,
            episodes: episodes.into_values().collect(),
        })
        .collect::<Vec<_>>();
    Ok(MediaDetails {
        id: ProviderMediaId {
            provider: kind,
            value: id.to_string(),
        },
        title,
        media_type: if episodic || !seasons.is_empty() {
            MediaType::Series
        } else {
            MediaType::Movie
        },
        year,
        description,
        tagline: None,
        imdb_rating: None,
        director: info_field(&page_text, "Director:"),
        stars: info_field(&page_text, "Stars:"),
        prints: None,
        audios,
        poster_url,
        duration: None,
        genres,
        seasons,
        dubs: vec![],
        alt_titles: Vec::new(),
        ids: Default::default(),
    })
}

fn info_field(text: &str, label: &str) -> Option<String> {
    let pos = text.find(label)?;
    let rest = &text[pos + label.len()..];
    let value: String = rest
        .split_whitespace()
        .take(12)
        .collect::<Vec<_>>()
        .join(" ");
    let value = value
        .trim()
        .trim_matches(['-', '–', ':'])
        .trim()
        .to_string();
    (!value.is_empty()).then_some(value)
}

/// Release headings (h2-h6/p) carry quality/size/language; the
/// download links under each heading are its mirrors. Zips are
/// excluded; season-pack folders on browsable hosts are kept
/// for series (exact episode extracted at resolve, pack size
/// never shown as episode size); single-episode folders kept.

/// Does this block carry release signal (quality / SxxExx /
/// language / size / codec)? Pure download prose ("Download
/// links below", "Click here to download") carries none and
/// must never wipe the heading context (phase 5).
fn context_signal(text: &str) -> bool {
    detect_quality(text).is_some()
        || parse_season_episode(text).is_some()
        // HDHub4U series headings are bare "EPiSODE 5" lines:
        // without this the heading was dropped as prose and the
        // Drive/Instant/WATCH mirrors under it never matched the
        // exact episode (dead-Best fix).
        || (text.split_whitespace().count() <= 8
            && (parse_episode_label(text).is_some()
                || parse_season_number(text).is_some()))
        || detect_language(text).is_some()
        || parse_size_in(text).is_some()
        || detect_codec(text).is_some()
}

/// Accumulate heading context instead of replacing it wholesale
/// (phase 5): download prose keeps the old context, a partial
/// heading ("S01E05", "[1GB]", "Hindi") adds to it, and a full
/// new release heading (quality + language/size/SxxExx) or a
/// contradicting quality/SxxExx replaces it so the previous
/// release's language/episode cannot carry over.
fn merge_context(old: &str, new: &str) -> String {
    if !context_signal(new) {
        return old.to_string();
    }
    if old.is_empty() {
        return new.to_string();
    }
    let new_full = detect_quality(new).is_some()
        && (detect_language(new).is_some()
            || parse_size_in(new).is_some()
            || parse_season_episode(new).is_some());
    if new_full {
        return new.to_string();
    }
    if let (Some(a), Some(b)) = (detect_quality(old), detect_quality(new))
        && a != b
    {
        return new.to_string();
    }
    if let (Some(a), Some(b)) = (parse_season_episode(old), parse_season_episode(new))
        && a != b
    {
        return new.to_string();
    }
    // A new EPiSODE heading replaces the old episode context:
    // accumulating "EPiSODE 4 EPiSODE 5" would keep matching ep4
    // mirrors for an ep5 request via the first label found.
    if let (Some(a), Some(b)) = (parse_episode_label(old), parse_episode_label(new))
        && a != b
    {
        // Keep quality/language signal from the old context when
        // the new heading is a bare episode line.
        let mut kept = String::new();
        if let Some(q) = detect_quality(old) {
            kept.push_str(&q);
            kept.push(' ');
        }
        if let Some(l) = detect_language(old) {
            kept.push_str(&l);
            kept.push(' ');
        }
        return format!("{kept}{new}");
    }
    format!("{old} {new}")
}

pub fn parse_releases(
    kind: ProviderKind,
    html: &str,
    season: usize,
    episode: usize,
) -> Vec<Release> {
    let doc = Html::parse_document(html);
    let raw_title = doc
        .select(&SEL_H1)
        .find_map(|n| text_of(Some(n)))
        .unwrap_or_default();
    // Page-title language only from tags, never title words:
    // "Hindi Medium (2017) 1080p" is not Hindi audio.
    let page_language = crate::providers::language::detect_language_excluding_title(
        &raw_title,
        &clean_post_title(&raw_title).0,
    );
    let page_season = parse_season_number(&raw_title);
    let mut grouped: HashMap<String, Release> = HashMap::new();
    let mut context = String::new();

    for block in doc.select(&SEL_BLOCKS) {
        let Some(text) = text_of(Some(block)) else {
            continue;
        };
        let links: Vec<(String, String)> = block
            .select(&SEL_LINKS)
            .filter_map(|a| {
                let href = a.value().attr("href")?;
                if !href.starts_with("https://") {
                    return None;
                }
                Some((href.to_string(), text_of(Some(a)).unwrap_or_default()))
            })
            .collect();
        let mirror_links: Vec<&(String, String)> = links
            .iter()
            .filter(|(href, label)| is_mirror_link(href, label))
            .collect();
        if mirror_links.is_empty() {
            // Heading/context line for the links that follow.
            // Accumulate: download prose must not wipe a real
            // heading (phase 5).
            context = merge_context(&context, &text);
            continue;
        }
        // A heading that itself contains the mirror link is
        // context too (phase 5): "<h5>1080p Hindi [2GB]
        // <a>Download</a></h5>" — the quality/language/size live
        // in the block text, not the link label, and previously
        // the previous heading's context carried over instead.
        {
            let mut heading = text.clone();
            for (_, label) in &links {
                if !label.is_empty()
                    && let Some(pos) = heading.find(label.as_str())
                {
                    heading.replace_range(pos..pos + label.len(), " ");
                }
            }
            let heading = heading.split_whitespace().collect::<Vec<_>>().join(" ");
            if context_signal(&heading) {
                context = merge_context(&context, &heading);
            }
        }
        for (href, label) in mirror_links {
            let label_lower = label.to_ascii_lowercase();
            // Zips always dropped. Season-pack folders kept only
            // for a series request on a browsable folder host
            // (hubcloud/gdflix/driveseed): the exact episode is
            // extracted at resolve, else that mirror fails
            // (phase 5). A pack for a movie request is useless.
            // BollyFlix fxlinks folder under a season heading:
            // the folder holds the season's episodes, so keep it
            // as a pack mirror — resolve proves the exact episode
            // inside or fails that mirror (never first file).
            let fxlinks_season_folder = season > 0
                && Url::parse(href)
                    .ok()
                    .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                    .is_some_and(|h| h.contains("fxlinks."))
                && parse_season_number(&context) == Some(season)
                && parse_season_episode(label).is_none()
                && parse_episode_label(label).is_none();
            let pack = hubcloud::is_season_pack_label(label)
                || hubcloud::is_season_pack_label(&context)
                || fxlinks_season_folder;
            if label_lower.contains("zip")
                || href
                    .to_ascii_lowercase()
                    .split(['?', '#'])
                    .next()
                    .is_some_and(|path| path.ends_with(".zip"))
            {
                continue;
            }
            if pack && (season == 0 || !hubcloud::is_browsable_folder_host(href)) {
                continue;
            }
            let hay = format!("{context} {label}");
            // Label wins over heading context: a "Complete
            // Season 2" link under a Season 1 heading is Season
            // 2, and a 720p link under a 1080p heading is 720p.
            let quality = detect_quality(label).or_else(|| detect_quality(&context));
            if quality.is_none() && season == 0 {
                continue;
            }
            let parsed_se = parse_season_episode(label).or_else(|| parse_season_episode(&context));
            let link_season = parsed_se
                .map(|v| v.0)
                .or_else(|| parse_season_number(label))
                .or_else(|| parse_season_number(&context))
                .or(page_season);
            if season > 0 {
                // Series: exact episode link, single-episode
                // folder, or season-pack folder — each only for
                // the requested season. Packs prove the exact
                // episode at resolve time, never here.
                let single =
                    label_lower.contains("single episode") || label_lower.contains("single ep");
                let exact = parsed_se == Some((season, episode))
                    || (parse_episode_label(label).or_else(|| parse_episode_label(&context))
                        == Some(episode)
                        && link_season.is_none_or(|s| s == season));
                if pack {
                    if link_season.is_some_and(|s| s != season) {
                        continue;
                    }
                } else if !exact && !single {
                    continue;
                } else if single && link_season.is_some_and(|s| s != season) {
                    continue;
                }
            }
            // Pack size is the whole season, never the episode's.
            let size = if pack {
                None
            } else {
                parse_size_in(label).or_else(|| parse_size_in(&context))
            };
            let language = detect_language(label)
                .or_else(|| detect_language(&context))
                .or_else(|| page_language.clone());
            let filename = if context.is_empty() {
                label.clone()
            } else {
                context.clone()
            };
            // Grouping key (phase 3): quality|size|language alone
            // collapsed distinct encodes (x264 vs x265, different
            // headings) that happen to share a rounded size into
            // one row, losing an option and mixing mirrors. The
            // heading context + codec distinguish real releases;
            // mirrors under one heading still group together.
            // No heading: fall back to the old key so bare mirror
            // links for one release do not split apart.
            let context_key = context
                .to_ascii_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let key = format!(
                "{}|{}|{}|{}|{}",
                quality.clone().unwrap_or_default(),
                size.map(|s| s.to_string()).unwrap_or_default(),
                language.clone().unwrap_or_default(),
                detect_codec(&hay).unwrap_or_default(),
                context_key
            );
            let release = grouped.entry(key).or_insert_with(|| Release {
                provider: kind,
                quality: quality.clone(),
                codec: detect_codec(&hay),
                language: language.clone(),
                size_bytes: size,
                season: if season > 0 { Some(season) } else { None },
                episode: if season > 0 { Some(episode) } else { None },
                filename: filename.clone(),
                mirrors: Vec::new(),
                resource_id: None,
                file_idx: None,
                seeders: None,
            });
            if release.size_bytes.is_none() {
                release.size_bytes = size;
            }
            if !release.mirrors.iter().any(|m| &m.resolver_url == href) {
                release.mirrors.push(SourceMirror {
                    label: if pack && !hubcloud::is_season_pack_label(label) {
                        format!("Complete Season {season} - {label}")
                    } else if label.is_empty() {
                        "Source".into()
                    } else {
                        label.clone()
                    },
                    resolver_url: href.clone(),
                    headers: Vec::new(),
                    direct_file: is_media_url(href),
                });
            }
        }
    }
    let mut releases: Vec<Release> = grouped.into_values().collect();
    releases.sort_by(|a, b| {
        b.resolution_u64()
            .cmp(&a.resolution_u64())
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
    });
    releases
}

fn is_mirror_link(href: &str, label: &str) -> bool {
    let host = Url::parse(href)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();
    const HOSTS: &[&str] = &[
        "hubcloud.",
        "hubdrive.",
        "gdflix.",
        "driveseed.",
        "driveleech.",
        "greenmotors.",
        "greenmountmotors.",
        "mdrive.",
        "pixeldrain.",
        "drive.google.",
        "gofile.",
        "mega.",
        "mediafire.",
        "filepress.",
        "fastdl.",
        "fastdlserver.",
        "fxlinks.",
        "gdtot.",
        "sharer.",
        "vcloud.",
        "hubcdn.",
    ];
    if HOSTS.iter().any(|h| host.contains(h)) {
        return true;
    }
    let label_lower = label.to_ascii_lowercase();
    (label_lower.contains("download") || detect_quality(label).is_some())
        && !host.contains("imdb.")
        && !host.contains("youtube.")
        && !host.contains("telegram.")
        && is_media_url(href)
}

fn is_media_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or_default();
    [".mkv", ".mp4", ".m3u8", ".mpd", ".avi", ".mov", ".webm"]
        .iter()
        .any(|ext| path.ends_with(ext))
        || lower.contains("googleusercontent.com")
        || lower.contains("googlevideo.com")
}

fn extract_redirect_targets(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    for marker in [
        "url=",
        "window.location",
        "location.href",
        "location.replace",
    ] {
        let mut start = 0;
        while let Some(pos) = lower[start..].find(marker) {
            let at = start + pos + marker.len();
            let rest = &html[at..];
            if let Some(http) = rest.find("https://") {
                let tail = &rest[http..];
                let end = tail.find(['"', '\'', '<', ' ', ')']).unwrap_or(tail.len());
                let target = &tail[..end];
                if target.len() > 12 && !out.iter().any(|t: &String| t == target) {
                    out.push(target.to_string());
                }
            }
            start = at;
            if out.len() >= 6 {
                return out;
            }
        }
    }
    out
}

pub fn parse_season_episode(value: &str) -> Option<(usize, usize)> {
    let upper = value.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    for index in 0..bytes.len().saturating_sub(4) {
        if bytes[index] != b'S' {
            continue;
        }
        let Some(season_end) = bytes[index + 1..]
            .iter()
            .position(|b| !b.is_ascii_digit())
            .map(|o| index + 1 + o)
        else {
            continue;
        };
        if season_end == index + 1 || bytes.get(season_end) != Some(&b'E') {
            continue;
        }
        let episode_end = bytes[season_end + 1..]
            .iter()
            .position(|b| !b.is_ascii_digit())
            .map(|o| season_end + 1 + o)
            .unwrap_or(bytes.len());
        if episode_end == season_end + 1 {
            continue;
        }
        if let (Ok(s), Ok(e)) = (
            upper[index + 1..season_end].parse(),
            upper[season_end + 1..episode_end].parse(),
        ) {
            return Some((s, e));
        }
    }
    None
}

/// "Episode 5" / "EP05" / "Ep. 5" labels (no season in label).
fn parse_episode_label(value: &str) -> Option<usize> {
    let lower = value.to_ascii_lowercase();
    for marker in ["episode ", "episode-", "ep.", "ep ", "ep0", "ep1", "ep2"] {
        if let Some(pos) = lower.find(marker) {
            let rest = &lower[pos + marker.len()..];
            let digits: String = rest
                .trim_start_matches([' ', ':', '-'])
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if marker.starts_with("ep0") || marker.starts_with("ep1") || marker.starts_with("ep2") {
                let full = format!("{}{}", &marker[2..], digits);
                if let Ok(n) = full.parse() {
                    return Some(n);
                }
            } else if let Ok(n) = digits.parse() {
                return Some(n);
            }
        }
    }
    None
}

fn parse_season_number(value: &str) -> Option<usize> {
    let lower = value.to_ascii_lowercase();
    if let Some(pos) = lower.find("season") {
        if let Ok(n) = lower[pos + 6..]
            .trim_start_matches([' ', ':', '-'])
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<usize>()
        {
            if n > 0 {
                return Some(n);
            }
        }
    }
    let bytes = lower.as_bytes();
    for i in 0..bytes.len().saturating_sub(1) {
        if bytes[i] == b's'
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes[i + 1].is_ascii_digit()
        {
            let mut end = i + 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let digits = end - (i + 1);
            let next_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
            if digits <= 2 && next_ok {
                if let Ok(n) = lower[i + 1..end].parse::<usize>() {
                    if n > 0 && n <= 30 {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

fn parse_episode_range(value: &str) -> Option<(usize, usize)> {
    let season = parse_season_number(value)?;
    let lower = value.to_ascii_lowercase();
    for marker in [
        "episode 1-",
        "episodes 1-",
        "ep 1-",
        "ep01-",
        "e01-e",
        "1 to ",
    ] {
        if let Some(pos) = lower.find(marker)
            && let Ok(last) = lower[pos + marker.len()..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<usize>()
            && last > 0
        {
            return Some((season, last));
        }
    }
    None
}

fn detect_quality(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    for (tokens, label) in [
        (&["4320p", "8k"][..], "4320p"),
        (&["2160p"][..], "2160p"),
        (&["1440p"][..], "1440p"),
        (&["1080p", "fhd"][..], "1080p"),
        (&["720p"][..], "720p"),
        (&["576p"][..], "576p"),
        (&["480p"][..], "480p"),
        (&["360p"][..], "360p"),
    ] {
        if tokens.iter().any(|t| token_present(&lower, t)) {
            return Some(label.to_string());
        }
    }
    for (tokens, label) in [
        (&["2160", "4k", "uhd"][..], "2160p"),
        (&["1080"][..], "1080p"),
        (&["720"][..], "720p"),
        (&["480"][..], "480p"),
        (&["360"][..], "360p"),
    ] {
        if tokens.iter().any(|t| token_present(&lower, t)) {
            return Some(label.to_string());
        }
    }
    None
}

fn detect_codec(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    for (tokens, label) in [
        (&["av1"][..], "AV1"),
        (&["h265", "h.265", "x265", "hevc"][..], "HEVC"),
        (&["h264", "h.264", "x264"][..], "H.264"),
        (&["remux"][..], "REMUX"),
    ] {
        if tokens.iter().any(|t| token_present(&lower, t)) {
            return Some(label.to_string());
        }
    }
    None
}

/// Named languages only, token-boundary (user rule: no multi/dual
/// labels; Hindi named or it isn't claimed).
pub fn detect_language(value: &str) -> Option<String> {
    // Shared signal precision (phase 1): ENG/Hindi SUB scrubbed
    // before matching, [HI]/Hinglish/JAP named, no multi/dual
    // labels, no bare flags on page titles (origin decoration).
    crate::providers::language::detect_language_label(value, false, ", ")
}

fn token_present(lower: &str, token: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = lower[start..].find(token) {
        let at = start + pos;
        let prev_ok = at == 0
            || lower[..at]
                .chars()
                .last()
                .is_none_or(|c| !c.is_alphanumeric());
        let end = at + token.len();
        let next_ok = end >= lower.len()
            || lower[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric());
        if prev_ok && next_ok {
            return true;
        }
        start = at + token.len().max(1);
    }
    false
}

fn parse_size_in(text: &str) -> Option<u64> {
    // "[590MB]", "[1.5GB]", "[280MB/E]" shapes.
    let cleaned = text.replace(['[', ']', '(', ')', '/'], " ");
    crate::providers::models::parse_size_bytes(&cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_classification_distinguishes_blocked_ratelimit_gateway() {
        use reqwest::StatusCode;
        assert!(classify_status(StatusCode::OK, None).is_none());
        assert!(matches!(
            classify_status(StatusCode::FORBIDDEN, None),
            Some(WpError::Blocked(_))
        ));
        assert!(matches!(
            classify_status(StatusCode::TOO_MANY_REQUESTS, Some(30)),
            Some(WpError::RateLimited(Some(30)))
        ));
        let gw = classify_status(StatusCode::BAD_GATEWAY, None).unwrap();
        assert!(matches!(gw, WpError::Gateway(_)) && gw.is_transient());
        assert!(!WpError::Blocked("x".into()).is_transient());
        assert!(!WpError::RateLimited(None).is_transient());
        // Mapping keeps the classes distinct for the router/UI.
        assert!(matches!(
            ProviderError::from(WpError::RateLimited(Some(5))),
            ProviderError::RateLimited(Some(5))
        ));
    }

    // Preview #139: Html (non-Send) held across await broke Tauri /
    // tokio::spawn. These futures must stay Send.
    #[test]
    fn provider_futures_are_send() {
        fn assert_send<T: Send>(_: T) {}
        let client = WpClient::new(MOVIESDRIVE);
        let release = Release {
            provider: ProviderKind::MoviesDrive,
            filename: String::new(),
            quality: None,
            codec: None,
            language: None,
            size_bytes: None,
            season: None,
            episode: None,
            mirrors: Vec::new(),
            resource_id: None,
            file_idx: None,
            seeders: None,
        };
        assert_send(client.search("x"));
        assert_send(client.resolve_release(&release, ResolutionIntent::Playback));
        assert_send(client.resolve_host_page(
            "https://example.com/",
            &release,
            ResolutionIntent::Playback,
            0,
            false,
        ));
    }

    const MOVIE_HTML: &str = r#"<html><head><meta property="og:image" content="https://img.example/p.jpg"></head><body>
    <h1>Download Dune: Part Two (2024) AMZN WEB-DL Dual Audio {Hindi Dubbed + English} 480p [590MB] | 720p [1.5GB]</h1>
    <p><strong>Language:</strong> Hindi DD5.1 + English</p>
    <h5>Dune: Part Two (2024) {Hindi-English} 480p AMZN WEB-DL [590MB]</h5>
    <h5><a href="https://mdrive.lol/file/abc">480p [590MB]</a></h5>
    <h5>Dune: Part Two (2024) [Hindi + English] 1080p WEB-DL HEVC [2.2GB]</h5>
    <h5><a href="https://hubcloud.ist/drive/xyz">1080p [2.2GB]</a></h5>
    <h5><a href="https://hubcloud.ist/drive/zip1">1080p Zip [9GB]</a></h5>
    </body></html>"#;

    const SERIES_HTML: &str = r#"<html><body>
    <h1>Download Dune: Prophecy (2024) Season 1 Complete Dual-Audio {Hindi-English} WEB-DL</h1>
    <h5>Download Dune: Prophecy (Season 1) Hindi Dubbed 480p WEB-DL [280MB/E]</h5>
    <h5><a href="https://hubcloud.ist/drive/folder480">480p Single Episode</a></h5>
    <h5><a href="https://hubcloud.ist/drive/zip480">480p Zip [1.4GB]</a></h5>
    <h5>Download Dune: Prophecy (Season 1) Hindi Dubbed 1080p WEB-DL [1GB/E]</h5>
    <h5><a href="https://gdflix.io/file/abc">1080p Single Episode</a></h5>
    </body></html>"#;

    #[test]
    fn cleans_post_titles_keeping_part() {
        let (t, y, ep) = clean_post_title(
            "Download Dune: Part Two (2024) AMZN WEB-DL Dual Audio {Hindi + English} 480p",
        );
        assert_eq!(t, "Dune: Part Two");
        assert_eq!(y.as_deref(), Some("2024"));
        assert!(!ep);
        let (t, _, ep) = clean_post_title("Download Kaguya-sama Season 2 Hindi + Japanese 720p");
        assert_eq!(t, "Kaguya-sama");
        assert!(ep);
    }

    #[test]
    fn parses_movie_releases_no_zip() {
        let rels = parse_releases(ProviderKind::MoviesDrive, MOVIE_HTML, 0, 0);
        assert_eq!(rels.len(), 2);
        assert_eq!(rels[0].quality.as_deref(), Some("1080p"));
        assert_eq!(rels[0].language.as_deref(), Some("Hindi, English"));
        assert!(rels[0].size_bytes.unwrap() > 2_000_000_000);
        assert_eq!(rels[1].quality.as_deref(), Some("480p"));
    }

    #[test]
    fn same_quality_size_language_distinct_encodes_do_not_collapse() {
        // Phase 3: quality|size|language grouping merged these two
        // 1080p Hindi encodes (same rounded size) into one row.
        let html = r#"<html><body>
        <h1>Download Movie (2024) Hindi 1080p</h1>
        <h5>Movie (2024) Hindi 1080p WEB-DL x264 [2GB]</h5>
        <h5><a href="https://hubcloud.ist/drive/aaa">1080p [2GB]</a></h5>
        <h5>Movie (2024) Hindi 1080p WEB-DL HEVC x265 [2GB]</h5>
        <h5><a href="https://gdflix.io/file/bbb">1080p [2GB]</a></h5>
        <h5><a href="https://hubdrive.example/file/ccc">1080p [2GB]</a></h5>
        </body></html>"#;
        let rels = parse_releases(ProviderKind::MoviesDrive, html, 0, 0);
        assert_eq!(rels.len(), 2, "distinct encodes stay separate: {rels:?}");
        // Mirrors under one heading still group into that release.
        assert!(rels.iter().any(|r| r.mirrors.len() == 2));
        assert!(rels.iter().any(|r| r.mirrors.len() == 1));
    }

    #[test]
    fn heading_context_accumulates_and_download_prose_does_not_wipe() {
        // Phase 5: "Download links below" used to replace the
        // 1080p Hindi heading; a heading containing the link
        // never became context at all.
        let html = r#"<html><body>
        <h1>Download Show Season 1 Hindi 720p</h1>
        <h5>Show S01E03 Hindi 1080p WEB-DL [1.2GB]</h5>
        <p>Download links are given below, click to download</p>
        <p><a href="https://hubcloud.ist/drive/e3">Download</a></p>
        <h5>Show S01E03 English 720p [600MB] <a href="https://gdflix.io/file/e3en">Download</a></h5>
        </body></html>"#;
        let rels = parse_releases(ProviderKind::MoviesDrive, html, 1, 3);
        assert_eq!(rels.len(), 2, "{rels:?}");
        let hindi = rels
            .iter()
            .find(|r| r.language.as_deref() == Some("Hindi"))
            .expect("Hindi heading survives download prose");
        assert_eq!(hindi.quality.as_deref(), Some("1080p"));
        assert!(hindi.size_bytes.unwrap() > 1_000_000_000);
        // Heading-with-link becomes its own context, no carryover.
        let english = rels
            .iter()
            .find(|r| r.language.as_deref() == Some("English"))
            .expect("heading-with-link context");
        assert_eq!(english.quality.as_deref(), Some("720p"));
    }

    #[test]
    fn season_pack_folder_kept_browsable_only_no_pack_size() {
        let html = r#"<html><body>
        <h1>Download Show Season 1 Hindi 1080p</h1>
        <h5>Show Season 1 Hindi 1080p WEB-DL</h5>
        <h5><a href="https://hubcloud.ist/drive/pack1">Complete Season 1 1080p [12GB]</a></h5>
        <h5><a href="https://gdflix.io/folder/pack1">Season Pack 1080p [12GB]</a></h5>
        <h5><a href="https://pixeldrain.com/u/pack1">Complete Season 1 1080p [12GB]</a></h5>
        <h5><a href="https://hubcloud.ist/drive/pack.zip">Complete Season 1 Zip [12GB]</a></h5>
        <h5><a href="https://driveseed.example/folder/pack2">Complete Season 2 1080p [12GB]</a></h5>
        </body></html>"#;
        let rels = parse_releases(ProviderKind::MoviesDrive, html, 1, 3);
        assert_eq!(rels.len(), 1, "{rels:?}");
        assert_eq!(rels[0].mirrors.len(), 2, "hubcloud+gdflix packs only");
        assert_eq!(rels[0].size_bytes, None, "pack size is not episode size");
        assert_eq!(rels[0].season, Some(1));
        assert_eq!(rels[0].episode, Some(3));
        // Movie request: packs are useless and dropped.
        assert!(parse_releases(ProviderKind::MoviesDrive, html, 0, 0).is_empty());
    }

    #[test]
    fn parses_series_single_episode_only() {
        let rels = parse_releases(ProviderKind::MoviesDrive, SERIES_HTML, 1, 3);
        assert_eq!(rels.len(), 2);
        assert!(
            rels.iter()
                .all(|r| r.season == Some(1) && r.episode == Some(3))
        );
        assert!(rels.iter().all(|r| r.language.as_deref() == Some("Hindi")));
        // Wrong season folder must not leak.
        assert!(parse_releases(ProviderKind::MoviesDrive, SERIES_HTML, 2, 1).is_empty());
    }

    #[test]
    fn language_named_only_no_multi_dual() {
        assert_eq!(detect_language("Dual Audio Multi"), None);
        assert_eq!(detect_language("Shining Ben 10"), None);
        assert_eq!(
            detect_language("[HIN] + JAP").as_deref(),
            Some("Hindi, Japanese")
        );
        // Phase 1: subtitle scrub, [HI]/Hinglish, no bare flags.
        assert_eq!(detect_language("Show ENG SUB 1080p"), None);
        assert_eq!(detect_language("Show Hindi Sub 1080p"), None);
        assert_eq!(
            detect_language("Show Hindi Audio ENG SUB").as_deref(),
            Some("Hindi")
        );
        assert_eq!(detect_language("Show [HI] 1080p").as_deref(), Some("Hindi"));
        assert_eq!(
            detect_language("Show Hinglish 1080p").as_deref(),
            Some("Hindi")
        );
        assert_eq!(detect_language("Show 🇮🇳 1080p"), None);
    }

    #[test]
    fn wp_search_json_parses() {
        let base = Url::parse("https://new8.moviesdrive.cyou/").unwrap();
        let items = parse_wp_search(
            ProviderKind::MoviesDrive,
            &base,
            r#"[{"title":"Dune: Part Two (2024) Dual Audio {Hindi-English} 480p","url":"https://new8.moviesdrive.cyou/dune-part-two-2024/"}]"#,
        )
        .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Dune: Part Two");
        assert_eq!(items[0].id.value, "/dune-part-two-2024/");
    }

    #[tokio::test]
    #[ignore = "live network probe"]
    async fn live_moviesdrive_search_details_releases() {
        let client = WpClient::new(MOVIESDRIVE);
        for base in client.bases().await {
            let mut url = base.join("wp-json/wp/v2/search").unwrap();
            url.query_pairs_mut().append_pair("search", "Dune");
            match client.fetch_text(url).await {
                Ok(text) => println!("base {base} OK {} bytes", text.len()),
                Err(e) => println!("base {base} ERR {e}"),
            }
        }
        let items = client.search("Dune Part Two").await.expect("live search");
        println!(
            "search: {:?}",
            items
                .iter()
                .map(|i| (&i.title, &i.id.value))
                .collect::<Vec<_>>()
        );
        assert!(!items.is_empty());
        let first = &items[0];
        let details = client.details(&first.id.value).await.expect("live details");
        println!("details: {} {:?}", details.title, details.year);
        let rels = client
            .releases(&first.id.value, 0, 0)
            .await
            .expect("live releases");
        println!(
            "releases: {:?}",
            rels.iter()
                .map(|r| (&r.quality, &r.language, r.size_bytes, r.mirrors.len()))
                .collect::<Vec<_>>()
        );
        if let Some(rel) = rels
            .iter()
            .find(|r| r.quality.as_deref() == Some("480p"))
            .or(rels.first())
        {
            match client
                .resolve_release(rel, ResolutionIntent::Playback)
                .await
            {
                Ok(src) => println!(
                    "resolved: {} {}",
                    src.source_label,
                    &src.url[..src.url.len().min(80)]
                ),
                Err(e) => println!("resolve failed (mirror may be dead): {e}"),
            }
        }
    }

    #[test]
    fn parses_hdhub4u_style_releases() {
        let html = r#"<html><body>
        <h1>Jujutsu Kaisen Season 2 Hindi + English + Jap 720p [350MB/E]</h1>
        <h3>720p HEVC [350MB/E] Hindi English Japanese</h3>
        <p><a href="https://hubcloud.ist/drive/jjk720">Download 720p</a></p>
        <h3>1080p [900MB/E] Hindi English Japanese</h3>
        <p><a href="https://hubdrive.example/file/jjk1080">Download 1080p</a></p>
        </body></html>"#;
        let rels = parse_releases(ProviderKind::HdHub4u, html, 2, 5);
        // No single-episode marker: folder-less links are not
        // claimed as the exact episode.
        assert!(rels.is_empty());
        let ep_html = html.replace("Download 720p", "Episode 5 - 720p");
        let ep = parse_releases(ProviderKind::HdHub4u, &ep_html, 2, 5);
        assert_eq!(ep.len(), 1);
        assert_eq!(ep[0].quality.as_deref(), Some("720p"));
        let movie = parse_releases(ProviderKind::HdHub4u, html, 0, 0);
        assert_eq!(movie.len(), 2);
        assert_eq!(
            movie[0].language.as_deref(),
            Some("Hindi, English, Japanese")
        );
    }

    #[tokio::test]
    #[ignore = "live network probe"]
    async fn live_hdhub4u_search() {
        let client = WpClient::new(HDHUB4U);
        let items = client.search("Dune").await.expect("live search");
        println!("hdhub4u: {:?}", items.len());
        assert!(!items.is_empty());
    }

    #[test]
    fn parses_uhdmovies_remux_releases() {
        let html = r#"<html><body>
        <h1>Dune Part Two 2024 2160p UHD BluRay REMUX Hindi English</h1>
        <h3>2160p REMUX [42GB] Hindi English</h3>
        <p><a href="https://driveseed.example/file/abc">Download 2160p</a></p>
        <h3>1080p 10Bit [6GB] Hindi English</h3>
        <p><a href="https://gdflix.io/file/def">Download 1080p</a></p>
        </body></html>"#;
        let rels = parse_releases(ProviderKind::UhdMovies, html, 0, 0);
        assert_eq!(rels.len(), 2);
        assert_eq!(rels[0].quality.as_deref(), Some("2160p"));
        assert!(rels[0].size_bytes.unwrap() > 40_000_000_000);
        assert_eq!(rels[0].language.as_deref(), Some("Hindi, English"));
    }

    #[tokio::test]
    #[ignore = "live network probe"]
    async fn live_uhdmovies_search() {
        let client = WpClient::new(UHDMOVIES);
        let items = client.search("Dune").await.expect("live search");
        println!("uhdmovies: {:?}", items.len());
        assert!(!items.is_empty());
    }

    #[test]
    fn pingora_search_parses_hits_and_fxlinks_is_mirror() {
        let json = r#"{"found":1,"hits":[{"document":{"post_title":"Dune (2021) BluRay Hindi 1080p","permalink":"https://new17.hdhub4u.cl/dune-2021-bluray-hindi/","post_thumbnail":"https://image.tmdb.org/t/p/w400/x.jpg","imdb_id":"tt1160419"}}]}"#;
        let base = Url::parse("https://new19.hdhub4u.cl/").unwrap();
        let items = parse_pingora_search(&base, json).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id.value, "/dune-2021-bluray-hindi/");
        assert_eq!(items[0].ids.imdb.as_deref(), Some("tt1160419"));
        assert!(items[0].poster_url.is_some());
        assert!(parse_pingora_search(&base, "{}").is_err());
        // Relative + protocol-relative permalinks join the base
        // instead of being dropped (live-proven dead hits).
        let rel = r#"{"hits":[
          {"document":{"post_title":"Dune (2021) Hindi 1080p","permalink":"/dune-2021-hindi/"}},
          {"document":{"post_title":"King (2026) Hindi 480p","permalink":"//new18.hdhub4u.cl/king-2026/"}},
          {"document":{"post_title":"Evil (2026) Hindi","permalink":"https://evil.example/x/"}}
        ]}"#;
        let items = parse_pingora_search(&base, rel).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id.value, "/dune-2021-hindi/");
        assert_eq!(items[1].id.value, "/king-2026/");
        assert!(is_mirror_link("https://fxlinks.fit/file/abc", "Download"));
    }

    #[test]
    fn hdhub_episode_heading_context_keeps_mirrors() {
        // HDHub4U series shape: quality heading, then bare
        // EPiSODE n headings with Drive/Instant/WATCH mirrors.
        let html = r#"<html><body>
        <h1>Download Show (2024) Season 1 Hindi 1080p WEB-DL</h1>
        <h4>Show Season 1 Hindi 1080p WEB-DL [1GB/E]</h4>
        <h5>EPiSODE 4</h5>
        <h5><a href="https://hubcloud.ist/drive/e4">Drive</a></h5>
        <h5>EPiSODE 5</h5>
        <h5><a href="https://hubcloud.ist/drive/e5">Drive</a>
            <a href="https://gdflix.io/file/e5">Instant</a>
            <a href="https://driveseed.example/file/e5">WATCH</a></h5>
        <h5>EPiSODE 6</h5>
        <h5><a href="https://hubcloud.ist/drive/e6">Drive</a></h5>
        </body></html>"#;
        let rels = parse_releases(ProviderKind::HdHub4u, html, 1, 5);
        let urls: Vec<&str> = rels
            .iter()
            .flat_map(|r| r.mirrors.iter().map(|m| m.resolver_url.as_str()))
            .collect();
        assert!(urls.contains(&"https://hubcloud.ist/drive/e5"), "{urls:?}");
        assert!(urls.contains(&"https://gdflix.io/file/e5"), "{urls:?}");
        assert!(
            urls.contains(&"https://driveseed.example/file/e5"),
            "{urls:?}"
        );
        assert!(
            !urls
                .iter()
                .any(|u| u.ends_with("/e4") || u.ends_with("/e6")),
            "{urls:?}"
        );
    }

    #[test]
    fn bollyflix_fxlinks_season_folder_kept_as_pack() {
        let html = r#"<html><body>
        <h1>Download Show (2024) Season 1 Hindi 1080p</h1>
        <h4>Season 1 Hindi 1080p WEB-DL</h4>
        <h5><a href="https://fxlinks.fit/folder/s1">Download</a></h5>
        <h4>Season 2 Hindi 1080p WEB-DL</h4>
        <h5><a href="https://fxlinks.fit/folder/s2">Download</a></h5>
        </body></html>"#;
        let rels = parse_releases(ProviderKind::BollyFlix, html, 1, 3);
        let urls: Vec<&str> = rels
            .iter()
            .flat_map(|r| r.mirrors.iter().map(|m| m.resolver_url.as_str()))
            .collect();
        assert_eq!(urls, vec!["https://fxlinks.fit/folder/s1"], "{rels:?}");
        assert!(rels[0].mirrors[0].label.contains("Complete Season"));
        assert_eq!(rels[0].size_bytes, None);
    }

    #[test]
    fn nav_hops_filtered_and_opaque_episode_hops_detected() {
        assert!(is_nav_hop("new8.moviesdrive.cyou", "/", "Home"));
        assert!(is_nav_hop(
            "new8.moviesdrive.cyou",
            "/category/anime/",
            "Download"
        ));
        assert!(is_nav_hop("t.me", "/channel", "Join Telegram"));
        assert!(is_nav_hop("gdflix.io", "/login", "Login"));
        assert!(!is_nav_hop("gdflix.io", "/file/abc", "Download"));
        assert!(!is_nav_hop("hubcloud.ist", "/drive/abc", "Drive"));
        let hops: Vec<(String, String)> = (0..6)
            .map(|i| {
                (
                    format!("https://gdflix.io/file/{i}"),
                    "Download".to_string(),
                )
            })
            .collect();
        assert!(opaque_episode_hops(&hops));
        let mirrors = vec![
            ("https://gdflix.io/file/a".into(), "GDFlix".into()),
            (
                "https://driveseed.example/file/b".into(),
                "DriveSeed".into(),
            ),
            ("https://hubcloud.ist/drive/c".into(), "HubCloud".into()),
            ("https://pixeldrain.com/u/d".into(), "PixelDrain".into()),
            ("https://fxlinks.fit/file/e".into(), "FxLinks".into()),
        ];
        assert!(!opaque_episode_hops(&mirrors));
        // Folder page extraction drops nav, keeps real hops.
        let parsed = Url::parse("https://gdflix.io/folder/x").unwrap();
        let html = r#"<a href="https://new8.moviesdrive.cyou/">Home</a>
        <a href="https://t.me/chan">Join Telegram</a>
        <a href="https://hubcloud.ist/drive/e5">Show S02E05</a>"#;
        let (_out, hops) = extract_host_page_links(html, &parsed, "https://gdflix.io/folder/x");
        assert_eq!(hops.len(), 1, "{hops:?}");
        assert!(hops[0].0.contains("hubcloud"));
    }

    #[test]
    fn probe_verdict_classification() {
        let html_err = WpError::NoPlayableMirror("invalid media content type: text/html".into());
        assert!(probe_proven_dead(&html_err));
        assert!(!probe_inconclusive(&html_err));
        let timeout = WpError::NoPlayableMirror("mirror preflight timed out".into());
        assert!(probe_inconclusive(&timeout));
        assert!(!probe_proven_dead(&timeout));
        assert!(probe_proven_dead(&WpError::Blocked("HTTP 403".into())));
        assert!(probe_proven_dead(&WpError::InvalidUrl("x.zip".into())));
    }

    #[test]
    fn catalog_validator_accepts_custom_html_rejects_parked() {
        let base = Url::parse("https://new19.hdhub4u.cl/").unwrap();
        let catalog = r#"<html><body><h1>Latest Releases</h1>
        <a href="/dune-part-three-2026-hindi-1080p/">Dune Part Three (2026) Hindi 1080p WEB-DL</a>
        <a href="/dark-season-2-hindi-720p/">Dark Season 2 Hindi 720p WEB-DL</a>
        <a href="/king-2026-hindi-480p/">King (2026) Hindi 480p HDTC</a>
        </body></html>"#;
        assert!(is_catalog_html(&base, catalog));
        assert_eq!(
            parse_html_search(ProviderKind::HdHub4u, &base, catalog).len(),
            3
        );
        // Parked SEO page shape (hdhub4u.md/.fans): prose + one
        // external link, no release links — still rejected.
        let parked = r#"<html><body><h1>HDHub4u</h1>
        <h2>Brief overview of HDHub4u website</h2>
        <p><a href="https://hdhub4u.ms">HDHub4u</a> is the ultimate
        destination for movies in Hindi and English 1080p quality.</p>
        </body></html>"#;
        assert!(!is_catalog_html(&base, parked));
        assert!(!is_post_html(&base, parked));
        // Custom-theme post page: h1 + mirror link, no WP markers.
        assert!(is_post_html(&base, MOVIE_HTML));
        // Pruned bases stay pruned; working base first.
        assert_eq!(MOVIESDRIVE.bases, &["https://new8.moviesdrive.cyou/"]);
        assert_eq!(HDHUB4U.bases, &["https://new19.hdhub4u.cl/"]);
        assert_eq!(UHDMOVIES.bases, &["https://uhdmovies.forum/"]);
        assert_eq!(BOLLYFLIX.bases, &["https://new.bollyflix.ng/"]);
    }

    #[test]
    fn details_from_post() {
        let d = parse_details(
            ProviderKind::MoviesDrive,
            "/dune-part-two-2024/",
            MOVIE_HTML,
        )
        .unwrap();
        assert_eq!(d.title, "Dune: Part Two");
        assert_eq!(d.year.as_deref(), Some("2024"));
        assert_eq!(d.audios.as_deref(), Some("Hindi, English"));
    }

    #[test]
    fn attach_single_season_and_jjk_7065() {
        let base = Url::parse("https://new8.moviesdrive.cyou/").unwrap();
        let json = r#"[
            {"title":"JUJUTSU KAISEN (2020) Season 3 [Hindi &#8211; English &#8211; Japanese] Anime Series 720p | 1080p WEB-DL","url":"https://new8.moviesdrive.cyou/jjk-s3/"},
            {"title":"Download Jujutsu Kaisen (Season 1 – 2) Complete Multi Audio {Hindi-English-Japanese} Anime Series 720p | 1080p WEB-DL","url":"https://new8.moviesdrive.cyou/jujutsu-kaisen-season-1-2/"}
        ]"#;
        let items = parse_wp_search(ProviderKind::MoviesDrive, &base, json).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "JUJUTSU KAISEN Season 3");
        assert!(!items[1].title.to_ascii_lowercase().contains("season 3"));
        let s3 = crate::providers::matcher::score_candidate_for_season(
            "Jujutsu Kaisen",
            Some(2020),
            MediaType::Anime,
            &items[0],
            Some(1),
        );
        let s12 = crate::providers::matcher::score_candidate_for_season(
            "Jujutsu Kaisen",
            Some(2020),
            MediaType::Anime,
            &items[1],
            Some(1),
        );
        assert_eq!(s3, 0.0, "Season 3 post must not match Season 1");
        assert!(
            s12 >= 0.85,
            "Season 1-2 post should match Season 1, got {s12} for title={:?}",
            items[1].title
        );

        let html = r#"<html><body>
        <h1 class="post-title">Download Jujutsu Kaisen (Season 1 – 2) Complete Multi Audio {Hindi-English-Japanese} Anime Series 720p | 1080p WEB-DL</h1>
        <p><strong>Released Year:</strong> 2020-2023</p>
        <h5><strong><span>Jujutsu Kaisen [Season 1]</span> Single-Episodes <span>1080p WEB-DL 10bit HEVC x265 [290MB/E]</span></strong></h5>
        <h5><a href="https://mdrive.lol/archive/2336/">1080p Single Episode</a></h5>
        </body></html>"#;
        let rels = parse_releases(ProviderKind::MoviesDrive, html, 1, 1);
        assert_eq!(rels.len(), 1, "expected 1 release for S1E1, got {:?}", rels);
        assert_eq!(rels[0].quality.as_deref(), Some("1080p"));
        assert_eq!(
            rels[0].language.as_deref(),
            Some("Hindi, English, Japanese")
        );
    }
}
