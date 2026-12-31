mod app_update;
#[cfg(not(target_os = "android"))]
mod mpv_ipc;
mod preview_channel;
mod stream_proxy;
mod torrent_stream;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod mpv_embed;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod xembed;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use std::sync::OnceLock;

use stream_proxy::{LocalStreamProxy, StreamEntry};

use playora_core::config;
use playora_core::download::{self, safe_file_stem};
use playora_core::favorites::{FavoriteItem, FavoritesManager};
use playora_core::history::{HistoryManager, WatchHistoryItem};
use playora_core::player;
// PlayerKind is only used by the desktop external-player path
// (cfg'd out on Android) — gate the import so the Android build
// does not warn about an unused import.
#[cfg(not(target_os = "android"))]
use playora_core::player::PlayerKind;
use playora_core::providers::addons::client::AddonClient;
use playora_core::providers::addons::models::{addon_preset, InstalledAddon};
use playora_core::providers::matcher::{parse_year, pin_key};
use playora_core::providers::models::{
    CatalogItem, MediaDetails, MediaType, NoProviderInfo, ProviderKind, Release, ResolutionIntent,
    SubtitleOption, SwitchCandidate, SwitchOutcome, SwitchReason,
};
use playora_core::providers::tv::{Channel, M3UParser};
use playora_core::service::{PlayoraService, SwitchProgress, SwitchProgressCallback};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};
use tokio::sync::Mutex;

#[cfg(target_os = "android")]
struct AndroidPlayerHandle<R: tauri::Runtime>(tauri::plugin::PluginHandle<R>);

#[derive(Clone, Serialize, Deserialize)]
pub struct UiDownloadItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: f64,
    pub bytes_per_second: f64,
    pub status: String,
    pub path: String,
    /// Poster for the Downloads page. Old saved entries have none
    /// (serde default) — they fall back to the neutral tile.
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub season: usize,
    #[serde(default)]
    pub episode: usize,
    #[serde(default)]
    pub is_series: bool,
}

#[derive(Clone)]
pub struct DownloadControl {
    pub cancel: Arc<AtomicBool>,
    pub pid: Arc<Mutex<Option<u32>>>,
    pub req: DownloadRequest,
    pub dest: PathBuf,
    /// Worker-exit signal: retry/delete await this after Pause so a
    /// still-exiting worker never fights its replacement over the
    /// same .part / torrent work folder.
    pub exited: Arc<AtomicBool>,
    pub done: Arc<tokio::sync::Notify>,
}

impl DownloadControl {
    fn new(req: DownloadRequest, dest: PathBuf) -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(Mutex::new(None)),
            req,
            dest,
            exited: Arc::new(AtomicBool::new(true)),
            done: Arc::new(tokio::sync::Notify::new()),
        }
    }
    async fn await_exit(&self) {
        if self.exited.load(Ordering::SeqCst) {
            return;
        }
        let _ =
            tokio::time::timeout(std::time::Duration::from_secs(15), self.done.notified()).await;
    }
}

/// Downloads survive app restart: list + request + dest persist to
/// data_dir/downloads.json; on launch they restore as Paused (or
/// their finished state) and Retry reuses the partial files.
#[derive(Clone, Serialize, Deserialize)]
struct PersistedDownload {
    item: UiDownloadItem,
    req: DownloadRequest,
    dest: String,
}

fn downloads_persist_path() -> Option<PathBuf> {
    config::data_dir().map(|d| d.join("downloads.json"))
}

static PERSIST_LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();


/// Parse SxxExx from a title/filename (Dexter - S01E01, S1E2, 1x02).
fn parse_season_episode(text: &str) -> Option<(usize, usize)> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b's' {
            let rest = &lower[i + 1..];
            let mut parts = rest.splitn(2, 'e');
            if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
                let season: String = a.chars().take_while(|c| c.is_ascii_digit()).collect();
                let episode: String = b.chars().take_while(|c| c.is_ascii_digit()).collect();
                if a.len() == season.len() && !season.is_empty() && !episode.is_empty() {
                    if let (Ok(se), Ok(ep)) = (season.parse(), episode.parse()) {
                        if se > 0 && ep > 0 { return Some((se, ep)); }
                    }
                }
            }
        }
    }
    None
}

/// Canonical series title: strip any " - SxxEyy" suffix, normalise.
fn canonical_title(title: &str) -> String {
    let mut t = title.trim().to_string();
    if let Some((se, ep)) = parse_season_episode(&t) {
        for pat in [format!(" - S{se:02}E{ep:02}"), format!(" S{se:02}E{ep:02}"),
                    format!(" - S{se}E{ep}"), format!(" S{se}E{ep}")] {
            if let Some(idx) = t.to_ascii_lowercase().find(&pat.to_ascii_lowercase()) {
                t.truncate(idx);
                break;
            }
        }
    }
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
}

fn magnet_infohash(release: &Release) -> Option<String> {
    release.mirrors.iter().find_map(|m| {
        let u = m.resolver_url.to_ascii_lowercase();
        u.split("urn:btih:").nth(1).map(|h| h.chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>())
            .filter(|h| !h.is_empty())
    })
}

/// Download identity: canonical title + season + episode. A generic
/// series entry (season/episode 0, the old isSeries bug) matches the
/// S01E01 entry for the same title/magnet so the pair merges to one.
fn same_download_identity(a_title: &str, a_se: usize, a_ep: usize, a_rel: Option<&Release>,
                          b_title: &str, b_se: usize, b_ep: usize, b_rel: Option<&Release>) -> bool {
    if canonical_title(a_title) != canonical_title(b_title) { return false; }
    if a_se == b_se && a_ep == b_ep { return true; }
    // One side generic (0/0): same title + (same magnet or other is S01E01-ish series)
    let generic = (a_se == 0 && a_ep == 0) || (b_se == 0 && b_ep == 0);
    if !generic { return false; }
    match (a_rel.and_then(magnet_infohash), b_rel.and_then(magnet_infohash)) {
        (Some(x), Some(y)) => x == y,
        _ => true, // same canonical title, one generic: the duplicate pair
    }
}

async fn persist_downloads(
    downloads: &Arc<Mutex<Vec<UiDownloadItem>>>,
    controls: &Arc<Mutex<HashMap<String, DownloadControl>>>,
) {
    // Serialize persists + atomic tmp/rename: a poll racing a delete
    // must never resurrect a deleted entry after restart.
    let _guard = PERSIST_LOCK.get_or_init(|| Mutex::new(())).lock().await;
    let Some(path) = downloads_persist_path() else {
        return;
    };
    let items = downloads.lock().await.clone();
    let ctrls = controls.lock().await;
    let persisted: Vec<PersistedDownload> = items
        .into_iter()
        .filter_map(|item| {
            ctrls.get(item.id.as_str()).map(|c| PersistedDownload {
                item,
                req: c.req.clone(),
                dest: c.dest.to_string_lossy().into_owned(),
            })
        })
        .collect();
    drop(ctrls);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(&persisted) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Normalise a stored download status to plain words. Old builds saved
/// raw Rust/OS errors ("Failed: Could not save the downloaded file: No
/// such file or directory (os error 2)"); the user must never see an
/// "(os error N)" string. Only the displayed text changes.
fn plain_failed_status(status: &str) -> String {
    let Some(raw) = status.strip_prefix("Failed:") else {
        return status.to_string();
    };
    let raw = raw.trim();
    let low = raw.to_lowercase();
    if low.contains("could not save")
        || low.contains("couldn't save")
        || low.contains("no space")
        || low.contains("storage full")
        || low.contains("storagefull")
        || low.contains("os error 28")
    {
        if low.contains("no space")
            || low.contains("storage full")
            || low.contains("storagefull")
            || low.contains("os error 28")
        {
            return "Failed: Couldn't save — your storage may be full".to_string();
        }
        return "Failed: Couldn't save the finished file".to_string();
    }
    // Any other raw OS error: drop the "(os error N)" tail, keep the words.
    let cleaned = match raw.find("(os error") {
        Some(idx) => raw[..idx].trim(),
        None => raw,
    };
    if cleaned.is_empty() {
        "Failed".to_string()
    } else {
        format!("Failed: {cleaned}")
    }
}

async fn restore_downloads(state: &AppState) {
    {
        let list = state.downloads.lock().await;
        if !list.is_empty() {
            return;
        }
    }
    let Some(path) = downloads_persist_path() else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(persisted) = serde_json::from_str::<Vec<PersistedDownload>>(&text) else {
        return;
    };
    // One-time migration: collapse duplicate entries for the same
    // destination left by the old startDownload-per-attempt behaviour.
    // For each dest keep the Completed entry if there is one, else the
    // newest non-Failed entry, else the newest entry. (List order is
    // newest-first — new entries insert at 0 — so the first match in
    // each class wins.) get_downloads persists the cleaned list.
    let mut by_dest: Vec<(String, PersistedDownload)> = Vec::new();
    for mut p in persisted {
        if matches!(p.item.status.as_str(), "Downloading" | "Preparing" | "Waiting") {
            p.item.status = "Paused".to_string();
            p.item.bytes_per_second = 0.0;
        }
        // Fill series identity from the request / title (old entries
        // predate the fields; generic Dexter pair merges below).
        if p.item.season == 0 && p.req.season > 0 { p.item.season = p.req.season; }
        if p.item.episode == 0 && p.req.episode > 0 { p.item.episode = p.req.episode; }
        if p.item.season == 0 {
            if let Some((se, ep)) = parse_season_episode(&p.item.title) {
                p.item.season = se; p.item.episode = ep;
            }
        }
        p.item.is_series = p.item.is_series || p.req.is_series || p.item.season > 0;
        // Completed entry whose file is gone (deleted outside the app /
        // publish failed): drop it instead of a forever-finished ghost.
        if p.item.status == "Completed"
            && !std::path::Path::new(&p.item.path).exists()
            && !std::path::Path::new(&p.dest).exists()
        {
            continue;
        }
        if p.item.status == "Completed" && !std::path::Path::new(&p.item.path).exists() {
            p.item.path = p.dest.clone();
        }
        // Old builds stored raw OS errors as the status — normalise to
        // plain words at restore. Only the displayed text changes; id
        // and dest are untouched. (The "Failed" prefix is kept, so the
        // dedup ranking below still treats it as failed.)
        p.item.status = plain_failed_status(&p.item.status);
        // Entries saved before the Playora rename point at the old
        // public folder — the files moved, so rewrite the path.
        #[cfg(target_os = "android")]
        {
            let legacy = public_moviebox_dir().to_string_lossy().into_owned();
            let current = public_playora_dir().to_string_lossy().into_owned();
            if let Some(rest) = p.item.path.strip_prefix(&legacy) {
                p.item.path = format!("{current}{rest}");
            }
        }
        let key = p.dest.clone();
        let rank = |s: &str| -> u8 {
            if s == "Completed" {
                2
            } else if s.starts_with("Failed") {
                0
            } else {
                1
            }
        };
        // Merge by dest OR canonical identity (generic + S01E01 pair).
        // Prefer Completed, then the entry WITH season/episode, then rank.
        let score = |x: &PersistedDownload| -> (u8, u8) {
            (rank(&x.item.status), u8::from(x.item.season > 0))
        };
        match by_dest.iter_mut().find(|(k, kept)| {
            *k == key || same_download_identity(
                &kept.item.title, kept.item.season, kept.item.episode, Some(&kept.req.release),
                &p.item.title, p.item.season, p.item.episode, Some(&p.req.release))
        }) {
            Some((_, kept)) if score(kept) >= score(&p) => {
                // Keep healthier entry but adopt SxxEyy identity/title.
                if kept.item.season == 0 && p.item.season > 0 {
                    kept.item.season = p.item.season;
                    kept.item.episode = p.item.episode;
                    kept.item.is_series = true;
                    kept.item.title = p.item.title.clone();
                }
            }
            Some((k, kept)) => { *k = key; *kept = p; }
            None => by_dest.push((key, p)),
        }
    }
    let persisted: Vec<PersistedDownload> = by_dest.into_iter().map(|(_, p)| p).collect();
    let mut list = state.downloads.lock().await;
    if !list.is_empty() {
        return;
    }
    let mut ctrls = state.download_controls.lock().await;
    for p in persisted {
        ctrls.insert(
            p.item.id.clone(),
            DownloadControl::new(p.req, PathBuf::from(p.dest)),
        );
        list.push(p.item);
    }
}

#[derive(Clone, Serialize)]
pub struct LocalMediaFile {
    pub title: String,
    pub category: String,
    pub group: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified: u64,
}

#[cfg(not(target_os = "android"))]
static DESKTOP_SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

#[cfg(not(target_os = "android"))]
pub struct DesktopPlaybackState {
    pub session_id: u64,
    pub is_mpv: bool,
    pub state_file: Option<PathBuf>,
    pub provider: String,
    pub subject_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub stype: i64,
    pub release_year: String,
    pub season: usize,
    pub episode: usize,
    pub resume_seconds: u64,
    pub started_at: std::time::Instant,
    pub auto_next: bool,
    pub has_next: bool,
    pub running: bool,
    pub ended: bool,
    /// mpv JSON IPC endpoint for this session (None for VLC).
    pub ipc_endpoint: Option<String>,
    /// True when the bundled mpv shipped in the AppImage/exe is used.
    pub bundled_mpv: bool,
    pub next_requested: bool,
    pub last_position: u64,
    pub last_duration: u64,
}

pub struct AppState {
    pub service: Arc<PlayoraService>,
    pub downloads: Arc<Mutex<Vec<UiDownloadItem>>>,
    pub download_controls: Arc<Mutex<HashMap<String, DownloadControl>>>,
    pub proxy: Arc<Mutex<Option<LocalStreamProxy>>>,
    /// Active in-app stream (Spike A, librqbit) — at most one at a time.
    pub torrent_stream: Arc<Mutex<Option<torrent_stream::TorrentStreamSession>>>,
    #[cfg(not(target_os = "android"))]
    pub desktop_player: Arc<std::sync::Mutex<Option<DesktopPlaybackState>>>,
}

#[derive(Serialize)]
pub struct StreamsResponse {
    pub releases: Vec<Release>,
    pub subtitles: Vec<SubtitleOption>,
    /// Cache key of the provider actually serving these releases
    /// ("moviebox" | "fourkhdhub" | "dramachi" | "addons"). May differ from
    /// the requested provider after an automatic switch.
    pub served_by: String,
    /// Provider-scoped subject id on `served_by` — the id `play_media`
    /// must use (provider IDs are not interchangeable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_id: Option<String>,
    /// Provider the switch moved away from, when a switch happened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched_from: Option<String>,
    /// "preview_only" | "no_streams" | "preferred_unreachable", when switched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_reason: Option<String>,
    /// Other providers where a match was found during the switch.
    #[serde(default)]
    pub alternatives: Vec<SwitchCandidate>,
    /// Best match scored 0.70–0.89: never auto-played; the frontend asks
    /// once inline and plays only on confirmation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_candidate: Option<SwitchCandidate>,
    /// Set when no provider has a playable full-length copy (§6 states).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_provider: Option<NoProviderInfo>,
}

#[derive(Serialize)]
pub struct UiHistoryItem {
    pub provider: String,
    pub subject_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub stype: i64,
    pub release_year: String,
    pub season: usize,
    pub episode: usize,
    pub timestamp: u64,
    pub duration_seconds: Option<u64>,
    pub progress_seconds: u64,
    pub percent: f32,
    pub formatted_progress: String,
    pub completed: bool,
}

#[derive(Serialize)]
pub struct LiveChannelItem {
    pub id: String,
    pub name: String,
    pub group: String,
    pub logo: String,
    pub stream_url: String,
    pub playlist: String,
}

#[derive(Serialize)]
pub struct UiSettings {
    pub default_player: String,
    pub active_provider: String,
    pub download_dir: String,
    pub detected_players: Vec<String>,
    pub tv_playlists: Vec<String>,
    /// In-app update preference, persisted in config.json (see app_update).
    pub auto_update: bool,
    /// Epoch seconds of the last update check (0 = never).
    pub last_update_check: u64,
    /// Automatic provider switching (design Part 3 §5). Default ON.
    pub auto_switch: bool,
    /// Per-provider on/off for the WordPress index sources.
    pub provider_toggles: std::collections::HashMap<String, bool>,
}

#[derive(Deserialize)]
pub struct PlayRequest {
    pub player: String,
    pub provider: String,
    pub subject_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub media_type: String,
    pub year: Option<String>,
    pub season: usize,
    pub episode: usize,
    pub release: Option<Release>,
    pub direct_url: Option<String>,
    pub subtitle_url: Option<String>,
    pub resume_seconds: Option<u64>,
    #[serde(default)]
    pub next_season: Option<usize>,
    #[serde(default)]
    pub next_episode: Option<usize>,
    #[serde(default)]
    pub prev_season: Option<usize>,
    #[serde(default)]
    pub prev_episode: Option<usize>,
    #[serde(default)]
    pub auto_next: Option<bool>,
    #[serde(default)]
    pub caption_theme: Option<String>,
    #[serde(default)]
    pub brightness: Option<f32>,
    #[serde(default)]
    pub volume: Option<f32>,
    #[serde(default)]
    pub speed: Option<f32>,
    #[serde(default)]
    pub captions_enabled: Option<bool>,
    #[serde(default)]
    pub caption_size: Option<u32>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub aspect: Option<String>,
    #[serde(default)]
    pub all_releases: Option<Vec<Release>>,
    #[serde(default)]
    pub notice: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub provider: String,
    pub title: String,
    pub is_series: bool,
    pub season: usize,
    pub episode: usize,
    pub release: Release,
    /// Poster carried through to the download entry (frontend
    /// details cover). Old saved requests have none (serde default).
    #[serde(default)]
    pub cover_url: Option<String>,
    /// Provider subject id + context so retry can re-fetch FRESH
    /// stream URLs instead of reusing a stale signed link.
    #[serde(default)]
    pub subject_id: Option<String>,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub media_type: Option<String>,
    /// Next-best releases (smart-ranked by frontend) for source
    /// fallback when the chosen source/mirrors fail.
    #[serde(default)]
    pub fallbacks: Vec<Release>,
}

fn parse_provider(p: Option<&str>) -> ProviderKind {
    p.and_then(ProviderKind::parse)
        .unwrap_or(ProviderKind::MovieBox)
}

#[tauri::command]
async fn search_media(
    state: State<'_, AppState>,
    query: String,
    provider: Option<String>,
) -> Result<Vec<CatalogItem>, String> {
    let q = query.trim().to_string();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    // No provider (or "all") = the one unified search across every
    // enabled source. Home, Browse and Cmd+K all use it, so the same
    // query gives the same results everywhere.
    let unified = provider
        .as_deref()
        .map(|p| p.trim().is_empty() || p.trim().eq_ignore_ascii_case("all"))
        .unwrap_or(true);
    if unified {
        let cfg = config::load();
        let enabled = enabled_providers(&cfg);
        return state
            .service
            .search_all(&q, &enabled)
            .await
            .map_err(|e| e.user_message(ProviderKind::MovieBox));
    }
    // Source chip: same query cleaning/expansion, merging and
    // dead-title filter as All, isolated to this one provider.
    let kind = parse_provider(provider.as_deref());
    state
        .service
        .search_provider_query(kind, &q)
        .await
        .map_err(|e| e.user_message(kind))
}

/// Merged Browse feed: every enabled provider together, balanced
/// round-robin, duplicates merged into one card. `anime` selects each
/// provider's real anime source (Dramachi category filter, 4KHDHub
/// ANIME category, Cinemeta genre=Animation, MovieBox genre-verified
/// homepage subjects). Opening a card loads all sources as usual.
#[tauri::command]
async fn get_merged_browse_catalog(
    state: State<'_, AppState>,
    page: Option<usize>,
    anime: Option<bool>,
) -> Result<Vec<CatalogItem>, String> {
    let cfg = config::load();
    let enabled = enabled_providers(&cfg);
    state
        .service
        .merged_browse_catalog(&enabled, page.unwrap_or(1), anime.unwrap_or(false))
        .await
        .map_err(|e| e.user_message(ProviderKind::MovieBox))
}

#[tauri::command]
async fn get_media_details(
    state: State<'_, AppState>,
    provider: String,
    id: String,
) -> Result<MediaDetails, String> {
    let kind = parse_provider(Some(&provider));
    state
        .service
        .details_typed(kind, &id)
        .await
        .map_err(|e| e.user_message(kind))
}

/// Providers the user has enabled in config — reused as the auto-switch
/// inclusion list (design §5). A disabled provider is never tried
/// automatically. BDIX is never included: Bangladesh-only, unreachable
/// from India.
fn enabled_providers(cfg: &config::Config) -> Vec<ProviderKind> {
    let mut out = Vec::new();
    if cfg.moviebox_enabled {
        out.push(ProviderKind::MovieBox);
    }
    if cfg.fourkhdhub_enabled {
        out.push(ProviderKind::FourKHdHub);
    }
    if cfg.dramachi_enabled {
        out.push(ProviderKind::Dramachi);
    }
    if cfg.moviesdrive_enabled {
        out.push(ProviderKind::MoviesDrive);
    }
    if cfg.hdhub4u_enabled {
        out.push(ProviderKind::HdHub4u);
    }
    if cfg.bollyflix_enabled {
        out.push(ProviderKind::BollyFlix);
    }
    if cfg.uhdmovies_enabled {
        out.push(ProviderKind::UhdMovies);
    }
    if cfg.addons_enabled {
        out.push(ProviderKind::Addons);
    }
    out
}

fn parse_media_type(value: Option<&str>) -> Option<MediaType> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "series" | "tv" | "show" => Some(MediaType::Series),
        "anime" => Some(MediaType::Anime),
        "movie" | "film" => Some(MediaType::Movie),
        _ => None,
    }
}

