use crate::crosswalk::CanonicalIds;
use serde::Deserialize;
use std::time::Duration;

const TVMAZE_SINGLE_SEARCH: &str = "https://api.tvmaze.com/singlesearch/shows";

#[derive(Debug, Deserialize)]
struct TvMazeShow {
    externals: Option<TvMazeExternals>,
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
