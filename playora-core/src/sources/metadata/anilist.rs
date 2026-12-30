use super::MetadataHit;
use crate::crosswalk::CanonicalIds;
use crate::providers::models::MediaType;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

const ANILIST_ENDPOINT: &str = "https://graphql.anilist.co";

const ANIME_FIELDS: &str = r#"
  id
  idMal
  format
  seasonYear
  episodes
  averageScore
  description(asHtml: false)
  synonyms
  title { romaji english native }
  coverImage { extraLarge large }
  bannerImage
"#;

#[derive(Debug, Deserialize)]
struct GraphQlResp {
    data: Option<GraphQlData>,
}

#[derive(Debug, Deserialize)]
struct GraphQlData {
    #[serde(rename = "Page")]
    page: Option<AniPage>,
}

#[derive(Debug, Deserialize)]
struct AniPage {
    #[serde(default)]
    media: Vec<AniMedia>,
}

#[derive(Debug, Deserialize)]
struct AniMedia {
    id: u64,
    #[serde(rename = "idMal")]
    id_mal: Option<u64>,
    format: Option<String>,
    #[serde(rename = "seasonYear")]
    season_year: Option<i32>,
    episodes: Option<usize>,
    #[serde(rename = "averageScore")]
    average_score: Option<u32>,
    description: Option<String>,
    #[serde(default)]
    synonyms: Vec<String>,
    title: Option<AniTitle>,
    #[serde(rename = "coverImage")]
    cover_image: Option<AniCover>,
    #[serde(rename = "bannerImage")]
    banner_image: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AniTitle {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AniCover {
    #[serde(rename = "extraLarge")]
    extra_large: Option<String>,
    large: Option<String>,
}

fn to_hit(m: AniMedia) -> Option<MetadataHit> {
    let t = m.title?;
    let primary = t
        .english
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| t.romaji.as_deref().map(str::trim).filter(|s| !s.is_empty()))
        .or_else(|| t.native.as_deref().map(str::trim).filter(|s| !s.is_empty()))?
        .to_string();

    // Order is priority (Phase 3): english/romaji/native before
    // synonyms, so variant caps keep the searchable names instead
    // of abbreviations and long synonym phrases.
    let mut alt_titles: Vec<String> = Vec::new();
    for extra in [t.english, t.romaji, t.native].into_iter().flatten() {
        let extra = extra.trim().to_string();
        if !extra.is_empty()
            && !extra.eq_ignore_ascii_case(&primary)
            && !alt_titles.iter().any(|a| a.eq_ignore_ascii_case(&extra))
        {
            alt_titles.push(extra);
        }
    }
    for extra in m.synonyms {
        let extra = extra.trim().to_string();
        if !extra.is_empty()
            && !extra.eq_ignore_ascii_case(&primary)
            && !alt_titles.iter().any(|a| a.eq_ignore_ascii_case(&extra))
        {
            alt_titles.push(extra);
        }
    }

    let is_movie = m.format.as_deref() == Some("MOVIE");
    let media_type = if is_movie {
        MediaType::Movie
    } else {
        MediaType::Anime
    };

    Some(MetadataHit {
        title: primary,
        alt_titles,
        media_type,
        year: m.season_year.map(|y| y.to_string()),
        poster_url: m.cover_image.and_then(|c| c.extra_large.or(c.large)),
        backdrop_url: m.banner_image,
        overview: m.description,
        season_count: if is_movie { None } else { Some(1) },
        episode_count: m.episodes,
        rating: m
            .average_score
            .map(|s| format!("{:.1}", f64::from(s) / 10.0)),
        ids: CanonicalIds {
            anilist: Some(m.id.to_string()),
            mal: m.id_mal.map(|v| v.to_string()),
            ..Default::default()
        },
    })
}

async fn run_page_query(
    client: &reqwest::Client,
    query: &str,
    variables: serde_json::Value,
) -> Vec<MetadataHit> {
    let payload = json!({ "query": query, "variables": variables });
    let Ok(Ok(resp)) = tokio::time::timeout(
        Duration::from_secs(5),
        client.post(ANILIST_ENDPOINT).json(&payload).send(),
    )
    .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<GraphQlResp>().await else {
        return Vec::new();
    };
    parsed
        .data
        .and_then(|d| d.page)
        .map(|p| p.media.into_iter().filter_map(to_hit).collect())
        .unwrap_or_default()
}

pub async fn search_anime(
    client: &reqwest::Client,
    query_str: &str,
    page: usize,
    per_page: usize,
) -> Vec<MetadataHit> {
    let gql = format!(
        "query ($search: String, $page: Int, $perPage: Int) {{ Page(page: $page, perPage: $perPage) {{ media(search: $search, type: ANIME, isAdult: false, sort: [SEARCH_MATCH, POPULARITY_DESC]) {{ {ANIME_FIELDS} }} }} }}"
    );
    run_page_query(
        client,
        &gql,
        json!({ "search": query_str, "page": page.max(1), "perPage": per_page.clamp(1, 25) }),
    )
    .await
}

pub async fn trending_anime(
    client: &reqwest::Client,
    page: usize,
    per_page: usize,
) -> Vec<MetadataHit> {
    let gql = format!(
        "query ($page: Int, $perPage: Int) {{ Page(page: $page, perPage: $perPage) {{ media(type: ANIME, isAdult: false, sort: [TRENDING_DESC, POPULARITY_DESC]) {{ {ANIME_FIELDS} }} }} }}"
    );
    run_page_query(
        client,
        &gql,
        json!({ "page": page.max(1), "perPage": per_page.clamp(1, 30) }),
    )
    .await
}
