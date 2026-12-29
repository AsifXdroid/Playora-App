//! Cross-provider title matching for the automatic provider switcher.
//!
//! IDs are provider-scoped and there is no shared external ID in the common
//! models, so the switcher matches by **title + year + type** (design Part 3
//! §3). Everything in this module is pure functions over strings, so the
//! matching rules are unit-testable without any provider or network access.
//!
//! Rules (in order):
//! 1. `normalize_title`: lowercase, strip diacritics/punctuation, collapse
//!    whitespace, drop a trailing year, drop leading articles, drop provider
//!    suffixes (`- Hindi Dubbed`, `Hindi Dub`, …) and a trailing `Season 1` /
//!    `S01` (season one is the implicit default — later seasons are kept, so
//!    "Solo Leveling" never matches "Solo Leveling Season 2").
//! 2. `score_candidate`: type must match exactly; year exact is best, ±1
//!    accepted with a small penalty, missing year on either side is neutral
//!    (small penalty), ≥2 years mismatch fails outright; title must be a
//!    normalised exact match, token-set overlap ≥ 0.85, or normalised edit
//!    similarity ≥ 0.9.
//!
//! Confidence thresholds (design §3): ≥ 0.90 auto-switch, 0.70–0.89 ask the
//! user once inline, < 0.70 not a match.

use crate::providers::models::{CatalogItem, MediaType};

/// Score at or above which the switcher auto-plays the match silently.
pub const AUTO_SWITCH_THRESHOLD: f32 = 0.90;
/// Score at or above which the switcher asks the user once inline instead of
/// auto-playing. Below this, the candidate is not a match.
pub const ASK_THRESHOLD: f32 = 0.70;

/// Map a precomposed / accented Latin character to its plain ASCII base
/// letter. Only the common Latin-1 / Latin Extended-A letters providers
/// actually return in titles; anything unmapped is dropped by the
/// punctuation pass (it is not alphanumeric ASCII).
fn strip_diacritic(c: char) -> Option<char> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ȁ' | 'ȃ' | 'ạ' | 'ả' | 'ấ'
        | 'ầ' | 'ẩ' | 'ẫ' | 'ậ' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ȅ' | 'ȇ' | 'ẹ' | 'ẻ' | 'ẽ' | 'ế'
        | 'ề' | 'ể' | 'ễ' | 'ệ' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ị' | 'ỉ' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŉ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ǒ' | 'ȍ' | 'ȏ' | 'ọ' | 'ỏ' | 'ố'
        | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' | 'ſ' => 's',
        'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ǔ' | 'ȕ' | 'ȗ' | 'ụ' | 'ủ'
        | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        'æ' => return None, // handled by caller as two letters; see below
        'œ' => return None,
        'ß' => return None,
        _ => return None,
    })
}

/// Parsed title identity: base name with season/part/year/tags extracted
/// as fields instead of poisoning (or being lost from) the name.
/// Name engine Phase 1 (2026-12-29): "Black Clover Season 2",
/// "[Hindi] King", "CAM King" and "King [HINDI][CAM]" must all resolve
/// to the same base, with season compared separately — never mixed,
/// never lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTitle {
    pub base: String,
    pub season: Option<u32>,
    pub part: Option<u32>,
    pub final_season: bool,
    pub year: Option<i32>,
}

fn tokenize_title(raw: &str) -> Vec<String> {
    let mut folded = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_ascii() {
            folded.push(c.to_ascii_lowercase());
        } else {
            match c {
                'æ' | 'Æ' => folded.push_str("ae"),
                'œ' | 'Œ' => folded.push_str("oe"),
                'ß' => folded.push_str("ss"),
                _ => {
                    let lower = c.to_lowercase().next().unwrap_or(c);
                    if let Some(base) = strip_diacritic(lower) {
                        folded.push(base);
                    } else if lower.is_alphanumeric() {
                        folded.push(lower);
                    } else {
                        folded.push(' ');
                    }
                }
            }
        }
    }
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

