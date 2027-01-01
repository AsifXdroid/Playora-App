use crate::providers::addons::models::{InstalledAddon, strip_legacy_debrid_segment};
use crate::providers::models::ProviderKind;
use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub auto_update: bool,
    pub last_update_check: u64,
    pub active_mode: String,
    pub active_provider: ProviderKind,
    pub active_theme: String,
    pub moviebox_enabled: bool,
    pub fourkhdhub_enabled: bool,
    pub dramachi_enabled: bool,
    #[serde(default = "default_true")]
    pub moviesdrive_enabled: bool,
    #[serde(default = "default_true")]
    pub hdhub4u_enabled: bool,
    #[serde(default = "default_true")]
    pub uhdmovies_enabled: bool,
    #[serde(default = "default_true")]
    pub bollyflix_enabled: bool,
    pub bdix_circleftp_enabled: bool,
    pub bdix_dhakaflix_enabled: bool,
    pub bdix_probed: bool,
    pub streaming_enabled: bool,
    pub tv_enabled: bool,
    pub addons_enabled: bool,
    /// One-time migration: `addons_enabled` shipped defaulting to false
    /// with no Settings toggle, so source search never asked Torrentio
    /// even though the addon itself was installed and enabled. Existing
    /// configs are corrected to enabled exactly once; after that the
    /// user's own setting sticks.
    pub addons_default_migrated: bool,
    /// First-run Torrentio auto-install already done (see `load_addons`).
    /// Once true, Torrentio is never re-seeded — so removing it via the
    /// Settings toggle sticks. Default false for fresh and old configs.
    pub torrentio_seeded: bool,
    pub peerflix_seeded: bool,
    pub meteor_seeded: bool,
    pub torrentsdb_seeded: bool,
    pub builtin_default_migrated: bool,
    /// One-time migration back to external default on PC (stable rule:
    /// inbuilt player crashes there; MPV/VLC default, choice kept).
    pub external_default_migrated: bool,
    pub default_player: Option<String>,
    pub player_quality: String,
    pub captions_enabled: bool,
    pub caption_theme: String,
    pub caption_size: u32,
    /// Preferred subtitle language, as a normalised code ("hi", "en",
    /// …) — empty = no preference yet, first subtitle wins. The
    /// frontend remembers the language of the subtitle the user last
    /// picked, so the next title opens with the same language instead
    /// of always taking the first subtitle in the list.
    pub caption_language: String,
    pub player_brightness: f32,
    pub player_volume: f32,
    pub playback_speed: f32,
    /// Preferred aspect/fit mode: "fit" | "zoom" | "fill".
    pub player_aspect: String,
    pub auto_next: bool,
    /// Desktop built-in player volume boost (100 = off, up to 200).
    /// Android keeps its own SharedPreferences copy; this is the
    /// shared pref the WebView player reads and writes.
    pub volume_boost_pct: u32,
    /// Desktop built-in player customisation (accent, surface, seek
    /// step, filters, caption style…) as JSON. One shared prefs store
    /// instead of the player's own localStorage key, so it syncs with
    /// Settings like every other player pref. Empty = defaults.
    pub builtin_player_custom: String,
    /// Automatic provider switching (design Part 3 §5): when true, a
    /// preview-only / no-streams title is retried on the next provider in
    /// the §2 order instead of dead-ending. Default ON.
    pub auto_switch: bool,
    #[serde(default = "default_true")]
    pub treat_5g_as_unlimited: bool,
    /// Per-title provider pins ("Always use X for this title"), keyed by
    /// normalised title + year + type — see `providers::matcher::pin_key`.
    /// A pin is a preference, not a lock: if the pinned provider has no
    /// playable copy, the normal §2 order runs.
    pub provider_pins: HashMap<String, ProviderKind>,
    /// Optional user-configured TMDB v3 API key or v4 Read Access Token.
    pub tmdb_api_key: Option<String>,
    /// Optional user-configured Wyzie Subs API key (`sub.wyzie.io`).
    pub wyzie_api_key: Option<String>,
    /// Optional BYO Debrid provider name (`realdebrid`, `torbox`, `alldebrid`).
    pub debrid_provider: Option<String>,
    /// Optional BYO Debrid API key.
    pub debrid_api_key: Option<String>,
    /// Overridable base URLs per provider key so rotated domains don't need a recompile.
    pub provider_endpoints: HashMap<String, String>,
    pub download_dir: Option<String>,
    pub vlc_path: Option<String>,
    pub mpv_path: Option<String>,
    pub iina_path: Option<String>,
}
fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_update: true,
            last_update_check: 0,
            active_mode: "streaming".to_string(),
            active_provider: ProviderKind::MovieBox,
            active_theme: String::new(),
            moviebox_enabled: true,
            fourkhdhub_enabled: true,
            dramachi_enabled: true,
            moviesdrive_enabled: true,
            hdhub4u_enabled: true,
            uhdmovies_enabled: true,
            bollyflix_enabled: true,
            bdix_circleftp_enabled: false,
            bdix_dhakaflix_enabled: false,
            bdix_probed: false,
            streaming_enabled: true,
            tv_enabled: true,
            addons_enabled: true,
            addons_default_migrated: false,
            torrentio_seeded: false,
            peerflix_seeded: false,
            meteor_seeded: false,
            torrentsdb_seeded: false,
            builtin_default_migrated: false,
            external_default_migrated: false,
            default_player: None,
            player_quality: "auto".to_string(),
            captions_enabled: true,
            caption_theme: "default".to_string(),
            caption_size: 100,
            caption_language: String::new(),
            player_brightness: -1.0, // -1 = system brightness
            player_volume: 1.0,
            playback_speed: 1.0,
            player_aspect: "fit".to_string(),
            auto_next: true,
            volume_boost_pct: 100,
            builtin_player_custom: String::new(),
            auto_switch: true,
            treat_5g_as_unlimited: true,
            provider_pins: HashMap::new(),
            tmdb_api_key: None,
            wyzie_api_key: None,
            debrid_provider: None,
            debrid_api_key: None,
            provider_endpoints: HashMap::new(),
            download_dir: None,
            vlc_path: None,
            mpv_path: None,
            iina_path: None,
        }
    }
}

