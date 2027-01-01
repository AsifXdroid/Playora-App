//! Shared audio-language signal precision (content-yield phase 1).
//!
//! Rules (user, 2026-12-30): Hindi > English > Original, strict.
//! Only a *named* language is ever claimed — "Multi"/"Dual" name no
//! language and are never shown. A subtitle mention is not audio:
//! "ENG SUB" / "Hindi Sub" must be scrubbed before any audio match,
//! or a subtitled Original copy falsely beats a real Hindi/English
//! one. Flag emoji are an addon-stream convention only (Torrentio
//! style names); callers outside addons pass `flags = false`, where
//! a flag is likelier country/origin decoration.

/// (tokens, label) in priority order: Hindi first, English second,
/// then every other named language (Original tier in the UI).
const LANGUAGES: &[(&[&str], &str)] = &[
    (&["HINDI", "HIN", "HINGLISH"], "Hindi"),
    (&["ENGLISH", "ENG"], "English"),
    (&["TAMIL", "TAM"], "Tamil"),
    (&["TELUGU", "TEL"], "Telugu"),
    (&["KANNADA", "KAN"], "Kannada"),
    (&["MALAYALAM", "MAL"], "Malayalam"),
    (&["BENGALI", "BANGLA"], "Bengali"),
    (&["MARATHI"], "Marathi"),
    (&["PUNJABI", "PUN"], "Punjabi"),
    (&["GUJARATI", "GUJ"], "Gujarati"),
    (&["URDU", "URD"], "Urdu"),
    (&["JAPANESE", "JAP", "JPN"], "Japanese"),
    (&["KOREAN", "KOR"], "Korean"),
    (&["CHINESE", "MANDARIN", "CANTONESE", "CHI"], "Chinese"),
    (&["SPANISH", "SPA", "ESP"], "Spanish"),
    (&["FRENCH", "FRE", "FRA"], "French"),
    (&["GERMAN", "GER", "DEU"], "German"),
    (&["ITALIAN", "ITA"], "Italian"),
    (&["PORTUGUESE", "POR"], "Portuguese"),
    (&["RUSSIAN", "RUS"], "Russian"),
    (&["ARABIC", "ARA"], "Arabic"),
    (&["TURKISH", "TUR"], "Turkish"),
    (&["THAI"], "Thai"),
    (&["INDONESIAN"], "Indonesian"),
    (&["VIETNAMESE", "VIE"], "Vietnamese"),
    (&["POLISH", "POL"], "Polish"),
    (&["DUTCH", "DUT", "NLD"], "Dutch"),
    (&["SWEDISH", "SWE"], "Swedish"),
    (&["DANISH", "DAN"], "Danish"),
    (&["NORWEGIAN", "NOR"], "Norwegian"),
    (&["FINNISH", "FIN"], "Finnish"),
    (&["GREEK", "GRE"], "Greek"),
    (&["HEBREW", "HEB"], "Hebrew"),
    (&["CZECH", "CZE"], "Czech"),
    (&["UKRAINIAN", "UKR"], "Ukrainian"),
    (&["PERSIAN", "PER"], "Persian"),
    (&["TAGALOG", "FILIPINO"], "Tagalog"),
    (&["MALAY"], "Malay"),
];

const SUB_WORDS: &[&str] = &[
    "SUB",
    "SUBS",
    "SUBTITLE",
    "SUBTITLES",
    "SUBBED",
    "SUBTITLED",
];

/// Language words that are part of a well-known title, not audio.
/// Generic title subtraction happens where the clean title is known
/// (WP page title, smartPick); these bigrams guard parsers that
/// only see a release filename.
const TITLE_PHRASES: &[(&str, &str)] = &[
    ("HINDI", "MEDIUM"),
    ("JOHNNY", "ENGLISH"),
    ("ENGLISH", "VINGLISH"),
];

fn is_language_token(token: &str) -> bool {
    token == "HI" || LANGUAGES.iter().any(|(tokens, _)| tokens.contains(&token))
}

