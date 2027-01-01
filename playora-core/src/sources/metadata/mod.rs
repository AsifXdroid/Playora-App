pub mod anilist;
pub mod cinemeta;
pub mod kitsu;
pub mod tmdb;
pub mod tvmaze;

use crate::crosswalk::{CanonicalIds, CrosswalkIndex};
use crate::providers::matcher::{
    match_cache_key, parse_title, parse_year, rank_alias_names, verified_identity,
};
use crate::providers::models::{CatalogItem, MediaType};
use serde::{Deserialize, Serialize};
use std::time::Duration;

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
            .or_else(|| self.ids.tmdb_numeric().map(|t| format!("tmdb:{t}")))?;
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

/// Pick the one hit whose identity is verified against the query
/// (alias intersection + year + type + season, see
/// `verified_identity`). Never first-hit blind: unverified hits are
/// dropped, and when several distinct verified hits remain (same
/// title, e.g. remakes or season splits) the pick is ambiguous and
/// returns `None` unless the query year singles one out exactly.
pub fn pick_verified_hit(
    hits: Vec<MetadataHit>,
    title: &str,
    alt_titles: &[String],
    year: Option<i32>,
    media_type: MediaType,
) -> Option<MetadataHit> {
    let query_names: Vec<String> = std::iter::once(title.to_string())
        .chain(alt_titles.iter().cloned())
        .collect();
    let mut verified: Vec<MetadataHit> = hits
        .into_iter()
        .filter(|hit| {
            verified_identity(
                &query_names,
                year,
                media_type,
                None,
                &hit.title,
                &hit.alt_titles,
                parse_year(hit.year.as_deref()),
                hit.media_type,
            )
        })
        .collect();
    // Collapse exact duplicates (same ID tuple) before ambiguity.
    let mut seen: Vec<CanonicalIds> = Vec::new();
    verified.retain(|hit| {
        if seen.contains(&hit.ids) {
            false
        } else {
            seen.push(hit.ids.clone());
            true
        }
    });
    match verified.len() {
        0 => None,
        1 => verified.into_iter().next(),
        _ => {
            // Several distinct records share this title. Only an
            // exact query-year match on exactly one of them is
            // proof enough; ±1 year tolerance is not.
            let want = year?;
            let exact: Vec<MetadataHit> = verified
                .into_iter()
                .filter(|hit| parse_year(hit.year.as_deref()) == Some(want))
                .collect();
            if exact.len() == 1 {
                exact.into_iter().next()
            } else {
                None
            }
        }
    }
}

/// Drop a TMDB ID whose known kind contradicts the query type
/// (movie ID for an episodic title or vice versa).
fn sanitize_tmdb_kind(ids: &mut CanonicalIds, media_type: MediaType) {
    let bad = match ids.tmdb_kind() {
        Some("movie") => media_type.is_episodic(),
        Some("tv") => !media_type.is_episodic(),
        _ => false,
    };
    if bad {
        ids.tmdb = None;
    }
}

/// Per-source ceiling for one metadata search. Sources already
/// time-box their `send()`; this also bounds body reads, so one
/// hanging source cannot hold the whole alias resolution.
const SOURCE_TIMEOUT: Duration = Duration::from_secs(5);
const TMDB_ALT_TIMEOUT: Duration = Duration::from_secs(4);

/// Raw per-source results, fetched concurrently (Phase 2 speed:
/// was sequential, and `resolve_aliases` repeated every search
/// `resolve_canonical_ids` had just done).
#[derive(Default)]
struct SourceResults {
    tmdb: Option<MetadataHit>,
    anilist: Vec<MetadataHit>,
    kitsu: Vec<MetadataHit>,
    cinemeta: Vec<MetadataHit>,
    tvmaze: Option<(CanonicalIds, Vec<String>)>,
}

