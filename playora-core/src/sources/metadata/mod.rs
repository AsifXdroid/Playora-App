pub mod anilist;
pub mod cinemeta;
pub mod kitsu;
pub mod tmdb;
pub mod tvmaze;

use crate::crosswalk::{CanonicalIds, CrosswalkIndex};
use crate::providers::matcher::match_cache_key;
use crate::providers::models::{CatalogItem, MediaType};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataHit {
    pub title: String,
    pub alt_titles: Vec<String>,
    pub media_type: MediaType,
    pub year: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub overview: Option<String>,
    pub season_count: Option<usize>,
    pub episode_count: Option<usize>,
    pub rating: Option<String>,
    pub ids: CanonicalIds,
}

impl MetadataHit {
    /// Convert a unified metadata entry into a frontend-ready `CatalogItem`,
    /// pointing at `Addons` with the best Stremio-compatible subject ID (`imdb` > `kitsu` > `tmdb`).
    pub fn into_addon_catalog_item(self) -> Option<CatalogItem> {
        let subject_id = self
            .ids
            .imdb
            .as_ref()
            .cloned()
            .or_else(|| self.ids.kitsu.as_ref().map(|k| format!("kitsu:{k}")))
            .or_else(|| self.ids.tmdb.as_ref().map(|t| format!("tmdb:{t}")))?;
        Some(CatalogItem {
            id: crate::providers::models::ProviderMediaId {
                provider: crate::providers::models::ProviderKind::Addons,
                value: subject_id,
            },
            title: self.title,
            media_type: self.media_type,
            year: self.year,
            poster_url: self.poster_url,
            season_count: self.season_count,
            alt_titles: self.alt_titles,
            ids: self.ids,
        })
    }
}

/// Resolve canonical IDs (`IMDb`, `TMDB`, `TVDB`, `AniList`, `MAL`, `Kitsu`) for any
/// title using the cached Crosswalk first, then racing lightweight APIs (`AniList`,
/// `Cinemeta`, `TVMaze`, optional `TMDB`) to fill gaps and persist into `crosswalk`.
pub async fn resolve_canonical_ids(
    client: &reqwest::Client,
    crosswalk: &CrosswalkIndex,
    title: &str,
    year: Option<i32>,
    media_type: MediaType,
    seed: Option<&CanonicalIds>,
    tmdb_api_key: Option<&str>,
) -> CanonicalIds {
    let mut ids = seed.cloned().unwrap_or_default();
    let title_key = match_cache_key(title, year, media_type);
    if let Some(cached) = crosswalk.lookup_by_title_key(&title_key) {
        ids.merge(&cached);
    }
    crosswalk.enrich(&mut ids);

    // If we already have IMDb (for movies/series) or Kitsu+IMDb (for anime), return immediately.
    let sufficient = match media_type {
        MediaType::Anime => ids.kitsu.is_some() && ids.imdb.is_some(),
        MediaType::Movie | MediaType::Series => ids.imdb.is_some(),
    };
    if sufficient {
        return ids;
    }

    if let Some(key) = tmdb_api_key.map(str::trim).filter(|k| !k.is_empty()) {
        if let Some(hit) = tmdb::lookup_best(client, key, title, year, media_type).await {
            ids.merge(&hit.ids);
        }
    }

    if media_type == MediaType::Anime {
        let hits = anilist::search_anime(client, title, 1, 5).await;
        if let Some(best) = hits.into_iter().next() {
            ids.merge(&best.ids);
        } else if ids.kitsu.is_none() {
            let khits = kitsu::search_anime(client, title, 5).await;
            if let Some(best) = khits.into_iter().next() {
                ids.merge(&best.ids);
            }
        }
        crosswalk.enrich(&mut ids);
    }

    if ids.imdb.is_none() {
        let cine_type = if media_type == MediaType::Movie {
            "movie"
        } else {
            "series"
        };
        if let Some(hit) = cinemeta::lookup_best(client, cine_type, title, year).await {
            ids.merge(&hit.ids);
        }
    }

    if ids.imdb.is_none() && matches!(media_type, MediaType::Series | MediaType::Anime) {
        if let Some(tv_ids) = tvmaze::lookup_ids(client, title).await {
            ids.merge(&tv_ids);
        }
    }

    crosswalk.enrich(&mut ids);
    if !ids.is_empty() {
        crosswalk.register(Some(&title_key), ids.clone());
    }
    ids
}