#[tauri::command]
async fn get_source_health(
    state: State<'_, AppState>,
) -> Result<Vec<playora_core::router::SourceHealthSnapshot>, String> {
    Ok(state.service.source_health())
}

fn switch_reason_str(reason: SwitchReason) -> &'static str {
    match reason {
        SwitchReason::PreviewOnly => "preview_only",
        SwitchReason::NoStreams => "no_streams",
        SwitchReason::PreferredUnreachable => "preferred_unreachable",
    }
}

fn empty_streams_response(served_by: ProviderKind, served_id: String) -> StreamsResponse {
    StreamsResponse {
        releases: Vec::new(),
        subtitles: Vec::new(),
        served_by: served_by.cache_key().to_string(),
        served_id: Some(served_id),
        switched_from: None,
        switch_reason: None,
        alternatives: Vec::new(),
        pending_candidate: None,
        no_provider: None,
    }
}

/// Turn a `SwitchOutcome` into the frontend's `StreamsResponse`.
/// MovieBox external captions are fetched whenever the preferred
/// subject is MovieBox — including after a provider switch, so
/// subtitles survive the switch (signal-truth phase 1). Same
/// title/season/episode; a different-cut risk is handled by the
/// player's duration guard on swap, not by dropping captions.
async fn streams_response_from_outcome(
    state: &AppState,
    outcome: SwitchOutcome,
    preferred: ProviderKind,
    preferred_id: &str,
    sibling_ids: &[String],
    season: usize,
    episode: usize,
) -> StreamsResponse {
    match outcome {
        SwitchOutcome::Stayed { releases } => {
            let releases: Vec<Release> =
                releases.into_iter().filter(|r| !r.is_preview()).collect();
            let mut subtitles = Vec::new();
            if preferred == ProviderKind::MovieBox {
                let rid = releases
                    .iter()
                    .find_map(|r| r.resource_id.as_deref())
                    .unwrap_or("");
                if let Ok(caps) = state
                    .service
                    .get_ext_captions(preferred_id, rid, sibling_ids, season, episode)
                    .await
                {
                    subtitles = caps;
                }
            }
            StreamsResponse {
                releases,
                subtitles,
                served_by: preferred.cache_key().to_string(),
                served_id: Some(preferred_id.to_string()),
                switched_from: None,
                switch_reason: None,
                alternatives: Vec::new(),
                pending_candidate: None,
                no_provider: None,
            }
        }
        SwitchOutcome::Switched {
            candidate,
            reason,
            alternatives,
        } => {
            let mut subtitles = Vec::new();
            if preferred == ProviderKind::MovieBox {
                if let Ok(caps) = state
                    .service
                    .get_ext_captions(preferred_id, "", sibling_ids, season, episode)
                    .await
                {
                    subtitles = caps;
                }
            }
            StreamsResponse {
            releases: candidate
                .releases
                .into_iter()
                .filter(|r| !r.is_preview())
                .collect(),
            subtitles,
            served_by: candidate.provider.cache_key().to_string(),
            served_id: Some(candidate.details.id.value),
            switched_from: Some(preferred.cache_key().to_string()),
            switch_reason: Some(switch_reason_str(reason).to_string()),
            alternatives,
            pending_candidate: None,
            no_provider: None,
            }
        }
        SwitchOutcome::NeedsConfirmation {
            candidate,
            alternatives,
        } => {
            // Nothing playable yet — the frontend asks once inline.
            let mut resp = empty_streams_response(preferred, preferred_id.to_string());
            resp.pending_candidate = Some(candidate);
            resp.alternatives = alternatives;
            resp
        }
        SwitchOutcome::NotFound {
            info,
            preview_releases,
        } => {
            // Previews are never offered (user, 2026-12-28).
            let _ = preview_releases;
            let mut resp = empty_streams_response(preferred, preferred_id.to_string());
            resp.releases = Vec::new();
            resp.no_provider = Some(info);
            resp
        }
    }
}

#[tauri::command]
async fn get_episode_streams(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    provider: String,
    id: String,
    season: usize,
    episode: usize,
    sibling_ids: Vec<String>,
    title: Option<String>,
    alt_titles: Option<Vec<String>>,
    year: Option<String>,
    media_type: Option<String>,
    auto_switch: Option<bool>,
) -> Result<StreamsResponse, String> {
    let kind = parse_provider(Some(&provider));
    let cfg = config::load();
    let want_switch = auto_switch.unwrap_or(cfg.auto_switch);
    if want_switch {
        if let (Some(title), Some(media)) =
            (title.as_deref(), parse_media_type(media_type.as_deref()))
        {
            let year_num = year.as_deref().and_then(|y| parse_year(Some(y)));
            let pinned = cfg
                .provider_pins
                .get(pin_key(title, year_num, media).as_str())
                .copied();
            let enabled = enabled_providers(&cfg);
            // Live progress for the inline status line (§4): the trigger
            // event carries the §1 reason, then one event per provider
            // attempt ("Checking Dramachi…").
            let app_clone = app.clone();
            let progress: SwitchProgressCallback = std::sync::Arc::new(move |p| match p {
                SwitchProgress::Trigger { reason } => {
                    let _ = app_clone.emit(
                        "provider-switch-trigger",
                        serde_json::json!({
                            "reason": switch_reason_str(reason),
                            "from": kind.cache_key(),
                        }),
                    );
                }
                SwitchProgress::Trying(provider) => {
                    let _ = app_clone.emit("provider-switch-progress", provider.cache_key());
                }
            });
            let outcome = state
                .service
                .resolve_playable_source(
                    title,
                    alt_titles.as_deref().unwrap_or(&[]),
                    year_num,
                    media,
                    season,
                    episode,
                    kind,
                    &id,
                    &enabled,
                    pinned,
                    Some(progress),
                )
                .await;
            let mut resp = streams_response_from_outcome(
                &state,
                outcome,
                kind,
                &id,
                &sibling_ids,
                season,
                episode,
            )
            .await;
            if resp.subtitles.is_empty() && !resp.releases.is_empty() {
                let wyzie = state
                    .service
                    .fetch_wyzie_subtitles(title, year_num, media, season, episode, None)
                    .await;
                if !wyzie.is_empty() {
                    resp.subtitles = wyzie;
                }
            }
            return Ok(resp);
        }
    }

    // Auto-switch off (or no title context): today's behaviour exactly,
    // single provider, plus the serving-provider metadata.
    let releases = state
        .service
        .episode_streams_typed(kind, &id, season, episode)
        .await
        .map_err(|e| e.user_message(kind))?;

    let mut subtitles = Vec::new();
    if kind == ProviderKind::MovieBox {
        let rid = releases
            .iter()
            .find_map(|r| r.resource_id.as_deref())
            .unwrap_or("");
        if let Ok(caps) = state
            .service
            .get_ext_captions(&id, rid, &sibling_ids, season, episode)
            .await
        {
            subtitles = caps;
        }
    }

    if subtitles.is_empty() {
        if let Some(ref title_val) = title {
            let year_num = year.as_deref().and_then(|y| parse_year(Some(y)));
            let media = parse_media_type(media_type.as_deref()).unwrap_or(MediaType::Movie);
            let wyzie = state
                .service
                .fetch_wyzie_subtitles(title_val, year_num, media, season, episode, None)
                .await;
            if !wyzie.is_empty() {
                subtitles = wyzie
                    .into_iter()
                    .map(|w| playora_core::providers::models::SubtitleOption {
                        name: w.name,
                        url: w.url,
                    })
                    .collect();
            }
        }
    }

    Ok(StreamsResponse {
        releases,
        subtitles,
        served_by: kind.cache_key().to_string(),
        served_id: Some(id),
        switched_from: None,
        switch_reason: None,
        alternatives: Vec::new(),
        pending_candidate: None,
        no_provider: None,
    })
}

/// All matches for a title across the fallback providers, without
/// auto-playing anything — the drawer's "Also available on" section and the
/// manual "Try another provider" button (design §5, §8 step 2).
#[tauri::command]
async fn find_alternatives(
    state: State<'_, AppState>,
    title: String,
    alt_titles: Option<Vec<String>>,
    year: Option<String>,
    media_type: Option<String>,
    season: usize,
    episode: usize,
    only_providers: Option<Vec<String>>,
) -> Result<playora_core::providers::models::AlternativesResult, String> {
    let cfg = config::load();
    let media = parse_media_type(media_type.as_deref()).unwrap_or(MediaType::Movie);
    let year_num = year.as_deref().and_then(|y| parse_year(Some(y)));
    // Retry-only-unchecked (§2): intersect with enabled so a
    // retry never re-runs the whole walk or a disabled provider.
    let enabled: Vec<ProviderKind> = enabled_providers(&cfg)
        .into_iter()
        .filter(|p| match &only_providers {
            None => true,
            Some(only) => only.iter().any(|o| ProviderKind::parse(o) == Some(*p)),
        })
        .collect();
    Ok(state
        .service
        .find_alternatives(
            &title,
            alt_titles.as_deref().unwrap_or(&[]),
            year_num,
            media,
            season,
            episode,
            &enabled,
            only_providers.is_none(),
        )
        .await)
}