pub const APP_NAME: &str = "playora";

impl Config {
    /// Returns a user/remote-overridden base URL for `provider_key` if configured,
    /// otherwise returns `default_url`.
    pub fn endpoint_for<'a>(&'a self, provider_key: &str, default_url: &'a str) -> &'a str {
        self.provider_endpoints
            .get(provider_key)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_url)
    }
}

static TEST_SANDBOX_DIR: std::sync::LazyLock<Option<PathBuf>> = std::sync::LazyLock::new(|| {
    let is_test_binary = cfg!(test)
        || std::env::var_os("NEXTEST").is_some()
        || std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().and_then(|d| d.file_name()).map(|n| n == "deps"))
            .unwrap_or(false);
    if is_test_binary {
        let dir =
            std::env::temp_dir().join(format!("moviebox_test_sandbox_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        Some(dir)
    } else {
        None
    }
});

pub fn is_test_environment() -> bool {
    TEST_SANDBOX_DIR.is_some()
}
pub const TERMUX_PREFIX_USR: &str = "/data/data/com.termux/files/usr";

pub fn is_termux_environment() -> bool {
    cfg!(target_os = "android")
        || std::env::var("TERMUX_VERSION").is_ok()
        || std::env::var("PREFIX").is_ok_and(|p| p.contains("com.termux"))
        || std::path::Path::new(TERMUX_PREFIX_USR).exists()
}

pub fn config_dir() -> Option<PathBuf> {
    crate::migrate::migrate_legacy_data_once();
    if let Some(sandbox) = TEST_SANDBOX_DIR.as_ref() {
        return Some(sandbox.join("config").join(APP_NAME));
    }
    if let Ok(dir) = std::env::var("MOVIEBOX_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = dirs::config_dir() {
        return Some(dir.join(APP_NAME));
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        let p = PathBuf::from(xdg);
        if !p.as_os_str().is_empty() {
            return Some(p.join(APP_NAME));
        }
    }
    if let Ok(prefix) = std::env::var("PREFIX") {
        let p = PathBuf::from(prefix).join("etc").join(APP_NAME);
        if p.exists() {
            return Some(p);
        }
    }
    if let Some(dir) = dirs::home_dir().map(|h| h.join(".config").join(APP_NAME)) {
        return Some(dir);
    }
    let fallback = std::env::temp_dir().join(APP_NAME).join("config");
    log::warn!(
        "unable to locate user config directory, falling back to {}",
        fallback.display()
    );
    Some(fallback)
}

pub fn data_dir() -> Option<PathBuf> {
    crate::migrate::migrate_legacy_data_once();
    if let Some(sandbox) = TEST_SANDBOX_DIR.as_ref() {
        return Some(sandbox.join("data").join(APP_NAME));
    }
    if let Ok(dir) = std::env::var("MOVIEBOX_DATA_DIR") {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = dirs::data_dir() {
        return Some(dir.join(APP_NAME));
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let p = PathBuf::from(xdg);
        if !p.as_os_str().is_empty() {
            return Some(p.join(APP_NAME));
        }
    }
    if let Ok(prefix) = std::env::var("PREFIX") {
        let p = PathBuf::from(prefix).join("var").join("lib").join(APP_NAME);
        if p.exists() {
            return Some(p);
        }
    }
    if let Some(dir) = dirs::home_dir().map(|h| h.join(".local").join("share").join(APP_NAME)) {
        return Some(dir);
    }
    let fallback = std::env::temp_dir().join(APP_NAME).join("data");
    log::warn!(
        "unable to locate user data directory, falling back to {}",
        fallback.display()
    );
    Some(fallback)
}

pub fn cache_dir() -> PathBuf {
    crate::migrate::migrate_legacy_data_once();
    if let Some(sandbox) = TEST_SANDBOX_DIR.as_ref() {
        return sandbox.join("cache").join(APP_NAME);
    }
    if let Ok(dir) = std::env::var("MOVIEBOX_CACHE_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = dirs::cache_dir() {
        return dir.join(APP_NAME);
    }
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        let p = PathBuf::from(xdg);
        if !p.as_os_str().is_empty() {
            return p.join(APP_NAME);
        }
    }
    if let Ok(prefix) = std::env::var("PREFIX") {
        let p = PathBuf::from(prefix)
            .join("var")
            .join("cache")
            .join(APP_NAME);
        if p.exists() {
            return p;
        }
    }
    dirs::home_dir()
        .map(|h| h.join(".cache").join(APP_NAME))
        .unwrap_or_else(|| std::env::temp_dir().join(APP_NAME))
}

pub fn logs_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = dirs::data_local_dir() {
            return dir.join(APP_NAME).join("logs");
        }
    }
    data_dir()
        .map(|dir| dir.join("logs"))
        .unwrap_or_else(|| std::env::temp_dir().join(APP_NAME).join("logs"))
}