/// Name engine Phase 2: collect every known name for a title from free
/// sources (AniList english/romaji/native/synonyms, Kitsu, TVMaze AKAs,
/// Cinemeta; TMDB alternative titles only with an existing key).
/// Hits are verified by alias intersection / year before their names
/// are trusted — never first-hit blind. Failure = names we already
/// have; this never blocks Play (callers time-box it).
#[allow(clippy::too_many_arguments)]
pub async fn resolve_aliases(
    client: &reqwest::Client,
    crosswalk: &CrosswalkIndex,
    title: &str,
    alt_titles: &[String],
    year: Option<i32>,
    media_type: MediaType,
    tmdb_api_key: Option<&str>,
) -> (CanonicalIds, Vec<String>) {
    use crate::providers::matcher::{alias_sets_intersect, parse_year};
    let episodic = media_type.is_episodic();
    let mut names: Vec<String> = Vec::new();
    let push = |names: &mut Vec<String>, name: &str| {
        let name = name.trim();
        if !name.is_empty()
            && name.len() <= 160
            && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
        {
            names.push(name.to_string());
        }
    };
    push(&mut names, title);
    for alt in alt_titles {
        push(&mut names, alt);
    }
    let verified = |names: &[String], hit: &MetadataHit| -> bool {
        let hit_names: Vec<String> = std::iter::once(hit.title.clone())
            .chain(hit.alt_titles.iter().cloned())
            .collect();
        let year_ok = match (year, parse_year(hit.year.as_deref())) {
            (Some(a), Some(b)) => (a - b).abs() <= 1,
            _ => true,
        };
        year_ok && alias_sets_intersect(names, &hit_names, episodic)
    };

    let mut ids = resolve_canonical_ids(
        client,
        crosswalk,
        title,
        year,
        media_type,
        None,
        tmdb_api_key,
    )
    .await;

    if media_type == MediaType::Anime {
        for hit in anilist::search_anime(client, title, 1, 5).await {
            if verified(&names, &hit) {
                push(&mut names, &hit.title);
                for alt in &hit.alt_titles {
                    push(&mut names, alt);
                }
                ids.merge(&hit.ids);
                break;
            }
        }
        for hit in kitsu::search_anime(client, title, 5).await {
            if verified(&names, &hit) {
                push(&mut names, &hit.title);
                for alt in &hit.alt_titles {
                    push(&mut names, alt);
                }
                ids.merge(&hit.ids);
                break;
            }
        }
    }
    if matches!(media_type, MediaType::Series | MediaType::Anime) {
        if let Some((tv_ids, akas)) = tvmaze::lookup_aliases(client, title).await {
            if alias_sets_intersect(&names, &akas, episodic) {
                for aka in &akas {
                    push(&mut names, aka);
                }
                ids.merge(&tv_ids);
            }
        }
    }
    let cine_type = if media_type == MediaType::Movie {
        "movie"
    } else {
        "series"
    };
    if let Some(hit) = cinemeta::lookup_best(client, cine_type, title, year).await {
        if verified(&names, &hit) {
            push(&mut names, &hit.title);
            ids.merge(&hit.ids);
        }
    }
    if let (Some(key), Some(tmdb_id)) = (
        tmdb_api_key.map(str::trim).filter(|k| !k.is_empty()),
        ids.tmdb.clone(),
    ) {
        for alt in tmdb::alternative_titles(client, key, &tmdb_id, media_type).await {
            push(&mut names, &alt);
        }
    }
    crosswalk.enrich(&mut ids);
    names.truncate(16);
    (ids, names)
}
