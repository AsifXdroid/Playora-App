use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::crosswalk::{CanonicalIds, CrosswalkIndex};
use crate::models::BrowseMetrics;
use crate::providers::Provider;
use crate::providers::ReleaseProvider;
use crate::providers::bdix::circleftp::CircleFtpClient;
use crate::providers::bdix::dhakaflix::client::DhakaFlixClient;
use crate::providers::fourkhdhub::FourKHdHubClient;
use crate::providers::matcher::{
    ASK_THRESHOLD, AUTO_SWITCH_THRESHOLD, absolute_episode_by_season, alias_sets_intersect,
    match_cache_key, negative_cache_key, parse_title, parse_year, rank_alias_names,
    score_candidate_for_season, verified_identity,
};
use crate::providers::models::{
    AlternativesResult, CatalogItem, MediaDetails, MediaType, NoProviderInfo, ProviderError,
    ProviderKind, Release, SubtitleOption, SwitchCandidate, SwitchOutcome, SwitchReason,
};
use crate::providers::moviebox::client::MovieBoxClient;
use crate::providers::wordpress::{BOLLYFLIX, HDHUB4U, MOVIESDRIVE, UHDMOVIES, WpClient};
use crate::router::{SourceHealthSnapshot, SourceRouter};

pub type MovieBoxService = PlayoraService;

#[derive(Clone)]
pub struct PlayoraService {
    pub client: MovieBoxClient,
    pub fourk_client: Option<FourKHdHubClient>,
    pub circleftp_client: CircleFtpClient,
    pub dhakaflix_client: DhakaFlixClient,
    pub addon_client: crate::providers::addons::AddonClient,
    pub dramachi_client: crate::providers::dramachi::DramachiClient,
    pub moviesdrive_client: WpClient,
    pub hdhub4u_client: WpClient,
    pub uhdmovies_client: WpClient,
    pub bollyflix_client: WpClient,
    pub http_client: reqwest::Client,
    pub crosswalk: CrosswalkIndex,
    pub router: SourceRouter,
    match_cache: Arc<Mutex<HashMap<String, MatchCacheEntry>>>,
    negative_cache: Arc<Mutex<HashMap<String, Instant>>>,
    /// Titles proven dead (preview-only, or every provider answered
    /// and none had it): removed from browse/search lists (user,
    /// 2026-12-28/29). Key = match_cache_key, value = unix seconds
    /// marked; persisted to dead_titles.json, expires after 7 days.
    /// Never marked on transient/unreachable failures.
    dead_titles: Arc<Mutex<HashMap<String, i64>>>,
    /// Learned aliases (name engine Phase 2): stream-verified
    /// name -> provider subject mappings, persisted 90 days.
    learned: Arc<Mutex<HashMap<String, LearnedTitle>>>,
    /// Enriched alias names + canonical IDs per title with fetch
    /// time, so a later enrichment timeout cannot shrink the
    /// search variants and make sources flap (Pyramid/Peerless
    /// Great Lord report). A fresh entry is reused WITHOUT
    /// re-running enrichment: re-running metadata searches before
    /// every provider walk made in-player Next crawl while detail
    /// Play hid the same cost in the background (2026-12-30). A
    /// stale entry is still served when a refresh fails/times
    /// out — stale-but-rich beats fresh-but-bare.
    alias_cache: Arc<Mutex<HashMap<String, AliasEntry>>>,
    /// Single-flight alias refreshes in progress, by title key:
    /// concurrent requests (detail prefetch + Next + Sources)
    /// share one metadata round instead of duplicating it.
    alias_inflight:
        Arc<Mutex<HashMap<String, tokio::sync::watch::Receiver<Option<Option<AliasEntry>>>>>>,
    /// Single-flight alternatives walks (phase 5): detail
    /// preload + Play + Next for the same title/episode join one
    /// 7-provider walk instead of blasting providers in parallel
    /// (the duplicate walk caused the 429s/timeouts it then
    /// retried). Key includes enabled set + dead-verdict flag.
    alternatives_inflight: Arc<
        Mutex<HashMap<String, tokio::sync::watch::Receiver<Option<Option<AlternativesResult>>>>>,
    >,
}

/// One cached alias resolution: verified names + canonical IDs.
#[derive(Clone)]
struct AliasEntry {
    at: Instant,
    ids: CanonicalIds,
    names: Vec<String>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct LearnedTitle {
    aliases: Vec<String>,
    subjects: HashMap<String, String>,
    ids: CanonicalIds,
    #[serde(default)]
    season_counts: Vec<usize>,
    /// Episode counts keyed by season number (Phase 4): specials
    /// (season 0) and gaps must not shift absolute offsets the
    /// way the positional `season_counts` did. Old entries migrate
    /// positionally on read via `counts_by_season`.
    #[serde(default)]
    season_counts_by_number: Vec<(usize, usize)>,
    confirmed: u32,
    last_seen: i64,
}

impl Default for LearnedTitle {
    fn default() -> Self {
        Self {
            aliases: Vec::new(),
            subjects: HashMap::new(),
            ids: CanonicalIds::default(),
            season_counts: Vec::new(),
            season_counts_by_number: Vec::new(),
            confirmed: 0,
            last_seen: 0,
        }
    }
}

impl LearnedTitle {
    /// Counts keyed by season number; legacy positional counts
    /// migrate as season i+1.
    fn counts_by_season(&self) -> Vec<(usize, usize)> {
        if !self.season_counts_by_number.is_empty() {
            return self.season_counts_by_number.clone();
        }
        self.season_counts
            .iter()
            .enumerate()
            .map(|(i, c)| (i + 1, *c))
            .collect()
    }
}

/// Season episode counts derived from a details payload: max
/// episode number per season (episode lists can have gaps, so
/// length alone undercounts). Seasons with no episodes listed
/// contribute nothing — unknown, never zero-filled.
fn season_counts_from_details(details: &MediaDetails) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for season in &details.seasons {
        let count = season.episodes.iter().map(|e| e.number).max().unwrap_or(0);
        if count == 0 {
            continue;
        }
        if let Some(existing) = out.iter_mut().find(|(n, _)| *n == season.number) {
            existing.1 = existing.1.max(count);
        } else {
            out.push((season.number, count));
        }
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

/// Merge derived counts into stored counts, keeping the larger
/// count per season (a partial episode list must not shrink a
/// previously learned full season).
fn merge_season_counts(
    stored: &[(usize, usize)],
    derived: &[(usize, usize)],
) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = stored.to_vec();
    for (number, count) in derived {
        if let Some(existing) = out.iter_mut().find(|(n, _)| n == number) {
            existing.1 = existing.1.max(*count);
        } else {
            out.push((*number, *count));
        }
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

const LEARNED_TTL_SECS: i64 = 90 * 24 * 60 * 60;

fn learned_path() -> Option<PathBuf> {
    crate::config::data_dir().map(|dir| dir.join("name_engine.json"))
}

fn load_learned() -> HashMap<String, LearnedTitle> {
    let Some(path) = learned_path() else {
        return HashMap::new();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return HashMap::new();
    };
    let map: HashMap<String, LearnedTitle> = serde_json::from_slice(&bytes).unwrap_or_default();
    let now = unix_now_secs();
    map.into_iter()
        .filter(|(_, v)| now - v.last_seen < LEARNED_TTL_SECS)
        .collect()
}

fn save_learned(map: &HashMap<String, LearnedTitle>) {
    if let Some(path) = learned_path() {
        if let Ok(bytes) = serde_json::to_vec(map) {
            let _ = crate::cache::atomic_write_file(&path, &bytes);
        }
    }
}

/// Confidence for an identity-verified crosswalk/learned match.
/// Remake guard: without a query year an exact-title match cannot
/// tell a remake from the original, so it stays below auto.
fn verified_confidence(year: Option<i32>) -> f32 {
    if year.is_some() {
        0.96
    } else {
        AUTO_SWITCH_THRESHOLD - 0.01
    }
}

/// Identity re-check for fetched details against the title the user
/// asked for (alias intersection / year / type / season). Used by
/// the learned + match-cache fast paths and before learning, so a
/// stale or poisoned subject mapping cannot auto-play a wrong title.
fn details_identity_ok(
    names: &[String],
    year: Option<i32>,
    media_type: MediaType,
    season: usize,
    details: &MediaDetails,
) -> bool {
    verified_identity(
        names,
        year,
        media_type,
        (season > 0).then_some(season as u32),
        &details.title,
        &details.alt_titles,
        parse_year(details.year.as_deref()),
        details.media_type,
    )
}

/// Apply a stream-verified match to a learned entry. If the new
/// candidate's IDs conflict with what was learned before, the old
/// entry is forgotten and replaced — the verified candidate is
/// stronger evidence than a possibly poisoned earlier mapping.
fn apply_learned_match(
    entry: &mut LearnedTitle,
    title: &str,
    provider: ProviderKind,
    cand: &SwitchCandidate,
    now: i64,
) {
    if entry.ids.conflicts_with(&cand.details.ids) {
        *entry = LearnedTitle::default();
    }
    for name in std::iter::once(title)
        .chain(std::iter::once(cand.details.title.as_str()))
        .chain(cand.details.alt_titles.iter().map(|t| t.as_str()))
    {
        if !name.trim().is_empty() && !entry.aliases.iter().any(|a| a.eq_ignore_ascii_case(name)) {
            entry.aliases.push(name.to_string());
        }
    }
    entry.aliases.truncate(16);
    entry.subjects.insert(
        provider.cache_key().to_string(),
        cand.details.id.value.clone(),
    );
    entry.ids.merge_checked(&cand.details.ids);
    let derived = season_counts_from_details(&cand.details);
    // A single season-1 list may be an absolute total (170-ep
    // AniList entry), not season 1's count: never let it override
    // counts learned from a multi-season listing.
    let derived = if derived.len() == 1
        && derived[0].0 == 1
        && entry.counts_by_season().iter().any(|(n, _)| *n >= 2)
    {
        Vec::new()
    } else {
        derived
    };
    if !derived.is_empty() {
        entry.season_counts_by_number = merge_season_counts(&entry.counts_by_season(), &derived);
        // Keep the legacy positional field in sync for downgrade.
        entry.season_counts = entry
            .season_counts_by_number
            .iter()
            .filter(|(n, _)| *n >= 1)
            .map(|(_, c)| *c)
            .collect();
    }
    entry.confirmed = entry.confirmed.saturating_add(1);
    entry.last_seen = now;
}

/// Outcome of re-verifying a learned / match-cache subject.
/// `IdentityMismatch` is proof the mapping is wrong (forget it);
/// `Unavailable` is transient (network, no streams yet).
/// Outcome of one provider attempt (Phase 4). `ProvenNone` is
/// the only outcome that may feed a dead-title verdict;
/// `Unknown` (ask-band match that could not be confirmed,
/// episode-mapping failure) is couldn't-check, never absence.
pub enum ProviderAttempt {
    Candidate(SwitchCandidate),
    ProvenNone,
    Unknown,
}

enum VerifyOutcome {
    Candidate(SwitchCandidate),
    IdentityMismatch,
    Unavailable,
}

#[derive(Clone)]
struct MatchCacheEntry {
    provider: ProviderKind,
    subject_id: String,
    confidence: f32,
    inserted: Instant,
}

/// Per-provider timeouts (design §7d) and the overall switch budget.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(9);
const DETAILS_TIMEOUT: Duration = Duration::from_secs(5);
const STREAMS_TIMEOUT: Duration = Duration::from_secs(10);
const SWITCH_BUDGET: Duration = Duration::from_secs(12);
/// Alternatives walk budget: 7 providers race in parallel while
/// streams paint separately, so this can be longer than the
/// switch budget without delaying Play. 12 s starved MovieBox/
/// UHDMovies on mobile data (couldn't-check on every title,
/// 2026-12-30); frontend auto-retries anyone still unchecked.
const ALTERNATIVES_BUDGET: Duration = Duration::from_secs(20);
/// How long a rich (verified, multi-name) alias set is trusted
/// before a background refresh. Was 24 h; Phase 1 verification
/// makes a wrong set unlikely, but 6 h bounds the blast radius
/// if one slips through, and a failed refresh keeps serving the
/// stale set so sources cannot flap. A bare title-only result
/// may just be a bad network moment: retry after 30 min.
const ALIAS_RICH_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const ALIAS_BARE_TTL: Duration = Duration::from_secs(30 * 60);
/// Ceiling for one background alias refresh (parallel sources
/// are each capped at 5 s; TMDB alt titles may add a short tail).
const ALIAS_REFRESH_TIMEOUT: Duration = Duration::from_secs(7);
/// Longest `find_alternatives` waits for late aliases to retry
/// providers that missed with the known names. Providers start
/// immediately; this only bounds the retry decision.
const ALIAS_WAIT_CAP: Duration = Duration::from_millis(3500);
/// Longest the addons path waits for alias/ID resolution before
/// falling back to a plain provider search with known names.
const ADDON_ALIAS_GRACE: Duration = Duration::from_millis(2500);

fn alias_ttl(name_count: usize) -> Duration {
    if name_count > 1 {
        ALIAS_RICH_TTL
    } else {
        ALIAS_BARE_TTL
    }
}

/// A bare refresh result never overwrites a rich cached set —
/// that shrink is exactly what made sources flap. A rich result
/// always replaces; bare replaces bare/absent.
fn should_replace_alias(existing_names: Option<usize>, new_names: usize) -> bool {
    match existing_names {
        None => true,
        Some(existing) => new_names > 1 || existing <= 1,
    }
}

/// Per-step timeout capped by the overall deadline. `None` =
/// budget already spent; the caller must report couldn't-check,
/// never proven-none.
fn capped_timeout(step: Duration, deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .map(|remaining| remaining.min(step))
        .filter(|d| !d.is_zero())
}

/// Evict oldest entries until `map` is within `cap` (Phase 4:
/// alias/learned/dead/negative caches were uncapped). `age` maps
/// a value to a sortable timestamp (smaller = older).
fn cap_map<K: Clone + Eq + std::hash::Hash, V>(
    map: &mut HashMap<K, V>,
    cap: usize,
    age: impl Fn(&V) -> i64,
) {
    if map.len() <= cap {
        return;
    }
    let mut keys: Vec<(i64, K)> = map.iter().map(|(k, v)| (age(v), k.clone())).collect();
    keys.sort_by_key(|(a, _)| *a);
    let excess = map.len() - cap;
    for (_, key) in keys.into_iter().take(excess) {
        map.remove(&key);
    }
}

/// Split search variants into two parallel batches: batch 1 is
/// the title (+ season-pack names for series, or the first alt
/// for movies) — the names most likely to hit; batch 2 is the
/// remaining aliases, searched only if batch 1 found no
/// auto-switch-strength match. Was up to 8 sequential searches.
fn variant_batches(base: &[String], season_variants: &[String]) -> (Vec<String>, Vec<String>) {
    let mut first: Vec<String> = Vec::new();
    let mut rest: Vec<String> = Vec::new();
    for (i, variant) in base.iter().enumerate() {
        // Mobile contention (2026-12-31): 8 providers x 2-3
        // variant searches in parallel saturated slow 4G and
        // every search timed out together. Batch 1 is the title
        // only (+ one season-pack name); aliases are batch 2,
        // searched only while the pool lacks a Hindi auto hit.
        if i == 0 {
            first.push(variant.clone());
        } else {
            rest.push(variant.clone());
        }
    }
    // Top aliases' season-pack names are likely hits too, but
    // batch 1 stays bounded: first two season variants now, the
    // rest with batch 2.
    for (i, variant) in season_variants.iter().enumerate() {
        if first.contains(variant) || rest.contains(variant) {
            continue;
        }
        if i < 1 {
            first.push(variant.clone());
        } else {
            rest.push(variant.clone());
        }
    }
    (first, rest)
}

/// Early-exit softening (content-yield phase 4): identity exit
/// stays, but while the pool lacks Hindi the search continues in
/// the background — batch 2, extra tied candidates, learned
/// re-search — bounded by the existing batches/deadline/take(3).
/// Hindi > English > Original strict; multi/dual name no language
/// and never count as Hindi.
fn release_has_hindi(rel: &Release, title: &str) -> bool {
    use crate::providers::language::{
        detect_language_excluding_title, detect_named_languages, is_hindi_label,
    };
    if is_hindi_label(rel.language.as_deref()) {
        return true;
    }
    // Backend language is authoritative when it names a language
    // (or Original): the filename cannot invent Hindi over it.
    if let Some(label) = rel.language.as_deref() {
        if !detect_named_languages(label, false).is_empty()
            || label.eq_ignore_ascii_case("original")
        {
            return false;
        }
    }
    is_hindi_label(detect_language_excluding_title(&rel.filename, title).as_deref())
}

fn candidate_has_hindi_full(cand: &SwitchCandidate, title: &str) -> bool {
    cand.releases
        .iter()
        .any(|r| r.is_full_length() && release_has_hindi(r, title))
}

/// Language named by a search hit's title tag (Hindi dub listing
/// vs Original listing of the same title), for tie-breaking.
fn hit_language_rank(hit: &CatalogItem) -> usize {
    crate::providers::language::label_rank(
        crate::providers::language::title_tag_language(&hit.title).as_deref(),
    )
}

/// Candidate order: identity score first, then language tie-break
/// (Hindi-tagged listing ahead of an equal-score Original one —
/// was subject_id lexicographic, which could cut the Hindi post
/// at take(3)), then subject_id for determinism.
fn sort_candidates(candidates: &mut [(f32, CatalogItem)]) {
    candidates.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| hit_language_rank(&a.1).cmp(&hit_language_rank(&b.1)))
            .then_with(|| a.1.id.value.cmp(&b.1.id.value))
    });
}

/// Batch 2 runs while no auto-strength Hindi-tagged hit is known:
/// an Original listing at 0.95 must not block the Hindi listing
/// batch 2 would find. Identity exit is kept once Hindi is found.
fn needs_batch2(candidates: &[(f32, CatalogItem)]) -> bool {
    !candidates
        .iter()
        .any(|(score, hit)| *score >= AUTO_SWITCH_THRESHOLD && hit_language_rank(hit) == 0)
}

/// Merge releases from another listing of the same title/provider
/// into `base` (tied posts, learned + re-search, addon ID
/// namespaces): duplicates merge mirrors/seeders/language instead
/// of dropping the backup mirror.
fn merge_releases_into(base: &mut Vec<Release>, extra: Vec<Release>) {
    for rel in extra {
        let existing = base.iter_mut().find(|x| {
            x.filename == rel.filename && x.size_bytes == rel.size_bytes
                || x.mirrors
                    .iter()
                    .any(|m| rel.mirrors.iter().any(|n| n.resolver_url == m.resolver_url))
        });
        match existing {
            Some(kept) => {
                for mirror in rel.mirrors {
                    if !kept
                        .mirrors
                        .iter()
                        .any(|m| m.resolver_url == mirror.resolver_url)
                    {
                        kept.mirrors.push(mirror);
                    }
                }
                kept.seeders = match (kept.seeders, rel.seeders) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                crate::providers::language::merge_language_label(&mut kept.language, rel.language);
            }
            None => base.push(rel),
        }
    }
}

/// Single-flight: concurrent callers with the same key share one
/// spawned `produce` run. Each caller waits at most `grace`;
/// a caller that stops waiting does not cancel the run (it
/// still fills caches for the next request). `None` = grace
/// expired or the run failed — couldn't check, not proven-none.
async fn single_flight<T, F, Fut>(
    inflight: &Arc<Mutex<HashMap<String, tokio::sync::watch::Receiver<Option<Option<T>>>>>>,
    key: &str,
    grace: Duration,
    produce: F,
) -> Option<T>
where
    T: Clone + Send + Sync + 'static,
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Option<T>> + Send + 'static,
{
    let mut rx = {
        let mut guard = inflight.lock().ok()?;
        if let Some(existing) = guard.get(key) {
            existing.clone()
        } else {
            let (tx, rx) = tokio::sync::watch::channel::<Option<Option<T>>>(None);
            guard.insert(key.to_string(), rx.clone());
            let inflight = Arc::clone(inflight);
            let key = key.to_string();
            tokio::spawn(async move {
                let result = produce().await;
                let _ = tx.send(Some(result));
                if let Ok(mut guard) = inflight.lock() {
                    guard.remove(&key);
                }
            });
            rx
        }
    };
    tokio::time::timeout(grace, async {
        loop {
            if let Some(done) = rx.borrow().clone() {
                return done;
            }
            if rx.changed().await.is_err() {
                return rx.borrow().clone().flatten();
            }
        }
    })
    .await
    .ok()
    .flatten()
}

const MATCH_CACHE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(15 * 60);
/// How long a proven-dead title stays hidden before it is retried
/// (a CAM-only title may get a real release within the week).
const DEAD_TITLE_TTL_SECS: i64 = 7 * 24 * 60 * 60;

fn dead_titles_path() -> Option<PathBuf> {
    crate::config::data_dir().map(|dir| dir.join("dead_titles.json"))
}

fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn load_dead_titles() -> HashMap<String, i64> {
    let Some(path) = dead_titles_path() else {
        return HashMap::new();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return HashMap::new();
    };
    let map: HashMap<String, i64> = serde_json::from_slice(&bytes).unwrap_or_default();
    let now = unix_now_secs();
    map.into_iter()
        .filter(|(_, at)| now - at < DEAD_TITLE_TTL_SECS)
        .collect()
}

fn save_dead_titles(map: &HashMap<String, i64>) {
    if let Some(path) = dead_titles_path()
        && let Ok(bytes) = serde_json::to_vec(map)
    {
        let _ = crate::cache::atomic_write_file(&path, &bytes);
    }
}

/// Progress events from the switch walk, so the UI can show the §4
/// sequence live: first the trigger ("Only a 15-min preview on MovieBox —
/// checking other providers…"), then each provider as it is tried
/// ("Checking Dramachi…").
#[derive(Debug, Clone, Copy)]
pub enum SwitchProgress {
    /// §1 fired on the preferred provider — a switch is being attempted.
    Trigger { reason: SwitchReason },
    /// A fallback provider is being tried now.
    Trying(ProviderKind),
}

/// Progress callback for the switch walk.
pub type SwitchProgressCallback = Arc<dyn Fn(SwitchProgress) + Send + Sync>;

/// True when a provider error means "unreachable", not "missing".
/// Network / rate-limit / unavailable / timeout are never treated as the
/// title being absent — those go in `NoProviderInfo.unreachable` (§6).
fn is_unreachable_error(err: &ProviderError) -> bool {
    !matches!(err, ProviderError::NotFound)
}

impl Default for PlayoraService {
    fn default() -> Self {
        Self::new()
    }
}

fn search_provider_priority(provider: ProviderKind) -> usize {
    match provider {
        ProviderKind::MovieBox => 0,
        ProviderKind::Addons => 1,
        ProviderKind::Dramachi => 2,
        ProviderKind::FourKHdHub => 3,
        ProviderKind::MoviesDrive => 4,
        ProviderKind::HdHub4u => 5,
        ProviderKind::BollyFlix => 6,
        ProviderKind::UhdMovies => 7,
        ProviderKind::BdixCircleFtp | ProviderKind::BdixDhakaFlix => 4,
    }
}

