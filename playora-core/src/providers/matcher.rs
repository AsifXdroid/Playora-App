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

/// Combining accent marks that only decorate a Latin/Greek base
/// letter (decomposed "café" = e + U+0301). Dropped so decomposed
/// and precomposed spellings normalise alike. Indic vowel signs /
/// virama live in their script blocks, not here, and are kept.
fn is_droppable_combining_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF
        | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F)
}

/// Characters that separate title tokens: whitespace, punctuation
/// and symbols. Everything else — letters, digits, combining
/// marks (Devanagari virama U+094D is not `is_alphanumeric`, and
/// splitting on it fragmented "दिल्ली" into "दिल" + "ली"), ZWJ/ZWNJ
/// conjunct joiners — stays inside the token. Native-script names
/// still match exactly only; this just stops shredding them.
fn is_title_separator(c: char) -> bool {
    if c.is_whitespace() || c.is_control() {
        return true;
    }
    if c.is_ascii() {
        return !c.is_ascii_alphanumeric();
    }
    // ZWJ / ZWNJ join Indic conjuncts; never separators.
    if matches!(c, '\u{200c}' | '\u{200d}') {
        return false;
    }
    matches!(c as u32,
        0x00A0..=0x00BF          // nbsp, ¡¢£¤¥¦§¨©ª«¬­®¯°±²³´µ¶·¸¹º»¼½¾¿
        | 0x0964..=0x0965        // Devanagari danda
        | 0x104A..=0x104B        // Myanmar punctuation
        | 0x17D4..=0x17D6        // Khmer punctuation
        | 0x2000..=0x206F        // general punctuation (ZWJ/ZWNJ handled above)
        | 0x2190..=0x2BFF        // arrows, math, dingbats (★ etc.)
        | 0x2E00..=0x2E7F        // supplemental punctuation
        | 0x3000..=0x303F        // CJK punctuation
        | 0xFE10..=0xFE1F | 0xFE30..=0xFE6F
        | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65
        | 0x1F000..=0x1FAFF) // emoji / pictographs
}

fn tokenize_title(raw: &str) -> Vec<String> {
    let mut folded = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_ascii() {
            if c.is_ascii_alphanumeric() {
                folded.push(c.to_ascii_lowercase());
            } else {
                folded.push(' ');
            }
        } else {
            match c {
                'æ' | 'Æ' => folded.push_str("ae"),
                'œ' | 'Œ' => folded.push_str("oe"),
                'ß' => folded.push_str("ss"),
                _ if is_droppable_combining_mark(c) => {}
                _ if is_title_separator(c) => folded.push(' '),
                _ => {
                    for lower in c.to_lowercase() {
                        if is_droppable_combining_mark(lower) {
                            continue;
                        }
                        if let Some(base) = strip_diacritic(lower) {
                            folded.push(base);
                        } else {
                            folded.push(lower);
                        }
                    }
                }
            }
        }
    }
    folded
        .split(|c: char| c == ' ')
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

