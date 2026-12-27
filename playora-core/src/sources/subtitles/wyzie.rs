use crate::providers::models::SubtitleOption;
use serde::Deserialize;
use std::time::Duration;

const DEFAULT_WYZIE_URL: &str = "https://sub.wyzie.io/search";

#[derive(Debug, Deserialize)]
struct WyzieItem {
    #[serde(default)]
    url: String,
    #[serde(default)]
    display: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    format: Option<String>,
}

/// Query Wyzie Subs (`sub.wyzie.io`) using an IMDb (`tt...`) or TMDB ID.
/// Returns normalized `SubtitleOption` records, never failing hard on network errors.
pub async fn search_wyzie(
    client: &reqwest::Client,
    id: &str,
    season: usize,
    episode: usize,
    preferred_lang: Option<&str>,
    api_key: Option<&str>,
) -> Vec<SubtitleOption> {
    let clean_id = id.trim();
    if clean_id.is_empty() {
        return Vec::new();
    }
    // sub.wyzie.io requires an API key (HTTP 401 without one); skip the wasted request.
    let Some(key) = api_key.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let mut params: Vec<(&str, String)> = vec![("id", clean_id.to_string()), ("key", key.to_string())];
    if season > 0 && episode > 0 {
        params.push(("season", season.to_string()));
        params.push(("episode", episode.to_string()));
    }
    if let Some(lang) = preferred_lang.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(("language", lang.to_string()));
    }

    let req = client.get(DEFAULT_WYZIE_URL).query(&params);
    let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(4), req.send()).await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(items) = resp.json::<Vec<WyzieItem>>().await else {
        return Vec::new();
    };

    items
        .into_iter()
        .filter(|i| !i.url.trim().is_empty())
        .take(16)
        .map(|i| {
            let lang = i
                .display
                .filter(|d| !d.trim().is_empty())
                .or(i.language)
                .unwrap_or_else(|| "English".to_string());
            let suffix = i
                .format
                .as_deref()
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .map(|f| format!(" ({f})"))
                .unwrap_or_default();
            SubtitleOption {
                name: format!("Wyzie · {lang}{suffix}"),
                url: i.url,
            }
        })
        .collect()
}