fn catalog_year(item: &CatalogItem) -> Option<i32> {
    item.year.as_deref().and_then(|year| {
        year.chars().collect::<Vec<_>>().windows(4).find_map(|w| {
            let text: String = w.iter().collect();
            text.parse::<i32>()
                .ok()
                .filter(|y| (1900..=2100).contains(y))
        })
    })
}

/// Same identity? Shared canonical ID = proof; else parsed-base or
/// alias-set equality with type + year guards (name engine).
fn same_catalog_identity(a: &CatalogItem, b: &CatalogItem) -> bool {
    if a.media_type.is_episodic() != b.media_type.is_episodic() {
        return false;
    }
    let episodic = a.media_type.is_episodic();
    let a_primary = parse_title(&a.title, episodic);
    let b_primary = parse_title(&b.title, episodic);
    // Part/cour conflict is different identity even with a shared
    // show-level ID (Part 1 and Part 2 share one IMDb).
    if matches!((a_primary.part, b_primary.part), (Some(x), Some(y)) if x != y) {
        return false;
    }
    if a.ids.shares_any_id(&b.ids) && !a.ids.conflicts_with(&b.ids) {
        return true;
    }
    let a_names: Vec<String> = std::iter::once(a.title.clone())
        .chain(a.alt_titles.iter().cloned())
        .collect();
    let b_names: Vec<String> = std::iter::once(b.title.clone())
        .chain(b.alt_titles.iter().cloned())
        .collect();
    // Season packs of one show are one card (season is a field,
    // not a different title); part conflict already returned
    // above. Alias intersection alone would now reject S1-vs-S2
    // pack names, so an exact primary-base match also counts.
    let primary_base_match = !a_primary.base.is_empty() && a_primary.base == b_primary.base;
    if !primary_base_match && !alias_sets_intersect(&a_names, &b_names, episodic) {
        return false;
    }
    match (catalog_year(a), catalog_year(b)) {
        (Some(x), Some(y)) if x == y => true,
        // Guarded ±1 (Phase 4): providers disagree by a year on
        // release vs air dates, and scoring already accepts ±1 —
        // exact-year catalog identity left duplicate cards. Only
        // an exact primary-base match with equal part may merge
        // across a one-year gap; an alt-title-only match may not
        // (remake risk), and ≥2 years never merges.
        (Some(x), Some(y)) if (x - y).abs() == 1 => {
            !a_primary.base.is_empty()
                && a_primary.base == b_primary.base
                && a_primary.part == b_primary.part
        }
        (Some(_), Some(_)) => false,
        _ => true,
    }
}

/// Index keys for catalog merging: parsed name bases + canonical
/// IDs, so merge lookup is indexed instead of O(n²) pairwise
/// alias re-parsing (Phase 4 performance).
fn catalog_index_keys(item: &CatalogItem) -> Vec<String> {
    let episodic = item.media_type.is_episodic();
    let mut keys: Vec<String> = Vec::new();
    for name in std::iter::once(&item.title).chain(item.alt_titles.iter()) {
        let base = parse_title(name, episodic).base;
        if !base.is_empty() {
            let key = format!("name:{base}");
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    for (field, value) in [
        ("imdb", &item.ids.imdb),
        ("tmdb", &item.ids.tmdb),
        ("tvdb", &item.ids.tvdb),
        ("anilist", &item.ids.anilist),
        ("mal", &item.ids.mal),
        ("kitsu", &item.ids.kitsu),
        ("anidb", &item.ids.anidb),
    ] {
        if let Some(v) = value {
            keys.push(format!("id:{field}:{v}"));
        }
    }
    keys
}

fn catalog_index_add(index: &mut HashMap<String, Vec<usize>>, item: &CatalogItem, entry: usize) {
    for key in catalog_index_keys(item) {
        let list = index.entry(key).or_default();
        if !list.contains(&entry) {
            list.push(entry);
        }
    }
}

fn catalog_index_candidates(index: &HashMap<String, Vec<usize>>, item: &CatalogItem) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for key in catalog_index_keys(item) {
        if let Some(list) = index.get(&key) {
            for &idx in list {
                if !out.contains(&idx) {
                    out.push(idx);
                }
            }
        }
    }
    out.sort_unstable();
    out
}

/// Merge `item` into an existing catalog card, preserving merged
/// IDs and alt titles across a card swap (Phase 4: the swap used
/// to discard the unioned aliases).
fn merge_catalog_card(entry: &mut CatalogItem, item: CatalogItem) {
    entry.ids.merge_checked(&item.ids);
    union_alt_titles(entry, &item);
    let prefer_item = (is_season_pack(entry) && !is_season_pack(&item))
        || search_provider_priority(item.id.provider) < search_provider_priority(entry.id.provider);
    if prefer_item {
        let poster = entry.poster_url.take();
        let old_year = entry.year.take();
        let seasons = entry.season_count;
        let merged_ids = entry.ids.clone();
        let merged_alts = std::mem::take(&mut entry.alt_titles);
        let old_title = entry.title.clone();
        *entry = item;
        entry.ids.merge_checked(&merged_ids);
        for name in std::iter::once(old_title).chain(merged_alts) {
            if !name.eq_ignore_ascii_case(&entry.title)
                && !entry
                    .alt_titles
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(&name))
            {
                entry.alt_titles.push(name);
            }
        }
        if entry.poster_url.is_none() {
            entry.poster_url = poster;
        }
        if entry.year.is_none() {
            entry.year = old_year;
        }
        if entry.season_count.is_none() {
            entry.season_count = seasons;
        }
    } else {
        if entry.poster_url.is_none() {
            entry.poster_url = item.poster_url;
        }
        if entry.year.is_none() {
            entry.year = item.year;
        }
        if entry.season_count.is_none() {
            entry.season_count = item.season_count;
        }
    }
}

fn union_alt_titles(entry: &mut CatalogItem, item: &CatalogItem) {
    for name in std::iter::once(&item.title).chain(item.alt_titles.iter()) {
        if !name.eq_ignore_ascii_case(&entry.title)
            && !entry
                .alt_titles
                .iter()
                .any(|t| t.eq_ignore_ascii_case(name))
        {
            entry.alt_titles.push(name.clone());
        }
    }
}

/// Prefer the base card over a season-pack card for display.
fn is_season_pack(item: &CatalogItem) -> bool {
    parse_title(&item.title, item.media_type.is_episodic())
        .season
        .is_some_and(|n| n >= 2)
}

/// A user-typed search query understood by the name engine
/// (Phase 3): tags/year/season are fields, not poison. Was: the
/// raw query went to every provider ("King [Hindi][CAM]" searched
/// verbatim) and ranking compared the main title only.
#[derive(Debug, Clone)]
struct UserSearchQuery {
    base: String,
    season: Option<u32>,
    year: Option<i32>,
    /// Provider search strings: cleaned base first, then season /
    /// year forms. Alias variants are appended during search.
    variants: Vec<String>,
    /// Alias bases learned from an exact-intersect AniList/Kitsu
    /// hit; searched too, and ranked as exact matches.
    alias_bases: Vec<String>,
}

fn parse_user_query(query: &str) -> UserSearchQuery {
    let raw = query.trim();
    // episodic=false keeps movie parts in the base ("Dune Part
    // Two"); season/year/tags are still extracted as fields.
    let parsed = parse_title(raw, false);
    let base = if parsed.base.is_empty() {
        raw.to_lowercase()
    } else {
        parsed.base
    };
    let mut variants: Vec<String> = vec![base.clone()];
    if let Some(season) = parsed.season {
        for v in [
            format!("{base} season {season}"),
            format!("{base} s{season:02}"),
        ] {
            if !variants.contains(&v) {
                variants.push(v);
            }
        }
    }
    if let Some(year) = parsed.year {
        let v = format!("{base} {year}");
        if !variants.contains(&v) {
            variants.push(v);
        }
    }
    UserSearchQuery {
        base,
        season: parsed.season,
        year: parsed.year,
        variants,
        alias_bases: Vec::new(),
    }
}