/// Names to search the anime/donghua alias sources with: the main
/// title plus the best existing alt titles (bounded: 3 queries per
/// source, run in parallel). Was main-title only, so a provider
/// listing under a regional name never found the AniList/Kitsu
/// record filed under romaji/native. Duplicates by parsed base
/// ("X" vs "X Season 1") and over-long names are skipped; ranking
/// keeps romaji/native ahead of synonyms.
fn alias_query_names(title: &str, alt_titles: &[String]) -> Vec<String> {
    let mut deduped: Vec<String> = Vec::new();
    let mut bases: Vec<String> = Vec::new();
    for name in std::iter::once(title).chain(alt_titles.iter().map(|s| s.as_str())) {
        if name.chars().count() > 80 {
            continue;
        }
        let base = parse_title(name, true).base;
        if base.is_empty() || bases.contains(&base) {
            continue;
        }
        bases.push(base);
        deduped.push(name.to_string());
    }
    if deduped.is_empty() {
        return vec![title.to_string()];
    }
    rank_alias_names(&deduped, 3)
}

/// AniList/Kitsu alias lookup runs for every episodic title in
/// the FIRST wave, whatever label the provider gave it: donghua
/// arrives labelled Series (Pyramid/Peerless Great Lord) and was
/// skipped entirely. Movies are guarded out of the first wave —
/// every live-action movie firing AniList/Kitsu queries is data
/// cost with no yield; anime films get a bounded second wave
/// only when the first wave is weak (phase 6, below).
fn anime_alias_lookup(media_type: MediaType) -> bool {
    media_type.is_episodic()
}

/// Second-wave anime-movie alias lookup (phase 6): an anime film
/// labelled Movie lost its romaji/native names and AniList/Kitsu
/// IDs because the first wave guards movies out. Fire AniList +
/// Kitsu only when the first wave is weak — no IMDb ID, or names
/// are still bare (title + at most one alt, so no romaji/native
/// name was found) — and only when we do not already hold an
/// AniList/Kitsu ID. Verified identity still decides every hit:
/// AniList `format=MOVIE` / Kitsu `subtype=movie` hits are typed
/// Movie and can verify; episodic hits are rejected for a movie
/// query, so a TV record can never alias a film.
fn anime_movie_second_wave(media_type: MediaType, ids: &CanonicalIds, name_count: usize) -> bool {
    media_type == MediaType::Movie
        && ids.anilist.is_none()
        && ids.kitsu.is_none()
        && (ids.imdb.is_none() || name_count <= 2)
}

/// Bounded second wave: main title + best alt only (2 queries
/// per source, parallel), unlike the episodic first wave's 3.
async fn fetch_anime_movie_sources(
    client: &reqwest::Client,
    title: &str,
    alt_titles: &[String],
) -> SourceResults {
    let query_names: Vec<String> = alias_query_names(title, alt_titles)
        .into_iter()
        .take(2)
        .collect();
    let anilist_queries = query_names.clone();
    let anilist_fut = async move {
        let searches = anilist_queries.iter().map(|q| async move {
            tokio::time::timeout(SOURCE_TIMEOUT, anilist::search_anime(client, q, 1, 5))
                .await
                .unwrap_or_default()
        });
        dedup_hits(
            futures::future::join_all(searches)
                .await
                .into_iter()
                .flatten()
                .collect(),
        )
    };
    let kitsu_fut = async move {
        let searches = query_names.iter().map(|q| async move {
            tokio::time::timeout(SOURCE_TIMEOUT, kitsu::search_anime(client, q, 5))
                .await
                .unwrap_or_default()
        });
        dedup_hits(
            futures::future::join_all(searches)
                .await
                .into_iter()
                .flatten()
                .collect(),
        )
    };
    let (anilist, kitsu) = tokio::join!(anilist_fut, kitsu_fut);
    SourceResults {
        anilist,
        kitsu,
        ..Default::default()
    }
}

fn dedup_hits(hits: Vec<MetadataHit>) -> Vec<MetadataHit> {
    let mut out: Vec<MetadataHit> = Vec::new();
    for hit in hits {
        if !out.iter().any(|h| h.ids == hit.ids) {
            out.push(hit);
        }
    }
    out
}