/// Per-title provider pin ("Always use X for this title", design §5).
/// Stored in config, keyed by normalised title + year + type.
#[tauri::command]
async fn set_provider_pin(
    title: String,
    year: Option<String>,
    media_type: Option<String>,
    provider: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let media = parse_media_type(media_type.as_deref()).unwrap_or(MediaType::Movie);
        let year_num = year.as_deref().and_then(|y| parse_year(Some(y)));
        let key = pin_key(&title, year_num, media);
        let kind = parse_provider(Some(&provider));
        config::update(|cfg| {
            cfg.provider_pins.insert(key, kind);
        });
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn clear_provider_pin(
    title: String,
    year: Option<String>,
    media_type: Option<String>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let media = parse_media_type(media_type.as_deref()).unwrap_or(MediaType::Movie);
        let year_num = year.as_deref().and_then(|y| parse_year(Some(y)));
        let key = pin_key(&title, year_num, media);
        config::update(|cfg| {
            cfg.provider_pins.remove(key.as_str());
        });
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn get_provider_pin(
    title: String,
    year: Option<String>,
    media_type: Option<String>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = config::load();
        let media = parse_media_type(media_type.as_deref()).unwrap_or(MediaType::Movie);
        let year_num = year.as_deref().and_then(|y| parse_year(Some(y)));
        cfg.provider_pins
            .get(pin_key(&title, year_num, media).as_str())
            .map(|k| k.cache_key().to_string())
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}
// --- Chunk 3: Stremio addon presets, magnet intents ---------
// There is no in-app addon installer beyond this: addons used to be
// hand-edited into addons_config.json. These commands are the installer.

#[derive(Clone, Serialize)]
pub struct UiAddon {
    pub manifest_url: String,
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub enabled: bool,
    pub provides_stream: bool,
    pub provides_catalog: bool,
    pub provides_meta: bool,
    pub is_core: bool,
}

fn ui_addon(addon: &InstalledAddon) -> UiAddon {
    UiAddon {
        manifest_url: addon.manifest_url.clone(),
        name: addon.name.clone(),
        version: addon.version.clone(),
        description: addon.description.clone(),
        enabled: addon.enabled,
        provides_stream: addon.provides_stream,
        provides_catalog: addon.provides_catalog,
        provides_meta: addon.provides_meta,
        is_core: addon.is_core(),
    }
}

fn ui_addons() -> Vec<UiAddon> {
    config::load_addons().iter().map(ui_addon).collect()
}

#[tauri::command]
async fn get_addons() -> Result<Vec<UiAddon>, String> {
    tauri::async_runtime::spawn_blocking(ui_addons)
        .await
        .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn install_addon_preset(
    state: State<'_, AppState>,
    preset: String,
) -> Result<Vec<UiAddon>, String> {
    let preset = addon_preset(&preset).ok_or_else(|| format!("Unknown addon preset: {preset}"))?;
    let manifest_url = AddonClient::normalize_manifest_url(preset.manifest_url);
    let mut addons = config::load_addons();
    // Idempotent: already installed is not an error and never duplicates
    // the entry.
    if addons.iter().any(|a| {
        AddonClient::normalize_manifest_url(&a.manifest_url) == manifest_url
    }) {
        return Ok(ui_addons());
    }
    let manifest = state
        .service
        .addon_client
        .fetch_manifest(&manifest_url)
        .await
        .map_err(|e| format!("Could not reach the {} manifest: {e}", preset.name))?;
    let installed = InstalledAddon::from_manifest(manifest_url, &manifest);
    addons.push(installed);
    config::save_addons(&addons);
    Ok(ui_addons())
}

#[tauri::command]
async fn remove_addon(manifest_url: String) -> Result<Vec<UiAddon>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let normalized = AddonClient::normalize_manifest_url(&manifest_url);
        let mut addons = config::load_addons();
        if addons
            .iter()
            .any(|a| AddonClient::normalize_manifest_url(&a.manifest_url) == normalized && a.is_core())
        {
            return Err("The built-in Cinemeta addon cannot be removed".to_string());
        }
        let before = addons.len();
        addons.retain(|a| AddonClient::normalize_manifest_url(&a.manifest_url) != normalized);
        if addons.len() == before {
            return Err("Addon is not installed".to_string());
        }
        config::save_addons(&addons);
        Ok(ui_addons())
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

#[tauri::command]
async fn open_magnet(app: tauri::AppHandle, magnet_uri: String) -> Result<String, String> {
    let magnet = magnet_uri.trim().to_string();
    if !magnet.starts_with("magnet:?xt=urn:btih:") {
        return Err("Not a magnet link".to_string());
    }
    #[cfg(target_os = "android")]
    {
        let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
        let payload = serde_json::json!({ "magnetUri": magnet });
        let res: serde_json::Value = handle
            .0
            .run_mobile_plugin("openMagnet", payload)
            .map_err(|e| format!("Failed to open magnet link: {e}"))?;
        match res.get("status").and_then(|v: &serde_json::Value| v.as_str()) {
            Some("launched") => Ok(res
                .get("message")
                .and_then(|v: &serde_json::Value| v.as_str())
                .unwrap_or("Opened in torrent app")
                .to_string()),
            Some("no_app") => Err(
                "No torrent app installed — install one to play this torrent"
                    .to_string(),
            ),
            _ => Err(res
                .get("message")
                .and_then(|v: &serde_json::Value| v.as_str())
                .unwrap_or("Could not open magnet link")
                .to_string()),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        // Desktop: hand the magnet to the OS handler (the user's torrent
        // client, if one is installed). open::that fails when nothing
        // handles the scheme — that is the graceful "no app" case.
        playora_core::net::open_external_url(&magnet).map_err(|_| {
            "No torrent app installed — install one to play this torrent"
                .to_string()
        })?;
        Ok("Opened magnet link in torrent app".to_string())
    }
}

// Bug 4: open an https link outside the app (e.g. the Play Store page for
// a torrent app). Android goes through the PlayerPlugin intent — the `open`
// crate would try xdg-open, which does not exist on Android.
#[tauri::command]
async fn open_external_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let url = url.trim().to_string();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http(s) links can be opened".to_string());
    }
    #[cfg(target_os = "android")]
    {
        let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
        let payload = serde_json::json!({ "url": url });
        handle
            .0
            .run_mobile_plugin::<()>("openUrl", payload)
            .map_err(|e| format!("Could not open link: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        playora_core::net::open_external_url(&url).map_err(|e| format!("Could not open link: {e}"))
    }
}

#[tauri::command]
async fn play_media(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    req: PlayRequest,
) -> Result<String, String> {
    let kind = parse_provider(Some(&req.provider));
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut max_height: Option<u64> = None;

    let stream_url = if let Some(direct) = req.direct_url {
        direct
    } else if let Some(release) = req.release {
        max_height = Some(release.resolution_u64()).filter(|&h| h > 0);
        if release.provider == ProviderKind::FourKHdHub {
            let client = state
                .service
                .fourk_client
                .as_ref()
                .ok_or_else(|| "4KHDHub unavailable".to_string())?;
            let resolved = client
                .resolve_release(&release, ResolutionIntent::Playback)
                .await
                .map_err(|e| e.user_message())?;
            headers = resolved.headers;
            resolved.url
        } else if release.provider.is_wp_index() {
            let resolved = state
                .service
                .wp_client(release.provider)
                .ok_or_else(|| "Source unavailable".to_string())?
                .resolve_release(&release, ResolutionIntent::Playback)
                .await
                .map_err(|e| e.to_string())?;
            headers = resolved.headers;
            resolved.url
        } else {
            // Mirror loop (signal-truth phase 1): merged alternate
            // mirrors are tried in order — first playable http(s)/
            // local mirror wins, magnets/empties skipped. A dead
            // first mirror no longer dooms the release at launch;
            // playback failure still falls back through the pool.
            let mirror = release
                .mirrors
                .iter()
                .find(|m| {
                    let u = m.resolver_url.trim();
                    u.starts_with("https://") || u.starts_with("http://") || u.starts_with('/')
                })
                .ok_or_else(|| "No playable mirror found for release".to_string())?;
            headers = mirror.headers.clone();
            mirror.resolver_url.clone()
        }
    } else {
        return Err("No stream URL or release provided".to_string());
    };

    // A magnet is not a playable URL: never feed one to ExoPlayer (Android)
    // or MPV/VLC (desktop). Torrent releases go through `open_magnet`.
    if stream_url.starts_with("magnet:") {
        return Err(
            "This is a torrent stream — open it in a torrent app instead of the built-in player"
                .to_string(),
        );
    }

    #[cfg(target_os = "android")]
    {
        let _ = max_height;
        let display_title = if req.season > 0 && req.episode > 0 {
            format!("{} · S{:02}E{:02}", req.title, req.season, req.episode)
        } else {
            req.title.clone()
        };
        let is_local = stream_url.starts_with('/');
        let (launch_url, launch_sub) = if !is_local && !headers.is_empty() {
            let proxy = {
                let mut guard = state.proxy.lock().await;
                if guard.is_none() {
                    *guard = Some(LocalStreamProxy::start().await?);
                }
                guard.clone().ok_or("Stream proxy unavailable")?
            };
            let (proxied_url, proxied_sub) = proxy
                .register(StreamEntry {
                    url: stream_url.clone(),
                    headers: headers.clone(),
                    subtitle_url: req.subtitle_url.clone(),
                })
                .await;
            (proxied_url, proxied_sub.or(req.subtitle_url.clone()))
        } else {
            (stream_url.clone(), req.subtitle_url.clone())
        };
        let mut flat_headers: Vec<String> = Vec::with_capacity(headers.len() * 2);
        for (k, v) in &headers {
            flat_headers.push(k.clone());
            flat_headers.push(v.clone());
        }
        let mut quality_opts: Vec<serde_json::Value> = Vec::new();
        let mut seen_labels: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        // WP/4KHDHub quality rungs (signal-truth phase 1): these
        // were skipped entirely, so most direct Hindi copies had
        // no in-player quality menu. Direct-file mirrors enter
        // as-is; resolver-page mirrors are resolved here, capped
        // (max 3 missing labels, parallel, 2.5s each) so launch
        // never waits on a dead host — failures just omit the rung.
        let mut resolved_rungs: std::collections::HashMap<String, (String, Vec<(String, String)>)> =
            std::collections::HashMap::new();
        if let Some(all_rels) = req.all_releases.as_ref() {
            let label_of = |rel: &Release| -> String {
                rel.quality
                    .clone()
                    .filter(|q| !q.trim().is_empty())
                    .unwrap_or_else(|| {
                        let h = rel.resolution_u64();
                        if h > 0 { format!("{h}p") } else { "Auto".to_string() }
                    })
            };
            let direct_labels: std::collections::HashSet<String> = all_rels
                .iter()
                .filter(|r| {
                    !r.is_torrent()
                        && r.mirrors.iter().any(|m| {
                            m.direct_file
                                && (m.resolver_url.starts_with("https://")
                                    || m.resolver_url.starts_with("http://"))
                        })
                })
                .map(|r| label_of(r))
                .collect();
            let mut to_resolve: Vec<Release> = Vec::new();
            let mut queued: std::collections::HashSet<String> = std::collections::HashSet::new();
            for rel in all_rels {
                if !(rel.provider == ProviderKind::FourKHdHub || rel.provider.is_wp_index())
                    || rel.is_torrent()
                    || rel.is_preview()
                {
                    continue;
                }
                let label = label_of(rel);
                if direct_labels.contains(&label) || !queued.insert(label) {
                    continue;
                }
                to_resolve.push(rel.clone());
                if to_resolve.len() >= 3 {
                    break;
                }
            }
            let futs = to_resolve.into_iter().map(|rel| {
                let label = label_of(&rel);
                let fourk = state.service.fourk_client.clone();
                let wp = state.service.wp_client(rel.provider).cloned();
                async move {
                    let resolved = tokio::time::timeout(
                        std::time::Duration::from_millis(2500),
                        async {
                            if rel.provider == ProviderKind::FourKHdHub {
                                match fourk {
                                    Some(c) => c
                                        .resolve_release(&rel, ResolutionIntent::Playback)
                                        .await
                                        .ok(),
                                    None => None,
                                }
                            } else {
                                match wp {
                                    Some(c) => c
                                        .resolve_release(&rel, ResolutionIntent::Playback)
                                        .await
                                        .ok(),
                                    None => None,
                                }
                            }
                        },
                    )
                    .await
                    .ok()
                    .flatten();
                    resolved.map(|r| (label, r.url, r.headers))
                }
            });
            for item in futures::future::join_all(futs).await.into_iter().flatten() {
                resolved_rungs.insert(item.0, (item.1, item.2));
            }
        }
        if let Some(all_rels) = req.all_releases.as_ref() {
            for rel in all_rels {
                // Magnets must never reach ExoPlayer — not as the played
                // stream and not as a quality option either.
                if rel.is_torrent() {
                    continue;
                }
                let needs_resolve =
                    rel.provider == ProviderKind::FourKHdHub || rel.provider.is_wp_index();
                let direct_mirror = rel.mirrors.iter().find(|m| {
                    let u = m.resolver_url.trim();
                    (u.starts_with("https://") || u.starts_with("http://") || u.starts_with('/'))
                        && (!needs_resolve || m.direct_file)
                });
                let (r_url, r_headers_owned): (String, Vec<(String, String)>) =
                    match direct_mirror {
                        Some(mirror) => (mirror.resolver_url.clone(), mirror.headers.clone()),
                        None => {
                            let label = rel
                                .quality
                                .clone()
                                .filter(|q| !q.trim().is_empty())
                                .unwrap_or_else(|| {
                                    let h = rel.resolution_u64();
                                    if h > 0 {
                                        format!("{h}p")
                                    } else {
                                        "Auto".to_string()
                                    }
                                });
                            match resolved_rungs.get(&label) {
                                Some((url, hdrs)) => (url.clone(), hdrs.clone()),
                                None => continue,
                            }
                        }
                    };
                let base_label = rel
                    .quality
                    .clone()
                    .filter(|q| !q.trim().is_empty())
                    .unwrap_or_else(|| {
                        let h = rel.resolution_u64();
                        if h > 0 {
                            format!("{h}p")
                        } else {
                            "Auto".to_string()
                        }
                    });
                // A preview MPD and a full stream share the same base quality
                // (e.g. "1080p"); Release::is_preview() is the single
                // definition that tells them apart, so carry it in the label
                // and as an explicit flag.
                let is_preview = rel.is_preview();
                let label = if is_preview {
                    format!("{base_label} (Preview)")
                } else {
                    base_label
                };
                if !seen_labels.insert(label.clone()) {
                    continue;
                }
                let r_headers = &r_headers_owned;
                let r_local = r_url.starts_with('/');
                let r_proxy_url = if !r_local && !r_headers.is_empty() {
                    let proxy = {
                        let mut guard = state.proxy.lock().await;
                        if guard.is_none() {
                            *guard = Some(LocalStreamProxy::start().await?);
                        }
                        guard.clone().ok_or("Stream proxy unavailable")?
                    };
                    let (p_url, _) = proxy
                        .register(StreamEntry {
                            url: r_url.clone(),
                            headers: r_headers.clone(),
                            subtitle_url: req.subtitle_url.clone(),
                        })
                        .await;
                    p_url
                } else {
                    r_url.clone()
                };
                let mut r_flat: Vec<String> = Vec::with_capacity(r_headers.len() * 2);
                for (k, v) in r_headers {
                    r_flat.push(k.clone());
                    r_flat.push(v.clone());
                }
                quality_opts.push(serde_json::json!({
                    "label": label,
                    "url": r_url,
                    "proxyUrl": r_proxy_url,
                    "headers": r_flat,
                    "isLocal": r_local,
                    "isPreview": is_preview,
                }));
            }
        }
        let quality_options_json = if quality_opts.is_empty() {
            None
        } else {
            serde_json::to_string(&quality_opts).ok()
        };
        let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
        let payload = serde_json::json!({
            "url": launch_url,
            "directUrl": stream_url,
            "title": display_title,
            "player": req.player,
            "subtitleUrl": launch_sub,
            "directSubtitleUrl": req.subtitle_url,
            "headers": flat_headers,
            "isLocal": is_local,
            "resumeSeconds": req.resume_seconds,
            "nextSeason": req.next_season,
            "nextEpisode": req.next_episode,
            "prevSeason": req.prev_season,
            "prevEpisode": req.prev_episode,
            "autoNext": req.auto_next,
            "captionTheme": req.caption_theme,
            "captionsEnabled": req.captions_enabled,
            "captionSize": req.caption_size,
            "brightness": req.brightness,
            "volume": req.volume,
            "speed": req.speed,
            "quality": req.quality,
            "aspect": req.aspect,
            "qualityOptions": quality_options_json,
            "notice": req.notice,
        });
        let resp: serde_json::Value = handle
            .0
            .run_mobile_plugin("launchPlayer", payload)
            .map_err(|e| format!("Failed to launch Android player: {e}"))?;
        let launch_msg = resp
            .get("message")
            .and_then(|v: &serde_json::Value| v.as_str())
            .unwrap_or("Opened in Android player")
            .to_string();

        if !req.subject_id.is_empty() && req.provider != "live" {
            let mut hist = HistoryManager::new();
            let stype = if req.media_type.eq_ignore_ascii_case("series") {
                2
            } else {
                1
            };
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let initial_pos = req.resume_seconds.unwrap_or(0);
            let entry = WatchHistoryItem {
                provider: kind.cache_key().to_string(),
                subject_id: req.subject_id,
                title: req.title,
                cover_url: req.cover_url,
                stype,
                release_year: req.year.unwrap_or_default(),
                season: req.season,
                episode: req.episode,
                timestamp: now,
                duration_seconds: None,
                progress_seconds: initial_pos,
                completed: false,
                stream_filename: None,
            };
            hist.record_start(&entry, initial_pos);
            hist.save();
        }
        return Ok(launch_msg);
    }

    #[cfg(not(target_os = "android"))]
    {
        // Point FFmpeg/FFprobe env vars at the bundled copies early so both
        // the built-in HTML5 fallback and external players find them.
        if let Some((ffmpeg, ffprobe)) =
            mpv_ipc::bundled_ffmpeg_paths(app.path().resource_dir().ok())
        {
            unsafe {
                std::env::set_var("MOVIEBOX_FFMPEG_PATH", &ffmpeg);
                std::env::set_var("MOVIEBOX_FFPROBE_PATH", &ffprobe);
            }
        }

        // Desktop built-in player: libmpv GLArea (with HTML5 fallback).
        // stream is registered with the local proxy (which also serves
        // the ffmpeg remux/probe/subtitle endpoints) and the frontend
        // opens the in-window player via the builtin-play event.
        // Torrents arrive here as a local http://127.0.0.1 URL from
        // the torrent engine (startInAppTorrent already waited out
        // the 15 s countdown / background buffering) — the proxy
        // forwards Range requests to that server exactly like mpv
        // reads it, so torrent playback works inside the window.
        if req.player.eq_ignore_ascii_case("builtin") {
            let proxy = {
                let mut guard = state.proxy.lock().await;
                if guard.is_none() {
                    *guard = Some(LocalStreamProxy::start().await?);
                }
                guard.clone().ok_or("Stream proxy unavailable")?
            };

            let display_title = if req.season > 0 && req.episode > 0 {
                format!("{} · S{:02}E{:02}", req.title, req.season, req.episode)
            } else {
                req.title.clone()
            };
            let is_local = stream_proxy::is_local_path(&stream_url);
            let is_live = req.provider == "live";
            let (proxied_url, proxied_sub) = proxy
                .register(StreamEntry {
                    url: stream_url.clone(),
                    headers: headers.clone(),
                    subtitle_url: req.subtitle_url.clone(),
                })
                .await;
            let token = stream_proxy::token_from_proxy_url(&proxied_url);
            let remux_url = token.as_deref().map(|t| proxy.remux_url(t));
            let probe_url = token.as_deref().map(|t| proxy.probe_url(t));
            let sub_track_base = token.as_deref().map(|t| proxy.sub_track_base_url(t));

            let infer_kind = |u: &str| -> String {
                let clean = u.split(['?', '#']).next().unwrap_or(u).to_ascii_lowercase();
                if clean.ends_with(".m3u8") {
                    "hls".to_string()
                } else if clean.ends_with(".mpd") {
                    "dash".to_string()
                } else if clean.ends_with(".mkv")
                    || clean.ends_with(".avi")
                    || clean.ends_with(".wmv")
                    || clean.ends_with(".flv")
                    || clean.ends_with(".ts")
                    || clean.ends_with(".mov")
                {
                    "remux".to_string()
                } else {
                    "video".to_string()
                }
            };

            let mut quality_opts: Vec<serde_json::Value> = Vec::new();
            let mut seen_labels: std::collections::HashSet<String> =
            std::collections::HashSet::new();
            if let Some(all_rels) = req.all_releases.as_ref() {
                for rel in all_rels {
                    if rel.provider == ProviderKind::FourKHdHub || rel.provider.is_wp_index() || rel.is_torrent() {
                        continue;
                    }
                    let Some(mirror) = rel.mirrors.first() else {
                        continue;
                    };
                    let r_url = mirror.resolver_url.clone();
                    let base_label = rel
                        .quality
                        .clone()
                        .filter(|q| !q.trim().is_empty())
                        .unwrap_or_else(|| {
                            let h = rel.resolution_u64();
                            if h > 0 {
                                format!("{h}p")
                            } else {
                                "Auto".to_string()
                            }
                        });
                    let is_preview = rel.is_preview();
                    let label = if is_preview {
                        format!("{base_label} (Preview)")
                    } else {
                        base_label
                    };
                    if !seen_labels.insert(label.clone()) {
                        continue;
                    }
                    let (r_proxy_url, _) = proxy
                        .register(StreamEntry {
                            url: r_url.clone(),
                            headers: mirror.headers.clone(),
                            subtitle_url: req.subtitle_url.clone(),
                        })
                        .await;
                    let r_tok = stream_proxy::token_from_proxy_url(&r_proxy_url);
                    quality_opts.push(serde_json::json!({
                        "label": label,
                        "streamUrl": r_proxy_url,
                        "remuxUrl": r_tok.as_deref().map(|t| proxy.remux_url(t)),
                        "probeUrl": r_tok.as_deref().map(|t| proxy.probe_url(t)),
                        "subTrackBase": r_tok.as_deref().map(|t| proxy.sub_track_base_url(t)),
                        "streamKind": infer_kind(&r_url),
                        "isPreview": is_preview,
                    }));
                }
            }

            let cfg = config::load();
            let session_id = DESKTOP_SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
            let initial_pos = req.resume_seconds.unwrap_or(0);
            if !req.subject_id.is_empty() && !is_live {
                let mut hist = HistoryManager::new();
                let stype = if req.media_type.eq_ignore_ascii_case("series") {
                    2
                } else {
                    1
                };
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let entry = WatchHistoryItem {
                    provider: kind.cache_key().to_string(),
                    subject_id: req.subject_id.clone(),
                    title: req.title.clone(),
                    cover_url: req.cover_url.clone(),
                    stype,
                    release_year: req.year.clone().unwrap_or_default(),
                    season: req.season,
                    episode: req.episode,
                    timestamp: now,
                    duration_seconds: None,
                    progress_seconds: initial_pos,
                    completed: false,
                    stream_filename: None,
                };
                hist.record_start(&entry, initial_pos);
                hist.save();
            }

            #[cfg(all(target_os = "linux", not(target_os = "android")))]
            let backend = if mpv_embed::is_available() {
                let subs = proxied_sub
                    .as_ref()
                    .map(|u| {
                        vec![mpv_embed::MpvEmbedSubtitle {
                            url: u.clone(),
                            label: Some("Subtitles".to_string()),
                            lang: None,
                        }]
                    });
                let embed_req = mpv_embed::MpvEmbedPlayRequest {
                    url: proxied_url.clone(),
                    title: Some(display_title.clone()),
                    start_position: if initial_pos > 1 {
                        Some(initial_pos as f64)
                    } else {
                        None
                    },
                    subtitles: subs,
                    volume: None,
                    speed: None,
                };
                match mpv_embed::play(&app, embed_req) {
                    Ok(()) => "libmpv",
                    Err(e) => {
                        eprintln!("[mpv_embed] falling back to html5 builtin player: {e}");
                        "html5"
                    }
                }
            } else {
                "html5"
            };
            #[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
            let backend = "html5";

            let payload = serde_json::json!({
                "session_id": session_id,
                "backend": backend,
                "provider": kind.cache_key(),
                "subject_id": req.subject_id,
                "title": req.title,
                "display_title": display_title,
                "cover_url": req.cover_url,
                "media_type": req.media_type,
                "year": req.year,
                "season": req.season,
                "episode": req.episode,
                "stream_url": proxied_url,
                "remux_url": remux_url,
                "probe_url": probe_url,
                "sub_track_base": sub_track_base,
                "subtitle_url": proxied_sub,
                "stream_kind": infer_kind(&stream_url),
                "is_local": is_local,
                "is_live": is_live,
                "resume_seconds": initial_pos,
                "next_season": req.next_season,
                "next_episode": req.next_episode,
                "prev_season": req.prev_season,
                "prev_episode": req.prev_episode,
                "auto_next": req.auto_next.unwrap_or(cfg.auto_next),
                "quality_options": quality_opts,
            });
            app.emit("playora://builtin-play", payload)
                .map_err(|e| format!("Failed to launch built-in player: {e}"))?;
            return Ok("Opened in Built-in Player".to_string());
        }

        let subtitle_path = if let Some(sub_url) = req.subtitle_url.as_deref() {
            if !sub_url.is_empty() {
                state
                    .service
                    .download_subtitle_file(sub_url, &headers, Some(&req.title))
                    .await
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned())
            } else {
                None
            }
        } else {
            None
        };

        // Phase 1 embedded desktop player: prefer the mpv binary
        // bundled inside the AppImage/exe (staged into Tauri resources
        // by desktop-release.yml); fall back to system mpv/vlc when it
        // is absent. Pointing MOVIEBOX_MPV_PATH at it makes the core
        // player detection/command code use it everywhere.
        let bundled_mpv = mpv_ipc::bundled_mpv_path(app.path().resource_dir().ok());
        if let Some(ref bundled) = bundled_mpv {
            unsafe {
                std::env::set_var("MOVIEBOX_MPV_PATH", bundled);
            }
            player::clear_cached_player_executables();
        }
        let using_bundled_mpv = bundled_mpv.is_some();

        // Desktop supports MPV and VLC natively. Pick the requested one (if installed),
        // route DASH (.mpd) streams to MPV, or fall back when unparseable.
        let mut detected = player::detect();
        if detected.is_empty() {
            player::clear_cached_player_executables();
            detected = player::detect();
        }
        let requested_kind = match PlayerKind::parse(&req.player) {
            Some(kind @ (PlayerKind::Mpv | PlayerKind::Vlc | PlayerKind::Iina)) => kind,
            _ => detected
                .iter()
                .copied()
                .find(|k| *k == PlayerKind::Mpv || *k == PlayerKind::Vlc)
                .ok_or_else(|| "No supported media player (mpv or vlc) detected".to_string())?,
        };
        let mut routed_dash = false;
        let player_kind = if requested_kind == PlayerKind::Vlc && player::is_dash_url(&stream_url) {
            if detected.contains(&PlayerKind::Mpv) {
                routed_dash = true;
                PlayerKind::Mpv
            } else {
                return Err(
                    "DASH (.mpd) streams require MPV; VLC cannot play MPEG-DASH".to_string()
                );
            }
        } else if !detected.contains(&requested_kind) {
            player::clear_cached_player_executables();
            detected = player::detect();
            if !detected.contains(&requested_kind) {
                let avail = if detected.is_empty() {
                    "none".to_string()
                } else {
                    detected
                        .iter()
                        .filter(|k| {
                            matches!(k, PlayerKind::Mpv | PlayerKind::Vlc | PlayerKind::Iina)
                        })
                        .map(|k| k.label())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                return Err(format!(
                    "{} is not installed (detected: {avail})",
                    requested_kind.label()
                ));
            }
            requested_kind
        } else {
            requested_kind
        };

        // VLC CLI cannot forward arbitrary custom HTTP headers cleanly across
        // platforms; route non-local header-protected streams through LocalStreamProxy.
        let (launch_url, launch_headers) = if player_kind == PlayerKind::Vlc
            && !headers.is_empty()
            && !stream_url.starts_with('/')
        {
            let proxy = {
                let mut guard = state.proxy.lock().await;
                if guard.is_none() {
                    *guard = Some(LocalStreamProxy::start().await?);
                }
                guard.clone().ok_or("Stream proxy unavailable")?
            };
            let (proxied_url, _) = proxy
                .register(StreamEntry {
                    url: stream_url.clone(),
                    headers: headers.clone(),
                    subtitle_url: req.subtitle_url.clone(),
                })
                .await;
            (proxied_url, Vec::new())
        } else {
            (stream_url.clone(), headers.clone())
        };

        let tracker_args = if !req.subject_id.is_empty() && req.provider != "live" {
            Some((
                kind.cache_key(),
                req.subject_id.as_str(),
                req.season,
                req.episode,
            ))
        } else {
            None
        };
        let state_file = if player_kind == PlayerKind::Mpv {
            tracker_args.and_then(|(p, id, se, ep)| player::tracker::state_file_path(p, id, se, ep))
        } else {
            None
        };

        let cfg = config::load();
        let display_title = if req.season > 0 && req.episode > 0 {
            format!("{} · S{:02}E{:02}", req.title, req.season, req.episode)
        } else {
            req.title.clone()
        };
        let vol = req.volume.unwrap_or(cfg.player_volume).clamp(0.0, 1.5);
        let speed = req.speed.unwrap_or(cfg.playback_speed).clamp(0.25, 4.0);
        let captions_on = req.captions_enabled.unwrap_or(cfg.captions_enabled);

        let session_id = DESKTOP_SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
        let ipc_endpoint = if player_kind == PlayerKind::Mpv {
            Some(mpv_ipc::ipc_endpoint(session_id))
        } else {
            None
        };
        // mpv options MUST come before the media URL (after it, mpv
        // treats them as playlist entries and IPC never starts —
        // verified against mpv 0.37), so they go through
        // command_with_extra_args instead of cmd.arg after the fact.
        let mut extra_mpv_args: Vec<String> = Vec::new();
        if player_kind == PlayerKind::Mpv {
            if let Some(ref endpoint) = ipc_endpoint {
                // JSON IPC: our UI drives audio/captions/volume/seek
                // and reads real track-list + position from mpv.
                extra_mpv_args.push(format!("--input-ipc-server={endpoint}"));
            }
            // Hindi first, like the Android player; mpv falls back to
            // the file default when no Hindi track exists.
            extra_mpv_args.push("--alang=hin,hi,eng,en".to_string());
            // In-window playback (Linux/X11): the frontend prepared an
            // X11 child window over the video viewport — mpv draws into
            // it instead of opening its own window. --osc=no also tells
            // the core player code to skip its default --osc=yes, so
            // mpv's own controls never draw over the video; our HTML
            // panel is the controls. No embed prepared (Wayland, or
            // prepare failed) means a separate mpv window, as before.
            #[cfg(all(target_os = "linux", not(target_os = "android")))]
            if let Some(child) = xembed::active_child() {
                extra_mpv_args.push(format!("--wid={child}"));
                extra_mpv_args.push("--osc=no".to_string());
            }
            extra_mpv_args.push(format!("--force-media-title={display_title}"));
            let vol_pct = (vol * 100.0).round() as i32;
            extra_mpv_args.push(format!("--volume={vol_pct}"));
            if (speed - 1.0).abs() > 0.01 {
                extra_mpv_args.push(format!("--speed={speed:.2}"));
            }
            if !captions_on {
                extra_mpv_args.push("--sub-visibility=no".to_string());
            }
        }
        let mut cmd = player::command_with_extra_args(
            player_kind,
            &launch_url,
            subtitle_path.as_deref(),
            &launch_headers,
            None,
            req.resume_seconds,
            tracker_args,
            max_height,
            &extra_mpv_args,
        );
        if player_kind == PlayerKind::Vlc {
            cmd.arg(format!("--meta-title={display_title}"));
            cmd.arg(format!("--gain={vol:.2}"));
            if (speed - 1.0).abs() > 0.01 {
                cmd.arg(format!("--rate={speed:.2}"));
            }
            if !captions_on {
                cmd.arg("--no-spu");
            }
        }

        player::configure_detached_process(&mut cmd);
        if using_bundled_mpv && player_kind == PlayerKind::Mpv {
            // Bundled mpv lives inside the AppDir/install dir: it NEEDS
            // its own library path (opposite of the system player).
            // Prepend <mpv_dir>/lib so bundled FFmpeg/libass win, while
            // host GL/X11/Wayland/audio libs still resolve from the
            // system (they are deliberately not bundled).
            if let Some(ref bundled) = bundled_mpv {
                if let Some(dir) = bundled.parent() {
                    let lib_dir = dir.join("lib");
                    if lib_dir.is_dir() {
                        let existing = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
                        let value = if existing.is_empty() {
                            lib_dir.to_string_lossy().into_owned()
                        } else {
                            format!("{}:{existing}", lib_dir.to_string_lossy())
                        };
                        cmd.env("LD_LIBRARY_PATH", value);
                    }
                    cmd.env("MOVIEBOX_BUNDLED_MPV_DIR", dir);
                }
            }
            cmd.env_remove("LD_PRELOAD");
        } else {
            // System player: AppImage library paths break it, strip them.
            for var in [
                "LD_LIBRARY_PATH",
                "LD_PRELOAD",
                "APPIMAGE",
                "APPDIR",
                "OWD",
                "GST_PLUGIN_PATH",
                "GST_PLUGIN_SYSTEM_PATH",
                "QT_PLUGIN_PATH",
            ] {
                cmd.env_remove(var);
            }
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to launch {}: {e}", player_kind.label()))?;

        // Persist playback start to watch history
        let stype = if req.media_type.eq_ignore_ascii_case("series") {
            2
        } else {
            1
        };
        let release_year = req.year.unwrap_or_default();
        let initial_pos = req.resume_seconds.unwrap_or(0);
        if !req.subject_id.is_empty() && req.provider != "live" {
            let mut hist = HistoryManager::new();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let entry = WatchHistoryItem {
                provider: kind.cache_key().to_string(),
                subject_id: req.subject_id.clone(),
                title: req.title.clone(),
                cover_url: req.cover_url.clone(),
                stype,
                release_year: release_year.clone(),
                season: req.season,
                episode: req.episode,
                timestamp: now,
                duration_seconds: None,
                progress_seconds: initial_pos,
                completed: false,
                stream_filename: None,
            };
            hist.record_start(&entry, initial_pos);
            hist.save();
        }

        let auto_next = req.auto_next.unwrap_or(cfg.auto_next);
        let has_next = req.next_season.is_some() && req.next_episode.is_some();
        let is_mpv = player_kind == PlayerKind::Mpv;
        let state_file_wait = state_file.clone();
        let provider_key = kind.cache_key().to_string();
        let subject_id_wait = req.subject_id.clone();
        let title_wait = req.title.clone();
        let cover_wait = req.cover_url.clone();
        let year_wait = release_year;
        let season_wait = req.season;
        let episode_wait = req.episode;
        let started_at = std::time::Instant::now();

        if let Ok(mut guard) = state.desktop_player.lock() {
            *guard = Some(DesktopPlaybackState {
                session_id,
                is_mpv,
                state_file,
                provider: provider_key.clone(),
                subject_id: subject_id_wait.clone(),
                title: title_wait.clone(),
                cover_url: cover_wait.clone(),
                stype,
                release_year: year_wait.clone(),
                season: season_wait,
                episode: episode_wait,
                resume_seconds: initial_pos,
                started_at,
                auto_next,
                has_next,
                running: true,
                ended: false,
                ipc_endpoint: ipc_endpoint.clone(),
                bundled_mpv: using_bundled_mpv && player_kind == PlayerKind::Mpv,
                next_requested: false,
                last_position: initial_pos,
                last_duration: 0,
            });
        }

        let desktop_player_arc = Arc::clone(&state.desktop_player);
        std::thread::spawn(move || {
            let status = child.wait();
            let elapsed = started_at.elapsed().as_secs();
            let mut mpv_completed = false;
            let mut final_pos = initial_pos;
            let mut final_dur: u64 = 0;

            if is_mpv {
                if let Some(ref sf) = state_file_wait {
                    if let Ok(raw) = std::fs::read_to_string(sf) {
                        if let Ok(st) = serde_json::from_str::<
                            playora_core::history::PendingPlaybackState,
                        >(&raw)
                        {
                            mpv_completed = st.completed;
                            final_pos = st.progress_seconds;
                            final_dur = st.duration_seconds.unwrap_or(0);
                        }
                    }
                }
                let mut hist = HistoryManager::new();
                hist.reconcile_pending_playback_states();
            } else if status.as_ref().is_ok_and(|s| s.success())
                && elapsed >= 15
                && !subject_id_wait.is_empty()
                && provider_key != "live"
            {
                final_pos = initial_pos.saturating_add(elapsed);
                let mut hist = HistoryManager::new();
                if let Some(existing) = hist
                    .get_item(
                        &provider_key,
                        &subject_id_wait,
                        season_wait,
                        episode_wait,
                        Some(&title_wait),
                    )
                    .cloned()
                {
                    let completed = existing
                        .duration_seconds
                        .is_some_and(|d| d > 0 && final_pos as f64 >= d as f64 * 0.9);
                    hist.update_progress(existing, final_pos, None, completed);
                    hist.save();
                } else {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let entry = WatchHistoryItem {
                        provider: provider_key,
                        subject_id: subject_id_wait,
                        title: title_wait,
                        cover_url: cover_wait,
                        stype,
                        release_year: year_wait,
                        season: season_wait,
                        episode: episode_wait,
                        timestamp: now,
                        duration_seconds: None,
                        progress_seconds: final_pos,
                        completed: false,
                        stream_filename: None,
                    };
                    hist.record_start(&entry, final_pos);
                    hist.save();
                }
            }

            if let Ok(mut guard) = desktop_player_arc.lock() {
                if let Some(sess) = guard.as_mut() {
                    if sess.session_id == session_id {
                        sess.running = false;
                        sess.ended = true;
                        sess.last_position = final_pos;
                        if final_dur > 0 {
                            sess.last_duration = final_dur;
                        }
                        if mpv_completed && sess.auto_next && sess.has_next {
                            sess.next_requested = true;
                        }
                    }
                }
            }
        });

        if routed_dash {
            Ok(format!("Launched MPV (DASH stream) for {}", req.title))
        } else {
            Ok(format!(
                "Launched {} for {}",
                player_kind.label(),
                req.title
            ))
        }
    }
}

/// Android background downloads: drive the foreground service +
/// notification from Rust (the worker's owner), so it works while the
/// WebView is backgrounded. No-op off Android. Never fails the download.
/// `state` is one of "downloading" | "paused" | "failed": the
/// notification shows exactly one action button matching it (Pause /
/// Resume / Retry — see DownloadService.kt). `download_id` is the
/// entry the button acts on.
fn set_download_service(
    app: &tauri::AppHandle,
    active: bool,
    download_id: &str,
    state: &str,
    title: &str,
    percent: i64,
) {
    #[cfg(target_os = "android")]
    {
        let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
        let res: Result<serde_json::Value, _> = handle.0.run_mobile_plugin(
            "setDownloadService",
            serde_json::json!({ "active": active, "downloadId": download_id, "state": state, "title": title, "percent": percent }),
        );
        let _ = res;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, active, download_id, state, title, percent);
    }
}

fn notify_download_done(app: &tauri::AppHandle, title: &str, success: bool) {
    // Failures post no separate notice: the main download notification
    // stays up with a Retry button for the failed entry (see
    // refresh_download_service), so a second "Download stopped" notice
    // would only duplicate it.
    if !success {
        return;
    }
    #[cfg(target_os = "android")]
    {
        let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
        let res: Result<serde_json::Value, _> = handle.0.run_mobile_plugin(
            "notifyDownloadDone",
            serde_json::json!({ "title": title, "success": success }),
        );
        let _ = res;
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, title, success);
    }
}

/// Recompute the foreground-service state from the download list: keep
/// it running (with the first active title) while anything downloads,
/// stop it when nothing does. The notification follows ONE download —
/// the first Downloading, else the first Paused, else the first Failed
/// — and its single action button always matches that download's
/// state, so a paused download keeps a Resume button and a failed one
/// keeps a Retry button instead of the service going quiet.
async fn refresh_download_service(
    app: &tauri::AppHandle,
    downloads_ref: &Arc<Mutex<Vec<UiDownloadItem>>>,
) {
    let primary = {
        let list = downloads_ref.lock().await;
        let pick = |pred: &dyn Fn(&UiDownloadItem) -> bool| {
            list.iter().find(|d| pred(d)).map(|d| {
                (
                    d.id.clone(),
                    d.title.clone(),
                    d.percent.round() as i64,
                )
            })
        };
        pick(&|d: &UiDownloadItem| matches!(d.status.as_str(), "Downloading" | "Preparing" | "Waiting"))
            .map(|(id, title, percent)| ("downloading", id, title, percent))
            .or_else(|| {
                pick(&|d: &UiDownloadItem| d.status == "Paused")
                    .map(|(id, title, percent)| ("paused", id, title, percent))
            })
            .or_else(|| {
                pick(&|d: &UiDownloadItem| d.status.starts_with("Failed"))
                    .map(|(id, title, percent)| ("failed", id, title, percent))
            })
    };
    match primary {
        Some((state, id, title, percent)) => {
            set_download_service(app, true, &id, state, &title, percent)
        }
        None => set_download_service(app, false, "", "", "", -1),
    }
}

/// Publish a finished staging file to the public Download/Playora
/// folder (Android, via MediaStore — see PlayerPlugin.publishDownload).
/// Returns the public path on success; on any failure the staging file
/// is kept and None is returned, so the download is never lost.
async fn publish_download_public(app: &tauri::AppHandle, staging: &PathBuf) -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        let display_name = staging.file_name()?.to_string_lossy().into_owned();
        let staging_path = staging.to_string_lossy().into_owned();
        let app_clone = app.clone();
        // The plugin call blocks until the copy finishes — keep it off
        // the async runtime threads.
        let joined = tokio::task::spawn_blocking(move || {
            let handle = app_clone.state::<AndroidPlayerHandle<tauri::Wry>>();
            let res: Result<serde_json::Value, _> = handle.0.run_mobile_plugin(
                "publishDownload",
                serde_json::json!({ "path": staging_path, "displayName": display_name }),
            );
            res.ok()
                .and_then(|v: serde_json::Value| {
                    v.get("publicPath")
                        .and_then(|x: &serde_json::Value| x.as_str())
                        .map(|s: &str| s.to_string())
                })
                .filter(|s: &String| !s.is_empty())
        })
        .await;
        match joined {
            Ok(Some(public_path)) => {
                let _ = tokio::fs::remove_file(staging).await;
                Some(PathBuf::from(public_path))
            }
            _ => None,
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, staging);
        None
    }
}

/// Public Download/Playora dir on Android (library scan + delete
/// allowlist). The files there are ours (published via MediaStore).
#[cfg(target_os = "android")]
fn public_playora_dir() -> PathBuf {
    PathBuf::from("/storage/emulated/0/Download/Playora")
}

/// The pre-rename public folder. Files were published here before the
/// Playora rename; the startup migration moves them (see
/// migrate_public_download_folder) and the library scan still reads
/// this folder during the transition, so nothing already downloaded
/// is ever lost.
#[cfg(target_os = "android")]
fn public_moviebox_dir() -> PathBuf {
    PathBuf::from("/storage/emulated/0/Download/MovieBox")
}

/// Move already-downloaded files from the old public folder to the
/// new one (rename, not copy — no duplicates, no second 4 GB write).
/// Files already at the new location are left alone; the old folder
/// is removed only once it is empty. Runs once at startup.
#[cfg(target_os = "android")]
fn migrate_public_download_folder() {
    let old_dir = public_moviebox_dir();
    let new_dir = public_playora_dir();
    if !old_dir.exists() || old_dir == new_dir {
        return;
    }
    if std::fs::create_dir_all(&new_dir).is_err() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(&old_dir) {
        for entry in entries.flatten() {
            let dest = new_dir.join(entry.file_name());
            if dest.exists() {
                continue;
            }
            let _ = std::fs::rename(entry.path(), &dest);
        }
    }
    let _ = std::fs::remove_dir(&old_dir);
}

/// Max simultaneous downloads. Batch episodes queue as "Waiting"
/// instead of hammering the host with parallel workers + segments
/// (429/403 blocks). Segment count is also capped in download.rs.
fn download_semaphore() -> &'static tokio::sync::Semaphore {
    static SEM: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    SEM.get_or_init(|| tokio::sync::Semaphore::new(2))
}

