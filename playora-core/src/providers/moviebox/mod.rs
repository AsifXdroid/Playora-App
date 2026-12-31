pub mod adapt;
pub mod client;
pub mod crypto;
pub mod session;
pub mod title;

pub use title::clean_moviebox_title;

pub const STREAM_REFERER: &str = "https://sportslive.wine";
use crate::providers::models::{CatalogItem, MediaDetails, ProviderError, ProviderKind};
use crate::providers::{Provider, ProviderCapabilities};

impl From<ScraperError> for ProviderError {
    fn from(err: ScraperError) -> Self {
        match err {
            ScraperError::Reqwest(e) => ProviderError::Network(e.to_string()),
            ScraperError::ApiStatus(429) => ProviderError::RateLimited(None),
            ScraperError::RateLimited(secs) => ProviderError::RateLimited(secs),
            ScraperError::ApiStatus(404) => ProviderError::NotFound,
            ScraperError::ApiStatus(s) => ProviderError::Unavailable(format!("HTTP status {s}")),
            ScraperError::HostsExhausted => {
                ProviderError::Unavailable("All hosts exhausted".to_string())
            }
            ScraperError::HostError(msg) => ProviderError::Network(msg),
            ScraperError::Json(e) => ProviderError::Parsing(e.to_string()),
            ScraperError::RegionBlocked => ProviderError::Unavailable(
                "Blocked (Service not available in current region)".to_string(),
            ),
            ScraperError::MissingToken => ProviderError::Unavailable("Missing token".to_string()),
        }
    }
}

impl Provider for client::MovieBoxClient {
    fn id(&self) -> ProviderKind {
        ProviderKind::MovieBox
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_search: true,
            supports_pagination: true,
            supports_series: true,
            supports_subtitles: true,
            supports_homepage: true,
        }
    }

    async fn search(&self, query: &str, page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        let json = self
            .search(query, page)
            .await
            .map_err(ProviderError::from)?;
        Ok(adapt::moviebox_search_json_to_catalog(&json))
    }

    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
        let json = self.get_details(id).await.map_err(ProviderError::from)?;
        adapt::moviebox_details_json_to_media_details(&json)
    }
}

/// Push unless the same base URL is already present; a duplicate
/// copy's better language label (above all Hindi) merges into the
/// kept copy instead of being dropped with it (phase 1).
fn push_release_deduped(
    releases: &mut Vec<crate::providers::models::Release>,
    seen: &mut std::collections::HashMap<String, usize>,
    rel: crate::providers::models::Release,
) {
    if let Some(url) = rel.direct_url() {
        let base = url.split('?').next().unwrap_or(url).to_string();
        if !base.is_empty() {
            if let Some(&idx) = seen.get(&base) {
                crate::providers::language::merge_language_label(
                    &mut releases[idx].language,
                    rel.language.clone(),
                );
                return;
            }
            seen.insert(base, releases.len());
        }
    }
    releases.push(rel);
}


/// Sibling dubs worth stream-fetching (phase 2): Hindi first,
/// then English, primary + siblings capped at 3 subjects total.
/// Only fetched when the primary pool lacks that tier — a Hindi
/// primary needs no fan-out, an English primary only Hindi.
/// Generic "Dub"/Unknown/Original siblings are never fetched or
/// stamped as Hindi/English.
fn select_sibling_dubs(
    dubs: &[crate::providers::models::AudioTrackOption],
    primary_id: &str,
    has_hindi: bool,
    has_english: bool,
) -> Vec<crate::providers::models::AudioTrackOption> {
    let mut seen = std::collections::HashSet::new();
    let mut hindi = None;
    let mut english = None;
    for dub in dubs {
        if dub.subject_id.is_empty()
            || dub.subject_id == primary_id
            || !seen.insert(dub.subject_id.clone())
        {
            continue;
        }
        let named = crate::providers::language::detect_named_languages(&dub.language, false);
        if named.contains(&"Hindi") && hindi.is_none() {
            hindi = Some(dub.clone());
        } else if named.contains(&"English") && english.is_none() {
            english = Some(dub.clone());
        }
    }
    let mut out = Vec::new();
    if !has_hindi {
        if let Some(d) = hindi {
            out.push(d);
        }
    }
    if !has_english {
        if let Some(d) = english {
            out.push(d);
        }
    }
    out.truncate(2); // primary + at most 2 siblings = cap 3
    out
}