/// Alias names for query expansion, from AniList/Kitsu hits whose
/// name set exactly intersects the cleaned query (Phase 1 style
/// verification; search expansion only, never auto-play). Season-
/// incompatible hits (a Season 2 record for a base query) do not
/// count, and hits spanning conflicting years (remakes) expand
/// nothing unless the query year narrows them. AniList + Kitsu
/// records of the same show union their names.
fn alias_expansion_bases(
    query: &UserSearchQuery,
    hits: &[crate::sources::metadata::MetadataHit],
) -> Vec<String> {
    let mut candidates: Vec<&crate::sources::metadata::MetadataHit> = Vec::new();
    for hit in hits {
        let primary = parse_title(&hit.title, true);
        let season_ok = match (query.season, primary.season) {
            (Some(want), Some(got)) => want == got,
            (None, Some(got)) => got <= 1,
            _ => true,
        };
        if !season_ok {
            continue;
        }
        if let (Some(want), Some(got)) = (query.year, parse_year(hit.year.as_deref()))
            && (want - got).abs() > 1
        {
            continue;
        }
        let names: Vec<String> = std::iter::once(hit.title.clone())
            .chain(hit.alt_titles.iter().cloned())
            .collect();
        if alias_sets_intersect(&[query.base.clone()], &names, true) {
            candidates.push(hit);
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }
    let years: Vec<i32> = candidates
        .iter()
        .filter_map(|h| parse_year(h.year.as_deref()))
        .collect();
    if let (Some(min), Some(max)) = (years.iter().min(), years.iter().max())
        && max - min > 1
    {
        // Same name, different eras: expanding would mix remakes.
        return Vec::new();
    }
    let mut names: Vec<String> = vec![query.base.clone()];
    for hit in &candidates {
        names.push(hit.title.clone());
        names.extend(hit.alt_titles.iter().cloned());
    }
    let mut bases: Vec<String> = Vec::new();
    for name in rank_alias_names(&names, 6) {
        let base = parse_title(&name, true).base;
        if base.is_empty() || base == query.base || bases.contains(&base) {
            continue;
        }
        if base.chars().count() > 80 {
            continue;
        }
        bases.push(base);
        if bases.len() >= 2 {
            break;
        }
    }
    bases
}

/// Merge per-provider search hits into one ranked list. Same normalised
/// title + type + compatible year is one card (provider count boosts it:
/// a title found everywhere is the one the user meant); the card keeps
/// the richest metadata (poster/year/seasons filled from any provider).
fn merge_search_results(
    query: &UserSearchQuery,
    grouped: Vec<(ProviderKind, Vec<CatalogItem>)>,
) -> Vec<CatalogItem> {
    struct Entry {
        item: CatalogItem,
        providers: Vec<ProviderKind>,
        first_index: usize,
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut index: HashMap<String, Vec<usize>> = HashMap::new();
    let mut order = 0usize;
    for (provider, items) in grouped {
        for item in items {
            let existing = catalog_index_candidates(&index, &item)
                .into_iter()
                .find(|&idx| same_catalog_identity(&entries[idx].item, &item));
            match existing {
                Some(idx) => {
                    catalog_index_add(&mut index, &item, idx);
                    if !entries[idx].providers.contains(&provider) {
                        entries[idx].providers.push(provider);
                    }
                    merge_catalog_card(&mut entries[idx].item, item);
                }
                None => {
                    catalog_index_add(&mut index, &item, entries.len());
                    entries.push(Entry {
                        item,
                        providers: vec![provider],
                        first_index: order,
                    });
                }
            }
            order += 1;
        }
    }
    // Rank against the cleaned base AND alias bases, checking the
    // item's alt titles too: a card listed under romaji is an
    // exact match for an English query once aliases are known.
    let query_bases: Vec<&str> = std::iter::once(query.base.as_str())
        .chain(query.alias_bases.iter().map(|b| b.as_str()))
        .filter(|b| !b.is_empty())
        .collect();
    let match_rank = |item: &CatalogItem| {
        let episodic = item.media_type.is_episodic();
        let mut best = 3usize;
        for name in std::iter::once(&item.title).chain(item.alt_titles.iter()) {
            let norm = parse_title(name, episodic).base;
            if norm.is_empty() {
                continue;
            }
            for q in &query_bases {
                let rank = if norm == *q {
                    0
                } else if norm.starts_with(q) {
                    1
                } else if norm.contains(q) {
                    2
                } else {
                    3
                };
                best = best.min(rank);
            }
        }
        best
    };
    let season_rank = |item: &CatalogItem| match query.season {
        None => 0usize,
        Some(want) => match parse_title(&item.title, item.media_type.is_episodic()).season {
            Some(got) if got == want => 0,
            None => 1,
            Some(_) => 2,
        },
    };
    let year_rank = |item: &CatalogItem| match query.year {
        None => 0usize,
        Some(want) => match catalog_year(item) {
            Some(got) if got == want => 0,
            None => 1,
            Some(_) => 2,
        },
    };
    entries.sort_by(|a, b| {
        match_rank(&a.item)
            .cmp(&match_rank(&b.item))
            .then_with(|| season_rank(&a.item).cmp(&season_rank(&b.item)))
            .then_with(|| year_rank(&a.item).cmp(&year_rank(&b.item)))
            .then_with(|| b.providers.len().cmp(&a.providers.len()))
            .then_with(|| catalog_year(&b.item).cmp(&catalog_year(&a.item)))
            .then_with(|| a.first_index.cmp(&b.first_index))
    });
    entries.into_iter().map(|entry| entry.item).collect()
}

/// Merge per-provider browse catalogs into one balanced feed: providers
/// are interleaved round-robin (one card each per cycle) so no single
/// provider dominates, and the same title+type+compatible year from
/// several providers collapses into one card at its earliest slot,
/// keeping the richest metadata. Opening the card loads every source.
fn merge_browse_results(grouped: Vec<(ProviderKind, Vec<CatalogItem>)>) -> Vec<CatalogItem> {
    struct Entry {
        item: CatalogItem,
        slot: usize,
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut index: HashMap<String, Vec<usize>> = HashMap::new();
    let max_len = grouped
        .iter()
        .map(|(_, items)| items.len())
        .max()
        .unwrap_or(0);
    let mut slot = 0usize;
    for i in 0..max_len {
        for (_, items) in &grouped {
            let Some(item) = items.get(i) else {
                continue;
            };
            let existing = catalog_index_candidates(&index, item)
                .into_iter()
                .find(|&idx| same_catalog_identity(&entries[idx].item, item));
            match existing {
                Some(idx) => {
                    catalog_index_add(&mut index, item, idx);
                    merge_catalog_card(&mut entries[idx].item, item.clone());
                }
                None => {
                    catalog_index_add(&mut index, item, entries.len());
                    entries.push(Entry {
                        item: item.clone(),
                        slot,
                    });
                }
            }
            slot += 1;
        }
    }
    entries.sort_by_key(|entry| entry.slot);
    entries.into_iter().map(|entry| entry.item).collect()
}

/// Canonical dead-title match (Phase 4): the dead key is
/// base|year|type|season|part. A catalog card matches when its
/// key matches exactly, when only the episodic flavour differs
/// (anime vs series — providers label the same show both ways),
/// or when the card has no year and base/type/season/part agree
/// with a dead entry. A known different year never matches.
fn dead_key_matches(dead: &HashMap<String, i64>, item: &CatalogItem) -> bool {
    let year = crate::providers::matcher::parse_year(item.year.as_deref());
    if dead.contains_key(&match_cache_key(&item.title, year, item.media_type)) {
        return true;
    }
    if item.media_type.is_episodic() {
        let other = if item.media_type == MediaType::Anime {
            MediaType::Series
        } else {
            MediaType::Anime
        };
        if dead.contains_key(&match_cache_key(&item.title, year, other)) {
            return true;
        }
    }
    // A dead base show (marked at movie/S1E1) also hides its
    // season-pack cards: same show, no full copy anywhere.
    let parsed_item = parse_title(&item.title, item.media_type.is_episodic());
    if parsed_item.season.is_some_and(|n| n >= 2) {
        for base_season in [None, Some(1)] {
            let mut base_title = parsed_item.base.clone();
            if let Some(n) = base_season {
                base_title = format!("{base_title} season {n}");
            }
            for media_type in [item.media_type, MediaType::Anime, MediaType::Series] {
                if dead.contains_key(&match_cache_key(&base_title, year, media_type)) {
                    return true;
                }
            }
        }
    }
    if year.is_none() {
        let parsed = parsed_item;
        let type_str = match item.media_type {
            MediaType::Movie => "movie",
            MediaType::Series => "series",
            MediaType::Anime => "anime",
        };
        let season = parsed.season.map(|n| n.to_string()).unwrap_or_default();
        let part = parsed.part.map(|n| n.to_string()).unwrap_or_default();
        return dead.keys().any(|key| {
            let fields: Vec<&str> = key.split('|').collect();
            fields.len() >= 5
                && fields[0] == parsed.base
                && (fields[2] == type_str
                    || (item.media_type.is_episodic() && matches!(fields[2], "series" | "anime")))
                && fields[3] == format!("s{season}")
                && fields[4] == format!("p{part}")
        });
    }
    false
}

impl PlayoraService {
    pub fn new() -> Self {
        let http_client = crate::net::http_client_builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        let crosswalk = CrosswalkIndex::new();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let cw = crosswalk.clone();
            let hc = http_client.clone();
            handle.spawn(async move {
                cw.ensure_hydrated(&hc).await;
            });
        }

        Self {
            client: MovieBoxClient::new(),
            fourk_client: FourKHdHubClient::new().ok(),
            circleftp_client: CircleFtpClient::new(),
            dhakaflix_client: DhakaFlixClient::new(),
            addon_client: crate::providers::addons::AddonClient::new(),
            dramachi_client: crate::providers::dramachi::DramachiClient::new(),
            moviesdrive_client: WpClient::new(MOVIESDRIVE),
            hdhub4u_client: WpClient::new(HDHUB4U),
            uhdmovies_client: WpClient::new(UHDMOVIES),
            bollyflix_client: WpClient::new(BOLLYFLIX),
            http_client,
            crosswalk,
            router: SourceRouter::new(),
            match_cache: Arc::new(Mutex::new(HashMap::new())),
            negative_cache: Arc::new(Mutex::new(HashMap::new())),
            dead_titles: Arc::new(Mutex::new(load_dead_titles())),
            learned: Arc::new(Mutex::new(load_learned())),
            alias_cache: Arc::new(Mutex::new(HashMap::new())),
            alias_inflight: Arc::new(Mutex::new(HashMap::new())),
            alternatives_inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn wp_client(&self, kind: ProviderKind) -> Option<&WpClient> {
        match kind {
            ProviderKind::MoviesDrive => Some(&self.moviesdrive_client),
            ProviderKind::HdHub4u => Some(&self.hdhub4u_client),
            ProviderKind::UhdMovies => Some(&self.uhdmovies_client),
            ProviderKind::BollyFlix => Some(&self.bollyflix_client),
            _ => None,
        }
    }

    pub fn source_health(&self) -> Vec<SourceHealthSnapshot> {
        self.router.snapshots()
    }

    pub async fn fetch_wyzie_subtitles(
        &self,
        title: &str,
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        seed_ids: Option<&CanonicalIds>,
    ) -> Vec<SubtitleOption> {
        let cfg = crate::config::load();
        let ids = crate::sources::metadata::resolve_canonical_ids(
            &self.http_client,
            &self.crosswalk,
            title,
            year,
            media_type,
            seed_ids,
            cfg.tmdb_api_key.as_deref(),
        )
        .await;
        let Some(target_id) = ids.imdb.as_deref().or(ids.tmdb_numeric()) else {
            return Vec::new();
        };
        let pref_lang = if cfg.caption_language.trim().is_empty() {
            None
        } else {
            Some(cfg.caption_language.as_str())
        };
        crate::sources::subtitles::wyzie::search_wyzie(
            &self.http_client,
            target_id,
            season,
            episode,
            pref_lang,
            cfg.wyzie_api_key.as_deref(),
        )
        .await
    }

    pub fn capabilities(&self, provider: ProviderKind) -> crate::providers::ProviderCapabilities {
        match provider {
            ProviderKind::MovieBox => Provider::capabilities(&self.client),
            ProviderKind::FourKHdHub => self
                .fourk_client
                .as_ref()
                .map(Provider::capabilities)
                .unwrap_or_default(),
            ProviderKind::BdixCircleFtp => Provider::capabilities(&self.circleftp_client),
            ProviderKind::BdixDhakaFlix => Provider::capabilities(&self.dhakaflix_client),
            ProviderKind::Addons => Provider::capabilities(&self.addon_client),
            ProviderKind::Dramachi => Provider::capabilities(&self.dramachi_client),
            ProviderKind::MoviesDrive => Provider::capabilities(&self.moviesdrive_client),
            ProviderKind::HdHub4u => Provider::capabilities(&self.hdhub4u_client),
            ProviderKind::UhdMovies => Provider::capabilities(&self.uhdmovies_client),
            ProviderKind::BollyFlix => Provider::capabilities(&self.bollyflix_client),
        }
    }

    pub async fn suggest(&self, query: &str) -> Result<Vec<String>, String> {
        let payload = self
            .client
            .suggest(query)
            .await
            .map_err(|e| e.to_string())?;
        Ok(crate::providers::moviebox::adapt::moviebox_suggest_json_to_strings(&payload))
    }

    async fn search_typed_live(
        &self,
        provider: ProviderKind,
        query: &str,
        page: usize,
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        match provider {
            ProviderKind::MovieBox => Provider::search(&self.client, query, page).await,
            ProviderKind::FourKHdHub => {
                let fourk = self.fourk_client.as_ref().ok_or_else(|| {
                    ProviderError::Unavailable("4KHDHub is unavailable".to_string())
                })?;
                Provider::search(fourk, query, page).await
            }
            ProviderKind::BdixCircleFtp => {
                Provider::search(&self.circleftp_client, query, page).await
            }
            ProviderKind::BdixDhakaFlix => {
                Provider::search(&self.dhakaflix_client, query, page).await
            }
            ProviderKind::Addons => Provider::search(&self.addon_client, query, page).await,
            ProviderKind::Dramachi => Provider::search(&self.dramachi_client, query, page).await,
            ProviderKind::MoviesDrive => {
                Provider::search(&self.moviesdrive_client, query, page).await
            }
            ProviderKind::HdHub4u => Provider::search(&self.hdhub4u_client, query, page).await,
            ProviderKind::UhdMovies => Provider::search(&self.uhdmovies_client, query, page).await,
            ProviderKind::BollyFlix => Provider::search(&self.bollyflix_client, query, page).await,
        }
    }

    /// Cache-first search with stale-while-revalidate:
    /// hit = instant answer + quiet background refresh when >1h old.
    /// BDIX is never cached (LAN-only).
    pub async fn search_typed(
        &self,
        provider: ProviderKind,
        query: &str,
        page: usize,
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        if provider.is_bdix() {
            return self.search_typed_live(provider, query, page).await;
        }
        let query_owned = query.to_string();
        let cached = tokio::task::spawn_blocking(move || {
            crate::cache::get_provider_search_cache_typed(provider, &query_owned, page)
        })
        .await
        .ok()
        .flatten();
        if let Some(items) = cached {
            let age = crate::cache::provider_search_cache_age(provider, query, page);
            if age
                .map(|a| a > Duration::from_secs(60 * 60))
                .unwrap_or(false)
            {
                let svc = self.clone();
                let q = query.to_string();
                let _ = tokio::spawn(async move {
                    if let Ok(fresh) = svc.search_typed_live(provider, &q, page).await {
                        crate::cache::set_provider_search_cache_typed(provider, &q, page, &fresh);
                    }
                });
            }
            return Ok(items);
        }
        let items = self.search_typed_live(provider, query, page).await?;
        crate::cache::set_provider_search_cache_typed(provider, query, page, &items);
        Ok(items)
    }

    /// Cache-first browse with background refresh when >15m old.
    async fn provider_browse_catalog(
        &self,
        provider: ProviderKind,
        page: usize,
        anime: bool,
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        if provider.is_bdix() || provider == ProviderKind::Addons {
            return self
                .provider_browse_catalog_live(provider, page, anime)
                .await;
        }
        let cached = tokio::task::spawn_blocking(move || {
            crate::cache::get_provider_browse_cache_typed(provider, page, anime)
        })
        .await
        .ok()
        .flatten();
        if let Some(items) = cached {
            let age = crate::cache::provider_browse_cache_age(provider, page, anime);
            if age
                .map(|a| a > Duration::from_secs(15 * 60))
                .unwrap_or(false)
            {
                let svc = self.clone();
                let _ = tokio::spawn(async move {
                    if let Ok(fresh) = svc
                        .provider_browse_catalog_live(provider, page, anime)
                        .await
                    {
                        crate::cache::set_provider_browse_cache_typed(
                            provider, page, anime, &fresh,
                        );
                    }
                });
            }
            return Ok(items);
        }
        let items = self
            .provider_browse_catalog_live(provider, page, anime)
            .await?;
        crate::cache::set_provider_browse_cache_typed(provider, page, anime, &items);
        Ok(items)
    }

    /// Cache-first details with background refresh when >6h old.
    pub async fn details_typed(
        &self,
        provider: ProviderKind,
        subject_id: &str,
    ) -> Result<MediaDetails, ProviderError> {
        if provider.is_bdix() {
            return self.details_typed_live(provider, subject_id).await;
        }
        let id_owned = subject_id.to_string();
        let cached = tokio::task::spawn_blocking(move || {
            crate::cache::get_provider_details_cache_typed(provider, &id_owned)
        })
        .await
        .ok()
        .flatten();
        if let Some(details) = cached {
            let age = crate::cache::provider_details_cache_age(provider, subject_id);
            if age
                .map(|a| a > Duration::from_secs(6 * 60 * 60))
                .unwrap_or(false)
            {
                let svc = self.clone();
                let id = subject_id.to_string();
                let _ = tokio::spawn(async move {
                    if let Ok(fresh) = svc.details_typed_live(provider, &id).await {
                        crate::cache::set_provider_details_cache_typed(provider, &id, &fresh);
                    }
                });
            }
            return Ok(details);
        }
        let details = self.details_typed_live(provider, subject_id).await?;
        crate::cache::set_provider_details_cache_typed(provider, subject_id, &details);
        Ok(details)
    }

    /// Search the given providers with each variant in parallel.
    /// One slow/down provider (or variant) never hides the rest;
    /// the first error is kept for the all-failed case.
    async fn search_providers_variants(
        &self,
        providers: &[ProviderKind],
        variants: &[String],
    ) -> (Vec<(ProviderKind, Vec<CatalogItem>)>, Option<ProviderError>) {
        let searches = providers.iter().copied().flat_map(|provider| {
            variants.iter().map(move |variant| async move {
                let started = Instant::now();
                let result = tokio::time::timeout(
                    Duration::from_secs(6),
                    self.search_typed(provider, variant, 1),
                )
                .await;
                // Health is recorded once per provider below,
                // not per variant: two variant failures in one
                // query must not trip the breaker (§3).
                let result = match result {
                    Ok(Ok(items)) => Ok(items),
                    Ok(Err(e)) => Err(e),
                    Err(_) => Err(ProviderError::Network(format!(
                        "{} search timed out",
                        provider.label()
                    ))),
                };
                (provider, started.elapsed(), result)
            })
        });
        let mut grouped: Vec<(ProviderKind, Vec<CatalogItem>)> = Vec::new();
        let mut first_error: Option<ProviderError> = None;
        let mut health: std::collections::HashMap<
            ProviderKind,
            (bool, Duration, Option<ProviderError>),
        > = std::collections::HashMap::new();
        for (provider, elapsed, result) in futures::future::join_all(searches).await {
            let entry = health.entry(provider).or_insert((false, elapsed, None));
            match result {
                Ok(items) => {
                    entry.0 = true;
                    grouped.push((provider, items));
                }
                Err(e) => {
                    if entry.2.is_none() {
                        entry.2 = Some(e.clone());
                    }
                    if first_error.is_none() {
                        first_error = Some(e);
                    }
                }
            }
        }
        for (provider, (any_ok, elapsed, err)) in health {
            if any_ok {
                self.router.record_success(provider, elapsed);
            } else if let Some(e) = err {
                self.router.record_failure(provider, &e);
            }
        }
        (grouped, first_error)
    }

    /// AniList + Kitsu in parallel for query alias expansion (and,
    /// on the unified path, addon catalog cards). Time-boxed well
    /// under the provider round so a slow metadata source cannot
    /// hold search hostage; expiry = no expansion, never an error.
    async fn alias_lookup_hits(&self, base: &str) -> Vec<crate::sources::metadata::MetadataHit> {
        let lookup = async {
            let (anilist, kitsu) = tokio::join!(
                crate::sources::metadata::anilist::search_anime(&self.http_client, base, 1, 8),
                crate::sources::metadata::kitsu::search_anime(&self.http_client, base, 8),
            );
            anilist.into_iter().chain(kitsu).collect::<Vec<_>>()
        };
        tokio::time::timeout(Duration::from_millis(2500), lookup)
            .await
            .unwrap_or_default()
    }

    /// User search with name-engine understanding (Phase 3), for
    /// both the unified All search and a single source chip: the
    /// query is cleaned (tags/year/season as fields), providers
    /// are searched with cleaned + season/year variants while the
    /// alias lookup runs in parallel, then any exact-intersect
    /// alias names get a second provider round. Results merge
    /// into one card per title, dead titles drop, and alias
    /// matches rank as exact. Chip isolation is preserved: only
    /// `providers` are ever searched, and addon catalog cards are
    /// added only on the unified path (`anime_catalog`).
    async fn search_user_query(
        &self,
        providers: &[ProviderKind],
        query: &str,
        anime_catalog: bool,
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        let mut parsed = parse_user_query(query);
        let (first, alias_hits) = tokio::join!(
            self.search_providers_variants(providers, &parsed.variants),
            self.alias_lookup_hits(&parsed.base),
        );
        let (mut grouped, mut first_error) = first;

        parsed.alias_bases = alias_expansion_bases(&parsed, &alias_hits);
        let mut alias_variants: Vec<String> = Vec::new();
        for base in &parsed.alias_bases {
            if !parsed.variants.contains(base) && !alias_variants.contains(base) {
                alias_variants.push(base.clone());
            }
        }
        if let (Some(season), Some(top)) = (parsed.season, parsed.alias_bases.first()) {
            let v = format!("{top} season {season}");
            if !parsed.variants.contains(&v) && !alias_variants.contains(&v) {
                alias_variants.push(v);
            }
        }
        if !alias_variants.is_empty() {
            let (more, err) = self
                .search_providers_variants(providers, &alias_variants)
                .await;
            grouped.extend(more);
            if first_error.is_none() {
                first_error = err;
            }
        }

        if anime_catalog && !alias_hits.is_empty() {
            let anime_items: Vec<CatalogItem> = alias_hits
                .into_iter()
                .filter_map(|mut h| {
                    self.crosswalk.enrich(&mut h.ids);
                    let key =
                        match_cache_key(&h.title, parse_year(h.year.as_deref()), h.media_type);
                    self.crosswalk.register(Some(&key), h.ids.clone());
                    h.into_addon_catalog_item()
                })
                .collect();
            if !anime_items.is_empty() {
                grouped.push((ProviderKind::Addons, anime_items));
            }
        }
        if grouped.is_empty() {
            return Err(first_error.unwrap_or_else(|| {
                ProviderError::Unavailable("Search is unavailable".to_string())
            }));
        }
        Ok(self.drop_dead_titles(merge_search_results(&parsed, grouped)))
    }

    /// One search across every enabled non-BDIX provider (MovieBox,
    /// 4KHDHub, Dramachi and Stremio addons). Home, Browse and Cmd+K all
    /// call this through `search_media`, so the same query returns the
    /// same merged results everywhere.
    pub async fn search_all(
        &self,
        query: &str,
        enabled: &[ProviderKind],
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        let mut providers: Vec<ProviderKind> = Vec::new();
        for provider in enabled {
            if provider.is_bdix() || providers.contains(provider) {
                continue;
            }
            if *provider == ProviderKind::Addons
                && !crate::config::load_addons()
                    .iter()
                    .any(|a| a.enabled && (a.provides_catalog || a.provides_meta))
            {
                continue;
            }
            providers.push(*provider);
        }
        if providers.is_empty() {
            return Ok(Vec::new());
        }
        let addons_enabled = providers.contains(&ProviderKind::Addons)
            || crate::config::load_addons()
                .iter()
                .any(|a| a.enabled && a.provides_stream);
        self.search_user_query(&providers, query, addons_enabled)
            .await
    }

    /// Single-source search (the source chips): same query
    /// cleaning/expansion, merging and dead-title filter as the
    /// unified search, but only this provider is searched. Was a
    /// raw single search bypassing all of it.
    pub async fn search_provider_query(
        &self,
        provider: ProviderKind,
        query: &str,
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        self.search_user_query(&[provider], query, false).await
    }

    pub async fn fetch_addon_catalog(
        &self,
        manifest_url: &str,
        r#type: &str,
        catalog_id: &str,
    ) -> Result<Vec<CatalogItem>, String> {
        let manifest_clone = manifest_url.to_string();
        let type_clone = r#type.to_string();
        let cat_id_clone = catalog_id.to_string();
        if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
            crate::cache::get_addon_catalog_cache_typed(&manifest_clone, &type_clone, &cat_id_clone)
        })
        .await
        {
            return Ok(cached);
        }

        let base_url = crate::providers::addons::AddonClient::base_addon_url(manifest_url);
        let metas = self
            .addon_client
            .fetch_catalog(&base_url, r#type, catalog_id, None)
            .await
            .map_err(|e| e.to_string())?;

        let items: Vec<CatalogItem> = metas
            .iter()
            .map(crate::providers::addons::adapter::meta_to_catalog_item)
            .collect();

        let manifest_clone = manifest_url.to_string();
        let type_clone = r#type.to_string();
        let cat_id_clone = catalog_id.to_string();
        let items_clone = items.clone();
        tokio::task::spawn_blocking(move || {
            crate::cache::set_addon_catalog_cache_typed(
                &manifest_clone,
                &type_clone,
                &cat_id_clone,
                &items_clone,
            );
        });
        Ok(items)
    }

    /// Addon catalog with a Stremio extra (e.g. `genre=Animation`,
    /// `skip=50`). The extra is part of the cache key so a genre page
    /// never serves the plain top catalog or vice versa.
    pub async fn fetch_addon_catalog_extra(
        &self,
        manifest_url: &str,
        r#type: &str,
        catalog_id: &str,
        extra: &str,
    ) -> Result<Vec<CatalogItem>, String> {
        let cache_id = format!("{catalog_id}/{extra}");
        let manifest_clone = manifest_url.to_string();
        let type_clone = r#type.to_string();
        let cache_clone = cache_id.clone();
        if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
            crate::cache::get_addon_catalog_cache_typed(&manifest_clone, &type_clone, &cache_clone)
        })
        .await
        {
            return Ok(cached);
        }
        let base_url = crate::providers::addons::AddonClient::base_addon_url(manifest_url);
        let metas = self
            .addon_client
            .fetch_catalog(&base_url, r#type, catalog_id, Some(extra))
            .await
            .map_err(|e| e.to_string())?;
        let items: Vec<CatalogItem> = metas
            .iter()
            .map(crate::providers::addons::adapter::meta_to_catalog_item)
            .collect();
        let manifest_clone = manifest_url.to_string();
        let type_clone = r#type.to_string();
        let items_clone = items.clone();
        tokio::task::spawn_blocking(move || {
            crate::cache::set_addon_catalog_cache_typed(
                &manifest_clone,
                &type_clone,
                &cache_id,
                &items_clone,
            );
        });
        Ok(items)
    }

    /// One provider's genuine browse catalog. `anime` selects each
    /// provider's real anime source:
    /// - Dramachi: newest additions filtered on category/content=anime
    /// - 4KHDHub: its /category/anime/ listing
    /// - Addons: Cinemeta top catalog with genre=Animation (verified
    ///   live; Animation genre, so some western animation is included)
    /// - MovieBox: homepage subjects whose own genre says Animation
    ///   (no verified anime tab; empty when none carry the genre)
    async fn provider_browse_catalog_live(
        &self,
        provider: ProviderKind,
        page: usize,
        anime: bool,
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        match provider {
            ProviderKind::MovieBox => {
                let payload = self
                    .client
                    .get_homepage("2", page)
                    .await
                    .map_err(ProviderError::from)?;
                if anime {
                    Ok(
                        crate::providers::moviebox::adapt::moviebox_homepage_anime_json_to_catalog(
                            &payload,
                        ),
                    )
                } else {
                    Ok(
                        crate::providers::moviebox::adapt::moviebox_homepage_json_to_catalog(
                            &payload,
                        )
                        .0,
                    )
                }
            }
            ProviderKind::FourKHdHub => {
                let fourk = self.fourk_client.as_ref().ok_or_else(|| {
                    ProviderError::Unavailable("4KHDHub is unavailable".to_string())
                })?;
                if anime {
                    fourk.anime_catalog(page).await.map_err(ProviderError::from)
                } else {
                    fourk
                        .latest_catalog(page)
                        .await
                        .map_err(ProviderError::from)
                }
            }
            ProviderKind::Dramachi => {
                if anime {
                    self.dramachi_client
                        .anime_catalog(page)
                        .await
                        .map_err(ProviderError::from)
                } else {
                    self.dramachi_client
                        .recent_catalog(page)
                        .await
                        .map_err(ProviderError::from)
                }
            }
            ProviderKind::Addons => {
                let catalog_addons: Vec<_> = crate::config::load_addons()
                    .into_iter()
                    .filter(|a| a.enabled && a.provides_catalog)
                    .collect();
                if catalog_addons.is_empty() {
                    return Err(ProviderError::Unavailable(
                        "No catalog addon enabled".to_string(),
                    ));
                }
                let skip = (page.max(1) - 1) * 50;
                let extra = if anime {
                    if skip > 0 {
                        format!("genre=Animation&skip={skip}")
                    } else {
                        "genre=Animation".to_string()
                    }
                } else if skip > 0 {
                    format!("skip={skip}")
                } else {
                    String::new()
                };
                let mut combined = Vec::new();
                let mut seen = std::collections::HashSet::new();
                for addon in &catalog_addons {
                    for r#type in ["series", "movie"] {
                        let result = if extra.is_empty() {
                            self.fetch_addon_catalog(&addon.manifest_url, r#type, "top")
                                .await
                        } else {
                            self.fetch_addon_catalog_extra(
                                &addon.manifest_url,
                                r#type,
                                "top",
                                &extra,
                            )
                            .await
                        };
                        if let Ok(items) = result {
                            for item in items {
                                if seen.insert(item.id.clone()) {
                                    combined.push(item);
                                }
                            }
                        }
                    }
                }
                if combined.is_empty() {
                    return Err(ProviderError::Unavailable(
                        "Stremio catalog unavailable".to_string(),
                    ));
                }
                Ok(combined)
            }
            ProviderKind::MoviesDrive
            | ProviderKind::HdHub4u
            | ProviderKind::UhdMovies
            | ProviderKind::BollyFlix => {
                let client = self
                    .wp_client(provider)
                    .ok_or_else(|| ProviderError::Unavailable("Source unavailable".to_string()))?;
                if anime {
                    client
                        .search("anime hindi")
                        .await
                        .map_err(ProviderError::from)
                } else {
                    client.latest(page).await.map_err(ProviderError::from)
                }
            }
            ProviderKind::BdixCircleFtp | ProviderKind::BdixDhakaFlix => Err(
                ProviderError::Unavailable("BDIX has no browse catalog".to_string()),
            ),
        }
    }

    /// Merged Browse feed: every enabled provider together, balanced
    /// round-robin, duplicates merged into one card. `anime` selects
    /// each provider's anime source (see provider_browse_catalog).
    /// One slow/down provider never hides the others.
    pub async fn merged_browse_catalog(
        &self,
        enabled: &[ProviderKind],
        page: usize,
        anime: bool,
    ) -> Result<Vec<CatalogItem>, ProviderError> {
        let mut providers: Vec<ProviderKind> = Vec::new();
        for provider in enabled {
            if provider.is_bdix() || providers.contains(provider) {
                continue;
            }
            if *provider == ProviderKind::Addons
                && !crate::config::load_addons()
                    .iter()
                    .any(|a| a.enabled && a.provides_catalog)
            {
                continue;
            }
            providers.push(*provider);
        }
        if providers.is_empty() {
            return Ok(Vec::new());
        }
        // Anime-native first so the feed opens with real anime; the
        // round-robin keeps every provider equally present after that.
        if anime {
            providers.sort_by_key(|p| match p {
                ProviderKind::Dramachi => 0,
                ProviderKind::FourKHdHub => 1,
                ProviderKind::Addons => 2,
                ProviderKind::MovieBox => 3,
                _ => 4,
            });
        }
        let fetches = providers.iter().copied().map(|provider| async move {
            let result = tokio::time::timeout(
                Duration::from_secs(6),
                self.provider_browse_catalog(provider, page, anime),
            )
            .await;
            let result = match result {
                Ok(result) => result,
                Err(_) => Err(ProviderError::Network(format!(
                    "{} browse timed out",
                    provider.label()
                ))),
            };
            (provider, result)
        });
        let (browse_results, anilist_browse) =
            tokio::join!(futures::future::join_all(fetches), async {
                if !anime {
                    return Vec::new();
                }
                let mut hits =
                    crate::sources::metadata::anilist::trending_anime(&self.http_client, page, 16)
                        .await;
                if hits.is_empty() {
                    hits = crate::sources::metadata::kitsu::trending_anime(&self.http_client, 16)
                        .await;
                }
                hits.into_iter()
                    .filter_map(|mut h| {
                        self.crosswalk.enrich(&mut h.ids);
                        let key = match_cache_key(
                            &h.title,
                            crate::providers::matcher::parse_year(h.year.as_deref()),
                            h.media_type,
                        );
                        self.crosswalk.register(Some(&key), h.ids.clone());
                        h.into_addon_catalog_item()
                    })
                    .collect::<Vec<_>>()
            });
        let mut grouped: Vec<(ProviderKind, Vec<CatalogItem>)> = Vec::new();
        if anime && !anilist_browse.is_empty() {
            grouped.push((ProviderKind::Addons, anilist_browse));
        }
        let mut first_error: Option<ProviderError> = None;
        for (provider, result) in browse_results {
            match result {
                Ok(items) if !items.is_empty() => grouped.push((provider, items)),
                Ok(_) => {}
                Err(e) => {
                    if first_error.is_none() {
                        first_error = Some(e);
                    }
                }
            }
        }
        if grouped.is_empty() {
            return Err(first_error.unwrap_or_else(|| {
                ProviderError::Unavailable("Browse is unavailable".to_string())
            }));
        }
        Ok(self.drop_dead_titles(merge_browse_results(grouped)))
    }

    async fn details_typed_live(
        &self,
        provider: ProviderKind,
        subject_id: &str,
    ) -> Result<MediaDetails, ProviderError> {
        let mut details = match provider {
            ProviderKind::MovieBox => Provider::details(&self.client, subject_id).await,
            ProviderKind::FourKHdHub => {
                let fourk = self.fourk_client.as_ref().ok_or_else(|| {
                    ProviderError::Unavailable("4KHDHub is unavailable".to_string())
                })?;
                Provider::details(fourk, subject_id).await
            }
            ProviderKind::BdixCircleFtp => {
                Provider::details(&self.circleftp_client, subject_id).await
            }
            ProviderKind::BdixDhakaFlix => {
                Provider::details(&self.dhakaflix_client, subject_id).await
            }
            ProviderKind::Addons => Provider::details(&self.addon_client, subject_id).await,
            ProviderKind::Dramachi => Provider::details(&self.dramachi_client, subject_id).await,
            ProviderKind::MoviesDrive => {
                Provider::details(&self.moviesdrive_client, subject_id).await
            }
            ProviderKind::HdHub4u => Provider::details(&self.hdhub4u_client, subject_id).await,
            ProviderKind::UhdMovies => Provider::details(&self.uhdmovies_client, subject_id).await,
            ProviderKind::BollyFlix => Provider::details(&self.bollyflix_client, subject_id).await,
        }?;
        self.crosswalk.enrich(&mut details.ids);
        let key = match_cache_key(
            &details.title,
            crate::providers::matcher::parse_year(details.year.as_deref()),
            details.media_type,
        );
        self.crosswalk.register(Some(&key), details.ids.clone());
        Ok(details)
    }

    pub async fn episode_streams_typed(
        &self,
        provider: ProviderKind,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, ProviderError> {
        let started = Instant::now();
        let res = match provider {
            ProviderKind::MovieBox => {
                crate::providers::ReleaseProvider::episode_streams(
                    &self.client,
                    id,
                    season,
                    episode,
                )
                .await
            }
            ProviderKind::FourKHdHub => {
                let client = self.fourk_client.as_ref().ok_or_else(|| {
                    ProviderError::Unavailable("4KHDHub is unavailable".to_string())
                })?;
                client.episode_streams(id, season, episode).await
            }
            ProviderKind::Dramachi => {
                ReleaseProvider::episode_streams(&self.dramachi_client, id, season, episode).await
            }
            ProviderKind::Addons => {
                let addons = crate::config::load_addons();
                let clean = crate::providers::addons::clean_addon_subject_id(id);
                let mut ids = CanonicalIds::from_subject_id(clean);
                self.crosswalk.enrich(&mut ids);
                let is_series = season > 0 || episode > 0;
                let learned_counts = self
                    .learned_by_ids(&ids)
                    .map(|e| e.counts_by_season())
                    .unwrap_or_default();
                let absolute = if is_series {
                    absolute_episode_by_season(&learned_counts, season, episode)
                } else {
                    None
                };
                let mut candidate_ids =
                    ids.stremio_stream_ids_mapped(is_series, season, episode, absolute);
                if candidate_ids.is_empty() {
                    let fallback_id = if is_series && episode > 0 {
                        let suffix = format!(":{season}:{episode}");
                        if clean.ends_with(&suffix) {
                            clean.to_string()
                        } else {
                            format!("{clean}{suffix}")
                        }
                    } else {
                        clean.to_string()
                    };
                    candidate_ids.push(fallback_id);
                }
                let (rels, errs) = crate::providers::addons::aggregate_streams_for_ids_mapped(
                    &self.addon_client,
                    &addons,
                    &candidate_ids,
                    season,
                    episode,
                    is_series,
                    absolute,
                )
                .await;
                if rels.is_empty() && !errs.is_empty() {
                    Err(ProviderError::Unavailable(errs.join("; ")))
                } else {
                    Ok(rels)
                }
            }
            ProviderKind::MoviesDrive => {
                ReleaseProvider::episode_streams(&self.moviesdrive_client, id, season, episode)
                    .await
            }
            ProviderKind::HdHub4u => {
                ReleaseProvider::episode_streams(&self.hdhub4u_client, id, season, episode).await
            }
            ProviderKind::UhdMovies => {
                ReleaseProvider::episode_streams(&self.uhdmovies_client, id, season, episode).await
            }
            ProviderKind::BollyFlix => {
                ReleaseProvider::episode_streams(&self.bollyflix_client, id, season, episode).await
            }
            ProviderKind::BdixCircleFtp => {
                self.circleftp_client
                    .episode_streams(id, season, episode)
                    .await
            }
            ProviderKind::BdixDhakaFlix => {
                self.dhakaflix_client
                    .episode_streams(id, season, episode)
                    .await
            }
        };
        match &res {
            Ok(_) => self.router.record_success(provider, started.elapsed()),
            Err(e) => self.router.record_failure(provider, e),
        }
        res
    }

    /// §2 try order for a content type, filtered to `enabled`, minus the
    /// preferred provider. BDIX is never in the order (Bangladesh-only,
    /// unreachable from India). Addons only when a stream addon is actually
    /// installed — the default install is Cinemeta only, which serves zero
    /// streams.
    pub fn fallback_order(
        media_type: MediaType,
        preferred: ProviderKind,
        enabled: &[ProviderKind],
    ) -> Vec<ProviderKind> {
        let base: &[ProviderKind] = match media_type {
            MediaType::Anime => &[
                ProviderKind::Addons,
                ProviderKind::Dramachi,
                ProviderKind::MoviesDrive,
                ProviderKind::HdHub4u,
                ProviderKind::FourKHdHub,
                ProviderKind::BollyFlix,
                ProviderKind::UhdMovies,
            ],
            MediaType::Series => &[
                ProviderKind::MoviesDrive,
                ProviderKind::HdHub4u,
                ProviderKind::Dramachi,
                ProviderKind::FourKHdHub,
                ProviderKind::Addons,
                ProviderKind::BollyFlix,
                ProviderKind::UhdMovies,
            ],
            MediaType::Movie => &[
                ProviderKind::FourKHdHub,
                ProviderKind::HdHub4u,
                ProviderKind::MoviesDrive,
                ProviderKind::Dramachi,
                ProviderKind::Addons,
                ProviderKind::BollyFlix,
                ProviderKind::UhdMovies,
            ],
        };
        let has_stream_addon = base.contains(&ProviderKind::Addons)
            && crate::config::load_addons()
                .iter()
                .any(|a| a.enabled && a.provides_stream);
        base.iter()
            .copied()
            .filter(|p| {
                *p != preferred
                    && !p.is_bdix()
                    && enabled.contains(p)
                    && (*p != ProviderKind::Addons || has_stream_addon)
            })
            .collect()
    }

    pub fn ranked_fallback_order(
        &self,
        media_type: MediaType,
        preferred: ProviderKind,
        enabled: &[ProviderKind],
    ) -> Vec<ProviderKind> {
        let has_stream_addon = crate::config::load_addons()
            .iter()
            .any(|a| a.enabled && a.provides_stream);
        self.router
            .rank_candidates(media_type, preferred, enabled, has_stream_addon)
    }

    /// True when the requested season/episode exists in a candidate's
    /// details (design §3 step 4). An empty season list means the provider
    /// didn't report seasons at all — that can't disprove the episode, so
    /// it passes (the stream call is the real test then).
    fn has_requested_episode(details: &MediaDetails, season: usize, episode: usize) -> bool {
        if season == 0 && episode == 0 {
            return true; // movies: no S/E to verify
        }
        if details.seasons.is_empty() {
            return true;
        }
        match details.seasons.iter().find(|s| s.number == season) {
            Some(s) => s.episodes.is_empty() || s.episodes.iter().any(|e| e.number == episode),
            None => false,
        }
    }

    fn cached_match(
        &self,
        title: &str,
        year: Option<i32>,
        media_type: MediaType,
    ) -> Option<MatchCacheEntry> {
        let key = match_cache_key(title, year, media_type);
        let mut guard = self.match_cache.lock().ok()?;
        let entry = guard.get(&key)?.clone();
        if entry.inserted.elapsed() > MATCH_CACHE_TTL {
            guard.remove(&key);
            return None;
        }
        Some(entry)
    }

    fn store_match(
        &self,
        title: &str,
        year: Option<i32>,
        media_type: MediaType,
        provider: ProviderKind,
        subject_id: &str,
        confidence: f32,
    ) {
        if let Ok(mut guard) = self.match_cache.lock() {
            guard.retain(|_, e| e.inserted.elapsed() <= MATCH_CACHE_TTL);
            cap_map(&mut guard, 511, |e| {
                -(e.inserted.elapsed().as_secs() as i64)
            });
            guard.insert(
                match_cache_key(title, year, media_type),
                MatchCacheEntry {
                    provider,
                    subject_id: subject_id.to_string(),
                    confidence,
                    inserted: Instant::now(),
                },
            );
        }
    }

    fn learned_entry(
        &self,
        title: &str,
        year: Option<i32>,
        media_type: MediaType,
    ) -> Option<LearnedTitle> {
        let key = match_cache_key(title, year, media_type);
        let guard = self.learned.lock().ok()?;
        guard.get(&key).cloned()
    }

    fn learned_by_ids(&self, ids: &CanonicalIds) -> Option<LearnedTitle> {
        let guard = self.learned.lock().ok()?;
        // Non-conflicting matches only; a shared show-level ID
        // (seasons share one IMDb) matching several entries is
        // ambiguous unless a season-specific ID singles one out.
        let matches: Vec<&LearnedTitle> = guard
            .values()
            .filter(|entry| entry.ids.shares_any_id(ids) && !entry.ids.conflicts_with(ids))
            .collect();
        match matches.as_slice() {
            [only] => Some((*only).clone()),
            _ => {
                let strong: Vec<&&LearnedTitle> = matches
                    .iter()
                    .filter(|entry| entry.ids.shares_season_id(ids))
                    .collect();
                match strong.as_slice() {
                    [only] => Some((**only).clone()),
                    _ => {
                        // Shared show-level ID (seasons share one
                        // IMDb): subjects stay ambiguous, but if
                        // every matching entry agrees on the season
                        // counts, those counts are safe to use for
                        // absolute mapping.
                        let first = matches.first()?;
                        let counts = first.counts_by_season();
                        if !counts.is_empty()
                            && matches.iter().all(|e| e.counts_by_season() == counts)
                        {
                            let mut agreed = (*first).clone();
                            agreed.subjects.clear();
                            Some(agreed)
                        } else {
                            None
                        }
                    }
                }
            }
        }
    }

    /// Forget a learned entry whose subject failed identity
    /// re-verification — it was stale or poisoned.
    fn forget_learned(&self, title: &str, year: Option<i32>, media_type: MediaType) {
        if let Ok(mut guard) = self.learned.lock()
            && guard
                .remove(&match_cache_key(title, year, media_type))
                .is_some()
        {
            save_learned(&guard);
        }
    }

    /// Effective (season, episode) to ask a provider for: exact when
    /// its season list has it; absolute-mapped single-season list
    /// (AniList-style) otherwise. None = provider cannot serve it.
    fn effective_episode(
        details: &MediaDetails,
        season: usize,
        episode: usize,
        learned_counts: &[(usize, usize)],
    ) -> Option<(usize, usize)> {
        if season == 0 && episode == 0 {
            return Some((0, 0));
        }
        if details.seasons.is_empty() {
            return Some((season, episode));
        }
        if Self::has_requested_episode(details, season, episode) {
            return Some((season, episode));
        }
        // Counts come from learned multi-season details. This
        // payload's own single-season list is the absolute total,
        // not season 1's count — deriving from it would shift
        // every offset (cold start stays unknown, never wrong).
        let counts = learned_counts;
        // Multi-season continuous absolute numbering (e.g. Dramachi
        // AoT S1=1..25, S2=26..37): exact only when every prior
        // season 1..season is present and the target season's lowest
        // episode number equals prior_count + 1 (zero offset guessing).
        if season > 1
            && let Some(target) = details.seasons.iter().find(|s| s.number == season)
            && !target.episodes.is_empty()
        {
            let mut prior_count = 0usize;
            let mut contiguous = true;
            for prev in 1..season {
                match details.seasons.iter().find(|s| s.number == prev) {
                    Some(ps) if !ps.episodes.is_empty() => prior_count += ps.episodes.len(),
                    _ => {
                        contiguous = false;
                        break;
                    }
                }
            }
            if contiguous {
                let min_ep = target.episodes.iter().map(|e| e.number).min().unwrap_or(0);
                if min_ep == prior_count + 1 {
                    let abs = prior_count + episode;
                    if target.episodes.iter().any(|e| e.number == abs) {
                        return Some((season, abs));
                    }
                }
            }
        }
        // Single absolute list: S2E5 -> (1, absolute).
        if details.seasons.len() == 1 && !counts.is_empty() {
            if let Some(abs) = absolute_episode_by_season(counts, season, episode) {
                let only = &details.seasons[0];
                if only.episodes.iter().any(|e| e.number == abs) {
                    return Some((only.number, abs));
                }
            }
        }
        None
    }

    /// Record a stream-verified match. Only called for a candidate
    /// that is actually being played (auto-switch), never for
    /// unplayed alternatives from a sources walk — an unplayed
    /// alternative is a guess, and learning it poisons later
    /// fast paths. Identity is re-verified here as well.
    #[allow(clippy::too_many_arguments)]
    fn learn_match(
        &self,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        provider: ProviderKind,
        cand: &SwitchCandidate,
    ) {
        if cand.confidence < AUTO_SWITCH_THRESHOLD
            || !cand.releases.iter().any(|r| r.is_full_length())
        {
            return;
        }
        let names: Vec<String> = std::iter::once(title.to_string())
            .chain(alt_titles.iter().cloned())
            .collect();
        if !details_identity_ok(&names, year, media_type, season, &cand.details) {
            return;
        }
        let key = match_cache_key(title, year, media_type);
        if let Ok(mut guard) = self.learned.lock() {
            let now = unix_now_secs();
            guard.retain(|_, v| now - v.last_seen < LEARNED_TTL_SECS);
            cap_map(&mut guard, 999, |v| v.last_seen);
            let entry = guard.entry(key).or_default();
            apply_learned_match(entry, title, provider, cand, now);
            save_learned(&guard);
        }
    }

    fn drop_cached_match(&self, title: &str, year: Option<i32>, media_type: MediaType) {
        if let Ok(mut guard) = self.match_cache.lock() {
            guard.remove(&match_cache_key(title, year, media_type));
        }
    }

    fn mark_dead_title(&self, title: &str, year: Option<i32>, media_type: MediaType) {
        if let Ok(mut guard) = self.dead_titles.lock() {
            let now = unix_now_secs();
            guard.retain(|_, at| now - *at < DEAD_TITLE_TTL_SECS);
            cap_map(&mut guard, 999, |at| *at);
            guard.insert(match_cache_key(title, year, media_type), now);
            save_dead_titles(&guard);
        }
    }

    fn drop_dead_titles(&self, items: Vec<CatalogItem>) -> Vec<CatalogItem> {
        let Ok(mut guard) = self.dead_titles.lock() else {
            return items;
        };
        let now = unix_now_secs();
        guard.retain(|_, at| now - *at < DEAD_TITLE_TTL_SECS);
        if guard.is_empty() {
            return items;
        }
        items
            .into_iter()
            .filter(|i| !dead_key_matches(&guard, i))
            .collect()
    }

    /// Cached alias entry for a title key + whether it is fresh.
    fn alias_cached(&self, key: &str) -> Option<(AliasEntry, bool)> {
        let guard = self.alias_cache.lock().ok()?;
        guard.get(key).map(|entry| {
            let fresh = entry.at.elapsed() < alias_ttl(entry.names.len());
            (entry.clone(), fresh)
        })
    }

    /// Alias/ID resolution with cache + single-flight: fresh
    /// cache answers instantly (the Next fast path), concurrent
    /// requests share one parallel metadata round, and the
    /// caller waits at most `grace` — the refresh keeps running
    /// in the background and fills the cache either way.
    ///
    /// Returns `(entry, completed)`. `completed` is false when
    /// the refresh timed out/failed within the grace: the entry
    /// is then the stale cached set (if any) and callers must
    /// treat provider misses as couldn't-fully-check, never as
    /// proven-none (Pyramid lesson).
    async fn resolve_aliases_cached(
        &self,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        grace: Duration,
    ) -> (Option<AliasEntry>, bool) {
        let key = match_cache_key(title, year, media_type);
        let stale = match self.alias_cached(&key) {
            Some((entry, true)) => return (Some(entry), true),
            Some((entry, false)) => Some(entry),
            None => None,
        };
        let svc = self.clone();
        let title_owned = title.to_string();
        let alt_owned: Vec<String> = alt_titles.to_vec();
        let cache_key = key.clone();
        let refreshed = single_flight(&self.alias_inflight, &key, grace, move || async move {
            let cfg = crate::config::load();
            let resolved = tokio::time::timeout(
                ALIAS_REFRESH_TIMEOUT,
                crate::sources::metadata::resolve_aliases(
                    &svc.http_client,
                    &svc.crosswalk,
                    &title_owned,
                    &alt_owned,
                    year,
                    media_type,
                    cfg.tmdb_api_key.as_deref(),
                ),
            )
            .await;
            let (ids, names) = match resolved {
                Ok((ids, names)) if !names.is_empty() => (ids, names),
                _ => return None,
            };
            let entry = AliasEntry {
                at: Instant::now(),
                ids,
                names,
            };
            if let Ok(mut guard) = svc.alias_cache.lock() {
                let existing = guard.get(&cache_key).map(|e| e.names.len());
                if should_replace_alias(existing, entry.names.len()) {
                    cap_map(&mut guard, 255, |e| -(e.at.elapsed().as_secs() as i64));
                    guard.insert(cache_key, entry.clone());
                }
            }
            Some(entry)
        })
        .await;
        match refreshed {
            Some(entry) => {
                // A bare refresh must not shrink a stale rich set.
                if let Some(stale) = stale
                    && stale.names.len() > entry.names.len()
                {
                    (Some(stale), true)
                } else {
                    (Some(entry), true)
                }
            }
            None => (stale, false),
        }
    }

    fn negative_cached(
        &self,
        title: &str,
        year: Option<i32>,
        media_type: MediaType,
        provider: ProviderKind,
        season: usize,
        episode: usize,
    ) -> bool {
        let key = negative_cache_key(title, year, media_type, provider, season, episode);
        let mut guard = match self.negative_cache.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        match guard.get(&key) {
            Some(inserted) if inserted.elapsed() <= NEGATIVE_CACHE_TTL => true,
            Some(_) => {
                guard.remove(&key);
                false
            }
            None => false,
        }
    }

    fn store_negative(
        &self,
        title: &str,
        year: Option<i32>,
        media_type: MediaType,
        provider: ProviderKind,
        season: usize,
        episode: usize,
    ) {
        if let Ok(mut guard) = self.negative_cache.lock() {
            guard.retain(|_, t| t.elapsed() <= NEGATIVE_CACHE_TTL);
            cap_map(&mut guard, 511, |t| -(t.elapsed().as_secs() as i64));
            guard.insert(
                negative_cache_key(title, year, media_type, provider, season, episode),
                Instant::now(),
            );
        }
    }

    /// Re-verify a cached/learned match: details identity
    /// (title/aliases + year + type + season) + S/E check +
    /// streams. Returns the candidate only when the episode is
    /// actually playable there AND it is the title asked for.
    #[allow(clippy::too_many_arguments)]
    async fn verify_cached_match(
        &self,
        provider: ProviderKind,
        subject_id: &str,
        confidence: f32,
        names: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        is_series: bool,
    ) -> VerifyOutcome {
        let details =
            match tokio::time::timeout(DETAILS_TIMEOUT, self.details_typed(provider, subject_id))
                .await
            {
                Ok(Ok(details)) => details,
                _ => return VerifyOutcome::Unavailable,
            };
        if !details_identity_ok(names, year, media_type, season, &details) {
            return VerifyOutcome::IdentityMismatch;
        }
        if is_series && !Self::has_requested_episode(&details, season, episode) {
            return VerifyOutcome::Unavailable;
        }
        let releases = match tokio::time::timeout(
            STREAMS_TIMEOUT,
            self.episode_streams_typed(provider, subject_id, season, episode),
        )
        .await
        {
            Ok(Ok(releases)) if !releases.is_empty() => releases,
            _ => return VerifyOutcome::Unavailable,
        };
        VerifyOutcome::Candidate(SwitchCandidate {
            provider,
            details,
            releases,
            confidence,
        })
    }

    /// Dead-title verdict gate (Phase 4): every provider answered
    /// fresh, none unreachable/unchecked, no negative-cache skip,
    /// movie/first-episode only, and no ask-band or
    /// mapping-unknown outcome was seen. Ask-band means "maybe
    /// this title" — never proof of absence.
    fn dead_verdict_allowed(
        unreachable_empty: bool,
        unchecked_empty: bool,
        skipped_negative_cache: bool,
        season: usize,
        episode: usize,
        saw_ask_or_unknown: bool,
    ) -> bool {
        unreachable_empty
            && unchecked_empty
            && !skipped_negative_cache
            && season <= 1
            && episode <= 1
            && !saw_ask_or_unknown
    }

    /// One fallback-provider attempt: search → score → details → S/E check
    /// → streams. Returns the candidate when the title matched (even when
    /// its streams are all previews — the caller decides what that means),
    /// or `None` with a reason tag when the provider had no match or could
    /// not be reached.
    ///
    /// `deadline` caps every step (search batches run in parallel,
    /// was up to 8 sequential 5 s searches); running out of budget
    /// is an unreachable error, never proven-none. `store_negative`
    /// is false when the search names may still grow (alias
    /// enrichment pending) — a miss then must not negative-cache.
    #[allow(clippy::too_many_arguments)]
    async fn try_fallback_provider(
        &self,
        provider: ProviderKind,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        is_series: bool,
        deadline: Instant,
        store_negative: bool,
    ) -> Result<ProviderAttempt, ProviderError> {
        let budget_err =
            || ProviderError::Network(format!("{} check ran out of time", provider.label()));
        // Learned fast path: known provider subject from a previous
        // stream-verified match — verify, never trust blindly.
        // Phase 4: a learned Original/English subject no longer
        // locks out a same-provider Hindi sibling — it is kept as
        // the base pool and the search below re-runs for Hindi
        // (bounded by the same batches/deadline). Hindi learned =
        // fast return, exactly as before.
        let learned = self.learned_entry(title, year, media_type);
        let mut learned_candidate: Option<SwitchCandidate> = None;
        if let Some(entry) = &learned
            && let Some(subject_id) = entry.subjects.get(provider.cache_key())
        {
            // Identity names are title + caller alts only — learned
            // aliases must not vouch for themselves.
            let identity_names: Vec<String> = std::iter::once(title.to_string())
                .chain(alt_titles.iter().cloned())
                .collect();
            let verify = self.verify_cached_match(
                provider,
                subject_id,
                verified_confidence(year),
                &identity_names,
                year,
                media_type,
                season,
                episode,
                is_series,
            );
            let outcome = match capped_timeout(SWITCH_BUDGET, deadline) {
                Some(cap) => tokio::time::timeout(cap, verify).await.ok(),
                None => None,
            };
            match outcome {
                Some(VerifyOutcome::Candidate(cand))
                    if cand.releases.iter().any(|r| r.is_full_length()) =>
                {
                    if candidate_has_hindi_full(&cand, title) {
                        return Ok(ProviderAttempt::Candidate(cand));
                    }
                    learned_candidate = Some(cand);
                }
                Some(VerifyOutcome::Candidate(cand)) => {
                    // Preview-only learned subject: keep as the
                    // preview fallback, search for a full copy.
                    learned_candidate = Some(cand);
                }
                Some(VerifyOutcome::IdentityMismatch) => {
                    self.forget_learned(title, year, media_type);
                }
                _ => {}
            }
        }
        // Effective names: title + alt + learned aliases.
        let mut effective_names: Vec<String> = vec![title.to_string()];
        for name in alt_titles.iter().chain(
            learned
                .as_ref()
                .map(|e| e.aliases.iter())
                .into_iter()
                .flatten(),
        ) {
            if !effective_names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                effective_names.push(name.clone());
            }
        }
        // Rank aliases before the cap (Phase 3): romaji/native
        // ahead of synonyms/abbreviations, one native name kept.
        // Char limit, not bytes — 120 bytes was ~40 CJK chars.
        let ranked_names = rank_alias_names(&effective_names, 16);
        let mut variants: Vec<String> = Vec::new();
        for raw in ranked_names.iter().map(|t| t.as_str()) {
            let trimmed = raw.trim();
            if trimmed.contains('&')
                && trimmed.chars().count() <= 80
                && !variants.iter().any(|v| v.eq_ignore_ascii_case(trimmed))
            {
                variants.push(trimmed.to_string());
                if variants.len() >= 8 {
                    break;
                }
            }
            let norm = parse_title(raw, media_type.is_episodic()).base;
            if norm.is_empty() || norm.chars().count() > 80 || variants.contains(&norm) {
                continue;
            }
            variants.push(norm);
            if variants.len() >= 8 {
                break;
            }
        }
        // Season-aware variants for the top aliases, not just the
        // first base: providers list packs as "Black Clover
        // Season 2" or under the romaji name + season.
        let mut season_variants: Vec<String> = Vec::new();
        if is_series && season >= 1 {
            for base in variants.iter().take(3) {
                let v = format!("{base} season {season}");
                if !variants.contains(&v) && !season_variants.contains(&v) {
                    season_variants.push(v);
                }
            }
            if let Some(base) = variants.first() {
                let v = format!("{base} s{season:02}");
                if !variants.contains(&v) && !season_variants.contains(&v) {
                    season_variants.push(v);
                }
            }
            season_variants.truncate(4);
        }
        if variants.is_empty() {
            variants.push(title.to_string());
        }
        let (batch1, batch2) = variant_batches(&variants, &season_variants);
        let mut candidates: Vec<(f32, CatalogItem)> = Vec::new();
        let mut first_err: Option<ProviderError> = None;
        let mut any_search_ok = false;
        for (batch_idx, batch) in [batch1, batch2].into_iter().enumerate() {
            // Identity exit kept once a Hindi-tagged auto hit is
            // known; batch 2 still runs while the pool lacks Hindi
            // (phase 4) — bounded to the existing variant batches.
            if batch.is_empty() || (batch_idx == 1 && !needs_batch2(&candidates)) {
                continue;
            }
            // Reserve budget for details+streams trials: batch 2
            // alias hunting must not starve a known listing into
            // couldn't-check (2026-12-31).
            if batch_idx == 1
                && !candidates.is_empty()
                && deadline.checked_duration_since(Instant::now())
                    .is_none_or(|r| r < Duration::from_secs(9))
            {
                break;
            }
            let Some(cap) = capped_timeout(SEARCH_TIMEOUT, deadline) else {
                if first_err.is_none() {
                    first_err = Some(budget_err());
                }
                break;
            };
            // Parallel variant searches within the batch; an
            // auto-switch-strength hit cancels the rest.
            use futures::stream::{FuturesUnordered, StreamExt};
            let mut futs = FuturesUnordered::new();
            for variant in &batch {
                futs.push(async move {
                    tokio::time::timeout(cap, self.search_typed(provider, variant, 1)).await
                });
            }
            while let Some(result) = futs.next().await {
                let hits = match result {
                    Ok(Ok(hits)) => hits,
                    Ok(Err(e)) => {
                        if first_err.is_none() && !matches!(e, ProviderError::NotFound) {
                            first_err = Some(e);
                        }
                        continue;
                    }
                    Err(_) => {
                        if first_err.is_none() {
                            first_err = Some(ProviderError::Network(format!(
                                "{} search timed out",
                                provider.label()
                            )));
                        }
                        continue;
                    }
                };
                any_search_ok = true;
                // Score beyond the top hits (Phase 4): the right
                // listing is not always in a provider's top 10.
                for hit in hits.iter().take(30) {
                    // Score against every name we know for this title.
                    let score = effective_names
                        .iter()
                        .map(|t| t.as_str())
                        .map(|t| {
                            score_candidate_for_season(
                                t,
                                year,
                                media_type,
                                hit,
                                if is_series { Some(season) } else { None },
                            )
                        })
                        .fold(0.0f32, f32::max);
                    if score >= ASK_THRESHOLD {
                        if let Some(existing) = candidates
                            .iter_mut()
                            .find(|(_, h)| h.id.value == hit.id.value)
                        {
                            if score > existing.0 {
                                existing.0 = score;
                            }
                        } else {
                            candidates.push((score, hit.clone()));
                        }
                    }
                }
                // Batch 1: an auto hit cancels the rest (batch 2
                // then looks for Hindi). Batch 2: only a Hindi
                // auto hit cancels — it exists to find Hindi.
                let auto_hit = candidates.iter().any(|(s, _)| *s >= AUTO_SWITCH_THRESHOLD);
                if auto_hit && (batch_idx == 0 || !needs_batch2(&candidates)) {
                    break;
                }
            }
        }
        if candidates.is_empty() {
            // Learned pool is playable even when the Hindi
            // re-search found nothing / couldn't check: never
            // discard it for ProvenNone or an error.
            if let Some(cand) = learned_candidate.take() {
                if cand.releases.iter().any(|r| r.is_full_length()) {
                    return Ok(ProviderAttempt::Candidate(cand));
                }
                // Preview-only learned + proven search miss keeps
                // the preview verdict below via preview_candidate.
                if any_search_ok && first_err.is_none() {
                    return Ok(ProviderAttempt::Candidate(cand));
                }
                return Err(first_err.unwrap_or_else(|| {
                    ProviderError::Network(format!("{} search failed", provider.label()))
                }));
            }
            if !any_search_ok {
                return Err(first_err.unwrap_or_else(|| {
                    ProviderError::Network(format!("{} search failed", provider.label()))
                }));
            }
            if let Some(err) = first_err {
                // One variant answered empty, another errored/timed out:
                // that is couldn't-check, never proven-none.
                return Err(err);
            }
            // Title-level no-match — the one case the negative
            // cache records, and only when the name set is final.
            if store_negative {
                self.store_negative(title, year, media_type, provider, season, episode);
            }
            return Ok(ProviderAttempt::ProvenNone);
        }
        // Try candidates in score order (Phase 4: was one best
        // candidate per provider; if its details/episode/streams
        // failed, the second listing was never tried and the
        // title could be dead-marked on a single bad listing).
        sort_candidates(&mut candidates);
        let learned_counts = learned
            .as_ref()
            .map(|e| e.counts_by_season())
            .unwrap_or_default();
        // Base pool: learned full-length candidate (no Hindi) that
        // extra tied listings merge into; preview learned subject
        // seeds the preview fallback.
        let mut base_candidate: Option<SwitchCandidate> = None;
        let mut preview_candidate: Option<SwitchCandidate> = None;
        if let Some(cand) = learned_candidate.take() {
            if cand.releases.iter().any(|r| r.is_full_length()) {
                base_candidate = Some(cand);
            } else {
                preview_candidate = Some(cand);
            }
        }
        let mut saw_ask_band = false;
        let mut saw_mapping_unknown = false;
        let mut saw_empty_streams = false;
        let mut first_trial_err: Option<ProviderError> = None;
        for (confidence, hit) in candidates.into_iter().take(3) {
            // A playable/preview pool already in hand beats one
            // more trial that would eat the remaining budget and
            // turn a found copy into couldn't-check.
            if (base_candidate.is_some() || preview_candidate.is_some())
                && deadline
                    .checked_duration_since(Instant::now())
                    .is_none_or(|r| r < Duration::from_secs(6))
            {
                break;
            }
            // The learned subject was already stream-fetched
            // above; re-trying it wastes the bounded trial slots
            // that should go to sibling listings.
            let already_pooled = [&base_candidate, &preview_candidate]
                .into_iter()
                .flatten()
                .any(|c| c.details.id.value == hit.id.value);
            if already_pooled {
                continue;
            }
            if confidence < AUTO_SWITCH_THRESHOLD {
                saw_ask_band = true;
            }
            let subject_id = hit.id.value.clone();
            let Some(cap) = capped_timeout(DETAILS_TIMEOUT, deadline) else {
                if first_trial_err.is_none() {
                    first_trial_err = Some(budget_err());
                }
                break;
            };
            let details =
                match tokio::time::timeout(cap, self.details_typed(provider, &subject_id)).await {
                    Ok(Ok(d)) => d,
                    Ok(Err(e)) => {
                        if first_trial_err.is_none() {
                            first_trial_err = Some(e);
                        }
                        continue;
                    }
                    Err(_) => {
                        if first_trial_err.is_none() {
                            first_trial_err = Some(ProviderError::Network(format!(
                                "{} details timed out",
                                provider.label()
                            )));
                        }
                        continue;
                    }
                };
            let (eff_season, eff_episode) = if is_series {
                match Self::effective_episode(&details, season, episode, &learned_counts) {
                    Some(pair) => pair,
                    None => {
                        // Episode-mapping failure is unknown, not
                        // proven-none (Phase 4).
                        saw_mapping_unknown = true;
                        continue;
                    }
                }
            } else {
                (season, episode)
            };
            let Some(cap) = capped_timeout(STREAMS_TIMEOUT, deadline) else {
                if first_trial_err.is_none() {
                    first_trial_err = Some(budget_err());
                }
                break;
            };
            let releases = match tokio::time::timeout(
                cap,
                self.episode_streams_typed(provider, &subject_id, eff_season, eff_episode),
            )
            .await
            {
                Ok(Ok(r)) => r,
                Ok(Err(ProviderError::NotFound)) => {
                    // Explicit empty answer (e.g. MovieBox returns NotFound only
                    // when placeholders == 0 and play_info succeeded with no files).
                    saw_empty_streams = true;
                    continue;
                }
                Ok(Err(e)) => {
                    if first_trial_err.is_none() {
                        first_trial_err = Some(e);
                    }
                    continue;
                }
                Err(_) => {
                    if first_trial_err.is_none() {
                        first_trial_err = Some(ProviderError::Network(format!(
                            "{} streams timed out",
                            provider.label()
                        )));
                    }
                    continue;
                }
            };
            if releases.is_empty() {
                // Matched title, empty stream list: answered, so
                // no breaker failure and no synthetic Network
                // error (that kept unreleased titles couldn't-
                // check and tripped breakers, 2026-12-31 audit).
                // Unknown: sheet settles no-source, but no
                // negative-cache / dead-mark on a maybe-transient
                // empty.
                saw_empty_streams = true;
                continue;
            }
            let cand = SwitchCandidate {
                provider,
                details,
                releases,
                confidence,
            };
            if cand.releases.iter().any(|r| r.is_full_length()) {
                // Ask-band full copy: never auto, never merged
                // into an auto pool (wrong-title risk). Return it
                // as the ask candidate unless a verified base
                // already plays.
                if confidence < AUTO_SWITCH_THRESHOLD {
                    if base_candidate.is_none() {
                        return Ok(ProviderAttempt::Candidate(cand));
                    }
                    continue;
                }
                let cand_has_hindi = candidate_has_hindi_full(&cand, title);
                match base_candidate.take() {
                    None => {
                        if cand_has_hindi {
                            return Ok(ProviderAttempt::Candidate(cand));
                        }
                        base_candidate = Some(cand);
                    }
                    Some(mut base) => {
                        // Top tied posts merge (phase 4): releases
                        // from every tried auto listing pool
                        // together. A Hindi-bearing listing becomes
                        // the base details so learning records the
                        // Hindi subject, not the Original one.
                        if cand_has_hindi {
                            let mut merged = cand;
                            merge_releases_into(&mut merged.releases, base.releases);
                            return Ok(ProviderAttempt::Candidate(merged));
                        }
                        merge_releases_into(&mut base.releases, cand.releases);
                        base_candidate = Some(base);
                    }
                }
                // Extra candidates only while no Hindi yet, and
                // only inside the bounded take(3) trial.
                continue;
            }
            // Preview-only: keep the best, but try the next
            // candidate for a full-length copy first.
            if preview_candidate.is_none() {
                preview_candidate = Some(cand);
            }
        }
        if let Some(cand) = base_candidate {
            return Ok(ProviderAttempt::Candidate(cand));
        }
        if let Some(cand) = preview_candidate {
            // An ask-band preview match is not proof the title is
            // preview-only everywhere: unknown, never dead.
            if cand.confidence < AUTO_SWITCH_THRESHOLD {
                return Ok(ProviderAttempt::Unknown);
            }
            return Ok(ProviderAttempt::Candidate(cand));
        }
        if saw_ask_band || saw_mapping_unknown || saw_empty_streams {
            return Ok(ProviderAttempt::Unknown);
        }
        match first_trial_err {
            Some(e) => Err(e),
            None => Ok(ProviderAttempt::Unknown),
        }
    }

    /// Automatic provider switch (design Part 3 §7a). Applies the §1
    /// decision rule to the preferred provider, then walks the §2 order
    /// until the first full-length hit, inside a ~12 s overall budget.
    /// Sequential attempts first — deterministic order, less load.
    ///
    /// `enabled` is the caller's inclusion list (the existing `*_enabled`
    /// config flags); `pinned` is the per-title pin for this title, if any
    /// (tried first, then the normal order if it fails). `progress` is
    /// invoked with each provider as it is tried.
    ///
    /// Note: the §7a signature has no subject id, but step (1) — fetching
    /// the preferred provider's streams — needs the provider-scoped id, so
    /// this method takes `preferred_id` as well.
    #[allow(clippy::too_many_arguments)]
    pub async fn resolve_playable_source(
        &self,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        preferred: ProviderKind,
        preferred_id: &str,
        enabled: &[ProviderKind],
        pinned: Option<ProviderKind>,
        progress: Option<SwitchProgressCallback>,
    ) -> SwitchOutcome {
        let deadline = Instant::now() + SWITCH_BUDGET;
        let is_series = media_type.is_episodic() || season > 0 || episode > 0;
        let mut checked: Vec<ProviderKind> = vec![preferred];
        let mut unreachable: Vec<ProviderKind> = Vec::new();
        let mut unchecked: Vec<ProviderKind> = Vec::new();
        let mut alternatives: Vec<SwitchCandidate> = Vec::new();
        let mut pending: Option<SwitchCandidate> = None;
        let mut saw_preview_only_match = false;

        // (1) Preferred provider — the §1 decision rule, in order:
        // any full-length → stay; all previews → switch (preview_only);
        // empty → switch (no_streams). Errors that are not "not found"
        // are unreachable, never "missing".
        let reason: SwitchReason;
        let mut preview_releases: Vec<Release> = Vec::new();
        match tokio::time::timeout(
            capped_timeout(STREAMS_TIMEOUT, deadline).unwrap_or(Duration::ZERO),
            self.episode_streams_typed(preferred, preferred_id, season, episode),
        )
        .await
        {
            Ok(Ok(rels)) => {
                if rels.iter().any(|r| r.is_full_length()) {
                    return SwitchOutcome::Stayed { releases: rels };
                }
                if rels.is_empty() {
                    reason = SwitchReason::NoStreams;
                } else {
                    reason = SwitchReason::PreviewOnly;
                    saw_preview_only_match = true;
                    preview_releases = rels;
                }
            }
            Ok(Err(ProviderError::NotFound)) => {
                reason = SwitchReason::NoStreams;
            }
            Ok(Err(_)) => {
                unreachable.push(preferred);
                reason = SwitchReason::PreferredUnreachable;
            }
            Err(_) => {
                unreachable.push(preferred);
                reason = SwitchReason::PreferredUnreachable;
            }
        }

        // §1 fired (Stayed returned above) — tell the UI a switch is
        // being attempted, before the cache / walk below.
        if let Some(cb) = &progress {
            cb(SwitchProgress::Trigger { reason });
        }

        // (2) Match-cache fast path: a known-good (provider, id) is
        // re-verified (details + S/E + streams) before it is trusted.
        if let Some(entry) = self.cached_match(title, year, media_type)
            && entry.provider != preferred
            && enabled.contains(&entry.provider)
            && Instant::now() < deadline
        {
            if let Some(cb) = &progress {
                cb(SwitchProgress::Trying(entry.provider));
            }
            checked.push(entry.provider);
            let identity_names: Vec<String> = std::iter::once(title.to_string())
                .chain(alt_titles.iter().cloned())
                .collect();
            let verify = self.verify_cached_match(
                entry.provider,
                &entry.subject_id,
                entry.confidence,
                &identity_names,
                year,
                media_type,
                season,
                episode,
                is_series,
            );
            let outcome = match capped_timeout(SWITCH_BUDGET, deadline) {
                Some(cap) => tokio::time::timeout(cap, verify).await.ok(),
                None => None,
            };
            match outcome {
                Some(VerifyOutcome::Candidate(cand))
                    if cand.releases.iter().any(|r| r.is_full_length()) =>
                {
                    return SwitchOutcome::Switched {
                        candidate: cand,
                        reason,
                        alternatives,
                    };
                }
                Some(VerifyOutcome::Candidate(cand)) => {
                    saw_preview_only_match = true;
                    alternatives.push(cand);
                }
                Some(VerifyOutcome::IdentityMismatch) => {
                    self.drop_cached_match(title, year, media_type)
                }
                // Unavailable / budget spent: transient, keep the
                // cached match for the next attempt.
                _ => {}
            }
        }

        // (3) Walk live-ranked order with circuit breakers & hedged fallback:
        // start the top candidate; if it hasn't completed within HEDGE_DELAY (1.5s),
        // launch the next candidate concurrently inside the 12s budget.
        let mut order = self.ranked_fallback_order(media_type, preferred, enabled);
        if let Some(pin) = pinned
            && pin != preferred
            && enabled.contains(&pin)
            && !pin.is_bdix()
        {
            order.retain(|p| *p != pin);
            order.insert(0, pin);
        }

        let mut skipped_negative_cache = false;
        let remaining: Vec<ProviderKind> = order
            .into_iter()
            .filter(|p| {
                if checked.contains(p) {
                    return false;
                }
                if self.negative_cached(title, year, media_type, *p, season, episode) {
                    checked.push(*p);
                    skipped_negative_cache = true;
                    return false;
                }
                true
            })
            .collect();

        {
            use futures::stream::{FuturesUnordered, StreamExt};
            const HEDGE_DELAY: Duration = Duration::from_millis(1500);

            let mut inflight = FuturesUnordered::new();
            let mut inflight_providers: Vec<ProviderKind> = Vec::new();
            let mut next_idx = 0usize;

            while (next_idx < remaining.len() || !inflight.is_empty()) && Instant::now() < deadline
            {
                if next_idx < remaining.len() && inflight.len() < 2 {
                    let provider = remaining[next_idx];
                    next_idx += 1;
                    if let Some(cb) = &progress {
                        cb(SwitchProgress::Trying(provider));
                    }
                    checked.push(provider);
                    inflight_providers.push(provider);
                    inflight.push(Box::pin(async move {
                        // The 12 s budget binds running futures too,
                        // not just the launch loop: a provider still
                        // running at the deadline is unreachable
                        // (couldn't check), never proven-none.
                        let attempt = async {
                            if provider == ProviderKind::Addons {
                                self.try_addons_deadline(
                                    title, alt_titles, year, media_type, season, episode,
                                    is_series, deadline,
                                )
                                .await
                            } else {
                                self.try_fallback_provider(
                                    provider, title, alt_titles, year, media_type, season, episode,
                                    is_series, deadline, true,
                                )
                                .await
                            }
                        };
                        let res = match tokio::time::timeout_at(
                            tokio::time::Instant::from_std(deadline),
                            attempt,
                        )
                        .await
                        {
                            Ok(res) => res,
                            Err(_) => Err(ProviderError::Network(format!(
                                "{} check ran out of time",
                                provider.label()
                            ))),
                        };
                        (provider, res)
                    }));
                }

                let hedge_sleep = tokio::time::sleep(HEDGE_DELAY);
                tokio::pin!(hedge_sleep);

                tokio::select! {
                    Some((provider, outcome)) = inflight.next(), if !inflight.is_empty() => {
                        inflight_providers.retain(|p| *p != provider);
                        match outcome {
                            Ok(ProviderAttempt::Candidate(cand)) => {
                                if cand.releases.iter().any(|r| r.is_full_length()) {
                                    if cand.confidence >= AUTO_SWITCH_THRESHOLD {
                                        self.store_match(
                                            title,
                                            year,
                                            media_type,
                                            provider,
                                            &cand.details.id.value,
                                            cand.confidence,
                                        );
                                        self.learn_match(
                                            title,
                                            alt_titles,
                                            year,
                                            media_type,
                                            season,
                                            provider,
                                            &cand,
                                        );
                                        return SwitchOutcome::Switched {
                                            candidate: cand,
                                            reason,
                                            alternatives,
                                        };
                                    }
                                    if pending
                                        .as_ref()
                                        .is_none_or(|p: &SwitchCandidate| cand.confidence > p.confidence)
                                    {
                                        pending = Some(cand.clone());
                                    }
                                    alternatives.push(cand);
                                } else {
                                    saw_preview_only_match = true;
                                    alternatives.push(cand);
                                }
                            }
                            Ok(ProviderAttempt::ProvenNone) => {}
                            Ok(ProviderAttempt::Unknown) => {
                                // Ask-band / mapping-unknown:
                                // couldn't confirm, never dead.
                                unreachable.push(provider);
                            }
                            Err(e) if is_unreachable_error(&e) => {
                                unreachable.push(provider);
                            }
                            Err(_) => {}
                        }
                    }
                    _ = &mut hedge_sleep, if next_idx < remaining.len() && inflight.len() < 2 => {
                        // Top candidate took >1.5s; next loop iteration hedges the next source.
                    }
                    _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                        // Budget spent with providers still running:
                        // they are unreachable, not absent.
                        for provider in inflight_providers.drain(..) {
                            unreachable.push(provider);
                        }
                        break;
                    }
                }
            }
            for &p in &remaining[next_idx..] {
                unchecked.push(p);
            }
        }
        // Dead-mark accounting (§1): circuit-open providers are
        // filtered out of the ranked order and would vanish from
        // the verdict, letting a title hide on incomplete
        // evidence. Every eligible enabled provider not checked
        // counts as unchecked.
        for p in Self::fallback_order(media_type, preferred, enabled) {
            if !checked.contains(&p) && !unchecked.contains(&p) {
                unchecked.push(p);
            }
        }

        // Ambiguous best match: ask once inline, never auto-play it.
        if let Some(cand) = pending {
            return SwitchOutcome::NeedsConfirmation {
                candidate: cand,
                alternatives,
            };
        }

        let _ = preview_releases;
        // Dead-title rule: hide only when every provider actually
        // answered (none unreachable, none left unchecked) and none
        // had a full-length copy. A timeout/network failure must
        // never hide a title.
        // Only for a movie / first episode: a missing later episode
        // must never hide the whole series.
        let saw_ask_or_unknown = alternatives
            .iter()
            .any(|c| c.confidence < AUTO_SWITCH_THRESHOLD);
        if Self::dead_verdict_allowed(
            unreachable.is_empty(),
            unchecked.is_empty(),
            skipped_negative_cache,
            season,
            episode,
            saw_ask_or_unknown,
        ) {
            self.mark_dead_title(title, year, media_type);
        }
        SwitchOutcome::NotFound {
            info: NoProviderInfo {
                checked,
                preview_only: saw_preview_only_match,
                unreachable,
                unchecked,
            },
            // Previews are never offered (user, 2026-12-28).
            preview_releases: Vec::new(),
        }
    }

    /// All matches for a title across the fallback providers, without
    /// auto-playing anything — the engine behind `find_alternatives` and
    /// the drawer's "Also available on" section. Walks every enabled
    /// non-BDIX provider (MovieBox first, then the §2 order for the type)
    /// inside the same ~12 s budget; the frontend filters out the provider
    /// already serving the title.
    ///
    /// Phase 2 speed: providers start immediately with the known
    /// names while alias enrichment runs in parallel (single-flight,
    /// cached). Fresh cached aliases are used up front (the Next
    /// fast path). When late aliases add new names, only providers
    /// that missed get one retry with the enriched names. A miss
    /// with enrichment incomplete is couldn't-fully-check: it is
    /// reported unreachable, never negative-cached, and never
    /// dead-marks the title (Pyramid lesson).
    #[allow(clippy::too_many_arguments)]
    pub async fn find_alternatives(
        &self,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        enabled: &[ProviderKind],
        allow_dead_verdict: bool,
    ) -> AlternativesResult {
        // Single-flight (phase 5): concurrent walks for the same
        // title/episode/enabled-set share one provider blast.
        let mut enabled_keys: Vec<&str> = enabled.iter().map(|p| p.cache_key()).collect();
        enabled_keys.sort_unstable();
        let mut alt_keys: Vec<String> = alt_titles.iter().map(|a| a.to_ascii_lowercase()).collect();
        alt_keys.sort();
        let key = format!(
            "{}|s{season}e{episode}|{}|{}|dead={allow_dead_verdict}",
            match_cache_key(title, year, media_type),
            enabled_keys.join(","),
            alt_keys.join(",")
        );
        let svc = self.clone();
        let title_owned = title.to_string();
        let alt_owned = alt_titles.to_vec();
        let enabled_owned = enabled.to_vec();
        let result = single_flight(
            &self.alternatives_inflight,
            &key,
            ALTERNATIVES_BUDGET + Duration::from_secs(10),
            move || async move {
                Some(
                    svc.find_alternatives_inner(
                        &title_owned,
                        &alt_owned,
                        year,
                        media_type,
                        season,
                        episode,
                        &enabled_owned,
                        allow_dead_verdict,
                    )
                    .await,
                )
            },
        )
        .await;
        result.unwrap_or_else(|| {
            // Join timed out: couldn't-check for every enabled
            // provider, never proven-none / dead-markable.
            let checked: Vec<ProviderKind> =
                enabled.iter().copied().filter(|p| !p.is_bdix()).collect();
            let mut provider_errors = std::collections::HashMap::new();
            for p in &checked {
                provider_errors.insert(
                    p.cache_key().to_string(),
                    "alternatives walk timed out joining background task".to_string(),
                );
            }
            AlternativesResult {
                candidates: Vec::new(),
                unreachable: checked.clone(),
                checked,
                provider_errors,
                addon_errors: Vec::new(),
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn find_alternatives_inner(
        &self,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        enabled: &[ProviderKind],
        allow_dead_verdict: bool,
    ) -> AlternativesResult {
        // Retry subsets get a shorter budget: a full 20 s per
        // retry round left the sheet in couldn't-check for a
        // minute on mobile data (2026-12-31).
        let budget = if enabled.len() <= 3 {
            Duration::from_secs(14)
        } else {
            ALTERNATIVES_BUDGET
        };
        let deadline = Instant::now() + budget;
        let is_series = media_type.is_episodic() || season > 0 || episode > 0;
        let alias_key = match_cache_key(title, year, media_type);
        let fresh_aliases = match self.alias_cached(&alias_key) {
            Some((entry, true)) => Some(entry),
            _ => None,
        };
        // Alt names from an alias entry, unioned with the caller's.
        let enriched_alt = |entry: &AliasEntry| -> Vec<String> {
            let mut alt: Vec<String> = alt_titles.to_vec();
            for name in &entry.names {
                if !name.eq_ignore_ascii_case(title)
                    && !alt.iter().any(|a| a.eq_ignore_ascii_case(name))
                {
                    alt.push(name.clone());
                }
            }
            alt
        };
        let (first_alt, alias_completed) = match &fresh_aliases {
            Some(entry) => (enriched_alt(entry), true),
            None => (alt_titles.to_vec(), false),
        };

        let mut order: Vec<ProviderKind> = vec![ProviderKind::MovieBox];
        order.extend(Self::fallback_order(
            media_type,
            ProviderKind::MovieBox,
            enabled,
        ));
        // fallback_order excludes the preferred (MovieBox) from its own
        // list, so the combined order is MovieBox + type order, deduped.
        let mut seen: Vec<ProviderKind> = Vec::new();
        let mut providers: Vec<ProviderKind> = Vec::new();
        let mut breaker_unreachable: Vec<ProviderKind> = Vec::new();
        let mut provider_errors: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let addon_errors: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let mut skipped_negative_cache = false;
        for provider in order {
            if seen.contains(&provider) || !enabled.contains(&provider) || provider.is_bdix() {
                continue;
            }
            if provider == ProviderKind::Addons
                && !crate::config::load_addons()
                    .iter()
                    .any(|a| a.enabled && a.provides_stream)
            {
                continue;
            }
            seen.push(provider);
            if self.negative_cached(title, year, media_type, provider, season, episode) {
                // Recently proven no-match: counts as checked for the
                // sheet, but a dead verdict needs fresh answers.
                skipped_negative_cache = true;
                continue;
            }
            // Breaker admission (phase 5): alternatives used to
            // blast all 7 providers bypassing circuit breakers, so
            // a cooling-down provider was re-hit every walk. Open
            // (or half-open probe already claimed) = couldn't
            // check this round: unreachable, never proven-none,
            // and it blocks any dead verdict below.
            if !self.router.try_admit(provider) {
                breaker_unreachable.push(provider);
                provider_errors.insert(
                    provider.cache_key().to_string(),
                    "circuit breaker open (cooling down after recent errors)".to_string(),
                );
                continue;
            }
            providers.push(provider);
        }

        use futures::stream::{FuturesUnordered, StreamExt};
        // (provider, is_retry, result)
        let mut futs = FuturesUnordered::new();
        let launch = |futs: &mut FuturesUnordered<_>,
                      provider: ProviderKind,
                      alt: Vec<String>,
                      is_retry: bool,
                      store_negative: bool,
                      delay: Duration| {
            let svc = self.clone();
            let title_owned = title.to_string();
            let addon_errs = Arc::clone(&addon_errors);
            futs.push(async move {
                // Stagger (2026-12-31): priority providers get the
                // slow link first; the rest start 2.5 s later
                // instead of 8 providers x variants all timing
                // out together. Deadline still binds the sleep.
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                // Addons always via crosswalk-ID path (§2): the
                // plain title search missed Torrentio streams for
                // known IMDb/Kitsu IDs in the sheet.
                let attempt = async {
                    if provider == ProviderKind::Addons {
                        svc.try_addons_deadline_inner(
                            &title_owned,
                            &alt,
                            year,
                            media_type,
                            season,
                            episode,
                            is_series,
                            deadline,
                            Some(&addon_errs),
                        )
                        .await
                    } else {
                        svc.try_fallback_provider(
                            provider,
                            &title_owned,
                            &alt,
                            year,
                            media_type,
                            season,
                            episode,
                            is_series,
                            deadline,
                            store_negative,
                        )
                        .await
                    }
                };
                let res =
                    tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), attempt)
                        .await;
                (provider, is_retry, res)
            });
        };
        let mut pending: Vec<ProviderKind> = Vec::new();
        for provider in &providers {
            pending.push(*provider);
            let priority = matches!(
                provider,
                ProviderKind::MovieBox | ProviderKind::MoviesDrive | ProviderKind::BollyFlix
            ) || (media_type == MediaType::Anime && *provider == ProviderKind::Dramachi);
            launch(
                &mut futs,
                *provider,
                first_alt.clone(),
                false,
                alias_completed,
                if priority {
                    Duration::ZERO
                } else {
                    Duration::from_millis(2500)
                },
            );
        }
        // Alias enrichment in parallel; only awaited while some
        // provider missed and could still benefit from new names.
        let mut alias_fut = if alias_completed {
            None
        } else {
            let svc = self.clone();
            let title_owned = title.to_string();
            let alt_owned: Vec<String> = alt_titles.to_vec();
            Some(Box::pin(async move {
                svc.resolve_aliases_cached(
                    &title_owned,
                    &alt_owned,
                    year,
                    media_type,
                    ALIAS_WAIT_CAP,
                )
                .await
            }))
        };
        let alias_cap = Instant::now() + ALIAS_WAIT_CAP;

        let mut out: Vec<SwitchCandidate> = Vec::new();
        let mut unreachable: Vec<ProviderKind> = breaker_unreachable;
        let mut missed_none: Vec<ProviderKind> = Vec::new();
        let mut missed_err: Vec<ProviderKind> = Vec::new();
        let mut missed_preview: Vec<ProviderKind> = Vec::new();
        let mut missed_unknown: Vec<ProviderKind> = Vec::new();
        let mut saw_unknown = false;
        // None = enrichment still pending/failed; Some(alt) = final
        // enriched names (retry launched for misses), Some(empty
        // marker via alias_final_no_new) handled below.
        let mut alias_final = alias_completed;
        let mut retry_alt: Option<Vec<String>> = None;

        loop {
            let waiting_on_alias = alias_fut.is_some()
                && (!missed_none.is_empty()
                    || !missed_err.is_empty()
                    || !missed_preview.is_empty()
                    || !missed_unknown.is_empty())
                && Instant::now() < alias_cap;
            if futs.is_empty() && !waiting_on_alias {
                break;
            }
            tokio::select! {
                Some((provider, is_retry, res)) = futs.next(), if !futs.is_empty() => {
                    if let Some(pos) = pending.iter().position(|p| *p == provider) {
                        pending.remove(pos);
                    }
                    // Health: a final error records once per walk
                    // (search failures recorded nowhere before, so
                    // breakers never learned); the half-open probe
                    // claim is always released on settle — a leaked
                    // claim refused the next walks as unreachable
                    // for 25 s (2026-12-31).
                    // No record_failure here: episode_streams_typed
                    // / search already recorded it; recording again
                    // double-counted toward breaker trip (audit).
                    let _ = is_retry;
                    self.router.release_probe(provider);
                    match res {
                        Ok(Ok(ProviderAttempt::Candidate(mut cand))) => {
                            cand.releases.retain(|r| !r.is_preview());
                            if !cand.releases.is_empty() {
                                // No learn_match here: these alternatives
                                // may never be played, and learning an
                                // unplayed guess poisons the fast path.
                                // Learning happens only on auto-switch.
                                out.push(cand);
                            } else if is_retry {
                                // Matched but preview-only on the
                                // retry too: proven no full copy.
                            } else if let Some(alt) = &retry_alt {
                                pending.push(provider);
                                launch(&mut futs, provider, alt.clone(), true, true, Duration::ZERO);
                            } else if alias_final {
                                // Preview-only with final names.
                            } else {
                                missed_preview.push(provider);
                            }
                        }
                        Ok(Ok(ProviderAttempt::ProvenNone)) => {
                            if is_retry {
                                // Proven no-match with final names.
                            } else if let Some(alt) = &retry_alt {
                                pending.push(provider);
                                launch(&mut futs, provider, alt.clone(), true, true, Duration::ZERO);
                            } else if alias_final {
                                // Proven no-match with final names.
                            } else {
                                missed_none.push(provider);
                            }
                        }
                        Ok(Ok(ProviderAttempt::Unknown)) => {
                            saw_unknown = true;
                            // Answered empty/unknown: checked for
                            // the sheet, never negative/dead.
                            if is_retry || alias_final {
                            } else if let Some(alt) = &retry_alt {
                                pending.push(provider);
                                launch(&mut futs, provider, alt.clone(), true, true, Duration::ZERO);
                            } else {
                                missed_unknown.push(provider);
                            }
                        }
                        // Error or budget timeout: couldn't check —
                        // the sheet must not call this "no sources",
                        // and the title must not be hidden as dead.
                        other => {
                            let reason = match other {
                                Ok(Err(e)) => crate::util::sanitize_error(&e.to_string()),
                                Err(_) => format!("{} check timed out at budget deadline", provider.label()),
                                _ => "unknown error".to_string(),
                            };
                            provider_errors.insert(provider.cache_key().to_string(), reason);
                            if is_retry {
                                unreachable.push(provider);
                            } else if let Some(alt) = &retry_alt {
                                provider_errors.remove(provider.cache_key());
                                pending.push(provider);
                                launch(&mut futs, provider, alt.clone(), true, true, Duration::ZERO);
                            } else if alias_final {
                                unreachable.push(provider);
                            } else {
                                missed_err.push(provider);
                            }
                        }
                    }
                }
                outcome = async { alias_fut.as_mut().unwrap().await }, if alias_fut.is_some() => {
                    alias_fut = None;
                    let (entry, completed) = outcome;
                    if completed {
                        alias_final = true;
                        let alt = entry.as_ref().map(&enriched_alt).unwrap_or_default();
                        let has_new = alt.iter().any(|name| {
                            !first_alt.iter().any(|a| a.eq_ignore_ascii_case(name))
                        });
                        if has_new && Instant::now() < deadline {
                            retry_alt = Some(alt.clone());
                            for provider in missed_none
                                .drain(..)
                                .chain(missed_err.drain(..))
                                .chain(missed_preview.drain(..))
                                .chain(missed_unknown.drain(..))
                            {
                                provider_errors.remove(provider.cache_key());
                                pending.push(provider);
                                launch(&mut futs, provider, alt.clone(), true, true, Duration::ZERO);
                            }
                        } else if has_new {
                            // New names exist but no budget to retry:
                            // misses are unproven, not absent.
                            for p in missed_none.drain(..) {
                                provider_errors.entry(p.cache_key().to_string()).or_insert_with(|| "budget spent before alias retry".to_string());
                                unreachable.push(p);
                            }
                            unreachable.extend(missed_err.drain(..));
                            missed_preview.clear();
                            missed_unknown.clear();
                        } else {
                            // Final names add nothing: first-wave
                            // misses are proven. Record negatives
                            // now that the name set is final.
                            for provider in missed_none.drain(..) {
                                self.store_negative(title, year, media_type, provider, season, episode);
                            }
                            unreachable.extend(missed_err.drain(..));
                            missed_preview.clear();
                            missed_unknown.clear();
                        }
                    }
                    // Not completed: misses stay unproven and are
                    // reported unreachable below.
                }
                _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                    break;
                }
            }
        }
        // Providers still running at the deadline, and misses whose
        // alias check never completed: couldn't check, not absent.
        // (FuturesUnordered drops = cancels the rest.)
        for provider in pending {
            provider_errors
                .entry(provider.cache_key().to_string())
                .or_insert_with(|| format!("{} still running at budget deadline", provider.label()));
            if !unreachable.contains(&provider) {
                unreachable.push(provider);
            }
        }
        if !alias_final {
            for provider in missed_unknown {
                if !unreachable.contains(&provider) {
                    unreachable.push(provider);
                }
            }
            for provider in missed_err {
                if !unreachable.contains(&provider) {
                    unreachable.push(provider);
                }
            }
        }
        if out.is_empty()
            && allow_dead_verdict
            && alias_final
            && !seen.is_empty()
            && Self::dead_verdict_allowed(
                unreachable.is_empty(),
                true,
                skipped_negative_cache,
                season,
                episode,
                saw_unknown,
            )
        {
            self.mark_dead_title(title, year, media_type);
        }
        let addon_errs = addon_errors
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        // Clean out errors for providers that ultimately answered.
        for cand in &out {
            provider_errors.remove(cand.provider.cache_key());
        }
        AlternativesResult {
            candidates: out,
            checked: seen,
            unreachable,
            provider_errors,
            addon_errors: addon_errs,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn try_addons_with_crosswalk(
        &self,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        is_series: bool,
    ) -> Result<ProviderAttempt, ProviderError> {
        self.try_addons_deadline(
            title,
            alt_titles,
            year,
            media_type,
            season,
            episode,
            is_series,
            Instant::now() + SWITCH_BUDGET,
        )
        .await
    }

    /// Addons via crosswalk IDs (IMDb/Kitsu direct) with an alias
    /// grace: resolution is cache/single-flight backed and capped
    /// at `ADDON_ALIAS_GRACE` (was unbounded sequential metadata
    /// searches). On grace expiry the plain search runs with known
    /// names; if that also misses, the result is couldn't-check,
    /// never proven-none, so it cannot negative-cache or
    /// dead-mark the title.
    #[allow(clippy::too_many_arguments)]
    async fn try_addons_deadline(
        &self,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        is_series: bool,
        deadline: Instant,
    ) -> Result<ProviderAttempt, ProviderError> {
        self.try_addons_deadline_inner(
            title, alt_titles, year, media_type, season, episode, is_series, deadline, None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn try_addons_deadline_inner(
        &self,
        title: &str,
        alt_titles: &[String],
        year: Option<i32>,
        media_type: MediaType,
        season: usize,
        episode: usize,
        is_series: bool,
        deadline: Instant,
        addon_errs_out: Option<&Arc<Mutex<Vec<String>>>>,
    ) -> Result<ProviderAttempt, ProviderError> {
        let grace = capped_timeout(ADDON_ALIAS_GRACE, deadline).unwrap_or(Duration::ZERO);
        let (entry, alias_completed) = self
            .resolve_aliases_cached(title, alt_titles, year, media_type, grace)
            .await;
        let (mut ids, enriched_alt) = match &entry {
            Some(entry) => {
                let mut alt: Vec<String> = alt_titles.to_vec();
                for name in &entry.names {
                    if !name.eq_ignore_ascii_case(title)
                        && !alt.iter().any(|a| a.eq_ignore_ascii_case(name))
                    {
                        alt.push(name.clone());
                    }
                }
                (entry.ids.clone(), alt)
            }
            None => (CanonicalIds::default(), alt_titles.to_vec()),
        };
        // Single deduplicated addon dispatch across ALL verified IDs:
        // previously we looped [imdb, kitsu] calling episode_streams_typed,
        // which re-enriched crosswalk and blasted every addon for every ID
        // each iteration (2x-3x duplicate traffic causing HTTP 429 on
        // TorrentsDB and blowing mobile budgets).
        self.crosswalk.enrich(&mut ids);
        let learned_counts = self
            .learned_by_ids(&ids)
            .map(|e| e.counts_by_season())
            .unwrap_or_default();
        let absolute = if is_series {
            absolute_episode_by_season(&learned_counts, season, episode)
        } else {
            None
        };
        let candidate_ids = ids.stremio_stream_ids_mapped(is_series, season, episode, absolute);
        let mut direct_error: Option<ProviderError> = None;
        let mut direct_preview: Option<SwitchCandidate> = None;

        if !candidate_ids.is_empty() {
            let addons = crate::config::load_addons();
            let started = Instant::now();
            let primary_subject = candidate_ids[0].clone();
            match capped_timeout(STREAMS_TIMEOUT, deadline) {
                Some(cap) => {
                    match tokio::time::timeout(
                        cap,
                        crate::providers::addons::aggregate_streams_for_ids_mapped(
                            &self.addon_client,
                            &addons,
                            &candidate_ids,
                            season,
                            episode,
                            is_series,
                            absolute,
                        ),
                    )
                    .await
                    {
                        Ok((rels, errs)) => {
                            // Unreleased sanity: future year requires
                            // title-token overlap (aliases included).
                            let rels: Vec<_> = {
                                let cur_year = 1970 + (std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs() / 31_557_600)
                                    .unwrap_or(56)) as i32;
                                if year.is_some_and(|y| y > cur_year) {
                                    let toks: Vec<String> = std::iter::once(title.to_string())
                                        .chain(enriched_alt.iter().cloned())
                                        .flat_map(|t| t.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).map(|s| s.to_string()).collect::<Vec<_>>())
                                        .filter(|t| t.len() > 2 && !matches!(t.as_str(), "the" | "part" | "and"))
                                        .collect();
                                    rels.into_iter().filter(|r| {
                                        let f = r.filename.to_ascii_lowercase();
                                        toks.iter().any(|t| f.contains(t.as_str()))
                                    }).collect()
                                } else { rels }
                            };
                            if !errs.is_empty() {
                                if let Some(out) = addon_errs_out
                                    && let Ok(mut guard) = out.lock()
                                {
                                    for e in &errs {
                                        if !guard.contains(e) {
                                            guard.push(e.clone());
                                        }
                                    }
                                }
                            }
                            if rels.is_empty() && !errs.is_empty() {
                                let err = ProviderError::Unavailable(errs.join("; "));
                                self.router.record_failure(ProviderKind::Addons, &err);
                                direct_error = Some(err);
                            } else {
                                self.router
                                    .record_success(ProviderKind::Addons, started.elapsed());
                                if !rels.is_empty() {
                                    let cand = SwitchCandidate {
                                        provider: ProviderKind::Addons,
                                        details: MediaDetails {
                                            id: crate::providers::models::ProviderMediaId {
                                                provider: ProviderKind::Addons,
                                                value: primary_subject,
                                            },
                                            title: title.to_string(),
                                            media_type,
                                            year: year.map(|y| y.to_string()),
                                            description: None,
                                            tagline: None,
                                            imdb_rating: None,
                                            director: None,
                                            stars: None,
                                            prints: None,
                                            audios: None,
                                            poster_url: None,
                                            duration: None,
                                            genres: vec![],
                                            seasons: vec![],
                                            dubs: vec![],
                                            alt_titles: enriched_alt.clone(),
                                            ids: ids.clone(),
                                        },
                                        releases: rels,
                                        confidence: verified_confidence(year),
                                    };
                                    if cand.releases.iter().any(|r| r.is_full_length()) {
                                        return Ok(ProviderAttempt::Candidate(cand));
                                    }
                                    direct_preview = Some(cand);
                                } else if alias_completed {
                                    return Ok(ProviderAttempt::ProvenNone);
                                }
                            }
                        }
                        Err(_) => {
                            let err = ProviderError::Network("Addons check timed out".to_string());
                            self.router.record_failure(ProviderKind::Addons, &err);
                            direct_error = Some(err);
                        }
                    }
                }
                None => {
                    direct_error = Some(ProviderError::Network(
                        "Addons check ran out of time".to_string(),
                    ));
                }
            }
        }
        // Only fall back to Cinemeta search when no canonical ID existed
        // or direct IDs returned nothing playable (no 3rd blast over
        // already-answered direct IDs).
        if !candidate_ids.is_empty() && direct_error.is_none() && direct_preview.is_none() {
            if !alias_completed {
                return Err(ProviderError::Network(
                    "Addons alias check did not finish".to_string(),
                ));
            }
            return Ok(ProviderAttempt::ProvenNone);
        }
        let fallback = self
            .try_fallback_provider(
                ProviderKind::Addons,
                title,
                &enriched_alt,
                year,
                media_type,
                season,
                episode,
                is_series,
                deadline,
                alias_completed,
            )
            .await;
        match fallback {
            Ok(ProviderAttempt::Candidate(cand))
                if cand.releases.iter().any(|r| r.is_full_length()) =>
            {
                Ok(ProviderAttempt::Candidate(cand))
            }
            Ok(ProviderAttempt::Candidate(cand)) => {
                if let Some(err) = direct_error {
                    return Err(err);
                }
                Ok(ProviderAttempt::Candidate(cand))
            }
            Ok(ProviderAttempt::ProvenNone) => {
                if let Some(e) = direct_error {
                    return Err(e);
                }
                if !alias_completed {
                    return Err(ProviderError::Network(
                        "Addons alias check did not finish".to_string(),
                    ));
                }
                if let Some(preview) = direct_preview {
                    return Ok(ProviderAttempt::Candidate(preview));
                }
                Ok(ProviderAttempt::ProvenNone)
            }
            Ok(ProviderAttempt::Unknown) => Ok(ProviderAttempt::Unknown),
            Err(e) => Err(direct_error.unwrap_or(e)),
        }
    }

    pub async fn homepage(
        &self,
        tab_id: &str,
        page: usize,
    ) -> Result<
        (
            Vec<CatalogItem>,
            std::collections::HashMap<String, BrowseMetrics>,
        ),
        String,
    > {
        let payload = self
            .client
            .get_homepage(tab_id, page)
            .await
            .map_err(|e| e.to_string())?;
        let (items, metrics) =
            crate::providers::moviebox::adapt::moviebox_homepage_json_to_catalog(&payload);
        Ok((self.drop_dead_titles(items), metrics))
    }

    pub async fn fetch_collection_resolutions(&self, subject_id: &str) -> Result<Vec<u32>, String> {
        self.client
            .fetch_collection_resolutions(subject_id)
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn get_ext_captions(
        &self,
        subject_id: &str,
        resource_id: &str,
        sibling_ids: &[String],
        season: usize,
        episode: usize,
    ) -> Result<Vec<crate::providers::models::SubtitleOption>, String> {
        if !subject_id.is_empty() && !resource_id.is_empty() {
            let sid = subject_id.to_string();
            let rid = resource_id.to_string();
            if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
                crate::cache::get_captions_cache_typed(&sid, &rid)
            })
            .await
            {
                if !cached.is_empty() || sibling_ids.is_empty() {
                    return Ok(cached);
                }
            }
        }

        let mut all_captions = Vec::new();
        let mut seen_urls = std::collections::HashSet::new();

        let primary_fut = self.client.get_ext_captions(subject_id, resource_id);
        let mut sibling_futs = Vec::new();
        for sib in sibling_ids.iter().take(3) {
            if !sib.is_empty() && sib != subject_id {
                let client = &self.client;
                sibling_futs.push(async move {
                    tokio::time::timeout(std::time::Duration::from_secs(6), async move {
                        let page = if episode > 0 { (episode - 1) / 20 + 1 } else { 1 };
                        if let Ok((items, _)) =
                            client.fetch_resource_page(sib, season, episode, 0, page).await
                        {
                            let matched_item = find_matching_resource_item(&items, season, episode);
                            if let Some(item) = matched_item {
                                let item_rid = item
                                    .get("resourceId")
                                    .or_else(|| item.get("id"))
                                    .and_then(|v| {
                                        if let Some(n) = v.as_i64() {
                                            Some(n.to_string())
                                        } else if let Some(n) = v.as_u64() {
                                            Some(n.to_string())
                                        } else {
                                            v.as_str().map(|s| s.to_string())
                                        }
                                    });
                                if let Some(rid) = item_rid {
                                    if let Ok(res_payload) = client.get_ext_captions(sib, &rid).await
                                    {
                                        return crate::providers::moviebox::adapt::captions_json_to_options(
                                            &res_payload,
                                        );
                                    }
                                }
                            }
                        }
                        Vec::new()
                    })
                    .await
                    .unwrap_or_default()
                });
            }
        }

        let (primary_res, sibling_results) =
            tokio::join!(primary_fut, futures::future::join_all(sibling_futs));
        if let Ok(payload) = primary_res {
            Self::append_unique_captions(
                &mut all_captions,
                &mut seen_urls,
                crate::providers::moviebox::adapt::captions_json_to_options(&payload),
            );
        }
        for res in sibling_results {
            Self::append_unique_captions(&mut all_captions, &mut seen_urls, res);
        }
        let mut deduplicated: Vec<crate::providers::models::SubtitleOption> = Vec::new();
        let mut seen_languages = std::collections::HashSet::new();
        for sub in all_captions {
            let sanitized_lang = crate::util::sanitize_language_label(&sub.name);
            if seen_languages.insert(sanitized_lang) {
                deduplicated.push(sub);
            }
        }

        deduplicated.sort_by(|a, b| {
            let clean_a = crate::util::sanitize_language_label(&a.name);
            let clean_b = crate::util::sanitize_language_label(&b.name);
            if clean_a.eq_ignore_ascii_case("english") {
                std::cmp::Ordering::Less
            } else if clean_b.eq_ignore_ascii_case("english") {
                std::cmp::Ordering::Greater
            } else {
                clean_a.cmp(&clean_b)
            }
        });
        if !subject_id.is_empty() && !resource_id.is_empty() && !deduplicated.is_empty() {
            let sid = subject_id.to_string();
            let rid = resource_id.to_string();
            let to_cache = deduplicated.clone();
            tokio::task::spawn_blocking(move || {
                crate::cache::set_captions_cache_typed(&sid, &rid, &to_cache);
            });
        }

        Ok(deduplicated)
    }

    fn append_unique_captions(
        target: &mut Vec<crate::providers::models::SubtitleOption>,
        seen_urls: &mut std::collections::HashSet<String>,
        opts: Vec<crate::providers::models::SubtitleOption>,
    ) {
        for opt in opts {
            if seen_urls.insert(opt.url.clone()) {
                target.push(opt);
            }
        }
    }
    pub async fn fetch_poster_bytes(&self, url: &str) -> Option<Vec<u8>> {
        const MAX_POSTER_BYTES: usize = 5 * 1024 * 1024;
        let mut response = self
            .http_client
            .get(url)
            .header("User-Agent", crate::net::APP_HTTP_USER_AGENT)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let content_len = response.content_length();
        if content_len.is_some_and(|len| len > MAX_POSTER_BYTES as u64) {
            log::warn!(
                "poster at {} exceeds size limit ({} bytes), skipping",
                crate::util::sanitize_url(url),
                content_len.unwrap_or(0)
            );
            return None;
        }
        let mut buf = Vec::with_capacity(
            content_len
                .map(|l| (l as usize).min(MAX_POSTER_BYTES))
                .unwrap_or(64 * 1024),
        );
        while let Ok(Some(chunk)) = response.chunk().await {
            if buf.len().saturating_add(chunk.len()) > MAX_POSTER_BYTES {
                return None;
            }
            buf.extend_from_slice(&chunk);
        }
        if buf.is_empty() { None } else { Some(buf) }
    }

    pub async fn fetch_and_decode_cached_poster(
        &self,
        namespace: &str,
        id: &str,
        url: &str,
    ) -> Option<Arc<image::DynamicImage>> {
        let ns = namespace.to_string();
        let id_owned = id.to_string();
        if let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || {
            crate::cache::get_namespaced_image_cache(&ns, &id_owned)
        })
        .await
            && let Some(img) = decode_poster(bytes).await
        {
            return Some(img);
        }
        let bytes = Arc::<[u8]>::from(self.fetch_poster_bytes(url).await?);
        let ns = namespace.to_string();
        let id_owned = id.to_string();
        let bytes_for_cache = Arc::clone(&bytes);
        tokio::task::spawn_blocking(move || {
            crate::cache::set_namespaced_image_cache(&ns, &id_owned, &bytes_for_cache);
        });
        decode_poster_arc(bytes).await
    }

    fn extract_host_authority(raw: &str) -> Option<String> {
        url::Url::parse(raw).ok().and_then(|u| {
            u.host_str().map(|h| match u.port() {
                Some(p) => format!("{}:{}", h.to_ascii_lowercase(), p),
                None => h.to_ascii_lowercase(),
            })
        })
    }

    fn should_forward_header(same_host: bool, name: &str) -> bool {
        let lower = name.trim().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "host" | "connection" | "content-length" | "range"
        ) {
            return false;
        }
        if !same_host && matches!(lower.as_str(), "authorization" | "cookie") {
            return false;
        }
        true
    }

    pub async fn download_subtitle_file(
        &self,
        url: &str,
        headers: &[(String, String)],
        preferred_filename: Option<&str>,
    ) -> Result<PathBuf, String> {
        let mut request = self.http_client.get(url);
        let sub_host = Self::extract_host_authority(url);
        let referer_host = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("referer"))
            .and_then(|(_, val)| Self::extract_host_authority(val));
        let same_host = sub_host.is_some() && sub_host == referer_host;
        for (name, value) in headers {
            if Self::should_forward_header(same_host, name) {
                request = request.header(name.as_str(), value.as_str());
            }
        }

        let response = tokio::time::timeout(std::time::Duration::from_secs(8), request.send())
            .await
            .map_err(|_| "timed out".to_string())?
            .map_err(|e| {
                if e.is_timeout() {
                    "timed out".to_string()
                } else {
                    "connection failed".to_string()
                }
            })?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status().as_u16()));
        }

        let bytes = response
            .bytes()
            .await
            .map_err(|_| "read error".to_string())?;

        let extension = subtitle_extension_from_url(url);
        let base_dir = resolve_subtitle_dir();
        let _ = tokio::fs::create_dir_all(&base_dir).await;

        let url_clean = url.split(['?', '#']).next().unwrap_or(url);
        let url_tag = &crate::cache::md5_hex(url_clean)[..8];
        let file_stem = if let Some(pref) = preferred_filename {
            let base = crate::download::safe_file_stem(pref);
            format!("{base}_{url_tag}")
        } else {
            format!(
                "{}_{}_{url_tag}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            )
        };
        let path = base_dir.join(format!("{file_stem}.{extension}"));
        tokio::fs::write(&path, bytes)
            .await
            .map_err(|e| format!("write error ({})", e.kind()))?;

        Ok(path)
    }
}

