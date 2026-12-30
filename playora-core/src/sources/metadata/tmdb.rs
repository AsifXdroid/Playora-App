use super::{MetadataHit, pick_verified_hit};
use crate::crosswalk::CanonicalIds;
use crate::providers::matcher::parse_year;
use crate::providers::models::MediaType;
use serde::Deserialize;
use std::time::Duration;

const TMDB_BASE: &str = "https://api.themoviedb.org/3";
const TMDB_IMG_W500: &str = "https://image.tmdb.org/t/p/w500";
const TMDB_IMG_ORIG: &str = "https://image.tmdb.org/t/p/original";

#[derive(Debug, Deserialize)]
struct TmdbSearchResp {
    #[serde(default)]
    results: Vec<TmdbEntry>,
}

#[derive(Debug, Deserialize)]
struct TmdbEntry {
    id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    original_title: Option<String>,
    #[serde(default)]
    original_name: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    first_air_date: Option<String>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    backdrop_path: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    vote_average: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct TmdbExternalIds {
    imdb_id: Option<String>,
    tvdb_id: Option<u64>,
}

fn apply_auth(req: reqwest::RequestBuilder, key: &str) -> (reqwest::RequestBuilder, bool) {
    // Support both v4 Bearer tokens (long JWT/token) and v3 api_key query param.
    if key.len() > 40 || key.contains('.') {
        (req.bearer_auth(key), true)
    } else {
        (req.query(&[("api_key", key)]), false)
    }
}

pub async fn lookup_best(
    client: &reqwest::Client,
    api_key: &str,
    title: &str,
    year: Option<i32>,
    media_type: MediaType,
) -> Option<MetadataHit> {
    let endpoint_kind = if media_type == MediaType::Movie {
        "movie"
    } else {
        "tv"
    };
    let search_url = format!("{TMDB_BASE}/search/{endpoint_kind}");
    let mut req = client.get(&search_url).query(&[("query", title)]);
    if let Some(y) = year {
        let param = if endpoint_kind == "movie" {
            "year"
        } else {
            "first_air_date_year"
        };
        req = req.query(&[(param, &y.to_string())]);
    }
    let (req, _) = apply_auth(req, api_key);
    let resp = tokio::time::timeout(Duration::from_secs(4), req.send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let parsed = resp.json::<TmdbSearchResp>().await.ok()?;
    // Verify every result against the query (alias/year/type)
    // before trusting any ID — never first-hit blind. The TMDB ID
    // is stored kind-namespaced: movie and TV numbers collide.
    let hits: Vec<MetadataHit> = parsed
        .results
        .into_iter()
        .filter_map(|entry| {
            let raw_title = entry.title.or(entry.name)?;
            let mut alt_titles = Vec::new();
            for alt in [entry.original_title, entry.original_name]
                .into_iter()
                .flatten()
            {
                if !alt.eq_ignore_ascii_case(&raw_title) {
                    alt_titles.push(alt);
                }
            }
            let raw_date = entry.release_date.or(entry.first_air_date);
            Some(MetadataHit {
                title: raw_title,
                alt_titles,
                media_type,
                year: parse_year(raw_date.as_deref()).map(|y| y.to_string()),
                poster_url: entry.poster_path.map(|p| format!("{TMDB_IMG_W500}{p}")),
                backdrop_url: entry.backdrop_path.map(|p| format!("{TMDB_IMG_ORIG}{p}")),
                overview: entry.overview,
                season_count: None,
                episode_count: None,
                rating: entry.vote_average.map(|v| format!("{v:.1}")),
                ids: CanonicalIds {
                    tmdb: Some(CanonicalIds::tmdb_value(
                        endpoint_kind,
                        &entry.id.to_string(),
                    )),
                    ..Default::default()
                },
            })
        })
        .collect();
    let mut hit = pick_verified_hit(hits, title, &[], year, media_type)?;
    let tmdb_id = hit.ids.tmdb_numeric()?.to_string();

    let ext_url = format!("{TMDB_BASE}/{endpoint_kind}/{tmdb_id}/external_ids");
    let (ext_req, _) = apply_auth(client.get(&ext_url), api_key);
    let ext = tokio::time::timeout(Duration::from_secs(3), ext_req.send())
        .await
        .ok()
        .and_then(Result::ok)
        .filter(|r| r.status().is_success());
    let ext_ids = match ext {
        Some(r) => r.json::<TmdbExternalIds>().await.ok(),
        None => None,
    };
    hit.ids.imdb = ext_ids
        .as_ref()
        .and_then(|e| e.imdb_id.clone())
        .filter(|s| s.starts_with("tt"));
    hit.ids.tvdb = ext_ids
        .as_ref()
        .and_then(|e| e.tvdb_id.map(|v| v.to_string()));
    Some(hit)
}

#[derive(Debug, Deserialize)]
struct TmdbAltResp {
    #[serde(default)]
    results: Vec<TmdbAltEntry>,
    #[serde(default)]
    titles: Vec<TmdbAltEntry>,
}

#[derive(Debug, Deserialize)]
struct TmdbAltEntry {
    title: Option<String>,
}

/// Regional/alternative titles; only called when a TMDB key exists.
pub async fn alternative_titles(
    client: &reqwest::Client,
    api_key: &str,
    tmdb_id: &str,
    media_type: MediaType,
) -> Vec<String> {
    let kind = if media_type == MediaType::Movie {
        "movie"
    } else {
        "tv"
    };
    let url = format!("{TMDB_BASE}/{kind}/{tmdb_id}/alternative_titles");
    let (req, _) = apply_auth(client.get(&url), api_key);
    let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(4), req.send()).await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<TmdbAltResp>().await else {
        return Vec::new();
    };
    parsed
        .results
        .into_iter()
        .chain(parsed.titles)
        .filter_map(|e| e.title)
        .collect()
}
