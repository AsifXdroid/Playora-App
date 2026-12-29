use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const FRIBB_MINI_URL: &str =
    "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json";
const CROSSWALK_TTL_SECS: u64 = 7 * 24 * 60 * 60;

/// Cross-platform canonical identifiers for a movie, TV series, or anime.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CanonicalIds {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imdb: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tvdb: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anilist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kitsu: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anidb: Option<String>,
}

impl CanonicalIds {
    pub fn is_empty(&self) -> bool {
        self.imdb.is_none()
            && self.tmdb.is_none()
            && self.tvdb.is_none()
            && self.anilist.is_none()
            && self.mal.is_none()
            && self.kitsu.is_none()
            && self.anidb.is_none()
    }

    /// Merge missing IDs from `other` into `self` without overwriting populated fields.
    pub fn merge(&mut self, other: &CanonicalIds) {
        if self.imdb.is_none() {
            self.imdb = other.imdb.clone();
        }
        if self.tmdb.is_none() {
            self.tmdb = other.tmdb.clone();
        }
        if self.tvdb.is_none() {
            self.tvdb = other.tvdb.clone();
        }
        if self.anilist.is_none() {
            self.anilist = other.anilist.clone();
        }
        if self.mal.is_none() {
            self.mal = other.mal.clone();
        }
        if self.kitsu.is_none() {
            self.kitsu = other.kitsu.clone();
        }
        if self.anidb.is_none() {
            self.anidb = other.anidb.clone();
        }
    }

    /// Parse a Stremio-style prefixed subject ID (`tt...`, `kitsu:...`, `tmdb:...`, etc.).
    pub fn from_subject_id(raw: &str) -> Self {
        let s = raw.trim();
        let mut out = Self::default();
        if s.starts_with("tt") {
            let base = s.split(':').next().unwrap_or(s);
            if base.len() > 2 && base[2..].chars().all(|c| c.is_ascii_digit()) {
                out.imdb = Some(base.to_string());
            }
        } else if let Some(rest) = s.strip_prefix("kitsu:") {
            let id = rest.split(':').next().unwrap_or(rest);
            if !id.is_empty() {
                out.kitsu = Some(id.to_string());
            }
        } else if let Some(rest) = s.strip_prefix("tmdb:") {
            let id = rest.split(':').next().unwrap_or(rest);
            if !id.is_empty() {
                out.tmdb = Some(id.to_string());
            }
        } else if let Some(rest) = s.strip_prefix("anilist:") {
            let id = rest.split(':').next().unwrap_or(rest);
            if !id.is_empty() {
                out.anilist = Some(id.to_string());
            }
        } else if let Some(rest) = s.strip_prefix("mal:") {
            let id = rest.split(':').next().unwrap_or(rest);
            if !id.is_empty() {
                out.mal = Some(id.to_string());
            }
        }
        out
    }

    /// Build ordered Stremio stream IDs (`kitsu:<id>:<ep>`, `tt...:<s:e>`, `tmdb:<id>:<s:e>`)
    /// so Stremio addons can match both anime-native (`kitsu:`) and IMDb-native items.
    pub fn stremio_stream_ids(&self, is_series: bool, season: usize, episode: usize) -> Vec<String> {
        let mut ids = Vec::new();
        if let Some(imdb) = &self.imdb {
            if is_series && episode > 0 {
                let s = if season == 0 { 1 } else { season };
                ids.push(format!("{imdb}:{s}:{episode}"));
            } else {
                ids.push(imdb.clone());
            }
        }
        if let Some(kitsu) = &self.kitsu {
            if is_series && episode > 0 {
                ids.push(format!("kitsu:{kitsu}:{episode}"));
            } else {
                ids.push(format!("kitsu:{kitsu}"));
            }
        }
        if let Some(tmdb) = &self.tmdb {
            if is_series && episode > 0 {
                let s = if season == 0 { 1 } else { season };
                ids.push(format!("tmdb:{tmdb}:{s}:{episode}"));
            } else {
                ids.push(format!("tmdb:{tmdb}"));
            }
        }
        ids
    }

    /// Mapped variant: kitsu uses absolute episode when known.
    pub fn stremio_stream_ids_mapped(
        &self,
        is_series: bool,
        season: usize,
        episode: usize,
        absolute: Option<usize>,
    ) -> Vec<String> {
        let mut ids = self.stremio_stream_ids(is_series, season, episode);
        if let (Some(kitsu), Some(abs)) = (&self.kitsu, absolute) {
            let mapped = format!("kitsu:{kitsu}:{abs}");
            if !ids.contains(&mapped) {
                ids.push(mapped);
            }
        }
        ids
    }