struct Tok {
    start: usize,
    end: usize,
    upper: String,
}

fn tokenize(text: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if c.is_ascii_alphanumeric() {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start.take() {
            toks.push(Tok {
                start: s,
                end: i,
                upper: text[s..i].to_ascii_uppercase(),
            });
        }
    }
    if let Some(s) = start {
        toks.push(Tok {
            start: s,
            end: text.len(),
            upper: text[s..].to_ascii_uppercase(),
        });
    }
    toks
}

/// Which tokens survive subtitle scrubbing + title-phrase guard.
/// "ENG SUB" drops both; "Hindi Audio ENG SUB" keeps Hindi;
/// "English Sub Hindi Dub" keeps Hindi (the language after SUB is
/// only dropped in "Subtitles: English" / leading "[SUB] ENG"
/// shapes, where a colon/bracket marks it as the subtitle language).
fn surviving_tokens(text: &str) -> Vec<Tok> {
    let toks = tokenize(text);
    let mut drop = vec![false; toks.len()];
    for (i, tok) in toks.iter().enumerate() {
        let t = tok.upper.as_str();
        // Concatenated subtitle tags: ENGSUB, HINDISUB, SUBENG…
        if (t.ends_with("SUB") && is_language_token(&t[..t.len() - 3]))
            || (t.starts_with("SUB") && t.len() > 3 && is_language_token(&t[3..]))
        {
            drop[i] = true;
            continue;
        }
        if SUB_WORDS.contains(&t) {
            drop[i] = true;
            if i > 0 && is_language_token(&toks[i - 1].upper) {
                drop[i - 1] = true;
            }
            if i + 1 < toks.len() && is_language_token(&toks[i + 1].upper) {
                let between = &text[tok.end..toks[i + 1].start];
                let before = &text[..tok.start];
                if between.contains(':')
                    || between.contains('=')
                    || i == 0
                    || before.trim_end().ends_with(['[', '(', '{'])
                {
                    drop[i + 1] = true;
                }
            }
        }
    }
    // Title bigrams: the language word is the title, not audio —
    // unless it is explicitly a dub/audio tag ("Hindi Medium
    // Hindi Dub" keeps the second Hindi via its own occurrence).
    for (a, b) in TITLE_PHRASES {
        for i in 0..toks.len().saturating_sub(1) {
            if &toks[i].upper == a && &toks[i + 1].upper == b {
                // Language word is `a` for HINDI MEDIUM / ENGLISH
                // VINGLISH, `b` for JOHNNY ENGLISH.
                let lang_idx = if is_language_token(a) { i } else { i + 1 };
                drop[lang_idx] = true;
            }
        }
    }
    toks.into_iter()
        .enumerate()
        .filter(|(i, _)| !drop[*i])
        .map(|(_, t)| t)
        .collect()
}

/// Text with subtitle-language phrases blanked out, for parsers
/// that do their own token matching on the result.
pub fn scrub_subtitle_phrases(text: &str) -> String {
    let keep: std::collections::HashSet<usize> =
        surviving_tokens(text).iter().map(|t| t.start).collect();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for tok in tokenize(text) {
        out.push_str(&text[last..tok.start]);
        if keep.contains(&tok.start) {
            out.push_str(&text[tok.start..tok.end]);
        } else {
            out.push_str(&" ".repeat(tok.end - tok.start));
        }
        last = tok.end;
    }
    out.push_str(&text[last..]);
    out
}

