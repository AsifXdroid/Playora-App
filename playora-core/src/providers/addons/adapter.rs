use super::models::{MetaDetail, MetaItem, StreamItem};
use crate::providers::models::{
    CatalogItem, Episode, MediaDetails, MediaType, PlaybackSource, ProviderKind, ProviderMediaId,
    Release, Season, SourceMirror,
};
use std::collections::BTreeMap;

type SeasonEpisodeMap = BTreeMap<usize, BTreeMap<usize, (Option<String>, Option<String>)>>;

pub fn meta_to_catalog_item(item: &MetaItem) -> CatalogItem {
    let is_series = item.r#type.eq_ignore_ascii_case("series")
        || item.r#type.eq_ignore_ascii_case("tv")
        || item.r#type.eq_ignore_ascii_case("anime");
    let year: Option<String> = item
        .release_info
        .as_deref()
        .or(item.year.as_deref())
        .or(item.released.as_deref())
        .map(crate::providers::models::extract_4digit_year)
        .filter(|y| !y.is_empty());

    let title = if !item.name.trim().is_empty() {
        item.name.clone()
    } else {
        item.title.clone().unwrap_or_else(|| "Unknown".to_string())
    };

    let poster_url = item.poster.clone().or_else(|| item.cover.clone());

    let type_prefix = if is_series { "series" } else { "movie" };
    let composite_id = format!("{type_prefix}:{}", item.id);

    CatalogItem {
        id: ProviderMediaId {
            provider: ProviderKind::Addons,
            value: composite_id,
        },
        title,
        media_type: if is_series {
            MediaType::Series
        } else {
            MediaType::Movie
        },
        year,
        poster_url,
        season_count: None,
        alt_titles: Vec::new(),
        ids: crate::crosswalk::CanonicalIds::from_subject_id(&item.id),
    }
}

pub fn meta_detail_to_media_details(detail: &MetaDetail) -> MediaDetails {
    let is_series = detail.r#type.eq_ignore_ascii_case("series")
        || detail.r#type.eq_ignore_ascii_case("tv")
        || detail.r#type.eq_ignore_ascii_case("anime")
        || !detail.videos.is_empty();

    let mut season_map: SeasonEpisodeMap = BTreeMap::new();
    for video in &detail.videos {
        let s = video.season.unwrap_or(1);
        let e = video.episode.or(video.number).unwrap_or(1);
        let ep_title = video.title.clone().or_else(|| video.name.clone());
        let ep_overview = video.overview.clone().or_else(|| video.description.clone());
        season_map
            .entry(s)
            .or_default()
            .entry(e)
            .or_insert((ep_title, ep_overview));
    }

    let seasons = season_map
        .into_iter()
        .map(|(season_num, eps)| Season {
            number: season_num,
            episodes: eps
                .into_iter()
                .map(|(ep_num, (ep_title, ep_overview))| Episode {
                    season: season_num,
                    number: ep_num,
                    title: ep_title,
                    overview: ep_overview,
                })
                .collect(),
        })
        .collect::<Vec<_>>();

    let year_raw = detail
        .release_info
        .as_deref()
        .or(detail.year.as_deref())
        .or(detail.released.as_deref())
        .unwrap_or_default();
    let year = crate::providers::models::extract_4digit_year(year_raw);
    let year = if !year.is_empty() {
        Some(year)
    } else if !year_raw.is_empty() {
        Some(year_raw.to_string())
    } else {
        None
    };

    let title = if !detail.name.trim().is_empty() {
        detail.name.clone()
    } else {
        detail
            .title
            .clone()
            .unwrap_or_else(|| "Unknown".to_string())
    };

    let poster_url = detail
        .poster
        .clone()
        .or_else(|| detail.cover.clone())
        .or_else(|| detail.background.clone());

    let description = detail
        .description
        .clone()
        .or_else(|| detail.overview.clone())
        .or_else(|| detail.synopsis.clone());

    let type_prefix = if is_series { "series" } else { "movie" };
    let composite_id = format!("{type_prefix}:{}", detail.id);

    MediaDetails {
        id: ProviderMediaId {
            provider: ProviderKind::Addons,
            value: composite_id,
        },
        title,
        media_type: if is_series {
            MediaType::Series
        } else {
            MediaType::Movie
        },
        year,
        description,
        tagline: None,
        imdb_rating: detail.imdb_rating.clone().or_else(|| detail.rating.clone()),
        director: if !detail.director.is_empty() {
            Some(detail.director.join(", "))
        } else if !detail.directors.is_empty() {
            Some(detail.directors.join(", "))
        } else if !detail.writers.is_empty() {
            Some(detail.writers.join(", "))
        } else if !detail.writer.is_empty() {
            Some(detail.writer.join(", "))
        } else {
            None
        },
        stars: if !detail.cast.is_empty() {
            Some(detail.cast.join(", "))
        } else if !detail.stars.is_empty() {
            Some(detail.stars.join(", "))
        } else {
            None
        },
        prints: None,
        audios: None,
        poster_url,
        duration: detail.runtime.clone(),
        genres: if !detail.genres.is_empty() {
            detail.genres.clone()
        } else {
            detail.genre.clone()
        },
        seasons,
        dubs: vec![],
        alt_titles: Vec::new(),
        ids: crate::crosswalk::CanonicalIds::from_subject_id(&detail.id),
    }
}