async fn fetch_sources(
    client: &reqwest::Client,
    title: &str,
    alt_titles: &[String],
    year: Option<i32>,
    media_type: MediaType,
    tmdb_api_key: Option<&str>,
) -> SourceResults {
    let key = tmdb_api_key.map(str::trim).filter(|k| !k.is_empty());
    let cine_type = if media_type == MediaType::Movie {
        "movie"
    } else {
        "series"
    };
    let query_names = alias_query_names(title, alt_titles);
    let tmdb_fut = async {
        match key {
            Some(k) => tokio::time::timeout(
                SOURCE_TIMEOUT,
                tmdb::lookup_best(client, k, title, year, media_type),
            )
            .await
            .ok()
            .flatten(),
            None => None,
        }
    };
    let anilist_queries = query_names.clone();
    let anilist_fut = async move {
        if !anime_alias_lookup(media_type) {
            return Vec::new();
        }
        let searches = anilist_queries.iter().map(|q| async move {
            tokio::time::timeout(SOURCE_TIMEOUT, anilist::search_anime(client, q, 1, 5))
                .await
                .unwrap_or_default()
        });
        dedup_hits(
            futures::future::join_all(searches)
                .await
                .into_iter()
                .flatten()
                .collect(),
        )
    };
    let kitsu_fut = async move {
        if !anime_alias_lookup(media_type) {
            return Vec::new();
        }
        let searches = query_names.iter().map(|q| async move {
            tokio::time::timeout(SOURCE_TIMEOUT, kitsu::search_anime(client, q, 5))
                .await
                .unwrap_or_default()
        });
        dedup_hits(
            futures::future::join_all(searches)
                .await
                .into_iter()
                .flatten()
                .collect(),
        )
    };
    // Cinemeta too: search main + best alts; merge verifies every
    // hit against title+alts and only bare-title verification is
    // register-strength. (TMDB stays main-title only: its lookup
    // verifies internally against the queried name, so alt queries
    // would weaken register trust; TMDB alt titles still arrive
    // by ID once known.)
    let cinemeta_queries = alias_query_names(title, alt_titles);
    let cinemeta_fut = async move {
        let searches = cinemeta_queries.iter().map(|q| async move {
            tokio::time::timeout(SOURCE_TIMEOUT, cinemeta::search(client, cine_type, q))
                .await
                .unwrap_or_default()
        });
        dedup_hits(
            futures::future::join_all(searches)
                .await
                .into_iter()
                .flatten()
                .collect(),
        )
    };
    let tvmaze_fut = async {
        if matches!(media_type, MediaType::Series | MediaType::Anime) {
            tokio::time::timeout(
                SOURCE_TIMEOUT,
                tvmaze::lookup_aliases(client, title, alt_titles, year, media_type),
            )
            .await
            .ok()
            .flatten()
        } else {
            None
        }
    };
    let (tmdb, anilist, kitsu, cinemeta, tvmaze) =
        tokio::join!(tmdb_fut, anilist_fut, kitsu_fut, cinemeta_fut, tvmaze_fut);
    SourceResults {
        tmdb,
        anilist,
        kitsu,
        cinemeta,
        tvmaze,
    }
}

fn push_name(names: &mut Vec<String>, name: &str) {
    let name = name.trim();
    // Char limit, not bytes: 160 bytes is only ~53 CJK chars.
    if !name.is_empty()
        && name.chars().count() <= 120
        && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
    {
        names.push(name.to_string());
    }
}

