use crate::crosswalk::CanonicalIds;
use crate::providers::matcher::{parse_year, verified_identity};
use crate::providers::models::MediaType;
use serde::Deserialize;
use std::time::Duration;

const TVMAZE_SINGLE_SEARCH: &str = "https://api.tvmaze.com/singlesearch/shows";

#[derive(Debug, Deserialize)]
struct TvMazeShow {
    id: Option<u64>,
    name: Option<String>,
    premiered: Option<String>,
    externals: Option<TvMazeExternals>,
}

#[derive(Debug, Deserialize)]
struct TvMazeAka {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TvMazeExternals {
    imdb: Option<String>,
    thetvdb: Option<u64>,
}

async fn fetch_show(client: &reqwest::Client, title: &str) -> Option<TvMazeShow> {
    let Ok(Ok(resp)) = tokio::time::timeout(
        Duration::from_secs(4),
        client
            .get(TVMAZE_SINGLE_SEARCH)
            .query(&[("q", title)])
            .send(),
    )
    .await
    else {
        return None;
    };
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<TvMazeShow>().await.ok()
}

fn show_ids(show: &TvMazeShow) -> CanonicalIds {
    match &show.externals {
        Some(ext) => CanonicalIds {
            imdb: ext.imdb.clone().filter(|s| s.starts_with("tt")),
            tvdb: ext.thetvdb.map(|v| v.to_string()),
            ..Default::default()
        },
        None => CanonicalIds::default(),
    }
}

/// IDs for a show, only when the single-search hit's name, year and
/// type verify against the query — TVMaze fuzzy-matches, so its
/// first hit is not proof (Phase 1 safety).
pub async fn lookup_ids(
    client: &reqwest::Client,
    title: &str,
    year: Option<i32>,
    media_type: MediaType,
) -> Option<CanonicalIds> {
    let show = fetch_show(client, title).await?;
    let name = show.name.as_deref()?;
    let query_names = vec![title.to_string()];
    if !verified_identity(
        &query_names,
        year,
        media_type,
        None,
        name,
        &[],
        parse_year(show.premiered.as_deref()),
        MediaType::Series,
    ) {
        return None;
    }
    let ids = show_ids(&show);
    if ids.is_empty() { None } else { Some(ids) }
}

/// Name + AKAs (regional/alternate names) for a show, free no-key.
/// Returned only when the show identity verifies against the query
/// names/year/type (name or an AKA may be the matching alias).
pub async fn lookup_aliases(
    client: &reqwest::Client,
    title: &str,
    alt_titles: &[String],
    year: Option<i32>,
    media_type: MediaType,
) -> Option<(CanonicalIds, Vec<String>)> {
    let show = fetch_show(client, title).await?;
    let name = show.name.clone()?;
    let mut aliases: Vec<String> = vec![name.clone()];
    if let Some(id) = show.id {
        let url = format!("https://api.tvmaze.com/shows/{id}/akas");
        if let Ok(Ok(aka_resp)) =
            tokio::time::timeout(Duration::from_secs(4), client.get(&url).send()).await
            && aka_resp.status().is_success()
            && let Ok(akas) = aka_resp.json::<Vec<TvMazeAka>>().await
        {
            for aka in akas {
                if let Some(aka_name) = aka.name {
                    aliases.push(aka_name);
                }
            }
        }
    }
    let query_names: Vec<String> = std::iter::once(title.to_string())
        .chain(alt_titles.iter().cloned())
        .collect();
    if !verified_identity(
        &query_names,
        year,
        media_type,
        None,
        &name,
        &aliases[1..],
        parse_year(show.premiered.as_deref()),
        MediaType::Series,
    ) {
        return None;
    }
    Some((show_ids(&show), aliases))
}
