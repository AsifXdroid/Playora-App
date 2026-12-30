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
static DOMAINS_FETCH_LOCK: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));
static DOMAINS_LAST_FAIL: LazyLock<Mutex<Option<std::time::Instant>>> =
    LazyLock::new(|| Mutex::new(None));
/// Per-domain cooldown after 403/429: a blocked domain was re-hit
/// on every call forever (§5). 5 min, then it may race again.
static DOMAIN_COOLDOWN: LazyLock<Mutex<HashMap<String, std::time::Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn domain_on_cooldown(base: &Url) -> bool {
    let Some(host) = base.host_str() else { return false };
    DOMAIN_COOLDOWN
        .lock()
        .ok()
        .and_then(|lock| lock.get(host).copied())
        .is_some_and(|until| std::time::Instant::now() < until)
}

fn cool_down_domain(base: &Url) {
    if let Some(host) = base.host_str()
        && let Ok(mut lock) = DOMAIN_COOLDOWN.lock()
    {
        lock.insert(
            host.to_string(),
            std::time::Instant::now() + std::time::Duration::from_secs(300),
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
}

pub const MOVIESDRIVE: WpSpec = WpSpec {
    kind: ProviderKind::MoviesDrive,
    key: "moviesdrive",
    domains_key: "moviesdrive",
    env_var: "MOVIEBOX_MOVIESDRIVE_URL",
    brand: "moviesdrive",
    bases: &[
        "https://new8.moviesdrive.cyou/",
        "https://moviesdrive.pics/",
        "https://new3.moviesdrive.beer/",
    ],
};

pub const HDHUB4U: WpSpec = WpSpec {
    kind: ProviderKind::HdHub4u,
    key: "hdhub4u",
    domains_key: "HDHUB4u",
    env_var: "MOVIEBOX_HDHUB4U_URL",
    brand: "hdhub4u",
    bases: &[
        "https://hdhub4u.md/",
        "https://hdhub4u.fans/",
        "https://hdhub4u.eco/",
        "https://new19.hdhub4u.cl/",
    ],
};

pub const UHDMOVIES: WpSpec = WpSpec {
    kind: ProviderKind::UhdMovies,
    key: "uhdmovies",
    domains_key: "UHDMovies",
    env_var: "MOVIEBOX_UHDMOVIES_URL",
    brand: "uhdmovies",
    bases: &[
        "https://uhdmovies.ceo/",
        "https://uhdmovies.my/",
        "https://uhdmovies.email/",
        "https://uhdmovies.beauty/",
        "https://uhdmovies.autos/",
        "https://uhdmovies.forum/",
    ],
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

type PageCache = Arc<Mutex<Option<(String, std::time::Instant, String)>>>;

#[derive(Clone)]
pub struct WpClient {
    spec: WpSpec,
    client: reqwest::Client,
    working_base: Arc<Mutex<Option<Url>>>,
    page_cache: PageCache,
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
        }
    }

    pub fn kind(&self) -> ProviderKind {
        self.spec.kind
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
        let cached_json = {
            let fresh = DOMAINS_CACHE.lock().ok().and_then(|lock| {
                lock.as_ref()
                    .filter(|(ts, _)| ts.elapsed() < std::time::Duration::from_secs(4 * 3600))
                    .map(|(_, v)| v.clone())
            });
            match fresh {
                Some(v) => Some(v),
                None => {
                    // Single-flight: one caller fetches, the rest
                    // wait and reuse. Stale-if-error: an expired
                    // cached copy beats no domain at all. Failed
                    // fetch is negative-cached 10 min.
                    let _guard = DOMAINS_FETCH_LOCK.lock().await;
                    let fresh = DOMAINS_CACHE.lock().ok().and_then(|lock| {
                        lock.as_ref()
                            .filter(|(ts, _)| {
                                ts.elapsed() < std::time::Duration::from_secs(4 * 3600)
                            })
                            .map(|(_, v)| v.clone())
                    });
                    if let Some(v) = fresh {
                        Some(v)
                    } else {
                        let recently_failed = DOMAINS_LAST_FAIL
                            .lock()
                            .ok()
                            .and_then(|lock| *lock)
                            .is_some_and(|ts| {
                                ts.elapsed() < std::time::Duration::from_secs(600)
                            });
                        let fetched = if recently_failed {
                            None
                        } else {
                            async {
                                let resp = self
                                    .client
                                    .get(DOMAINS_JSON)
                                    .timeout(std::time::Duration::from_secs(3))
                                    .send()
                                    .await
                                    .ok()?;
                                let text = resp.text().await.ok()?;
                                serde_json::from_str::<serde_json::Value>(&text).ok()
                            }
                            .await
                        };
                        match fetched {
                            Some(v) => {
                                if let Ok(mut lock) = DOMAINS_CACHE.lock() {
                                    *lock =
                                        Some((std::time::Instant::now(), v.clone()));
                                }
                                Some(v)
                            }
                            None => {
                                if !recently_failed
                                    && let Ok(mut lock) = DOMAINS_LAST_FAIL.lock()
                                {
                                    *lock = Some(std::time::Instant::now());
                                }
                                // Stale-if-error.
                                DOMAINS_CACHE
                                    .lock()
                                    .ok()
                                    .and_then(|lock| lock.as_ref().map(|(_, v)| v.clone()))
                            }
                        }
                    }
                }
            }
        };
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
            .timeout(std::time::Duration::from_secs(7))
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

    /// Try `make_url(base)` on each candidate base; first success
    /// wins and is remembered. All failing = last error (network),
    /// never an empty "none" — couldn't-check stays distinct.
    async fn fetch_via_bases<F>(&self, make_url: F) -> Result<(Url, String), WpError>
    where
        F: Fn(&Url) -> Option<Url>,
    {
        self.fetch_via_bases_validated(make_url, |_| true).await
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
        V: Fn(&str) -> bool,
    {
        use futures::stream::{FuturesUnordered, StreamExt};
        // One retry round with backoff when every base failed
        // transiently (timeout/connect/gateway): a bad network
        // moment must not read as "couldn't check" forever.
        // Blocked/rate-limited/parse failures never retry here.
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
            // All on cooldown: race them anyway rather than
            // reporting unreachable without trying.
            let race_bases = if live_bases.is_empty() { all_bases } else { live_bases };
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
            while let Some((base, res)) = futs.next().await {
                match res {
                    Ok(text) if validate(&text) => {
                        if let Ok(mut lock) = self.working_base.lock() {
                            *lock = Some(base.clone());
                        }
                        return Ok((base, text));
                    }
                    Ok(_) => {
                        last_err = Some(WpError::Parse(format!(
                            "{} returned a non-catalog page",
                            self.spec.kind.label()
                        )));
                    }
                    Err(e) => {
                        if matches!(e, WpError::Blocked(_) | WpError::RateLimited(_)) {
                            cool_down_domain(&base);
                        }
                        any_transient |= e.is_transient();
                        last_err = Some(e);
                    }
                }
            }
            let err = last_err.unwrap_or_else(|| {
                WpError::NoPlayableMirror(format!("{} unreachable", self.spec.kind.label()))
            });
            if attempt == 0 && any_transient {
                continue;
            }
            return Err(err);
        }
        unreachable!("retry loop always returns")
    }

    pub async fn search(&self, query: &str) -> Result<Vec<CatalogItem>, WpError> {
        // WP REST first (fast, structured); HTML search fallback.
        // A valid-but-empty REST list is proven-none only if the
        // HTML catalog also answers empty; a gateway/parked page
        // is couldn't-check, never "no sources" (2026-12-30).
        let q = query.to_string();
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
                |text| {
                    serde_json::from_str::<serde_json::Value>(text)
                        .is_ok_and(|v| v.is_array())
                },
            )
            .await;
        let mut rest_proven_empty = false;
        if let Ok((base, text)) = rest
            && let Ok(items) = parse_wp_search(self.spec.kind, &base, &text)
        {
            if !items.is_empty() {
                return Ok(items);
            }
            rest_proven_empty = true;
        }
        let html_res = self
            .fetch_via_bases_validated(
                |base| {
                    let mut url = base.clone();
                    url.query_pairs_mut().append_pair("s", &q);
                    Some(url)
                },
                |html| html.contains("wp-content") || html.contains("wp-json"),
            )
            .await;
        match html_res {
            Ok((base, html)) => Ok(parse_html_search(self.spec.kind, &base, &html)),
            // REST-empty + HTML-error is CouldntCheck, not
            // proven-empty (reliability §1): only both answering
            // empty may feed negative cache / dead-marking.
            Err(e) => {
                let _ = rest_proven_empty;
                Err(e)
            }
        }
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
                |text| {
                    serde_json::from_str::<serde_json::Value>(text)
                        .is_ok_and(|v| v.is_array())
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
                |html| html.contains("wp-content") || html.contains("wp-json"),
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
        if release.provider != self.spec.kind {
            return Err(WpError::Parse("release belongs to another provider".into()));
        }
        let mut candidates: Vec<(String, String)> = Vec::new();
        let mut last_err: Option<WpError> = None;
        // Mirrors resolve in parallel (§4/§6): one dead host must
        // not eat the whole play budget sequentially.
        let mirror_results = futures::future::join_all(
            release.mirrors.iter().map(|mirror| {
                let client = self.clone();
                let mirror = mirror.clone();
                let release = release.clone();
                async move { client.resolve_mirror(&mirror, &release, intent).await }
            }),
        )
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
        // Preflight in parallel, cap 6 (§6): sequential 10x8s
        // probes could hang Play for over a minute. Highest-ranked
        // seekable wins; probe failures never prove the file dead.
        let probes = candidates.iter().take(6).cloned().collect::<Vec<_>>();
        let results = futures::future::join_all(probes.iter().map(|(url, label)| {
            let client = self.clone();
            let url = url.clone();
            let label = label.clone();
            async move { (label, client.preflight(&url).await) }
        }))
        .await;
        let mut fallback: Option<(String, String)> = None;
        for (label, res) in results {
            match res {
                Ok((final_url, seekable)) => {
                    if seekable {
                        fallback = Some((final_url, label));
                        break;
                    }
                    if fallback.is_none() {
                        fallback = Some((final_url, label));
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }
        let (url, label) = fallback.ok_or_else(|| {
            last_err.unwrap_or_else(|| {
                WpError::NoPlayableMirror(format!(
                    "no working {} mirrors found",
                    self.spec.kind.label()
                ))
            })
        })?;
        Ok(PlaybackSource {
            provider: self.spec.kind,
            url,
            headers: vec![(
                "User-Agent".to_string(),
                crate::net::DEFAULT_BROWSER_USER_AGENT.to_string(),
            )],
            subtitle: None,
            source_label: label,
            max_height: None,
        })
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
        if host.contains("hubcloud.") {
            // Single-episode folder: pick the exact episode file
            // first when the page lists several.
            if let (Some(season), Some(episode)) = (release.season, release.episode)
                && let Some(file_url) = self.pick_episode_file(&url, season, episode).await
            {
                return Ok(strip(
                    hubcloud::resolve(&self.client, &file_url, intent).await?,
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
        {
            return Ok(vec![(direct, mirror.label.clone())]);
        }
        // GDFlix / DriveSeed / shortener / unknown host page:
        // generic extractor, one hop deep.
        self.resolve_host_page(&url, release, intent, 0).await
    }

    /// HubCloud folder page -> episode file URL matching SxxExx.
    async fn pick_episode_file(&self, url: &str, season: usize, episode: usize) -> Option<String> {
        let html = self.fetch_text(Url::parse(url).ok()?).await.ok()?;
        // Sync extraction: Html is non-Send (Cell) and must never be
        // held across an await in these futures.
        extract_episode_file(&html, season, episode)
    }
}

fn extract_episode_file(html: &str, season: usize, episode: usize) -> Option<String> {
    let doc = Html::parse_document(html);
    let mut found = None;
    for node in doc.select(&SEL_LINKS) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let text = text_of(Some(node)).unwrap_or_default();
        let hay = format!("{text} {href}");
        if parse_season_episode(&hay) == Some((season, episode))
            && href.starts_with("https://")
            && href.contains("hubcloud.")
        {
            found = Some(href.to_string());
            break;
        }
    }
    found
}

fn extract_host_page_links(
    html: &str,
    parsed: &Url,
    url: &str,
) -> (Vec<(String, String)>, Vec<String>) {
    let doc = Html::parse_document(html);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut hops: Vec<String> = Vec::new();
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
            || host.contains("pixeldrain.")
            || host.contains("drive.google.")
            || label.to_ascii_lowercase().contains("download")
            || label.to_ascii_lowercase().contains("direct")
            || label.to_ascii_lowercase().contains("drive");
        if hop_host && !hops.contains(&abs_s) && abs_s != url {
            hops.push(abs_s);
        }
    }
    // Meta-refresh / script redirects (shorteners).
    for target in extract_redirect_targets(html) {
        if let Ok(abs) = parsed.join(&target)
            && abs.scheme() == "https"
            && !hops.contains(&abs.to_string())
        {
            hops.push(abs.to_string());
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
    ) -> Result<Vec<(String, String)>, WpError> {
        if depth > 2 {
            return Err(WpError::NoPlayableMirror("host chain too deep".into()));
        }
        let parsed = Url::parse(url).map_err(|_| WpError::InvalidUrl(url.into()))?;
        let html = self.fetch_text(parsed.clone()).await?;
        // Sync extraction into owned strings; Html dropped before
        // any await below (non-Send across await broke preview #139).
        let (out, hops) = extract_host_page_links(&html, &parsed, url);
        if !out.is_empty() {
            return Ok(out);
        }
        let mut last_err = None;
        for hop in hops.into_iter().take(6) {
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
                Box::pin(self.resolve_host_page(&hop, release, intent, depth + 1)).await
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

    async fn preflight(&self, url: &str) -> Result<(String, bool), WpError> {
        hubcloud::validate_playback_url(url)?;
        let probe = async {
            let response = self
                .client
                .get(url)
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
            if content_type.contains("text/html") || content_type.contains("application/zip") {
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
        || parse_season_episode(&title).is_some();
    // Cut at first tag boundary.
    let mut cut = title.len();
    for marker in [
        " (19",
        " (20",
        " [",
        " {",
        " –",
        " —",
        " |",
        " Season",
        " season",
        " S0",
        " S1",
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
        .trim_end_matches(['-', '–', ':', ' '])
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
        let (title, year, episodic) = clean_post_title(raw_title);
        if title.is_empty() {
            continue;
        }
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
        let (title, year, episodic) = clean_post_title(raw_title);
        if title.is_empty() {
            continue;
        }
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
    let doc = Html::parse_document(html);
    let mut items: Vec<CatalogItem> = Vec::new();
    for node in doc.select(&SEL_LINKS) {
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
            || path.contains("wp-")
        {
            continue;
        }
        let Some(raw) = text_of(Some(node)).filter(|t| t.len() > 8) else {
            continue;
        };
        if items.iter().any(|i: &CatalogItem| i.id.value == path) {
            continue;
        }
        let (title, year, episodic) = clean_post_title(&raw);
        if title.is_empty() {
            continue;
        }
        items.push(CatalogItem {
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
        if items.len() >= 20 {
            break;
        }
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
/// download links under each heading are its mirrors. Zip/season
/// packs excluded; single-episode folder links kept for series.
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
    let page_language = detect_language(&raw_title);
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
            if detect_quality(&text).is_some()
                || parse_season_episode(&text).is_some()
                || text.to_ascii_lowercase().contains("download")
            {
                context = text;
            }
            continue;
        }
        for (href, label) in mirror_links {
            let label_lower = label.to_ascii_lowercase();
            if label_lower.contains("zip")
                || label_lower.contains("complete season")
                || label_lower.contains("season pack")
                || href.to_ascii_lowercase().ends_with(".zip")
            {
                continue;
            }
            let hay = format!("{context} {label}");
            let quality = detect_quality(&hay).or_else(|| detect_quality(&context));
            if quality.is_none() && season == 0 {
                continue;
            }
            let parsed_se = parse_season_episode(&hay).or_else(|| parse_season_episode(&context));
            let link_season = parsed_se.map(|v| v.0).or(page_season);
            if season > 0 {
                // Series: exact episode link, or single-episode
                // folder for the requested season.
                let single =
                    label_lower.contains("single episode") || label_lower.contains("single ep");
                let exact = parsed_se == Some((season, episode))
                    || parse_episode_label(&hay) == Some(episode)
                        && link_season.is_none_or(|s| s == season);
                if !exact && !single {
                    continue;
                }
                if single && link_season.is_some_and(|s| s != season) {
                    continue;
                }
            }
            let size = parse_size_in(&hay).or_else(|| parse_size_in(&context));
            let language = detect_language(&hay)
                .or_else(|| detect_language(&context))
                .or_else(|| page_language.clone());
            let filename = if context.is_empty() {
                label.clone()
            } else {
                context.clone()
            };
            let key = format!(
                "{}|{}|{}",
                quality.clone().unwrap_or_default(),
                size.map(|s| s.to_string()).unwrap_or_default(),
                language.clone().unwrap_or_default()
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
            if !release.mirrors.iter().any(|m| &m.resolver_url == href) {
                release.mirrors.push(SourceMirror {
                    label: if label.is_empty() {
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
    let pos = lower.find("season")?;
    lower[pos + 6..]
        .trim_start_matches([' ', ':', '-'])
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()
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
        (&["2160p", "2160", "4k", "uhd"][..], "2160p"),
        (&["1080p", "1080", "fhd"][..], "1080p"),
        (&["720p", "720"][..], "720p"),
        (&["480p", "480"][..], "480p"),
        (&["360p", "360"][..], "360p"),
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
        if tokens.iter().any(|t| lower.contains(t)) {
            return Some(label.to_string());
        }
    }
    None
}

/// Named languages only, token-boundary (user rule: no multi/dual
/// labels; Hindi named or it isn't claimed).
pub fn detect_language(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let mut found: Vec<&str> = Vec::new();
    for (tokens, name) in [
        (&["hindi", "hin"][..], "Hindi"),
        (&["english", "eng"][..], "English"),
        (&["tamil", "tam"][..], "Tamil"),
        (&["telugu", "tel"][..], "Telugu"),
        (&["kannada", "kan"][..], "Kannada"),
        (&["malayalam", "mal"][..], "Malayalam"),
        (&["bengali", "bangla"][..], "Bengali"),
        (&["marathi"][..], "Marathi"),
        (&["punjabi"][..], "Punjabi"),
        (&["japanese", "jap", "jpn"][..], "Japanese"),
        (&["korean", "kor"][..], "Korean"),
        (&["chinese", "mandarin"][..], "Chinese"),
    ] {
        if tokens.iter().any(|t| token_present(&lower, t)) {
            found.push(name);
        }
    }
    (!found.is_empty()).then(|| found.join(", "))
}

fn token_present(lower: &str, token: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = lower[start..].find(token) {
        let at = start + pos;
        let prev_ok = at == 0
            || lower[..at]
                .chars()
                .last()
                .is_none_or(|c| !c.is_alphabetic());
        let end = at + token.len();
        let next_ok = end >= lower.len()
            || lower[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphabetic());
        if prev_ok && next_ok {
            return true;
        }
        start = at + 1;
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
        assert_eq!(movie[0].language.as_deref(), Some("Hindi, English, Japanese"));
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
}