fn pool_has_language(releases: &[crate::providers::models::Release], language: &str) -> bool {
    releases.iter().any(|r| {
        !r.mirrors.is_empty()
            && !r.is_preview()
            && crate::providers::language::detect_named_languages(
                r.language.as_deref().unwrap_or_default(),
                false,
            )
            .contains(&language)
    })
}

impl client::MovieBoxClient {
    /// One subject's streams + its dub siblings. No fan-out here:
    /// siblings are fetched by the ReleaseProvider wrapper, so
    /// fan-out can never recurse.
    async fn episode_streams_inner(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> (
        Result<Vec<crate::providers::models::Release>, ProviderError>,
        Vec<crate::providers::models::AudioTrackOption>,
    ) {
        let resource_path = episode_resource_path(id, season, episode);
        let details_path = format!("/wefeed-mobile-bff/subject-api/get?subjectId={id}");
        let (details_res, play_info_res, resources_res) = tokio::join!(
            self.get(&details_path),
            self.get_play_info(id, season, episode),
            self.get(&resource_path)
        );

        let mut releases = Vec::new();
        let mut seen_urls = std::collections::HashMap::new();
        let mut placeholders = 0;
        let mut play_info_error = None;
        let mut dubs = Vec::new();

        match details_res {
            Ok(json) => {
                dubs = adapt::moviebox_dubs_from_details_json(&json);
                for rel in adapt::moviebox_detector_json_to_releases(
                    &json,
                    season,
                    episode,
                    self.user_agent(),
                ) {
                    push_release_deduped(&mut releases, &mut seen_urls, rel);
                }
            }
            Err(error) => log::warn!("moviebox subject details failed: {error}"),
        }

        match play_info_res {
            Ok(json) => {
                placeholders += placeholder_stream_count(&json);
                for rel in adapt::moviebox_play_info_json_to_releases(
                    &json,
                    season,
                    episode,
                    self.user_agent(),
                ) {
                    push_release_deduped(&mut releases, &mut seen_urls, rel);
                }
            }
            Err(error) => {
                log::warn!("moviebox play-info failed: {error}");
                play_info_error = Some(error);
            }
        }

        let items = match resources_res {
            Ok(payload) => payload
                .get("list")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            Err(error) if releases.is_empty() => {
                log::warn!("moviebox resource listing failed: {error}");
                let page = episode.saturating_sub(1) / 20 + 1;
                match self.fetch_resource_page(id, season, episode, 0, page).await {
                    Ok((items, _)) => items,
                    Err(e) => return (Err(ProviderError::from(e)), dubs),
                }
            }
            Err(error) => {
                log::warn!("moviebox resource listing failed: {error}");
                Vec::new()
            }
        };
        for item in items {
            let mut rel = adapt::moviebox_resource_item_to_release(&item);
            if (season != 0 || episode != 0)
                && (rel.season != Some(season) || rel.episode != Some(episode))
            {
                continue;
            }
            if rel.mirrors.is_empty() {
                let origin = item
                    .get("resourceLink")
                    .or_else(|| item.get("url"))
                    .and_then(Value::as_str)
                    .filter(|url| adapt::is_deprecation_notice_url(url));
                let (Some(resource_id), Some(origin)) = (rel.resource_id.as_deref(), origin) else {
                    continue;
                };
                placeholders += 1;
                let payload = match self.get_resource_position(id, resource_id, origin).await {
                    Ok(payload) => payload,
                    Err(error) => {
                        log::warn!("moviebox direct file recovery failed: {error}");
                        continue;
                    }
                };
                let Some(recovered) = adapt::moviebox_resource_position_json_to_release(
                    &payload,
                    &rel,
                    self.user_agent(),
                ) else {
                    continue;
                };
                rel = recovered;
            }
            for mirror in &mut rel.mirrors {
                if mirror.headers.is_empty() {
                    mirror
                        .headers
                        .push(("User-Agent".to_string(), self.user_agent().to_string()));
                }
            }
            push_release_deduped(&mut releases, &mut seen_urls, rel);
        }

        if releases.is_empty() {
            log::warn!(
                "moviebox returned no playable files for {id} s{season}e{episode} ({placeholders} placeholder clips)"
            );
            return (Err(empty_streams_error(placeholders, play_info_error)), dubs);
        }

        releases.sort_by(|left, right| {
            left.is_preview()
                .cmp(&right.is_preview())
                .then_with(|| right.resolution_u64().cmp(&left.resolution_u64()))
                .then_with(|| right.size_bytes.cmp(&left.size_bytes))
        });

        (Ok(releases), dubs)
    }
}

impl crate::providers::ReleaseProvider for client::MovieBoxClient {
    async fn episode_streams(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<crate::providers::models::Release>, ProviderError> {
        // Phase 2 sibling fan-out: known Hindi/English dub
        // subject_ids are stream-fetched in parallel (primary +
        // Hindi + English, cap 3 subjects), language stamped from
        // the dub entry, exact season/episode only, deduped by
        // base URL preserving Hindi. Siblings only fill tiers the
        // primary pool lacks, so a Hindi primary costs no extra
        // requests. Merging never swaps a manual pick — that is
        // UI state over release identity, untouched here.
        let (primary_res, dubs) = self.episode_streams_inner(id, season, episode).await;
        let primary_releases: &[crate::providers::models::Release] =
            primary_res.as_deref().unwrap_or(&[]);
        let siblings = select_sibling_dubs(
            &dubs,
            id,
            pool_has_language(primary_releases, "Hindi"),
            pool_has_language(primary_releases, "English"),
        );
        if siblings.is_empty() {
            return primary_res;
        }
        let sibling_futs = siblings.iter().map(|dub| async move {
            let (res, _) = self
                .episode_streams_inner(&dub.subject_id, season, episode)
                .await;
            (dub.clone(), res)
        });
        let sibling_results = futures::future::join_all(sibling_futs).await;

        let mut releases = primary_res.as_ref().cloned().unwrap_or_default();
        let mut seen_urls: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        // Seed dedupe with the primary pool (rebuild in place).
        let primary_pool = std::mem::take(&mut releases);
        for rel in primary_pool {
            push_release_deduped(&mut releases, &mut seen_urls, rel);
        }
        for (dub, res) in sibling_results {
            match res {
                Ok(rels) => {
                    for mut rel in rels {
                        // Wrong-episode guard: sibling releases
                        // must carry exact season/episode evidence.
                        if (season != 0 || episode != 0)
                            && (rel.season != Some(season) || rel.episode != Some(episode))
                        {
                            continue;
                        }
                        crate::providers::language::merge_language_label(
                            &mut rel.language,
                            Some(dub.language.clone()),
                        );
                        push_release_deduped(&mut releases, &mut seen_urls, rel);
                    }
                }
                Err(error) => {
                    log::warn!(
                        "moviebox sibling {} ({}) streams failed: {error}",
                        dub.subject_id,
                        dub.language
                    );
                }
            }
        }
        if releases.is_empty() {
            return primary_res;
        }
        releases.sort_by(|left, right| {
            left.is_preview()
                .cmp(&right.is_preview())
                .then_with(|| right.resolution_u64().cmp(&left.resolution_u64()))
                .then_with(|| right.size_bytes.cmp(&left.size_bytes))
        });
        Ok(releases)
    }
}

use client::{MovieBoxClient, ScraperError};
use serde_json::{Value, json};

impl MovieBoxClient {
    pub async fn get_resource_position(
        &self,
        subject_id: &str,
        resource_id: &str,
        failed_url: &str,
    ) -> Result<Value, ScraperError> {
        self.get(&resource_position_path(subject_id, resource_id, failed_url))
            .await
    }