async fn set_download_status(
    downloads_ref: &Arc<Mutex<Vec<UiDownloadItem>>>,
    dl_id: &str,
    status: &str,
) {
    let mut list = downloads_ref.lock().await;
    if let Some(entry) = list.iter_mut().find(|d| d.id == dl_id) {
        entry.status = status.to_string();
        if status != "Downloading" {
            entry.bytes_per_second = 0.0;
        }
    }
}

/// Fresh stream URLs for retry/start: re-fetch the provider's releases
/// so an expired signed link is replaced, never reused. Returns the
/// matching fresh release (same filename, else same quality/language,
/// else first direct), or None to fall back to the captured release.
async fn fresh_release(
    service: &Arc<PlayoraService>,
    req: &DownloadRequest,
    release: &Release,
) -> Option<Release> {
    if release.provider == ProviderKind::FourKHdHub || release.provider.is_wp_index() || release.is_torrent() {
        return None; // 4K re-resolves mirrors; magnets don't expire
    }
    let subject = req.subject_id.as_deref().filter(|s| !s.is_empty())?;
    let fetched = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        service.episode_streams_typed(release.provider, subject, req.season, req.episode),
    )
    .await
    .ok()?
    .ok()?;
    let clean: Vec<Release> = fetched
        .into_iter()
        .filter(|r| !r.is_preview() && !r.mirrors.is_empty())
        .collect();
    clean
        .iter()
        .find(|r| r.filename == release.filename)
        .or_else(|| {
            clean.iter().find(|r| {
                r.quality == release.quality && r.language == release.language && !r.is_torrent()
            })
        })
        .or_else(|| clean.iter().find(|r| !r.is_torrent()))
        .cloned()
}

enum AttemptOutcome {
    Completed(PathBuf),
    Paused,
    Failed(String),
}