    pub fn shares_any_id(&self, other: &CanonicalIds) -> bool {
        [
            (&self.imdb, &other.imdb),
            (&self.tmdb, &other.tmdb),
            (&self.tvdb, &other.tvdb),
            (&self.anilist, &other.anilist),
            (&self.mal, &other.mal),
            (&self.kitsu, &other.kitsu),
            (&self.anidb, &other.anidb),
        ]
        .iter()
        .any(|(a, b)| a.is_some() && a == b)
    }
}

#[derive(Debug, Deserialize)]
struct FribbEntry {
    #[serde(default)]
    anilist_id: Option<u64>,
    #[serde(default)]
    mal_id: Option<u64>,
    #[serde(default)]
    kitsu_id: Option<u64>,
    #[serde(default)]
    anidb_id: Option<u64>,
    #[serde(default)]
    imdb_id: Option<String>,
    #[serde(default)]
    themoviedb_id: Option<u64>,
    #[serde(default)]
    thetvdb_id: Option<u64>,
}

impl From<FribbEntry> for CanonicalIds {
    fn from(e: FribbEntry) -> Self {
        Self {
            imdb: e.imdb_id.filter(|s| s.starts_with("tt")),
            tmdb: e.themoviedb_id.map(|v| v.to_string()),
            tvdb: e.thetvdb_id.map(|v| v.to_string()),
            anilist: e.anilist_id.map(|v| v.to_string()),
            mal: e.mal_id.map(|v| v.to_string()),
            kitsu: e.kitsu_id.map(|v| v.to_string()),
            anidb: e.anidb_id.map(|v| v.to_string()),
        }
    }
}

#[derive(Default)]
struct CrosswalkTables {
    records: Vec<CanonicalIds>,
    by_imdb: HashMap<String, usize>,
    by_tmdb: HashMap<String, usize>,
    by_tvdb: HashMap<String, usize>,
    by_anilist: HashMap<String, usize>,
    by_mal: HashMap<String, usize>,
    by_kitsu: HashMap<String, usize>,
    by_anidb: HashMap<String, usize>,
    by_title_key: HashMap<String, usize>,
    loaded_from_disk: bool,
}

impl CrosswalkTables {
    fn insert_record(&mut self, ids: CanonicalIds) -> Option<usize> {
        if ids.is_empty() {
            return None;
        }
        let existing_idx = ids
            .anilist
            .as_ref()
            .and_then(|k| self.by_anilist.get(k).copied())
            .or_else(|| ids.kitsu.as_ref().and_then(|k| self.by_kitsu.get(k).copied()))
            .or_else(|| ids.mal.as_ref().and_then(|k| self.by_mal.get(k).copied()))
            .or_else(|| ids.imdb.as_ref().and_then(|k| self.by_imdb.get(k).copied()))
            .or_else(|| ids.tmdb.as_ref().and_then(|k| self.by_tmdb.get(k).copied()));

        let idx = match existing_idx {
            Some(i) => {
                self.records[i].merge(&ids);
                i
            }
            None => {
                let i = self.records.len();
                self.records.push(ids);
                i
            }
        };

        let rec = &self.records[idx];
        if let Some(k) = &rec.imdb {
            self.by_imdb.insert(k.clone(), idx);
        }
        if let Some(k) = &rec.tmdb {
            self.by_tmdb.insert(k.clone(), idx);
        }
        if let Some(k) = &rec.tvdb {
            self.by_tvdb.insert(k.clone(), idx);
        }
        if let Some(k) = &rec.anilist {
            self.by_anilist.insert(k.clone(), idx);
        }
        if let Some(k) = &rec.mal {
            self.by_mal.insert(k.clone(), idx);
        }
        if let Some(k) = &rec.kitsu {
            self.by_kitsu.insert(k.clone(), idx);
        }
        if let Some(k) = &rec.anidb {
            self.by_anidb.insert(k.clone(), idx);
        }
        Some(idx)
    }

    fn lookup(&self, ids: &CanonicalIds) -> Option<CanonicalIds> {
        let idx = ids
            .anilist
            .as_ref()
            .and_then(|k| self.by_anilist.get(k).copied())
            .or_else(|| ids.kitsu.as_ref().and_then(|k| self.by_kitsu.get(k).copied()))
            .or_else(|| ids.mal.as_ref().and_then(|k| self.by_mal.get(k).copied()))
            .or_else(|| ids.imdb.as_ref().and_then(|k| self.by_imdb.get(k).copied()))
            .or_else(|| ids.tmdb.as_ref().and_then(|k| self.by_tmdb.get(k).copied()))
            .or_else(|| ids.tvdb.as_ref().and_then(|k| self.by_tvdb.get(k).copied()))
            .or_else(|| ids.anidb.as_ref().and_then(|k| self.by_anidb.get(k).copied()))?;
        Some(self.records[idx].clone())
    }
}