/// Remove subtitle-flag segments before any language matching:
/// Torrentio-style descriptions carry "💬 🇮🇳 🇬🇧" or
/// "Subs: 🇮🇳 Hindi" lists naming SUBTITLE languages. A flag or
/// language word inside such a segment is not audio, and the
/// adjacent-word scrub alone missed the list shape (the flag
/// after 💬 has no SUB word next to it). A segment runs from
/// 💬 / a subs-label to the end of its line or `|`-segment.
fn strip_subtitle_segments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split('\n') {
        let mut kept = String::with_capacity(line.len());
        for segment in line.split('|') {
            let lower = segment.to_ascii_lowercase();
            let cut = [
                segment.find('💬'),
                // "Subs:" / "Subtitles:" / "Subtitle -" label.
                ["subs:", "subs -", "subtitles:", "subtitle:", "subtitles -"]
                    .iter()
                    .filter_map(|m| lower.find(m))
                    .min(),
            ]
            .into_iter()
            .flatten()
            .min();
            match cut {
                Some(at) => {
                    kept.push_str(&segment[..at]);
                    // Drop only the subtitle list itself (flags /
                    // language words); an audio tag after it
                    // ("Subtitles: English Hindi Dub") survives.
                    let rest = &segment[at..];
                    let rest = rest.trim_start_matches('💬').trim_start();
                    let rest = ["subs:", "subs -", "subtitles:", "subtitle:", "subtitles -"]
                        .iter()
                        .find_map(|m| {
                            rest.to_ascii_lowercase()
                                .starts_with(m)
                                .then(|| &rest[m.len()..])
                        })
                        .unwrap_or(rest);
                    kept.push_str(drop_subtitle_list(rest));
                }
                None => kept.push_str(segment),
            }
            kept.push('|');
        }
        out.push_str(kept.trim_end_matches('|'));
        out.push('\n');
    }
    out
}

/// Remainder after a subtitle marker with its leading flag /
/// language-word list removed. Stops at the first word that is
/// not a subtitle-language entry, and never eats a language word
/// that heads an audio tag ("Hindi Dub").
fn drop_subtitle_list(rest: &str) -> &str {
    let mut s = rest;
    loop {
        s = s.trim_start_matches([' ', ',', '/', '+', ':', '-', '💬']);
        // Flag emoji: pairs of regional indicators.
        let mut chars = s.char_indices();
        if let Some((_, c)) = chars.next()
            && ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
        {
            let end = chars
                .take_while(|(_, c)| ('\u{1F1E6}'..='\u{1F1FF}').contains(c))
                .last()
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(c.len_utf8());
            s = &s[end..];
            continue;
        }
        let word_end = s
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(s.len());
        if word_end == 0 {
            return s;
        }
        let word = s[..word_end].to_ascii_uppercase();
        if !is_language_token(&word) {
            return s;
        }
        // "Hindi Dub/Audio" is an audio tag, not a subs entry.
        let after = s[word_end..].trim_start_matches([' ', '-', ':']);
        let next_end = after
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(after.len());
        if matches!(
            after[..next_end].to_ascii_uppercase().as_str(),
            "DUB" | "DUBBED" | "AUDIO"
        ) {
            return s;
        }
        s = &s[word_end..];
    }
}

fn flag_language(text: &str, flag: &str) -> bool {
    // A flag directly tied to a subtitle mention ("🇮🇳 SUB",
    // "SUB 🇮🇳") names subtitle language, not audio.
    text.match_indices(flag).any(|(at, _)| {
        let after = text[at + flag.len()..].trim_start();
        let after_tok: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .to_ascii_uppercase();
        if SUB_WORDS.contains(&after_tok.as_str()) {
            return false;
        }
        let before = text[..at].trim_end();
        let before_tok: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>()
            .to_ascii_uppercase();
        !SUB_WORDS.contains(&before_tok.as_str())
    })
}