fn has_ascii_token(lower: &str, token: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = lower[start..].find(token) {
        let at = start + pos;
        let prev_ok = at == 0
            || lower[..at]
                .chars()
                .last()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
        let end = at + token.len();
        let next_ok = end >= lower.len()
            || lower[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
        if prev_ok && next_ok {
            return true;
        }
        start = at + token.len().max(1);
    }
    false
}

pub fn parse_quality(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for (tokens, label) in [
        (&["4320p", "8k"][..], "4320p"),
        (&["2160p"][..], "2160p"),
        (&["1440p"][..], "1440p"),
        (&["1080p", "fhd", "fullhd"][..], "1080p"),
        (&["720p"][..], "720p"),
        (&["576p"][..], "576p"),
        (&["480p"][..], "480p"),
        (&["360p"][..], "360p"),
    ] {
        if tokens.iter().any(|t| has_ascii_token(&lower, t)) {
            return Some(label.to_string());
        }
    }
    if lower.contains("full hd") {
        return Some("1080p".to_string());
    }
    for (tokens, label) in [
        (&["2160", "4k", "uhd"][..], "2160p"),
        (&["1080"][..], "1080p"),
        (&["720", "hd"][..], "720p"),
        (&["480", "sd"][..], "480p"),
    ] {
        if tokens.iter().any(|t| has_ascii_token(&lower, t)) {
            return Some(label.to_string());
        }
    }
    None
}

pub fn parse_codec(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if has_ascii_token(&lower, "hevc")
        || has_ascii_token(&lower, "x265")
        || has_ascii_token(&lower, "h.265")
        || has_ascii_token(&lower, "h265")
    {
        Some("HEVC/x265".to_string())
    } else if has_ascii_token(&lower, "x264")
        || has_ascii_token(&lower, "h.264")
        || has_ascii_token(&lower, "h264")
        || has_ascii_token(&lower, "avc")
    {
        Some("AVC/x264".to_string())
    } else if has_ascii_token(&lower, "av1") {
        Some("AV1".to_string())
    } else {
        None
    }
}

pub fn parse_audio_tracks(text: &str) -> Option<String> {
    // Shared signal precision (phase 1): subtitle phrases scrubbed
    // ("ENG SUB" is not English audio), [HI]/Hinglish/JAP named,
    // title bigrams guarded. Addons are the ONLY place bare flag
    // emoji count as audio language (Torrentio convention:
    // 🇮🇳 Hindi, 🇬🇧/🇺🇸 English, 🇯🇵 Japanese) — the emoji is
    // stripped from display, so rejecting it would bury exactly
    // the Hindi copies ranked first. Vague multi/dual claims name
    // no language and stay unlabelled (user rule).
    crate::providers::language::detect_language_label(text, true, " + ")
}

fn extract_domain_label(url: &str) -> Option<String> {
    let url_clean = url.trim();
    let without_proto = url_clean
        .strip_prefix("https://")
        .or_else(|| url_clean.strip_prefix("http://"))
        .unwrap_or(url_clean);

    let host = without_proto.split(['/', ':', '?', '#']).next()?.trim();
    if host.is_empty() || host.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }

    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() < 2 {
        return None;
    }

    let main_part = if parts.len() >= 2 {
        if (parts[parts.len() - 2] == "co" || parts[parts.len() - 2] == "com") && parts.len() >= 3 {
            parts[parts.len() - 3]
        } else {
            parts[parts.len() - 2]
        }
    } else {
        parts[0]
    };

    if main_part.is_empty() || main_part == "www" || main_part == "api" || main_part == "cdn" {
        return None;
    }

    let capitalized = main_part
        .split(['-', '_'])
        .map(|word| {
            let mut c = word.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    Some(capitalized)
}

pub fn detect_stream_host(
    addon_name: &str,
    stream_name: &str,
    _title: &str,
    _description: &str,
    url: &str,
) -> String {
    let mut detected_labels = Vec::new();

    for line in stream_name.lines() {
        let trimmed = line.trim().trim_matches(['[', ']', '(', ')', ' ']);
        if !trimmed.is_empty()
            && !trimmed.eq_ignore_ascii_case(addon_name)
            && !detected_labels.contains(&trimmed.to_string())
        {
            detected_labels.push(trimmed.to_string());
        }
    }

    if let Some(domain_label) = extract_domain_label(url) {
        if !domain_label.eq_ignore_ascii_case(addon_name)
            && !detected_labels
                .iter()
                .any(|l| l.eq_ignore_ascii_case(&domain_label))
        {
            detected_labels.push(domain_label);
        }
    }

    if let Some(first_tag) = detected_labels.first() {
        format!("{addon_name} · {first_tag}")
    } else {
        addon_name.to_string()
    }
}

pub fn parse_season_episode(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();

    let mut i = 0;
    while i < len {
        if (bytes[i] == b'S' || bytes[i] == b's') && i + 1 < len && bytes[i + 1].is_ascii_digit() {
            if i == 0 || !bytes[i - 1].is_ascii_alphanumeric() {
                let s_start = i + 1;
                let mut s_end = s_start;
                while s_end < len && bytes[s_end].is_ascii_digit() {
                    s_end += 1;
                }
                if s_end < len && (s_end - s_start) <= 3 {
                    if let Ok(s_num) = text[s_start..s_end].parse::<usize>() {
                        let mut e_idx = s_end;
                        while e_idx < len
                            && (bytes[e_idx] == b'.'
                                || bytes[e_idx] == b' '
                                || bytes[e_idx] == b'_'
                                || bytes[e_idx] == b'-')
                        {
                            e_idx += 1;
                        }
                        if e_idx < len && (bytes[e_idx] == b'E' || bytes[e_idx] == b'e') {
                            // Both S02E01 and S02EP01 occur in addon file names.
                            let e_start = e_idx
                                + if bytes
                                    .get(e_idx + 1)
                                    .is_some_and(|b| *b == b'P' || *b == b'p')
                                {
                                    2
                                } else {
                                    1
                                };
                            if e_start >= len || !bytes[e_start].is_ascii_digit() {
                                i += 1;
                                continue;
                            }
                            let mut e_end = e_start;
                            while e_end < len && bytes[e_end].is_ascii_digit() {
                                e_end += 1;
                            }
                            if (e_end - e_start) <= 4 {
                                if let Ok(e_num) = text[e_start..e_end].parse::<usize>() {
                                    return Some((s_num, e_num));
                                }
                            }
                        }
                    }
                }
            }
        }

        if (bytes[i] == b'x' || bytes[i] == b'X')
            && i > 0
            && bytes[i - 1].is_ascii_digit()
            && i + 1 < len
            && bytes[i + 1].is_ascii_digit()
        {
            let mut s_start = i - 1;
            while s_start > 0 && bytes[s_start - 1].is_ascii_digit() {
                s_start -= 1;
            }
            if s_start == 0 || !bytes[s_start - 1].is_ascii_alphanumeric() {
                let s_str = &text[s_start..i];
                let mut e_end = i + 1;
                while e_end < len && bytes[e_end].is_ascii_digit() {
                    e_end += 1;
                }
                let e_str = &text[i + 1..e_end];
                if s_str.len() <= 3 && e_str.len() <= 4 {
                    if let (Ok(s_num), Ok(e_num)) = (s_str.parse::<usize>(), e_str.parse::<usize>())
                    {
                        if s_num > 0 && s_num < 100 && e_num > 0 && e_num < 10000 {
                            return Some((s_num, e_num));
                        }
                    }
                }
            }
        }

        i += 1;
    }

    let upper = text.to_ascii_uppercase();
    if let Some(season_pos) = upper.find("SEASON ") {
        let after_season = &upper[season_pos + 7..];
        let s_digits: String = after_season
            .chars()
            .skip_while(|c| *c == ' ')
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(s_num) = s_digits.parse::<usize>() {
            if let Some(ep_pos) = upper.find("EPISODE ") {
                let after_ep = &upper[ep_pos + 8..];
                let e_digits: String = after_ep
                    .chars()
                    .skip_while(|c| *c == ' ')
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(e_num) = e_digits.parse::<usize>() {
                    return Some((s_num, e_num));
                }
            }
        }
    }

    if let Some(ep_pos) = upper.find("EPISODE ") {
        let after = &upper[ep_pos + 8..];
        let digits: String = after
            .chars()
            .skip_while(|c| *c == ' ')
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(e_num) = digits.parse::<usize>() {
            return Some((1, e_num));
        }
    }

    None
}

/// Torrentio titles carry "👤 123" (seeders); some addons write
/// "123 seeds". Unknown stays None — never invented.
fn parse_seeders(text: &str) -> Option<u32> {
    if let Some(pos) = text.find('👤') {
        let rest = &text[pos + '👤'.len_utf8()..];
        let digits: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ',')
            .collect();
        if let Ok(n) = digits.replace(',', "").parse::<u32>() {
            return Some(n);
        }
    }
    let lower = text.to_ascii_lowercase();
    for word in ["seeders", "seeds"] {
        if let Some(pos) = lower.find(word) {
            let digits: String = lower[..pos]
                .trim_end()
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == ',')
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            if let Ok(n) = digits.replace(',', "").parse::<u32>() {
                return Some(n);
            }
        }
    }
    None
}

