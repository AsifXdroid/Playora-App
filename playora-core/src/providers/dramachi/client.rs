use super::models::*;
use crate::providers::models::{
    AudioTrackOption, CatalogItem, Episode, MediaDetails, MediaType, ProviderError, ProviderKind,
    ProviderMediaId, Release, Season, SourceMirror,
};
use reqwest::Client;
use std::time::Duration;

const DEFAULT_BASE_URL: &str = "https://api.nodeobjects.com/";
const IMAGE_CDN_BASE: &str = "https://static.nodeobjects.com/thumbnail/";

fn encode_param(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

#[derive(Debug, thiserror::Error)]
pub enum DramachiError {
    #[error("Network request failed: {0}")]
    Network(#[from] reqwest::Error),
    #[error("Failed to parse Dramachi response: {0}")]
    Parsing(String),
    #[error("Item not found")]
    NotFound,
}

impl From<DramachiError> for ProviderError {
    fn from(err: DramachiError) -> Self {
        match err {
            DramachiError::Network(e) => ProviderError::Network(e.to_string()),
            DramachiError::Parsing(e) => ProviderError::Parsing(e),
            DramachiError::NotFound => ProviderError::NotFound,
        }
    }
}

type TitleCache = std::sync::Arc<
    std::sync::Mutex<Option<(String, std::time::Instant, DramachiTitleDetailsResponse)>>,
>;
type EpListCache = std::sync::Arc<
    std::sync::Mutex<
        std::collections::HashMap<(String, String), (std::time::Instant, Vec<DramachiEpisodeItem>)>,
    >,
>;

#[derive(Debug, Clone)]
pub struct DramachiClient {
    client: Client,
    base_url: String,
    title_cache: TitleCache,
    eplist_cache: EpListCache,
}

impl Default for DramachiClient {
    fn default() -> Self {
        Self::new()
    }
}

impl DramachiClient {
    pub fn new() -> Self {
        Self::with_base_url(DEFAULT_BASE_URL)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        let client = crate::net::http_client_builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        Self {
            client,
            base_url: base_url.into(),
            title_cache: std::sync::Arc::new(std::sync::Mutex::new(None)),
            eplist_cache: std::sync::Arc::new(std::sync::Mutex::new(
                std::collections::HashMap::new(),
            )),
        }
    }

    async fn fetch_title_details(
        &self,
        title_id: &str,
    ) -> Result<DramachiTitleDetailsResponse, DramachiError> {
        if let Ok(lock) = self.title_cache.lock()
            && let Some((cached_id, ts, data)) = lock.as_ref()
            && cached_id == title_id
            && ts.elapsed() < Duration::from_secs(60)
        {
            return Ok(data.clone());
        }
        let url = format!(
            "{}?interface=title_v2&id={}",
            self.base_url,
            encode_param(title_id)
        );
        // One retry on transient network failure: on a slow/flaky
        // connection (the phone showed 0.30 KB/s) the 15 s title_v2
        // fetch can time out, and that produces the exact same dead
        // card as a parse failure. Parse errors are never retried —
        // they would fail identically.
        let mut last_err: Option<DramachiError> = None;
        for attempt in 0..2 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(750)).await;
            }
            let sent = self.client.get(&url).send().await;
            let resp = match sent {
                Ok(resp) => match resp.error_for_status() {
                    Ok(resp) => resp,
                    Err(e) => {
                        if attempt == 0 && is_transient_reqwest_error(&e) {
                            last_err = Some(DramachiError::Network(e));
                            continue;
                        }
                        return Err(DramachiError::Network(e));
                    }
                },
                Err(e) => {
                    if attempt == 0 && is_transient_reqwest_error(&e) {
                        last_err = Some(DramachiError::Network(e));
                        continue;
                    }
                    return Err(DramachiError::Network(e));
                }
            };
            let data: DramachiTitleDetailsResponse = resp.json().await.map_err(|e| {
                DramachiError::Parsing(format!("failed to parse title details: {e}"))
            })?;
            if let Ok(mut lock) = self.title_cache.lock() {
                *lock = Some((
                    title_id.to_string(),
                    std::time::Instant::now(),
                    data.clone(),
                ));
            }
            return Ok(data);
        }
        Err(last_err.unwrap_or(DramachiError::NotFound))
    }

    async fn search_page(
        &self,
        query: &str,
        page: usize,
    ) -> Result<DramachiSearchResponse, DramachiError> {
        let url = format!(
            "{}?interface=search&q={}&filter=all&page={}",
            self.base_url,
            encode_param(query.trim()),
            page.max(1)
        );
        let resp = self.client.get(&url).send().await?.error_for_status()?;
        resp.json()
            .await
            .map_err(|e| DramachiError::Parsing(format!("failed to parse search response: {e}")))
    }

    fn map_search_items(items: Vec<DramachiSearchItem>) -> Vec<CatalogItem> {
        let mut results = Vec::with_capacity(items.len());
        for item in items {
            let is_movie = item
                .content
                .as_deref()
                .map(|c| c.eq_ignore_ascii_case("movies") || c.eq_ignore_ascii_case("movie"))
                .unwrap_or(false);

            let media_type = if is_movie {
                MediaType::Movie
            } else {
                MediaType::Series
            };

            let poster_url = item
                .thumb
                .filter(|t| !t.trim().is_empty())
                .map(|t| format!("{IMAGE_CDN_BASE}{}", t.trim()));

            results.push(CatalogItem {
                id: ProviderMediaId {
                    provider: ProviderKind::Dramachi,
                    value: item.id,
                },
                title: item.title,
                media_type,
                year: item.year.filter(|y| !y.trim().is_empty()),
                poster_url,
                season_count: None,
                alt_titles: Vec::new(),
                ids: Default::default(),
            });
        }
        results
    }

    pub async fn search(
        &self,
        query: &str,
        page: usize,
    ) -> Result<Vec<CatalogItem>, DramachiError> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let data = self.search_page(query, page).await?;
        Ok(Self::map_search_items(data.data))
    }

    /// Recent catalog pages (empty query = full catalog, last pages are
    /// the newest additions; verified live 2026-12-12). Dramachi exposes
    /// no category/homepage endpoint — `filter`/`category` params are
    /// ignored — but every item carries a real `category`/`content`
    /// field, so anime is filtered on that, never guessed from titles.
    async fn recent_pages(
        &self,
        page: usize,
        span: usize,
    ) -> Result<Vec<DramachiSearchItem>, DramachiError> {
        let first = self.search_page("", 1).await?;
        let last = first.last_page.unwrap_or(1).max(1);
        let end = last.saturating_sub((page.max(1) - 1) * span);
        if end == 0 {
            return Ok(Vec::new());
        }
        let start = end.saturating_sub(span - 1).max(1);
        let fetches = (start..=end).map(|p| self.search_page("", p));
        let mut items = Vec::new();
        let mut first_err: Option<DramachiError> = None;
        for result in futures::future::join_all(fetches).await {
            match result {
                Ok(data) => items.extend(data.data),
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        if items.is_empty() {
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        items.sort_by_key(|i| {
            std::cmp::Reverse(
                i.date
                    .as_deref()
                    .and_then(|d| d.trim().parse::<i64>().ok())
                    .unwrap_or(0),
            )
        });
        Ok(items)
    }

    /// Newest anime additions, filtered on the item's own
    /// category/content == "anime".
    pub async fn anime_catalog(&self, page: usize) -> Result<Vec<CatalogItem>, DramachiError> {
        let items = self.recent_pages(page, 12).await?;
        let anime: Vec<_> = items
            .into_iter()
            .filter(|i| {
                [i.category.as_deref(), i.content.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|c| c.eq_ignore_ascii_case("anime"))
            })
            .collect();
        let mut seen = std::collections::HashSet::new();
        Ok(Self::map_search_items(anime)
            .into_iter()
            .filter(|i| seen.insert(i.id.value.clone()))
            .take(60)
            .collect())
    }

    /// Newest additions across all categories (merged Browse feed).
    pub async fn recent_catalog(&self, page: usize) -> Result<Vec<CatalogItem>, DramachiError> {
        let items = self.recent_pages(page, 3).await?;
        let mut seen = std::collections::HashSet::new();
        Ok(Self::map_search_items(items)
            .into_iter()
            .filter(|i| seen.insert(i.id.value.clone()))
            .take(40)
            .collect())
    }

    pub async fn details(&self, id: &str) -> Result<MediaDetails, DramachiError> {
        let (title_id, target_dub_rip) = match id.split_once("::") {
            Some((t_id, rip)) => (t_id.trim(), Some(rip.trim())),
            None => (id.trim(), None),
        };

        if title_id.is_empty() {
            return Err(DramachiError::NotFound);
        }

        let data = self.fetch_title_details(title_id).await?;

        let album = data
            .album
            .as_ref()
            .and_then(|a| a.first())
            .ok_or(DramachiError::NotFound)?;

        let is_movie = album
            .content
            .as_deref()
            .map(|c| c.eq_ignore_ascii_case("movies") || c.eq_ignore_ascii_case("movie"))
            .unwrap_or(false);

        let media_type = if is_movie {
            MediaType::Movie
        } else {
            MediaType::Series
        };

        let poster_url = album
            .thumb
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(|t| format!("{IMAGE_CDN_BASE}{}", t.trim()));

        let genres: Vec<String> = album
            .genres
            .as_deref()
            .map(|g| {
                g.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let stars: Vec<String> = data
            .cast
            .unwrap_or_default()
            .into_iter()
            .map(|c| c.name)
            .filter(|n| !n.trim().is_empty())
            .collect();

        let mut sorted_season_keys: Vec<String> = data
            .seasons
            .as_ref()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();

        sorted_season_keys.sort_by_key(|k| extract_leading_season_number(k).unwrap_or(usize::MAX));

        let mut seasons_vec = Vec::new();
        let mut dubs_vec = Vec::new();

        if let Some(seasons_map) = data.seasons {
            for (season_key, group) in &seasons_map {
                if let Some(versions) = &group.versions {
                    for version in versions {
                        let label = if seasons_map.len() > 1 {
                            format!("{}: {}", season_key, version.version_name)
                        } else {
                            version.version_name.clone()
                        };
                        let composite_subject_id = format!("{}::{}", title_id, version.rip);
                        dubs_vec.push(AudioTrackOption {
                            subject_id: composite_subject_id,
                            // Normalised named language / Original;
                            // vague multi/dual never shown. Label
                            // keeps the raw version_name.
                            language: crate::providers::language::normalize_language_field(
                                &version.version_name,
                            )
                            .unwrap_or_else(|| version.version_name.clone()),
                            label,
                        });
                    }
                }
            }

            // Hindi > English > Original (strict user rule); the
            // old Original-first sort buried the Hindi rip.
            dubs_vec.sort_by_key(|d| rip_priority(&d.language));
            let mut seen_dubs = std::collections::HashSet::new();
            dubs_vec.retain(|d| seen_dubs.insert(d.subject_id.clone()));

            if media_type == MediaType::Series {
                let mut season_rips = Vec::new();
                for key in &sorted_season_keys {
                    let rip_for_season = seasons_map
                        .get(key)
                        .and_then(|g| g.versions.as_ref())
                        .and_then(|versions| {
                            if let Some(target) = target_dub_rip {
                                versions
                                    .iter()
                                    .find(|v| v.rip == target)
                                    .map(|v| v.rip.clone())
                            } else {
                                None
                            }
                            .or_else(|| versions.first().map(|v| v.rip.clone()))
                        })
                        .unwrap_or_else(|| key.clone());

                    let season_num = extract_leading_season_number(key).unwrap_or(1);
                    season_rips.push((season_num, rip_for_season));
                }

                let season_futures: Vec<_> = season_rips
                    .into_iter()
                    .map(|(season_num, rip)| {
                        let rip_clone = rip.clone();
                        async move {
                            let episodes = self
                                .fetch_episodes(title_id, &rip_clone)
                                .await
                                .unwrap_or_default();
                            // No fake Episode 1: an empty episode
                            // list is an empty season (dropped
                            // below), never an invented episode.
                            let mut seen_ep_numbers = std::collections::HashSet::new();
                            let mut unique_eps = Vec::new();
                            for (idx, ep) in episodes.iter().enumerate() {
                                let ep_num = parse_episode_number(&ep.f_title).unwrap_or(idx + 1);
                                if seen_ep_numbers.insert(ep_num) {
                                    let clean_title = clean_episode_title(&ep.f_title);
                                    unique_eps.push(Episode {
                                        season: season_num,
                                        number: ep_num,
                                        title: Some(clean_title),
                                        overview: None,
                                    });
                                }
                            }
                            unique_eps.sort_by_key(|e| e.number);
                            let eps_models = unique_eps;
                            Season {
                                number: season_num,
                                episodes: eps_models,
                            }
                        }
                    })
                    .collect();

                seasons_vec = futures::future::join_all(season_futures)
                    .await
                    .into_iter()
                    .filter(|season| !season.episodes.is_empty())
                    .collect();
            }
        }

        let primary_id = target_dub_rip
            .map(|rip| format!("{title_id}::{rip}"))
            .unwrap_or_else(|| title_id.to_string());

        Ok(MediaDetails {
            id: ProviderMediaId {
                provider: ProviderKind::Dramachi,
                value: primary_id,
            },
            title: album.title.clone(),
            media_type,
            year: album.year.clone().filter(|y| !y.trim().is_empty()),
            description: album.storyline.clone().filter(|s| !s.trim().is_empty()),
            tagline: None,
            imdb_rating: None,
            director: album.director.clone().filter(|d| !d.trim().is_empty()),
            stars: if stars.is_empty() {
                None
            } else {
                Some(stars.join(", "))
            },
            prints: None,
            audios: None,
            poster_url,
            duration: None,
            genres,
            seasons: seasons_vec,
            dubs: dubs_vec,
            alt_titles: Vec::new(),
            ids: Default::default(),
        })
    }

    pub async fn fetch_episodes(
        &self,
        title_id: &str,
        rip: &str,
    ) -> Result<Vec<DramachiEpisodeItem>, DramachiError> {
        let key = (title_id.to_string(), rip.to_string());
        if let Ok(lock) = self.eplist_cache.lock()
            && let Some((ts, cached)) = lock.get(&key)
            && ts.elapsed() < Duration::from_secs(60)
        {
            return Ok(cached.clone());
        }
        let url = format!(
            "{}?interface=eplist&season={}&id={}",
            self.base_url,
            encode_param(rip),
            encode_param(title_id)
        );

        let resp = self.client.get(&url).send().await?.error_for_status()?;
        let data: DramachiEpisodeListResponse = resp
            .json()
            .await
            .map_err(|e| DramachiError::Parsing(format!("failed to parse episode list: {e}")))?;

        let mut episodes = data.episode_list.unwrap_or_default();
        episodes.sort_by_key(|ep| parse_episode_number(&ep.f_title).unwrap_or(usize::MAX));
        if let Ok(mut lock) = self.eplist_cache.lock() {
            lock.retain(|_, (ts, _)| ts.elapsed() < Duration::from_secs(60));
            if lock.len() >= 16 {
                if let Some(oldest_key) = lock
                    .iter()
                    .min_by_key(|(_, (ts, _))| *ts)
                    .map(|(k, _)| k.clone())
                {
                    lock.remove(&oldest_key);
                }
            }
            lock.insert(key, (std::time::Instant::now(), episodes.clone()));
        }
        Ok(episodes)
    }

    pub async fn fetch_file_stream(
        &self,
        fid: &str,
        disk: &str,
    ) -> Result<(String, String), DramachiError> {
        let url = format!(
            "{}?interface=getFile&fid={}&findex={}",
            self.base_url,
            encode_param(fid),
            encode_param(disk)
        );

        let resp = self.client.get(&url).send().await?;
        let data: DramachiFileInfoResponse = resp.json().await.map_err(|e| {
            DramachiError::Parsing(format!("failed to parse getFile response: {e}"))
        })?;

        let host_info = data
            .host_info
            .ok_or_else(|| DramachiError::Parsing("missing hostInfo in getFile".to_string()))?;

        let file_info = data
            .file_info
            .as_ref()
            .and_then(|f| f.first())
            .ok_or(DramachiError::NotFound)?;

        let raw_url = file_info
            .url
            .as_deref()
            .ok_or_else(|| DramachiError::Parsing("missing url in fileInfo".to_string()))?;

        let filename = file_info
            .filename
            .clone()
            .or_else(|| file_info.f_title.clone())
            .unwrap_or_else(|| format!("{fid}.mkv"));

        let host = host_info.host.trim().trim_end_matches('/');
        if host.is_empty() || host.contains("://") || host.contains('/') || host.contains('@') {
            return Err(DramachiError::Parsing(
                "invalid hostInfo host in getFile".to_string(),
            ));
        }
        let stream_url = format!("https://{host}/cdn/{}", raw_url.trim_start_matches('/'));
        let parsed = url::Url::parse(&stream_url)
            .map_err(|e| DramachiError::Parsing(format!("invalid stream url: {e}")))?;
        if parsed.scheme() != "https" && parsed.scheme() != "http" {
            return Err(DramachiError::Parsing(
                "unsupported stream url scheme".to_string(),
            ));
        }

        Ok((stream_url, filename))
    }

    pub async fn episode_streams(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, DramachiError> {
        let (title_id, target_rip) = match id.split_once("::") {
            Some((t_id, rip)) => (t_id.trim(), Some(rip.trim())),
            None => (id.trim(), None),
        };
        if title_id.is_empty() {
            return Err(DramachiError::NotFound);
        }

        // Phase 2 multi-rip fan-out: Hindi > English > Original
        // rips from the EXACT season group, capped at 3, fetched
        // in parallel and merged. Fan-out rips need exact episode
        // evidence (no positional fallback); only the primary rip
        // keeps the old positional fallback. A missing exact
        // season group never falls back to another season's rip.
        let plans = match self.fetch_title_details(title_id).await {
            Ok(data) => {
                let plans = select_rip_plans(&data, season, target_rip);
                if plans.is_empty() && data.seasons.as_ref().is_none_or(|m| m.is_empty()) {
                    // No season metadata at all: keep the old
                    // guessed-rip single fetch.
                    vec![RipPlan {
                        rip: if season > 0 {
                            format!("Season {season:02}")
                        } else {
                            "hd Rip".to_string()
                        },
                        version_name: None,
                        primary: true,
                    }]
                } else {
                    plans
                }
            }
            Err(e) => match target_rip {
                // Explicit rip id still works without details;
                // language stamps from f_title then.
                Some(rip) => vec![RipPlan {
                    rip: rip.to_string(),
                    version_name: None,
                    primary: true,
                }],
                None => return Err(e),
            },
        };
        if plans.is_empty() {
            return Ok(Vec::new());
        }

        let plan_futs = plans.iter().map(|plan| async move {
            let result = self.fetch_episodes(title_id, &plan.rip).await;
            (plan.clone(), result)
        });
        let plan_results = futures::future::join_all(plan_futs).await;

        let mut matched: Vec<(RipPlan, DramachiEpisodeItem)> = Vec::new();
        let mut eplist_errors: Vec<DramachiError> = Vec::new();
        for (plan, result) in plan_results {
            match result {
                Ok(episodes) => {
                    for ep in matched_episode_items(&episodes, season, episode, plan.primary) {
                        matched.push((plan.clone(), ep.clone()));
                    }
                }
                Err(e) => {
                    log::warn!("dramachi eplist failed for rip {}: {e}", plan.rip);
                    eplist_errors.push(e);
                }
            }
        }

        let stream_futs: Vec<_> = matched
            .into_iter()
            .filter(|(_, ep)| !ep.fid.is_empty() && !ep.disk.is_empty())
            .map(|(plan, ep)| {
                let ep_fid = ep.fid.clone();
                let ep_disk = ep.disk.clone();
                let ep_quality = ep.quality.clone();
                let ep_size = ep.size.clone();
                let ep_language = rip_language(plan.version_name.as_deref(), &ep.f_title);
                async move {
                    match self.fetch_file_stream(&ep_fid, &ep_disk).await {
                        Ok((stream_url, filename)) => {
                            let quality = ep_quality.filter(|q| !q.is_empty());
                            let size_bytes = crate::providers::models::parse_size_bytes(
                                ep_size.as_deref().unwrap_or_default(),
                            );
                            let language = ep_language.or_else(|| {
                                crate::providers::language::detect_language_label(
                                    &filename, false, ", ",
                                )
                            });
                            Some(Release {
                                provider: ProviderKind::Dramachi,
                                filename,
                                quality,
                                codec: None,
                                language,
                                size_bytes,
                                season: if season > 0 { Some(season) } else { None },
                                episode: if episode > 0 { Some(episode) } else { None },
                                mirrors: vec![SourceMirror {
                                    label: "Dramachi CDN".to_string(),
                                    resolver_url: stream_url,
                                    headers: vec![],
                                    direct_file: true,
                                }],
                                resource_id: Some(ep_fid),
                                file_idx: None,
                                seeders: None,
                            })
                        }
                        Err(err) => {
                            log::warn!("failed to resolve Dramachi stream for fid {ep_fid}: {err}");
                            // Marker release = getFile failed;
                            // all-fail must be CouldntCheck below,
                            // never Ok(empty) proven-none (§1).
                            Some(Release {
                                provider: ProviderKind::Dramachi,
                                filename: String::new(),
                                quality: None,
                                codec: None,
                                language: None,
                                size_bytes: None,
                                season: None,
                                episode: None,
                                mirrors: vec![],
                                resource_id: None,
                                file_idx: None,
                                seeders: None,
                            })
                        }
                    }
                }
            })
            .collect();

        let resolved: Vec<Release> = futures::future::join_all(stream_futs)
            .await
            .into_iter()
            .flatten()
            .collect();

        let had_file_failure = resolved.iter().any(|r| r.mirrors.is_empty());
        // Dedupe merged rips by base URL, preserving Hindi label.
        let mut releases: Vec<Release> = Vec::new();
        let mut seen_urls: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for rel in resolved.into_iter().filter(|r| !r.mirrors.is_empty()) {
            if let Some(url) = rel.direct_url() {
                let base = url.split('?').next().unwrap_or(url).to_string();
                if let Some(&idx) = seen_urls.get(&base) {
                    crate::providers::language::merge_language_label(
                        &mut releases[idx].language,
                        rel.language.clone(),
                    );
                    continue;
                }
                seen_urls.insert(base, releases.len());
            }
            releases.push(rel);
        }
        if releases.is_empty() && had_file_failure {
            return Err(DramachiError::Parsing(
                "all Dramachi getFile resolutions failed".to_string(),
            ));
        }
        if releases.is_empty() && !eplist_errors.is_empty() {
            // A rip couldn't be checked: never proven-none.
            return Err(eplist_errors.into_iter().next().unwrap());
        }
        releases.sort_by_key(|r| std::cmp::Reverse(r.resolution_i64()));
        Ok(releases)
    }
}

/// True when a reqwest error is worth one retry: a timeout, a connect
/// failure, or a 5xx / 429 status. Anything else (4xx, decode error)
/// would fail identically on a retry.
fn is_transient_reqwest_error(e: &reqwest::Error) -> bool {
    if e.is_timeout() || e.is_connect() {
        return true;
    }
    match e.status() {
        Some(status) => {
            status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS
        }
        None => false,
    }
}

/// Hindi > English > Original > other named > vague.
fn rip_priority(version_name: &str) -> usize {
    let named = crate::providers::language::detect_named_languages(version_name, false);
    if named.contains(&"Hindi") {
        0
    } else if named.contains(&"English") {
        1
    } else if version_name.trim().eq_ignore_ascii_case("original")
        || version_name.trim().eq_ignore_ascii_case("orig")
    {
        2
    } else if !named.is_empty() {
        3
    } else {
        4
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RipPlan {
    rip: String,
    version_name: Option<String>,
    primary: bool,
}

fn group_season_number(key: &str, group: &DramachiSeasonGroup) -> Option<usize> {
    extract_leading_season_number(key).or_else(|| extract_leading_season_number(&group.season_name))
}

/// Rip plans for one episode (phase 2): versions from the exact
/// season group only (unnumbered group counts as season 1, the
/// details listing's own convention; movies take all groups),
/// Hindi > English > Original, capped at 3 rips total, deduped
/// by rip. An explicit target rip is always primary; the rest
/// still fan out behind it. No exact group + no target = no
/// plans — never another season's rip.
fn select_rip_plans(
    data: &DramachiTitleDetailsResponse,
    season: usize,
    target_rip: Option<&str>,
) -> Vec<RipPlan> {
    let mut eligible: Vec<(String, String)> = Vec::new(); // (rip, version_name)
    if let Some(seasons) = &data.seasons {
        let mut keys: Vec<&String> = seasons.keys().collect();
        keys.sort();
        for key in keys {
            let group = &seasons[key];
            let group_season = group_season_number(key, group);
            let exact = season == 0
                || group_season == Some(season)
                || (season == 1 && group_season.is_none());
            if !exact {
                continue;
            }
            if let Some(versions) = &group.versions {
                for version in versions {
                    if !version.rip.is_empty()
                        && !eligible.iter().any(|(rip, _)| rip == &version.rip)
                    {
                        eligible.push((version.rip.clone(), version.version_name.clone()));
                    }
                }
            }
        }
    }
    eligible.sort_by_key(|(_, version_name)| rip_priority(version_name));

    let mut plans: Vec<RipPlan> = Vec::new();
    if let Some(target) = target_rip {
        plans.push(RipPlan {
            rip: target.to_string(),
            version_name: version_name_for_rip(data, season, target),
            primary: true,
        });
    }
    // One rip per language tier first (Hindi, English, Original),
    // extra same-tier copies only if a slot remains.
    for pass in 0..2 {
        for (rip, version_name) in &eligible {
            if plans.len() >= 3 {
                break;
            }
            if plans.iter().any(|p| &p.rip == rip) {
                continue;
            }
            if pass == 0
                && plans.iter().any(|p| {
                    rip_priority(p.version_name.as_deref().unwrap_or_default())
                        == rip_priority(version_name)
                })
            {
                continue;
            }
            plans.push(RipPlan {
                rip: rip.clone(),
                version_name: Some(version_name.clone()),
                primary: plans.is_empty(),
            });
        }
    }
    plans
}

/// Season named by an f_title "SxxEyy" marker, if present.
fn f_title_season(f_title: &str) -> Option<usize> {
    let upper = f_title.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] != b'S' {
            continue;
        }
        if i > 0 && bytes[i - 1].is_ascii_alphabetic() {
            continue;
        }
        let rest = &upper[i + 1..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() || digits.len() > 2 {
            continue;
        }
        let after = &rest[digits.len()..];
        if after.starts_with('E')
            && after[1..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
        {
            return digits.parse().ok();
        }
    }
    None
}

/// Exact-episode matching per rip. Fan-out (non-primary) rips
/// require exact episode evidence and a non-contradicting season
/// marker; only the primary rip keeps positional fallback, and
/// even it never crosses a contradicting season marker.
fn matched_episode_items<'a>(
    episodes: &'a [DramachiEpisodeItem],
    season: usize,
    episode: usize,
    primary: bool,
) -> Vec<&'a DramachiEpisodeItem> {
    if season == 0 && episode == 0 {
        // Movie mode: the list is file variants/parts of one
        // movie. Sample/trailer/teaser/preview entries and split
        // part>=2 are not the movie; cap the fan-out so a long
        // variant list cannot burn the resolve budget.
        return episodes
            .iter()
            .filter(|ep| !is_movie_junk_title(&ep.f_title))
            .take(8)
            .collect();
    }
    let season_ok =
        |ep: &DramachiEpisodeItem| f_title_season(&ep.f_title).is_none_or(|s| s == season);
    let exact: Vec<&DramachiEpisodeItem> = episodes
        .iter()
        .filter(|ep| season_ok(ep) && parse_episode_number(&ep.f_title) == Some(episode))
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    if primary && episode > 0 && episode <= episodes.len() {
        let candidate = &episodes[episode - 1];
        // Positional fallback only when the candidate does not
        // provably name a different episode: a list missing E2
        // puts E3 at position 2, and playing it is a silent
        // wrong episode (dead-Best fix).
        let ep_ok = parse_episode_number(&candidate.f_title).is_none_or(|n| n == episode);
        if season_ok(candidate) && ep_ok {
            return vec![candidate];
        }
    }
    Vec::new()
}

/// Movie-mode junk f_title: sample/trailer/teaser/preview token,
/// or split part>=2 in split shape (glued part2/cd2, "part 2 of",
/// part after quality/year). A sequel title ("Part Two",
/// "Part 2 2024") stays.
fn is_movie_junk_title(f_title: &str) -> bool {
    let lower = f_title.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens
        .iter()
        .any(|t| matches!(*t, "sample" | "trailer" | "teaser" | "preview"))
    {
        return true;
    }
    let signal = |t: &str| {
        matches!(
            t,
            "480p" | "720p" | "1080p" | "2160p" | "4k" | "web" | "bluray"
        ) || (t.len() == 4 && t.chars().all(|c| c.is_ascii_digit()))
    };
    for (i, token) in tokens.iter().enumerate() {
        for prefix in ["part", "pt", "cd", "disc", "dvd"] {
            if let Some(rest) = token.strip_prefix(prefix)
                && !rest.is_empty()
                && rest.len() <= 2
                && rest.chars().all(|c| c.is_ascii_digit())
                && rest.parse::<usize>().is_ok_and(|n| n >= 2)
            {
                let before = tokens[..i].iter().any(|t| signal(t));
                let after = tokens[i + 1..].iter().any(|t| signal(t));
                if before || !after {
                    return true;
                }
            }
        }
        if *token == "part"
            && let Some(next) = tokens.get(i + 1)
            && next.parse::<usize>().is_ok_and(|n| n >= 2)
            && (tokens.get(i + 2).is_some_and(|t| *t == "of")
                || tokens[..i].iter().any(|t| signal(t)))
        {
            return true;
        }
    }
    false
}

/// Language stamp for a Dramachi rip: version_name first
/// (authoritative, incl. "Original"), then a named language in
/// the episode f_title. Subtitle phrases never count.
fn rip_language(version_name: Option<&str>, f_title: &str) -> Option<String> {
    version_name
        .and_then(crate::providers::language::normalize_language_field)
        .or_else(|| crate::providers::language::detect_language_label(f_title, false, ", "))
}

/// version_name for `rip`, preferring the exact season group.
fn version_name_for_rip(
    data: &DramachiTitleDetailsResponse,
    season: usize,
    rip: &str,
) -> Option<String> {
    let seasons = data.seasons.as_ref()?;
    let mut fallback = None;
    for (key, group) in seasons {
        if let Some(versions) = &group.versions {
            for version in versions {
                if version.rip == rip {
                    if season == 0 || extract_leading_season_number(key) == Some(season) {
                        return Some(version.version_name.clone());
                    }
                    fallback = Some(version.version_name.clone());
                }
            }
        }
    }
    fallback
}

fn extract_leading_season_number(name: &str) -> Option<usize> {
    let lower = name.to_ascii_lowercase();
    let after_season = lower.strip_prefix("season")?.trim();
    let num_str: String = after_season
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    num_str.parse::<usize>().ok()
}

fn parse_episode_number(f_title: &str) -> Option<usize> {
    let cleaned = clean_episode_title(f_title);
    let upper = cleaned.to_ascii_uppercase();
    for prefix in ["EPISODE", "EP.", "EP", "E"] {
        let mut search_from = 0;
        while let Some(rel_pos) = upper[search_from..].find(prefix) {
            let pos = search_from + rel_pos;
            let prev_char = upper[..pos].chars().next_back();
            let valid_boundary = match prev_char {
                None => true,
                Some(ch) => !ch.is_alphabetic() || (prefix == "E" && ch.is_ascii_digit()),
            };
            let after = &upper[pos + prefix.len()..];
            let after_trimmed = after.trim_start_matches([' ', '-', '.', '_']);
            let num_str: String = after_trimmed
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if valid_boundary
                && !num_str.is_empty()
                && let Ok(num) = num_str.parse::<usize>()
            {
                return Some(num);
            }
            search_from = pos + prefix.len();
        }
    }

    if let Some(last_token) = cleaned.split_whitespace().last()
        && let Ok(num) = last_token.parse::<usize>()
    {
        return Some(num);
    }

    None
}
fn clean_episode_title(f_title: &str) -> String {
    let mut title = f_title.trim();
    for suffix in &[
        " 720p",
        " 1080p",
        " 540p",
        " 480p",
        " 360p",
        " DUB",
        " hi DUB",
        " ENG Subbed Full",
    ] {
        if let Some(stripped) = title.strip_suffix(suffix) {
            title = stripped;
        }
    }
    title.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_episode_number_formats() {
        assert_eq!(parse_episode_number("Queen of Tears S01E16"), Some(16));
        assert_eq!(parse_episode_number("Squid Game S02E07 DUB"), Some(7));
        assert_eq!(parse_episode_number("Parasite 2019 001"), Some(1));
        assert_eq!(parse_episode_number("Parasite 2019 002"), Some(2));
        assert_eq!(parse_episode_number("The Mentalist S07E12"), Some(12));
    }

    #[test]
    fn test_extract_leading_season_number() {
        assert_eq!(extract_leading_season_number("Season 01"), Some(1));
        assert_eq!(extract_leading_season_number("Season 2"), Some(2));
        assert_eq!(extract_leading_season_number("Season 07"), Some(7));
        assert_eq!(extract_leading_season_number("hd Rip"), None);
    }

    #[test]
    fn rip_language_from_version_name_and_f_title() {
        assert_eq!(
            rip_language(Some("Hindi Dub"), "Queen of Tears S01E16").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            rip_language(Some("Original"), "Show S01E01 Hindi Dub").as_deref(),
            Some("Original")
        );
        assert_eq!(
            rip_language(None, "Show S01E01 hi DUB").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            rip_language(Some("Dual Audio"), "Show S01E01 ENG Subbed Full"),
            None
        );
    }

    fn title_data() -> DramachiTitleDetailsResponse {
        serde_json::from_value(serde_json::json!({
            "seasons": {
                "Season 01": {"season_name": "Season 01", "versions": [
                    {"version_name": "Original", "rip": "S01 Orig"},
                    {"version_name": "English Dub", "rip": "S01 ENG"},
                    {"version_name": "Hindi Dub", "rip": "S01 HI"},
                    {"version_name": "Hindi Dub", "rip": "S01 HI2"}
                ]},
                "Season 02": {"season_name": "Season 02", "versions": [
                    {"version_name": "Hindi Dub", "rip": "S02 HI"}
                ]}
            }
        }))
        .unwrap()
    }

    #[test]
    fn rip_plans_exact_season_hindi_first_capped() {
        let data = title_data();
        let plans = select_rip_plans(&data, 1, None);
        assert_eq!(plans.len(), 3);
        assert_eq!(plans[0].rip, "S01 HI");
        assert!(plans[0].primary);
        assert_eq!(plans[1].rip, "S01 ENG");
        assert_eq!(plans[2].rip, "S01 Orig");
        // Season 2 never borrows season 1 rips and vice versa.
        let plans = select_rip_plans(&data, 2, None);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].rip, "S02 HI");
        // Missing exact season: no plans, no wrong-season fallback.
        assert!(select_rip_plans(&data, 3, None).is_empty());
        // Explicit target stays primary, fan-out behind it.
        let plans = select_rip_plans(&data, 1, Some("S01 Orig"));
        assert_eq!(plans[0].rip, "S01 Orig");
        assert!(plans[0].primary);
        assert_eq!(plans[1].rip, "S01 HI");
        assert_eq!(plans.len(), 3);
    }

    #[test]
    fn matched_items_exact_for_fanout_positional_primary_only() {
        let item = |f_title: &str| DramachiEpisodeItem {
            f_title: f_title.into(),
            fid: "1".into(),
            disk: "d".into(),
            ..Default::default()
        };
        let eps = vec![
            item("Show S01E01"),
            item("Show S01E02"),
            item("Show S01E03"),
        ];
        assert_eq!(matched_episode_items(&eps, 1, 2, false).len(), 1);
        assert_eq!(
            matched_episode_items(&eps, 1, 2, false)[0].f_title,
            "Show S01E02"
        );
        // Unnumbered list: fan-out gets nothing, primary positional.
        let unnumbered = vec![item("Show Part A"), item("Show Part B")];
        assert!(matched_episode_items(&unnumbered, 1, 2, false).is_empty());
        assert_eq!(matched_episode_items(&unnumbered, 1, 2, true).len(), 1);
        // Wrong-season marker never matches, even primary positional.
        let wrong = vec![item("Show S02E01"), item("Show S02E02")];
        assert!(matched_episode_items(&wrong, 1, 2, true).is_empty());
        assert!(matched_episode_items(&wrong, 1, 2, false).is_empty());
        // Missing E2: position 2 holds E3 — positional must not
        // silently play the wrong episode.
        let missing = vec![
            item("Show S01E01"),
            item("Show S01E03"),
            item("Show S01E04"),
        ];
        assert!(matched_episode_items(&missing, 1, 2, true).is_empty());
        // Movie mode: junk filtered, sequel Part Two kept, capped.
        let movie = vec![
            item("Movie 2024 1080p"),
            item("Movie Sample"),
            item("Movie Trailer"),
            item("Movie 2024 1080p part2"),
            item("Movie Part Two 2024 1080p"),
        ];
        let kept: Vec<&str> = matched_episode_items(&movie, 0, 0, true)
            .iter()
            .map(|e| e.f_title.as_str())
            .collect();
        assert_eq!(kept, vec!["Movie 2024 1080p", "Movie Part Two 2024 1080p"]);
        let many: Vec<_> = (0..20)
            .map(|i| item(&format!("Movie 2024 {}p", 360 + i)))
            .collect();
        assert_eq!(matched_episode_items(&many, 0, 0, true).len(), 8);
    }

    #[test]
    fn test_parse_size_to_bytes() {
        assert_eq!(
            crate::providers::models::parse_size_bytes("218.32 MB"),
            Some(228925112)
        );
        assert_eq!(
            crate::providers::models::parse_size_bytes("1.5 GB"),
            Some(1610612736)
        );
        assert_eq!(crate::providers::models::parse_size_bytes(""), None);
    }
}
