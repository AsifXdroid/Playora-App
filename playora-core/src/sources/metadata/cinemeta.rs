use super::{MetadataHit, pick_verified_hit};
use crate::crosswalk::CanonicalIds;
use crate::providers::models::MediaType;
use serde::Deserialize;
use std::time::Duration;

const CINEMETA_BASE: &str = "https://v3-cinemeta.strem.io";

#[derive(Debug, Deserialize)]
struct CineCatalogResp {
    #[serde(default)]
    metas: Vec<CineMeta>,
}

#[derive(Debug, Deserialize)]
struct CineMeta {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default)]
    kind: String,
    poster: Option<String>,
    background: Option<String>,
    #[serde(rename = "releaseInfo")]
    release_info: Option<String>,
    description: Option<String>,
    #[serde(rename = "imdbRating")]
    imdb_rating: Option<String>,
}

pub async fn search(client: &reqwest::Client, media_type: &str, query: &str) -> Vec<MetadataHit> {
    let encoded = percent_encoding::utf8_percent_encode(query, percent_encoding::NON_ALPHANUMERIC);
    let url = format!("{CINEMETA_BASE}/catalog/{media_type}/top/search={encoded}.json");
    let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(4), client.get(&url).send()).await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<CineCatalogResp>().await else {
        return Vec::new();
    };
    parsed
        .metas
        .into_iter()
        .filter(|m| m.id.starts_with("tt") && !m.name.trim().is_empty())
        .map(|m| MetadataHit {
            title: m.name,
            alt_titles: Vec::new(),
            media_type: if m.kind == "series" {
                MediaType::Series
            } else {
                MediaType::Movie
            },
            year: m.release_info,
            poster_url: m.poster,
            backdrop_url: m.background,
            overview: m.description,
            season_count: None,
            episode_count: None,
            rating: m.imdb_rating,
            ids: CanonicalIds {
                imdb: Some(m.id),
                ..Default::default()
            },
        })
        .collect()
}

pub async fn lookup_best(
    client: &reqwest::Client,
    media_type: &str,
    title: &str,
    year: Option<i32>,
) -> Option<MetadataHit> {
    // Verified pick over all results (alias/year/type, remake
    // ambiguity) — never the first exact-looking hit.
    let hits = search(client, media_type, title).await;
    let query_type = if media_type == "movie" {
        MediaType::Movie
    } else {
        MediaType::Series
    };
    pick_verified_hit(hits, title, &[], year, query_type)
}