    pub async fn get_play_info(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Value, ScraperError> {
        let path = if season == 0 && episode == 0 {
            format!(
                "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={}",
                subject_id
            )
        } else {
            format!(
                "/wefeed-mobile-bff/subject-api/play-info/v2?subjectId={}&se={}&ep={}",
                subject_id, season, episode
            )
        };
        self.get(&path).await
    }
    pub async fn search(&self, query: &str, page: usize) -> Result<Value, ScraperError> {
        let payload = json!({
            "keyword": query,
            "page": page,
            "perPage": 15,
            "subjectType": 0
        });
        self.post("/wefeed-mobile-bff/subject-api/search/v2", &payload)
            .await
    }

    pub async fn suggest(&self, query: &str) -> Result<Value, ScraperError> {
        self.search(query, 1).await
    }

    pub async fn get_details(&self, subject_id: &str) -> Result<Value, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/subject-api/get?subjectId={}",
            subject_id
        );
        let mut details = self.get(&path).await?;

        let stype = details
            .get("subjectType")
            .and_then(|s| s.as_i64())
            .or_else(|| details.get("stype").and_then(|s| s.as_i64()))
            .unwrap_or(1);

        if stype == 2 {
            let season_path = format!(
                "/wefeed-mobile-bff/subject-api/season-info?subjectId={}",
                subject_id
            );
            if let Ok(season_info) = self.get(&season_path).await {
                if let Value::Object(ref mut map) = details {
                    map.insert("seasons".to_string(), season_info);
                }
            }
        }