/// Merge verified source hits into `ids` + `names`, in a fixed
/// order (TMDB, AniList, Kitsu, Cinemeta, TVMaze) so conflict
/// resolution is deterministic. Phase 1 safety unchanged: every
/// hit is identity-verified before its names/IDs are trusted and
/// merges are conflict-checked.
///
/// Returns true when a source verified against the bare title
/// (no caller alt titles) contributed IDs — only that strength
/// of evidence may register the tuple in the crosswalk, since a
/// caller-supplied alt could itself be wrong. Register-strength
/// IDs are also accumulated into `register_ids`; alt-only
/// verified IDs merge into `ids` for immediate use but are
/// never persisted into the crosswalk.
fn merge_source_results(
    ids: &mut CanonicalIds,
    register_ids: &mut CanonicalIds,
    names: &mut Vec<String>,
    results: SourceResults,
    title: &str,
    alt_titles: &[String],
    year: Option<i32>,
    media_type: MediaType,
) -> bool {
    let mut register_trusted = false;
    // TMDB `lookup_best` verifies against the bare title internally.
    if let Some(hit) = results.tmdb
        && ids.merge_checked(&hit.ids)
    {
        register_ids.merge_checked(&hit.ids);
        register_trusted = true;
    }
    for hits in [results.anilist, results.kitsu] {
        if hits.is_empty() {
            continue;
        }
        let title_only = pick_verified_hit(hits.clone(), title, &[], year, media_type);
        if let Some(hit) = pick_verified_hit(hits, title, alt_titles, year, media_type) {
            push_name(names, &hit.title);
            for alt in &hit.alt_titles {
                push_name(names, alt);
            }
            if ids.merge_checked(&hit.ids) && title_only.is_some_and(|t| t.ids == hit.ids) {
                register_ids.merge_checked(&hit.ids);
                register_trusted = true;
            }
        }
    }
    if !results.cinemeta.is_empty() {
        let title_only = pick_verified_hit(results.cinemeta.clone(), title, &[], year, media_type);
        if let Some(hit) = pick_verified_hit(results.cinemeta, title, alt_titles, year, media_type)
        {
            push_name(names, &hit.title);
            if ids.merge_checked(&hit.ids) && title_only.is_some_and(|t| t.ids == hit.ids) {
                register_ids.merge_checked(&hit.ids);
                register_trusted = true;
            }
        }
    }
    if let Some((tv_ids, akas)) = results.tvmaze {
        for aka in &akas {
            push_name(names, aka);
        }
        // TVMaze verified inside `lookup_aliases` against title +
        // caller alts; that is register-strength only when the
        // caller gave no alts to lean on.
        if ids.merge_checked(&tv_ids) && alt_titles.is_empty() {
            register_ids.merge_checked(&tv_ids);
            register_trusted = true;
        }
    }
    register_trusted
}