/// One candidate release attempt: every mirror, fresh URL, timeouts.
/// Never first-mirror-only.
#[allow(clippy::too_many_arguments)]
async fn attempt_download_candidate(
    app: &tauri::AppHandle,
    service: &Arc<PlayoraService>,
    downloads_ref: &Arc<Mutex<Vec<UiDownloadItem>>>,
    _proxy_mutex: &Arc<Mutex<Option<LocalStreamProxy>>>,
    dl_id: &str,
    dest: &PathBuf,
    req: &DownloadRequest,
    release_in: &Release,
    cancel: &Arc<AtomicBool>,
    _pid_slot: &Arc<Mutex<Option<u32>>>,
    torrent_stream_ref: &Arc<Mutex<Option<torrent_stream::TorrentStreamSession>>>,
) -> AttemptOutcome {
    let release = fresh_release(service, req, release_in)
        .await
        .unwrap_or_else(|| release_in.clone());
    if cancel.load(Ordering::SeqCst) {
        return AttemptOutcome::Paused;
    }
    // Torrent candidate.
    if release.is_torrent() {
        let Some(magnet) = release
            .mirrors
            .iter()
            .map(|m| m.resolver_url.trim().to_string())
            .find(|u| u.to_ascii_lowercase().starts_with("magnet:"))
        else {
            return AttemptOutcome::Failed("No download mirror available".to_string());
        };
        set_download_status(downloads_ref, dl_id, "Downloading").await;
        let cached = {
            let guard = torrent_stream_ref.lock().await;
            guard
                .as_ref()
                .and_then(|sess| sess.cached_file_if_complete(&magnet))
        };
        let res = if let Some(cached_path) = cached {
            let ext = cached_path
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_else(|| "mp4".to_string());
            let final_dest = dest.with_extension(ext);
            match tokio::fs::copy(&cached_path, &final_dest).await {
                Ok(_) => Ok(final_dest),
                Err(e) => {
                    let landed = tokio::fs::metadata(&final_dest)
                        .await
                        .map(|m| m.len())
                        .unwrap_or(0);
                    if landed > 0 {
                        Ok(final_dest)
                    } else {
                        Err(torrent_stream::save_failed_message(&e))
                    }
                }
            }
        } else {
            let dl_id_cb = dl_id.to_string();
            let downloads_cb = Arc::clone(downloads_ref);
            let app_cb = app.clone();
            let last_notified = Arc::new(AtomicU64::new(u64::MAX));
            torrent_stream::download_torrent_file(
                &magnet,
                dest,
                torrent_stream::FileChoice {
                    file_idx: release.file_idx,
                    season: (req.season > 0).then_some(req.season),
                    episode: (req.episode > 0).then_some(req.episode),
                },
                Arc::clone(cancel),
                move |st| {
                    let downloads_inner = Arc::clone(&downloads_cb);
                    let id_inner = dl_id_cb.clone();
                    let app_inner = app_cb.clone();
                    let last_inner = Arc::clone(&last_notified);
                    tokio::spawn(async move {
                        let mut notify: Option<(String, i64)> = None;
                        {
                            let mut list = downloads_inner.lock().await;
                            if let Some(entry) = list.iter_mut().find(|d| d.id == id_inner) {
                                if entry.status == "Downloading" {
                                    entry.downloaded = st.downloaded_bytes;
                                    if let Some(total) = st.file_size_bytes.filter(|&t| t > 0) {
                                        entry.total = Some(total);
                                        entry.percent = ((st.downloaded_bytes as f64
                                            / total as f64)
                                            * 100.0)
                                            .min(100.0);
                                    }
                                    entry.bytes_per_second = st.download_speed_bps as f64;
                                    let pct = entry.percent.round() as u64;
                                    if last_inner.swap(pct, Ordering::Relaxed) != pct {
                                        notify = Some((entry.title.clone(), pct as i64));
                                    }
                                }
                            }
                        }
                        if let Some((title, pct)) = notify {
                            set_download_service(
                                &app_inner,
                                true,
                                &id_inner,
                                "downloading",
                                &title,
                                pct,
                            );
                        }
                    });
                },
            )
            .await
        };
        return match res {
            Ok(final_dest) => AttemptOutcome::Completed(final_dest),
            Err(e) if e == "Paused" || cancel.load(Ordering::SeqCst) => AttemptOutcome::Paused,
            Err(e) => AttemptOutcome::Failed(e),
        };
    }

    // Direct candidate: resolve every mirror (4KHDHub resolution in
    // background with timeout; other providers use fresh mirror URLs).
    let mut urls: Vec<(String, Vec<(String, String)>)> = Vec::new();
    if release.provider == ProviderKind::FourKHdHub {
        set_download_status(downloads_ref, dl_id, "Preparing").await;
        let Some(client) = service.fourk_client.as_ref() else {
            return AttemptOutcome::Failed("4KHDHub unavailable".to_string());
        };
        // resolve_release already probes all mirrors + retry wave;
        // bound it so Preparing never hangs forever.
        match tokio::time::timeout(
            std::time::Duration::from_secs(60),
            client.resolve_release(&release, ResolutionIntent::Download),
        )
        .await
        {
            Ok(Ok(src)) => urls.push((src.url, src.headers)),
            Ok(Err(e)) => return AttemptOutcome::Failed(e.user_message().to_string()),
            Err(_) => {
                return AttemptOutcome::Failed(
                    "4KHDHub mirror search timed out. Retry to try again.".to_string(),
                )
            }
        }
    } else if release.provider.is_wp_index() {
        set_download_status(downloads_ref, dl_id, "Preparing").await;
        let Some(client) = service.wp_client(release.provider) else {
            return AttemptOutcome::Failed("Source unavailable".to_string());
        };
        match tokio::time::timeout(
            std::time::Duration::from_secs(60),
            client.resolve_release(&release, ResolutionIntent::Download),
        )
        .await
        {
            Ok(Ok(src)) => urls.push((src.url, src.headers)),
            Ok(Err(e)) => return AttemptOutcome::Failed(e.to_string()),
            Err(_) => {
                return AttemptOutcome::Failed(
                    "Mirror search timed out. Retry to try again.".to_string(),
                )
            }
        }
    } else {
        for m in &release.mirrors {
            let u = m.resolver_url.trim().to_string();
            if !u.is_empty() && !urls.iter().any(|(x, _)| *x == u) {
                urls.push((u, m.headers.clone()));
            }
        }
    }
    if urls.is_empty() {
        return AttemptOutcome::Failed("No download mirror available".to_string());
    }

    let mut last_err = String::new();
    for (download_url, dl_headers) in urls {
        if cancel.load(Ordering::SeqCst) {
            return AttemptOutcome::Paused;
        }
        let is_dash = player::is_dash_url(&download_url)
            || download_url.to_ascii_lowercase().contains(".m3u8");
        if is_dash {
            #[cfg(target_os = "android")]
            {
                last_err =
                    "This source can't be downloaded on Android — pick a direct MP4/MKV or torrent source"
                        .to_string();
                continue;
            }
            #[cfg(not(target_os = "android"))]
            {
                match attempt_dash_desktop(
                    downloads_ref,
                    _proxy_mutex,
                    dl_id,
                    dest,
                    &download_url,
                    dl_headers,
                    cancel,
                    _pid_slot,
                )
                .await
                {
                    AttemptOutcome::Completed(p) => return AttemptOutcome::Completed(p),
                    AttemptOutcome::Paused => return AttemptOutcome::Paused,
                    AttemptOutcome::Failed(e) => last_err = e,
                }
                continue;
            }
        }
        set_download_status(downloads_ref, dl_id, "Downloading").await;
        let mut client_builder = playora_core::net::http_client_builder_base()
            .connect_timeout(std::time::Duration::from_secs(15));
        let mut header_map = reqwest::header::HeaderMap::new();
        for (k, v) in &dl_headers {
            if k.eq_ignore_ascii_case("user-agent") {
                client_builder = client_builder.user_agent(v);
            } else if let (Ok(name), Ok(val)) = (
                reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                reqwest::header::HeaderValue::from_str(v),
            ) {
                header_map.insert(name, val);
            }
        }
        let client = client_builder
            .default_headers(header_map)
            .build()
            .unwrap_or_else(|_| service.http_client.clone());
        let dl_id_cb = dl_id.to_string();
        let downloads_cb = Arc::clone(downloads_ref);
        let app_cb = app.clone();
        let last_notified = Arc::new(AtomicU64::new(u64::MAX));
        let res = download::download(
            &client,
            &download_url,
            dest,
            Arc::clone(cancel),
            move |prog| {
                let downloads_inner = Arc::clone(&downloads_cb);
                let id_inner = dl_id_cb.clone();
                let app_inner = app_cb.clone();
                let last_inner = Arc::clone(&last_notified);
                tokio::spawn(async move {
                    let mut notify: Option<(String, i64)> = None;
                    {
                        let mut list = downloads_inner.lock().await;
                        if let Some(entry) = list.iter_mut().find(|d| d.id == id_inner) {
                            if entry.status == "Downloading" {
                                entry.downloaded = prog.downloaded;
                                entry.total = prog.total;
                                entry.bytes_per_second = prog.bytes_per_second;
                                entry.percent = prog
                                    .total
                                    .filter(|&t| t > 0)
                                    .map(|t| {
                                        ((prog.downloaded as f64 / t as f64) * 100.0).min(100.0)
                                    })
                                    .unwrap_or(0.0);
                                let pct = entry.percent.round() as u64;
                                if last_inner.swap(pct, Ordering::Relaxed) != pct {
                                    notify = Some((entry.title.clone(), pct as i64));
                                }
                            }
                        }
                    }
                    if let Some((title, pct)) = notify {
                        set_download_service(
                            &app_inner,
                            true,
                            &id_inner,
                            "downloading",
                            &title,
                            pct,
                        );
                    }
                });
            },
        )
        .await;
        match res {
            Ok(playora_core::download::DownloadOutcome::Completed { .. }) => {
                return AttemptOutcome::Completed(dest.clone());
            }
            Ok(playora_core::download::DownloadOutcome::Paused { bytes }) => {
                let mut list = downloads_ref.lock().await;
                if let Some(entry) = list.iter_mut().find(|d| d.id == dl_id) {
                    entry.downloaded = bytes;
                }
                return AttemptOutcome::Paused;
            }
            Err(e) => last_err = e.user_message(),
        }
    }
    if cancel.load(Ordering::SeqCst) {
        AttemptOutcome::Paused
    } else {
        AttemptOutcome::Failed(if last_err.is_empty() {
            "Download failed. Retry to try again.".to_string()
        } else {
            last_err
        })
    }
}

#[cfg(not(target_os = "android"))]
#[allow(clippy::too_many_arguments)]
async fn attempt_dash_desktop(
    downloads_ref: &Arc<Mutex<Vec<UiDownloadItem>>>,
    proxy_mutex: &Arc<Mutex<Option<LocalStreamProxy>>>,
    dl_id: &str,
    dest: &PathBuf,
    download_url: &str,
    dl_headers: Vec<(String, String)>,
    cancel: &Arc<AtomicBool>,
    pid_slot: &Arc<Mutex<Option<u32>>>,
) -> AttemptOutcome {
    let proxy = {
        let mut guard = proxy_mutex.lock().await;
        if guard.is_none() {
            match LocalStreamProxy::start().await {
                Ok(p) => *guard = Some(p),
                Err(e) => return AttemptOutcome::Failed(e),
            }
        }
        match guard.clone() {
            Some(p) => p,
            None => return AttemptOutcome::Failed("Stream proxy unavailable".to_string()),
        }
    };
    let (proxy_url, _) = proxy
        .register(StreamEntry {
            url: download_url.to_string(),
            headers: dl_headers,
            subtitle_url: None,
        })
        .await;
    set_download_status(downloads_ref, dl_id, "Downloading").await;
    let mut cmd = tokio::process::Command::new("ffmpeg");
    for var in ["LD_LIBRARY_PATH", "LD_PRELOAD", "APPIMAGE", "APPDIR", "OWD"] {
        cmd.env_remove(var);
    }
    cmd.args([
        "-y",
        "-loglevel",
        "error",
        "-i",
        &proxy_url,
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-c",
        "copy",
        "-movflags",
        "+faststart",
    ])
    .arg(dest)
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::piped());
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return AttemptOutcome::Failed(format!("Failed to launch ffmpeg: {e}")),
    };
    {
        let mut p = pid_slot.lock().await;
        *p = child.id();
    }
    let out = child.wait_with_output().await;
    {
        let mut p = pid_slot.lock().await;
        *p = None;
    }
    if cancel.load(Ordering::SeqCst) {
        return AttemptOutcome::Paused;
    }
    let final_size = tokio::fs::metadata(dest).await.map(|m| m.len()).unwrap_or(0);
    match out {
        Ok(o) if o.status.success() && final_size > 0 => {
            AttemptOutcome::Completed(dest.clone())
        }
        Ok(o) => AttemptOutcome::Failed(
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        ),
        Err(e) => AttemptOutcome::Failed(e.to_string()),
    }
}

/// Spawn the download worker in the BACKGROUND and return at once:
/// the entry already exists (Preparing), the sheet closes instantly,
/// mirror resolution / queueing / fallback all happen here.
#[allow(clippy::too_many_arguments)]
async fn spawn_download_worker(
    app: tauri::AppHandle,
    service: Arc<PlayoraService>,
    downloads_ref: Arc<Mutex<Vec<UiDownloadItem>>>,
    proxy_mutex: Arc<Mutex<Option<LocalStreamProxy>>>,
    dl_id: String,
    dest: PathBuf,
    req: DownloadRequest,
    cancel: Arc<AtomicBool>,
    pid_slot: Arc<Mutex<Option<u32>>>,
    exited: Arc<AtomicBool>,
    done: Arc<tokio::sync::Notify>,
    torrent_stream_ref: Arc<Mutex<Option<torrent_stream::TorrentStreamSession>>>,
    controls_ref: Arc<Mutex<HashMap<String, DownloadControl>>>,
) -> Result<(), String> {
    exited.store(false, Ordering::SeqCst);
    tokio::spawn(async move {
        // Queue cap: max 2 active; the rest wait visibly.
        let permit = loop {
            if cancel.load(Ordering::SeqCst) {
                set_download_status(&downloads_ref, &dl_id, "Paused").await;
                exited.store(true, Ordering::SeqCst);
                done.notify_waiters();
                return;
            }
            match tokio::time::timeout(
                std::time::Duration::from_millis(500),
                download_semaphore().acquire(),
            )
            .await
            {
                Ok(Ok(p)) => break p,
                Ok(Err(_)) => break download_semaphore().acquire().await.unwrap(),
                Err(_) => {
                    set_download_status(&downloads_ref, &dl_id, "Waiting").await;
                }
            }
        };
        set_download_status(&downloads_ref, &dl_id, "Preparing").await;
        refresh_download_service(&app, &downloads_ref).await;

        // Candidates: chosen source first, then smart-ranked fallbacks.
        let mut candidates: Vec<Release> = vec![req.release.clone()];
        for f in &req.fallbacks {
            if !candidates
                .iter()
                .any(|c| c.provider == f.provider && c.filename == f.filename)
            {
                candidates.push(f.clone());
            }
        }
        let mut outcome = AttemptOutcome::Failed("No download source available".to_string());
        for (i, cand) in candidates.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                outcome = AttemptOutcome::Paused;
                break;
            }
            if i > 0 {
                // Visible source switch on the entry itself.
                let mut list = downloads_ref.lock().await;
                if let Some(entry) = list.iter_mut().find(|d| d.id == dl_id) {
                    entry.subtitle = format!(
                        "{} · Switched source",
                        cand.quality.as_deref().unwrap_or("Auto")
                    );
                    entry.status = "Preparing".to_string();
                }
                drop(list);
            }
            outcome = attempt_download_candidate(
                &app,
                &service,
                &downloads_ref,
                &proxy_mutex,
                &dl_id,
                &dest,
                &req,
                cand,
                &cancel,
                &pid_slot,
                &torrent_stream_ref,
            )
            .await;
            match &outcome {
                AttemptOutcome::Completed(_) | AttemptOutcome::Paused => break,
                AttemptOutcome::Failed(_) => continue,
            }
        }
        drop(permit);

        let public_path = match &outcome {
            AttemptOutcome::Completed(final_dest) => {
                publish_download_public(&app, final_dest).await
            }
            _ => None,
        };
        let mut done_notice: Option<(String, bool)> = None;
        {
            let mut list = downloads_ref.lock().await;
            if let Some(entry) = list.iter_mut().find(|d| d.id == dl_id) {
                entry.bytes_per_second = 0.0;
                match outcome {
                    AttemptOutcome::Completed(final_dest) => {
                        entry.percent = 100.0;
                        entry.downloaded = entry.total.unwrap_or(entry.downloaded);
                        entry.status = "Completed".to_string();
                        entry.path = public_path
                            .as_ref()
                            .unwrap_or(&final_dest)
                            .to_string_lossy()
                            .into_owned();
                        done_notice = Some((entry.title.clone(), true));
                    }
                    AttemptOutcome::Paused => {
                        entry.status = "Paused".to_string();
                    }
                    AttemptOutcome::Failed(e) => {
                        entry.status = format!("Failed: {}", plain_failed_status(&format!("Failed: {e}")).trim_start_matches("Failed: "));
                        done_notice = Some((entry.title.clone(), false));
                    }
                }
            }
        }
        persist_downloads(&downloads_ref, &controls_ref).await;
        refresh_download_service(&app, &downloads_ref).await;
        if let Some((title, success)) = done_notice {
            notify_download_done(&app, &title, success);
        }
        exited.store(true, Ordering::SeqCst);
        done.notify_waiters();
    });
    Ok(())
}

