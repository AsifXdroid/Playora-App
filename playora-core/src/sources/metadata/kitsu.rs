use super::MetadataHit;
use crate::crosswalk::CanonicalIds;
use crate::providers::models::MediaType;
use serde::Deserialize;
use std::collections::HashMap;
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
    #[serde(rename = "abbreviatedTitles", default)]
    abbreviated_titles: Vec<String>,
    #[serde(rename = "posterImage")]
    poster_image: Option<KitsuPoster>,
}

/// Full titles map: every locale Kitsu returns (`en`, `en_jp`,
/// `ja_jp`, `zh_cn`, `ko_kr`, …), not just the three hard-coded
/// before — donghua/Korean names live in the other locales.
/// Values may be null.
type KitsuTitles = HashMap<String, Option<String>>;

/// Locale priority for alt titles: English/romaji first, then
/// Japanese/Chinese/Korean native names, then anything else in
/// sorted-key order (deterministic).
const LOCALE_PRIORITY: &[&str] = &[
    "en", "en_jp", "en_cn", "en_kr", "ja_jp", "zh_cn", "zh_tw", "zh", "ko_kr", "ko",
];

fn ordered_titles(titles: &KitsuTitles) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |out: &mut Vec<String>, value: &Option<String>| {
        if let Some(v) = value {
            let v = v.trim();
            if !v.is_empty() && !out.iter().any(|n: &String| n.eq_ignore_ascii_case(v)) {
                out.push(v.to_string());
            }
        }
    };
    for locale in LOCALE_PRIORITY {
        if let Some(value) = titles.get(*locale) {
            push(&mut out, value);
        }
    }
    let mut rest: Vec<&String> = titles
        .keys()
        .filter(|k| !LOCALE_PRIORITY.contains(&k.as_str()))
        .collect();
    rest.sort();
    for locale in rest {
        if let Some(value) = titles.get(locale) {
            push(&mut out, value);
        }
    }
    out
}

#[derive(Debug, Deserialize)]
struct KitsuPoster {
    large: Option<String>,
    medium: Option<String>,
}

fn map_item(item: KitsuItem) -> Option<MetadataHit> {
    let locale_titles = item
        .attributes
        .titles
        .as_ref()
        .map(ordered_titles)
        .unwrap_or_default();
    let title = item
        .attributes
        .titles
        .as_ref()
        .and_then(|t| t.get("en").cloned().flatten())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            item.attributes
                .canonical_title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .or_else(|| locale_titles.first().cloned())?;
    let mut alt_titles: Vec<String> = Vec::new();
    for extra in locale_titles {
        if !extra.eq_ignore_ascii_case(&title)
            && !alt_titles.iter().any(|a| a.eq_ignore_ascii_case(&extra))
        {
            alt_titles.push(extra);
        }
    }
    // Abbreviations last: useful, but never ahead of real names.
    for extra in item.attributes.abbreviated_titles {
        let extra = extra.trim().to_string();
        if !extra.is_empty()
            && !extra.eq_ignore_ascii_case(&title)
            && !alt_titles.iter().any(|a| a.eq_ignore_ascii_case(&extra))
        {
            alt_titles.push(extra);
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
        poster_url: item
            .attributes
            .poster_image
            .and_then(|p| p.large.or(p.medium)),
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

pub async fn search_anime(client: &reqwest::Client, query: &str, limit: usize) -> Vec<MetadataHit> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kitsu_reads_all_locales_incl_chinese_korean() {
        let resp: KitsuResp = serde_json::from_str(
            r#"{"data":[{"id":"42","attributes":{
                "canonicalTitle":"Wanmei Shijie",
                "titles":{"en":"Perfect World","en_jp":"Wanmei Shijie",
                          "zh_cn":"完美世界","ko_kr":"완미세계","ja_jp":null,
                          "fr_fr":"Monde Parfait"},
                "abbreviatedTitles":["PW"],"subtype":"TV","startDate":"2021-04-23"
            }}]}"#,
        )
        .unwrap();
        let hit = map_item(resp.data.into_iter().next().unwrap()).unwrap();
        assert_eq!(hit.title, "Perfect World");
        // Chinese/Korean locales present, ahead of other locales
        // and abbreviations; null ja_jp skipped, not fatal.
        assert!(hit.alt_titles.iter().any(|t| t == "完美世界"));
        assert!(hit.alt_titles.iter().any(|t| t == "완미세계"));
        let zh = hit.alt_titles.iter().position(|t| t == "完美世界").unwrap();
        let fr = hit
            .alt_titles
            .iter()
            .position(|t| t == "Monde Parfait")
            .unwrap();
        let abbr = hit.alt_titles.iter().position(|t| t == "PW").unwrap();
        assert!(zh < fr && fr < abbr);
    }

    #[test]
    fn kitsu_title_falls_back_to_native_locale() {
        let resp: KitsuResp = serde_json::from_str(
            r#"{"data":[{"id":"7","attributes":{
                "titles":{"zh_cn":"完美世界"},"subtype":"TV"
            }}]}"#,
        )
        .unwrap();
        let hit = map_item(resp.data.into_iter().next().unwrap()).unwrap();
        assert_eq!(hit.title, "完美世界");
    }
}
