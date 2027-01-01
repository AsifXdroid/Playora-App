use super::client::FourKHdHubError;
use crate::providers::models::ResolutionIntent;
use reqwest::Url;
use scraper::{Html, Selector};
use std::net::IpAddr;
use std::sync::LazyLock;

static SEL_DOWNLOAD: LazyLock<Selector> = LazyLock::new(|| {
    Selector::parse("a#download, a.btn-primary, a.btn-success, a.btn[href*='/download/'], a[href*='/download/'], a[href*='gamerxyt.com'], a[href*='hubcloud.php']").unwrap()
});
static SEL_LINKS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a[href]").unwrap());

/// Outcome of looking for one episode inside a folder page
/// (phase 5): a folder that lists episodes but not the requested
/// one must fail that mirror — resolving the folder URL itself
/// made HubCloud take the first download-like link, i.e. the
/// wrong episode plays fine and nothing detects it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EpisodeFolderPick {
    /// Exact SxxExx file link found.
    Exact(String),
    /// Page lists episode files, none is the requested episode.
    FolderWithoutEpisode,
    /// No episode links at all: a single-file page, resolve as-is.
    NotAFolder,
}

/// Parse `SxxExx` (also `S1E2`) from a label/href.
pub fn parse_season_episode(value: &str) -> Option<(usize, usize)> {
    let upper = value.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    for index in 0..bytes.len().saturating_sub(4) {
        if bytes[index] != b'S' {
            continue;
        }
        let Some(season_end) = bytes[index + 1..]
            .iter()
            .position(|b| !b.is_ascii_digit())
            .map(|o| index + 1 + o)
        else {
            continue;
        };
        if season_end == index + 1 || bytes.get(season_end) != Some(&b'E') {
            continue;
        }
        let episode_end = bytes[season_end + 1..]
            .iter()
            .position(|b| !b.is_ascii_digit())
            .map(|o| season_end + 1 + o)
            .unwrap_or(bytes.len());
        if episode_end == season_end + 1 {
            continue;
        }
        if let (Ok(s), Ok(e)) = (
            upper[index + 1..season_end].parse(),
            upper[season_end + 1..episode_end].parse(),
        ) {
            return Some((s, e));
        }
    }
    None
}

/// True for a browsable folder host whose page can be searched
/// for the exact episode file (season packs are only kept on
/// these; a zip on any host is still dropped). fxlinks (BollyFlix
/// season folders) is browsable through the generic host-page
/// extractor, whose exact-episode gate fails the mirror when the
/// requested episode is not provably inside.
pub fn is_browsable_folder_host(url: &str) -> bool {
    let host = Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();
    host.contains("hubcloud.")
        || host.contains("gdflix.")
        || host.contains("driveseed.")
        || host.contains("fxlinks.")
}

/// True only for a URL that is itself a media file / streaming
/// manifest, or a known CDN file endpoint — the `direct_file`
/// truth test. Resolver/host pages (gdflix, pixeldrain page,
/// telegram, shorteners) are NOT direct files even though they
/// are https; marking them direct fed host-page HTML to the
/// player as a quality rung.
pub fn is_direct_media_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return false;
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    const MEDIA_EXTS: &[&str] = &[
        ".mkv", ".mp4", ".m4v", ".avi", ".mov", ".webm", ".m3u8", ".mpd",
    ];
    if MEDIA_EXTS.iter().any(|ext| path.ends_with(ext)) {
        return true;
    }
    // Known CDN / file endpoints whose path carries no extension.
    const CDN_HOSTS: &[&str] = &[
        "googleusercontent.com",
        "googlevideo.com",
        "storage.googleapis.com",
        "cloudflarestorage.com",
        "r2.dev",
        "workers.dev",
        "pages.dev",
        "akamaized.net",
        "cloudfront.net",
        "fastly.net",
        "bunnycdn.com",
        "b-cdn.net",
        "pixel.hubcloud.",
        "hubcdn.",
    ];
    if CDN_HOSTS.iter().any(|h| host.contains(h)) {
        return true;
    }
    // PixelDrain API file endpoint (the /u/<id> page is not direct).
    host.contains("pixeldrain.") && path.starts_with("/api/file/")
}