/// Named audio languages in `text`, priority order (Hindi,
/// English, then others). `[HI]` counts as Hindi (bare "hi" is a
/// greeting/title word and does not); Hinglish counts as Hindi
/// and displays "Hindi"; JAP counts as Japanese. Flags only when
/// `flags` is set (addons only).
pub fn detect_named_languages(text: &str, flags: bool) -> Vec<&'static str> {
    // Subtitle-flag segments (💬/subs lists) never name audio.
    let stripped = strip_subtitle_segments(text);
    let text = stripped.as_str();
    let toks = surviving_tokens(text);
    let has = |needle: &str| toks.iter().any(|t| t.upper == needle);
    let upper = text.to_ascii_uppercase();
    let bracket_hi = upper.contains("[HI]") || upper.contains("(HI)") || upper.contains("{HI}");
    let mut found: Vec<&'static str> = Vec::new();
    for (tokens, label) in LANGUAGES {
        let mut hit = tokens.iter().any(|t| has(t));
        if *label == "Hindi" && bracket_hi && has("HI") {
            hit = true;
        }
        // "HI DUB" tag (Dramachi f_title/version_name shape).
        if *label == "Hindi"
            && toks.windows(2).any(|w| {
                w[0].upper == "HI" && matches!(w[1].upper.as_str(), "DUB" | "DUBBED" | "AUDIO")
            })
        {
            hit = true;
        }
        if flags {
            hit = hit
                || match *label {
                    "Hindi" => flag_language(text, "🇮🇳"),
                    "English" => flag_language(text, "🇬🇧") || flag_language(text, "🇺🇸"),
                    "Japanese" => flag_language(text, "🇯🇵"),
                    _ => false,
                };
        }
        if hit && !found.contains(label) {
            found.push(label);
        }
    }
    found
}

pub fn detect_language_label(text: &str, flags: bool, joiner: &str) -> Option<String> {
    let found = detect_named_languages(text, flags);
    (!found.is_empty()).then(|| found.join(joiner))
}

/// Detect after removing the clean title's token sequence once, so
/// "Hindi Medium (2017) Hindi Dub" yields Hindi from the tag, and
/// "Hindi Medium (2017) 1080p" yields nothing.
pub fn detect_language_excluding_title(text: &str, title: &str) -> Option<String> {
    let text_toks: Vec<String> = tokenize(text).into_iter().map(|t| t.upper).collect();
    let title_toks: Vec<String> = tokenize(title).into_iter().map(|t| t.upper).collect();
    if title_toks.is_empty() || title_toks.len() > text_toks.len() {
        return detect_language_label(text, false, ", ");
    }
    let mut toks = text_toks;
    if let Some(pos) = toks
        .windows(title_toks.len())
        .position(|w| w == title_toks.as_slice())
    {
        toks.drain(pos..pos + title_toks.len());
    }
    detect_language_label(&toks.join(" "), false, ", ")
}

