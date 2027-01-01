use super::{hubcloud, parser};
use crate::providers::models::{
    CatalogItem, MediaDetails, PlaybackSource, ProviderKind, Release, ResolutionIntent,
};
use reqwest::Url;

// Domain moved: 4khdhub.one 302-redirects to 4khdhub.lol (verified 2026-12-28).
// Phase 5 domain rotation: try the working/last-good base first,
// then the known alternates, validating that the page is really
// the catalog (a gateway/parked 200 must not parse as "no
// sources"). Env/config override goes first. Only verified
// domains are listed — no guessed TLDs.
const DEFAULT_BASES: &[&str] = &["https://4khdhub.lol/", "https://4khdhub.one/"];
const BROWSER_UA: &str = crate::net::DEFAULT_BROWSER_USER_AGENT;

#[derive(thiserror::Error, Debug)]
pub enum FourKHdHubError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("invalid provider URL: {0}")]
    InvalidUrl(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("no playable mirrors: {0}")]
    NoPlayableMirror(String),
}
impl FourKHdHubError {
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::Network(err) => {
                if err.is_timeout() {
                    "4KHDHub timed out."
                } else if let Some(status) = err.status() {
                    match status.as_u16() {
                        403 => "4KHDHub blocked (HTTP 403).",
                        404 => "4KHDHub page not found (HTTP 404).",
                        429 => "4KHDHub rate limited (HTTP 429).",
                        500..=599 => "4KHDHub server error.",
                        _ => "Cannot reach 4KHDHub.",
                    }
                } else {
                    "Cannot reach 4KHDHub."
                }
            }
            Self::InvalidUrl(_) => "Invalid 4KHDHub URL.",
            Self::Parse(_) => "4KHDHub parse error.",
            Self::NoPlayableMirror(reason) => {
                let lower = reason.to_ascii_lowercase();
                if lower.contains("timed out") || lower.contains("timeout") {
                    "4KHDHub mirror probe timed out."
                } else if lower.contains("quota") {
                    "4KHDHub mirror quota exceeded."
                } else if lower.contains("expired") {
                    "4KHDHub mirror link expired."
                } else {
                    "No working 4KHDHub mirrors found."
                }
            }
        }
    }
}

/// Best verified fallback mirror: seekable first, then lowest score.
fn pick_fallback<T>(
    mut fallbacks: Vec<(bool, u8, String, String, T)>,
) -> Option<(bool, u8, String, String, T)> {
    fallbacks.sort_by_key(|(is_seekable, score, _, _, _)| (!*is_seekable, *score));
    fallbacks.into_iter().next()
}

type PageCache = std::sync::Arc<std::sync::Mutex<Option<(String, std::time::Instant, String)>>>;

#[derive(Clone)]
pub struct FourKHdHubClient {
    client: reqwest::Client,
    bases: Vec<Url>,
    working_base: std::sync::Arc<std::sync::Mutex<Option<Url>>>,
    /// domains.json "4khdhub" rotation base, refreshed lazily.
    remote_base: std::sync::Arc<std::sync::Mutex<Option<Url>>>,
    page_cache: PageCache,
}