/// Nav/promo junk on a HubCloud resolver page: login/VPN/telegram/
/// tutorial/IDM/source-page links are not file candidates, however
/// https they are. A real media/CDN URL is never junk by label
/// alone (a "Download File" button pointing at a file stays).
pub fn is_junk_candidate(url: &str, label: &str) -> bool {
    let lower_label = label.to_ascii_lowercase();
    let label_tokens: Vec<&str> = lower_label
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let parsed = Url::parse(url).ok();
    let host = parsed
        .as_ref()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();
    let path = parsed
        .as_ref()
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_default();
    // PixelDrain placeholder id served on dead mirrors.
    if host.contains("pixeldrain.") && path.contains("negn6f") {
        return true;
    }
    const JUNK_HOSTS: &[&str] = &[
        "t.me",
        "telegram.",
        "internetdownloadmanager.",
        "youtube.",
        "youtu.be",
        "instagram.",
        "facebook.",
        "twitter.",
    ];
    if JUNK_HOSTS.iter().any(|h| host == *h || host.contains(h)) {
        return true;
    }
    // VPN/IDM hosts by label segment, not substring ("rapidmovie"
    // contains "idm" and is not an IDM page).
    if host.split('.').any(|seg| {
        seg == "vpn"
            || seg.starts_with("vpn-")
            || seg.ends_with("-vpn")
            || seg == "idm"
            || seg.starts_with("idm-")
    }) {
        return true;
    }
    if is_direct_media_url(url) {
        return false;
    }
    const JUNK_LABEL_TOKENS: &[&str] = &[
        "login", "register", "signup", "vpn", "telegram", "tutorial", "idm", "home", "homepage",
        "source", "sources", "join", "channel", "group", "support", "contact", "about", "privacy",
        "terms", "dmca", "faq", "help", "how", "to",
    ];
    // "Download File" / "Watch Online" are real candidates; a bare
    // nav word is junk only when the label is (mostly) that word,
    // so "Source: FSL Server" style labels survive via host/score.
    let meaningful: Vec<&&str> = label_tokens
        .iter()
        .filter(|t| {
            !matches!(
                **t,
                "download" | "file" | "watch" | "online" | "direct" | "link"
            )
        })
        .collect();
    !meaningful.is_empty() && meaningful.iter().all(|t| JUNK_LABEL_TOKENS.contains(t))
        || path.contains("/login")
        || path.contains("login.php")
        || path.contains("/register")
        || path.contains("/tutorial")
}

/// True when a mirror label names a whole-season pack/folder.
pub fn is_season_pack_label(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    lower.contains("complete season") || lower.contains("season pack")
}

/// Episode-only label (`Episode 5`, `EP05`, `Ep. 5`) with no
/// season marker. Folder pages often name episodes this way
/// while the href is opaque.
pub fn parse_episode_label(value: &str) -> Option<usize> {
    let lower = value.to_ascii_lowercase();
    for marker in [
        "episode ", "episode-", "episode_", "ep.", "ep ", "ep-", "ep_",
    ] {
        if let Some(pos) = lower.find(marker) {
            let digits: String = lower[pos + marker.len()..]
                .trim_start_matches([' ', ':', '-'])
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(n) = digits.parse::<usize>()
                && n > 0
            {
                return Some(n);
            }
        }
    }
    // Glued EP05 / EP5 as a standalone token.
    for token in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
        if let Some(rest) = token.strip_prefix("ep")
            && !rest.is_empty()
            && rest.len() <= 3
            && rest.chars().all(|c| c.is_ascii_digit())
            && let Ok(n) = rest.parse::<usize>()
            && n > 0
        {
            return Some(n);
        }
    }
    None
}

/// Scan a folder page's links for the exact episode. `base` is
/// the page URL (relative hrefs resolve against it). Only https
/// links count; zip links never count as an episode file.
pub fn pick_episode_from_folder(
    html: &str,
    base: &str,
    season: usize,
    episode: usize,
) -> EpisodeFolderPick {
    let doc = Html::parse_document(html);
    let base_url = Url::parse(base).ok();
    let mut saw_episode = false;
    // Opaque same-host hops with identical generic labels: an
    // episode list whose hrefs/labels carry no episode marker.
    // Taking the first is the wrong episode (proven AoT S2E5 ->
    // E01); with ep>1 requested and no exact marker, fail.
    let mut opaque: Vec<(String, String)> = Vec::new();
    for node in doc.select(&SEL_LINKS) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let abs = match base_url.as_ref().and_then(|b| b.join(href).ok()) {
            Some(u) if u.scheme() == "https" => u.to_string(),
            _ if href.starts_with("https://") => href.to_string(),
            _ => continue,
        };
        if abs
            .to_ascii_lowercase()
            .split(['?', '#'])
            .next()
            .is_some_and(is_archive_path)
        {
            continue;
        }
        let text = node.text().collect::<Vec<_>>().join(" ");
        let hay = format!("{text} {abs}");
        if let Some(found) = parse_season_episode(&hay) {
            saw_episode = true;
            if found == (season, episode) {
                return EpisodeFolderPick::Exact(abs);
            }
            continue;
        }
        if let Some(found_ep) = parse_episode_label(&text) {
            saw_episode = true;
            if found_ep == episode {
                return EpisodeFolderPick::Exact(abs);
            }
            continue;
        }
        let host = Url::parse(&abs)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
            .unwrap_or_default();
        let label = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        if (host.contains("hubcloud.")
            || host.contains("gdflix.")
            || host.contains("driveseed.")
            || host.contains("fxlinks."))
            && abs != base
            && !label.is_empty()
        {
            opaque.push((host, label));
        }
    }
    if saw_episode {
        return EpisodeFolderPick::FolderWithoutEpisode;
    }
    if episode > 1 && opaque.len() >= 5 {
        let (host0, label0) = &opaque[0];
        let same = opaque
            .iter()
            .filter(|(h, l)| h == host0 && l == label0)
            .count();
        // Quality-differentiated mirror lists carry the quality
        // in the label, so identical generic labels = episode hops.
        let quality_label = ["480", "720", "1080", "2160", "4k"]
            .iter()
            .any(|q| label0.contains(q));
        if same >= 5 && !quality_label {
            return EpisodeFolderPick::FolderWithoutEpisode;
        }
    }
    EpisodeFolderPick::NotAFolder
}