/// Episode-only marker: standalone `E56` / `EP05` (not part of
/// SxxEyy, which `parse_season_episode` handles, and not a codec
/// or resolution token).
fn parse_episode_only(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if (bytes[i] == b'E' || bytes[i] == b'e')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            let mut j = i + 1;
            if j < bytes.len() && (bytes[j] == b'P' || bytes[j] == b'p') {
                j += 1;
            }
            let start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > start && j - start <= 4 {
                if let Ok(n) = text[start..j].parse::<usize>() {
                    if n > 0 {
                        return Some(n);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Split-file part number >= 2 in split shape only: glued
/// `part2`/`pt2`/`cd2`/`disc2`, `part 2 of 2`, or a part marker
/// after a quality/year token / right before the extension
/// (`Movie.1080p.part2.avi`). A sequel title ("Dune Part Two",
/// "Movie Part 2 2024 1080p") is NOT a split file and stays.
fn split_part_number(name: &str) -> Option<usize> {
    let lower = name.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let is_quality_or_year = |t: &str| {
        matches!(
            t,
            "480p"
                | "720p"
                | "1080p"
                | "2160p"
                | "4k"
                | "web"
                | "webdl"
                | "bluray"
                | "hdrip"
                | "x264"
                | "x265"
                | "hevc"
        ) || (t.len() == 4 && t.chars().all(|c| c.is_ascii_digit()))
    };
    for (i, token) in tokens.iter().enumerate() {
        // Glued part2/pt2/cd2/disc2/dvd2.
        for prefix in ["part", "pt", "cd", "disc", "disk", "dvd"] {
            if let Some(rest) = token.strip_prefix(prefix)
                && !rest.is_empty()
                && rest.len() <= 2
                && rest.chars().all(|c| c.is_ascii_digit())
                && let Ok(n) = rest.parse::<usize>()
                && n >= 2
            {
                // Sequel shape guard: "Movie.Part2.2024.1080p.mkv"
                // (part before year/quality, media ext) is a title;
                // "Movie.part2.avi" / part after quality is a split.
                let before_signal = tokens[..i].iter().any(|t| is_quality_or_year(t));
                let after_signal = tokens[i + 1..].iter().any(|t| is_quality_or_year(t));
                let ext_avi = lower.trim_end().ends_with(".avi");
                if before_signal || ext_avi || !after_signal {
                    return Some(n);
                }
            }
        }
        // Spaced "part 2 of 2" / "part 2" after quality/year.
        if *token == "part"
            && let Some(next) = tokens.get(i + 1)
            && let Ok(n) = next.parse::<usize>()
            && n >= 2
        {
            let of_shape = tokens.get(i + 2).is_some_and(|t| *t == "of");
            let before_signal = tokens[..i].iter().any(|t| is_quality_or_year(t));
            if of_shape || before_signal {
                return Some(n);
            }
        }
    }
    None
}

/// Junk stream names: trailer/teaser/sample/preview tokens,
/// archive or .m2ts file names, split part >= 2. Checked on the
/// real filename when present (authoritative), else the display
/// title — a description merely mentioning a trailer must not
/// kill a real file.
fn is_junk_stream_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or_default().trim();
    if [
        ".zip", ".tar", ".rar", ".7z", ".tgz", ".tar.gz", ".m2ts", ".iso",
    ]
    .iter()
    .any(|ext| path.ends_with(ext))
    {
        return true;
    }
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens
        .iter()
        .any(|t| matches!(*t, "trailer" | "teaser" | "sample" | "preview"))
    {
        return true;
    }
    split_part_number(name).is_some()
}

pub fn stream_item_to_release(
    addon_name: &str,
    stream: &StreamItem,
    season: usize,
    episode: usize,
) -> Option<Release> {
    stream_item_to_release_mapped(addon_name, stream, season, episode, None)
}

pub fn stream_item_to_release_mapped(
    addon_name: &str,
    stream: &StreamItem,
    season: usize,
    episode: usize,
    absolute: Option<usize>,
) -> Option<Release> {
    let stream_name_str = stream.name.as_deref().unwrap_or_default();
    let title_str = stream.title.as_deref().unwrap_or_default();
    let desc_str = stream.description.as_deref().unwrap_or_default();

    // behavior_hints.filename is the real file name (Torrentio /
    // Meteor / TorrentsDB): it carries Hindi/episode/quality tokens
    // the display title often drops. It was parsed but never read
    // (signal-truth phase 1, 2026-12-31).
    let hints_filename = stream
        .behavior_hints
        .as_ref()
        .and_then(|h| h.filename.as_deref())
        .unwrap_or_default();
    let combined_text = format!("{stream_name_str} {title_str} {desc_str} {hints_filename}");

    // Junk ingest (dead-Best fix): trailer/teaser/sample/preview,
    // archive/.m2ts names and split part>=2 never become releases.
    let junk_name = if !hints_filename.trim().is_empty() {
        hints_filename
    } else if !title_str.trim().is_empty() {
        title_str.lines().next().unwrap_or_default()
    } else {
        stream_name_str.lines().next().unwrap_or_default()
    };
    if is_junk_stream_name(junk_name) {
        return None;
    }

    if season > 0 && episode > 0 {
        // A display title can say S01E01 while behaviorHints.filename
        // says S02E01. Parsing only the concatenation accepted the
        // wrong file because the first marker happened to match.
        let mut marked = false;
        for text in [hints_filename, title_str, desc_str, stream_name_str] {
            if let Some((stream_s, stream_e)) = parse_season_episode(text) {
                marked = true;
                let exact = stream_s == season && stream_e == episode;
                let absolute_match = absolute
                    .is_some_and(|abs| stream_e == abs && (stream_s == 1 || stream_s == season));
                if !exact && !absolute_match {
                    return None;
                }
            }
        }
        if !marked {
            if let Some(stream_e) = parse_episode_only(&combined_text) {
                // Truly unmarked streams still pass: the addon was
                // queried by the exact episode ID.
                if stream_e != episode && absolute != Some(stream_e) {
                    return None;
                }
            }
        }
    }

    let seeders = parse_seeders(&combined_text);
    // Filename authoritative over description (dead-Best fix):
    // descriptions carry subtitle-flag lists and other releases'
    // quality claims. When the real filename is present, quality/
    // language come from it first, then the stream name/title
    // (Torrentio quality line / flag line) — never the
    // description. Without a filename, combined text as before.
    let (quality, language) = if !hints_filename.trim().is_empty() {
        let name_title = format!("{stream_name_str} {title_str}");
        (
            parse_quality(hints_filename).or_else(|| parse_quality(&name_title)),
            parse_audio_tracks(hints_filename).or_else(|| parse_audio_tracks(&name_title)),
        )
    } else {
        (
            parse_quality(&combined_text),
            parse_audio_tracks(&combined_text),
        )
    };
    let codec = parse_codec(&combined_text);

    let size_bytes = stream
        .behavior_hints
        .as_ref()
        .and_then(|h| h.video_size)
        .or_else(|| crate::providers::models::parse_size_bytes(&combined_text));

    // Real filename first (identity + language tokens), display
    // title only as fallback.
    let raw_filename = if !hints_filename.trim().is_empty() {
        hints_filename.trim().to_string()
    } else {
        stream
            .title
            .as_ref()
            .or(stream.description.as_ref())
            .or(stream.name.as_ref())
            .map(|s| s.lines().next().unwrap_or(s).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{addon_name} Stream"))
    };

    let filename = crate::providers::models::clean_stream_text(&raw_filename);
    let language = language.map(|l| crate::providers::models::clean_stream_text(&l));

    // Stream target: prefer a direct HTTP(S) URL when the addon gives one.
    // When
    // there is no HTTP URL but an infoHash is present — the Torrentio
    // case, every stream — build a magnet link instead of dropping the
    // stream. The magnet carries the filename as `dn=` (percent-encoded);
    // `fileIdx` cannot go in a magnet URI (no standard parameter), which
    // is fine for movies / single-file torrents and falls back to the
    // external app's file picker for multi-file torrents. An item with
    // neither a URL nor an infoHash is still dropped.
    enum StreamTarget {
        Http(String),
        Magnet(String),
    }
    let target = match stream
        .url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        Some(u) if crate::net::is_http_url(u) => StreamTarget::Http(u.to_string()),
        _ => match stream
            .info_hash
            .as_deref()
            .map(str::trim)
            .filter(|h| !h.is_empty())
        {
            Some(hash) => {
                let dn = percent_encoding::utf8_percent_encode(
                    &filename,
                    percent_encoding::NON_ALPHANUMERIC,
                )
                .to_string();
                StreamTarget::Magnet(crate::providers::models::append_public_trackers(&format!(
                    "magnet:?xt=urn:btih:{hash}&dn={dn}"
                )))
            }
            None => return None,
        },
    };

    let (resolver_url, direct_file, source_label) = match &target {
        StreamTarget::Http(url) => {
            let raw_source_label =
                detect_stream_host(addon_name, stream_name_str, title_str, desc_str, url);
            (
                url.clone(),
                // direct_file truth: media/manifest ext or known
                // CDN only — an addon host page is not a file.
                crate::providers::fourkhdhub::hubcloud::is_direct_media_url(url),
                crate::providers::models::clean_stream_text(&raw_source_label),
            )
        }
        StreamTarget::Magnet(magnet) => (
            magnet.clone(),
            false,
            // Distinct label so the UI can badge it "Torrent" and never
            // offer it to the built-in player. Release::is_torrent() also
            // keys off the magnet: scheme, so the badge survives even if
            // the label is ever re-cleaned.
            format!("{addon_name} [Torrent]"),
        ),
    };

    let mut headers = Vec::new();
    if matches!(target, StreamTarget::Http(_)) {
        if let Some(hints) = &stream.behavior_hints {
            const ALLOWED_HEADERS: &[&str] = &[
                "user-agent",
                "referer",
                "origin",
                "range",
                "x-forwarded-for",
                "accept",
                "accept-language",
            ];

            let mut candidate_map = std::collections::HashMap::new();

            if let Some(hdr_map) = &hints.headers {
                for (k, v) in hdr_map {
                    candidate_map.insert(k.clone(), v.clone());
                }
            }

            if let Some(proxy_val) = &hints.proxy_headers {
                if let Some(req_map) = proxy_val.get("request").and_then(|v| v.as_object()) {
                    for (k, v) in req_map {
                        if let Some(s) = v.as_str() {
                            candidate_map.insert(k.clone(), s.to_string());
                        }
                    }
                } else if let Some(direct_map) = proxy_val.as_object() {
                    for (k, v) in direct_map {
                        if let Some(s) = v.as_str() {
                            candidate_map.insert(k.clone(), s.to_string());
                        }
                    }
                }
            }

            for (k, v) in candidate_map {
                if ALLOWED_HEADERS.contains(&k.to_ascii_lowercase().as_str()) {
                    headers.push((k, v));
                }
            }
        }
    }

    Some(Release {
        provider: ProviderKind::Addons,
        filename,
        quality,
        codec,
        language,
        size_bytes,
        season: if season > 0 { Some(season) } else { None },
        episode: if episode > 0 { Some(episode) } else { None },
        mirrors: vec![SourceMirror {
            label: source_label,
            resolver_url,
            headers,
            direct_file,
        }],
        resource_id: None,
        file_idx: stream.file_idx,
        seeders,
    })
}

pub fn release_to_playback_source(release: &Release) -> Option<PlaybackSource> {
    // A magnet is not a playable URL: never turn a torrent release into a
    // PlaybackSource, or a future caller could feed it to a player.
    if release.is_torrent() {
        return None;
    }
    let mirror = release.mirrors.first()?;
    Some(PlaybackSource {
        provider: ProviderKind::Addons,
        url: mirror.resolver_url.clone(),
        headers: mirror.headers.clone(),
        subtitle: None,
        source_label: mirror.label.clone(),
        max_height: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ds4k_tag_is_not_fake_2160p() {
        assert_eq!(
            parse_quality("Movie.2024.1080p.WEB-DL.DS4K.mkv").as_deref(),
            Some("1080p")
        );
        assert_eq!(parse_quality("Movie DS4K").as_deref(), None);
        assert_eq!(
            parse_quality("Movie.2160p.WEB-DL.mkv").as_deref(),
            Some("2160p")
        );
    }

    #[test]
    fn behavior_hints_filename_drives_language_quality_episode() {
        // Display title carries nothing; the real filename in
        // behaviorHints carries Hindi + S01E02 + 1080p.
        let item: StreamItem = serde_json::from_value(serde_json::json!({
            "name": "Torrentio",
            "title": "Some Show",
            "infoHash": "abcdef0123456789abcdef0123456789abcdef01",
            "behaviorHints": {
                "filename": "Some.Show.S01E02.1080p.Hindi.WEB-DL.x265.mkv",
                "videoSize": 734003200u64
            }
        }))
        .unwrap();
        let rel = stream_item_to_release("Torrentio", &item, 1, 2).expect("release");
        assert!(rel.filename.contains("S01E02"));
        assert_eq!(rel.quality.as_deref(), Some("1080p"));
        assert!(
            rel.language
                .as_deref()
                .is_some_and(|l| l.to_ascii_lowercase().contains("hindi")),
            "language: {:?}",
            rel.language
        );
        assert_eq!(rel.size_bytes, Some(734003200));
        // Wrong episode in the filename is rejected, not passed blind.
        assert!(stream_item_to_release("Torrentio", &item, 1, 3).is_none());
    }

    #[test]
    fn test_meta_to_catalog_item() {
        let item = MetaItem {
            id: "tt1234".to_string(),
            r#type: "movie".to_string(),
            name: "Test Movie".to_string(),
            title: None,
            poster: Some("https://example.com/poster.jpg".to_string()),
            cover: None,
            description: Some("Description".to_string()),
            overview: None,
            synopsis: None,
            release_info: Some("2022".to_string()),
            year: None,
            released: None,
            imdb_rating: Some("7.5".to_string()),
            rating: None,
            genres: vec!["Action".to_string()],
            genre: Vec::new(),
        };

        let catalog = meta_to_catalog_item(&item);
        assert_eq!(catalog.id.value, "movie:tt1234");
        assert_eq!(catalog.title, "Test Movie");
        assert_eq!(catalog.media_type, MediaType::Movie);
        assert_eq!(catalog.year.as_deref(), Some("2022"));
        assert_eq!(
            catalog.poster_url.as_deref(),
            Some("https://example.com/poster.jpg")
        );
    }

    #[test]
    fn test_meta_detail_to_media_details() {
        let detail = MetaDetail {
            id: "tt5678".to_string(),
            r#type: "series".to_string(),
            name: "Test Series".to_string(),
            title: None,
            poster: Some("https://example.com/series.jpg".to_string()),
            cover: None,
            background: None,
            logo: None,
            description: Some("Series description".to_string()),
            overview: None,
            synopsis: None,
            release_info: Some("2021".to_string()),
            year: None,
            released: None,
            imdb_rating: Some("8.2".to_string()),
            rating: None,
            genres: vec!["Drama".to_string()],
            genre: Vec::new(),
            runtime: Some("45m".to_string()),
            cast: vec!["Actor One".to_string(), "Actor Two".to_string()],
            stars: Vec::new(),
            director: vec!["Director Name".to_string()],
            directors: Vec::new(),
            writer: Vec::new(),
            writers: Vec::new(),
            videos: vec![
                super::super::models::MetaVideo {
                    id: Some("ep1".to_string()),
                    title: Some("Pilot".to_string()),
                    name: None,
                    season: Some(1),
                    episode: Some(1),
                    number: None,
                    released: None,
                    thumbnail: None,
                    overview: Some("Pilot episode overview".to_string()),
                    description: None,
                },
                super::super::models::MetaVideo {
                    id: Some("ep2".to_string()),
                    title: Some("Episode 2".to_string()),
                    name: None,
                    season: Some(1),
                    episode: Some(2),
                    number: None,
                    released: None,
                    thumbnail: None,
                    overview: None,
                    description: None,
                },
            ],
        };

        let media = meta_detail_to_media_details(&detail);
        assert_eq!(media.id.value, "series:tt5678");
        assert_eq!(media.title, "Test Series");
        assert_eq!(media.media_type, MediaType::Series);
        assert_eq!(media.year.as_deref(), Some("2021"));
        assert_eq!(media.director.as_deref(), Some("Director Name"));
        assert_eq!(media.stars.as_deref(), Some("Actor One, Actor Two"));
        assert_eq!(media.seasons.len(), 1);
        assert_eq!(media.seasons[0].number, 1);
        assert_eq!(media.seasons[0].episodes.len(), 2);
        assert_eq!(
            media.seasons[0].episodes[0].overview.as_deref(),
            Some("Pilot episode overview")
        );
        assert_eq!(media.seasons[0].episodes[0].title.as_deref(), Some("Pilot"));
    }

    #[test]
    fn test_meta_detail_movie_composite_id() {
        let detail = MetaDetail {
            id: "tt9999".to_string(),
            r#type: "movie".to_string(),
            name: "Test Movie".to_string(),
            title: None,
            poster: Some("https://example.com/movie.jpg".to_string()),
            cover: None,
            background: None,
            logo: None,
            description: Some("Movie description".to_string()),
            overview: None,
            synopsis: None,
            release_info: Some("2020".to_string()),
            year: None,
            released: None,
            imdb_rating: Some("7.9".to_string()),
            rating: None,
            genres: vec!["Sci-Fi".to_string()],
            genre: Vec::new(),
            runtime: Some("120m".to_string()),
            cast: Vec::new(),
            stars: Vec::new(),
            director: Vec::new(),
            directors: Vec::new(),
            writer: Vec::new(),
            writers: Vec::new(),
            videos: Vec::new(),
        };

        let media = meta_detail_to_media_details(&detail);
        assert_eq!(media.id.value, "movie:tt9999");
        assert_eq!(media.title, "Test Movie");
        assert_eq!(media.media_type, MediaType::Movie);
        assert!(media.seasons.is_empty());
    }

    #[test]
    fn test_stream_to_release_extracts_nested_proxy_headers() {
        let json_str = r#"{
            "name": "BanglaPlex",
            "title": "1080p [Abyss Stream]",
            "url": "https://cdn.sssrr.org/video/manifest.mp4",
            "behaviorHints": {
                "notWebReady": true,
                "proxyHeaders": {
                    "request": {
                        "Referer": "https://abyssplayer.com/",
                        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)"
                    }
                }
            }
        }"#;

        let stream_item: StreamItem = serde_json::from_str(json_str).expect("parse stream item");
        let release =
            stream_item_to_release("BanglaPlex", &stream_item, 0, 0).expect("build release");

        assert_eq!(release.mirrors.len(), 1);
        let mirror = &release.mirrors[0];
        assert_eq!(
            mirror.resolver_url,
            "https://cdn.sssrr.org/video/manifest.mp4"
        );

        let header_map: std::collections::HashMap<_, _> = mirror
            .headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
            .collect();

        assert_eq!(
            header_map.get("referer").map(String::as_str),
            Some("https://abyssplayer.com/")
        );
        assert_eq!(
            header_map.get("user-agent").map(String::as_str),
            Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        );
    }

    // Chunk 3: Torrentio-style stream items carry infoHash and no url.
    // They must become magnet Releases (never dropped, never HTTP).
    #[test]
    fn test_stream_item_with_info_hash_and_no_url_becomes_magnet_release() {
        let json_str = r#"{
            "name": "Torrentio\n💾 2.5 GB",
            "title": "Tenet.2020.1080p.BluRay.x264.mkv\n💾 2.5 GB",
            "infoHash": "0123456789abcdef0123456789abcdef01234567",
            "fileIdx": 0
        }"#;
        let stream_item: StreamItem = serde_json::from_str(json_str).expect("parse stream item");
        assert_eq!(
            stream_item.info_hash.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(stream_item.file_idx, Some(0));

        let release =
            stream_item_to_release("Torrentio", &stream_item, 0, 0).expect("build release");
        assert!(release.is_torrent());
        let mirror = &release.mirrors[0];
        assert!(
            mirror
                .resolver_url
                .starts_with("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=")
        );
        // The filename travels as dn=, percent-encoded (no raw spaces).
        assert!(mirror.resolver_url.contains("dn=Tenet"));
        assert!(!mirror.resolver_url.contains(' '));
        assert!(!mirror.direct_file);
        assert!(mirror.label.contains("[Torrent]"));
        assert!(mirror.headers.is_empty());
        // A magnet release must never become a PlaybackSource.
        assert!(release_to_playback_source(&release).is_none());
    }

    #[test]
    fn test_stream_item_with_neither_url_nor_info_hash_is_dropped() {
        let json_str = r#"{
            "name": "Dead Addon",
            "title": "Nothing here"
        }"#;
        let stream_item: StreamItem = serde_json::from_str(json_str).expect("parse stream item");
        assert!(stream_item_to_release("Dead", &stream_item, 0, 0).is_none());
    }

    #[test]
    fn test_stream_item_prefers_http_url_over_info_hash() {
        // A Torrentio stream carrying both: the HTTP link wins
        // so it plays in-app through the existing HTTP path.
        let json_str = r#"{
            "name": "Torrentio",
            "title": "Tenet.2020.1080p.mkv",
            "url": "https://example.com/stream.mp4",
            "infoHash": "0123456789abcdef0123456789abcdef01234567"
        }"#;
        let stream_item: StreamItem = serde_json::from_str(json_str).expect("parse stream item");
        let release =
            stream_item_to_release("Torrentio", &stream_item, 0, 0).expect("build release");
        assert!(!release.is_torrent());
        assert_eq!(
            release.mirrors[0].resolver_url,
            "https://example.com/stream.mp4"
        );
        assert!(release.mirrors[0].direct_file);
    }

    #[test]
    fn audio_tracks_named_languages_only() {
        assert_eq!(
            parse_audio_tracks("Anime S01E01 1080p Hindi + Japanese Dual Audio"),
            Some("Hindi + Japanese".to_string())
        );
        assert_eq!(parse_audio_tracks("Anime.S01E01.MULTi.1080p.WEB"), None);
        assert_eq!(parse_audio_tracks("Anime S01E01 Dual Audio 720p"), None);
        // Substrings must not invent languages.
        assert_eq!(parse_audio_tracks("The Shining 1980 1080p"), None);
        assert_eq!(parse_audio_tracks("Ben 10 S01E01 720p"), None);
        assert_eq!(
            parse_audio_tracks("Show S01E01 [HIN] 1080p"),
            Some("Hindi".to_string())
        );
        // Phase 1: flags (addons only), subtitle scrub, [HI]/
        // Hinglish/JAP, title words are not audio.
        assert_eq!(
            parse_audio_tracks("Show S01E01 🇮🇳 1080p").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            parse_audio_tracks("Show S01E01 🇬🇧 1080p").as_deref(),
            Some("English")
        );
        assert_eq!(
            parse_audio_tracks("Show S01E01 🇺🇸 1080p").as_deref(),
            Some("English")
        );
        assert_eq!(
            parse_audio_tracks("Show S01E01 🇯🇵 1080p").as_deref(),
            Some("Japanese")
        );
        assert_eq!(parse_audio_tracks("Show S01E01 ENG SUB 1080p"), None);
        assert_eq!(parse_audio_tracks("Show S01E01 Hindi Sub 1080p"), None);
        assert_eq!(
            parse_audio_tracks("Show S01E01 Hindi Audio ENG SUB").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            parse_audio_tracks("Show [HI] 1080p").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            parse_audio_tracks("Show Hinglish 1080p").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            parse_audio_tracks("Show JAP 1080p").as_deref(),
            Some("Japanese")
        );
        assert_eq!(parse_audio_tracks("Hindi Medium 2017 1080p"), None);
        assert_eq!(parse_audio_tracks("Johnny English 2003 1080p"), None);
    }
    #[test]
    fn absolute_stream_match_is_season_compatible() {
        let item = |title: &str| -> StreamItem {
            serde_json::from_str(&format!(
                r#"{{"name":"Torrentio","title":"{title}","url":"https://example.com/s.mp4"}}"#
            ))
            .expect("parse")
        };
        // S2E5, absolute 56: S01E56 pack file matches, S03E56 does not.
        assert!(
            stream_item_to_release_mapped("T", &item("Show S01E56 1080p"), 2, 5, Some(56))
                .is_some()
        );
        assert!(
            stream_item_to_release_mapped("T", &item("Show S03E56 1080p"), 2, 5, Some(56))
                .is_none()
        );
        assert!(
            stream_item_to_release_mapped("T", &item("Show S02E05 1080p"), 2, 5, Some(56))
                .is_some()
        );
        // Episode-only markers: matching absolute passes, wrong ep fails.
        assert!(
            stream_item_to_release_mapped("T", &item("Show - E56 1080p"), 2, 5, Some(56)).is_some()
        );
        assert!(
            stream_item_to_release_mapped("T", &item("Show - E57 1080p"), 2, 5, Some(56)).is_none()
        );
        assert!(
            stream_item_to_release_mapped("T", &item("Show EP05 1080p"), 2, 5, Some(56)).is_some()
        );
        // Truly unmarked still passes (queried by exact ID).
        assert!(
            stream_item_to_release_mapped("T", &item("Show 1080p WEB"), 2, 5, Some(56)).is_some()
        );
    }

    #[test]
    fn junk_names_rejected_part_two_title_kept() {
        let item = |filename: &str| -> StreamItem {
            serde_json::from_value(serde_json::json!({
                "name":"Torrentio","title":"Movie",
                "infoHash":"abcdef0123456789abcdef0123456789abcdef01",
                "behaviorHints":{"filename":filename}
            }))
            .unwrap()
        };
        for junk in [
            "Movie.2024.Trailer.1080p.mkv",
            "Movie.2024.Teaser.mkv",
            "Movie.2024.Sample.mkv",
            "Movie.2024.Preview.mkv",
            "Movie.2024.1080p.zip",
            "Movie.2024.1080p.m2ts",
            "Movie.part2.avi",
            "Movie.2024.1080p.part2.mkv",
            "Movie Part 2 of 2 1080p.mkv",
            "Movie.CD2.mkv",
        ] {
            assert!(
                stream_item_to_release("T", &item(junk), 0, 0).is_none(),
                "{junk}"
            );
        }
        for keep in [
            "Dune.Part.Two.2024.1080p.Hindi.mkv",
            "Movie Part 2 2024 1080p Hindi.mkv",
            "Dune.Part2.2024.1080p.mkv",
            "Movie.2024.1080p.Hindi.mkv",
        ] {
            assert!(
                stream_item_to_release("T", &item(keep), 0, 0).is_some(),
                "{keep}"
            );
        }
    }

    #[test]
    fn filename_authoritative_over_description_and_direct_truth() {
        // Description claims 2160p + Hindi subs; filename says
        // 720p English. Filename wins; subs never invent Hindi.
        let item: StreamItem = serde_json::from_value(serde_json::json!({
            "name":"Addon","title":"Movie",
            "description":"2160p 💬 🇮🇳 Hindi",
            "url":"https://host.example/watch/abc",
            "behaviorHints":{"filename":"Movie.2024.720p.English.WEB-DL.mkv"}
        }))
        .unwrap();
        let rel = stream_item_to_release("Addon", &item, 0, 0).expect("release");
        assert_eq!(rel.quality.as_deref(), Some("720p"));
        assert_eq!(rel.language.as_deref(), Some("English"));
        assert!(!rel.mirrors[0].direct_file, "host page is not direct");
        // Media URL is direct.
        let item2: StreamItem = serde_json::from_value(serde_json::json!({
            "name":"Addon","title":"Movie 1080p",
            "url":"https://cdn.example.com/movie.m3u8"
        }))
        .unwrap();
        let rel2 = stream_item_to_release("Addon", &item2, 0, 0).expect("release");
        assert!(rel2.mirrors[0].direct_file);
    }

    #[test]
    fn independently_rejects_wrong_episode_in_filename() {
        let item: StreamItem = serde_json::from_value(serde_json::json!({
            "name":"Torrentio", "title":"Solo Leveling S01E01 1080p",
            "infoHash":"abcdef0123456789abcdef0123456789abcdef01",
            "behaviorHints":{"filename":"Solo Leveling S02E01 Hindi.mkv"}
        }))
        .unwrap();
        assert!(stream_item_to_release_mapped("T", &item, 1, 1, None).is_none());
        assert_eq!(parse_season_episode("Show.S02EP01.Hindi.mkv"), Some((2, 1)));
        assert!(stream_item_to_release_mapped("T", &
            serde_json::from_value(serde_json::json!({"name":"Torrentio", "title":"Show S02EP01", "url":"https://example.com/stream"})).unwrap(),
            1, 1, None).is_none());
    }
}
