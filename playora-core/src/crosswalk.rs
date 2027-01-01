use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const FRIBB_MINI_URL: &str =
    "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json";
const CROSSWALK_TTL_SECS: u64 = 7 * 24 * 60 * 60;

/// Cross-platform canonical identifiers for a movie, TV series, or anime.
///
/// `tmdb` is kind-namespaced (Phase 1 safety): TMDB movie and TV IDs
/// are separate numeric namespaces, so a known kind is stored as
/// `"movie:<id>"` / `"tv:<id>"`. A bare `"<id>"` means the kind is
/// unknown (e.g. parsed from a Stremio `tmdb:<id>` subject) and must
/// never be treated as proof against a kinded ID of the other kind.
/// Use `tmdb_numeric()` wherever the bare number is sent out.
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

    /// Build a kind-namespaced TMDB value (`"movie:123"` / `"tv:123"`).
    pub fn tmdb_value(kind: &str, numeric: &str) -> String {
        format!("{kind}:{numeric}")
    }

    /// `(kind, numeric)` for the stored TMDB value; kind is `None`
    /// for a bare (unknown-namespace) ID.
    pub fn tmdb_parts(&self) -> Option<(Option<&str>, &str)> {
        let raw = self.tmdb.as_deref()?;
        if let Some(rest) = raw.strip_prefix("movie:") {
            Some((Some("movie"), rest))
        } else if let Some(rest) = raw.strip_prefix("tv:") {
            Some((Some("tv"), rest))
        } else {
            Some((None, raw))
        }
    }

    /// Bare TMDB number for outbound use (Stremio IDs, API paths).
    pub fn tmdb_numeric(&self) -> Option<&str> {
        self.tmdb_parts().map(|(_, n)| n)
    }

    /// Known TMDB kind (`"movie"` / `"tv"`), if namespaced.
    pub fn tmdb_kind(&self) -> Option<&str> {
        self.tmdb_parts().and_then(|(k, _)| k)
    }

    fn tmdb_conflicts(&self, other: &CanonicalIds) -> bool {
        match (self.tmdb_parts(), other.tmdb_parts()) {
            (Some((ka, na)), Some((kb, nb))) => {
                na != nb || (ka.is_some() && kb.is_some() && ka != kb)
            }
            _ => false,
        }
    }

    fn tmdb_same(&self, other: &CanonicalIds) -> bool {
        match (self.tmdb_parts(), other.tmdb_parts()) {
            (Some((ka, na)), Some((kb, nb))) => {
                na == nb && (ka.is_none() || kb.is_none() || ka == kb)
            }
            _ => false,
        }
    }

    /// True when both sides carry the same field with different
    /// values — the two tuples cannot describe the same record
    /// (e.g. two anime seasons sharing one IMDb ID but with
    /// different AniList IDs, or TMDB movie vs TV same number).
    pub fn conflicts_with(&self, other: &CanonicalIds) -> bool {
        let plain_conflict = [
            (&self.imdb, &other.imdb),
            (&self.tvdb, &other.tvdb),
            (&self.anilist, &other.anilist),
            (&self.mal, &other.mal),
            (&self.kitsu, &other.kitsu),
            (&self.anidb, &other.anidb),
        ]
        .iter()
        .any(|(a, b)| a.is_some() && b.is_some() && a != b);
        plain_conflict || self.tmdb_conflicts(other)
    }

    /// Merge missing IDs from `other` into `self` without overwriting
    /// populated fields. A bare TMDB ID is upgraded to the kinded
    /// form when `other` knows the kind for the same number.
    pub fn merge(&mut self, other: &CanonicalIds) {
        if self.imdb.is_none() {
            self.imdb = other.imdb.clone();
        }
        match (self.tmdb_parts(), other.tmdb_parts()) {
            (None, _) => self.tmdb = other.tmdb.clone(),
            (Some((None, n)), Some((Some(kind), m))) if n == m => {
                self.tmdb = Some(Self::tmdb_value(kind, n));
            }
            _ => {}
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

    /// Merge only when the tuples do not conflict; on conflict
    /// nothing is merged and `false` is returned. Use wherever two
    /// independently-sourced tuples meet, so a wrong match cannot
    /// build a Frankenstein ID set.
    pub fn merge_checked(&mut self, other: &CanonicalIds) -> bool {
        if self.conflicts_with(other) {
            return false;
        }
        self.merge(other);
        true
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
            // `tmdb:123`, `tmdb:movie:123`, `tmdb:tv:123[:s:e]`.
            let mut parts = rest.split(':');
            let first = parts.next().unwrap_or(rest);
            if matches!(first, "movie" | "tv") {
                if let Some(id) = parts.next().filter(|id| !id.is_empty()) {
                    out.tmdb = Some(Self::tmdb_value(first, id));
                }
            } else if !first.is_empty() {
                out.tmdb = Some(first.to_string());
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
    pub fn stremio_stream_ids(
        &self,
        is_series: bool,
        season: usize,
        episode: usize,
    ) -> Vec<String> {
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
        if let Some(tmdb) = self.tmdb_numeric() {
            if is_series && episode > 0 {
                let s = if season == 0 { 1 } else { season };
                ids.push(format!("tmdb:{tmdb}:{s}:{episode}"));
            } else {
                ids.push(format!("tmdb:{tmdb}"));
            }
        }
        // Anime-native namespaces Meteor declares (2026-12-31):
        // only addons declaring the prefix are asked, so extra
        // IDs cost nothing for tt/kitsu-only addons.
        for (prefix, value) in [
            ("anilist", &self.anilist),
            ("mal", &self.mal),
            ("anidb", &self.anidb),
        ] {
            if let Some(v) = value {
                if is_series && episode > 0 {
                    ids.push(format!("{prefix}:{v}:{episode}"));
                } else {
                    ids.push(format!("{prefix}:{v}"));
                }
            }
        }
        if let Some(tvdb) = &self.tvdb {
            if is_series && episode > 0 {
                let s = if season == 0 { 1 } else { season };
                ids.push(format!("tvdb:{tvdb}:{s}:{episode}"));
            } else {
                ids.push(format!("tvdb:{tvdb}"));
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
        let plain = [
            (&self.imdb, &other.imdb),
            (&self.tvdb, &other.tvdb),
            (&self.anilist, &other.anilist),
            (&self.mal, &other.mal),
            (&self.kitsu, &other.kitsu),
            (&self.anidb, &other.anidb),
        ]
        .iter()
        .any(|(a, b)| a.is_some() && a == b);
        plain || self.tmdb_same(other)
    }

    /// Season-specific IDs (AniList/MAL/Kitsu/AniDB): one record per
    /// anime season, unlike show-level IMDb/TMDB/TVDB which seasons
    /// share. Sharing one of these is strong identity evidence.
    pub fn shares_season_id(&self, other: &CanonicalIds) -> bool {
        [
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
            // Fribb is an anime list: its TMDB ID is the TV entry
            // (a movie entry mis-kinded as TV simply never merges
            // with a movie query — safe failure, IMDb still works).
            tmdb: e
                .themoviedb_id
                .map(|v| CanonicalIds::tmdb_value("tv", &v.to_string())),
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
    /// Show-level keys shared by more than one record (anime seasons
    /// sharing one IMDb/TMDB/TVDB). A lookup by such a key alone is
    /// ambiguous — it must not hand out one season's IDs.
    ambiguous_imdb: HashSet<String>,
    ambiguous_tmdb: HashSet<String>,
    ambiguous_tvdb: HashSet<String>,
    loaded_from_disk: bool,
}

impl CrosswalkTables {
    /// Record indices reachable from each ID field of `ids`, split
    /// into season-specific (strong) and show-level (weak) tiers.
    /// A bare TMDB number matches either kind's record; both kinds
    /// present means both indices are returned (ambiguity upstream).
    fn candidate_indices(&self, ids: &CanonicalIds) -> (Vec<usize>, Vec<usize>) {
        let mut strong: Vec<usize> = Vec::new();
        let mut weak: Vec<usize> = Vec::new();
        let push = |list: &mut Vec<usize>, idx: Option<usize>| {
            if let Some(i) = idx
                && !list.contains(&i)
            {
                list.push(i);
            }
        };
        push(
            &mut strong,
            ids.anilist
                .as_ref()
                .and_then(|k| self.by_anilist.get(k).copied()),
        );
        push(
            &mut strong,
            ids.kitsu
                .as_ref()
                .and_then(|k| self.by_kitsu.get(k).copied()),
        );
        push(
            &mut strong,
            ids.mal.as_ref().and_then(|k| self.by_mal.get(k).copied()),
        );
        push(
            &mut strong,
            ids.anidb
                .as_ref()
                .and_then(|k| self.by_anidb.get(k).copied()),
        );
        push(
            &mut weak,
            ids.imdb.as_ref().and_then(|k| self.by_imdb.get(k).copied()),
        );
        push(
            &mut weak,
            ids.tvdb.as_ref().and_then(|k| self.by_tvdb.get(k).copied()),
        );
        if let Some((kind, numeric)) = ids.tmdb_parts() {
            match kind {
                Some(kind) => push(
                    &mut weak,
                    self.by_tmdb
                        .get(&CanonicalIds::tmdb_value(kind, numeric))
                        .copied(),
                ),
                None => {
                    push(&mut weak, self.by_tmdb.get(numeric).copied());
                    push(
                        &mut weak,
                        self.by_tmdb
                            .get(&CanonicalIds::tmdb_value("movie", numeric))
                            .copied(),
                    );
                    push(
                        &mut weak,
                        self.by_tmdb
                            .get(&CanonicalIds::tmdb_value("tv", numeric))
                            .copied(),
                    );
                }
            }
        }
        (strong, weak)
    }

    fn index_record(&mut self, idx: usize) {
        let rec = self.records[idx].clone();
        // Index entries are never stolen: the first record to claim
        // a key keeps it. A later record sharing a show-level key
        // marks that key ambiguous instead of collapsing into it.
        let claim = |map: &mut HashMap<String, usize>,
                     ambiguous: Option<&mut HashSet<String>>,
                     key: &Option<String>| {
            if let Some(k) = key {
                match map.get(k) {
                    None => {
                        map.insert(k.clone(), idx);
                    }
                    Some(&existing) if existing != idx => {
                        if let Some(set) = ambiguous {
                            set.insert(k.clone());
                        }
                    }
                    _ => {}
                }
            }
        };
        claim(&mut self.by_imdb, Some(&mut self.ambiguous_imdb), &rec.imdb);
        claim(&mut self.by_tmdb, Some(&mut self.ambiguous_tmdb), &rec.tmdb);
        claim(&mut self.by_tvdb, Some(&mut self.ambiguous_tvdb), &rec.tvdb);
        claim(&mut self.by_anilist, None, &rec.anilist);
        claim(&mut self.by_mal, None, &rec.mal);
        claim(&mut self.by_kitsu, None, &rec.kitsu);
        claim(&mut self.by_anidb, None, &rec.anidb);
    }

    fn insert_record(&mut self, ids: CanonicalIds) -> Option<usize> {
        if ids.is_empty() {
            return None;
        }
        let (strong, weak) = self.candidate_indices(&ids);
        let mut candidates = strong;
        for i in weak {
            if !candidates.contains(&i) {
                candidates.push(i);
            }
        }
        // Merge only into a single candidate record that does not
        // conflict. Any conflict (season records sharing an IMDb,
        // TMDB movie vs TV, two records bridged by one tuple) keeps
        // the tuples as separate records — never a collapse.
        let merge_target = match candidates.as_slice() {
            [only] if !self.records[*only].conflicts_with(&ids) => Some(*only),
            _ => None,
        };
        let idx = match merge_target {
            Some(i) => {
                self.records[i].merge(&ids);
                i
            }
            None => {
                // Exact duplicate of an existing record (all fields
                // already there) reuses it instead of duplicating.
                if let Some(&i) = candidates.iter().find(|&&i| self.records[i] == ids) {
                    i
                } else {
                    let i = self.records.len();
                    self.records.push(ids);
                    i
                }
            }
        };
        self.index_record(idx);
        Some(idx)
    }

    /// True when a show-level key in `ids` is shared by several
    /// records, so it cannot identify one record on its own.
    fn weak_ambiguous(&self, ids: &CanonicalIds) -> bool {
        ids.imdb
            .as_ref()
            .is_some_and(|k| self.ambiguous_imdb.contains(k))
            || ids
                .tvdb
                .as_ref()
                .is_some_and(|k| self.ambiguous_tvdb.contains(k))
            || ids.tmdb.as_ref().is_some_and(|k| {
                self.ambiguous_tmdb.contains(k)
                    || ids.tmdb_parts().is_some_and(|(kind, numeric)| {
                        kind.is_none()
                            && (self
                                .ambiguous_tmdb
                                .contains(&CanonicalIds::tmdb_value("movie", numeric))
                                || self
                                    .ambiguous_tmdb
                                    .contains(&CanonicalIds::tmdb_value("tv", numeric)))
                    })
            })
    }

    fn lookup(&self, ids: &CanonicalIds) -> Option<CanonicalIds> {
        let (strong, weak) = self.candidate_indices(ids);
        // Season-specific IDs decide first; show-level IDs only when
        // no strong ID matched. Candidates conflicting with the
        // query tuple are dropped, and more than one surviving
        // distinct record is ambiguity — return nothing rather
        // than guess a season / remake.
        let tier = if !strong.is_empty() {
            strong
        } else {
            if self.weak_ambiguous(ids) {
                return None;
            }
            weak
        };
        let mut survivors: Vec<usize> = tier
            .into_iter()
            .filter(|&i| !self.records[i].conflicts_with(ids))
            .collect();
        survivors.dedup();
        match survivors.as_slice() {
            [only] => Some(self.records[*only].clone()),
            _ => None,
        }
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

        let resp =
            match tokio::time::timeout(Duration::from_secs(12), client.get(FRIBB_MINI_URL).send())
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
            ids.merge_checked(&found);
        }
    }

    /// Register a title + ID tuple discovered at runtime (e.g. from
    /// AniList or TMDB). Callers must only register tuples whose
    /// identity they verified. A yearless title key
    /// (`base||type|s|p`) is never indexed — it cannot tell a
    /// remake from the original — and neither is a tuple whose
    /// only keys are ambiguous show-level IDs (it may have merged
    /// into the wrong season's record).
    pub fn register(&self, title_key: Option<&str>, ids: CanonicalIds) {
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        let has_strong = ids.anilist.is_some()
            || ids.kitsu.is_some()
            || ids.mal.is_some()
            || ids.anidb.is_some();
        let weak_only_ambiguous = !has_strong && guard.weak_ambiguous(&ids);
        let Some(idx) = guard.insert_record(ids) else {
            return;
        };
        if let Some(key) = title_key.filter(|k| !k.is_empty())
            && !weak_only_ambiguous
            && key.split('|').nth(1).is_some_and(|y| !y.is_empty())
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
            vec![
                "tt22248376:1:5",
                "kitsu:46474:5",
                "tmdb:209867:1:5",
                "anilist:154587:5",
                "mal:52991:5",
            ]
        );
        // Fribb TMDB is stored kind-namespaced as TV.
        assert_eq!(query.tmdb.as_deref(), Some("tv:209867"));
        assert_eq!(query.tmdb_numeric(), Some("209867"));
    }

    fn ids(
        imdb: Option<&str>,
        tmdb: Option<&str>,
        anilist: Option<&str>,
        kitsu: Option<&str>,
    ) -> CanonicalIds {
        CanonicalIds {
            imdb: imdb.map(str::to_string),
            tmdb: tmdb.map(str::to_string),
            anilist: anilist.map(str::to_string),
            kitsu: kitsu.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn season_records_sharing_imdb_do_not_collapse() {
        let idx = CrosswalkIndex::default();
        // Two anime seasons, one shared IMDb/TMDB show entry.
        idx.register(
            None,
            ids(Some("tt1"), Some("tv:9"), Some("100"), Some("1000")),
        );
        idx.register(
            None,
            ids(Some("tt1"), Some("tv:9"), Some("200"), Some("2000")),
        );

        // Season-specific lookup returns that season's IDs.
        let mut s2 = ids(None, None, Some("200"), None);
        idx.enrich(&mut s2);
        assert_eq!(s2.kitsu.as_deref(), Some("2000"));
        assert_eq!(s2.imdb.as_deref(), Some("tt1"));
        let mut s1 = ids(None, None, None, Some("1000"));
        idx.enrich(&mut s1);
        assert_eq!(s1.anilist.as_deref(), Some("100"));

        // Show-level IMDb alone is ambiguous: no season IDs handed out.
        let mut show_only = ids(Some("tt1"), None, None, None);
        idx.enrich(&mut show_only);
        assert_eq!(show_only.kitsu, None);
        assert_eq!(show_only.anilist, None);
    }

    #[test]
    fn tmdb_movie_and_tv_namespaces_are_separate() {
        let idx = CrosswalkIndex::default();
        idx.register(None, ids(Some("ttMovie"), Some("movie:42"), None, None));
        idx.register(None, ids(Some("ttShow"), Some("tv:42"), None, None));

        let mut movie = ids(None, Some("movie:42"), None, None);
        idx.enrich(&mut movie);
        assert_eq!(movie.imdb.as_deref(), Some("ttMovie"));
        let mut show = ids(None, Some("tv:42"), None, None);
        idx.enrich(&mut show);
        assert_eq!(show.imdb.as_deref(), Some("ttShow"));

        // Bare number matches both namespaces: ambiguous, no guess.
        let mut bare = ids(None, Some("42"), None, None);
        idx.enrich(&mut bare);
        assert_eq!(bare.imdb, None);

        // Movie/TV same number conflicts; bare vs kinded does not.
        assert!(ids(None, Some("movie:42"), None, None).conflicts_with(&ids(
            None,
            Some("tv:42"),
            None,
            None
        )));
        assert!(!ids(None, Some("42"), None, None).conflicts_with(&ids(
            None,
            Some("tv:42"),
            None,
            None
        )));
        assert_eq!(
            CanonicalIds::from_subject_id("tmdb:tv:42:1:2")
                .tmdb
                .as_deref(),
            Some("tv:42")
        );
        assert_eq!(
            CanonicalIds::from_subject_id("tmdb:42:1:2").tmdb.as_deref(),
            Some("42")
        );
    }

    #[test]
    fn conflicting_tuple_never_merges_or_steals_index() {
        let mut a = ids(Some("tt1"), None, Some("100"), None);
        let b = ids(Some("tt1"), None, Some("200"), Some("2000"));
        assert!(a.conflicts_with(&b));
        assert!(!a.merge_checked(&b));
        assert_eq!(a.kitsu, None, "no partial merge on conflict");

        let idx = CrosswalkIndex::default();
        idx.register(None, ids(Some("tt1"), None, Some("100"), Some("1000")));
        // Bridging tuple: anilist of record 1, kitsu of a new season.
        idx.register(None, ids(None, None, Some("100"), Some("2000")));
        let mut q = ids(None, None, Some("100"), None);
        idx.enrich(&mut q);
        assert_eq!(q.kitsu.as_deref(), Some("1000"), "index not stolen");
    }

    #[test]
    fn yearless_title_key_is_never_registered() {
        let idx = CrosswalkIndex::default();
        idx.register(
            Some("dune||movie|s|p"),
            ids(Some("tt1984"), None, None, None),
        );
        assert!(idx.lookup_by_title_key("dune||movie|s|p").is_none());
        idx.register(
            Some("dune|2021|movie|s|p"),
            ids(Some("tt2021"), None, None, None),
        );
        assert_eq!(
            idx.lookup_by_title_key("dune|2021|movie|s|p")
                .and_then(|i| i.imdb),
            Some("tt2021".to_string())
        );
    }
}
