use super::adapter::stream_item_to_release_mapped;
use super::client::AddonClient;
use super::models::InstalledAddon;
use crate::providers::models::Release;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Per-addon cooldown: 429/502/timeout cools only that addon.
static ADDON_COOLDOWN: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
fn addon_cooling(key: &str) -> bool {
    let Ok(mut g) = ADDON_COOLDOWN.lock() else { return false };
    let map = g.get_or_insert_with(HashMap::new);
    match map.get(key) {
        Some(until) if *until > Instant::now() => true,
        Some(_) => { map.remove(key); false }
        None => false,
    }
}
fn addon_cool(key: &str, secs: u64) {
    if let Ok(mut g) = ADDON_COOLDOWN.lock() {
        g.get_or_insert_with(HashMap::new)
            .insert(key.to_string(), Instant::now() + Duration::from_secs(secs.clamp(5, 900)));
    }
}
fn addon_clear(key: &str) {
    if let Ok(mut g) = ADDON_COOLDOWN.lock() {
        if let Some(map) = g.as_mut() { map.remove(key); }
    }
}

pub fn clean_addon_subject_id(subject_id: &str) -> &str {
    subject_id
        .strip_prefix("series:")
        .or_else(|| subject_id.strip_prefix("movie:"))
        .unwrap_or(subject_id)
}

pub async fn aggregate_streams(
    client: &AddonClient,
    addons: &[InstalledAddon],
    subject_id: &str,
    season: usize,
    episode: usize,
    is_series: bool,
) -> (Vec<Release>, Vec<String>) {
    let clean_id = clean_addon_subject_id(subject_id);
    let primary_id = if is_series && episode > 0 {
        let suffix = format!(":{season}:{episode}");
        if clean_id.ends_with(&suffix) {
            clean_id.to_string()
        } else {
            format!("{clean_id}{suffix}")
        }
    } else {
        clean_id.to_string()
    };
    aggregate_streams_for_ids(client, addons, &[primary_id], season, episode, is_series).await
}

/// Query enabled stream addons concurrently (using `FuturesUnordered`) across one or more
/// canonical IDs (e.g. `["tt22248376:1:5", "kitsu:46474:5"]`), picking the right ID per addon
/// based on its `id_prefixes` (`tt` vs `kitsu`/`anilist`/…).
pub async fn aggregate_streams_for_ids(
    client: &AddonClient,
    addons: &[InstalledAddon],
    candidate_ids: &[String],
    season: usize,
    episode: usize,
    is_series: bool,
) -> (Vec<Release>, Vec<String>) {
    aggregate_streams_for_ids_mapped(
        client,
        addons,
        candidate_ids,
        season,
        episode,
        is_series,
        None,
    )
    .await
}