/// Shared core for canonical IDs + alias names: one parallel
/// round of metadata searches serves both (Phase 2 speed — the
/// old alias path re-ran every search the ID path had just done,
/// sequentially). Failure = whatever seed/cache/verified hits we
/// already have; callers time-box the wait, and a source timeout
/// is "couldn't check", never proof of absence.
#[allow(clippy::too_many_arguments)]
async fn resolve_core(
    client: &reqwest::Client,
    crosswalk: &CrosswalkIndex,
    title: &str,
    alt_titles: &[String],
    year: Option<i32>,
    media_type: MediaType,
    seed: Option<&CanonicalIds>,
    tmdb_api_key: Option<&str>,
    want_names: bool,
) -> (CanonicalIds, Vec<String>) {
    let mut names: Vec<String> = Vec::new();
    push_name(&mut names, title);
    for alt in alt_titles {
        push_name(&mut names, alt);
    }

    let mut ids = seed.cloned().unwrap_or_default();
    sanitize_tmdb_kind(&mut ids, media_type);
    let mut register_trusted = seed.is_some_and(|s| !s.is_empty());
    let title_key = match_cache_key(title, year, media_type);
    if let Some(cached) = crosswalk.lookup_by_title_key(&title_key)
        && ids.merge_checked(&cached)
    {
        register_trusted = true;
    }
    crosswalk.enrich(&mut ids);
    sanitize_tmdb_kind(&mut ids, media_type);

    // IDs-only callers with a sufficient tuple skip the network.
    let sufficient = match media_type {
        MediaType::Anime => ids.kitsu.is_some() && ids.imdb.is_some(),
        MediaType::Movie | MediaType::Series => ids.imdb.is_some(),
    };
    if sufficient && !want_names {
        return (ids, names);
    }

    // TMDB alternative titles need a TMDB ID. When seed/cache
    // already knows it, fetch them in the same parallel round;
    // otherwise they are a short bounded tail after the merge.
    let key = tmdb_api_key.map(str::trim).filter(|k| !k.is_empty());
    let tmdb_alt_target = |ids: &CanonicalIds| -> Option<String> {
        let numeric = ids.tmdb_numeric()?.to_string();
        let kind_ok = match ids.tmdb_kind() {
            Some("movie") => !media_type.is_episodic(),
            Some("tv") => media_type.is_episodic(),
            _ => true,
        };
        (want_names && key.is_some() && kind_ok).then_some(numeric)
    };
    let pre_alt = tmdb_alt_target(&ids);
    let sources_fut = fetch_sources(client, title, alt_titles, year, media_type, tmdb_api_key);
    let pre_alt_fut = async {
        match (key, &pre_alt) {
            (Some(k), Some(numeric)) => tokio::time::timeout(
                TMDB_ALT_TIMEOUT,
                tmdb::alternative_titles(client, k, numeric, media_type),
            )
            .await
            .unwrap_or_default(),
            _ => Vec::new(),
        }
    };
    let (results, pre_alt_names) = tokio::join!(sources_fut, pre_alt_fut);

    // Only seed/cache/enriched IDs plus register-strength source
    // IDs may be persisted; alt-only verified merges stay
    // request-scoped.
    let mut register_ids = ids.clone();
    if merge_source_results(
        &mut ids,
        &mut register_ids,
        &mut names,
        results,
        title,
        alt_titles,
        year,
        media_type,
    ) {
        register_trusted = true;
    }
    crosswalk.enrich(&mut ids);
    sanitize_tmdb_kind(&mut ids, media_type);

    // Anime-movie second wave (phase 6): only when weak/no IMDb.
    if anime_movie_second_wave(media_type, &ids, names.len()) {
        let second = fetch_anime_movie_sources(client, title, alt_titles).await;
        if merge_source_results(
            &mut ids,
            &mut register_ids,
            &mut names,
            second,
            title,
            alt_titles,
            year,
            media_type,
        ) {
            register_trusted = true;
        }
        crosswalk.enrich(&mut ids);
        sanitize_tmdb_kind(&mut ids, media_type);
    }

    for alt in &pre_alt_names {
        push_name(&mut names, alt);
    }
    if pre_alt.is_none()
        && let (Some(k), Some(numeric)) = (key, tmdb_alt_target(&ids))
    {
        let alts = tokio::time::timeout(
            TMDB_ALT_TIMEOUT,
            tmdb::alternative_titles(client, k, &numeric, media_type),
        )
        .await
        .unwrap_or_default();
        for alt in &alts {
            push_name(&mut names, alt);
        }
    }

    // Rank before the cap so synonyms cannot crowd out
    // romaji/native names (Phase 3).
    let names = rank_alias_names(&names, 16);
    if register_trusted && !register_ids.is_empty() {
        crosswalk.enrich(&mut register_ids);
        sanitize_tmdb_kind(&mut register_ids, media_type);
        crosswalk.register(Some(&title_key), register_ids);
    }
    (ids, names)
}

/// Resolve canonical IDs (`IMDb`, `TMDB`, `TVDB`, `AniList`, `MAL`, `Kitsu`) for any
/// title using the cached Crosswalk first, then racing lightweight APIs (`AniList`,
/// `Cinemeta`, `TVMaze`, optional `TMDB`) in parallel to fill gaps and persist
/// into `crosswalk`.
///
/// Phase 1 safety: every source hit is identity-verified (alias
/// intersection / year / type / season) before its IDs merge, merges
/// are conflict-checked, and the tuple is registered under the
/// title key only when a verified source (or the caller's seed /
/// a prior verified registration) actually contributed.
pub async fn resolve_canonical_ids(
    client: &reqwest::Client,
    crosswalk: &CrosswalkIndex,
    title: &str,
    year: Option<i32>,
    media_type: MediaType,
    seed: Option<&CanonicalIds>,
    tmdb_api_key: Option<&str>,
) -> CanonicalIds {
    resolve_core(
        client,
        crosswalk,
        title,
        &[],
        year,
        media_type,
        seed,
        tmdb_api_key,
        false,
    )
    .await
    .0
}