        Ok(details)
    }

    pub async fn get_homepage(&self, tab_id: &str, page: usize) -> Result<Value, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/tab-operating?page={}&tabId={}&version=",
            page, tab_id
        );
        self.get(&path).await
    }

    pub async fn fetch_resource_page(
        &self,
        subject_id: &str,
        season: usize,
        episode: usize,
        resolution: u32,
        page: usize,
    ) -> Result<(Vec<Value>, Value), ScraperError> {
        let path = resource_page_path(subject_id, season, episode, resolution, page);

        let res = self.get(&path).await?;

        let items = res
            .get("list")
            .and_then(|l| l.as_array())
            .cloned()
            .unwrap_or_default();

        let pager = res.get("pager").cloned().unwrap_or_else(|| json!({}));

        Ok((items, pager))
    }

    pub async fn fetch_collection_resolutions(
        &self,
        subject_id: &str,
    ) -> Result<Vec<u32>, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/subject-api/resource?subjectId={}&page=1&perPage=20",
            subject_id
        );
        let res = self.get(&path).await?;

        let mut resolutions = Vec::new();
        if let Some(cols) = res.get("collectionResolutions").and_then(|c| c.as_array()) {
            for col in cols {
                if let Some(r) = col.get("resolution").and_then(|v| v.as_u64()) {
                    if r > 0 {
                        resolutions.push(r as u32);
                    }
                }
            }
        }

        if resolutions.is_empty() {
            if let Some(list) = res.get("list").and_then(|l| l.as_array()) {
                for item in list {
                    if let Some(r) = item.get("resolution").and_then(|v| v.as_u64()) {
                        let res_u32 = r as u32;
                        if res_u32 > 0 && !resolutions.contains(&res_u32) {
                            resolutions.push(res_u32);
                        }
                    }
                }
            }
        }

        resolutions.sort_by(|a, b| b.cmp(a));

        if resolutions.is_empty() {
            resolutions = vec![1080, 720, 480, 360];
        }
        Ok(resolutions)
    }

    pub async fn get_ext_captions(
        &self,
        subject_id: &str,
        resource_id: &str,
    ) -> Result<Value, ScraperError> {
        let path = format!(
            "/wefeed-mobile-bff/subject-api/get-ext-captions?subjectId={}&resourceId={}",
            subject_id, resource_id
        );
        self.get(&path).await
    }
}