/// IDs one addon is asked for: every namespace it declares,
/// bounded at 5. Prefixes normalize ("kitsu" == "kitsu:").
/// Candidate order is [imdb, kitsu:episode, tmdb, anilist, mal,
/// anidb, tvdb, kitsu:absolute]; the absolute kitsu ID (later-
/// season numbering) is kept even when the cap would cut it.
fn pick_addon_ids(candidate_ids: &[String], id_prefixes: &[String]) -> Vec<String> {
    if id_prefixes.is_empty() {
        return vec![candidate_ids[0].clone()];
    }
    let matches_prefix = |cid: &str| {
        id_prefixes.iter().any(|p| {
            let p = p.trim_end_matches(':');
            cid == p
                || cid.starts_with(&format!("{p}:"))
                // IMDb IDs carry no colon: "tt1234567:1:5".
                || (p == "tt"
                    && cid.starts_with("tt")
                    && cid[2..].chars().next().is_some_and(|c| c.is_ascii_digit()))
        })
    };
    let mut matching: Vec<String> = candidate_ids
        .iter()
        .filter(|cid| matches_prefix(cid))
        .take(5)
        .cloned()
        .collect();
    // Absolute-episode kitsu is last; never let the cap drop it.
    if let Some(abs) = candidate_ids
        .iter()
        .rev()
        .find(|cid| cid.starts_with("kitsu:") && matches_prefix(cid))
        && !matching.contains(abs)
    {
        if matching.len() >= 3 {
            matching.pop();
        }
        matching.push(abs.clone());
    }
    if matching.is_empty() {
        vec![candidate_ids[0].clone()]
    } else {
        matching
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn aggregate_streams_for_ids_mapped(
    client: &AddonClient,
    addons: &[InstalledAddon],
    candidate_ids: &[String],
    season: usize,
    episode: usize,
    is_series: bool,
    absolute: Option<usize>,
) -> (Vec<Release>, Vec<String>) {
    use futures::stream::{self, StreamExt};

    let stream_addons: Vec<&InstalledAddon> = addons
        .iter()
        .filter(|a| a.enabled && a.provides_stream)
        .collect();

    if stream_addons.is_empty() || candidate_ids.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let media_type = if is_series { "series" } else { "movie" };
    let mut jobs = Vec::new();

    for addon in stream_addons {
        // Query every candidate ID namespace this addon declares
        // (Phase 4: was one picked ID — a Torrentio-style addon
        // answering both tt and kitsu was only asked one, and
        // the other namespace's streams never appeared). IDs are
        // identity-verified upstream and releases dedupe by
        // hash/URL below, so asking both is safe. Bounded (see pick_addon_ids).
        let picked_ids = pick_addon_ids(candidate_ids, &addon.id_prefixes);
        let base_key = AddonClient::base_addon_url(&addon.manifest_url);
        if addon_cooling(&base_key) {
            continue;
        }
        for picked_id in picked_ids {
            let base_url = AddonClient::base_addon_url(&addon.manifest_url);
            let addon_name = addon.name.clone();
            let client_clone = client.clone();
            let m_type = media_type.to_string();

            jobs.push(async move {
                let streams_res = tokio::time::timeout(
                    // 8s: Meteor/Torrentio return 500-1000+ streams
                    // (~200KB JSON); 5s timed out on mobile data
                    // mid-body (2026-12-31).
                    std::time::Duration::from_millis(5000),
                    client_clone.fetch_streams(&base_url, &m_type, &picked_id),
                )
                .await;
                match streams_res {
                    Ok(Ok(items)) => {
                        addon_clear(&base_url);
                        let mut releases = Vec::new();
                        for item in &items {
                            if let Some(rel) = stream_item_to_release_mapped(
                                &addon_name,
                                item,
                                season,
                                episode,
                                absolute,
                            ) {
                                releases.push(rel);
                            }
                        }
                        // Items returned but none matched this
                        // episode = answered, not blocked. Calling it
                        // blocked fed couldn't-check/dead-marking for
                        // a healthy addon (2026-12-31).
                        (releases, None)
                    }
                    // Typed verdict: an addon error/timeout is
                    // CouldntCheck, never proven-none (reliability
                    // §1, 2026-12-30). Returning empty here fed the
                    // negative cache and dead-marking.
                    Ok(Err(err)) => {
                        if err.contains("429") || err.contains("502") {
                            let ra = err.split("retry-after=").nth(1)
                                .and_then(|s| s.trim_end_matches(')').parse::<u64>().ok())
                                .unwrap_or(120);
                            addon_cool(&base_url, ra);
                        }
                        log::warn!("addon {addon_name} failed to fetch streams: {err}");
                        (Vec::new(), Some(format!("{addon_name}: {err}")))
                    }
                    Err(_) => {
                        addon_cool(&base_url, 60);
                        log::warn!("addon {addon_name} timed out fetching streams");
                        (Vec::new(), Some(format!("{addon_name}: timed out")))
                    }
                }
            });
        }
    }

    let mut all_releases = Vec::new();
    let mut blocked_addons = Vec::new();
    // Cap concurrent addon payloads: 3 lets each enabled addon fetch
    // once in parallel without flooding a slow 4G link.
    let mut tasks = stream::iter(jobs).buffer_unordered(3);
    while let Some(res) = tasks.next().await {
        all_releases.extend(res.0);
        if let Some(blocked) = res.1 {
            blocked_addons.push(blocked);
        }
    }

    fn release_dedupe_key(rel: &Release) -> String {
        let direct = rel.direct_url().unwrap_or("");
        // Magnet infohash identity across addons/providers.
        if let Some(pos) = direct.find("btih:") {
            let hash: String = direct[pos + 5..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if !hash.is_empty() {
                return format!(
                    "hash:{}:{}",
                    hash.to_ascii_lowercase(),
                    rel.file_idx.map(|i| i.to_string()).unwrap_or_default()
                );
            }
        }
        if !direct.is_empty() {
            return format!("url:{direct}");
        }
        format!(
            "file:{}:{}",
            rel.filename.to_ascii_lowercase(),
            rel.size_bytes.unwrap_or(0)
        )
    }
    let mut deduplicated: Vec<Release> = Vec::new();
    for rel in all_releases {
        let key = release_dedupe_key(&rel);
        if let Some(existing) = deduplicated
            .iter_mut()
            .find(|r| release_dedupe_key(r) == key)
        {
            for m in rel.mirrors {
                if !existing
                    .mirrors
                    .iter()
                    .any(|em| em.resolver_url == m.resolver_url && em.label == m.label)
                {
                    existing.mirrors.push(m);
                }
            }
            // Mirror-preserving dedupe (phase 3): the duplicate's
            // seeders and Hindi label survive into the kept row.
            existing.seeders = match (existing.seeders, rel.seeders) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            crate::providers::language::merge_language_label(&mut existing.language, rel.language);
        } else {
            deduplicated.push(rel);
        }
    }

    deduplicated.sort_by(|a, b| {
        let q_a = quality_score(a.quality.as_deref());
        let q_b = quality_score(b.quality.as_deref());
        match q_b.cmp(&q_a) {
            std::cmp::Ordering::Equal => {
                let size_a = a.size_bytes.unwrap_or(0);
                let size_b = b.size_bytes.unwrap_or(0);
                match size_b.cmp(&size_a) {
                    std::cmp::Ordering::Equal => {
                        let label_a = a.mirrors.first().map(|m| m.label.as_str()).unwrap_or("");
                        let label_b = b.mirrors.first().map(|m| m.label.as_str()).unwrap_or("");
                        label_a.cmp(label_b)
                    }
                    other => other,
                }
            }
            other => other,
        }
    });

    (deduplicated, blocked_addons)
}

fn quality_score(quality: Option<&str>) -> u32 {
    match quality {
        Some("2160p") => 40,
        Some("1080p") => 30,
        Some("720p") => 20,
        Some("480p") => 10,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn pick_addon_ids_preserves_absolute_kitsu() {
        let ids: Vec<String> = [
            "tt1234567:2:5",
            "kitsu:46474:5",
            "tmdb:999:2:5",
            "kitsu:46474:56",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let prefixes: Vec<String> = ["tt", "kitsu:", "tmdb:"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let picked = pick_addon_ids(&ids, &prefixes);
        assert_eq!(picked.len(), 4);
        assert!(picked.iter().any(|i| i == "kitsu:46474:56"));
        // Narrow prefixes still filter; empty prefixes ask the first.
        assert_eq!(
            pick_addon_ids(&ids, &["kitsu:".to_string()]),
            vec!["kitsu:46474:5".to_string(), "kitsu:46474:56".to_string()]
        );
        assert_eq!(pick_addon_ids(&ids, &[]), vec!["tt1234567:2:5".to_string()]);
    }

    // Chunk 3: a torrent-only addon is no longer "blocked" — its infoHash
    // streams are kept as magnet Releases. Only an addon whose streams
    // have NEITHER an HTTP url NOR an infoHash is reported blocked.
    #[tokio::test]
    async fn test_aggregate_streams_merges_deduplicates_and_keeps_magnet_releases() {
        let listener1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr1 = listener1.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener1.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let body = r#"{"streams":[
                    {"name":"AddonA 720p","title":"Movie.720p.mp4\n💾 1.0 GB","url":"https://cdn.example.com/720p.mp4"},
                    {"name":"AddonA 4K","title":"Movie.2160p.HEVC.mkv\n💾 10.0 GB","url":"https://cdn.example.com/2160p.mkv"}
                ]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener2.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let body = r#"{"streams":[
                    {"name":"TorrentOnly","title":"P2P Swarm","infoHash":"0123456789abcdef0123456789abcdef01234567"}
                ]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let addons = vec![
            InstalledAddon {
                manifest_url: format!("http://{addr1}/manifest.json"),
                name: "HTTP Addon".to_string(),
                version: Some("1.0.0".to_string()),
                description: None,
                enabled: true,
                provides_catalog: false,
                provides_meta: false,
                provides_stream: true,
                id_prefixes: vec![],
                types: vec!["movie".to_string()],
            },
            InstalledAddon {
                manifest_url: format!("http://{addr2}/manifest.json"),
                name: "P2P Addon".to_string(),
                version: Some("1.0.0".to_string()),
                description: None,
                enabled: true,
                provides_catalog: false,
                provides_meta: false,
                provides_stream: true,
                id_prefixes: vec![],
                types: vec!["movie".to_string()],
            },
        ];

        let client = AddonClient::new();
        let (releases, blocked) =
            aggregate_streams(&client, &addons, "tt1234567", 0, 0, false).await;
        assert!(blocked.is_empty(), "magnet streams are kept, not blocked");
        assert_eq!(releases.len(), 3);
        assert_eq!(releases[0].quality.as_deref(), Some("2160p"));
        assert_eq!(releases[1].quality.as_deref(), Some("720p"));
        let magnet = releases
            .iter()
            .find(|r| r.is_torrent())
            .expect("torrent-only addon kept as a magnet release");
        assert!(
            magnet
                .direct_url()
                .is_some_and(|u| u.starts_with("magnet:?xt=urn:btih:"))
        );
    }

    #[test]
    fn test_clean_addon_subject_id_preserves_namespaces() {
        assert_eq!(clean_addon_subject_id("series:kitsu:12345"), "kitsu:12345");
        assert_eq!(clean_addon_subject_id("movie:kitsu:999"), "kitsu:999");
        assert_eq!(clean_addon_subject_id("series:tt0903747"), "tt0903747");
        assert_eq!(clean_addon_subject_id("movie:tt1234567"), "tt1234567");
        assert_eq!(clean_addon_subject_id("tt1234567"), "tt1234567");
    }
}