pub async fn decode_poster(bytes: Vec<u8>) -> Option<Arc<image::DynamicImage>> {
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes).ok()?;
        const MAX_DIM: u32 = 512;
        let downscaled = if img.width().max(img.height()) <= MAX_DIM {
            img
        } else {
            img.resize(MAX_DIM, MAX_DIM, image::imageops::FilterType::Triangle)
        };
        Some(Arc::new(downscaled))
    })
    .await
    .ok()?
}

async fn decode_poster_arc(bytes: Arc<[u8]>) -> Option<Arc<image::DynamicImage>> {
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes).ok()?;
        const MAX_DIM: u32 = 512;
        let downscaled = if img.width().max(img.height()) <= MAX_DIM {
            img
        } else {
            img.resize(MAX_DIM, MAX_DIM, image::imageops::FilterType::Triangle)
        };
        Some(Arc::new(downscaled))
    })
    .await
    .ok()?
}

pub fn metric_value(item: &serde_json::Value, keys: &[&str]) -> Option<f64> {
    let mut containers = vec![item];
    if let Some(metadata) = item.get("metadata") {
        containers.push(metadata);
    }
    if let Some(meta) = item.get("meta") {
        containers.push(meta);
    }

    containers.into_iter().find_map(|container| {
        keys.iter().find_map(|key| {
            let value = container.get(*key)?;
            value
                .as_f64()
                .or_else(|| value.as_i64().map(|number| number as f64))
                .or_else(|| value.as_str().and_then(|text| text.parse::<f64>().ok()))
        })
    })
}