/// Name engine: collect every known name for a title from free
/// sources (AniList english/romaji/native/synonyms, Kitsu, TVMaze AKAs,
/// Cinemeta; TMDB alternative titles only with an existing key),
/// fetched in parallel in the same round that resolves canonical
/// IDs — no duplicate metadata searches. Hits are verified by
/// alias intersection / year / type / season before their names
/// or IDs are trusted — never first-hit blind. Failure = names
/// we already have; this never blocks Play (callers time-box it).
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
    resolve_core(
        client,
        crosswalk,
        title,
        alt_titles,
        year,
        media_type,
        None,
        tmdb_api_key,
        true,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(title: &str, year: Option<&str>, media_type: MediaType, imdb: &str) -> MetadataHit {
        MetadataHit {
            title: title.to_string(),
            alt_titles: Vec::new(),
            media_type,
            year: year.map(str::to_string),
            poster_url: None,
            backdrop_url: None,
            overview: None,
            season_count: None,
            episode_count: None,
            rating: None,
            ids: CanonicalIds {
                imdb: Some(imdb.to_string()),
                ..Default::default()
            },
        }
    }

    #[test]
    fn pick_verified_rejects_first_hit_wrong_title() {
        let hits = vec![
            hit("Jujutsu Kaisen", Some("2020"), MediaType::Anime, "tt111"),
            hit("Demon Slayer", Some("2019"), MediaType::Anime, "tt222"),
        ];
        let picked = pick_verified_hit(hits, "Demon Slayer", &[], Some(2019), MediaType::Anime);
        assert_eq!(picked.and_then(|h| h.ids.imdb), Some("tt222".to_string()));
    }

    #[test]
    fn pick_verified_remake_ambiguity_needs_year() {
        let hits = || {
            vec![
                hit("Dune", Some("1984"), MediaType::Movie, "tt1984"),
                hit("Dune", Some("2021"), MediaType::Movie, "tt2021"),
            ]
        };
        // No query year: two remakes, no proof — pick neither.
        assert!(pick_verified_hit(hits(), "Dune", &[], None, MediaType::Movie).is_none());
        // Query year singles out the right remake.
        let picked = pick_verified_hit(hits(), "Dune", &[], Some(2021), MediaType::Movie);
        assert_eq!(picked.and_then(|h| h.ids.imdb), Some("tt2021".to_string()));
        // Wrong type never verifies.
        assert!(pick_verified_hit(hits(), "Dune", &[], Some(2021), MediaType::Series).is_none());
    }

    #[test]
    fn pick_verified_season_hit_does_not_prove_base() {
        let hits = vec![hit(
            "Black Clover Season 2",
            Some("2018"),
            MediaType::Anime,
            "ttBC",
        )];
        assert!(
            pick_verified_hit(hits, "Black Clover", &[], Some(2017), MediaType::Anime).is_none()
        );
    }
    #[test]
    fn merge_sources_verified_names_and_ids() {
        let mut demon = hit("Demon Slayer", Some("2019"), MediaType::Anime, "tt9335498");
        demon.alt_titles = vec!["Kimetsu no Yaiba".to_string()];
        let results = SourceResults {
            anilist: vec![
                hit("Jujutsu Kaisen", Some("2020"), MediaType::Anime, "tt111"),
                demon,
            ],
            ..Default::default()
        };
        let mut ids = CanonicalIds::default();
        let mut register_ids = CanonicalIds::default();
        let mut names = vec!["Demon Slayer".to_string()];
        let trusted = merge_source_results(
            &mut ids,
            &mut register_ids,
            &mut names,
            results,
            "Demon Slayer",
            &[],
            Some(2019),
            MediaType::Anime,
        );
        assert!(trusted, "bare-title verified hit is register-strength");
        assert_eq!(ids.imdb.as_deref(), Some("tt9335498"));
        assert!(names.iter().any(|n| n == "Kimetsu no Yaiba"));
        assert!(!names.iter().any(|n| n == "Jujutsu Kaisen"));
    }

    #[test]
    fn merge_sources_alt_only_match_is_not_register_trusted() {
        // Hit matches only through the caller-supplied alt; its
        // names/IDs may be used, but must not register the tuple.
        let mut h = hit(
            "Kimetsu no Yaiba",
            Some("2019"),
            MediaType::Anime,
            "tt9335498",
        );
        h.alt_titles = vec!["Kimetsu no Yaiba".to_string()];
        let results = SourceResults {
            kitsu: vec![h],
            ..Default::default()
        };
        let mut ids = CanonicalIds::default();
        let mut register_ids = CanonicalIds::default();
        let mut names = vec!["Demon Slayer".to_string()];
        let trusted = merge_source_results(
            &mut ids,
            &mut register_ids,
            &mut names,
            results,
            "Demon Slayer",
            &["Kimetsu no Yaiba".to_string()],
            Some(2019),
            MediaType::Anime,
        );
        assert!(!trusted);
        assert_eq!(ids.imdb.as_deref(), Some("tt9335498"));
        assert!(
            register_ids.is_empty(),
            "alt-only verified IDs must not persist"
        );
    }

    #[test]
    fn merge_sources_conflict_keeps_first_verified() {
        let results = SourceResults {
            tmdb: Some(hit("Dune", Some("2021"), MediaType::Movie, "tt1160419")),
            cinemeta: vec![hit("Dune", Some("2021"), MediaType::Movie, "tt9999999")],
            ..Default::default()
        };
        let mut ids = CanonicalIds::default();
        let mut register_ids = CanonicalIds::default();
        let mut names = vec!["Dune".to_string()];
        merge_source_results(
            &mut ids,
            &mut register_ids,
            &mut names,
            results,
            "Dune",
            &[],
            Some(2021),
            MediaType::Movie,
        );
        assert_eq!(ids.imdb.as_deref(), Some("tt1160419"));
    }
    #[test]
    fn donghua_labelled_series_gets_anime_alias_lookup() {
        // Provider label must not gate the alias sources: donghua
        // arrives as Series; movies stay guarded out.
        assert!(anime_alias_lookup(MediaType::Series));
        assert!(anime_alias_lookup(MediaType::Anime));
        assert!(!anime_alias_lookup(MediaType::Movie));

        // AniList hit (typed Anime) verifies against a Series query
        // and contributes its Chinese/romaji names.
        let mut donghua = hit(
            "Peerless Great Lord",
            Some("2021"),
            MediaType::Anime,
            "tt-peerless",
        );
        donghua.alt_titles = vec!["Wushang Shen Di".to_string(), "无上神帝".to_string()];
        let results = SourceResults {
            anilist: vec![donghua],
            ..Default::default()
        };
        let mut ids = CanonicalIds::default();
        let mut register_ids = CanonicalIds::default();
        let mut names = vec!["Peerless Great Lord".to_string()];
        let trusted = merge_source_results(
            &mut ids,
            &mut register_ids,
            &mut names,
            results,
            "Peerless Great Lord",
            &[],
            Some(2021),
            MediaType::Series,
        );
        assert!(trusted);
        assert!(names.iter().any(|n| n == "无上神帝"));
        assert!(names.iter().any(|n| n == "Wushang Shen Di"));

        // Same hit must not verify for a movie query (type guard).
        let mut movie_hit = hit(
            "Peerless Great Lord",
            Some("2021"),
            MediaType::Anime,
            "tt-x",
        );
        movie_hit.alt_titles = vec!["无上神帝".to_string()];
        assert!(
            pick_verified_hit(
                vec![movie_hit],
                "Peerless Great Lord",
                &[],
                Some(2021),
                MediaType::Movie,
            )
            .is_none()
        );
    }

    #[test]
    fn anime_movie_second_wave_only_when_weak_or_no_imdb() {
        let bare = CanonicalIds::default();
        // No IMDb: second wave fires for a movie.
        assert!(anime_movie_second_wave(MediaType::Movie, &bare, 5));
        // IMDb + rich names: no cost for live-action movies.
        let with_imdb = CanonicalIds {
            imdb: Some("tt123".into()),
            ..Default::default()
        };
        assert!(!anime_movie_second_wave(MediaType::Movie, &with_imdb, 5));
        // IMDb but bare names (no romaji/native found): weak, fires.
        assert!(anime_movie_second_wave(MediaType::Movie, &with_imdb, 1));
        assert!(anime_movie_second_wave(MediaType::Movie, &with_imdb, 2));
        // Already holding anime IDs: never re-fire.
        let with_kitsu = CanonicalIds {
            kitsu: Some("42".into()),
            ..Default::default()
        };
        assert!(!anime_movie_second_wave(MediaType::Movie, &with_kitsu, 1));
        // Episodic titles use the first wave, not this one.
        assert!(!anime_movie_second_wave(MediaType::Series, &bare, 1));
        assert!(!anime_movie_second_wave(MediaType::Anime, &bare, 1));
    }

    #[test]
    fn anime_movie_hit_verifies_episodic_hit_rejected() {
        // AniList MOVIE / Kitsu movie hits are typed Movie and
        // contribute romaji/native names to a movie query.
        let mut film = hit(
            "Demon Slayer: Mugen Train",
            Some("2020"),
            MediaType::Movie,
            "tt11032374",
        );
        film.alt_titles = vec![
            "Kimetsu no Yaiba: Mugen Ressha-hen".to_string(),
            "劇場版「鬼滅の刃」無限列車編".to_string(),
        ];
        film.ids.kitsu = Some("44335".to_string());
        let results = SourceResults {
            kitsu: vec![film],
            ..Default::default()
        };
        let mut ids = CanonicalIds::default();
        let mut register_ids = CanonicalIds::default();
        let mut names = vec!["Demon Slayer: Mugen Train".to_string()];
        let trusted = merge_source_results(
            &mut ids,
            &mut register_ids,
            &mut names,
            results,
            "Demon Slayer: Mugen Train",
            &[],
            Some(2020),
            MediaType::Movie,
        );
        assert!(trusted);
        assert_eq!(ids.kitsu.as_deref(), Some("44335"));
        assert!(names.iter().any(|n| n.contains("Mugen Ressha")));
        // An episodic record for the same franchise must not
        // alias the film.
        let series = hit(
            "Demon Slayer: Mugen Train",
            Some("2020"),
            MediaType::Anime,
            "tt999",
        );
        assert!(
            pick_verified_hit(
                vec![series],
                "Demon Slayer: Mugen Train",
                &[],
                Some(2020),
                MediaType::Movie,
            )
            .is_none()
        );
    }

    #[test]
    fn alias_query_names_main_plus_best_alts_bounded() {
        let alts: Vec<String> = [
            "Peerless Great Lord Season 1", // same parsed base as title
            "Wushang Shen Di",
            "无上神帝",
            "PGD",
            "A Very Long Synonym Phrase That Providers Never Use As A Title",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let queries = alias_query_names("Peerless Great Lord", &alts);
        assert_eq!(queries.len(), 3, "bounded: main + 2 alts");
        assert_eq!(queries[0], "Peerless Great Lord");
        assert!(queries.iter().any(|q| q == "Wushang Shen Di"));
        assert!(
            queries.iter().any(|q| q == "无上神帝"),
            "native name keeps a query slot: {queries:?}"
        );
    }
}