fn resource_position_path(subject_id: &str, resource_id: &str, failed_url: &str) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("subjectId", subject_id)
        .append_pair("resourceId", resource_id)
        .append_pair("failUrl", failed_url)
        .append_pair("failCode", "404")
        .append_pair("resourceNum", "0")
        .append_pair("isVip", "true")
        .finish();
    format!("/wefeed-mobile-bff/subject-api/resource-position/v2?{query}")
}

pub const PLACEHOLDER_ONLY_MESSAGE: &str =
    "MovieBox is serving a placeholder clip instead of this title";

fn placeholder_stream_count(payload: &Value) -> usize {
    payload
        .get("data")
        .unwrap_or(payload)
        .get("streams")
        .and_then(Value::as_array)
        .map_or(0, |streams| {
            streams
                .iter()
                .filter_map(|stream| stream.get("url").and_then(Value::as_str))
                .filter(|url| adapt::is_deprecation_notice_url(url))
                .count()
        })
}

fn empty_streams_error(
    placeholders: usize,
    play_info_error: Option<ScraperError>,
) -> ProviderError {
    if placeholders > 0 {
        ProviderError::Unavailable(PLACEHOLDER_ONLY_MESSAGE.to_string())
    } else if let Some(error) = play_info_error {
        ProviderError::from(error)
    } else {
        ProviderError::NotFound
    }
}

fn episode_resource_path(subject_id: &str, season: usize, episode: usize) -> String {
    format!(
        "/wefeed-mobile-bff/subject-api/resource/v2?subjectId={subject_id}&page=1&perPage=20&all=0&startPosition=1&endPosition=1&pagerMode=2&resolution=0&se={season}&epFrom={episode}&epTo={episode}&isVip=true"
    )
}