/// HubCloud "search-recover" mirrors (MoviesDrive single-episode
/// links, found 2026-12-31 on The Detective Is Already Dead) are
/// a JS file-search page, not a drive page: no download link in
/// HTML, so the normal resolver fetched it twice (folder pick +
/// resolve) and parse-failed after the full client timeout on a
/// slow phone, while Best had already picked that dead copy.
/// The page's own JSON API (`?api=search&q=&page=&from_ac=`)
/// answers in ~1s; hits must match the locked query's title
/// tokens (live check returned only an unrelated Harry Potter
/// file for this title) or the mirror fails fast and playback
/// falls back to the next source instead of hanging.
pub fn is_search_recover_url(url: &str) -> bool {
    Url::parse(url)
        .map(|u| {
            u.host_str().is_some_and(|h| h.contains("hubcloud."))
                && u.path().contains("search-recover")
        })
        .unwrap_or(false)
}

fn search_recover_query(url: &Url) -> Option<(String, String)> {
    use base64::Engine;
    let mut q = None;
    let mut from_ac = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "q" => q = Some(v.into_owned()),
            "from_ac" => from_ac = Some(v.into_owned()),
            _ => {}
        }
    }
    let raw = q?;
    // q is base64 of the locked query; tolerate plain text too.
    let padded = format!("{raw}{}", "=".repeat((4 - raw.len() % 4) % 4));
    let query = base64::engine::general_purpose::STANDARD
        .decode(&padded)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .filter(|s| s.chars().any(|c| c.is_alphabetic()))
        .unwrap_or(raw);
    Some((query, from_ac.unwrap_or_default()))
}

fn norm_tokens(s: &str) -> Vec<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() > 2)
        .map(str::to_string)
        .collect()
}

/// Pure hit validation, unit-tested: title-token majority from
/// the locked query, exact episode when the hit names one, and
/// no quality downgrade/upgrade vs the query's quality token.
/// Season marker with no episode: `S01`, `Season 1`, complete/
/// season pack wording. A hit like that is a pack, not the
/// requested episode file.
fn has_season_without_episode(file_name: &str) -> bool {
    if parse_season_episode(file_name).is_some() {
        return false;
    }
    let lower = file_name.to_ascii_lowercase();
    if lower.contains("complete season")
        || lower.contains("season pack")
        || lower.contains("full season")
    {
        return true;
    }
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    tokens.iter().enumerate().any(|(i, t)| {
        // Bare Sxx token (S01 / S1) with no Eyy attached.
        (t.len() >= 2
            && t.len() <= 3
            && t.starts_with('s')
            && t[1..].chars().all(|c| c.is_ascii_digit()))
            // "Season 1" / "Season1" wording.
            || (*t == "season"
                && tokens
                    .get(i + 1)
                    .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())))
            || (t.starts_with("season")
                && t.len() > 6
                && t[6..].chars().all(|c| c.is_ascii_digit()))
    })
}

pub fn search_hit_matches(
    query: &str,
    file_name: &str,
    season: Option<usize>,
    episode: Option<usize>,
) -> bool {
    // Archive hit names (.tar/.zip/.rar/.7z) are packs, never a
    // playable episode/movie file — the hit URL often hides the
    // extension, the name does not.
    let name_lower = file_name.trim().to_ascii_lowercase();
    let name_path = name_lower.split(['?', '#']).next().unwrap_or_default();
    if is_archive_path(name_path) || name_path.ends_with(".m2ts") {
        return false;
    }
    // Episode requested: a season-pack hit (Sxx, no episode)
    // must not stand in for the exact episode.
    if episode.is_some() && has_season_without_episode(file_name) {
        return false;
    }
    let stop = [
        "download", "season", "episode", "single", "complete", "hindi", "english", "audio",
    ];
    let qtokens: Vec<String> = norm_tokens(query)
        .into_iter()
        .filter(|t| !stop.contains(&t.as_str()) && !t.ends_with('p') && t.parse::<u32>().is_err())
        .collect();
    if qtokens.len() < 2 {
        return false;
    }
    let ftokens = norm_tokens(file_name);
    let hits = qtokens.iter().filter(|t| ftokens.contains(t)).count();
    if hits * 5 < qtokens.len() * 3 {
        return false;
    }
    if let (Some(s), Some(e)) = (season, episode)
        && let Some(found) = parse_season_episode(file_name)
        && found != (s, e)
    {
        return false;
    }
    let qlower = query.to_ascii_lowercase();
    let flower = file_name.to_ascii_lowercase();
    for quality in ["2160p", "1440p", "1080p", "720p", "480p", "360p"] {
        if qlower.contains(quality) {
            return flower.contains(quality);
        }
    }
    true
}