/// Normalise a provider language *field* (lanName, version_name,
/// Audios:, …). Named languages win; "Original" is kept (it is
/// authoritative Original-tier evidence); vague multi/dual and
/// subtitle phrases become None — never shown, never claimed.
pub fn normalize_language_field(raw: &str) -> Option<String> {
    if let Some(label) = detect_language_label(raw, false, ", ") {
        return Some(label);
    }
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "original" | "orig") {
        return Some("Original".to_string());
    }
    let toks = tokenize(trimmed);
    if toks.is_empty()
        || toks.len() > 2
        || trimmed.len() > 30
        || toks.iter().any(|t| {
            SUB_WORDS.contains(&t.upper.as_str())
                || matches!(
                    t.upper.as_str(),
                    "MULTI" | "DUAL" | "AUDIO" | "DUB" | "DUBBED" | "UNKNOWN" | "NA" | "N"
                )
        })
        || !trimmed.chars().all(|c| c.is_alphabetic() || c == ' ')
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Language named by a title *tag* only: bracket groups, a
/// " - Hindi Dub" suffix, or a trailing/leading dub tag. Bare
/// title words ("Hindi Medium", "Johnny English") never count.
pub fn title_tag_language(raw_title: &str) -> Option<String> {
    // Bracket groups anywhere: "[Hindi] Movie", "Movie [Hindi Dub]".
    let bytes = raw_title.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'[' | b'(' | b'{') {
            let close = match bytes[i] {
                b'[' => b']',
                b'(' => b')',
                _ => b'}',
            };
            if let Some(end) = raw_title[i + 1..].find(close as char) {
                let inner = &raw_title[i + 1..i + 1 + end];
                if let Some(label) = detect_language_label(inner, false, ", ") {
                    return Some(label);
                }
                i += end + 2;
                continue;
            }
        }
        i += 1;
    }
    // "Movie - Hindi Dub" / "Movie | Hindi".
    for sep in [" - ", " | ", " – "] {
        if let Some(pos) = raw_title.rfind(sep) {
            if let Some(label) = detect_language_label(&raw_title[pos + sep.len()..], false, ", ") {
                return Some(label);
            }
        }
    }
    // Trailing dub tag: "Movie Hindi Dub", "Movie Hindi Dubbed",
    // or a trailing language word after a real title ("Movie
    // Hindi" — MovieBox dub listings). Title phrases are already
    // guarded inside detect (Johnny English / Hindi Medium).
    let toks = tokenize(raw_title);
    if toks.len() >= 2 {
        let last = &toks[toks.len() - 1].upper;
        if matches!(last.as_str(), "DUB" | "DUBBED" | "AUDIO") {
            let prev = &toks[toks.len() - 2].upper;
            if let Some(label) = detect_language_label(prev, false, ", ") {
                return Some(label);
            }
        } else if toks.len() >= 3 {
            if let Some(label) = detect_language_label(last, false, ", ") {
                // …but only when the rest is not itself the title
                // phrase (detect already drops those) and the
                // trailing word is a full language name, not a
                // code that could be initials.
                if last.len() >= 4 {
                    return Some(label);
                }
            }
        }
    }
    None
}

fn language_rank(label: Option<&str>) -> usize {
    match label {
        Some(l) => {
            let found = detect_named_languages(l, false);
            if found.contains(&"Hindi") {
                0
            } else if found.contains(&"English") {
                1
            } else if !found.is_empty() {
                2
            } else if l.eq_ignore_ascii_case("original") {
                3
            } else {
                4
            }
        }
        None => 4,
    }
}

pub fn is_hindi_label(label: Option<&str>) -> bool {
    language_rank(label) == 0
}

/// Tie-break rank for a language label: Hindi 0, English 1, other
/// named 2, Original 3, none/vague 4 (Hindi > English > Original).
pub fn label_rank(label: Option<&str>) -> usize {
    language_rank(label)
}