pub fn extract_browse_metrics(item: &serde_json::Value) -> BrowseMetrics {
    BrowseMetrics {
        trending: metric_value(
            item,
            &["__browse_rank", "imdb_trending", "imdbTrending", "trending"],
        ),
        rating: metric_value(
            item,
            &["imdbRatingValue", "imdbRate", "imdb_rating", "imdbRating"],
        ),
        recent_rating: metric_value(
            item,
            &[
                "imdb_rating_30d",
                "imdbRating30Days",
                "imdbRatingLast30Days",
                "imdb_rating_recent",
                "imdbRatingValue",
                "imdbRate",
            ],
        ),
        popularity: metric_value(
            item,
            &[
                "__browse_rank",
                "imdb_popularity",
                "imdbPopularity",
                "popularity",
                "viewers",
            ],
        ),
    }
}

pub fn resolve_subtitle_dir() -> PathBuf {
    if crate::config::is_termux_environment() {
        if let Some(home) = dirs::home_dir() {
            let storage = home.join("storage/downloads/moviebox_subs");
            if home.join("storage/downloads").exists() {
                let _ = std::fs::create_dir_all(&storage);
                return storage;
            }
        }
    }
    crate::config::cache_dir().join("subs")
}

pub fn subtitle_extension_from_url(url: &str) -> &'static str {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    match clean.rsplit('.').next() {
        Some(ext) if ext.eq_ignore_ascii_case("srt") => "srt",
        Some(ext) if ext.eq_ignore_ascii_case("vtt") => "vtt",
        Some(ext) if ext.eq_ignore_ascii_case("ass") => "ass",
        Some(ext) if ext.eq_ignore_ascii_case("ssa") => "ssa",
        Some(ext) if ext.eq_ignore_ascii_case("sub") => "sub",
        _ => "srt",
    }
}