pub async fn resolve_search_recover(
    client: &reqwest::Client,
    drive_url: &str,
    intent: ResolutionIntent,
    season: Option<usize>,
    episode: Option<usize>,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    validate_resolver_url(drive_url)?;
    let parsed =
        Url::parse(drive_url).map_err(|_| FourKHdHubError::InvalidUrl(drive_url.into()))?;
    let (query, from_ac) = search_recover_query(&parsed)
        .ok_or_else(|| FourKHdHubError::Parse("HubCloud search query missing".into()))?;
    let mut api = parsed.clone();
    api.query_pairs_mut()
        .clear()
        .append_pair("api", "search")
        .append_pair("q", &query)
        .append_pair("page", "1")
        .append_pair("from_ac", &from_ac);
    let data: serde_json::Value = client
        .get(api)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .map_err(|e| FourKHdHubError::Parse(format!("HubCloud search JSON: {e}")))?;
    let hits = data
        .get("hits")
        .and_then(|h| h.as_array())
        .cloned()
        .unwrap_or_default();
    let mut last_err: Option<FourKHdHubError> = None;
    let mut tried = 0;
    for hit in &hits {
        let name = hit
            .get("file_name")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let Some(hit_url) = hit.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        if is_archive_path(&hit_url.to_ascii_lowercase()) {
            continue;
        }
        if !search_hit_matches(&query, name, season, episode) {
            continue;
        }
        tried += 1;
        if tried > 3 {
            break;
        }
        // Box::pin: resolve() -> resolve_search_recover() cycle.
        match Box::pin(resolve(client, hit_url, intent)).await {
            Ok(list) if !list.is_empty() => return Ok(list),
            Ok(_) => {}
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        FourKHdHubError::NoPlayableMirror(format!(
            "HubCloud search found no matching file for '{query}'"
        ))
    }))
}