/// Dedupe merge: a duplicate copy's better language label must
/// survive — above all Hindi must not be lost to an earlier
/// unlabelled/Original copy of the same URL.
pub fn merge_language_label(existing: &mut Option<String>, incoming: Option<String>) {
    if language_rank(incoming.as_deref()) < language_rank(existing.as_deref()) {
        *existing = incoming;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_mentions_are_not_audio() {
        assert_eq!(
            detect_language_label("Show S01E01 ENG SUB 1080p", false, ", "),
            None
        );
        assert_eq!(
            detect_language_label("Show Hindi Sub 1080p", false, ", "),
            None
        );
        assert_eq!(
            detect_language_label("Show English Subtitles 1080p", false, ", "),
            None
        );
        assert_eq!(
            detect_language_label("Show EngSub 1080p", false, ", "),
            None
        );
        assert_eq!(
            detect_language_label("Show Hindi Audio ENG SUB 1080p", false, ", ").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            detect_language_label("Show English Sub Hindi Dub 1080p", false, ", ").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            detect_language_label("Show Subtitles: English Hindi Dub", false, ", ").as_deref(),
            Some("Hindi")
        );
        assert!(!scrub_subtitle_phrases("ENG SUB Hindi").contains("ENG"));
    }

    #[test]
    fn subtitle_flag_segments_are_not_audio() {
        // 💬 segment: flags after it name subtitle languages.
        assert_eq!(
            detect_language_label("Show S01E01 1080p\n💬 🇮🇳 🇬🇧", true, ", "),
            None
        );
        assert_eq!(
            detect_language_label("Show S01E01 🇯🇵 1080p | 💬 🇮🇳", true, ", ").as_deref(),
            Some("Japanese")
        );
        assert_eq!(
            detect_language_label("Show Subs: 🇮🇳 Hindi", true, ", "),
            None
        );
        assert_eq!(
            detect_language_label("Show Hindi Dub\nSubtitles: English", true, ", ").as_deref(),
            Some("Hindi")
        );
        // Real audio flag before the segment survives.
        assert_eq!(
            detect_language_label("Show 🇮🇳 1080p 💬 🇬🇧", true, ", ").as_deref(),
            Some("Hindi")
        );
    }

    #[test]
    fn hi_hinglish_jap_and_flags() {
        assert_eq!(
            detect_language_label("Show [HI] 1080p", false, ", ").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            detect_language_label("Show Hinglish 1080p", false, ", ").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            detect_language_label("Show S01E01 hi DUB", false, ", ").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            detect_language_label("Show JAP 1080p", false, ", ").as_deref(),
            Some("Japanese")
        );
        // Bare "hi" is not Hindi.
        assert_eq!(detect_language_label("Hi School S01E01", false, ", "), None);
        // Flags: addons only.
        assert_eq!(
            detect_language_label("Show 🇮🇳 1080p", true, ", ").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            detect_language_label("Show 🇬🇧 1080p", true, ", ").as_deref(),
            Some("English")
        );
        assert_eq!(
            detect_language_label("Show 🇺🇸 1080p", true, ", ").as_deref(),
            Some("English")
        );
        assert_eq!(
            detect_language_label("Show 🇯🇵 1080p", true, ", ").as_deref(),
            Some("Japanese")
        );
        assert_eq!(detect_language_label("Show 🇮🇳 1080p", false, ", "), None);
        assert_eq!(detect_language_label("Show 🇮🇳 SUB 1080p", true, ", "), None);
    }

    #[test]
    fn title_words_are_not_audio() {
        assert_eq!(
            detect_language_label("Hindi Medium 2017 1080p", false, ", "),
            None
        );
        assert_eq!(
            detect_language_label("Johnny English 2003 1080p", false, ", "),
            None
        );
        assert_eq!(
            detect_language_label("English Vinglish 2012", false, ", "),
            None
        );
        assert_eq!(
            detect_language_excluding_title("Hindi Medium (2017) Hindi Dub 1080p", "Hindi Medium")
                .as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            detect_language_excluding_title("Johnny English (2003) 1080p", "Johnny English"),
            None
        );
        assert_eq!(title_tag_language("Hindi Medium"), None);
        assert_eq!(title_tag_language("Johnny English"), None);
        assert_eq!(
            title_tag_language("Movie - Hindi Dub").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            title_tag_language("[Hindi] Movie").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            title_tag_language("Movie Hindi Dub").as_deref(),
            Some("Hindi")
        );
    }

    #[test]
    fn normalize_field_and_merge() {
        assert_eq!(
            normalize_language_field("Hindi Dub").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            normalize_language_field("Original").as_deref(),
            Some("Original")
        );
        assert_eq!(normalize_language_field("Dual Audio"), None);
        assert_eq!(normalize_language_field("ENG SUB"), None);
        assert_eq!(
            normalize_language_field("Hinglish").as_deref(),
            Some("Hindi")
        );
        let mut existing = None;
        merge_language_label(&mut existing, Some("Hindi".into()));
        assert_eq!(existing.as_deref(), Some("Hindi"));
        let mut existing = Some("Original".to_string());
        merge_language_label(&mut existing, Some("Hindi".into()));
        assert_eq!(existing.as_deref(), Some("Hindi"));
        let mut existing = Some("Hindi".to_string());
        merge_language_label(&mut existing, Some("English".into()));
        assert_eq!(existing.as_deref(), Some("Hindi"));
    }
}