#[tauri::command]
async fn start_download(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    mut req: DownloadRequest,
) -> Result<UiDownloadItem, String> {
    // Canonical isSeries: media_type / release season also count.
    // A series download NEVER has season/episode 0 (duplicate bug).
    let media_is_series = matches!(
        req.media_type.as_deref().map(|m| m.to_ascii_lowercase()).as_deref(),
        Some("series" | "anime" | "tv" | "show")
    );
    req.is_series = req.is_series || media_is_series || req.release.season.is_some();
    if req.is_series {
        if req.season == 0 { req.season = req.release.season.filter(|&n| n > 0).unwrap_or(1); }
        if req.episode == 0 { req.episode = req.release.episode.filter(|&n| n > 0).unwrap_or(1); }
        if let Some((se, ep)) = parse_season_episode(&req.release.filename) {
            if req.release.season.is_none() { req.season = se; req.episode = ep; }
        }
    }
    let cfg = config::load();
    let custom_dir = cfg.download_dir.as_deref().map(PathBuf::from);
    let base_dir = playora_core::service::resolve_download_dir(custom_dir.as_deref());
    let safe_title = safe_file_stem(&req.title);
    let (target_dir, file_stem) = download::resolve_media_target(
        &base_dir,
        &safe_title,
        req.is_series,
        req.season,
        req.episode,
    );
    let _ = tokio::fs::create_dir_all(&target_dir).await;
    let dest = target_dir.join(format!("{file_stem}.mp4"));

    // Free-space guard: a big file on a nearly-full phone otherwise
    // fails late in technical words.
    if let Some(size) = req.release.size_bytes.filter(|&n| n > 0) {
        // Android publishes a second copy to Download/Playora, so
        // the file must fit twice until staging is cleaned.
        let needed = if cfg!(target_os = "android") {
            size.saturating_mul(2)
        } else {
            size
        };
        if let Some(free) = download::free_space_bytes(&target_dir) {
            if needed > free {
                return Err(format!(
                    "Not enough space on this device: this file is {:.1} GB and only {:.1} GB is free",
                    size as f64 / 1_073_741_824.0,
                    free as f64 / 1_073_741_824.0
                ));
            }
        }
    }

    // One entry per destination, forever. The guard-check and the
    // insert happen under one lock acquisition (downloads, then
    // controls — the same order everywhere, so no deadlock), so a
    // double-tap or an auto-retry cascade cannot insert twice.
    // The match is on the staging dest, not entry.path: a Completed
    // entry's path is the public file, while its control still points
    // at staging. Re-tapping Download, or an automatic retry, reuses
    // the one entry — Failed/Paused restarts on it (resuming from the
    // partial files), Downloading/Completed just returns it.
    enum Start {
        New(UiDownloadItem),
        Restart(String, UiDownloadItem),
        Existing(UiDownloadItem),
    }
    let dest_str = dest.to_string_lossy().into_owned();
    let action = {
        let mut list = state.downloads.lock().await;
        let ctrls = state.download_controls.lock().await;
        let existing = list
            .iter()
            .find(|d| {
                d.path == dest_str
                    || ctrls.get(d.id.as_str()).is_some_and(|c| {
                        c.dest.to_string_lossy() == dest_str
                            || same_download_identity(
                                &d.title, d.season, d.episode, Some(&c.req.release),
                                &file_stem, req.season, req.episode, Some(&req.release),
                            )
                    })
            })
            .cloned();
        match existing {
            Some(item)
                if matches!(item.status.as_str(), "Downloading" | "Preparing" | "Waiting" | "Completed") =>
            {
                // Merge generic pair into SxxEyy identity on the one entry.
                if let Some(entry) = list.iter_mut().find(|d| d.id == item.id) {
                    if entry.season == 0 && req.season > 0 {
                        entry.season = req.season;
                        entry.episode = req.episode;
                        entry.is_series = true;
                        entry.title = file_stem.clone();
                    }
                }
                Start::Existing(item)
            }
            Some(item) => {
                if let Some(entry) = list.iter_mut().find(|d| d.id == item.id) {
                    entry.status = "Preparing".to_string();
                    entry.bytes_per_second = 0.0;
                    entry.season = req.season;
                    entry.episode = req.episode;
                    entry.is_series = req.is_series;
                    entry.title = file_stem.clone();
                    if entry.cover_url.is_none() {
                        entry.cover_url = req.cover_url.clone();
                    }
                }
                Start::Restart(item.id.clone(), item)
            }
            None => {
                let dl_id = format!(
                    "{}-{}",
                    safe_title,
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                );
                let subtitle = format!(
                    "{} · {}",
                    req.release.quality.as_deref().unwrap_or("Auto"),
                    req.provider
                );
                let item = UiDownloadItem {
                    id: dl_id.clone(),
                    title: file_stem.clone(),
                    subtitle,
                    downloaded: 0,
                    total: req.release.size_bytes,
                    percent: 0.0,
                    bytes_per_second: 0.0,
                    status: "Preparing".to_string(),
                    path: dest_str.clone(),
                    cover_url: req.cover_url.clone(),
                    season: req.season,
                    episode: req.episode,
                    is_series: req.is_series,
                };
                list.insert(0, item.clone());
                Start::New(item)
            }
        }
    };
    let (dl_id, item) = match action {
        Start::Existing(item) => return Ok(item),
        Start::New(item) => (item.id.clone(), item),
        Start::Restart(id, item) => (id, item),
    };

    // Restart reuses the existing entry but swaps in this attempt's
    // request (a fallback retry may be a different source for the same
    // file). The old worker must fully exit before its replacement
    // touches the same partial files — same rule as retry_download.
    let old_control = state.download_controls.lock().await.get(dl_id.as_str()).cloned();
    if let Some(old) = old_control {
        old.await_exit().await;
    }
    let control = DownloadControl::new(req.clone(), dest.clone());
    let cancel = Arc::clone(&control.cancel);
    let pid_slot = Arc::clone(&control.pid);
    let exited = Arc::clone(&control.exited);
    let done = Arc::clone(&control.done);
    state
        .download_controls
        .lock()
        .await
        .insert(dl_id.clone(), control);
    persist_downloads(&state.downloads, &state.download_controls).await;

    // Foreground service from the first byte: backgrounding the app
    // (or swiping it from Recents) must not kill the download.
    set_download_service(&app, true, &item.id, "downloading", &item.title, 0);
    if let Err(e) = spawn_download_worker(
        app.clone(),
        Arc::clone(&state.service),
        Arc::clone(&state.downloads),
        Arc::clone(&state.proxy),
        dl_id.clone(),
        dest,
        req,
        cancel,
        pid_slot,
        exited,
        done,
        Arc::clone(&state.torrent_stream),
        Arc::clone(&state.download_controls),
    )
    .await
    {
        // Never leave the entry stuck at "Downloading 0%".
        {
            let mut list = state.downloads.lock().await;
            if let Some(entry) = list.iter_mut().find(|d| d.id == dl_id) {
                entry.status = format!("Failed: {e}");
                entry.bytes_per_second = 0.0;
            }
        }
        refresh_download_service(&app, &state.downloads).await;
        return Err(e);
    }

    Ok(item)
}

/// The pause core, shared by the frontend `pause_download` command
/// and the notification action (JNI — see below). Same rules: only a
/// Downloading entry can pause; cancelling the control stops the
/// worker (and any external downloader pid) at the next check.
async fn pause_download_inner(
    app: &tauri::AppHandle,
    state: &AppState,
    id: &str,
) -> Result<(), String> {
    {
        let mut list = state.downloads.lock().await;
        let Some(entry) = list.iter_mut().find(|d| d.id == id) else {
            return Err("Download entry not found".to_string());
        };
        if !matches!(entry.status.as_str(), "Downloading" | "Preparing" | "Waiting") {
            return Err(format!("Cannot pause download in state: {}", entry.status));
        }
        entry.status = "Paused".to_string();
        entry.bytes_per_second = 0.0;
    }
    let ctrl = state.download_controls.lock().await.get(id).cloned();
    if let Some(c) = ctrl {
        c.cancel.store(true, Ordering::SeqCst);
        if let Some(pid) = *c.pid.lock().await {
            let _ = std::process::Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
        }
    }
    persist_downloads(&state.downloads, &state.download_controls).await;
    refresh_download_service(app, &state.downloads).await;
    Ok(())
}

#[tauri::command]
async fn pause_download(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    pause_download_inner(&app, &state, &id).await
}

/// The retry/resume core, shared by the frontend `retry_download`
/// command and the notification action (JNI — see below). Resuming a
/// paused download IS a retry: the worker restarts against the same
/// partial file and the engine resumes via HTTP Range where the
/// server supports it (see moviebox-core download.rs).
async fn retry_download_inner(
    app: &tauri::AppHandle,
    state: &AppState,
    id: &str,
) -> Result<(), String> {
    {
        let mut list = state.downloads.lock().await;
        let Some(entry) = list.iter_mut().find(|d| d.id == id) else {
            return Err("Download entry not found".to_string());
        };
        if matches!(entry.status.as_str(), "Downloading" | "Preparing" | "Waiting") {
            return Err("Download is already active".to_string());
        }
        if entry.status == "Completed" {
            return Err("Download is already completed".to_string());
        }
        entry.status = "Preparing".to_string();
        entry.bytes_per_second = 0.0;
    }
    let existing = state
        .download_controls
        .lock()
        .await
        .get(id)
        .cloned()
        .ok_or_else(|| "Download entry not found".to_string())?;
    // Pause→Retry race: the old worker must fully exit before its
    // replacement touches the same partial files.
    existing.await_exit().await;
    let control = DownloadControl::new(existing.req.clone(), existing.dest.clone());
    let (req, dest, cancel, pid_slot, exited, done) = (
        existing.req,
        existing.dest,
        Arc::clone(&control.cancel),
        Arc::clone(&control.pid),
        Arc::clone(&control.exited),
        Arc::clone(&control.done),
    );
    state
        .download_controls
        .lock()
        .await
        .insert(id.to_string(), control);
    persist_downloads(&state.downloads, &state.download_controls).await;
    refresh_download_service(app, &state.downloads).await;
    if let Err(e) = spawn_download_worker(
        app.clone(),
        Arc::clone(&state.service),
        Arc::clone(&state.downloads),
        Arc::clone(&state.proxy),
        id.to_string(),
        dest,
        req,
        cancel,
        pid_slot,
        exited,
        done,
        Arc::clone(&state.torrent_stream),
        Arc::clone(&state.download_controls),
    )
    .await
    {
        {
            let mut list = state.downloads.lock().await;
            if let Some(entry) = list.iter_mut().find(|d| d.id == id) {
                entry.status = format!("Failed: {e}");
                entry.bytes_per_second = 0.0;
            }
        }
        refresh_download_service(app, &state.downloads).await;
        return Err(e);
    }
    Ok(())
}

#[tauri::command]
async fn retry_download(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    retry_download_inner(&app, &state, &id).await
}

/// The AppHandle for the download notification's JNI action path
/// (below). Set once in `setup` on Android; the JNI call runs on an
/// Android thread, not a Tauri thread, so it cannot take a State.
#[cfg(target_os = "android")]
static NOTIFICATION_APP_HANDLE: OnceLock<tauri::AppHandle> = OnceLock::new();

/// JNI entry point for the download notification's single action
/// button (DownloadActionBridge.kt in the Android plugin). Tauri has
/// no Kotlin→Rust call, so the button reaches Rust through JNI — the
/// exact path Tauri's own mobile-plugin docs bless ("using JNI on
/// Android … allows plugins to call shared code, even when the
/// application WebView is suspended"). The app's .so is already loaded
/// by the Tauri runtime, so no System.loadLibrary is needed: the JVM
/// resolves the native against the loaded library.
/// `action` is "pause" | "resume" | "retry"; "resume" and "retry" are
/// the same core (a paused download resumes by retrying against its
/// partial file). Runs the same pause/retry core as the frontend
/// commands, on the Tauri runtime — the notification button flips
/// when that core's refresh re-posts it. Returns false when the
/// handle isn't ready, the strings don't parse, or the action is
/// unknown; the Kotlin side then falls back to opening the app, so
/// the button is never silently dead.
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_moviebox_gui_DownloadActionBridge_requestDownloadAction(
    mut env: jni::JNIEnv,
    _obj: jni::objects::JObject,
    action: jni::objects::JString,
    id: jni::objects::JString,
) -> jni::sys::jboolean {
    // get_string returns a JavaStr in jni 0.21 (not a String); the
    // crate's own docs say `.into()` converts it into a Rust String.
    let action: String = match env.get_string(&action) {
        Ok(s) => s.into(),
        Err(_) => return 0,
    };
    let id: String = match env.get_string(&id) {
        Ok(s) => s.into(),
        Err(_) => return 0,
    };
    if action != "pause" && action != "resume" && action != "retry" {
        return 0;
    }
    let Some(handle) = NOTIFICATION_APP_HANDLE.get() else {
        return 0;
    };
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        let res = match action.as_str() {
            "pause" => pause_download_inner(&handle, &state, &id).await,
            _ => retry_download_inner(&handle, &state, &id).await,
        };
        let _ = res;
    });
    1
}

/// Every on-disk artifact belonging to one download, found by
/// actual filename (phase 5): the staging dest is always
/// `<stem>.mp4`, but a finished torrent lands as `<stem>.mkv`
/// (real extension kept), direct partials are
/// `<stem>.mp4.part` + `.part.json`, torrent pieces live in
/// `.{stem}.torrent-part`, and a subtitle sidecar may sit beside
/// the finished file as `<stem>.srt`. The old delete hardcoded
/// `mp4.part` names and swallowed every error, so a failed
/// staging delete was an invisible GB leak with no retry path.
fn download_artifacts(dest: &std::path::Path, entry_path: Option<&str>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let push = |path: PathBuf, out: &mut Vec<PathBuf>| {
        if !out.contains(&path) {
            out.push(path);
        }
    };
    push(dest.to_path_buf(), &mut out);
    if let Some(entry) = entry_path {
        push(PathBuf::from(entry), &mut out);
    }
    let scan = |anchor: &std::path::Path, out: &mut Vec<PathBuf>| {
        let (Some(parent), Some(stem)) = (
            anchor.parent(),
            anchor.file_stem().map(|s| s.to_string_lossy().into_owned()),
        ) else {
            return;
        };
        if stem.is_empty() {
            return;
        }
        // Torrent work folder.
        push(parent.join(format!(".{stem}.torrent-part")), out);
        if let Ok(entries) = std::fs::read_dir(parent) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                // Same stem, any extension/sidecar suffix:
                // <stem>.mkv, <stem>.mp4.part, <stem>.srt, ...
                if name == stem
                    || name
                        .strip_prefix(stem.as_str())
                        .is_some_and(|rest| rest.starts_with('.'))
                {
                    push(entry.path(), out);
                }
            }
        }
    };
    scan(dest, &mut out);
    if let Some(entry) = entry_path {
        scan(std::path::Path::new(entry), &mut out);
    }
    out
}

/// Tell Android MediaStore a published file is gone (phase 5),
/// so no ghost row lingers until the scanner reconciles.
/// Best-effort: the file itself is already deleted.
async fn notify_media_deleted(app: &tauri::AppHandle, path: &PathBuf) {
    #[cfg(target_os = "android")]
    {
        let display_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let path_str = path.to_string_lossy().into_owned();
        let app_clone = app.clone();
        let joined = tokio::task::spawn_blocking(move || {
            let handle = app_clone.state::<AndroidPlayerHandle<tauri::Wry>>();
            let res: Result<serde_json::Value, _> = handle.0.run_mobile_plugin(
                "notifyMediaDeleted",
                serde_json::json!({ "path": path_str, "displayName": display_name }),
            );
            res.map(|_| ()).map_err(|e| e.to_string())
        })
        .await;
        if let Ok(Err(e)) = joined {
            eprintln!("MediaStore delete notify failed: {e}");
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path);
    }
}

#[tauri::command]
async fn delete_download(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    delete_file: bool,
) -> Result<(), String> {
    // Restore-before-delete guard (phase 5): deleting before any
    // get_downloads used to persist an empty list, orphaning
    // every other download on disk.
    restore_downloads(&state).await;
    let entry_path = {
        let list = state.downloads.lock().await;
        list.iter().find(|d| d.id == id).map(|d| d.path.clone())
    };
    let control = state.download_controls.lock().await.remove(id.as_str());
    if let Some(c) = &control {
        c.cancel.store(true, Ordering::SeqCst);
        c.await_exit().await;
        #[cfg(not(target_os = "android"))]
        if let Some(pid) = *c.pid.lock().await {
            let _ = std::process::Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
        }
    }
    if delete_file {
        // After publishing, entry.path is the public
        // Download/Playora file while the control still points
        // at staging — clean both, by actual filename.
        let dest = control
            .as_ref()
            .map(|c| c.dest.clone())
            .unwrap_or_else(|| PathBuf::from(entry_path.clone().unwrap_or_default()));
        let mut errors: Vec<String> = Vec::new();
        let mut public_deleted: Option<PathBuf> = None;
        for artifact in download_artifacts(&dest, entry_path.as_deref()) {
            let is_dir = artifact.is_dir();
            let res = if is_dir {
                tokio::fs::remove_dir_all(&artifact).await
            } else {
                tokio::fs::remove_file(&artifact).await
            };
            match res {
                Ok(()) => {
                    let artifact_str = artifact.to_string_lossy();
                    if entry_path.as_deref() == Some::<&str>(artifact_str.as_ref()) {
                        public_deleted = Some(artifact);
                    }
                }
                // Already gone is success; anything else is a
                // real failure the user must see and can retry.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => errors.push(format!(
                    "Couldn't delete {}: {}",
                    artifact
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    plain_failed_status(&format!("Failed: {e}")).trim_start_matches("Failed: ")
                )),
            }
        }
        if !errors.is_empty() {
            // Keep the entry + control so delete can be retried;
            // removing them would orphan the leftover files.
            if let Some(c) = control {
                state.download_controls.lock().await.insert(id.clone(), c);
            }
            persist_downloads(&state.downloads, &state.download_controls).await;
            refresh_download_service(&app, &state.downloads).await;
            return Err(errors.join("; "));
        }
        if let Some(public) = public_deleted {
            notify_media_deleted(&app, &public).await;
        }
    }
    {
        let mut list = state.downloads.lock().await;
        list.retain(|d| d.id != id);
    }
    persist_downloads(&state.downloads, &state.download_controls).await;
    refresh_download_service(&app, &state.downloads).await;
    Ok(())
}

fn collect_media_files(
    dir: &std::path::Path,
    out: &mut Vec<LocalMediaFile>,
    base: &std::path::Path,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // Never scan hidden / torrent work / partial / staging dirs:
        // season-pack preallocated files there flooded Downloads.
        if name.starts_with('.') || name.contains("torrent-part") {
            continue;
        }
        if path.is_dir() {
            collect_media_files(&path, out, base);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let lower = ext.to_ascii_lowercase();
            let lower_name = name.to_ascii_lowercase();
            if lower_name.contains(".part") || lower_name.ends_with(".tmp") {
                continue;
            }
            if matches!(lower.as_str(), "mp4" | "mkv" | "webm" | "avi" | "mov") {
                let meta = entry.metadata().ok();
                let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                if size_bytes == 0 {
                    continue;
                }
                let modified = meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let title = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Video")
                    .to_string();
                let rel = path.strip_prefix(base).unwrap_or(&path);
                let comps: Vec<String> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                // SxxExx in the name = episode, never labelled Movie.
                let episode = parse_season_episode(&title);
                let category = if episode.is_some()
                    || comps.first().is_some_and(|c| c.eq_ignore_ascii_case("Series"))
                {
                    "Series".to_string()
                } else {
                    "Movie".to_string()
                };
                let group = if comps.len() >= 3 {
                    comps[1].clone()
                } else if episode.is_some() {
                    // "Dexter - S01E01" -> group "Dexter"
                    let canon = canonical_title(&title);
                    title
                        .split(" - S")
                        .next()
                        .filter(|g| !g.is_empty())
                        .map(|g| g.to_string())
                        .unwrap_or(canon)
                } else {
                    title.clone()
                };
                out.push(LocalMediaFile {
                    title,
                    category,
                    group,
                    path: path.to_string_lossy().into_owned(),
                    size_bytes,
                    modified,
                });
            }
        }
    }
}