pub fn ensure_moviebox_subdir(path: &Path) -> PathBuf {
    let is_already_named = path
        .file_name()
        .map(|name| {
            let s = name.to_string_lossy();
            s.eq_ignore_ascii_case("Playora")
                || s.eq_ignore_ascii_case("MovieBox-TUI")
                || s.eq_ignore_ascii_case("MovieBox")
        })
        .unwrap_or(false);

    if is_already_named {
        path.to_path_buf()
    } else {
        let playora_dir = path.join("Playora");
        let legacy_dir = path.join("MovieBox-TUI");
        if legacy_dir.exists() && !playora_dir.exists() {
            let _ = std::fs::rename(&legacy_dir, &playora_dir);
        }
        playora_dir
    }
}

pub fn resolve_download_dir(custom_dir: Option<&Path>) -> PathBuf {
    if let Some(custom) = custom_dir {
        if std::fs::create_dir_all(custom).is_ok() {
            let probe = custom.join(format!(".mb_probe_{}", std::process::id()));
            if std::fs::write(&probe, b"ok").is_ok() {
                let _ = std::fs::remove_file(&probe);
                return ensure_moviebox_subdir(custom);
            }
        }
    }

    let base_dir = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."));

    if crate::config::is_termux_environment() {
        if let Some(home) = dirs::home_dir() {
            let android_storage = home.join("storage/downloads");
            if android_storage.exists() {
                return ensure_moviebox_subdir(&android_storage);
            }
        }
    }

    ensure_moviebox_subdir(&base_dir)
}