/// Strip leading bracket blocks that are pure tags: "[Hindi] King",
/// "(2026) King", "【CAM】King". A bracketed real title word is kept:
/// only blocks whose every token is a tag/year/language are dropped.
fn strip_bracket_prefix(raw: &str) -> &str {
    let mut rest = raw.trim_start();
    loop {
        let mut chars = rest.chars();
        let Some(open) = chars.next() else { break };
        let close = match open {
            '[' => ']',
            '(' => ')',
            '【' => '】',
            _ => break,
        };
        let Some(end) = rest.find(close) else { break };
        let inner = &rest[open.len_utf8()..end];
        let toks = tokenize_title(inner);
        if toks.is_empty()
            || !toks
                .iter()
                .all(|t| is_release_tag_token(t) || is_year_token(t))
        {
            break;
        }
        rest = rest[end + close.len_utf8()..].trim_start();
    }
    rest
}

fn parse_roman(token: &str) -> Option<u32> {
    Some(match token {
        "i" => 1,
        "ii" => 2,
        "iii" => 3,
        "iv" => 4,
        "v" => 5,
        "vi" => 6,
        "vii" => 7,
        "viii" => 8,
        "ix" => 9,
        "x" => 10,
        _ => return None,
    })
}

fn parse_ordinal(token: &str) -> Option<u32> {
    for suffix in ["st", "nd", "rd", "th"] {
        if let Some(num) = token.strip_suffix(suffix) {
            if let Ok(n) = num.parse::<u32>() {
                if (1..=50).contains(&n) {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn parse_small_number(token: &str) -> Option<u32> {
    if let Ok(n) = token.parse::<u32>() {
        if (1..=50).contains(&n) {
            return Some(n);
        }
        return None;
    }
    parse_ordinal(token).or_else(|| parse_roman(token))
}

/// `s02`, `s2`, `s02e05` season markers.
fn parse_s_token(token: &str) -> Option<u32> {
    let rest = token.strip_prefix('s')?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    // Remainder must be empty or an episode marker (e05).
    let tail = &rest[digits.len()..];
    if !tail.is_empty() && !tail.starts_with('e') {
        return None;
    }
    digits.parse::<u32>().ok().filter(|n| (1..=50).contains(n))
}

fn is_edition_token(token: &str) -> bool {
    matches!(
        token,
        "unrated" | "remastered" | "imax" | "extended" | "theatrical"
    )
}

/// Parse a raw provider title into base + structure. `episodic` decides
/// part/cour handling: series parts are extracted, movie parts stay in
/// the base ("Dune Part Two" is a different movie, not a season).
pub fn parse_title(raw: &str, episodic: bool) -> ParsedTitle {
    let mut tokens = tokenize_title(strip_bracket_prefix(raw));
    let mut season: Option<u32> = None;
    let mut part: Option<u32> = None;
    let mut final_season = false;
    let mut year: Option<i32> = None;

    while matches!(tokens.first().map(|t| t.as_str()), Some("the" | "a" | "an")) {
        tokens.remove(0);
    }
    // Prefix tags (never language alone: "Hindi Medium" is a title;
    // bracketed "[Hindi]" was handled above). Never strip last token.
    loop {
        if tokens.len() < 2 {
            break;
        }
        let first = tokens[0].clone();
        if is_year_token(&first) {
            if year.is_none() {
                year = first.parse::<i32>().ok();
            }
            tokens.remove(0);
        } else if matches!(
            first.as_str(),
            "cam" | "hdcam" | "hdts" | "telesync" | "telecine" | "hdrip"
                | "webrip" | "webdl" | "bluray" | "2160p" | "1080p" | "720p"
                | "480p" | "4k" | "uhd"
        ) {
            tokens.remove(0);
        } else {
            break;
        }
    }

    loop {
        let before = tokens.len();
        if tokens.len() >= 2 {
            let last = tokens[tokens.len() - 1].clone();
            let prev = tokens[tokens.len() - 2].clone();
            if is_year_token(&last) {
                if year.is_none() {
                    year = last.parse::<i32>().ok();
                }
                tokens.pop();
                continue;
            }
            // Season forms.
            if prev == "season" {
                if last == "final" {
                    final_season = true;
                    tokens.truncate(tokens.len() - 2);
                    continue;
                }
                if let Some(n) = parse_small_number(&last) {
                    if season.is_none() {
                        season = Some(n);
                    }
                    tokens.truncate(tokens.len() - 2);
                    continue;
                }
            }
            if last == "season" {
                if prev == "final" {
                    final_season = true;
                    tokens.truncate(tokens.len() - 2);
                    continue;
                }
                if let Some(n) = parse_ordinal(&prev) {
                    if season.is_none() {
                        season = Some(n);
                    }
                    tokens.truncate(tokens.len() - 2);
                    continue;
                }
            }
            if let Some(n) = parse_s_token(&last) {
                if season.is_none() {
                    season = Some(n);
                }
                tokens.pop();
                continue;
            }
            // Part / cour: series only.
            if episodic && matches!(prev.as_str(), "part" | "cour" | "volume" | "vol") {
                if let Some(n) = parse_small_number(&last) {
                    if part.is_none() {
                        part = Some(n);
                    }
                    tokens.truncate(tokens.len() - 2);
                    continue;
                }
            }
            if episodic && matches!(last.as_str(), "part" | "cour") {
                if let Some(n) = parse_ordinal(&prev) {
                    if part.is_none() {
                        part = Some(n);
                    }
                    tokens.truncate(tokens.len() - 2);
                    continue;
                }
            }
            // "director s cut" (apostrophe split).
            if tokens.len() >= 4
                && tokens[tokens.len() - 3] == "director"
                && prev == "s"
                && last == "cut"
            {
                tokens.truncate(tokens.len() - 3);
                continue;
            }
            // Edition phrases.
            if matches!(
                (prev.as_str(), last.as_str()),
                ("directors", "cut")
                    | ("director", "cut")
                    | ("extended", "cut")
                    | ("extended", "edition")
                    | ("special", "edition")
                    | ("anniversary", "edition")
                    | ("ultimate", "cut")
                    | ("theatrical", "cut")
                    | ("imax", "edition")
                    | ("web", "dl")
                    | ("dual", "audio")
                    | ("multi", "audio")
                    | ("hindi", "dubbed")
                    | ("hindi", "dub")
                    | ("english", "dubbed")
                    | ("english", "dub")
                    | ("english", "sub")
            ) && tokens.len() >= 3
            {
                tokens.truncate(tokens.len() - 2);
                continue;
            }
            if is_release_tag_token(&last) || is_edition_token(&last) {
                tokens.pop();
                continue;
            }
        }
        if tokens.len() == before {
            break;
        }
    }

    ParsedTitle {
        base: tokens.join(" "),
        season,
        part,
        final_season,
        year,
    }
}

/// Normalise a title for cross-provider comparison: parsed base only.
/// Season/tags/year live in `parse_title` fields, compared separately.
pub fn normalize_title(raw: &str) -> String {
    parse_title(raw, false).base
}

fn is_release_tag_token(token: &str) -> bool {
    matches!(
        token,
        "cam" | "hdcam" | "hdrip" | "webrip" | "webdl" | "bluray" | "brrip"
            | "dvdrip" | "hdts" | "telesync" | "telecine" | "predvd" | "dvdscr"
            | "hdtv" | "hd" | "sd" | "4k" | "uhd" | "2160p" | "1440p" | "1080p"
            | "720p" | "576p" | "480p" | "360p" | "240p"
            | "hindi" | "english" | "tamil" | "telugu" | "kannada" | "malayalam"
            | "bengali" | "marathi" | "punjabi" | "gujarati" | "urdu" | "dubbed"
            | "dub" | "subbed" | "subs" | "sub" | "esub" | "esubs" | "audio"
            | "multi" | "dual" | "org" | "original"
    )
}

fn is_year_token(token: &str) -> bool {
    token.len() == 4
        && token.bytes().all(|b| b.is_ascii_digit())
        && matches!(token.as_bytes()[0], b'1' | b'2')
}

/// Parse a 4-digit year out of a provider year string (`"2021"`,
/// `"2021-03-04"`, `"Release: 2021"`). Returns `None` when no year is found.
pub fn parse_year(raw: Option<&str>) -> Option<i32> {
    let s = raw?;
    let bytes = s.as_bytes();
    bytes.windows(4).find_map(|w| {
        if w.iter().all(|b| b.is_ascii_digit()) && matches!(w[0], b'1' | b'2') {
            std::str::from_utf8(w).ok()?.parse::<i32>().ok()
        } else {
            None
        }
    })
}

/// Jaccard overlap of the two token sets: |A ∩ B| / |A ∪ B|.
fn token_overlap(a: &str, b: &str) -> f32 {
    let a_set: std::collections::HashSet<&str> = a.split(' ').filter(|t| !t.is_empty()).collect();
    let b_set: std::collections::HashSet<&str> = b.split(' ').filter(|t| !t.is_empty()).collect();
    if a_set.is_empty() || b_set.is_empty() {
        return 0.0;
    }
    let inter = a_set.intersection(&b_set).count() as f32;
    let union = a_set.union(&b_set).count() as f32;
    inter / union
}

/// Normalised edit similarity: 1 − (levenshtein / max length). 1.0 is equal.
fn edit_similarity(a: &str, b: &str) -> f32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let max_len = a.len().max(b.len()) as f32;
    if max_len == 0.0 {
        return 1.0;
    }
    // Single-row Levenshtein.
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    1.0 - (prev[b.len()] as f32 / max_len)
}

/// Title-only similarity used to pick the best of a candidate's
/// main/alt titles before the full scoring gates run.
fn title_similarity(a: &str, b: &str) -> f32 {
    if a == b {
        1.0
    } else {
        token_overlap(a, b).max(edit_similarity(a, b))
    }
}

/// Score a search candidate against the title the user is watching.
pub fn score_candidate(
    title: &str,
    year: Option<i32>,
    media_type: MediaType,
    candidate: &CatalogItem,
) -> f32 {
    score_candidate_for_season(title, year, media_type, candidate, None)
}

/// Season-aware scoring (name engine): identity is base + aliases;
/// season is a field. A "Season 2" listing matches the base show, but
/// never serves a different requested season. Low-confidence fuzzy
/// never reaches the auto tier.
pub fn score_candidate_for_season(
    title: &str,
    year: Option<i32>,
    media_type: MediaType,
    candidate: &CatalogItem,
    requested_season: Option<usize>,
) -> f32 {
    if candidate.media_type.is_episodic() != media_type.is_episodic() {
        return 0.0;
    }
    let episodic = media_type.is_episodic();
    let query = parse_title(title, episodic);
    if query.base.is_empty() {
        return 0.0;
    }
    let mut cand_titles = vec![candidate.title.clone()];
    cand_titles.extend(candidate.alt_titles.iter().cloned());
    let mut best_title_score = 0.0f32;
    let mut cand_year = parse_year(candidate.year.as_deref());
    for raw in &cand_titles {
        let cand = parse_title(raw, episodic);
        if cand.base.is_empty() {
            continue;
        }
        if cand_year.is_none() {
            cand_year = cand.year;
        }
        // Season guards: known-vs-known conflict fails this name.
        if let (Some(q), Some(c)) = (query.season, cand.season) {
            if q != c {
                continue;
            }
        }
        if let (Some(req), Some(c)) = (requested_season, cand.season) {
            if req > 0 && req as u32 != c {
                continue;
            }
        }
        if query.final_season && cand.season == Some(1) {
            continue;
        }
        let score = base_similarity(&query.base, &cand.base, episodic);
        if score > best_title_score {
            best_title_score = score;
        }
    }
    if best_title_score <= 0.0 {
        return 0.0;
    }
    let want_year = year.or(query.year);
    let year_adjust = match (want_year, cand_year) {
        (Some(want), Some(got)) => {
            let diff = (want - got).abs();
            if diff == 0 {
                0.0
            } else if diff == 1 {
                -0.07
            } else {
                return 0.0;
            }
        }
        _ => -0.03,
    };
    (best_title_score + year_adjust).clamp(0.0, 1.0)
}

/// Base-name similarity with containment + trigram (Phase 2 scoring
/// lives here too so tiers stay in one place). Containment only when
/// extra tokens are harmless — never sequel markers for movies.
fn base_similarity(a: &str, b: &str, episodic: bool) -> f32 {
    if a == b {
        return 1.0;
    }
    let a_toks: Vec<&str> = a.split(' ').filter(|t| !t.is_empty()).collect();
    let b_toks: Vec<&str> = b.split(' ').filter(|t| !t.is_empty()).collect();
    let (small, big) = if a_toks.len() <= b_toks.len() {
        (&a_toks, &b_toks)
    } else {
        (&b_toks, &a_toks)
    };
    if !small.is_empty() && small.iter().all(|t| big.contains(t)) {
        let extra: Vec<&&str> = big.iter().filter(|t| !small.contains(t)).collect();
        let sequel_marker = extra.iter().any(|t| {
            matches!(
                **t,
                "part" | "chapter" | "volume" | "vol" | "two" | "three"
                    | "four" | "five" | "ii" | "iii" | "iv" | "2" | "3" | "4"
            )
        });
        let harmless_extra = extra.iter().all(|t| {
            t.len() == 1
                || matches!(
                    **t,
                    "tv" | "anime" | "series" | "the" | "of" | "and" | "complete"
                )
        });
        if harmless_extra && (episodic || !sequel_marker) {
            // Same show, extra descriptive words: ask band, never
            // auto — auto needs exact base / alias / ID.
            return 0.89;
        }
        return 0.0;
    }
    let overlap = token_overlap(a, b);
    if overlap >= 0.85 {
        return overlap.min(0.89);
    }
    let tri = trigram_dice(a, b);
    if tri >= 0.85 {
        return tri.min(0.89);
    }
    let edit = edit_similarity(a, b);
    if edit >= 0.9 {
        return edit.min(0.89);
    }
    0.0
}

fn trigram_dice(a: &str, b: &str) -> f32 {
    fn grams(s: &str) -> std::collections::HashSet<String> {
        let padded = format!("  {s} ");
        let chars: Vec<char> = padded.chars().collect();
        let mut out = std::collections::HashSet::new();
        if chars.len() >= 3 {
            for w in chars.windows(3) {
                out.insert(w.iter().collect::<String>());
            }
        }
        out
    }
    let ga = grams(a);
    let gb = grams(b);
    if ga.is_empty() || gb.is_empty() {
        return 0.0;
    }
    let inter = ga.intersection(&gb).count() as f32;
    2.0 * inter / (ga.len() + gb.len()) as f32
}

/// Alias-set intersection: any parsed base of A equals any of B.
/// Native-script aliases match exactly only (no cross-script fuzzy).
pub fn alias_sets_intersect(a: &[String], b: &[String], episodic: bool) -> bool {
    let a_bases: Vec<String> = a
        .iter()
        .map(|t| parse_title(t, episodic).base)
        .filter(|t| !t.is_empty())
        .collect();
    b.iter().any(|t| {
        let base = parse_title(t, episodic).base;
        !base.is_empty() && a_bases.contains(&base)
    })
}

/// Absolute <-> (season, episode) mapping from season episode counts.
/// Black Clover: one 170-ep AniList entry, multi-season packs.
pub fn absolute_episode(season_counts: &[usize], season: usize, episode: usize) -> Option<usize> {
    if season == 0 || episode == 0 {
        return None;
    }
    let mut offset = 0usize;
    for (idx, count) in season_counts.iter().enumerate() {
        if idx + 1 == season {
            if episode <= *count {
                return Some(offset + episode);
            }
            return None;
        }
        offset += count;
    }
    None
}

pub fn season_episode_from_absolute(
    season_counts: &[usize],
    absolute: usize,
) -> Option<(usize, usize)> {
    if absolute == 0 {
        return None;
    }
    let mut offset = 0usize;
    for (idx, count) in season_counts.iter().enumerate() {
        if absolute <= offset + count {
            return Some((idx + 1, absolute - offset));
        }
        offset += count;
    }
    None
}

/// Config key for a per-title provider pin: normalised title + year + type.
/// Provider IDs are meaningless across providers, so the pin is keyed on the
/// title itself.
pub fn pin_key(title: &str, year: Option<i32>, media_type: MediaType) -> String {
    let type_str = match media_type {
        MediaType::Movie => "movie",
        MediaType::Series => "series",
        MediaType::Anime => "anime",
    };
    let parsed = parse_title(title, media_type.is_episodic());
    format!(
        "{}|{}|{type_str}|s{}|p{}",
        parsed.base,
        year.or(parsed.year)
            .map(|y| y.to_string())
            .unwrap_or_default(),
        parsed.season.map(|n| n.to_string()).unwrap_or_default(),
        parsed.part.map(|n| n.to_string()).unwrap_or_default()
    )
}

/// Match-cache key: normalised title + year + type.
pub fn match_cache_key(title: &str, year: Option<i32>, media_type: MediaType) -> String {
    pin_key(title, year, media_type)
}

/// Negative-cache key: match key + provider.
pub fn negative_cache_key(
    title: &str,
    year: Option<i32>,
    media_type: MediaType,
    provider: crate::providers::models::ProviderKind,
) -> String {
    format!("{}|{}", match_cache_key(title, year, media_type), provider.cache_key())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::models::{ProviderKind, ProviderMediaId};

    fn candidate(title: &str, year: Option<&str>, media_type: MediaType) -> CatalogItem {
        CatalogItem {
            id: ProviderMediaId {
                provider: ProviderKind::Dramachi,
                value: "1".to_string(),
            },
            title: title.to_string(),
            media_type,
            year: year.map(|y| y.to_string()),
            poster_url: None,
            season_count: None,
        alt_titles: Vec::new(),
        ids: Default::default(),
        }
    }

    #[test]
    fn normalize_strips_year_articles_and_punctuation() {
        assert_eq!(normalize_title("The Tenet (2020)"), "tenet");
        assert_eq!(normalize_title("Tenet 2020"), "tenet");
        assert_eq!(normalize_title("A Beautiful Mind"), "beautiful mind");
        assert_eq!(normalize_title("Dune: Part Two (2024)"), "dune part two");
        assert_eq!(normalize_title("  Solo   Leveling  "), "solo leveling");
    }

    #[test]
    fn normalize_drops_hindi_dub_suffixes() {
        assert_eq!(normalize_title("Tenet - Hindi Dubbed"), "tenet");
        assert_eq!(normalize_title("Tenet Hindi Dub"), "tenet");
        assert_eq!(normalize_title("Dune (2021) Hindi Dubbed"), "dune");
        assert_eq!(normalize_title("Overgeared Dual Audio"), "overgeared");
    }

    #[test]
    fn normalize_strips_cam_and_language_tags() {
        // The King report: tags must not poison query or score.
        assert_eq!(normalize_title("KING [HINDI][CAM]"), "king");
        assert_eq!(normalize_title("King Hindi CAM"), "king");
        assert_eq!(normalize_title("Dune [2021] [1080p] WEB-DL"), "dune");
        assert_eq!(normalize_title("Movie Name HDCAM"), "movie name");
        assert_eq!(normalize_title("Show Name Hindi Dubbed 720p"), "show name");
        // A title that IS the tag word survives.
        assert_eq!(normalize_title("Cam"), "cam");
        assert_eq!(normalize_title("Hindi Medium"), "hindi medium");
    }

    #[test]
    fn king_cam_title_matches_plain_king() {
        let cand = candidate("King", Some("2026"), MediaType::Movie);
        assert_eq!(
            score_candidate("KING [HINDI][CAM]", Some(2026), MediaType::Movie, &cand),
            1.0
        );
    }

    #[test]
    fn normalize_extracts_season_as_field() {
        assert_eq!(normalize_title("Solo Leveling Season 1"), "solo leveling");
        assert_eq!(normalize_title("Solo Leveling S01"), "solo leveling");
        // Base collapses, season field does not — compared separately.
        assert_eq!(normalize_title("Solo Leveling Season 2"), "solo leveling");
        assert_eq!(parse_title("Solo Leveling Season 2", true).season, Some(2));
        assert_eq!(parse_title("Solo Leveling S02", true).season, Some(2));
        assert_eq!(parse_title("Black Clover 2nd Season", true).season, Some(2));
        assert_eq!(parse_title("Black Clover Season II", true).season, Some(2));
        assert!(parse_title("Show The Final Season", true).final_season);
        assert_eq!(parse_title("Show Part 2", true).part, Some(2));
        // Movie part stays in base.
        assert_eq!(parse_title("Dune Part Two", false).base, "dune part two");
    }

    #[test]
    fn parse_strips_prefix_and_edition_tags() {
        assert_eq!(normalize_title("[Hindi] King"), "king");
        assert_eq!(normalize_title("CAM King 2026"), "king");
        assert_eq!(normalize_title("(2026) King"), "king");
        assert_eq!(normalize_title("King Director's Cut"), "king");
        assert_eq!(normalize_title("King Extended Edition IMAX"), "king");
        assert_eq!(normalize_title("Hindi Medium"), "hindi medium");
        assert_eq!(normalize_title("Cam"), "cam");
    }

    #[test]
    fn black_clover_season_packs_match_base_but_not_wrong_season() {
        let s2 = candidate("Black Clover Season 2", Some("2017"), MediaType::Anime);
        // Identity match: season pack no longer disappears.
        assert_eq!(
            score_candidate("Black Clover", Some(2017), MediaType::Anime, &s2),
            1.0
        );
        // Requested-season guard: S2 pack never serves S1.
        assert_eq!(
            score_candidate_for_season(
                "Black Clover",
                Some(2017),
                MediaType::Anime,
                &s2,
                Some(1)
            ),
            0.0
        );
        assert_eq!(
            score_candidate_for_season(
                "Black Clover",
                Some(2017),
                MediaType::Anime,
                &s2,
                Some(2)
            ),
            1.0
        );
    }

    #[test]
    fn normalize_strips_diacritics() {
        assert_eq!(normalize_title("Amélie"), "amelie");
        assert_eq!(normalize_title("Café Society"), "cafe society");
        assert_eq!(normalize_title("Léon: The Professional"), "leon the professional");
    }

    #[test]
    fn dune_remake_trap_year_gate() {
        // Dune (2021) must not match Dune (1984) or Dune: Part Two (2024).
        let old = candidate("Dune 1984", Some("1984"), MediaType::Movie);
        assert_eq!(score_candidate("Dune", Some(2021), MediaType::Movie, &old), 0.0);
        let part_two = candidate("Dune Part Two 2024", Some("2024"), MediaType::Movie);
        assert_eq!(
            score_candidate("Dune", Some(2021), MediaType::Movie, &part_two),
            0.0
        );
        // And the right one scores a perfect auto-match.
        let right = candidate("Dune 2021", Some("2021"), MediaType::Movie);
        assert_eq!(
            score_candidate("Dune", Some(2021), MediaType::Movie, &right),
            1.0
        );
        // Part Two against a Part Two query is exact too.
        assert_eq!(
            score_candidate("Dune: Part Two", Some(2024), MediaType::Movie, &part_two),
            1.0
        );
    }

    #[test]
    fn dune_year_off_by_one_accepted() {
        // Providers disagree by a year on release vs air dates.
        let cand = candidate("Dune 2021", Some("2020"), MediaType::Movie);
        let score = score_candidate("Dune", Some(2021), MediaType::Movie, &cand);
        assert!(score >= AUTO_SWITCH_THRESHOLD, "score was {score}");
    }

    #[test]
    fn type_mismatch_fails_even_on_exact_title() {
        // Same-name movie vs series is the classic false positive.
        let series = candidate("Dune", Some("2021"), MediaType::Series);
        assert_eq!(score_candidate("Dune", Some(2021), MediaType::Movie, &series), 0.0);
        let movie = candidate("Dune", Some("2021"), MediaType::Movie);
        assert_eq!(
            score_candidate("Dune", Some(2021), MediaType::Series, &movie),
            0.0
        );
    }

    #[test]
    fn solo_leveling_season_two_is_not_season_one() {
        let s2 = candidate("Solo Leveling Season 2", Some("2024"), MediaType::Series);
        // Same show (identity), wrong season for an S1 request.
        assert_eq!(
            score_candidate_for_season("Solo Leveling", Some(2024), MediaType::Series, &s2, Some(1)),
            0.0
        );
        let s1 = candidate("Solo Leveling", Some("2024"), MediaType::Series);
        assert_eq!(
            score_candidate("Solo Leveling", Some(2024), MediaType::Series, &s1),
            1.0
        );
        // …but asking for season 2 finds season 2.
        assert_eq!(
            score_candidate("Solo Leveling Season 2", Some(2024), MediaType::Series, &s2),
            1.0
        );
    }

    #[test]
    fn missing_year_is_neutral_not_failure() {
        let no_year = candidate("Tenet", None, MediaType::Movie);
        let score = score_candidate("Tenet", Some(2020), MediaType::Movie, &no_year);
        assert!(score >= AUTO_SWITCH_THRESHOLD, "score was {score}");
        let no_year_query = candidate("Tenet 2020", Some("2020"), MediaType::Movie);
        let score = score_candidate("Tenet", None, MediaType::Movie, &no_year_query);
        assert!(score >= AUTO_SWITCH_THRESHOLD, "score was {score}");
    }

    #[test]
    fn hindi_dub_suffix_matches_plain_title() {
        let dub = candidate("Tenet Hindi Dubbed", Some("2020"), MediaType::Movie);
        assert_eq!(
            score_candidate("Tenet", Some(2020), MediaType::Movie, &dub),
            1.0
        );
    }

    #[test]
    fn live_probe_titles_score_as_expected() {
        // Shapes taken from the live Dramachi / 4KHDHub probes (2026-12-10):
        // Dramachi returns "Tenet 2020", "Solo Leveling", "Dune 2021",
        // "Dune Part Two 2024"; 4KHDHub lists "Dune: Part Two".
        assert_eq!(
            score_candidate(
                "Tenet",
                Some(2020),
                MediaType::Movie,
                &candidate("Tenet 2020", Some("2020"), MediaType::Movie)
            ),
            1.0
        );
        assert_eq!(
            score_candidate(
                "Solo Leveling",
                Some(2024),
                MediaType::Series,
                &candidate("Solo Leveling", Some("2024"), MediaType::Series)
            ),
            1.0
        );
        // "The Dunes 2021" must not steal a "Dune" (2021) match.
        assert_eq!(
            score_candidate(
                "Dune",
                Some(2021),
                MediaType::Movie,
                &candidate("The Dunes 2021", Some("2021"), MediaType::Movie)
            ),
            0.0
        );
        // "Children of Dune" (2003, series) fails on both type and year.
        assert_eq!(
            score_candidate(
                "Dune",
                Some(2021),
                MediaType::Movie,
                &candidate("Children of Dune 2003", Some("2003"), MediaType::Series)
            ),
            0.0
        );
    }

    #[test]
    fn fuzzy_title_lands_in_ask_band_not_auto() {
        // One token different out of seven: token overlap 6/7 ≈ 0.857 —
        // close enough to ask about, never to auto-play.
        let cand = candidate(
            "Harry Potter and the Sorcerer's Stone",
            Some("2001"),
            MediaType::Movie,
        );
        let score = score_candidate(
            "Harry Potter and the Sorcerer Stone",
            Some(2001),
            MediaType::Movie,
            &cand,
        );
        assert!(score >= ASK_THRESHOLD, "score was {score}");
        assert!(score < AUTO_SWITCH_THRESHOLD, "score was {score}");
        // And a clearly different title fails outright.
        let other = candidate("Tenet Reloaded", Some("2020"), MediaType::Movie);
        assert_eq!(
            score_candidate("Tenet", Some(2020), MediaType::Movie, &other),
            0.0
        );
    }

    #[test]
    fn alias_intersection_native_romaji_english() {
        let a = vec![
            "Demon Slayer".to_string(),
            "Kimetsu no Yaiba".to_string(),
            "鬼滅の刃".to_string(),
        ];
        let b = vec!["Kimetsu no Yaiba Season 2".to_string()];
        assert!(alias_sets_intersect(&a, &b, true));
        let c = vec!["귀멸의 칼날".to_string()];
        assert!(!alias_sets_intersect(&a, &c, true));
        // Candidate listed under romaji matches English query via alt.
        let mut cand = candidate("Kimetsu no Yaiba", Some("2019"), MediaType::Anime);
        cand.alt_titles = vec!["Demon Slayer".to_string(), "鬼滅の刃".to_string()];
        assert_eq!(
            score_candidate("Demon Slayer", Some(2019), MediaType::Anime, &cand),
            1.0
        );
    }

    #[test]
    fn episode_mapping_absolute_season() {
        // Black-Clover-like counts.
        let counts = vec![51usize, 51, 52, 16];
        assert_eq!(absolute_episode(&counts, 2, 5), Some(56));
        assert_eq!(season_episode_from_absolute(&counts, 56), Some((2, 5)));
        assert_eq!(absolute_episode(&counts, 1, 52), None);
        assert_eq!(season_episode_from_absolute(&counts, 171), None);
    }

    #[test]
    fn parse_year_finds_four_digit_years() {
        assert_eq!(parse_year(Some("2021")), Some(2021));
        assert_eq!(parse_year(Some("2021-03-04")), Some(2021));
        assert_eq!(parse_year(None), None);
        assert_eq!(parse_year(Some("unknown")), None);
    }

    #[test]
    fn pin_key_is_stable_across_provider_spellings() {
        let a = pin_key("Tenet - Hindi Dubbed", Some(2020), MediaType::Movie);
        let b = pin_key("Tenet (2020)", Some(2020), MediaType::Movie);
        assert_eq!(a, b);
        assert_ne!(
            a,
            pin_key("Tenet", Some(2020), MediaType::Series),
            "type is part of the key"
        );
    }
}