#[tauri::command]
async fn get_downloaded_library(
    state: State<'_, AppState>,
) -> Result<Vec<LocalMediaFile>, String> {
    restore_downloads(&state).await;
    // Files owned by download entries: finished dedupe + active/
    // paused/failed partials must never appear as On-device rows.
    let (entry_paths, entry_identities): (Vec<String>, Vec<(String, usize, usize)>) = {
        let list = state.downloads.lock().await;
        let ctrls = state.download_controls.lock().await;
        let mut paths: Vec<String> = list.iter().map(|d| d.path.clone()).collect();
        for c in ctrls.values() {
            paths.push(c.dest.to_string_lossy().into_owned());
        }
        let ids = list
            .iter()
            .map(|d| (d.title.clone(), d.season, d.episode))
            .collect();
        (paths, ids)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = config::load();
        let custom_dir = cfg.download_dir.as_deref().map(PathBuf::from);
        let base_dir = playora_core::service::resolve_download_dir(custom_dir.as_deref());
        let mut files: Vec<LocalMediaFile> = Vec::new();
        // Only completed/published: on Android the public folders;
        // staging base_dir holds partials, so scan it only off-Android
        // (desktop downloads land there completed, partials excluded
        // by .part/hidden rules + entry dedupe below).
        #[cfg(not(target_os = "android"))]
        collect_media_files(&base_dir, &mut files, &base_dir);
        #[cfg(target_os = "android")]
        {
            let _ = &base_dir;
            for dir in [public_playora_dir(), public_moviebox_dir()] {
                let mut public_files: Vec<LocalMediaFile> = Vec::new();
                collect_media_files(&dir, &mut public_files, &dir);
                for f in public_files {
                    if !files.iter().any(|x| x.path == f.path) {
                        files.push(f);
                    }
                }
            }
        }
        files.retain(|f| {
            if entry_paths.iter().any(|p| p == &f.path) {
                return false;
            }
            let (se, ep) = parse_season_episode(&f.title).unwrap_or((0, 0));
            !entry_identities.iter().any(|(t, s, e)| {
                same_download_identity(t, *s, *e, None, &f.title, se, ep, None)
            })
        });
        files.sort_by(|a, b| b.modified.cmp(&a.modified));
        Ok(files)
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

#[tauri::command]
async fn delete_local_file(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = PathBuf::from(&path);
        if !p.exists() {
            return Ok(());
        }
        let canonical =
            std::fs::canonicalize(&p).map_err(|e| format!("Failed to resolve file path: {e}"))?;
        let cfg = config::load();
        let dl_dir = playora_core::service::resolve_download_dir(
            cfg.download_dir.as_deref().map(PathBuf::from).as_deref(),
        );
        let cache_dir = config::cache_dir();
        #[cfg(target_os = "android")]
        let roots = vec![
            dl_dir,
            cache_dir,
            public_playora_dir(),
            public_moviebox_dir(),
        ];
        #[cfg(not(target_os = "android"))]
        let roots = vec![dl_dir, cache_dir];
        let allowed = roots.into_iter().any(|root| {
            std::fs::canonicalize(&root)
                .map(|r| canonical.starts_with(r))
                .unwrap_or(false)
        });
        if !allowed {
            return Err("Refusing to delete file outside Playora directories".to_string());
        }
        std::fs::remove_file(&canonical).map_err(|e| format!("Failed to delete file: {e}"))?;
        Ok(())
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

#[tauri::command]
async fn open_in_folder(app: tauri::AppHandle, path: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        // Android has no desktop file manager to spawn: route the
        // file to Kotlin, which opens its parent folder with an
        // ACTION_VIEW intent on a FileProvider URI. A rejection (no
        // file manager installed) surfaces as a toast, never silence.
        let app_clone = app.clone();
        let path_clone = path.clone();
        let joined = tokio::task::spawn_blocking(move || {
            let handle = app_clone.state::<AndroidPlayerHandle<tauri::Wry>>();
            let res: Result<serde_json::Value, _> = handle
                .0
                .run_mobile_plugin("openInFolder", serde_json::json!({ "path": path_clone }));
            res.map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| format!("Could not open folder: {e}"))?;
        return joined.map(|_| ()).map_err(|e| {
            if e.contains("No file manager") {
                "No file manager app found on this device".to_string()
            } else {
                format!("Could not open folder: {e}")
            }
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        let p = PathBuf::from(&path);
        let target = p.parent().unwrap_or(&p);
        let mut cmd = std::process::Command::new("xdg-open");
        for var in ["LD_LIBRARY_PATH", "LD_PRELOAD", "APPIMAGE", "APPDIR", "OWD"] {
            cmd.env_remove(var);
        }
        cmd.arg(target)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
async fn get_downloads(state: State<'_, AppState>) -> Result<Vec<UiDownloadItem>, String> {
    restore_downloads(&state).await;
    let list = state.downloads.lock().await;
    Ok(list.clone())
}

#[tauri::command]
async fn get_history() -> Result<Vec<UiHistoryItem>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut hist = HistoryManager::new();
        hist.reconcile_pending_playback_states();
        let mut items: Vec<UiHistoryItem> = hist
            .recent
            .iter()
            .map(|h| UiHistoryItem {
                provider: h.provider.clone(),
                subject_id: h.subject_id.clone(),
                title: h.title.clone(),
                cover_url: h.cover_url.clone(),
                stype: h.stype,
                release_year: h.release_year.clone(),
                season: h.season,
                episode: h.episode,
                timestamp: h.timestamp,
                duration_seconds: h.duration_seconds,
                progress_seconds: h.progress_seconds,
                percent: h.progress_percentage().unwrap_or(0.0),
                formatted_progress: h.formatted_progress(),
                completed: h.completed,
            })
            .collect();
        items.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        items
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

/// Batch 3: remove one entry from watch history (also removes its watched
/// state), or clear the whole history. Used by the History page, the
/// Browse-feed history section and the embedded history lists.
#[tauri::command]
async fn remove_history_item(
    provider: String,
    subject_id: String,
    season: usize,
    episode: usize,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut hist = HistoryManager::new();
        hist.remove(&provider, &subject_id, season, episode);
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn clear_history() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut hist = HistoryManager::new();
        hist.clear();
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn get_favorites() -> Result<Vec<FavoriteItem>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let favs = FavoritesManager::new();
        favs.items
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn toggle_favorite(provider: String, details: MediaDetails) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut favs = FavoritesManager::new();
        let item = FavoriteItem::from_details(&provider, &details);
        let now_fav = favs.toggle(item);
        favs.save();
        now_fav
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

fn load_tv_playlists() -> Vec<String> {
    let Some(path) = config::tv_path() else {
        return Vec::new();
    };
    if !path.exists() {
        return Vec::new();
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
}

#[tauri::command]
async fn get_live_channels() -> Result<Vec<LiveChannelItem>, String> {
    let playlists = load_tv_playlists();
    let parser = M3UParser::new();
    let mut all = Vec::new();
    for pl in playlists {
        if let Ok(channels) = parser.fetch_playlist(&pl).await {
            for ch in channels {
                all.push(LiveChannelItem {
                    id: ch.id,
                    name: ch.name,
                    group: ch.group,
                    logo: ch.logo,
                    stream_url: ch.stream_url,
                    playlist: pl.clone(),
                });
            }
        }
    }
    Ok(all)
}

#[tauri::command]
async fn add_tv_playlist(url: String) -> Result<usize, String> {
    let trimmed = url.trim().to_string();
    if trimmed.is_empty() {
        return Err("Playlist URL cannot be empty".to_string());
    }
    let parser = M3UParser::new();
    let channels: Vec<Channel> = parser
        .fetch_playlist(&trimmed)
        .await
        .map_err(|e| format!("Failed to fetch M3U playlist: {e}"))?;
    let count = channels.len();

    let mut playlists = load_tv_playlists();
    if !playlists.iter().any(|x: &String| x.as_str() == trimmed.as_str()) {
        playlists.push(trimmed);
        if let Some(path) = config::tv_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(&playlists) {
                let _ = std::fs::write(path, json);
            }
        }
    }
    Ok(count)
}

/// Built-in/default player name for this target ("builtin" on both
/// Android and Desktop WebView player).
fn builtin_player_name() -> String {
    "builtin".to_string()
}

/// Normalize legacy or platform-mismatched player values cleanly.
fn normalize_default_player(value: &str) -> String {
    #[cfg(target_os = "android")]
    {
        let _ = value;
        return "builtin".to_string();
    }
    #[cfg(not(target_os = "android"))]
    match value.to_ascii_lowercase().as_str() {
        "builtin" => "builtin".to_string(),
        "mpv" => "mpv".to_string(),
        "vlc" => "vlc".to_string(),
        _ => "mpv".to_string(),
    }
}

#[tauri::command]
async fn get_settings(app: tauri::AppHandle) -> Result<UiSettings, String> {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(not(target_os = "android"))]
        let cfg = {
            let current = config::load();
            if !current.external_default_migrated {
                config::update(|c| {
                    // PC stable rule: default external MPV/VLC (backend
                    // falls back to whichever is detected); a deliberate
                    // mpv/vlc choice is kept, forced-builtin is undone.
                    if !matches!(c.default_player.as_deref(), Some("mpv") | Some("vlc")) {
                        c.default_player = Some("mpv".to_string());
                    }
                    c.builtin_default_migrated = true;
                    c.external_default_migrated = true;
                })
            } else {
                current
            }
        };
        #[cfg(target_os = "android")]
        let cfg = config::load();

        #[cfg(target_os = "android")]
        let detected: Vec<String> = {
            let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
            let res: Result<serde_json::Value, _> = handle.0.run_mobile_plugin("detectPlayers", ());
            let found: Vec<String> = res
                .ok()
                .and_then(|v: serde_json::Value| {
                    v.get("players")
                        .and_then(|p: &serde_json::Value| p.as_array())
                        .cloned()
                })
                .map(|arr: Vec<serde_json::Value>| {
                    arr.into_iter()
                        .filter_map(|x: serde_json::Value| x.as_str().map(|s: &str| s.to_string()))
                        .filter(|s| s == "builtin")
                        .collect()
                })
                .unwrap_or_default();
            if found.is_empty() {
                vec!["builtin".to_string()]
            } else {
                found
            }
        };

        #[cfg(not(target_os = "android"))]
        let detected: Vec<String> = {
            let _ = app;
            let mut found = player::detect();
            if found.is_empty() {
                player::clear_cached_player_executables();
                found = player::detect();
            }
            let mut players: Vec<String> = Vec::new();
            for k in found {
                match k {
                    PlayerKind::Mpv => players.push("mpv".to_string()),
                    PlayerKind::Vlc => players.push("vlc".to_string()),
                    _ => {}
                }
            }
            players.push("builtin".to_string());
            players
        };

        let dl_dir = playora_core::service::resolve_download_dir(
            cfg.download_dir.as_deref().map(PathBuf::from).as_deref(),
        );
        #[cfg(target_os = "android")]
        let fallback_player = builtin_player_name();
        #[cfg(not(target_os = "android"))]
        let fallback_player = "mpv".to_string();

        UiSettings {
            default_player: cfg
                .default_player
                .map(|p| normalize_default_player(&p))
                .unwrap_or(fallback_player),
            active_provider: cfg.active_provider.cache_key().to_string(),
            download_dir: dl_dir.to_string_lossy().into_owned(),
            detected_players: detected,
            tv_playlists: load_tv_playlists(),
            auto_update: cfg.auto_update,
            last_update_check: cfg.last_update_check,
            auto_switch: cfg.auto_switch,
            provider_toggles: [
                ("moviesdrive".to_string(), cfg.moviesdrive_enabled),
                ("hdhub4u".to_string(), cfg.hdhub4u_enabled),
                ("uhdmovies".to_string(), cfg.uhdmovies_enabled),
                ("bollyflix".to_string(), cfg.bollyflix_enabled),
            ]
            .into_iter()
            .collect(),
        }
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn save_settings(
    default_player: String,
    active_provider: String,
    download_dir: Option<String>,
    auto_switch: Option<bool>,
    provider_toggles: Option<std::collections::HashMap<String, bool>>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        config::update(|cfg| {
            cfg.default_player = Some(normalize_default_player(&default_player));
            if let Some(kind) = ProviderKind::parse(&active_provider) {
                cfg.active_provider = kind;
            }
            if let Some(dir) = download_dir {
                let trimmed = dir.trim().to_string();
                cfg.download_dir = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
            }
            if let Some(auto) = auto_switch {
                cfg.auto_switch = auto;
            }
            if let Some(toggles) = provider_toggles {
                if let Some(v) = toggles.get("moviesdrive") {
                    cfg.moviesdrive_enabled = *v;
                }
                if let Some(v) = toggles.get("hdhub4u") {
                    cfg.hdhub4u_enabled = *v;
                }
                if let Some(v) = toggles.get("uhdmovies") {
                    cfg.uhdmovies_enabled = *v;
                }
                if let Some(v) = toggles.get("bollyflix") {
                    cfg.bollyflix_enabled = *v;
                }
            }
        });
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn save_watch_progress(
    provider: String,
    subject_id: String,
    season: usize,
    episode: usize,
    position_seconds: u64,
    duration_seconds: u64,
    title: Option<String>,
) -> Result<(), String> {
    if subject_id.is_empty() || provider == "live" {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let kind = parse_provider(Some(&provider));
        let mut hist = HistoryManager::new();
        if let Some(existing) = hist
            .get_item(
                kind.cache_key(),
                &subject_id,
                season,
                episode,
                title.as_deref(),
            )
            .cloned()
        {
            let dur_opt = if duration_seconds > 0 {
                Some(duration_seconds)
            } else {
                existing.duration_seconds
            };
            let completed = dur_opt.is_some_and(|d| d > 0 && position_seconds as f64 >= d as f64 * 0.9);
            hist.update_progress(existing, position_seconds, dur_opt, completed);
            hist.save();
        } else {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let dur_opt = if duration_seconds > 0 {
                Some(duration_seconds)
            } else {
                None
            };
            let completed = dur_opt.is_some_and(|d| d > 0 && position_seconds as f64 >= d as f64 * 0.9);
            let entry = WatchHistoryItem {
                provider: kind.cache_key().to_string(),
                subject_id: subject_id.clone(),
                title: title.filter(|t| !t.trim().is_empty()).unwrap_or(subject_id),
                cover_url: None,
                stype: if season > 0 || episode > 0 { 2 } else { 1 },
                release_year: String::new(),
                season,
                episode,
                timestamp: now,
                duration_seconds: dur_opt,
                progress_seconds: position_seconds,
                completed,
                stream_filename: None,
            };
            hist.update_progress(entry, position_seconds, dur_opt, completed);
            hist.save();
        }
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerPrefs {
    #[serde(rename = "quality", alias = "player_quality")]
    pub player_quality: String,
    pub captions_enabled: bool,
    pub caption_theme: String,
    pub caption_size: u32,
    /// Preferred subtitle language ("hi", "en", …). Empty = no
    /// preference yet. New field — `default` so old saved prefs
    /// (which lack it) still parse.
    #[serde(default)]
    pub caption_language: String,
    #[serde(rename = "brightness", alias = "player_brightness")]
    pub player_brightness: f32,
    #[serde(rename = "volume", alias = "player_volume")]
    pub player_volume: f32,
    #[serde(rename = "speed", alias = "playback_speed")]
    pub playback_speed: f32,
    /// Aspect/fit preference: "fit" | "zoom" | "fill".
    #[serde(default = "default_aspect")]
    pub aspect: String,
    pub auto_next: bool,
    #[serde(rename = "volume_boost_pct", default = "default_volume_boost_pct")]
    pub volume_boost_pct: u32,
    #[serde(rename = "builtin_player_custom", default)]
    pub builtin_player_custom: String,
}

fn default_aspect() -> String {
    "fit".to_string()
}

fn default_volume_boost_pct() -> u32 {
    100
}

impl Default for PlayerPrefs {
    fn default() -> Self {
        Self {
            player_quality: "auto".to_string(),
            captions_enabled: true,
            caption_theme: "default".to_string(),
            caption_size: 100,
            caption_language: String::new(),
            player_brightness: -1.0,
            player_volume: 1.0,
            playback_speed: 1.0,
            aspect: default_aspect(),
            auto_next: true,
            volume_boost_pct: 100,
            builtin_player_custom: String::new(),
        }
    }
}

#[tauri::command]
async fn get_player_prefs() -> Result<PlayerPrefs, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let cfg = config::load();
        PlayerPrefs {
            player_quality: cfg.player_quality,
            captions_enabled: cfg.captions_enabled,
            caption_theme: cfg.caption_theme,
            caption_size: cfg.caption_size,
            caption_language: cfg.caption_language,
            // 1.0 was the old default and there is no brightness setting in
            // the UI, so a saved 1.0 was never user-chosen — it forced every
            // playback to full brightness. Treat it as system default.
            player_brightness: if cfg.player_brightness >= 1.0 {
                -1.0
            } else {
                cfg.player_brightness
            },
            player_volume: cfg.player_volume,
            playback_speed: cfg.playback_speed,
            aspect: cfg.player_aspect,
            auto_next: cfg.auto_next,
            volume_boost_pct: cfg.volume_boost_pct.clamp(100, 200),
            builtin_player_custom: cfg.builtin_player_custom,
        }
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

#[tauri::command]
async fn save_player_prefs(prefs: PlayerPrefs) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        config::update(|cfg| {
            cfg.player_quality = prefs.player_quality;
            cfg.captions_enabled = prefs.captions_enabled;
            cfg.caption_theme = prefs.caption_theme;
            cfg.caption_size = prefs.caption_size.clamp(50, 200);
            cfg.caption_language = prefs.caption_language;
            cfg.player_brightness = if prefs.player_brightness < 0.0 {
                -1.0
            } else {
                prefs.player_brightness.clamp(0.02, 1.0)
            };
            cfg.player_volume = prefs.player_volume.clamp(0.0, 1.5);
            cfg.playback_speed = prefs.playback_speed.clamp(0.25, 4.0);
            cfg.player_aspect = match prefs.aspect.as_str() {
                "zoom" | "fill" => prefs.aspect,
                _ => "fit".to_string(),
            };
            cfg.auto_next = prefs.auto_next;
            cfg.volume_boost_pct = prefs.volume_boost_pct.clamp(100, 200);
            cfg.builtin_player_custom = prefs.builtin_player_custom;
        });
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

/// Wi-Fi-only gate for in-app torrent streaming (the backend cannot see
/// the network type — only Kotlin can). Android asks the PlayerPlugin;
/// desktop has no metered-mobile concept here, so it is always Wi-Fi.
/// Returns Result (every async Tauri command must — see AGENTS.md).
#[tauri::command]
async fn is_wifi_connected(app: tauri::AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
        let res: Result<serde_json::Value, _> = handle.0.run_mobile_plugin("isWifiConnected", ());
        match res {
            Ok(v) => Ok(v
                .get("wifi")
                .and_then(|x: &serde_json::Value| x.as_bool())
                .unwrap_or(false)),
            Err(e) => Err(format!("Could not check Wi-Fi: {e}")),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(true)
    }
}

/// Network type for the large-file mobile-data warning: "wifi",
/// "cellular", or "unknown" (UI must not block on unknown). Desktop
/// is always "wifi". Async commands return Result (AGENTS.md).
#[tauri::command]
async fn get_network_type(app: tauri::AppHandle) -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
        let res: Result<serde_json::Value, _> = handle.0.run_mobile_plugin("getNetworkType", ());
        match res {
            Ok(v) => Ok(v
                .get("type")
                .and_then(|x: &serde_json::Value| x.as_str())
                .unwrap_or("unknown")
                .to_string()),
            Err(_) => Ok("unknown".to_string()),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok("wifi".to_string())
    }
}

#[derive(Serialize)]
pub struct PlayerState {
    pub position_seconds: u64,
    /// Real media length from the player (0 = unknown yet). Saved with
    /// progress so Continue Watching has a duration to measure against.
    pub duration_seconds: u64,
    pub next_requested: bool,
    pub prev_requested: bool,
    pub ended: bool,
    /// Android player activity destroyed (backed out / next / prev).
    /// Desktop: always false (session end is reported via `ended`).
    pub closed: bool,
    /// "Up next" countdown running — keep polling for next_requested.
    pub auto_next_pending: bool,
    /// Android: current source failed (HTTP 403/404/410/5xx,
    /// network, decoder, ...). The player stays open showing
    /// "Trying another source…"; the frontend auto-falls back and
    /// swaps via a fresh launch, or reports all-fail through
    /// episode_load_failed. Not consumed on read — dedupe by
    /// playback_error_seq. Desktop: always false/None/0.
    pub playback_failed: bool,
    pub playback_error_code: Option<String>,
    pub playback_error_seq: u64,
    /// In-player prefs as the native Android player last reported
    /// them. Desktop returns the defaults below — the desktop player
    /// persists its own changes straight into the shared prefs via
    /// onUpdatePrefs, so the frontend must only apply these on
    /// Android, never let them overwrite desktop values.
    pub speed: f32,
    pub captions_enabled: bool,
    pub caption_theme: String,
    pub quality: String,
    pub brightness: f32,
    pub aspect: String,
}

/// Frontend all-fail report for the in-player episode swap /
/// source fallback: the Android player stays open and shows a
/// plain-words card with Retry / Stay here instead of closing.
/// Desktop has no such overlay — no-op.
#[tauri::command]
async fn episode_load_failed(app: tauri::AppHandle, message: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let handle = app.state::<AndroidPlayerHandle<tauri::Wry>>();
        let payload = serde_json::json!({ "message": message });
        let res: Result<(), _> = handle.0.run_mobile_plugin("episodeLoadFailed", payload);
        res.map_err(|e| format!("Could not report episode load failure: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        let _ = message;
        Ok(())
    }
}

#[tauri::command]
async fn get_player_state(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<PlayerState, String> {
    #[cfg(target_os = "android")]
    {
        let _ = state;
        let app_clone = app.clone();
        return tauri::async_runtime::spawn_blocking(move || {
            let handle = app_clone.state::<AndroidPlayerHandle<tauri::Wry>>();
            let res: Result<serde_json::Value, _> = handle.0.run_mobile_plugin("getPlayerState", ());
            match res {
                Ok(v) => PlayerState {
                    position_seconds: v
                        .get("positionSeconds")
                        .and_then(|x: &serde_json::Value| x.as_u64())
                        .unwrap_or(0),
                    duration_seconds: v
                        .get("durationSeconds")
                        .and_then(|x: &serde_json::Value| x.as_u64())
                        .unwrap_or(0),
                    next_requested: v
                        .get("nextRequested")
                        .and_then(|x: &serde_json::Value| x.as_bool())
                        .unwrap_or(false),
                    prev_requested: v
                        .get("prevRequested")
                        .and_then(|x: &serde_json::Value| x.as_bool())
                        .unwrap_or(false),
                    ended: v
                        .get("ended")
                        .and_then(|x: &serde_json::Value| x.as_bool())
                        .unwrap_or(false),
                    closed: v
                        .get("closed")
                        .and_then(|x: &serde_json::Value| x.as_bool())
                        .unwrap_or(false),
                    auto_next_pending: v
                        .get("autoNextPending")
                        .and_then(|x: &serde_json::Value| x.as_bool())
                        .unwrap_or(false),
                    playback_failed: v
                        .get("playbackFailed")
                        .and_then(|x: &serde_json::Value| x.as_bool())
                        .unwrap_or(false),
                    playback_error_code: v
                        .get("playbackErrorCode")
                        .and_then(|x: &serde_json::Value| x.as_str())
                        .map(|x| x.to_string()),
                    playback_error_seq: v
                        .get("playbackErrorSeq")
                        .and_then(|x: &serde_json::Value| x.as_u64())
                        .unwrap_or(0),
                    speed: v
                        .get("speed")
                        .and_then(|x: &serde_json::Value| x.as_f64())
                        .map(|x| x as f32)
                        .unwrap_or(1.0),
                    captions_enabled: v
                        .get("captionsEnabled")
                        .and_then(|x: &serde_json::Value| x.as_bool())
                        .unwrap_or(true),
                    caption_theme: v
                        .get("captionTheme")
                        .and_then(|x: &serde_json::Value| x.as_str())
                        .unwrap_or("default")
                        .to_string(),
                    quality: v
                        .get("quality")
                        .and_then(|x: &serde_json::Value| x.as_str())
                        .unwrap_or("auto")
                        .to_string(),
                    brightness: v
                        .get("brightness")
                        .and_then(|x: &serde_json::Value| x.as_f64())
                        .map(|x| x as f32)
                        .unwrap_or(-1.0),
                    aspect: v
                        .get("aspect")
                        .and_then(|x: &serde_json::Value| x.as_str())
                        .unwrap_or("fit")
                        .to_string(),
                },
                Err(_) => PlayerState {
                    position_seconds: 0,
                    duration_seconds: 0,
                    next_requested: false,
                    prev_requested: false,
                    ended: false,
                    closed: false,
                    auto_next_pending: false,
                    playback_failed: false,
                    playback_error_code: None,
                    playback_error_seq: 0,
                    speed: 1.0,
                    captions_enabled: true,
                    caption_theme: "default".to_string(),
                    quality: "auto".to_string(),
                    brightness: -1.0,
                    aspect: "fit".to_string(),
                },
            }
        })
        .await
        .map_err(|e| format!("Task failed: {e}"));
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        let snapshot_info = {
            let Ok(mut guard) = state.desktop_player.lock() else {
                return Ok(PlayerState {
                    position_seconds: 0,
                    duration_seconds: 0,
                    next_requested: false,
                    prev_requested: false,
                    ended: false,
                    closed: false,
                    auto_next_pending: false,
                    playback_failed: false,
                    playback_error_code: None,
                    playback_error_seq: 0,
                    speed: 1.0,
                    captions_enabled: true,
                    caption_theme: "default".to_string(),
                    quality: "auto".to_string(),
                    brightness: -1.0,
                    aspect: "fit".to_string(),
                });
            };
            let Some(sess) = guard.as_mut() else {
                return Ok(PlayerState {
                    position_seconds: 0,
                    duration_seconds: 0,
                    next_requested: false,
                    prev_requested: false,
                    ended: false,
                    closed: false,
                    auto_next_pending: false,
                    playback_failed: false,
                    playback_error_code: None,
                    playback_error_seq: 0,
                    speed: 1.0,
                    captions_enabled: true,
                    caption_theme: "default".to_string(),
                    quality: "auto".to_string(),
                    brightness: -1.0,
                    aspect: "fit".to_string(),
                });
            };
            let next_req = sess.next_requested;
            sess.next_requested = false;
            (
                sess.running,
                sess.ipc_endpoint.clone(),
                sess.bundled_mpv,
                sess.state_file.clone(),
                sess.last_position,
                sess.last_duration,
                next_req,
                sess.ended,
            )
        };

        let (running, ipc_endpoint, bundled_mpv, state_file, mut pos, mut dur, next_requested, ended) =
            snapshot_info;

        if running {
            let (new_pos, new_dur) = tauri::async_runtime::spawn_blocking(move || {
                let mut p = pos;
                let mut d = dur;
                if let Some(ref endpoint) = ipc_endpoint {
                    if let Ok(snap) = mpv_ipc::snapshot(endpoint, bundled_mpv) {
                        if snap.position_seconds > 0.0 {
                            p = snap.position_seconds as u64;
                        }
                        if snap.duration_seconds > 0.0 {
                            d = snap.duration_seconds as u64;
                        }
                    }
                }
                if let Some(ref sf) = state_file {
                    if let Ok(raw) = std::fs::read_to_string(sf) {
                        if let Ok(st) =
                            serde_json::from_str::<playora_core::history::PendingPlaybackState>(&raw)
                        {
                            p = st.progress_seconds;
                            if let Some(sd) = st.duration_seconds.filter(|&sd| sd > 0) {
                                d = sd;
                            }
                        }
                    }
                }
                (p, d)
            })
            .await
            .map_err(|e| format!("Task failed: {e}"))?;

            pos = new_pos;
            dur = new_dur;
            if let Ok(mut guard) = state.desktop_player.lock() {
                if let Some(sess) = guard.as_mut() {
                    sess.last_position = pos;
                    sess.last_duration = dur;
                }
            }
        }

        Ok(PlayerState {
            position_seconds: pos,
            duration_seconds: dur,
            next_requested,
            prev_requested: false,
            ended,
            closed: false,
            auto_next_pending: false,
            playback_failed: false,
            playback_error_code: None,
            playback_error_seq: 0,
            // Desktop reports defaults: the desktop player persists
            // its own changes via onUpdatePrefs, and the frontend
            // only applies these fields on Android.
            speed: 1.0,
            captions_enabled: true,
            caption_theme: "default".to_string(),
            quality: "auto".to_string(),
            brightness: -1.0,
            aspect: "fit".to_string(),
        })
    }
}

/// Desktop embedded-player track list (real mpv track-list via IPC).
#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn get_desktop_tracks(
    state: State<'_, AppState>,
) -> Result<mpv_ipc::DesktopPlayerTracks, String> {
    let info = {
        let Ok(guard) = state.desktop_player.lock() else {
            return Ok(mpv_ipc::DesktopPlayerTracks::idle(false));
        };
        let Some(sess) = guard.as_ref() else {
            return Ok(mpv_ipc::DesktopPlayerTracks::idle(false));
        };
        if !sess.running {
            return Ok(mpv_ipc::DesktopPlayerTracks::idle(sess.bundled_mpv));
        }
        (sess.bundled_mpv, sess.ipc_endpoint.clone())
    };
    let (bundled_mpv, endpoint_opt) = info;
    match endpoint_opt {
        Some(endpoint) => tauri::async_runtime::spawn_blocking(move || {
            mpv_ipc::snapshot(&endpoint, bundled_mpv)
                .unwrap_or_else(|_| mpv_ipc::DesktopPlayerTracks::idle(bundled_mpv))
        })
        .await
        .map_err(|e| format!("Task failed: {e}")),
        None => Ok(mpv_ipc::DesktopPlayerTracks::idle(bundled_mpv)),
    }
}

/// Android stub: its built-in player has its own track picker, and the
/// mpv IPC module is not compiled into the APK at all.
#[cfg(target_os = "android")]
#[tauri::command]
async fn get_desktop_tracks(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let _ = state;
    Ok(serde_json::json!({
        "running": false, "bundled": false, "audio": [], "subtitles": [],
        "position_seconds": 0.0, "duration_seconds": 0.0,
        "paused": false, "volume": 100.0
    }))
}

/// Drive the desktop mpv over IPC from our UI.
/// action: "set-audio" | "set-subtitle" (value = track id, -1 = off for
/// subtitles) | "toggle-pause" | "seek" (value = relative seconds) |
/// "volume" (value = 0-150) | "volume-up" | "volume-down".
#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn desktop_player_control(
    state: State<'_, AppState>,
    action: String,
    value: Option<f64>,
) -> Result<(), String> {
    let endpoint = {
        let guard = state
            .desktop_player
            .lock()
            .map_err(|_| "player state unavailable".to_string())?;
        let sess = guard
            .as_ref()
            .filter(|s| s.running)
            .ok_or_else(|| "No desktop playback running".to_string())?;
        sess.ipc_endpoint
            .clone()
            .ok_or_else(|| "Player has no IPC channel (VLC)".to_string())?
    };
    tauri::async_runtime::spawn_blocking(move || {
        match action.as_str() {
            "set-audio" => {
                let id = value.ok_or("track id required")? as i64;
                mpv_ipc::set_property(&endpoint, "aid", serde_json::json!(id))?;
            }
            "set-subtitle" => {
                let id = value.ok_or("track id required")? as i64;
                if id < 0 {
                    mpv_ipc::set_property(&endpoint, "sid", serde_json::json!("no"))?;
                } else {
                    mpv_ipc::set_property(&endpoint, "sid", serde_json::json!(id))?;
                    mpv_ipc::set_property(&endpoint, "sub-visibility", serde_json::json!(true))?;
                }
            }
            "toggle-pause" => {
                mpv_ipc::command(&endpoint, serde_json::json!(["cycle", "pause"]))?;
            }
            "seek" => {
                let secs = value.ok_or("seek seconds required")?;
                mpv_ipc::command(&endpoint, serde_json::json!(["seek", secs, "relative"]))?;
            }
            "volume" => {
                let vol = value.ok_or("volume required")?.clamp(0.0, 150.0);
                mpv_ipc::set_property(&endpoint, "volume", serde_json::json!(vol))?;
            }
            "volume-up" | "volume-down" => {
                let delta = if action == "volume-up" { 5.0 } else { -5.0 };
                let current = mpv_ipc::get_property(&endpoint, "volume")
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(100.0);
                mpv_ipc::set_property(
                    &endpoint,
                    "volume",
                    serde_json::json!((current + delta).clamp(0.0, 150.0)),
                )?;
            }
            other => return Err(format!("Unknown desktop player action: {other}")),
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

#[cfg(target_os = "android")]
#[tauri::command]
async fn desktop_player_control(
    state: State<'_, AppState>,
    action: String,
    value: Option<f64>,
) -> Result<(), String> {
    let _ = (state, action, value);
    Err("Desktop player control is not available on Android".to_string())
}

/// In-window desktop video (Linux/X11 only): create or reuse the X11
/// child window mpv draws into, over the frontend video viewport.
/// Returns the child XID. Any error means embedding is unavailable
/// (Wayland, geometry mismatch, no X11) and the frontend falls back
/// to the separate mpv window — never a hard failure.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[tauri::command]
fn prepare_video_embed(
    app: tauri::AppHandle,
    rect: xembed::ViewportRect,
) -> Result<u64, String> {
    xembed::prepare(&app, rect)
}

/// Move/resize the embedded video window over the viewport, and map
/// or unmap it (hidden while scrolled out of view; audio continues).
#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[tauri::command]
fn set_video_viewport(rect: xembed::ViewportRect, visible: bool) -> Result<(), String> {
    xembed::set_rect(rect, visible)
}

/// Destroy the embedded video window (detail closed / playback failed).
#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[tauri::command]
fn destroy_video_embed() {
    xembed::destroy()
}

// Other platforms have no X11 window to embed into: the same commands
// exist so the frontend needs no platform check — they just refuse,
// and playback falls back to a separate mpv window.
#[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
#[tauri::command]
fn prepare_video_embed(rect: serde_json::Value) -> Result<u64, String> {
    let _ = rect;
    Err("In-window video is only available on Linux (X11)".to_string())
}

#[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
#[tauri::command]
fn set_video_viewport(rect: serde_json::Value, visible: bool) -> Result<(), String> {
    let _ = (rect, visible);
    Err("In-window video is only available on Linux (X11)".to_string())
}

#[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
#[tauri::command]
fn destroy_video_embed() {}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[tauri::command]
fn builtin_mpv_state() -> mpv_embed::BuiltinMpvState {
    mpv_embed::get_state()
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[tauri::command]
fn builtin_mpv_command(action: String, value: Option<serde_json::Value>) -> Result<(), String> {
    mpv_embed::command(&action, value)
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[tauri::command]
fn builtin_mpv_stop(app: tauri::AppHandle) -> Result<(), String> {
    mpv_embed::stop(&app)
}

#[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
#[tauri::command]
fn builtin_mpv_state() -> serde_json::Value {
    serde_json::json!({ "available": false, "active": false })
}

#[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
#[tauri::command]
fn builtin_mpv_command(action: String, value: Option<serde_json::Value>) -> Result<(), String> {
    let _ = (action, value);
    Err("libmpv embed is only available on Linux".to_string())
}

#[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
#[tauri::command]
fn builtin_mpv_stop() -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "android")]
fn init_android_player_plugin<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("android-player")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.moviebox.gui", "PlayerPlugin")?;
            app.manage(AndroidPlayerHandle(handle));
            Ok(())
        })
        .build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = AppState {
        service: Arc::new(PlayoraService::new()),
        downloads: Arc::new(Mutex::new(Vec::new())),
        download_controls: Arc::new(Mutex::new(HashMap::new())),
        proxy: Arc::new(Mutex::new(None)),
        torrent_stream: Arc::new(Mutex::new(None)),
        #[cfg(not(target_os = "android"))]
        desktop_player: Arc::new(std::sync::Mutex::new(None)),
    };

    let builder = tauri::Builder::default().manage(state).setup(|app| {
        #[cfg(target_os = "android")]
        {
            // The download notification's action button reaches Rust
            // through JNI (see the DownloadActionBridge export) — it
            // needs the AppHandle, so keep one here.
            let _ = NOTIFICATION_APP_HANDLE.set(app.handle().clone());
            // Move already-downloaded files from the old public
            // Download/MovieBox folder to Download/Playora (rename,
            // not copy — nothing is lost or duplicated).
            migrate_public_download_folder();
            if let Ok(data_dir) = app.path().app_data_dir() {
                let _ = std::fs::create_dir_all::<&PathBuf>(&data_dir);
                let cfg_dir = data_dir.join("config");
                let dl_dir = data_dir.join("downloads");
                let _ = std::fs::create_dir_all(&cfg_dir);
                let _ = std::fs::create_dir_all(&dl_dir);
                unsafe {
                    std::env::set_var("MOVIEBOX_CONFIG_DIR", &cfg_dir);
                    std::env::set_var("MOVIEBOX_DATA_DIR", &data_dir);
                }
                config::update(|cfg| {
                    if cfg.download_dir.is_none() {
                        cfg.download_dir = Some(dl_dir.to_string_lossy().into_owned());
                    }
                });
            }
            if let Ok(cache_dir) = app.path().app_cache_dir() {
                let _ = std::fs::create_dir_all(&cache_dir);
                unsafe {
                    std::env::set_var("MOVIEBOX_CACHE_DIR", &cache_dir);
                }
            }
        }
        #[cfg(not(target_os = "android"))]
        let _ = app;
        Ok(())
    });

    #[cfg(target_os = "android")]
    let builder = builder.plugin(init_android_player_plugin());

    builder
        .invoke_handler(tauri::generate_handler![
            search_media,
            get_merged_browse_catalog,
            get_media_details,
            get_episode_streams,
            get_source_health,
            find_alternatives,
            set_provider_pin,
            clear_provider_pin,
            get_provider_pin,
            play_media,
            get_addons,
            install_addon_preset,
            remove_addon,
            open_magnet,
            open_external_url,
            save_watch_progress,
            start_download,
            pause_download,
            retry_download,
            delete_download,
            get_downloads,
            get_downloaded_library,
            delete_local_file,
            open_in_folder,
            get_history,
            remove_history_item,
            clear_history,
            get_favorites,
            toggle_favorite,
            get_live_channels,
            add_tv_playlist,
            get_settings,
            save_settings,
            get_player_prefs,
            save_player_prefs,
            get_player_state,
            episode_load_failed,
            get_desktop_tracks,
            desktop_player_control,
            prepare_video_embed,
            set_video_viewport,
            destroy_video_embed,
            builtin_mpv_state,
            builtin_mpv_command,
            builtin_mpv_stop,
            app_update::check_app_update,
            app_update::download_app_update,
            app_update::install_app_update,
            app_update::open_install_settings,
            app_update::get_update_settings,
            app_update::save_update_settings,
            torrent_stream::start_torrent_stream,
            torrent_stream::stop_torrent_stream,
            torrent_stream::get_torrent_stream_status,
            preview_channel::get_preview_token,
            preview_channel::save_preview_token,
            preview_channel::clear_preview_token,
            preview_channel::check_preview_build,
            preview_channel::download_preview_build,
            is_wifi_connected,
            get_network_type,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod delete_contract_tests {
    use super::download_artifacts;

    #[test]
    fn artifacts_found_by_actual_filename() {
        let dir = std::env::temp_dir().join(format!("playora-delete-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".Show - S01E01.torrent-part")).unwrap();
        for name in [
            "Show - S01E01.mkv",
            "Show - S01E01.mp4.part",
            "Show - S01E01.mp4.part.json",
            "Show - S01E01.srt",
            "Other - S01E01.mkv",
            "Show - S01E02.mkv",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let dest = dir.join("Show - S01E01.mp4");
        let artifacts = download_artifacts(&dest, None);
        let names: Vec<String> = artifacts
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        for expected in [
            "Show - S01E01.mp4",
            "Show - S01E01.mkv",
            "Show - S01E01.mp4.part",
            "Show - S01E01.mp4.part.json",
            "Show - S01E01.srt",
            ".Show - S01E01.torrent-part",
        ] {
            assert!(names.iter().any(|n| n == expected), "{names:?}");
        }
        assert!(!names.iter().any(|n| n.starts_with("Other")));
        assert!(!names.iter().any(|n| n.contains("S01E02")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