pub fn scripts_dir() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("scripts"))
}

pub fn playback_state_dir() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("playback"))
}

pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("config.json"))
}

pub fn addons_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("addons_config.json"))
}

pub fn tv_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("tv_config.json"))
}

pub fn history_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("history.json"))
}

pub fn favorites_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("favorites.json"))
}

pub fn rotate_corrupt_file(path: &std::path::Path, label: &str) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".corrupt.{stamp}.{}", std::process::id()));
    let corrupt_path = PathBuf::from(name);
    log::error!(
        "failed to parse {label} from {}, rotating to {}",
        crate::util::sanitize_path(path),
        crate::util::sanitize_path(&corrupt_path)
    );
    let _ = std::fs::rename(path, corrupt_path);
}

static CONFIG_IO_LOCK: std::sync::LazyLock<std::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(()));

fn load_unlocked() -> Config {
    let Some(path) = config_path() else {
        return Config::default();
    };
    if path.exists() {
        if let Ok(content) = std::fs::read_to_string(&path) {
            let mut val: serde_json::Value = match serde_json::from_str(&content) {
                Ok(v) => v,
                Err(e) => {
                    log::warn!("config invalid JSON: {e}; rotating");
                    rotate_corrupt_file(&path, "config");
                    return Config::default();
                }
            };
            let old_bdix = val
                .get("bdix_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if let Some(obj) = val.as_object_mut() {
                obj.remove("bdix_enabled");
            }
            if let Ok(mut config) = serde_json::from_value::<Config>(val) {
                if old_bdix {
                    config.bdix_circleftp_enabled = true;
                    config.bdix_dhakaflix_enabled = true;
                }
                // Correct the shipped-off addons default once (see
                // `addons_default_migrated`). Not saved here; the next
                // save/update persists it, and until then re-applying
                // on every load is idempotent.
                if !config.addons_default_migrated {
                    config.addons_enabled = true;
                    config.addons_default_migrated = true;
                }
                return config;
            }
        }
        rotate_corrupt_file(&path, "config");
    }
    Config::default()
}

