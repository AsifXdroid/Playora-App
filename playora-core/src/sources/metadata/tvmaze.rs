use crate::crosswalk::CanonicalIds;
use serde::Deserialize;
use std::time::Duration;

const TVMAZE_SINGLE_SEARCH: &str = "https://api.tvmaze.com/singlesearch/shows";

#[derive(Debug, Deserialize)]
struct TvMazeShow {
    id: Option<u64>,
    name: Option<String>,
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

pub async fn lookup_ids(client: &reqwest::Client, title: &str) -> Option<CanonicalIds> {
    let Ok(Ok(resp)) = tokio::time::timeout(
        Duration::from_secs(4),
        client.get(TVMAZE_SINGLE_SEARCH).query(&[("q", title)]).send(),
    )
    .await
    else {
        return None;
    };
    if !resp.status().is_success() {
        return None;
    }
    let show = resp.json::<TvMazeShow>().await.ok()?;
    let ext = show.externals?;
    let ids = CanonicalIds {
        imdb: ext.imdb.filter(|s| s.starts_with("tt")),
        tvdb: ext.thetvdb.map(|v| v.to_string()),
        ..Default::default()
    };
    if ids.is_empty() { None } else { Some(ids) }
}

/// Name + AKAs (regional/alternate names) for a show, free no-key.
pub async fn lookup_aliases(
    client: &reqwest::Client,
    title: &str,
) -> Option<(CanonicalIds, Vec<String>)> {
    let Ok(Ok(resp)) = tokio::time::timeout(
        Duration::from_secs(4),
        client.get(TVMAZE_SINGLE_SEARCH).query(&[("q", title)]).send(),
    )
    .await
    else {
        return None;
    };
    if !resp.status().is_success() {
        return None;
    }
    let show = resp.json::<TvMazeShow>().await.ok()?;
    let mut aliases: Vec<String> = Vec::new();
    if let Some(name) = show.name {
        aliases.push(name);
    }
    if let Some(id) = show.id {
        let url = format!("https://api.tvmaze.com/shows/{id}/akas");
        if let Ok(Ok(aka_resp)) =
            tokio::time::timeout(Duration::from_secs(4), client.get(&url).send()).await
        {
            if aka_resp.status().is_success() {
                if let Ok(akas) = aka_resp.json::<Vec<TvMazeAka>>().await {
                    for aka in akas {
                        if let Some(name) = aka.name {
                            aliases.push(name);
                        }
                    }
                }
            }
        }
    }
    let ids = match show.externals {
        Some(ext) => CanonicalIds {
            imdb: ext.imdb.filter(|s| s.starts_with("tt")),
            tvdb: ext.thetvdb.map(|v| v.to_string()),
            ..Default::default()
        },
        None => CanonicalIds::default(),
    };
    Some((ids, aliases))
}