impl FourKHdHubClient {
    pub fn new() -> Result<Self, FourKHdHubError> {
        let override_url = std::env::var("MOVIEBOX_FOURKHDHUB_URL")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                crate::config::load()
                    .provider_endpoints
                    .get("fourkhdhub")
                    .cloned()
            });
        match override_url {
            Some(base) => Self::with_base_url(&base),
            None => Self::with_bases(DEFAULT_BASES),
        }
    }

    pub fn with_base_url(base: &str) -> Result<Self, FourKHdHubError> {
        // Override first, known alternates behind it for rotation.
        let mut all: Vec<&str> = vec![base];
        all.extend(DEFAULT_BASES.iter().copied());
        Self::with_bases(&all)
    }

    fn with_bases(raw_bases: &[&str]) -> Result<Self, FourKHdHubError> {
        let mut bases: Vec<Url> = Vec::new();
        for raw in raw_bases {
            let mut url =
                Url::parse(raw).map_err(|_| FourKHdHubError::InvalidUrl(raw.to_string()))?;
            if url.scheme() != "https" || url.host_str().is_none() {
                return Err(FourKHdHubError::InvalidUrl(raw.to_string()));
            }
            if !url.path().ends_with('/') {
                url.set_path(&format!("{}/", url.path()));
            }
            if !bases.iter().any(|b| b.as_str() == url.as_str()) {
                bases.push(url);
            }
        }
        if bases.is_empty() {
            return Err(FourKHdHubError::InvalidUrl("no base".into()));
        }
        Ok(Self {
            client: build_client(),
            bases,
            working_base: std::sync::Arc::new(std::sync::Mutex::new(None)),
            remote_base: std::sync::Arc::new(std::sync::Mutex::new(None)),
            page_cache: std::sync::Arc::new(std::sync::Mutex::new(None)),
        })
    }

    fn candidate_bases(&self) -> Vec<Url> {
        let mut out: Vec<Url> = Vec::new();
        if let Ok(lock) = self.working_base.lock()
            && let Some(base) = lock.as_ref()
        {
            out.push(base.clone());
        }
        if let Ok(lock) = self.remote_base.lock()
            && let Some(base) = lock.as_ref()
            && !out.iter().any(|b| b.as_str() == base.as_str())
        {
            out.push(base.clone());
        }
        for base in &self.bases {
            if !out.iter().any(|b| b.as_str() == base.as_str()) {
                out.push(base.clone());
            }
        }
        out
    }

    async fn refresh_remote_base(&self) {
        if let Some(json) = crate::providers::wordpress::domains_json(&self.client).await
            && let Some(raw) = json.get("4khdhub").and_then(|v| v.as_str())
            && let Ok(mut url) = Url::parse(raw)
            && url.scheme() == "https"
            && url.host_str().is_some_and(|h| h.contains("4khdhub"))
        {
            if !url.path().ends_with('/') {
                url.set_path(&format!("{}/", url.path()));
            }
            if let Ok(mut lock) = self.remote_base.lock() {
                *lock = Some(url);
            }
        }
    }

    fn referer(&self) -> String {
        self.candidate_bases()[0]
            .as_str()
            .trim_end_matches('/')
            .to_string()
    }

    /// Rotate bases until one returns a validated catalog/post
    /// page; remember it as working. All failing = last error
    /// (couldn't-check), never an empty "none".
    async fn fetch_via_bases<F, V>(
        &self,
        make_url: F,
        validate: V,
    ) -> Result<String, FourKHdHubError>
    where
        F: Fn(&Url) -> Option<Url>,
        V: Fn(&str) -> bool,
    {
        self.refresh_remote_base().await;
        use futures::stream::{FuturesUnordered, StreamExt};
        let mut futs = FuturesUnordered::new();
        for base in self.candidate_bases() {
            let Some(url) = make_url(&base) else { continue };
            let client = self.clone();
            futs.push(async move {
                let res = client.fetch_text(url).await;
                (base, res)
            });
        }
        let mut last_err: Option<FourKHdHubError> = None;
        while let Some((base, res)) = futs.next().await {
            match res {
                Ok(html) if validate(&html) => {
                    if let Ok(mut lock) = self.working_base.lock() {
                        *lock = Some(base);
                    }
                    return Ok(html);
                }
                Ok(_) => {
                    last_err = Some(FourKHdHubError::Parse(format!(
                        "non-catalog page from {}",
                        base.host_str().unwrap_or_default()
                    )));
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err
            .unwrap_or_else(|| FourKHdHubError::NoPlayableMirror("4KHDHub unreachable".into())))
    }

    pub async fn search(&self, query: &str) -> Result<Vec<CatalogItem>, FourKHdHubError> {
        let query = query.to_string();
        let html = self
            .fetch_via_bases(
                |base| {
                    let mut url = base.clone();
                    url.query_pairs_mut().append_pair("s", &query);
                    Some(url)
                },
                is_catalog_page,
            )
            .await?;
        parser::parse_search(&self.candidate_bases()[0], &html)
    }

    /// Latest-releases listing page (empty search = front page; page 2+
    /// uses the site's own `pagex` pagination, verified live 2026-12-12).
    pub async fn latest_catalog(&self, page: usize) -> Result<Vec<CatalogItem>, FourKHdHubError> {
        let html = self
            .fetch_via_bases(
                |base| {
                    let mut url = base.clone();
                    url.query_pairs_mut().append_pair("s", "");
                    if page > 1 {
                        url.query_pairs_mut()
                            .append_pair("pagex", &page.to_string());
                    }
                    Some(url)
                },
                is_catalog_page,
            )
            .await?;
        parser::parse_search(&self.candidate_bases()[0], &html)
    }

    /// The site's real ANIME category listing
    /// (`/category/anime/`, 18 cards/page, verified live 2026-12-12) —
    /// same card markup as search, so the search parser applies.
    pub async fn anime_catalog(&self, page: usize) -> Result<Vec<CatalogItem>, FourKHdHubError> {
        let html = self
            .fetch_via_bases(
                |base| {
                    let mut url = base.join("category/anime/").ok()?;
                    if page > 1 {
                        url.query_pairs_mut()
                            .append_pair("catx", "anime")
                            .append_pair("pagex", &page.to_string());
                    }
                    Some(url)
                },
                is_catalog_page,
            )
            .await?;
        parser::parse_search(&self.candidate_bases()[0], &html)
    }

    async fn fetch_cached_page(&self, id: &str) -> Result<String, FourKHdHubError> {
        // Validate the id shape/host once, then rotate bases.
        let _ = self.provider_url(id)?;
        let key = id.trim_start_matches('/').to_string();
        if let Ok(lock) = self.page_cache.lock()
            && let Some((cached_key, ts, html)) = lock.as_ref()
            && cached_key == &key
            && ts.elapsed() < std::time::Duration::from_secs(60)
        {
            return Ok(html.clone());
        }
        let path = key.clone();
        let html = self
            .fetch_via_bases(|base| base.join(&path).ok(), is_post_page)
            .await?;
        if let Ok(mut lock) = self.page_cache.lock() {
            *lock = Some((key, std::time::Instant::now(), html.clone()));
        }
        Ok(html)
    }

    pub async fn details(&self, id: &str) -> Result<MediaDetails, FourKHdHubError> {
        let html = self.fetch_cached_page(id).await?;
        parser::parse_details(id, &html)
    }

    pub async fn releases(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, FourKHdHubError> {
        let html = self.fetch_cached_page(id).await?;
        parser::parse_releases(&html, season, episode)
    }

    pub async fn resolve_release(
        &self,
        release: &Release,
        intent: ResolutionIntent,
    ) -> Result<PlaybackSource, FourKHdHubError> {
        // Total deadline like WP (dead-Best fix): mirror resolve
        // (12s each) + preflight waves (8s) + retry wave could
        // stack far past the play budget in silent "preparing".
        // Playback 12s total, then fallback switches source;
        // downloads keep 60s.
        let budget = match intent {
            ResolutionIntent::Playback => std::time::Duration::from_secs(12),
            ResolutionIntent::Download => std::time::Duration::from_secs(60),
        };
        tokio::time::timeout(budget, self.resolve_release_inner(release, intent))
            .await
            .map_err(|_| {
                FourKHdHubError::NoPlayableMirror(format!(
                    "4KHDHub resolve timed out after {}s",
                    budget.as_secs()
                ))
            })?
    }

    async fn resolve_release_inner(
        &self,
        release: &Release,
        intent: ResolutionIntent,
    ) -> Result<PlaybackSource, FourKHdHubError> {
        if release.provider != ProviderKind::FourKHdHub {
            return Err(FourKHdHubError::Parse(
                "release belongs to another provider".into(),
            ));
        }
        let referer = self.referer();
        use futures::StreamExt;
        let mut resolve_tasks = futures::stream::FuturesUnordered::new();
        for mirror in &release.mirrors {
            let client = self.client.clone();
            let mirror_url = mirror.resolver_url.clone();
            let mirror_label = mirror.label.clone();
            let mirror_headers = mirror.headers.clone();
            let season = release.season;
            let episode = release.episode;
            resolve_tasks.push(async move {
                let fetch = resolve_mirror_url(
                    &client,
                    &mirror_url,
                    &mirror_label,
                    mirror_headers,
                    intent,
                    season,
                    episode,
                );
                tokio::time::timeout(std::time::Duration::from_millis(12000), fetch)
                    .await
                    .map_err(|_| {
                        FourKHdHubError::NoPlayableMirror("mirror resolver timed out".into())
                    })
                    .and_then(|res| res)
            });
        }

        let mut preflight_tasks = futures::stream::FuturesUnordered::new();
        let mut seen = std::collections::HashSet::new();
        let mut spawned_preflights = 0usize;
        let mut fallbacks = Vec::new();
        // Every candidate kept for a retry wave: probing is flaky and a
        // mirror that fails once often works on the next try (user had
        // to tap Play 2-3 times). Never fail on the first probe round.
        let mut all_candidates: Vec<(String, String, Vec<(String, String)>)> = Vec::new();
        // Mirror errors are surfaced in the final failure
        // (phase 5): they were dropped, so every failure read
        // the same and dead/expired/blocked were indistinguishable.
        let mut mirror_errors: Vec<String> = Vec::new();
        let note_error = |mirror_errors: &mut Vec<String>, e: &FourKHdHubError| {
            let msg = e.to_string();
            if mirror_errors.len() < 3 && !mirror_errors.contains(&msg) {
                mirror_errors.push(msg);
            }
        };

        loop {
            tokio::select! {
                Some(resolve_res) = resolve_tasks.next(), if !resolve_tasks.is_empty() => {
                    if let Err(e) = &resolve_res {
                        note_error(&mut mirror_errors, e);
                    }
                    if let Ok(mut cand_list) = resolve_res {
                        cand_list.sort_by_key(|(url, label, _)| hubcloud::score(url, label, intent));
                        for (url, label, headers) in cand_list {
                            if !seen.insert(url.clone()) {
                                continue;
                            }
                            all_candidates.push((url.clone(), label.clone(), headers.clone()));
                            if spawned_preflights >= 14 {
                                continue;
                            }
                            spawned_preflights += 1;
                            let cand_score = hubcloud::score(&url, &label, intent);
                            let this = self.clone();
                            let mut merged = headers;
                            if !merged
                                .iter()
                                .any(|(name, _)| name.eq_ignore_ascii_case("referer"))
                            {
                                merged.push(("Referer".to_string(), referer.clone()));
                            }
                            if !merged
                                .iter()
                                .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
                            {
                                merged.push(("User-Agent".to_string(), BROWSER_UA.to_string()));
                            }
                            preflight_tasks.push(async move {
                                let (playable_url, is_seekable) =
                                    this.preflight_with_seekable(&url, &merged).await?;
                                let resolved_score =
                                    cand_score.min(hubcloud::score(&playable_url, &label, intent));
                                Ok::<_, FourKHdHubError>((
                                    is_seekable,
                                    resolved_score,
                                    playable_url,
                                    label,
                                    merged,
                                ))
                            });
                        }
                    }
                }
                Some(preflight_res) = preflight_tasks.next(), if !preflight_tasks.is_empty() => {
                    if let Err(e) = &preflight_res {
                        note_error(&mut mirror_errors, e);
                    }
                    if let Ok((is_seekable, resolved_score, playable_url, label, headers)) =
                        preflight_res
                    {
                        if is_seekable && resolved_score <= 1 {
                            log::info!(
                                "4KHDHub seekable mirror playable: {label} ({})",
                                crate::util::sanitize_url(&playable_url)
                            );
                            return Ok(PlaybackSource {
                                provider: ProviderKind::FourKHdHub,
                                url: playable_url,
                                headers,
                                subtitle: None,
                                source_label: label,
                                max_height: None,
                            });
                        }
                        fallbacks.push((is_seekable, resolved_score, playable_url, label, headers));
                    }
                }
                else => break,
            }
        }

        if spawned_preflights == 0 {
            return Err(FourKHdHubError::NoPlayableMirror(format!(
                "no working mirror links extracted{}",
                if mirror_errors.is_empty() {
                    String::new()
                } else {
                    format!(" (mirror errors: {})", mirror_errors.join("; "))
                }
            )));
        }
        if fallbacks.is_empty() && !all_candidates.is_empty() {
            // Retry wave: candidates beyond the preflight cap
            // first (never probed), else re-probe the best few
            // (transient failures are common); first playable wins.
            let retry_set: Vec<&(String, String, Vec<(String, String)>)> =
                if all_candidates.len() > spawned_preflights {
                    all_candidates
                        .iter()
                        .skip(spawned_preflights)
                        .take(8)
                        .collect()
                } else {
                    all_candidates.iter().take(3).collect()
                };
            // Parallel, capped at 6: sequential retry was up to
            // 8 probes x 8s stacked (dead-Best fix).
            let retry_futs = retry_set.into_iter().take(6).map(|(url, label, headers)| {
                let mut merged = headers.clone();
                if !merged
                    .iter()
                    .any(|(n, _)| n.eq_ignore_ascii_case("referer"))
                {
                    merged.push(("Referer".to_string(), referer.clone()));
                }
                if !merged
                    .iter()
                    .any(|(n, _)| n.eq_ignore_ascii_case("user-agent"))
                {
                    merged.push(("User-Agent".to_string(), BROWSER_UA.to_string()));
                }
                let this = self.clone();
                let url = url.clone();
                let label = label.clone();
                async move {
                    let res = this.preflight_with_seekable(&url, &merged).await;
                    (label, merged, res)
                }
            });
            for (label, merged, res) in futures::future::join_all(retry_futs).await {
                match res {
                    Ok((playable_url, is_seekable)) => {
                        fallbacks.push((
                            is_seekable,
                            hubcloud::score(&playable_url, &label, intent),
                            playable_url,
                            label,
                            merged,
                        ));
                    }
                    Err(e) => note_error(&mut mirror_errors, &e),
                }
            }
        }
        if let Some((_, _, playable_url, label, headers)) = pick_fallback(fallbacks) {
            log::info!(
                "4KHDHub fallback mirror playable: {label} ({})",
                crate::util::sanitize_url(&playable_url)
            );
            return Ok(PlaybackSource {
                provider: ProviderKind::FourKHdHub,
                url: playable_url,
                headers,
                subtitle: None,
                source_label: label,
                max_height: None,
            });
        }
        log::error!(
            "4KHDHub: no playable mirror for release {:?}",
            release.filename
        );
        Err(FourKHdHubError::NoPlayableMirror(format!(
            "all candidate mirrors failed preflight{}",
            if mirror_errors.is_empty() {
                String::new()
            } else {
                format!(" (mirror errors: {})", mirror_errors.join("; "))
            }
        )))
    }

    pub async fn preflight(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<String, FourKHdHubError> {
        self.preflight_with_seekable(url, headers)
            .await
            .map(|(u, _)| u)
    }

    async fn preflight_with_seekable(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<(String, bool), FourKHdHubError> {
        let probe = async {
            hubcloud::validate_playback_url(url)?;
            let mut request = self
                .client
                .get(url)
                .header(reqwest::header::RANGE, "bytes=0-8191");
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let response = request.send().await?.error_for_status()?;
            let mut is_seekable = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
            let mut final_url = response.url().clone();
            hubcloud::validate_playback_url(final_url.as_str())?;
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if content_type.contains("text/html")
                || content_type.contains("application/zip")
                || content_type.contains("text/plain")
            {
                let body_lower = read_limited_text(response, 64 * 1024)
                    .await
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if body_lower.contains("failed to extract link")
                    || body_lower.contains("token expired")
                    || body_lower.contains("file not found")
                    || body_lower.contains("404 not found")
                    || body_lower.contains("link has expired")
                    || body_lower.contains("expired")
                    || body_lower.contains("access denied")
                    || body_lower.contains("downloadquotaexceeded")
                    || body_lower.contains("generate link again")
                {
                    return Err(FourKHdHubError::NoPlayableMirror(
                        "upstream mirror reported expired file link".into(),
                    ));
                }

                let wrapped = final_url
                    .query_pairs()
                    .find(|(name, _)| name == "link")
                    .map(|(_, value)| value.into_owned())
                    .filter(|value| value.starts_with("https://"))
                    .ok_or_else(|| {
                        FourKHdHubError::NoPlayableMirror(format!(
                            "invalid media content type: {content_type}"
                        ))
                    })?;
                hubcloud::validate_playback_url(&wrapped)?;
                let mut wrapped_request = self
                    .client
                    .get(&wrapped)
                    .header(reqwest::header::RANGE, "bytes=0-8191");
                for (name, value) in headers {
                    wrapped_request = wrapped_request.header(name, value);
                }
                // Slow network is not a dead link: if probing the wrapped
                // file times out, hand the wrapped URL to the player as a
                // last-resort fallback instead of failing the mirror.
                // (2026-12-12: pixel->google chain exceeded the old 3.5s
                // budget on mobile data; manual retry then worked.)
                let wrapped_response = match tokio::time::timeout(
                    std::time::Duration::from_millis(4000),
                    wrapped_request.send(),
                )
                .await
                {
                    Ok(Ok(response)) => response.error_for_status()?,
                    Ok(Err(e)) => return Err(e.into()),
                    Err(_) => return Ok((wrapped, false)),
                };
                is_seekable = wrapped_response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
                final_url = wrapped_response.url().clone();
                hubcloud::validate_playback_url(final_url.as_str())?;
                let wrapped_type = wrapped_response
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if wrapped_type.contains("text/html")
                    || wrapped_type.contains("application/zip")
                    || wrapped_type.contains("text/plain")
                {
                    let wrapped_lower = read_limited_text(wrapped_response, 64 * 1024)
                        .await
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    if wrapped_lower.contains("failed to extract link")
                        || wrapped_lower.contains("token expired")
                        || wrapped_lower.contains("file not found")
                        || wrapped_lower.contains("404 not found")
                        || wrapped_lower.contains("expired")
                        || wrapped_lower.contains("access denied")
                        || wrapped_lower.contains("downloadquotaexceeded")
                        || wrapped_lower.contains("generate link again")
                    {
                        return Err(FourKHdHubError::NoPlayableMirror(
                            "upstream mirror reported expired file link".into(),
                        ));
                    }
                    return Err(FourKHdHubError::NoPlayableMirror(format!(
                        "invalid wrapped media content type: {wrapped_type}"
                    )));
                }
            }
            Ok((final_url.to_string(), is_seekable))
        };

        tokio::time::timeout(std::time::Duration::from_millis(8000), probe)
            .await
            .map_err(|_| {
                FourKHdHubError::NoPlayableMirror("mirror preflight probe timed out (8s)".into())
            })?
    }

    async fn fetch_text(&self, url: Url) -> Result<String, FourKHdHubError> {
        let response = self.client.get(url).send().await?.error_for_status()?;
        read_limited_text(response, 4 * 1024 * 1024).await
    }

    fn provider_url(&self, id: &str) -> Result<Url, FourKHdHubError> {
        let base = self.candidate_bases()[0].clone();
        let url = base
            .join(id.trim_start_matches('/'))
            .map_err(|_| FourKHdHubError::InvalidUrl(id.to_string()))?;
        // Absolute ids must point at a known rotation host (including working/remote base).
        if !self
            .candidate_bases()
            .iter()
            .any(|b| b.host_str() == url.host_str())
        {
            return Err(FourKHdHubError::InvalidUrl(id.to_string()));
        }
        Ok(url)
    }
}

fn is_catalog_page(html: &str) -> bool {
    html.contains("movie-card") || html.contains("wp-content") || html.contains("4khdhub")
}

fn is_post_page(html: &str) -> bool {
    html.contains("download-item")
        || html.contains("episode-download-item")
        || html.contains("metadata-item")
        || html.contains("movie-card")
}

/// Resolve one mirror, with the exact-episode folder gate
/// (phase 5): hubcloud/gdflix/driveseed folders must contain
/// the requested SxxExx or this mirror fails — never first file.
async fn resolve_mirror_url(
    client: &reqwest::Client,
    mirror_url: &str,
    mirror_label: &str,
    mirror_headers: Vec<(String, String)>,
    intent: ResolutionIntent,
    season: Option<usize>,
    episode: Option<usize>,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    let pack = hubcloud::is_season_pack_label(mirror_label);
    if pack && !hubcloud::is_browsable_folder_host(mirror_url) {
        return Err(FourKHdHubError::NoPlayableMirror(
            "season pack on a non-browsable host".into(),
        ));
    }
    let host = Url::parse(mirror_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();
    if host.contains("hubcloud.") && hubcloud::is_search_recover_url(mirror_url) {
        return hubcloud::resolve_search_recover(client, mirror_url, intent, season, episode).await;
    }
    if host.contains("hubcloud.") || host.contains("gdflix.") || host.contains("driveseed.") {
        if let (Some(season), Some(episode)) = (season, episode) {
            let html = client
                .get(mirror_url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            match hubcloud::pick_episode_from_folder(&html, mirror_url, season, episode) {
                hubcloud::EpisodeFolderPick::Exact(file_url) => {
                    if file_url.contains("hubcloud.") {
                        return hubcloud::resolve(client, &file_url, intent).await;
                    }
                    return hubcloud::validate_playback_url(&file_url)
                        .map(|url| vec![(url, mirror_label.to_string(), mirror_headers)]);
                }
                hubcloud::EpisodeFolderPick::FolderWithoutEpisode => {
                    return Err(FourKHdHubError::NoPlayableMirror(format!(
                        "episode S{season:02}E{episode:02} not in folder"
                    )));
                }
                hubcloud::EpisodeFolderPick::NotAFolder if pack => {
                    return Err(FourKHdHubError::NoPlayableMirror(format!(
                        "episode S{season:02}E{episode:02} not in season pack"
                    )));
                }
                hubcloud::EpisodeFolderPick::NotAFolder => {}
            }
        } else if pack {
            return Err(FourKHdHubError::NoPlayableMirror(
                "season pack without a requested episode".into(),
            ));
        }
    }
    if host.contains("hubcloud.") {
        hubcloud::resolve(client, mirror_url, intent).await
    } else if host.contains("hubdrive.") {
        hubcloud::resolve_hubdrive(client, mirror_url, intent).await
    } else if host.contains("greenmotors.") || host.contains("greenmountmotors.") {
        hubcloud::resolve_greenmotors(client, mirror_url, intent).await
    } else {
        hubcloud::validate_playback_url(mirror_url)
            .map(|url| vec![(url, mirror_label.to_string(), mirror_headers)])
    }
}

async fn read_limited_text(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<String, FourKHdHubError> {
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

fn build_client() -> reqwest::Client {
    crate::net::http_client_builder()
        .timeout(std::time::Duration::from_secs(9))
        .connect_timeout(std::time::Duration::from_secs(5))
        .user_agent(BROWSER_UA)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_non_fourkhdhub_release() {
        let client = FourKHdHubClient::new().expect("client creation");
        let release = Release {
            provider: ProviderKind::MovieBox,
            filename: "test.mkv".into(),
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
        assert!(
            client
                .resolve_release(&release, ResolutionIntent::Playback)
                .await
                .is_err()
        );
    }

    #[test]
    fn domain_rotation_bases_and_page_validation() {
        let client = FourKHdHubClient::with_base_url("https://4khdhub.example/").unwrap();
        let bases: Vec<String> = client
            .candidate_bases()
            .iter()
            .map(|b| b.as_str().to_string())
            .collect();
        assert_eq!(bases[0], "https://4khdhub.example/");
        assert!(bases.iter().any(|b| b == "https://4khdhub.lol/"));
        assert!(bases.iter().any(|b| b == "https://4khdhub.one/"));
        // Absolute id on a rotation host is accepted, foreign rejected.
        assert!(client.provider_url("https://4khdhub.one/movie/x").is_ok());
        assert!(client.provider_url("https://evil.com/movie").is_err());
        assert!(is_catalog_page("<a class=\"movie-card\">x</a>"));
        assert!(!is_catalog_page("<html>parked domain for sale</html>"));
        assert!(is_post_page("<div class=\"download-item\"></div>"));
        assert!(!is_post_page("<html>gateway error</html>"));
    }

    #[test]
    fn validates_provider_url_host_matching() {
        let client = FourKHdHubClient::new().expect("client creation");
        assert!(client.provider_url("movie/inception-2010").is_ok());
        assert!(client.provider_url("https://evil.com/movie").is_err());
    }

    #[tokio::test]
    async fn preflight_blocks_loopback_ssrf_and_prioritizes_seekable_mirrors() {
        let client = FourKHdHubClient::new().expect("client");
        assert!(
            client
                .preflight("http://127.0.0.1:8080/video.mkv", &[])
                .await
                .is_err()
        );

        let candidates = vec![
            (
                false,
                0_u8,
                "https://r2.dev/unseekable.mkv".into(),
                "10Gbps".into(),
                (),
            ),
            (
                false,
                4_u8,
                "https://workers.dev/quota.mkv".into(),
                "HubCloud".into(),
                (),
            ),
            (
                true,
                1_u8,
                "https://pixeldrain.dev/seekable.mkv".into(),
                "PixelDrain".into(),
                (),
            ),
        ];
        // Seekable beats a better-scored unseekable mirror.
        assert_eq!(
            pick_fallback(candidates).map(|c| c.2).as_deref(),
            Some("https://pixeldrain.dev/seekable.mkv")
        );
        // Among unseekable mirrors the lowest score wins; empty -> None.
        let unseekable = vec![
            (
                false,
                4_u8,
                "https://workers.dev/quota.mkv".into(),
                "HubCloud".into(),
                (),
            ),
            (
                false,
                0_u8,
                "https://r2.dev/unseekable.mkv".into(),
                "10Gbps".into(),
                (),
            ),
        ];
        assert_eq!(
            pick_fallback(unseekable).map(|c| c.2).as_deref(),
            Some("https://r2.dev/unseekable.mkv")
        );
        assert!(pick_fallback::<()>(Vec::new()).is_none());
    }
}