pub async fn resolve(
    client: &reqwest::Client,
    drive_url: &str,
    intent: ResolutionIntent,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    if is_search_recover_url(drive_url) {
        return resolve_search_recover(client, drive_url, intent, None, None).await;
    }
    validate_resolver_url(drive_url)?;
    let drive_html = client
        .get(drive_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let resolver_url = {
        let document = Html::parse_document(&drive_html);
        document
            .select(&SEL_DOWNLOAD)
            .filter_map(|node| node.value().attr("href"))
            .find(|href| href.starts_with("https://"))
            .map(str::to_string)
            .ok_or_else(|| FourKHdHubError::Parse("HubCloud resolver link missing".into()))?
    };

    let resolver_html = client
        .get(&resolver_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let mut candidates = extract_script_pixeldrain_urls(&resolver_html)
        .into_iter()
        .map(|url| {
            (
                score(&url, "PixelDrain", intent),
                url,
                "PixelDrain".to_string(),
            )
        })
        .collect::<Vec<_>>();
    // Sync scope: Html is non-Send; extract owned candidates and
    // drop it here so this future stays Send.
    candidates.extend({
        let resolver = Html::parse_document(&resolver_html);
        resolver
            .select(&SEL_LINKS)
            .filter_map(|node| {
                let href = node.value().attr("href")?;
                let label = node.text().collect::<String>();
                if let Some(unwrapped) = unwrap_watch_online_url(href)
                    && let Ok(valid) = validate_playback_url(&unwrapped)
                {
                    return Some((
                        score(&valid, "Watch Online", intent),
                        valid,
                        "Watch Online".to_string(),
                    ));
                }
                if is_junk_candidate(href, &label) {
                    return None;
                }
                validate_playback_url(href).ok().and_then(|url| {
                    let url = pixeldrain_api_url(&url).unwrap_or(url);
                    if is_junk_candidate(&url, &label) {
                        return None;
                    }
                    Some((score(&url, &label, intent), url, clean_label(&label)))
                })
            })
            .collect::<Vec<_>>()
    });
    candidates.sort_by_key(|candidate| candidate.0);
    let mut resolved = candidates
        .into_iter()
        .map(|(_, url, label)| (url, label, Vec::new()))
        .collect::<Vec<_>>();
    resolved.dedup_by(|left, right| left.0 == right.0);
    if resolved.is_empty() {
        Err(FourKHdHubError::NoPlayableMirror(
            "no candidates found".into(),
        ))
    } else {
        Ok(resolved)
    }
}

pub async fn resolve_hubdrive(
    client: &reqwest::Client,
    drive_url: &str,
    intent: ResolutionIntent,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    validate_hubdrive_url(drive_url)?;
    let html = client
        .get(drive_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let hubcloud_url = extract_hubcloud_drive_url(&html)
        .ok_or_else(|| FourKHdHubError::Parse("HubDrive HubCloud mirror missing".into()))?;
    resolve(client, &hubcloud_url, intent).await
}

pub async fn resolve_greenmotors(
    client: &reqwest::Client,
    drive_url: &str,
    intent: ResolutionIntent,
) -> Result<Vec<(String, String, Vec<(String, String)>)>, FourKHdHubError> {
    validate_greenmotors_url(drive_url)?;
    let html = client
        .get(drive_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let target_url = unpack_greenmotors_url(&html)
        .ok_or_else(|| FourKHdHubError::Parse("GreenMotors mirror target missing".into()))?;
    if target_url.contains("hubcloud.") {
        resolve(client, &target_url, intent).await
    } else if target_url.contains("hubdrive.") {
        resolve_hubdrive(client, &target_url, intent).await
    } else {
        validate_playback_url(&target_url).map(|url| vec![(url, "Direct".to_string(), Vec::new())])
    }
}

fn validate_greenmotors_url(raw: &str) -> Result<(), FourKHdHubError> {
    let url = Url::parse(raw).map_err(|_| FourKHdHubError::InvalidUrl(raw.into()))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https"
        || (!host.contains("greenmotors.") && !host.contains("greenmountmotors."))
    {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    Ok(())
}

fn unpack_greenmotors_url(html: &str) -> Option<String> {
    let payload = extract_greenmotors_payload(html)?;
    decode_greenmotors_payload(&payload)
}

fn extract_greenmotors_payload(html: &str) -> Option<String> {
    let needle = "s(";
    let mut search_idx = 0;
    while let Some(pos) = html[search_idx..].find(needle) {
        let abs_pos = search_idx + pos + needle.len();
        let rest = html[abs_pos..].trim_start();
        let after_key = if let Some(stripped) = rest.strip_prefix("'o'") {
            stripped
        } else if let Some(stripped) = rest.strip_prefix("\"o\"") {
            stripped
        } else {
            search_idx = abs_pos;
            continue;
        };
        let after_comma = if let Some(stripped) = after_key.trim_start().strip_prefix(',') {
            stripped
        } else {
            search_idx = abs_pos;
            continue;
        };
        let trimmed = after_comma.trim_start();
        let quote = match trimmed.chars().next() {
            Some(c @ ('\'' | '"')) => c,
            _ => {
                search_idx = abs_pos;
                continue;
            }
        };
        let payload_slice = &trimmed[1..];
        if let Some(end) = payload_slice.find(quote) {
            return Some(payload_slice[..end].to_string());
        }
        search_idx = abs_pos;
    }
    None
}

fn rot13(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'a'..='m' | 'A'..='M' => ((c as u8) + 13) as char,
            'n'..='z' | 'N'..='Z' => ((c as u8) - 13) as char,
            _ => c,
        })
        .collect()
}

fn decode_greenmotors_payload(payload: &str) -> Option<String> {
    use base64::Engine;
    let b64 = &base64::engine::general_purpose::STANDARD;
    let step1_bytes = b64.decode(payload.as_bytes()).ok()?;
    let step1_str = String::from_utf8(step1_bytes).ok()?;
    let step2_bytes = b64.decode(step1_str.as_bytes()).ok()?;
    let step2_str = String::from_utf8(step2_bytes).ok()?;
    let step3_rot = rot13(&step2_str);
    let step4_bytes = b64.decode(step3_rot.as_bytes()).ok()?;
    let step4_str = String::from_utf8(step4_bytes).ok()?;
    let json_val: serde_json::Value = serde_json::from_str(&step4_str).ok()?;
    let target_b64 = json_val.get("o")?.as_str()?;
    let target_bytes = b64.decode(target_b64.as_bytes()).ok()?;
    String::from_utf8(target_bytes).ok()
}

fn extract_hubcloud_drive_url(html: &str) -> Option<String> {
    let document = Html::parse_document(html);
    document.select(&SEL_LINKS).find_map(|node| {
        let raw = node.value().attr("href")?;
        let url = Url::parse(raw).ok()?;
        let host = url.host_str()?;
        (host.contains("hubcloud.") && url.path().starts_with("/drive/")).then(|| url.to_string())
    })
}

fn unwrap_watch_online_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if url.host_str().is_some_and(|h| h.contains("pages.dev")) {
        let b64 = url
            .query_pairs()
            .find(|(k, _)| k == "u")
            .map(|(_, v)| v.into_owned())?;
        use base64::Engine;
        let decoded_bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .ok()?;
        let decoded_str = String::from_utf8(decoded_bytes).ok()?;
        if decoded_str.starts_with("https://") {
            return Some(decoded_str);
        }
    }
    None
}

fn extract_script_pixeldrain_urls(html: &str) -> Vec<String> {
    let mut urls = Vec::new();

    let mut search_prefix = |prefix: &str| {
        let mut remainder = html;
        while let Some(url_offset) = remainder.find(prefix) {
            let candidate = &remainder[url_offset..];
            let end = candidate
                .find(|character: char| {
                    character == '"'
                        || character == '\''
                        || character.is_whitespace()
                        || character == '<'
                        || character == '\\'
                })
                .unwrap_or(candidate.len());
            if let Some(url) = pixeldrain_api_url(&candidate[..end])
                && !urls.contains(&url)
            {
                urls.push(url);
            }
            remainder = &candidate[end..];
        }
    };

    search_prefix("https://pixeldrain.dev/u/");
    search_prefix("https://pixeldrain.com/u/");
    search_prefix("https://pixeldrain.dev/api/file/");
    search_prefix("https://pixeldrain.com/api/file/");
    urls
}

fn pixeldrain_api_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if !host.contains("pixeldrain.") {
        return None;
    }
    let id = if let Some(stripped) = url.path().strip_prefix("/u/") {
        stripped.trim_matches('/')
    } else {
        let stripped = url.path().strip_prefix("/api/file/")?;
        stripped.trim_matches('/')
    };
    // negn6f is the placeholder id dead HubCloud mirrors serve;
    // it is not a file.
    if id.is_empty()
        || id.eq_ignore_ascii_case("negn6f")
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return None;
    }
    Some(format!("https://{}/api/file/{}?download", host, id))
}