fn save_unlocked(config: &Config) {
    let Some(path) = config_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(config) {
        if let Err(error) = crate::cache::atomic_write_file(&path, json.as_bytes()) {
            log::warn!("failed to write config: {error}");
        }
    }
}

pub fn load() -> Config {
    let _guard = CONFIG_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_unlocked()
}

pub fn save(config: &Config) {
    let _guard = CONFIG_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_unlocked(config);
}

pub fn update<F: FnOnce(&mut Config)>(f: F) -> Config {
    let _guard = CONFIG_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = load_unlocked();
    f(&mut cfg);
    save_unlocked(&cfg);
    cfg
}

// Seeding reads, mutates and rewrites addons_config.json. Concurrent
// first-run source walks must not overwrite another walk's seeded entries.
static ADDONS_IO_LOCK: std::sync::LazyLock<std::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(()));

pub fn load_addons() -> Vec<InstalledAddon> {
    let _guard = ADDONS_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = if let Some(path) = addons_path() {
        if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(content) => match serde_json::from_str::<Vec<InstalledAddon>>(&content) {
                    Ok(parsed) => parsed,
                    Err(e) => {
                        rotate_corrupt_file(&path, &format!("addons config ({e})"));
                        Vec::new()
                    }
                },
                Err(e) => {
                    log::warn!(
                        "failed to read addons config from {}: {e}",
                        crate::util::sanitize_path(&path)
                    );
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    if !list.iter().any(|a| a.is_core()) {
        list.insert(0, InstalledAddon::cinemeta_default());
        save_addons_unlocked(&list);
    } else {
        for a in &mut list {
            if a.is_core() {
                a.enabled = true;
            }
        }
    }

    // Legacy migration: any stored `<provider>=<key>` debrid segment is
    // stripped from manifest URLs on load, so old configs keep working
    // as plain free Torrentio instead of carrying a key.
    let mut changed = false;
    for a in &mut list {
        let stripped = strip_legacy_debrid_segment(&a.manifest_url);
        if stripped != a.manifest_url {
            a.manifest_url = stripped;
            changed = true;
        }
    }

    // First-run Torrentio auto-install (free-only): when no Torrentio
    // entry is configured yet, install + enable the free Torrentio preset
    // so streams work with no manual addon setup. Seeded exactly once —
    // `torrentio_seeded` in config.json records it — so a user who
    // removes Torrentio via the Settings toggle is never re-seeded, and
    // the check never duplicates the entry. The aggregator gates on the
    // stored `provides_stream` flag and fetches the manifest live from
    // the URL at query time, so no manifest fetch is needed to install.
    // Drop unconfigured ElfHosted Comet/MediaFusion URLs if previously seeded
    // (their unconfigured endpoints return Forbidden / empty streams).
    let before_len = list.len();
    list.retain(|a| {
        let u = a.manifest_url.to_ascii_lowercase();
        !u.contains("comet.elfhosted.com/manifest.json")
            && !u.contains("mediafusion.elfhosted.com/manifest.json")
            // Peerflix is a Spanish addon seeded by mistake as the
            // Hindi/English backup (2026-12-31); Meteor replaces it.
            && !u.contains("peerflix.mov")
    });
    // Upgrade a stored plain Torrentio to Hindi-first + kitsu:
    // same streams, Hindi sorted front, anime IDs asked.
    for a in &mut list {
        let u = a.manifest_url.to_ascii_lowercase();
        if u.contains("torrentio.strem.fun") && !u.contains("language=hindi") {
            a.manifest_url = InstalledAddon::TORRENTIO_MANIFEST.to_string();
            changed = true;
        }
        if u.contains("torrentio.strem.fun")
            && !a.id_prefixes.iter().any(|p| p.starts_with("kitsu"))
        {
            a.id_prefixes.push("kitsu".to_string());
            changed = true;
        }
    }
    if list.len() != before_len {
        changed = true;
    }

    let cfg_now = load();
    let torrentio_key = addon_url_key(InstalledAddon::TORRENTIO_MANIFEST);
    if !list
        .iter()
        .any(|a| addon_url_key(&a.manifest_url) == torrentio_key)
        && !cfg_now.torrentio_seeded
    {
        list.push(InstalledAddon::torrentio_default());
        changed = true;
        update(|cfg| {
            cfg.torrentio_seeded = true;
        });
    }
    let meteor_key = addon_url_key(InstalledAddon::METEOR_MANIFEST);
    if !list
        .iter()
        .any(|a| addon_url_key(&a.manifest_url) == meteor_key)
        && !cfg_now.meteor_seeded
    {
        list.push(InstalledAddon::meteor_default());
        changed = true;
        update(|cfg| {
            cfg.meteor_seeded = true;
        });
    }
    let torrentsdb_key = addon_url_key(InstalledAddon::TORRENTSDB_MANIFEST);
    if !list
        .iter()
        .any(|a| addon_url_key(&a.manifest_url) == torrentsdb_key)
        && !cfg_now.torrentsdb_seeded
    {
        list.push(InstalledAddon::torrentsdb_default());
        changed = true;
        update(|cfg| {
            cfg.torrentsdb_seeded = true;
        });
    }
    if changed {
        save_addons_unlocked(&list);
    }
    list
}

/// Normalized manifest URL for addon identity: legacy debrid segments
/// stripped, lowercased, trailing slashes trimmed.
fn addon_url_key(manifest_url: &str) -> String {
    strip_legacy_debrid_segment(manifest_url.trim())
        .to_ascii_lowercase()
        .trim_end_matches('/')
        .to_string()
}

pub fn save_addons(addons: &[InstalledAddon]) {
    let _guard = ADDONS_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_addons_unlocked(addons);
}

fn save_addons_unlocked(addons: &[InstalledAddon]) {
    let Some(path) = addons_path() else {
        return;
    };
    if let Some(app_dir) = path.parent()
        && std::fs::create_dir_all(app_dir).is_err()
    {
        return;
    }
    let Ok(json) = serde_json::to_string_pretty(addons) else {
        return;
    };
    if let Err(error) = crate::cache::atomic_write_file(&path, json.as_bytes()) {
        log::warn!("failed to write addons config: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_and_serde() {
        let config = Config::default();
        assert!(config.auto_update);
        assert_eq!(config.active_provider, ProviderKind::MovieBox);
        // Preferred subtitle language: empty until the user picks one.
        assert_eq!(config.caption_language, "");

        let json = serde_json::to_string(&config).expect("serialize");
        let deserialized: Config = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(deserialized.active_mode, config.active_mode);

        // Round-trip keeps a remembered language, and a config saved
        // before the field existed still loads (serde default).
        let mut remembered = Config::default();
        remembered.caption_language = "hi".to_string();
        let json = serde_json::to_string(&remembered).expect("serialize");
        let back: Config = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.caption_language, "hi");
        let old_json = json.replace(",\"caption_language\":\"hi\"", "");
        let old: Config = serde_json::from_str(&old_json).expect("old config loads");
        assert_eq!(old.caption_language, "");

        // Stremio addons (Torrentio) are on by default like every other
        // provider; a config saved before the migration field existed
        // parses with the migration still pending, so load_unlocked
        // corrects its shipped-off addons_enabled exactly once.
        assert!(Config::default().addons_enabled);
        let pre_migration: Config =
            serde_json::from_str(r#"{"addons_enabled":false}"#).expect("old config loads");
        assert!(!pre_migration.addons_enabled);
        assert!(!pre_migration.addons_default_migrated);
    }
}