/// Offline + cached O(1) ID crosswalk (`AniList <-> MAL <-> Kitsu <-> AniDB <-> TMDB <-> IMDb`).
#[derive(Clone, Default)]
pub struct CrosswalkIndex {
    inner: Arc<Mutex<CrosswalkTables>>,
}

impl CrosswalkIndex {
    pub fn new() -> Self {
        let idx = Self::default();
        idx.load_cached_if_present();
        idx
    }

    fn cache_path() -> PathBuf {
        crate::config::cache_dir()
            .join("crosswalk")
            .join("anime-list-mini.json")
    }

    fn load_cached_if_present(&self) {
        let path = Self::cache_path();
        if let Ok(raw) = std::fs::read_to_string(&path) {
            self.ingest_fribb_json(&raw);
        }
    }

    pub fn ingest_fribb_json(&self, raw: &str) -> usize {
        let Ok(entries) = serde_json::from_str::<Vec<FribbEntry>>(raw) else {
            return 0;
        };
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        let mut count = 0usize;
        for entry in entries {
            if guard.insert_record(entry.into()).is_some() {
                count += 1;
            }
        }
        guard.loaded_from_disk = true;
        count
    }

    /// Download/refresh `anime-list-mini.json` if missing or older than 7 days.
    pub async fn ensure_hydrated(&self, client: &reqwest::Client) {
        let path = Self::cache_path();
        let is_fresh = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|age| {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default();
                now.saturating_sub(age).as_secs() < CROSSWALK_TTL_SECS
            })
            .unwrap_or(false);

        if is_fresh {
            if let Ok(guard) = self.inner.lock()
                && guard.loaded_from_disk
            {
                return;
            }
            self.load_cached_if_present();
            return;
        }

        let resp = match tokio::time::timeout(
            Duration::from_secs(12),
            client.get(FRIBB_MINI_URL).send(),
        )
        .await
        {
            Ok(Ok(r)) if r.status().is_success() => r,
            _ => return,
        };
        let Ok(body) = resp.text().await else {
            return;
        };
        if self.ingest_fribb_json(&body) > 0 {
            let _ = crate::cache::atomic_write_file_async(&path, body.as_bytes()).await;
        }
    }

    /// Enrich `ids` in-place with all cross-referenced IDs known in the index.
    pub fn enrich(&self, ids: &mut CanonicalIds) {
        if let Ok(guard) = self.inner.lock()
            && let Some(found) = guard.lookup(ids)
        {
            ids.merge(&found);
        }
    }

    /// Register a title + ID tuple discovered at runtime (e.g. from AniList or TMDB).
    pub fn register(&self, title_key: Option<&str>, ids: CanonicalIds) {
        if let Ok(mut guard) = self.inner.lock()
            && let Some(idx) = guard.insert_record(ids)
            && let Some(key) = title_key
            && !key.is_empty()
        {
            guard.by_title_key.insert(key.to_string(), idx);
        }
    }

    pub fn lookup_by_title_key(&self, key: &str) -> Option<CanonicalIds> {
        let guard = self.inner.lock().ok()?;
        let idx = *guard.by_title_key.get(key)?;
        Some(guard.records[idx].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_crosswalk_lookup_and_stremio_ids() {
        let idx = CrosswalkIndex::default();
        let sample = r#"[
          {"anilist_id": 154587, "mal_id": 52991, "kitsu_id": 46474, "imdb_id": "tt22248376", "themoviedb_id": 209867}
        ]"#;
        assert_eq!(idx.ingest_fribb_json(sample), 1);

        let mut query = CanonicalIds::from_subject_id("anilist:154587");
        idx.enrich(&mut query);
        assert_eq!(query.imdb.as_deref(), Some("tt22248376"));
        assert_eq!(query.kitsu.as_deref(), Some("46474"));
        assert_eq!(query.mal.as_deref(), Some("52991"));
        assert_eq!(
            query.stremio_stream_ids(true, 1, 5),
            vec!["tt22248376:1:5", "kitsu:46474:5", "tmdb:209867:1:5"]
        );
    }
}