fn validate_resolver_url(raw: &str) -> Result<(), FourKHdHubError> {
    let url = Url::parse(raw).map_err(|_| FourKHdHubError::InvalidUrl(raw.into()))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https" || !host.contains("hubcloud.") || !url.path().starts_with("/drive/")
    {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    Ok(())
}

fn validate_hubdrive_url(raw: &str) -> Result<(), FourKHdHubError> {
    let url = Url::parse(raw).map_err(|_| FourKHdHubError::InvalidUrl(raw.into()))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https" || !host.contains("hubdrive.") || !url.path().starts_with("/file/") {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    Ok(())
}

pub fn is_archive_path(path: &str) -> bool {
    [".zip", ".tar", ".rar", ".7z", ".tar.gz", ".tgz"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

pub fn validate_playback_url(raw: &str) -> Result<String, FourKHdHubError> {
    let url =
        normalize_playback_url_str(raw).ok_or_else(|| FourKHdHubError::InvalidUrl(raw.into()))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    if host == "localhost"
        || host.ends_with(".local")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| !is_public_ip(address))
        || is_archive_path(&path)
        || path.contains("login.php")
        || path.contains("logout")
        || host.contains("greenmotors.")
        || host.contains("greenmountmotors.")
    {
        return Err(FourKHdHubError::InvalidUrl(raw.into()));
    }
    Ok(url.to_string())
}

fn normalize_playback_url_str(raw: &str) -> Option<Url> {
    if let Ok(url) = Url::parse(raw) {
        return Some(url);
    }
    let (scheme_host, rest) = {
        let idx = raw.find("://")?;
        let after_scheme = &raw[idx + 3..];
        let host_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let host = &after_scheme[..host_end];
        if host.is_empty() || host.contains(' ') {
            return None;
        }
        (&raw[..idx + 3 + host_end], &after_scheme[host_end..])
    };

    let (path_part, query_fragment) = if let Some(pos) = rest.find(['?', '#']) {
        (&rest[..pos], &rest[pos..])
    } else {
        (rest, "")
    };

    let encoded_path = path_part
        .split('/')
        .map(|segment| {
            segment
                .split(':')
                .map(|sub| {
                    percent_encoding::utf8_percent_encode(sub, percent_encoding::NON_ALPHANUMERIC)
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join(":")
        })
        .collect::<Vec<_>>()
        .join("/");

    let full = format!("{}{}{}", scheme_host, encoded_path, query_fragment);
    Url::parse(&full).ok()
}

fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            !(address.is_private()
                || address.is_loopback()
                || address.is_link_local()
                || address.is_broadcast()
                || address.is_documentation()
                || address.is_unspecified())
        }
        IpAddr::V6(address) => {
            !(address.is_loopback()
                || address.is_unspecified()
                || address.is_unique_local()
                || address.is_unicast_link_local())
        }
    }
}

pub fn score(url: &str, label: &str, intent: ResolutionIntent) -> u8 {
    let value = format!("{} {}", url, label).to_ascii_lowercase();
    match intent {
        ResolutionIntent::Playback => {
            if value.contains("pixel.hubcloud.")
                || value.contains("googleusercontent.com")
                || value.contains("googlevideo.com")
                || value.contains("cloudflarestorage.com")
                || value.contains("r2.cloudflarestorage.com")
                || value.contains("fsl server")
                || value.contains("10gbps")
                || value.contains("r2.dev")
                || value.contains("workers.dev")
                || value.contains("download file")
                || value.contains("watch online")
            {
                0
            } else if value.contains("storage.googleapis.com")
                || value.contains("hubcloud.cx/re/")
                || value.contains("hubcloud.fans/re/")
            {
                1
            } else if value.contains("pixeldrain.com")
                || value.contains("pixeldrain.dev")
                || value.contains("pixeldrain")
            {
                2
            } else if value.contains("testzip.php")
                || value.contains("vcloud.php")
                || value.contains("drive.php")
                || value.contains("gpdl.")
            {
                3
            } else {
                4
            }
        }
        ResolutionIntent::Download => {
            if value.contains("pixel.hubcloud.")
                || value.contains("googleusercontent.com")
                || value.contains("cloudflarestorage.com")
                || value.contains("r2.cloudflarestorage.com")
                || value.contains("fsl server")
                || value.contains("r2.dev")
                || value.contains("workers.dev")
                || value.contains("watch online")
            {
                0
            } else if value.contains("storage.googleapis.com")
                || value.contains("hubcloud.cx/re/")
                || value.contains("hubcloud.fans/re/")
            {
                1
            } else if value.contains("pixeldrain.com")
                || value.contains("pixeldrain.dev")
                || value.contains("pixeldrain")
            {
                2
            } else if value.contains("googlevideo.com")
                || value.contains("testzip.php")
                || value.contains("vcloud.php")
                || value.contains("drive.php")
                || value.contains("gpdl.")
            {
                3
            } else {
                4
            }
        }
    }
}

fn clean_label(label: &str) -> String {
    let clean = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        "Direct".into()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_encodes_unencoded_playback_paths() {
        let raw = "https://cdn.example.com/0:/Game of Thrones/Game.of.Thrones.S01E01.[1080p].mkv";
        let validated = validate_playback_url(raw).expect("valid url with spaces");
        assert!(validated.starts_with("https://cdn.example.com/0:/Game%20of%20Thrones/"));
        assert!(validated.ends_with(".mkv"));
    }

    #[test]
    fn rejects_invalid_and_insecure_playback_urls() {
        assert!(validate_playback_url("http://insecure.com/file.mkv").is_err());
        assert!(validate_playback_url("https://localhost/file.mkv").is_err());
        assert!(validate_playback_url("https://127.0.0.1/file.mkv").is_err());
        assert!(validate_playback_url("https://192.168.1.100/file.mkv").is_err());
        assert!(validate_playback_url("https://example.com/archive.zip").is_err());
        assert!(validate_playback_url("https://example.com/show.tar").is_err());
        assert!(validate_playback_url("https://example.com/show.rar").is_err());
        assert!(validate_playback_url("https://example.com/show.7z").is_err());
        assert!(validate_playback_url("https://example.com/login.php").is_err());
    }

    #[test]
    fn episode_folder_pick_exact_or_fail_never_first() {
        let html = r#"<a href="https://hubcloud.ist/drive/e1">Show S01E01 1080p</a>
        <a href="https://hubcloud.ist/drive/e2">Show S01E02 1080p</a>
        <a href="https://hubcloud.ist/drive/pack.zip">Show S01E03</a>"#;
        // Exact SxxExx wins; the .zip link is never an episode file.
        assert_eq!(
            pick_episode_from_folder(html, "https://hubcloud.ist/drive/folder", 1, 2),
            EpisodeFolderPick::Exact("https://hubcloud.ist/drive/e2".into())
        );
        assert_eq!(
            pick_episode_from_folder(html, "https://hubcloud.ist/drive/folder", 1, 3),
            EpisodeFolderPick::FolderWithoutEpisode
        );
        assert_eq!(
            pick_episode_from_folder(html, "https://hubcloud.ist/drive/folder", 1, 9),
            EpisodeFolderPick::FolderWithoutEpisode
        );
        assert_eq!(
            pick_episode_from_folder(
                r#"<a href="https://hubcloud.ist/drive/x">Download</a>"#,
                "https://hubcloud.ist/drive/x",
                1,
                1
            ),
            EpisodeFolderPick::NotAFolder
        );
        assert!(is_browsable_folder_host("https://gdflix.io/folder/abc"));
        assert!(is_browsable_folder_host(
            "https://driveseed.example/folder/abc"
        ));
        assert!(!is_browsable_folder_host("https://pixeldrain.com/u/abc"));
        assert!(is_season_pack_label("Complete Season 1 1080p"));
        assert!(!is_season_pack_label("Single Episode 1080p"));
    }

    #[test]
    fn search_recover_hit_validation() {
        // Live 2026-12-31: this query's only hit was Harry Potter.
        let q = "Download The Detective Is Already Dead 1080p";
        assert!(!search_hit_matches(
            q,
            "2160p 4K UHD HDR10 - Harry Potter and the Half-Blood Prince (2009).mkv",
            Some(1),
            Some(1)
        ));
        assert!(search_hit_matches(
            q,
            "The.Detective.Is.Already.Dead.S01E01.1080p.WEB-DL.HEVC.mkv",
            Some(1),
            Some(1)
        ));
        assert!(!search_hit_matches(
            q,
            "The.Detective.Is.Already.Dead.S01E02.1080p.WEB-DL.mkv",
            Some(1),
            Some(1)
        ));
        assert!(!search_hit_matches(
            q,
            "The.Detective.Is.Already.Dead.S01E01.720p.WEB-DL.mkv",
            Some(1),
            Some(1)
        ));
        assert!(is_search_recover_url(
            "https://hubcloud.ist/drive/search-recover.php?from_ac=x&q=y"
        ));
        assert!(!is_search_recover_url("https://hubcloud.ist/drive/abc"));
    }

    #[test]
    fn scores_mirrors_by_priority() {
        assert_eq!(
            score(
                "https://pixel.hubcloud.ist/?id=123",
                "Download [Server : 10Gbps]",
                ResolutionIntent::Playback
            ),
            0
        );
        // workers.dev is a top playback candidate too (dead-Best fix).
        assert_eq!(
            score(
                "https://worker.sub.workers.dev/file.mkv",
                "Cloudflare",
                ResolutionIntent::Playback
            ),
            0
        );
        assert_eq!(
            score(
                "https://cdn.example.com/abc",
                "Download File",
                ResolutionIntent::Playback
            ),
            0
        );
        assert_eq!(
            score(
                "https://worker.sub.workers.dev/file.mkv",
                "Cloudflare",
                ResolutionIntent::Download
            ),
            0
        );
        assert_eq!(
            score(
                "https://c357acb6.r2.cloudflarestorage.com/file.mkv",
                "FSL Server",
                ResolutionIntent::Playback
            ),
            0
        );
        assert_eq!(
            score(
                "https://storage.googleapis.com/bucket/file.mkv",
                "Storage",
                ResolutionIntent::Playback
            ),
            1
        );
        assert_eq!(
            score(
                "https://pixeldrain.com/api/file/abc?download",
                "PixelDrain",
                ResolutionIntent::Playback
            ),
            2
        );
        assert_eq!(
            score(
                "https://unknown-mirror.org/file.mkv",
                "Unknown",
                ResolutionIntent::Playback
            ),
            4
        );
    }

    #[test]
    fn junk_candidates_and_direct_truth() {
        assert!(is_junk_candidate("https://t.me/channel", "Join Telegram"));
        assert!(is_junk_candidate("https://hubcloud.ist/login.php", "Login"));
        assert!(is_junk_candidate("https://example.com/vpn", "VPN"));
        assert!(is_junk_candidate("https://example.com/tut", "Tutorial"));
        assert!(is_junk_candidate("https://example.com/idm", "IDM"));
        assert!(is_junk_candidate("https://example.com/src", "Source"));
        assert!(is_junk_candidate(
            "https://pixeldrain.com/u/negn6f",
            "PixelDrain"
        ));
        assert!(pixeldrain_api_url("https://pixeldrain.com/u/negn6f").is_none());
        assert!(!is_junk_candidate(
            "https://cdn.example.com/file.mkv",
            "Download File"
        ));
        assert!(!is_junk_candidate(
            "https://pixel.hubcloud.ist/?id=1",
            "FSL Server"
        ));
        assert!(is_direct_media_url("https://cdn.example.com/file.mkv?x=1"));
        assert!(is_direct_media_url("https://cdn.example.com/live.m3u8"));
        assert!(is_direct_media_url("https://x.workers.dev/abc"));
        assert!(is_direct_media_url(
            "https://pixeldrain.com/api/file/abc?download"
        ));
        assert!(!is_direct_media_url("https://pixeldrain.com/u/abc"));
        assert!(!is_direct_media_url("https://gdflix.io/file/abc"));
        assert!(!is_direct_media_url("https://hubcloud.ist/drive/abc"));
        assert!(is_browsable_folder_host("https://fxlinks.example/folder/1"));
    }

    #[test]
    fn search_recover_rejects_archive_and_pack_hits() {
        let q = "Download The Detective Is Already Dead 1080p";
        assert!(!search_hit_matches(
            q,
            "The.Detective.Is.Already.Dead.S01E01.1080p.tar",
            Some(1),
            Some(1)
        ));
        assert!(!search_hit_matches(
            q,
            "The.Detective.Is.Already.Dead.S01E01.1080p.zip",
            Some(1),
            Some(1)
        ));
        assert!(!search_hit_matches(
            q,
            "The.Detective.Is.Already.Dead.S01.1080p.WEB-DL.mkv",
            Some(1),
            Some(1)
        ));
        assert!(!search_hit_matches(
            q,
            "The Detective Is Already Dead Season 1 1080p.mkv",
            Some(1),
            Some(1)
        ));
        assert!(!search_hit_matches(
            q,
            "The Detective Is Already Dead Complete Season 1080p.mkv",
            Some(1),
            Some(1)
        ));
        // Movie request: season wording alone does not reject.
        assert!(search_hit_matches(
            "Download Some Movie 1080p",
            "Some.Movie.1080p.WEB-DL.mkv",
            None,
            None
        ));
        // Episode-label folder pick + opaque episode hops fail.
        let html = r#"<a href="https://hubcloud.ist/drive/a">Episode 1</a><a href="https://hubcloud.ist/drive/b">Episode 2</a>"#;
        assert_eq!(
            pick_episode_from_folder(html, "https://hubcloud.ist/drive/f", 1, 2),
            EpisodeFolderPick::Exact("https://hubcloud.ist/drive/b".into())
        );
        let opaque: String = (0..6)
            .map(|i| format!(r#"<a href="https://gdflix.io/file/{i}">Download</a>"#))
            .collect();
        assert_eq!(
            pick_episode_from_folder(&opaque, "https://gdflix.io/folder/x", 2, 5),
            EpisodeFolderPick::FolderWithoutEpisode
        );
        // Ep1 request may take the first opaque hop (not wrong-ep).
        assert_eq!(
            pick_episode_from_folder(&opaque, "https://gdflix.io/folder/x", 2, 1),
            EpisodeFolderPick::NotAFolder
        );
    }

    #[test]
    fn decodes_greenmotors_payload_pipeline() {
        let payload = "Y214WE0xWjNZbXRhVUdwMmIxQldObFo2ZFRCeFZVOXRRbmxxYVV0UU9XRndla2w1YjNveGFYRlVPV3h3YkRWM2IxVkpka3RRT1dKdk1qRjViMVJUYUUxVVNXeExVRGgyV1ZCWGFWWjNZblpNU0hWR1dsUkJWa2RIVFZweVIzbHBUVk54V0c1NlYxVkNSMU51UkcxSmFreHRRVVZ4ZVdOV1JtRlBlRzlKU1RKTWJVRkNjbnBCYUVwaGVYbHZlWGswU25vMWVISktXbTFIZDFaMmMwUTlQUT09";
        let target = decode_greenmotors_payload(payload);
        assert_eq!(
            target.as_deref(),
            Some("https://hubcloud.ist/drive/sssrvrzv1fwrssv")
        );
    }

    #[test]
    fn extracts_greenmotors_script_payload() {
        let snippet = r#"<script>function s(e,t,i){}s('o','TEST_PAYLOAD_ABC123',180000);</script>"#;
        assert_eq!(
            extract_greenmotors_payload(snippet).as_deref(),
            Some("TEST_PAYLOAD_ABC123")
        );
    }
}