/// Word numerals ("Part Two", "Season Three") and ordinal words
/// ("Second Season", "First Part"). Only consulted next to a
/// season/part/cour marker, so a title word like "Two" in
/// "Two and a Half Men" is never eaten on its own.
fn parse_word_number(token: &str) -> Option<u32> {
    Some(match token {
        "one" | "first" => 1,
        "two" | "second" => 2,
        "three" | "third" => 3,
        "four" | "fourth" => 4,
        "five" | "fifth" => 5,
        "six" | "sixth" => 6,
        "seven" | "seventh" => 7,
        "eight" | "eighth" => 8,
        "nine" | "ninth" => 9,
        "ten" | "tenth" => 10,
        "eleven" | "eleventh" => 11,
        "twelve" | "twelfth" => 12,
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
    parse_ordinal(token)
        .or_else(|| parse_roman(token))
        .or_else(|| parse_word_number(token))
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
            "cam"
                | "hdcam"
                | "hdts"
                | "telesync"
                | "telecine"
                | "hdrip"
                | "webrip"
                | "webdl"
                | "bluray"
                | "2160p"
                | "1080p"
                | "720p"
                | "480p"
                | "4k"
                | "uhd"
        ) {
            tokens.remove(0);
        } else {
            break;
        }
    }

    // Season-at-front forms: "Season 2 Black Clover", "S02 Black
    // Clover", "2nd Season Black Clover", "Final Season Show".
    // Only when a real base remains after the marker.
    if tokens.len() >= 3 {
        if tokens[0] == "season" {
            if tokens[1] == "final" {
                final_season = true;
                tokens.drain(..2);
            } else if let Some(n) = parse_small_number(&tokens[1].clone()) {
                if season.is_none() {
                    season = Some(n);
                }
                tokens.drain(..2);
            }
        } else if tokens[0] == "final" && tokens[1] == "season" {
            final_season = true;
            tokens.drain(..2);
        } else if tokens[1] == "season" {
            if let Some(n) =
                parse_ordinal(&tokens[0].clone()).or_else(|| parse_word_number(&tokens[0].clone()))
            {
                if season.is_none() {
                    season = Some(n);
                }
                tokens.drain(..2);
            }
        } else if let Some(n) = parse_s_token(&tokens[0].clone()) {
            if season.is_none() {
                season = Some(n);
            }
            tokens.remove(0);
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
                if let Some(n) = parse_ordinal(&prev).or_else(|| parse_word_number(&prev)) {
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
                if let Some(n) = parse_ordinal(&prev).or_else(|| parse_word_number(&prev)) {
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
            // "Show The Final Season" leaves a dangling article.
            if matches!(last.as_str(), "the" | "a" | "an") {
                tokens.pop();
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
        "cam"
            | "hdcam"
            | "hdrip"
            | "webrip"
            | "webdl"
            | "bluray"
            | "brrip"
            | "dvdrip"
            | "hdts"
            | "telesync"
            | "telecine"
            | "predvd"
            | "dvdscr"
            | "hdtv"
            | "hd"
            | "sd"
            | "4k"
            | "uhd"
            | "2160p"
            | "1440p"
            | "1080p"
            | "720p"
            | "576p"
            | "480p"
            | "360p"
            | "240p"
            | "hindi"
            | "english"
            | "tamil"
            | "telugu"
            | "kannada"
            | "malayalam"
            | "bengali"
            | "marathi"
            | "punjabi"
            | "gujarati"
            | "urdu"
            | "dubbed"
            | "dub"
            | "subbed"
            | "subs"
            | "sub"
            | "esub"
            | "esubs"
            | "audio"
            | "multi"
            | "dual"
            | "org"
            | "original"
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
    for i in 0..bytes.len().saturating_sub(3) {
        let w = &bytes[i..i + 4];
        if !w.iter().all(u8::is_ascii_digit) {
            continue;
        }
        if !matches!((w[0], w[1]), (b'1', b'9') | (b'2', b'0')) {
            continue;
        }
        let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        let right_ok = i + 4 == bytes.len() || !bytes[i + 4].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return std::str::from_utf8(w).ok()?.parse::<i32>().ok();
        }
    }
    None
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
    let mut matched_season_pack_for_req = false;
    let query_has_colon = title.contains(':');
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
            if req > 1 && req as u32 == c {
                matched_season_pack_for_req = true;
            }
        } else if let Some(req) = requested_season
            && req > 1
            && cand.season.is_none()
            && candidate.season_count == Some(req)
        {
            // WP search cleans "Season 4" out of hit.title and stores it in season_count.
            matched_season_pack_for_req = true;
        }
        if query.final_season && cand.season == Some(1) {
            continue;
        }
        // Part/cour is identity (Phase 4): Part 1 never serves
        // Part 2. A part-specific candidate for a base query (or
        // the reverse) is ask-band only — it may be the right
        // cour, but auto-playing it can start the wrong half.
        if let (Some(q), Some(c)) = (query.part, cand.part) {
            if q != c {
                continue;
            }
        }
        let mut cap = 1.0f32;
        if query.part != cand.part
            && (query.part.is_some_and(|n| n >= 2) || cand.part.is_some_and(|n| n >= 2))
        {
            cap = cap.min(AUTO_SWITCH_THRESHOLD - 0.01);
        }
        // "Final Season" is unresolved identity: without knowing
        // which season is final, a numbered/base candidate for a
        // final-season query (or a final-season candidate for a
        // numbered query) is ask-band, never auto. Both-final is
        // exact. S1 for a final query already failed above.
        if query.final_season != cand.final_season
            && (query.final_season || cand.final_season)
            && (query.season.is_some() || cand.season.is_some() || query.final_season)
        {
            cap = cap.min(AUTO_SWITCH_THRESHOLD - 0.01);
        }
        let mut score = base_similarity(&query.base, &cand.base, episodic).min(cap);
        // Localized movie subtitle match (e.g. "Stree 2: Sarkate Ka Aatank"
        // vs "Stree 2", same exact year): only when query has no ':',
        // prefix before ':' matches query.base identically, and subtitle has
        // no sequel/spinoff markers. Exact-year check below seals safety.
        if score == 0.0
            && !episodic
            && !query_has_colon
            && let Some((prefix, subtitle)) = raw.split_once(':')
            && parse_title(prefix, false).base == query.base
        {
            let sub_toks: Vec<String> = parse_title(subtitle, false)
                .base
                .split(' ')
                .map(str::to_string)
                .collect();
            let is_sequel = sub_toks.iter().any(|t| {
                matches!(
                    t.as_str(),
                    "part"
                        | "chapter"
                        | "volume"
                        | "vol"
                        | "two"
                        | "three"
                        | "four"
                        | "five"
                        | "ii"
                        | "iii"
                        | "iv"
                        | "2"
                        | "3"
                        | "4"
                        | "movie"
                        | "returns"
                        | "reloaded"
                        | "revolutions"
                        | "forever"
                        | "origins"
                        | "prophecy"
                        | "resurrections"
                        | "making"
                )
            });
            if !is_sequel && year.or(query.year).is_some() && year.or(query.year) == cand_year {
                score = 0.89f32.min(cap);
            }
        }
        if score > best_title_score {
            best_title_score = score;
        }
    }
    if best_title_score <= 0.0 {
        return 0.0;
    }
    let want_year = year.or(query.year);
    let (year_adjust, year_known) = match (want_year, cand_year) {
        (Some(want), Some(got)) => {
            let diff = (want - got).abs();
            if diff == 0 {
                (0.0, true)
            } else if diff == 1 {
                (-0.07, true)
            } else if episodic && matched_season_pack_for_req && got > want {
                // Later seasons air years after Season 1 premiere (e.g.
                // Stranger Things 2016 -> Season 4 2022, AoT 2013 -> S2 2017).
                (-0.02, true)
            } else {
                return 0.0;
            }
        }
        _ => (-0.03, false),
    };
    let score = (best_title_score + year_adjust).clamp(0.0, 1.0);
    if year_known {
        score
    } else {
        // Remake guard (Phase 1 safety): an exact title with a missing
        // year on either side cannot tell a remake from the original,
        // so it caps in the ask band — never auto-play / auto-learn.
        score.min(AUTO_SWITCH_THRESHOLD - 0.01)
    }
}

/// Strict identity check before trusting a hit's IDs or a learned /
/// cached subject: parsed-base alias intersection (exact, no fuzzy),
/// episodic type must agree, known years must be within one year, and
/// the candidate's primary title must not be a different (or more
/// specific) season/part than the query. `query_season` overrides the
/// season parsed from the query names (in-player Next knows the
/// season even when the title does not say it). Missing year is not
/// a conflict here — callers that auto-play must additionally apply
/// the remake guard (score cap / ambiguity check).
#[allow(clippy::too_many_arguments)]
pub fn verified_identity(
    query_names: &[String],
    query_year: Option<i32>,
    query_type: MediaType,
    query_season: Option<u32>,
    cand_title: &str,
    cand_alt_titles: &[String],
    cand_year: Option<i32>,
    cand_type: MediaType,
) -> bool {
    if cand_type.is_episodic() != query_type.is_episodic() {
        return false;
    }
    if let (Some(want), Some(got)) = (query_year, cand_year)
        && (want - got).abs() > 1
    {
        return false;
    }
    let episodic = query_type.is_episodic();
    let cand_primary = parse_title(cand_title, episodic);
    if cand_primary.base.is_empty() {
        return false;
    }
    let want_season = query_season.or_else(|| {
        query_names
            .first()
            .and_then(|t| parse_title(t, episodic).season)
    });
    // A season/part-specific candidate (S2, Part 2) never proves the
    // base show or a different season, even when one of its aliases
    // is the plain franchise name. A base-show candidate may serve
    // a later-season query (show-level IDs, absolute episodes).
    let season_ok = match (want_season, cand_primary.season) {
        (Some(want), Some(got)) => want == got,
        (None, Some(got)) => got <= 1,
        _ => true,
    };
    if !season_ok {
        return false;
    }
    let want_part = query_names
        .first()
        .and_then(|t| parse_title(t, episodic).part);
    let part_ok = match (want_part, cand_primary.part) {
        (Some(want), Some(got)) => want == got,
        (None, Some(got)) => got <= 1,
        _ => true,
    };
    if !part_ok {
        return false;
    }
    let cand_names: Vec<String> = std::iter::once(cand_title.to_string())
        .chain(cand_alt_titles.iter().cloned())
        .collect();
    alias_sets_intersect(query_names, &cand_names, episodic)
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
                "part"
                    | "chapter"
                    | "volume"
                    | "vol"
                    | "two"
                    | "three"
                    | "four"
                    | "five"
                    | "ii"
                    | "iii"
                    | "iv"
                    | "2"
                    | "3"
                    | "4"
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
    let a_parsed: Vec<ParsedTitle> = a
        .iter()
        .map(|t| parse_title(t, episodic))
        .filter(|t| !t.base.is_empty())
        .collect();
    b.iter().any(|t| {
        let cand = parse_title(t, episodic);
        !cand.base.is_empty()
            && a_parsed.iter().any(|q| {
                q.base == cand.base
                    // Known-vs-known part/season conflicts are
                    // different identity (Part 1 vs Part 2, S1 vs
                    // S2 names); base-vs-specific still intersects
                    // so season packs keep matching the show.
                    && !matches!((q.part, cand.part), (Some(x), Some(y)) if x != y)
                    && !matches!((q.season, cand.season), (Some(x), Some(y)) if x != y)
            })
    })
}

/// True when a name is written mostly in Latin script (providers
/// search those best); native-script names are still kept via the
/// diversity slot in `rank_alias_names`.
fn is_mostly_latin(name: &str) -> bool {
    let (mut latin, mut other) = (0usize, 0usize);
    for c in name.chars().filter(|c| c.is_alphabetic()) {
        if (c as u32) < 0x0250 {
            latin += 1;
        } else {
            other += 1;
        }
    }
    latin >= other
}

/// Rank alias names before any cap is applied (Phase 3 coverage:
/// was first-come-first-kept, so AniList synonyms crowded out
/// romaji/native and the cap dropped the useful names). The first
/// name (the title/query itself) always stays first. The rest are
/// scored: Latin script first, sane length (abbreviations and
/// sentence-long synonyms sink), source order as tiebreak — source
/// order is meaningful now that AniList/Kitsu put romaji/native
/// before synonyms. One native-script name is guaranteed a slot
/// when one exists, so donghua/Korean titles keep their home name.
pub fn rank_alias_names(names: &[String], cap: usize) -> Vec<String> {
    if cap == 0 {
        return Vec::new();
    }
    let mut seen: Vec<String> = Vec::new();
    let mut unique: Vec<&String> = Vec::new();
    for name in names {
        let key = name.trim().to_lowercase();
        if key.is_empty() || seen.contains(&key) {
            continue;
        }
        seen.push(key);
        unique.push(name);
    }
    if unique.len() <= 1 {
        return unique.into_iter().cloned().collect();
    }
    let score = |name: &str| -> i32 {
        let chars = name.chars().count() as i32;
        let mut s = 0;
        if is_mostly_latin(name) {
            s += 40;
        }
        // Ideal searchable length; penalise abbreviations ("BC")
        // and over-long synonym phrases.
        s -= match chars {
            0..=2 => 30,
            3 => 12,
            4..=40 => 0,
            41..=60 => 8,
            _ => 20 + (chars - 60) / 4,
        };
        let tokens = name.split_whitespace().count() as i32;
        if tokens > 6 {
            s -= (tokens - 6) * 3;
        }
        s
    };
    let mut rest: Vec<(usize, &String)> = unique[1..].iter().copied().enumerate().collect();
    rest.sort_by(|a, b| score(b.1).cmp(&score(a.1)).then_with(|| a.0.cmp(&b.0)));
    let mut picked: Vec<&String> = vec![unique[0]];
    for (_, name) in rest.iter().take(cap - 1) {
        picked.push(name);
    }
    // Diversity slot: swap the last pick for the best native-script
    // name when none made the cut.
    if cap >= 2
        && !picked[1..].iter().any(|n| !is_mostly_latin(n))
        && let Some((_, native)) = rest.iter().find(|(_, n)| !is_mostly_latin(n))
        && !picked.contains(native)
    {
        let last = picked.len() - 1;
        picked[last] = native;
    }
    picked.into_iter().cloned().collect()
}

/// Absolute <-> (season, episode) mapping from season episode
/// counts **keyed by season number** (Phase 4). Positional counts
/// broke on specials (season 0) and gaps: a missing season's
/// count silently shifted every later offset. Here season 0
/// never offsets regular numbering, and a gap in 1..season makes
/// the mapping unknown (`None`) instead of wrong.
/// Black Clover: one 170-ep AniList entry, multi-season packs.
pub fn absolute_episode_by_season(
    season_counts: &[(usize, usize)],
    season: usize,
    episode: usize,
) -> Option<usize> {
    if season == 0 || episode == 0 {
        return None;
    }
    let mut offset = 0usize;
    for prior in 1..season {
        let count = season_counts
            .iter()
            .find(|(n, _)| *n == prior)
            .map(|(_, c)| *c)?;
        if count == 0 {
            return None;
        }
        offset += count;
    }
    if let Some((_, count)) = season_counts.iter().find(|(n, _)| *n == season)
        && episode > *count
    {
        return None;
    }
    Some(offset + episode)
}

pub fn season_episode_from_absolute_by_season(
    season_counts: &[(usize, usize)],
    absolute: usize,
) -> Option<(usize, usize)> {
    if absolute == 0 {
        return None;
    }
    let mut seasons: Vec<(usize, usize)> = season_counts
        .iter()
        .copied()
        .filter(|(n, c)| *n >= 1 && *c > 0)
        .collect();
    seasons.sort_by_key(|(n, _)| *n);
    seasons.dedup_by_key(|(n, _)| *n);
    let mut offset = 0usize;
    for (idx, (number, count)) in seasons.iter().enumerate() {
        // Seasons must be contiguous from 1; a gap means the
        // absolute position of later seasons is unknown.
        if *number != idx + 1 {
            return None;
        }
        if absolute <= offset + count {
            return Some((*number, absolute - offset));
        }
        offset += count;
    }
    None
}

/// Positional-counts wrapper (counts[i] = season i+1).
pub fn absolute_episode(season_counts: &[usize], season: usize, episode: usize) -> Option<usize> {
    let by_season: Vec<(usize, usize)> = season_counts
        .iter()
        .enumerate()
        .map(|(i, c)| (i + 1, *c))
        .collect();
    absolute_episode_by_season(&by_season, season, episode)
}

pub fn season_episode_from_absolute(
    season_counts: &[usize],
    absolute: usize,
) -> Option<(usize, usize)> {
    let by_season: Vec<(usize, usize)> = season_counts
        .iter()
        .enumerate()
        .map(|(i, c)| (i + 1, *c))
        .collect();
    season_episode_from_absolute_by_season(&by_season, absolute)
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
    let mut key = format!(
        "{}|{}|{type_str}|s{}|p{}",
        parsed.base,
        year.or(parsed.year)
            .map(|y| y.to_string())
            .unwrap_or_default(),
        parsed.season.map(|n| n.to_string()).unwrap_or_default(),
        parsed.part.map(|n| n.to_string()).unwrap_or_default()
    );
    if parsed.final_season {
        key.push_str("|f1");
    }
    key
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
    season: usize,
    episode: usize,
) -> String {
    // Season/episode in the key (reaudit 2026-12-30): an S2 miss
    // must never suppress S1 (or any other episode) for 15 minutes.
    format!(
        "{}|{}|s{}e{}",
        match_cache_key(title, year, media_type),
        provider.cache_key(),
        season,
        episode
    )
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
    fn negative_key_is_per_episode() {
        let s1 = negative_cache_key("Show", Some(2024), MediaType::Series, ProviderKind::MovieBox, 1, 1);
        let s2 = negative_cache_key("Show", Some(2024), MediaType::Series, ProviderKind::MovieBox, 2, 1);
        let s1e2 = negative_cache_key("Show", Some(2024), MediaType::Series, ProviderKind::MovieBox, 1, 2);
        assert_ne!(s1, s2);
        assert_ne!(s1, s1e2);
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
            score_candidate_for_season("Black Clover", Some(2017), MediaType::Anime, &s2, Some(1)),
            0.0
        );
        assert_eq!(
            score_candidate_for_season("Black Clover", Some(2017), MediaType::Anime, &s2, Some(2)),
            1.0
        );
    }

    #[test]
    fn normalize_strips_diacritics() {
        assert_eq!(normalize_title("Amélie"), "amelie");
        assert_eq!(normalize_title("Café Society"), "cafe society");
        assert_eq!(
            normalize_title("Léon: The Professional"),
            "leon the professional"
        );
    }

    #[test]
    fn dune_remake_trap_year_gate() {
        // Dune (2021) must not match Dune (1984) or Dune: Part Two (2024).
        let old = candidate("Dune 1984", Some("1984"), MediaType::Movie);
        assert_eq!(
            score_candidate("Dune", Some(2021), MediaType::Movie, &old),
            0.0
        );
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
        assert_eq!(
            score_candidate("Dune", Some(2021), MediaType::Movie, &series),
            0.0
        );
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
            score_candidate_for_season(
                "Solo Leveling",
                Some(2024),
                MediaType::Series,
                &s2,
                Some(1)
            ),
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
    fn missing_year_caps_below_auto_remake_guard() {
        // Exact title, missing year on either side: ask band, never
        // auto — a same-name remake is indistinguishable without year.
        let no_year = candidate("Tenet", None, MediaType::Movie);
        let score = score_candidate("Tenet", Some(2020), MediaType::Movie, &no_year);
        assert!(score >= ASK_THRESHOLD, "score was {score}");
        assert!(score < AUTO_SWITCH_THRESHOLD, "score was {score}");
        let no_year_query = candidate("Dune", Some("1984"), MediaType::Movie);
        let score = score_candidate("Dune", None, MediaType::Movie, &no_year_query);
        assert!(score < AUTO_SWITCH_THRESHOLD, "score was {score}");
        // With the year known and matching, exact title still autos.
        let dated = candidate("Dune", Some("2021"), MediaType::Movie);
        assert_eq!(
            score_candidate("Dune", Some(2021), MediaType::Movie, &dated),
            1.0
        );
    }

    #[test]
    fn verified_identity_checks_alias_year_type_season() {
        let q = vec!["Demon Slayer".to_string()];
        // Romaji alias + matching year/type verifies.
        assert!(verified_identity(
            &q,
            Some(2019),
            MediaType::Anime,
            None,
            "Kimetsu no Yaiba",
            &["Demon Slayer".to_string()],
            Some(2019),
            MediaType::Anime,
        ));
        // Different title never verifies (first-hit trap).
        assert!(!verified_identity(
            &q,
            Some(2019),
            MediaType::Anime,
            None,
            "Jujutsu Kaisen",
            &[],
            Some(2020),
            MediaType::Anime,
        ));
        // Remake year conflict.
        assert!(!verified_identity(
            &vec!["Dune".to_string()],
            Some(2021),
            MediaType::Movie,
            None,
            "Dune",
            &[],
            Some(1984),
            MediaType::Movie,
        ));
        // Type conflict: movie hit for episodic query.
        assert!(!verified_identity(
            &q,
            Some(2019),
            MediaType::Anime,
            None,
            "Demon Slayer",
            &[],
            Some(2019),
            MediaType::Movie,
        ));
        // Season-specific candidate does not prove the base show,
        // even via a plain franchise alias; it does prove S2.
        assert!(!verified_identity(
            &vec!["Black Clover".to_string()],
            Some(2017),
            MediaType::Anime,
            None,
            "Black Clover Season 2",
            &["Black Clover".to_string()],
            Some(2018),
            MediaType::Anime,
        ));
        assert!(verified_identity(
            &vec!["Black Clover".to_string()],
            Some(2018),
            MediaType::Anime,
            Some(2),
            "Black Clover Season 2",
            &[],
            Some(2018),
            MediaType::Anime,
        ));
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
        assert_eq!(parse_year(Some("Jujutsu Kaisen 720p | 1080p WEB-DL")), None);
        assert_eq!(parse_year(Some("Movie 2160p 1440p 1920x1080")), None);
        assert_eq!(parse_year(Some("Movie 1080p (2020) WEB-DL")), Some(2020));
        assert_eq!(parse_year(None), None);
        assert_eq!(parse_year(Some("unknown")), None);
        assert_eq!(
            crate::providers::models::extract_4digit_year("JJK 720p | 1080p WEB-DL"),
            ""
        );
        assert_eq!(
            crate::providers::models::extract_4digit_year("Dune 2160p (2021)"),
            "2021"
        );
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
    #[test]
    fn tokenisation_keeps_combining_mark_scripts_whole() {
        // Virama (U+094D) is not alphanumeric; splitting on it used
        // to fragment Devanagari words.
        assert_eq!(normalize_title("दिल्ली"), "दिल्ली");
        assert_eq!(normalize_title("क्षत्रिय"), "क्षत्रिय");
        assert_eq!(normalize_title("मुंबई"), "मुंबई");
        assert_eq!(
            parse_title("दिल्ली Season 2", true).base,
            "दिल्ली",
            "season extraction still works after a native base"
        );
        // ZWJ conjuncts stay one token.
        assert_eq!(normalize_title("क्\u{200d}ष"), "क्\u{200d}ष");
        // Decomposed and precomposed Latin accents agree.
        assert_eq!(normalize_title("Cafe\u{301}"), normalize_title("Café"));
        assert_eq!(normalize_title("Café"), "cafe");
        // Symbols/punctuation still separate.
        assert_eq!(normalize_title("★ Black Clover ★"), "black clover");
        assert_eq!(normalize_title("鬼滅の刃"), "鬼滅の刃");
        // Native exact match still works through alias intersection.
        assert!(alias_sets_intersect(
            &["दिल्ली".to_string()],
            &["दिल्ली Season 1".to_string()],
            true
        ));
    }

    #[test]
    fn rank_alias_names_keeps_romaji_and_native_over_synonyms() {
        let names: Vec<String> = [
            "Demon Slayer",
            "DS",
            "A Very Long Synonym Phrase Nobody Searches For At All",
            "Kimetsu no Yaiba",
            "鬼滅の刃",
            "Blade of Demon Destruction",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let ranked = rank_alias_names(&names, 4);
        assert_eq!(ranked[0], "Demon Slayer", "title stays first");
        assert!(ranked.iter().any(|n| n == "Kimetsu no Yaiba"));
        assert!(
            ranked.iter().any(|n| n == "鬼滅の刃"),
            "native keeps a slot: {ranked:?}"
        );
        assert!(!ranked.iter().any(|n| n == "DS"));
    }
    #[test]
    fn part_cour_word_numerals_and_front_season() {
        assert_eq!(parse_title("Show Part Two", true).part, Some(2));
        assert_eq!(parse_title("Show Cour 2", true).part, Some(2));
        assert_eq!(parse_title("Show Second Part", true).part, Some(2));
        assert_eq!(parse_title("Show Season Three", true).season, Some(3));
        assert_eq!(parse_title("Show Third Season", true).season, Some(3));
        let front = parse_title("Season 2 Black Clover", true);
        assert_eq!((front.base.as_str(), front.season), ("black clover", Some(2)));
        let front = parse_title("S02 Black Clover", true);
        assert_eq!((front.base.as_str(), front.season), ("black clover", Some(2)));
        let front = parse_title("2nd Season Black Clover", true);
        assert_eq!((front.base.as_str(), front.season), ("black clover", Some(2)));
        assert!(parse_title("Final Season Attack Show", true).final_season);
        // Title words that look like numerals survive unmarked.
        assert_eq!(parse_title("Two and a Half Men", true).base, "two and a half men");
        // Movie part still stays in the base, word numeral included.
        assert_eq!(parse_title("Dune Part Two", false).base, "dune part two");
    }

    #[test]
    fn part_one_never_scores_as_part_two() {
        let p2 = candidate("Show Part 2", Some("2024"), MediaType::Anime);
        assert_eq!(score_candidate("Show Part 1", Some(2024), MediaType::Anime, &p2), 0.0);
        assert_eq!(score_candidate("Show Part Two", Some(2024), MediaType::Anime, &p2), 1.0);
        // Base query vs Part 2 candidate: ask band, never auto.
        let score = score_candidate("Show", Some(2024), MediaType::Anime, &p2);
        assert!((ASK_THRESHOLD..AUTO_SWITCH_THRESHOLD).contains(&score), "{score}");
        assert!(!alias_sets_intersect(
            &["Show Part 1".to_string()],
            &["Show Part 2".to_string()],
            true
        ));
        assert!(alias_sets_intersect(
            &["Show".to_string()],
            &["Show Part 2".to_string()],
            true
        ));
    }

    #[test]
    fn final_season_unresolved_is_ask_band_not_auto() {
        let s4 = candidate("Show Season 4", Some("2023"), MediaType::Anime);
        let score = score_candidate("Show The Final Season", Some(2023), MediaType::Anime, &s4);
        assert!((ASK_THRESHOLD..AUTO_SWITCH_THRESHOLD).contains(&score), "{score}");
        let fin = candidate("Show Final Season", Some("2023"), MediaType::Anime);
        assert_eq!(
            score_candidate("Show The Final Season", Some(2023), MediaType::Anime, &fin),
            1.0
        );
        // Base query still identity-matches a final-season listing.
        assert_eq!(score_candidate("Show", Some(2023), MediaType::Anime, &fin), 1.0);
        assert_ne!(
            pin_key("Show Final Season", Some(2023), MediaType::Anime),
            pin_key("Show", Some(2023), MediaType::Anime)
        );
    }

    #[test]
    fn absolute_mapping_by_season_number_specials_and_gaps() {
        // Specials (season 0) never offset regular numbering.
        let counts = vec![(0usize, 5usize), (1, 12), (2, 12)];
        assert_eq!(absolute_episode_by_season(&counts, 2, 3), Some(15));
        assert_eq!(season_episode_from_absolute_by_season(&counts, 15), Some((2, 3)));
        // Gap: S2 count unknown -> S3 mapping unknown, not shifted.
        let gapped = vec![(1usize, 12usize), (3, 12)];
        assert_eq!(absolute_episode_by_season(&gapped, 3, 1), None);
        assert_eq!(season_episode_from_absolute_by_season(&gapped, 13), None);
        assert_eq!(absolute_episode_by_season(&gapped, 1, 13), None);
    }
}