pub fn find_matching_resource_item(
    items: &[serde_json::Value],
    season: usize,
    episode: usize,
) -> Option<&serde_json::Value> {
    items.iter().find(|item| {
        let parse_num = |k: &str| -> Option<usize> {
            item.get(k).and_then(|v| {
                v.as_u64()
                    .map(|n| n as usize)
                    .or_else(|| v.as_i64().map(|n| n as usize))
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
        };
        let se = parse_num("se");
        let ep_num = parse_num("ep");
        (season == 0 && episode == 0) || (se == Some(season) && ep_num == Some(episode))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_decode_poster_caps_dimensions() {
        let mut buffer = std::io::Cursor::new(Vec::new());
        let img = image::DynamicImage::new_rgb8(800, 600);
        img.write_to(&mut buffer, image::ImageFormat::Png).unwrap();
        let bytes = buffer.into_inner();

        let decoded = decode_poster(bytes).await.unwrap();
        assert!(decoded.width() <= 512);
        assert!(decoded.height() <= 512);
        assert_eq!(decoded.width(), 512);
        assert_eq!(decoded.height(), 384);
    }

    fn test_details(title: &str, year: Option<&str>, media_type: MediaType) -> MediaDetails {
        MediaDetails {
            id: crate::providers::models::ProviderMediaId {
                provider: ProviderKind::Dramachi,
                value: "subj-1".to_string(),
            },
            title: title.to_string(),
            media_type,
            year: year.map(str::to_string),
            description: None,
            tagline: None,
            imdb_rating: None,
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url: None,
            duration: None,
            genres: vec![],
            seasons: vec![],
            dubs: vec![],
            alt_titles: vec![],
            ids: CanonicalIds::default(),
        }
    }

    #[test]
    fn verified_confidence_remake_guard() {
        assert!(verified_confidence(Some(2021)) >= AUTO_SWITCH_THRESHOLD);
        assert!(verified_confidence(None) < AUTO_SWITCH_THRESHOLD);
    }

    #[test]
    fn details_identity_rejects_wrong_title_year_type_season() {
        let names = vec!["Dune".to_string()];
        assert!(details_identity_ok(
            &names,
            Some(2021),
            MediaType::Movie,
            0,
            &test_details("Dune", Some("2021"), MediaType::Movie),
        ));
        // Remake year, wrong type, wrong title all fail.
        assert!(!details_identity_ok(
            &names,
            Some(2021),
            MediaType::Movie,
            0,
            &test_details("Dune", Some("1984"), MediaType::Movie),
        ));
        assert!(!details_identity_ok(
            &names,
            Some(2021),
            MediaType::Movie,
            0,
            &test_details("Dune", Some("2021"), MediaType::Series),
        ));
        assert!(!details_identity_ok(
            &names,
            Some(2021),
            MediaType::Movie,
            0,
            &test_details("Tenet", Some("2020"), MediaType::Movie),
        ));
        // Season pack proves its own season, not season 1.
        let show = vec!["Black Clover".to_string()];
        let s2 = test_details("Black Clover Season 2", Some("2018"), MediaType::Anime);
        assert!(details_identity_ok(
            &show,
            Some(2018),
            MediaType::Anime,
            2,
            &s2
        ));
        assert!(!details_identity_ok(
            &show,
            Some(2018),
            MediaType::Anime,
            1,
            &s2
        ));
    }

    #[test]
    fn apply_learned_match_forgets_conflicting_entry() {
        let mut entry = LearnedTitle {
            aliases: vec!["Poisoned Alias".to_string()],
            subjects: [("dramachi".to_string(), "old".to_string())]
                .into_iter()
                .collect(),
            ids: CanonicalIds {
                anilist: Some("100".to_string()),
                ..Default::default()
            },
            season_counts: vec![12],
            season_counts_by_number: Vec::new(),
            confirmed: 5,
            last_seen: 1,
        };
        let mut details = test_details("Demon Slayer", Some("2019"), MediaType::Anime);
        details.ids = CanonicalIds {
            anilist: Some("200".to_string()),
            ..Default::default()
        };
        let cand = SwitchCandidate {
            provider: ProviderKind::Dramachi,
            details,
            releases: vec![],
            confidence: 0.97,
        };
        apply_learned_match(
            &mut entry,
            "Demon Slayer",
            ProviderKind::Dramachi,
            &cand,
            99,
        );
        assert_eq!(entry.ids.anilist.as_deref(), Some("200"));
        assert!(!entry.aliases.iter().any(|a| a == "Poisoned Alias"));
        assert_eq!(entry.confirmed, 1, "old confirmations forgotten");
        assert_eq!(
            entry.subjects.get("dramachi").map(String::as_str),
            Some("subj-1")
        );
    }

    #[test]
    fn test_find_matching_resource_item_integer_and_string_values() {
        let items = vec![
            serde_json::json!({
                "id": "1001",
                "se": 1,
                "ep": 1
            }),
            serde_json::json!({
                "id": "1002",
                "se": "2",
                "ep": "5"
            }),
        ];

        let matched = find_matching_resource_item(&items, 2, 5);
        assert!(matched.is_some());
        assert_eq!(matched.unwrap().get("id").unwrap().as_str(), Some("1002"));
    }

    #[test]
    fn test_find_matching_resource_item_series_does_not_fall_back_to_episode_one() {
        let items = vec![
            serde_json::json!({
                "id": "1001",
                "se": 1,
                "ep": 1
            }),
            serde_json::json!({
                "id": "1002",
                "se": 1,
                "ep": 2
            }),
        ];

        let matched = find_matching_resource_item(&items, 2, 3);
        assert!(matched.is_none());
    }

    #[test]
    fn test_find_matching_resource_item_movie_matches_first() {
        let items = vec![
            serde_json::json!({
                "id": "movie_res_1"
            }),
            serde_json::json!({
                "id": "movie_res_2"
            }),
        ];

        let matched = find_matching_resource_item(&items, 0, 0);
        assert!(matched.is_some());
        assert_eq!(
            matched.unwrap().get("id").unwrap().as_str(),
            Some("movie_res_1")
        );
    }

    #[test]
    fn test_subtitle_extension_from_url_strips_signed_query_and_fragment() {
        assert_eq!(
            subtitle_extension_from_url(
                "https://cacdn.hakunaymatata.com/subtitle/5cc122.vtt?Policy=eyJ&Signature=abc&Key-Pair-Id=KMH"
            ),
            "vtt"
        );
        assert_eq!(
            subtitle_extension_from_url("https://cdn.example.com/subs/track.ASS?token=123#cue1"),
            "ass"
        );
        assert_eq!(
            subtitle_extension_from_url("https://cdn.example.com/subs/track.ssa"),
            "ssa"
        );
        assert_eq!(
            subtitle_extension_from_url("https://cdn.example.com/subs/track.sub?exp=999"),
            "sub"
        );
        assert_eq!(
            subtitle_extension_from_url("https://cdn.example.com/subs/unknown?format=text"),
            "srt"
        );
    }
    #[test]
    fn test_merge_search_results_merges_same_title_across_providers() {
        let item = |provider: ProviderKind,
                    id: &str,
                    title: &str,
                    year: Option<&str>,
                    poster: Option<&str>| CatalogItem {
            id: crate::providers::models::ProviderMediaId {
                provider,
                value: id.to_string(),
            },
            title: title.to_string(),
            media_type: MediaType::Movie,
            year: year.map(str::to_string),
            poster_url: poster.map(str::to_string),
            season_count: None,
            alt_titles: Vec::new(),
            ids: Default::default(),
        };
        let merged = merge_search_results(
            &parse_user_query("Black Clover"),
            vec![
                (
                    ProviderKind::FourKHdHub,
                    vec![item(
                        ProviderKind::FourKHdHub,
                        "4k1",
                        "Black Clover: Sword of the Wizard King",
                        Some("2023"),
                        None,
                    )],
                ),
                (
                    ProviderKind::MovieBox,
                    vec![
                        item(
                            ProviderKind::MovieBox,
                            "mb1",
                            "Black Clover: Sword of the Wizard King",
                            Some("2023"),
                            Some("poster.jpg"),
                        ),
                        item(ProviderKind::MovieBox, "mb2", "Black Clover", None, None),
                    ],
                ),
                (
                    ProviderKind::Dramachi,
                    vec![item(
                        ProviderKind::Dramachi,
                        "d1",
                        "Black Clover: Sword of the Wizard King (2023)",
                        None,
                        None,
                    )],
                ),
            ],
        );
        assert_eq!(merged.len(), 2);
        // Exact title match leads; the merged card keeps MovieBox metadata.
        assert_eq!(merged[0].title, "Black Clover");
        assert_eq!(merged[1].id.provider, ProviderKind::MovieBox);
        assert_eq!(merged[1].poster_url.as_deref(), Some("poster.jpg"));
    }

    #[test]
    fn test_merge_browse_results_interleaves_and_dedupes() {
        let item = |provider: ProviderKind, id: &str, title: &str| CatalogItem {
            id: crate::providers::models::ProviderMediaId {
                provider,
                value: id.to_string(),
            },
            title: title.to_string(),
            media_type: MediaType::Series,
            year: Some("2024".to_string()),
            poster_url: None,
            season_count: None,
            alt_titles: Vec::new(),
            ids: Default::default(),
        };
        let merged = merge_browse_results(vec![
            (
                ProviderKind::Dramachi,
                vec![
                    item(ProviderKind::Dramachi, "d1", "Solo Leveling"),
                    item(ProviderKind::Dramachi, "d2", "Frieren"),
                    item(ProviderKind::Dramachi, "d3", "Kaiju No. 8"),
                ],
            ),
            (
                ProviderKind::FourKHdHub,
                vec![
                    item(ProviderKind::FourKHdHub, "k1", "Overgeared"),
                    item(ProviderKind::FourKHdHub, "k2", "Solo Leveling"),
                ],
            ),
            (
                ProviderKind::Addons,
                vec![item(ProviderKind::Addons, "a1", "Black Clover")],
            ),
        ]);
        let titles: Vec<&str> = merged.iter().map(|i| i.title.as_str()).collect();
        // Round-robin: one card per provider per cycle, duplicate
        // "Solo Leveling" merged into its earliest slot.
        assert_eq!(
            titles,
            vec![
                "Solo Leveling",
                "Overgeared",
                "Black Clover",
                "Frieren",
                "Kaiju No. 8"
            ]
        );
    }
    #[test]
    fn capped_timeout_binds_step_to_deadline() {
        let deadline = Instant::now() + Duration::from_secs(2);
        let cap = capped_timeout(Duration::from_secs(8), deadline).unwrap();
        assert!(cap <= Duration::from_secs(2) && cap > Duration::from_secs(1));
        // Step shorter than remaining budget passes through.
        assert_eq!(
            capped_timeout(Duration::from_millis(100), deadline),
            Some(Duration::from_millis(100))
        );
        // Spent budget = couldn't check, never a zero-time "none".
        let past = Instant::now() - Duration::from_secs(1);
        assert_eq!(capped_timeout(Duration::from_secs(5), past), None);
    }

    #[test]
    fn alias_ttl_and_replace_rules_prevent_flap() {
        assert_eq!(alias_ttl(1), ALIAS_BARE_TTL);
        assert_eq!(alias_ttl(5), ALIAS_RICH_TTL);
        assert!(ALIAS_RICH_TTL < Duration::from_secs(24 * 60 * 60));
        // Bare refresh never overwrites a rich set.
        assert!(!should_replace_alias(Some(6), 1));
        assert!(should_replace_alias(Some(6), 3));
        assert!(should_replace_alias(Some(1), 1));
        assert!(should_replace_alias(None, 1));
    }

    #[test]
    fn variant_batches_title_and_season_first() {
        let base: Vec<String> = ["black clover", "burakku kuroba", "bc"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let season: Vec<String> = vec!["black clover season 2".to_string()];
        let (first, rest) = variant_batches(&base, &season);
        assert_eq!(first, vec!["black clover", "black clover season 2"]);
        assert_eq!(rest, vec!["burakku kuroba", "bc"]);
        // Movies: title only first (mobile contention), alts after.
        let (first, rest) = variant_batches(&base, &[]);
        assert_eq!(first, vec!["black clover"]);
        assert_eq!(rest, vec!["burakku kuroba", "bc"]);
    }

    #[test]
    fn candidate_sort_language_tiebreak_before_take3() {
        // Equal identity scores: Hindi-tagged listing first even
        // when its subject_id sorts later; higher score still wins.
        let mut cands = vec![
            (
                0.95,
                catalog_item(
                    ProviderKind::MoviesDrive,
                    "a-original",
                    "Show (2024)",
                    Some("2024"),
                    MediaType::Series,
                ),
            ),
            (
                0.95,
                catalog_item(
                    ProviderKind::MoviesDrive,
                    "z-hindi",
                    "Show (2024) - Hindi Dub",
                    Some("2024"),
                    MediaType::Series,
                ),
            ),
            (
                0.96,
                catalog_item(
                    ProviderKind::MoviesDrive,
                    "m-best",
                    "Show (2024)",
                    Some("2024"),
                    MediaType::Series,
                ),
            ),
            (
                0.95,
                catalog_item(
                    ProviderKind::MoviesDrive,
                    "b-english",
                    "Show (2024) - English Dub",
                    Some("2024"),
                    MediaType::Series,
                ),
            ),
        ];
        sort_candidates(&mut cands);
        let ids: Vec<&str> = cands.iter().map(|(_, h)| h.id.value.as_str()).collect();
        assert_eq!(ids, vec!["m-best", "z-hindi", "b-english", "a-original"]);
    }

    #[test]
    fn batch2_runs_only_while_no_hindi_auto_hit() {
        let original = vec![(
            0.95,
            catalog_item(
                ProviderKind::MoviesDrive,
                "a",
                "Show (2024)",
                Some("2024"),
                MediaType::Series,
            ),
        )];
        assert!(
            needs_batch2(&original),
            "Original auto hit must not block Hindi search"
        );
        let hindi = vec![(
            0.95,
            catalog_item(
                ProviderKind::MoviesDrive,
                "z",
                "Show (2024) - Hindi Dub",
                Some("2024"),
                MediaType::Series,
            ),
        )];
        assert!(!needs_batch2(&hindi), "Hindi auto hit keeps identity exit");
        let ask_hindi = vec![(
            0.80,
            catalog_item(
                ProviderKind::MoviesDrive,
                "z",
                "Show (2024) - Hindi Dub",
                Some("2024"),
                MediaType::Series,
            ),
        )];
        assert!(needs_batch2(&ask_hindi), "ask-band Hindi is not an exit");
        assert!(needs_batch2(&[]));
    }

    #[test]
    fn release_hindi_backend_authoritative_no_multi() {
        let mut rel = Release {
            provider: ProviderKind::MoviesDrive,
            filename: "Show S01E01 Hindi 1080p.mkv".to_string(),
            quality: Some("1080p".to_string()),
            codec: None,
            language: None,
            size_bytes: Some(1_000),
            season: Some(1),
            episode: Some(1),
            mirrors: vec![],
            resource_id: None,
            file_idx: None,
            seeders: None,
        };
        assert!(release_has_hindi(&rel, "Show"));
        // Backend says English: filename cannot invent Hindi.
        rel.language = Some("English".to_string());
        assert!(!release_has_hindi(&rel, "Show"));
        // Multi names no language; filename Hindi still counts.
        rel.language = Some("Multi Audio".to_string());
        assert!(release_has_hindi(&rel, "Show"));
        rel.filename = "Show S01E01 Multi Audio 1080p.mkv".to_string();
        assert!(
            !release_has_hindi(&rel, "Show"),
            "multi never implies Hindi"
        );
        // Title words are not audio.
        rel.language = None;
        rel.filename = "Hindi Medium 2017 1080p.mkv".to_string();
        assert!(!release_has_hindi(&rel, "Hindi Medium"));
    }

    #[test]
    fn merge_releases_into_preserves_mirrors_seeders_hindi() {
        use crate::providers::models::SourceMirror;
        let mirror = |url: &str| SourceMirror {
            label: "Source".to_string(),
            resolver_url: url.to_string(),
            headers: vec![],
            direct_file: true,
        };
        let base_rel = Release {
            provider: ProviderKind::MoviesDrive,
            filename: "Show S01E01 1080p.mkv".to_string(),
            quality: Some("1080p".to_string()),
            codec: None,
            language: Some("English".to_string()),
            size_bytes: Some(1_000),
            season: Some(1),
            episode: Some(1),
            mirrors: vec![mirror("https://a.example/file")],
            resource_id: None,
            file_idx: None,
            seeders: Some(5),
        };
        let mut dup = base_rel.clone();
        dup.language = Some("Hindi".to_string());
        dup.seeders = Some(42);
        dup.mirrors = vec![mirror("https://b.example/file")];
        let mut other = base_rel.clone();
        other.filename = "Show S01E01 720p.mkv".to_string();
        other.size_bytes = Some(500);
        other.mirrors = vec![mirror("https://c.example/file")];
        let mut base = vec![base_rel];
        merge_releases_into(&mut base, vec![dup, other]);
        assert_eq!(base.len(), 2);
        assert_eq!(base[0].mirrors.len(), 2, "backup mirror survives");
        assert_eq!(base[0].seeders, Some(42));
        assert_eq!(base[0].language.as_deref(), Some("Hindi"));
    }

    #[tokio::test]
    async fn alternatives_respects_open_breaker_as_unreachable() {
        // Phase 5 admission: an open-breaker provider is not
        // blasted by alternatives; it reports couldn't-check.
        let svc = PlayoraService::new();
        for _ in 0..3 {
            svc.router.record_failure(
                ProviderKind::MoviesDrive,
                &ProviderError::Network("timeout".into()),
            );
        }
        let result = svc
            .find_alternatives(
                "Some Title",
                &[],
                Some(2024),
                MediaType::Movie,
                0,
                0,
                &[ProviderKind::MoviesDrive],
                true,
            )
            .await;
        assert!(result.candidates.is_empty());
        assert_eq!(result.unreachable, vec![ProviderKind::MoviesDrive]);
        assert!(result.checked.contains(&ProviderKind::MoviesDrive));
    }

    #[tokio::test]
    async fn single_flight_shares_one_run_and_grace_does_not_cancel() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let inflight: Arc<
            Mutex<HashMap<String, tokio::sync::watch::Receiver<Option<Option<String>>>>>,
        > = Arc::new(Mutex::new(HashMap::new()));
        let calls = Arc::new(AtomicUsize::new(0));
        let produce = {
            let calls = Arc::clone(&calls);
            move || {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    Some("aliases".to_string())
                }
            }
        };
        // Two concurrent callers, one run.
        let (a, b) = tokio::join!(
            single_flight(&inflight, "k", Duration::from_secs(2), produce.clone()),
            single_flight(&inflight, "k", Duration::from_secs(2), produce.clone()),
        );
        assert_eq!(a.as_deref(), Some("aliases"));
        assert_eq!(b.as_deref(), Some("aliases"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Grace expiry returns None but the run keeps going and
        // a later caller joins the same run.
        let impatient =
            single_flight(&inflight, "k2", Duration::from_millis(10), produce.clone()).await;
        assert_eq!(impatient, None);
        let patient = single_flight(&inflight, "k2", Duration::from_secs(2), produce).await;
        assert_eq!(patient.as_deref(), Some("aliases"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn user_query_cleaning_tags_season_year() {
        let q = parse_user_query("King [Hindi][CAM]");
        assert_eq!(q.base, "king");
        assert_eq!(q.variants, vec!["king".to_string()]);

        let q = parse_user_query("[Hindi] Black Clover Season 2");
        assert_eq!(q.base, "black clover");
        assert_eq!(q.season, Some(2));
        assert_eq!(
            q.variants,
            vec![
                "black clover".to_string(),
                "black clover season 2".to_string(),
                "black clover s02".to_string(),
            ]
        );

        let q = parse_user_query("Dune 2021 Hindi Dubbed");
        assert_eq!(q.base, "dune");
        assert_eq!(q.year, Some(2021));
        assert!(q.variants.iter().any(|v| v == "dune 2021"));

        // Movie part stays in the base; native query stays whole.
        assert_eq!(parse_user_query("Dune Part Two").base, "dune part two");
        assert_eq!(parse_user_query("鬼滅の刃").base, "鬼滅の刃");
        assert_eq!(parse_user_query("दिल्ली").base, "दिल्ली");
    }

    fn metadata_hit(
        title: &str,
        alts: &[&str],
        year: Option<&str>,
    ) -> crate::sources::metadata::MetadataHit {
        crate::sources::metadata::MetadataHit {
            title: title.to_string(),
            alt_titles: alts.iter().map(|s| s.to_string()).collect(),
            media_type: MediaType::Anime,
            year: year.map(str::to_string),
            poster_url: None,
            backdrop_url: None,
            overview: None,
            season_count: None,
            episode_count: None,
            rating: None,
            ids: CanonicalIds::default(),
        }
    }

    #[test]
    fn alias_expansion_exact_intersect_only() {
        let q = parse_user_query("Demon Slayer");
        let hits = vec![
            metadata_hit(
                "Demon Slayer",
                &["Kimetsu no Yaiba", "鬼滅の刃"],
                Some("2019"),
            ),
            // Season 2 record does not expand a base query, and a
            // non-intersecting hit never expands.
            metadata_hit("Demon Slayer Season 2", &["Kimetsu S2"], Some("2021")),
            metadata_hit("Jujutsu Kaisen", &["JJK"], Some("2020")),
        ];
        let bases = alias_expansion_bases(&q, &hits);
        assert!(bases.iter().any(|b| b == "kimetsu no yaiba"), "{bases:?}");
        assert!(bases.iter().any(|b| b == "鬼滅の刃"), "{bases:?}");

        // Remake-era conflict: same name, years far apart, no
        // query year — expand nothing.
        let hits = vec![
            metadata_hit("Demon Slayer", &["Kimetsu no Yaiba"], Some("2019")),
            metadata_hit("Demon Slayer", &["Other Name"], Some("1999")),
        ];
        assert!(alias_expansion_bases(&q, &hits).is_empty());
        // Query year narrows it back.
        let q = parse_user_query("Demon Slayer 2019");
        assert!(
            alias_expansion_bases(&q, &hits)
                .iter()
                .any(|b| b == "kimetsu no yaiba")
        );
    }

    #[test]
    fn merge_search_ranks_alias_and_alt_title_matches_exact() {
        let item = |id: &str, title: &str, alts: &[&str]| CatalogItem {
            id: crate::providers::models::ProviderMediaId {
                provider: ProviderKind::Dramachi,
                value: id.to_string(),
            },
            title: title.to_string(),
            media_type: MediaType::Anime,
            year: Some("2019".to_string()),
            poster_url: None,
            season_count: None,
            alt_titles: alts.iter().map(|s| s.to_string()).collect(),
            ids: Default::default(),
        };
        let mut q = parse_user_query("Demon Slayer");
        q.alias_bases = vec!["kimetsu no yaiba".to_string()];
        let merged = merge_search_results(
            &q,
            vec![(
                ProviderKind::Dramachi,
                vec![
                    item("1", "Demon Slayer Academy", &[]),
                    // Listed under romaji, no English alt: exact
                    // via the alias base, must outrank the prefix hit.
                    item("2", "Kimetsu no Yaiba", &[]),
                    // English title only in alt_titles: also exact.
                    item("3", "鬼滅の刃", &["Demon Slayer"]),
                ],
            )],
        );
        assert_eq!(merged[0].id.value, "2");
        assert_eq!(merged[1].id.value, "3");
        assert_eq!(merged[2].id.value, "1");
    }

    #[test]
    fn variant_batches_top_alias_season_variants_bounded() {
        let base: Vec<String> = ["black clover", "burakku kuroba", "bc"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let season: Vec<String> = [
            "black clover season 2",
            "burakku kuroba season 2",
            "bc season 2",
            "black clover s02",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (first, rest) = variant_batches(&base, &season);
        assert_eq!(first, vec!["black clover", "black clover season 2"]);
        assert!(rest.iter().any(|v| v == "bc season 2"));
        assert!(rest.iter().any(|v| v == "burakku kuroba"));
    }
    fn catalog_item(
        provider: ProviderKind,
        id: &str,
        title: &str,
        year: Option<&str>,
        media_type: MediaType,
    ) -> CatalogItem {
        CatalogItem {
            id: crate::providers::models::ProviderMediaId {
                provider,
                value: id.to_string(),
            },
            title: title.to_string(),
            media_type,
            year: year.map(str::to_string),
            poster_url: None,
            season_count: None,
            alt_titles: Vec::new(),
            ids: Default::default(),
        }
    }

    #[test]
    fn catalog_year_off_by_one_guarded_and_parts_separate() {
        // Exact primary base, one-year provider disagreement: merge.
        let a = catalog_item(
            ProviderKind::MovieBox,
            "1",
            "King",
            Some("2026"),
            MediaType::Movie,
        );
        let b = catalog_item(
            ProviderKind::Dramachi,
            "2",
            "King",
            Some("2025"),
            MediaType::Movie,
        );
        assert!(same_catalog_identity(&a, &b));
        // Two years apart never merges (remake).
        let c = catalog_item(
            ProviderKind::Dramachi,
            "3",
            "King",
            Some("2024"),
            MediaType::Movie,
        );
        assert!(!same_catalog_identity(&a, &c));
        // Alt-title-only match across a year gap does not merge.
        let mut d = catalog_item(
            ProviderKind::Dramachi,
            "4",
            "Raja",
            Some("2025"),
            MediaType::Movie,
        );
        d.alt_titles = vec!["King".to_string()];
        assert!(!same_catalog_identity(&a, &d));
        // Part 1 vs Part 2 are different cards.
        let p1 = catalog_item(
            ProviderKind::MovieBox,
            "5",
            "Show Part 1",
            Some("2024"),
            MediaType::Anime,
        );
        let p2 = catalog_item(
            ProviderKind::Dramachi,
            "6",
            "Show Part 2",
            Some("2024"),
            MediaType::Anime,
        );
        assert!(!same_catalog_identity(&p1, &p2));
        let merged = merge_browse_results(vec![
            (ProviderKind::MovieBox, vec![p1]),
            (ProviderKind::Dramachi, vec![p2]),
        ]);
        assert_eq!(merged.len(), 2);
        // Season packs of one show still merge into one card.
        let s1 = catalog_item(
            ProviderKind::MovieBox,
            "7",
            "Show Season 1",
            Some("2024"),
            MediaType::Anime,
        );
        let s2 = catalog_item(
            ProviderKind::Dramachi,
            "8",
            "Show Season 2",
            Some("2024"),
            MediaType::Anime,
        );
        assert!(same_catalog_identity(&s1, &s2));
    }

    #[test]
    fn merge_card_swap_preserves_ids_and_alt_titles() {
        let mut first = catalog_item(
            ProviderKind::Dramachi,
            "d1",
            "Kimetsu no Yaiba Season 2",
            Some("2021"),
            MediaType::Anime,
        );
        first.alt_titles = vec!["Demon Slayer".to_string()];
        first.ids.anilist = Some("100".to_string());
        let mut second = catalog_item(
            ProviderKind::MovieBox,
            "m1",
            "Demon Slayer",
            Some("2019"),
            MediaType::Anime,
        );
        second.alt_titles = vec!["Kimetsu no Yaiba".to_string()];
        // Year differs by 2, so force identity via shared ID.
        second.ids.anilist = Some("100".to_string());
        second.ids.imdb = Some("tt1".to_string());
        let merged = merge_browse_results(vec![
            (ProviderKind::Dramachi, vec![first]),
            (ProviderKind::MovieBox, vec![second]),
        ]);
        assert_eq!(merged.len(), 1);
        let card = &merged[0];
        assert_eq!(card.title, "Demon Slayer", "base card preferred over pack");
        assert_eq!(card.ids.anilist.as_deref(), Some("100"));
        assert_eq!(card.ids.imdb.as_deref(), Some("tt1"));
        assert!(
            card.alt_titles.iter().any(|t| t.contains("Kimetsu")),
            "aliases survive swap: {:?}",
            card.alt_titles
        );
    }

    #[test]
    fn dead_key_canonical_matching() {
        let mut dead: HashMap<String, i64> = HashMap::new();
        dead.insert(
            match_cache_key("King [Hindi][CAM]", Some(2026), MediaType::Movie),
            1,
        );
        dead.insert(match_cache_key("Show", Some(2024), MediaType::Anime), 1);
        // Same canonical identity under a different provider spelling.
        assert!(dead_key_matches(
            &dead,
            &catalog_item(
                ProviderKind::Dramachi,
                "x",
                "King",
                Some("2026"),
                MediaType::Movie
            )
        ));
        // Known different year never matches.
        assert!(!dead_key_matches(
            &dead,
            &catalog_item(
                ProviderKind::Dramachi,
                "x",
                "King",
                Some("2025"),
                MediaType::Movie
            )
        ));
        // Episodic flavour difference (anime vs series) matches.
        assert!(dead_key_matches(
            &dead,
            &catalog_item(
                ProviderKind::Dramachi,
                "x",
                "Show",
                Some("2024"),
                MediaType::Series
            )
        ));
        // Season-pack card of a dead base show hides too.
        assert!(dead_key_matches(
            &dead,
            &catalog_item(
                ProviderKind::Dramachi,
                "x",
                "Show Season 2",
                Some("2024"),
                MediaType::Series
            )
        ));
        // Yearless card matches on base/type/season/part.
        assert!(dead_key_matches(
            &dead,
            &catalog_item(ProviderKind::Dramachi, "x", "King", None, MediaType::Movie)
        ));
    }

    #[test]
    fn dead_verdict_gate_ask_band_never_dead() {
        assert!(PlayoraService::dead_verdict_allowed(
            true, true, false, 0, 0, false
        ));
        assert!(PlayoraService::dead_verdict_allowed(
            true, true, false, 1, 1, false
        ));
        // Ask-band / mapping-unknown seen: never dead.
        assert!(!PlayoraService::dead_verdict_allowed(
            true, true, false, 0, 0, true
        ));
        assert!(!PlayoraService::dead_verdict_allowed(
            false, true, false, 0, 0, false
        ));
        assert!(!PlayoraService::dead_verdict_allowed(
            true, false, false, 0, 0, false
        ));
        assert!(!PlayoraService::dead_verdict_allowed(
            true, true, true, 0, 0, false
        ));
        assert!(!PlayoraService::dead_verdict_allowed(
            true, true, false, 2, 1, false
        ));
        assert!(!PlayoraService::dead_verdict_allowed(
            true, true, false, 1, 2, false
        ));
    }

    #[test]
    fn cap_map_evicts_oldest() {
        let mut map: HashMap<String, i64> = (0..10).map(|i| (format!("k{i}"), i)).collect();
        cap_map(&mut map, 4, |v| *v);
        assert_eq!(map.len(), 4);
        assert!(map.contains_key("k9") && !map.contains_key("k0"));
    }

    #[test]
    fn season_counts_derive_from_details_by_number() {
        let mut details = test_details("Show", Some("2024"), MediaType::Series);
        let season = |number: usize, eps: &[usize]| crate::providers::models::Season {
            number,
            episodes: eps
                .iter()
                .map(|n| crate::providers::models::Episode {
                    season: number,
                    number: *n,
                    title: None,
                    overview: None,
                })
                .collect(),
        };
        // Specials + a gap in S1 numbering: max number wins.
        details.seasons = vec![
            season(0, &[1, 2]),
            season(1, &[1, 2, 12]),
            season(2, &[1, 2, 3]),
        ];
        assert_eq!(
            season_counts_from_details(&details),
            vec![(0, 2), (1, 12), (2, 3)]
        );
        // Merge keeps the larger count per season.
        assert_eq!(
            merge_season_counts(&[(1, 12)], &[(1, 10), (2, 3)]),
            vec![(1, 12), (2, 3)]
        );
        // Cold-start effective episode from details-derived counts:
        // single absolute list, learned counts empty but details
        // of a multi-season listing would be exact — here the
        // absolute list itself plus learned prior counts maps.
        let mut absolute_details = test_details("Show", Some("2024"), MediaType::Series);
        absolute_details.seasons = vec![season(1, &(1..=24).collect::<Vec<_>>())];
        assert_eq!(
            PlayoraService::effective_episode(&absolute_details, 2, 5, &[(1, 12), (2, 12)]),
            Some((1, 17))
        );
        // Gap in prior counts: unknown, not shifted.
        assert_eq!(
            PlayoraService::effective_episode(&absolute_details, 3, 1, &[(1, 12), (3, 12)]),
            None
        );
        // Multi-season continuous absolute numbering (e.g. Dramachi AoT:
        // S1=1..25, S2=26..37) maps S2E5 -> (2, 30) on cold start.
        let mut dramachi_details = test_details("Attack on Titan", Some("2013"), MediaType::Series);
        dramachi_details.seasons = vec![
            season(1, &(1..=25).collect::<Vec<_>>()),
            season(2, &(26..=37).collect::<Vec<_>>()),
        ];
        assert_eq!(
            PlayoraService::effective_episode(&dramachi_details, 2, 5, &[]),
            Some((2, 30))
        );
        // Non-contiguous start (e.g. 28 instead of 26): never guess offset.
        dramachi_details.seasons[1] = season(2, &(28..=37).collect::<Vec<_>>());
        assert_eq!(
            PlayoraService::effective_episode(&dramachi_details, 2, 5, &[]),
            None
        );
    }
}
