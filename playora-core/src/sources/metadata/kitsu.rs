use super::MetadataHit;
use crate::crosswalk::CanonicalIds;
use crate::providers::models::MediaType;
use serde::Deserialize;
use std::time::Duration;

const KITSU_BASE: &str = "https://kitsu.io/api/edge";

#[derive(Debug, Deserialize)]
struct KitsuResp {
    #[serde(default)]
    data: Vec<KitsuItem>,
}

#[derive(Debug, Deserialize)]
struct KitsuItem {
    id: String,
    attributes: KitsuAttrs,
}

#[derive(Debug, Deserialize)]
struct KitsuAttrs {
    #[serde(rename = "canonicalTitle")]
    canonical_title: Option<String>,
    titles: Option<KitsuTitles>,
    synopsis: Option<String>,
    #[serde(rename = "startDate")]
    start_date: Option<String>,
    #[serde(rename = "episodeCount")]
    episode_count: Option<usize>,
    subtype: Option<String>,
    #[serde(rename = "averageRating")]
    average_rating: Option<String>,
    #[serde(rename = "posterImage")]
    poster_image: Option<KitsuPoster>,
}

#[derive(Debug, Deserialize)]
struct KitsuTitles {
    en: Option<String>,
    en_jp: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KitsuPoster {
    large: Option<String>,
    medium: Option<String>,
}

fn map_item(item: KitsuItem) -> Option<MetadataHit> {
    let title = item
        .attributes
        .titles
        .as_ref()
        .and_then(|t| t.en.clone().filter(|s| !s.trim().is_empty()))
        .or(item.attributes.canonical_title)
        .filter(|s| !s.trim().is_empty())?;
    let mut alt_titles = Vec::new();
    if let Some(romaji) = item.attributes.titles.and_then(|t| t.en_jp) {
        if !romaji.eq_ignore_ascii_case(&title) {
            alt_titles.push(romaji);
        }
    }
    let year = item
        .attributes
        .start_date
        .and_then(|d| d.get(..4).map(str::to_string));
    let is_movie = item.attributes.subtype.as_deref() == Some("movie");
    let rating = item
        .attributes
        .average_rating
        .as_deref()
        .and_then(|r| r.parse::<f64>().ok())
        .map(|v| format!("{:.1}", v / 10.0));

    Some(MetadataHit {
        title,
        alt_titles,
        media_type: if is_movie {
            MediaType::Movie
        } else {
            MediaType::Anime
        },
        year,
        poster_url: item.attributes.poster_image.and_then(|p| p.large.or(p.medium)),
        backdrop_url: None,
        overview: item.attributes.synopsis,
        season_count: if is_movie { None } else { Some(1) },
        episode_count: item.attributes.episode_count,
        rating,
        ids: CanonicalIds {
            kitsu: Some(item.id),
            ..Default::default()
        },
    })
}

pub async fn search_anime(
    client: &reqwest::Client,
    query: &str,
    limit: usize,
) -> Vec<MetadataHit> {
    let url = format!("{KITSU_BASE}/anime");
    let Ok(Ok(resp)) = tokio::time::timeout(
        Duration::from_secs(5),
        client
            .get(&url)
            .query(&[
                ("filter[text]", query),
                ("page[limit]", &limit.clamp(1, 20).to_string()),
            ])
            .send(),
    )
    .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    resp.json::<KitsuResp>()
        .await
        .map(|r| r.data.into_iter().filter_map(map_item).collect())
        .unwrap_or_default()
}

pub async fn trending_anime(client: &reqwest::Client, limit: usize) -> Vec<MetadataHit> {
    let url = format!("{KITSU_BASE}/trending/anime");
    let Ok(Ok(resp)) = tokio::time::timeout(
        Duration::from_secs(5),
        client
            .get(&url)
            .query(&[("limit", &limit.clamp(1, 20).to_string())])
            .send(),
    )
    .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    resp.json::<KitsuResp>()
        .await
        .map(|r| r.data.into_iter().filter_map(map_item).collect())
        .unwrap_or_default()
}