pub fn resource_page_path(
    subject_id: &str,
    season: usize,
    episode: usize,
    resolution: u32,
    page: usize,
) -> String {
    let res_param = if resolution == 0 {
        String::new()
    } else {
        format!("&resolution={}", resolution)
    };

    if season == 0 && episode == 0 {
        format!(
            "/wefeed-mobile-bff/subject-api/resource?subjectId={}&page={}&perPage=20{}",
            subject_id, page, res_param
        )
    } else {
        format!(
            "/wefeed-mobile-bff/subject-api/resource?subjectId={}&se={}&ep={}&page={}&perPage=20{}",
            subject_id, season, episode, page, res_param
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_episode_resource_path_targets_exact_episode() {
        for (season, episode) in [(0, 0), (5, 1), (2, 25)] {
            let path = episode_resource_path("123", season, episode);
            let url = url::Url::parse(&format!("https://example.com{path}")).unwrap();
            let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(url.path(), "/wefeed-mobile-bff/subject-api/resource/v2");
            assert_eq!(params["subjectId"], "123");
            assert_eq!(params["se"], season.to_string());
            assert_eq!(params["epFrom"], episode.to_string());
            assert_eq!(params["epTo"], episode.to_string());
            assert_eq!(params["page"], "1");
        }
    }

    #[test]
    fn test_resource_position_path_encodes_failed_url() {
        let origin = "https://cdn.example.com/notice.mp4?sign=a+b&t=123";
        let path = resource_position_path("123", "456", origin);
        let url = url::Url::parse(&format!("https://example.com{path}")).unwrap();
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(
            url.path(),
            "/wefeed-mobile-bff/subject-api/resource-position/v2"
        );
        assert_eq!(params["subjectId"], "123");
        assert_eq!(params["resourceId"], "456");
        assert_eq!(params["failUrl"], origin);
        assert_eq!(params["failCode"], "404");
        assert_eq!(params["resourceNum"], "0");
        assert_eq!(params["isVip"], "true");
        assert_eq!(params.len(), 6);
    }

    #[test]
    fn test_resource_page_path_movie() {
        let path = resource_page_path("12345", 0, 0, 0, 1);
        assert_eq!(
            path,
            "/wefeed-mobile-bff/subject-api/resource?subjectId=12345&page=1&perPage=20"
        );
    }

    #[test]
    fn test_resource_page_path_series_with_se_and_ep() {
        let path = resource_page_path("67890", 2, 5, 0, 1);
        assert_eq!(
            path,
            "/wefeed-mobile-bff/subject-api/resource?subjectId=67890&se=2&ep=5&page=1&perPage=20"
        );
    }

    #[test]
    fn test_resource_page_path_with_resolution() {
        let path = resource_page_path("67890", 1, 10, 1080, 2);
        assert_eq!(
            path,
            "/wefeed-mobile-bff/subject-api/resource?subjectId=67890&se=1&ep=10&page=2&perPage=20&resolution=1080"
        );
    }

    #[test]
    fn dedupe_preserves_hindi_label() {
        let mk = |language: Option<&str>| crate::providers::models::Release {
            provider: ProviderKind::MovieBox,
            filename: "Movie 720p".into(),
            quality: Some("720p".into()),
            codec: None,
            language: language.map(str::to_string),
            size_bytes: None,
            season: None,
            episode: None,
            mirrors: vec![crate::providers::models::SourceMirror {
                label: "720p".into(),
                resolver_url: "https://cdn.example.com/m.mp4?sign=a".into(),
                headers: vec![],
                direct_file: true,
            }],
            resource_id: None,
            file_idx: None,
            seeders: None,
        };
        let mut releases = Vec::new();
        let mut seen = std::collections::HashMap::new();
        push_release_deduped(&mut releases, &mut seen, mk(None));
        push_release_deduped(&mut releases, &mut seen, mk(Some("Hindi")));
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].language.as_deref(), Some("Hindi"));
        // And Hindi is never overwritten by a later English copy.
        push_release_deduped(&mut releases, &mut seen, mk(Some("English")));
        assert_eq!(releases[0].language.as_deref(), Some("Hindi"));
    }

    #[test]
    fn sibling_selection_caps_and_fills_missing_tiers() {
        let dub = |id: &str, language: &str| crate::providers::models::AudioTrackOption {
            subject_id: id.into(),
            language: language.into(),
            label: language.into(),
        };
        let dubs = vec![
            dub("500", "Original"),
            dub("502", "English"),
            dub("501", "Hindi"),
            dub("503", "Hindi"),
            dub("504", "Dub"),
            dub("501", "Hindi"),
        ];
        // Original primary: Hindi + English, cap 3 subjects total,
        // generic Dub never fetched, duplicates deduped.
        let picked = select_sibling_dubs(&dubs, "500", false, false);
        assert_eq!(
            picked.iter().map(|d| d.subject_id.as_str()).collect::<Vec<_>>(),
            vec!["501", "502"]
        );
        // English primary pool: Hindi sibling only.
        let picked = select_sibling_dubs(&dubs, "502", false, true);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].language, "Hindi");
        // Hindi primary pool: English sibling still fetched (show both).
        let picked = select_sibling_dubs(&dubs, "501", true, false);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].language, "English");
    }

    #[test]
    fn test_placeholder_stream_count_detects_upgrade_clip() {
        let payload = json!({"data": {"streams": [
            {"url": "https://macdn.aoneroom.com/other/2026/10/10/80da52722ee7de7a4303290af6783424.mp4"},
            {"url": "https://bcdn.hakunaymatata.com/resource/real.mp4"},
        ]}});
        assert_eq!(placeholder_stream_count(&payload), 1);
        assert_eq!(placeholder_stream_count(&json!({})), 0);
    }

    #[test]
    fn test_empty_streams_error_explains_placeholder_only_titles() {
        let err = empty_streams_error(2, Some(ScraperError::HostsExhausted));
        assert_eq!(
            err.to_string(),
            format!("Provider is temporarily unavailable: {PLACEHOLDER_ONLY_MESSAGE}")
        );
        assert!(!err.to_string().contains("No stream sources"));
    }

    #[test]
    fn test_empty_streams_error_surfaces_api_failure() {
        let err = empty_streams_error(0, Some(ScraperError::ApiStatus(503)));
        assert_eq!(
            err.to_string(),
            "Provider is temporarily unavailable: HTTP status 503"
        );
        // Answered empty = NotFound: never trips breaker.
        assert!(matches!(empty_streams_error(0, None), ProviderError::NotFound));
    }
}
