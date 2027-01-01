use super::client::FourKHdHubError;
use crate::providers::models::{
    CatalogItem, Episode, MediaDetails, MediaType, ProviderKind, ProviderMediaId, Release, Season,
    SourceMirror,
};
use reqwest::Url;
use scraper::{ElementRef, Html, Selector};
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

static SEL_CARD: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a.movie-card").unwrap());
static SEL_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".movie-card-title").unwrap());
static SEL_META: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".movie-card-meta").unwrap());
static SEL_IMG: LazyLock<Selector> = LazyLock::new(|| Selector::parse("img").unwrap());
static SEL_H1: LazyLock<Selector> = LazyLock::new(|| Selector::parse("h1").unwrap());
static SEL_CONTENT_DESC: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".content-section p.mt-4").unwrap());
static SEL_TAGLINE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".movie-tagline").unwrap());
static SEL_IMDB: LazyLock<Selector> = LazyLock::new(|| Selector::parse(".imdb-score").unwrap());
static SEL_BADGE_A: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".badge-outline a").unwrap());
static SEL_METADATA_ITEM: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".metadata-item").unwrap());
static SEL_METADATA_LABEL: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".metadata-label").unwrap());
static SEL_METADATA_VALUE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".metadata-value").unwrap());
static SEL_EPISODE_ITEM: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("#episodes .episode-download-item").unwrap());
static SEL_DOWNLOAD_ITEM: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".download-item").unwrap());
static SEL_EPISODE_FILE_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".episode-file-title").unwrap());
static SEL_FILE_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".file-title").unwrap());
static SEL_LINK_HREF: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a[href]").unwrap());
static SEL_BADGE_SIZE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".badge-size, .badge").unwrap());
static SEL_OG_IMAGE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("meta[property=\"og:image\"]").unwrap());
static SEL_OG_TITLE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("meta[property=\"og:title\"]").unwrap());
static SEL_META_DESC: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("meta[name=\"description\"]").unwrap());

pub fn parse_search(base: &Url, html: &str) -> Result<Vec<CatalogItem>, FourKHdHubError> {
    let document = Html::parse_document(html);
    let mut items = Vec::new();

    for node in document.select(&SEL_CARD) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let Ok(url) = base.join(href) else { continue };
        if url.host_str() != base.host_str() {
            continue;
        }
        let item_title = text_of(node.select(&SEL_TITLE).next()).unwrap_or_default();
        if item_title.is_empty() {
            continue;
        }
        let meta_text = text_of(node.select(&SEL_META).next()).unwrap_or_default();
        let year = first_four_digit_year(&meta_text);
        let media_type = if href.contains("-series-") {
            MediaType::Series
        } else {
            MediaType::Movie
        };
        let poster_url = node
            .select(&SEL_IMG)
            .next()
            .and_then(|img| img.value().attr("src"))
            .map(str::to_string);
        items.push(CatalogItem {
            id: ProviderMediaId {
                provider: ProviderKind::FourKHdHub,
                value: url.path().to_string(),
            },
            title: item_title,
            media_type,
            year,
            poster_url,
            season_count: parse_season_count(&meta_text),
            alt_titles: Vec::new(),
            ids: Default::default(),
        });
    }
    Ok(items)
}

pub fn parse_details(id: &str, html: &str) -> Result<MediaDetails, FourKHdHubError> {
    let document = Html::parse_document(html);
    let raw_title = document
        .select(&SEL_H1)
        .find_map(|node| text_of(Some(node)))
        .filter(|text| !text.is_empty())
        .or_else(|| meta_content(&document, &SEL_OG_TITLE))
        .ok_or_else(|| FourKHdHubError::Parse("title missing".into()))?;
    let title = strip_trailing_year(&raw_title);
    let media_type = if id.contains("-series-") {
        MediaType::Series
    } else {
        MediaType::Movie
    };
    let description = document
        .select(&SEL_CONTENT_DESC)
        .find_map(|node| text_of(Some(node)))
        .or_else(|| meta_content(&document, &SEL_META_DESC));
    let tagline = document
        .select(&SEL_TAGLINE)
        .find_map(|node| text_of(Some(node)));
    let imdb_rating = document
        .select(&SEL_IMDB)
        .find_map(|node| text_of(Some(node)));
    let poster_url = meta_content(&document, &SEL_OG_IMAGE);
    let year = find_metadata(&document, "Release:")
        .and_then(|value| first_four_digit_year(&value))
        .or_else(|| {
            find_metadata(&document, "Last Air:").and_then(|value| first_four_digit_year(&value))
        })
        .or_else(|| first_four_digit_year(&raw_title));
    let genres = document
        .select(&SEL_BADGE_A)
        .filter_map(|node| text_of(Some(node)))
        .filter(|value| is_genre(value))
        .collect();
    let seasons = parse_seasons(&document)?;

    Ok(MediaDetails {
        id: ProviderMediaId {
            provider: ProviderKind::FourKHdHub,
            value: id.to_string(),
        },
        title,
        media_type,
        year,
        description,
        tagline,
        imdb_rating,
        director: find_metadata(&document, "Director:"),
        stars: find_metadata(&document, "Stars:"),
        prints: find_metadata(&document, "Prints:").or_else(|| find_metadata(&document, "Print:")),
        audios: find_metadata(&document, "Audios:"),
        poster_url,
        duration: None,
        genres,
        seasons,
        dubs: vec![],
        alt_titles: Vec::new(),
        ids: Default::default(),
    })
}

pub fn parse_releases(
    html: &str,
    season: usize,
    episode: usize,
) -> Result<Vec<Release>, FourKHdHubError> {
    let document = Html::parse_document(html);
    // Page-level "Audios:" spans multiple variants and is not evidence
    // that *this file* contains every listed dub.
    let mut grouped: HashMap<String, Release> = HashMap::new();

    // Episode items carry exact SxxExx files; season-pack folders
    // live in download items (phase 5). Scan both for a series
    // request so a browsable pack folder is kept (exact episode
    // extracted at resolve); movies scan download items only.
    let passes: &[(&Selector, &Selector)] = if season > 0 {
        &[
            (&SEL_EPISODE_ITEM, &SEL_EPISODE_FILE_TITLE),
            (&SEL_DOWNLOAD_ITEM, &SEL_FILE_TITLE),
        ]
    } else {
        &[(&SEL_DOWNLOAD_ITEM, &SEL_FILE_TITLE)]
    };
    for (item_selector, filename_selector) in passes {
        for item in document.select(item_selector) {
            let filename = text_of(item.select(filename_selector).next()).unwrap_or_default();
            if filename.is_empty() || is_zip(&filename) {
                continue;
            }
            let pack = super::hubcloud::is_season_pack_label(&filename);
            if pack && season == 0 {
                continue;
            }
            let parsed_episode = parse_season_episode(&filename);
            if season > 0 && !pack && parsed_episode != Some((season, episode)) {
                continue;
            }
            if pack {
                // Pack for another season never serves this one.
                let pack_season = parsed_episode
                    .map(|v| v.0)
                    .or_else(|| parse_season_number(&filename));
                if pack_season.is_some_and(|s| s != season) {
                    continue;
                }
            }
            let mirrors = item
                .select(&SEL_LINK_HREF)
                .filter_map(|link| {
                    let href = link.value().attr("href")?;
                    if !href.starts_with("https://") || href.contains("logout") {
                        return None;
                    }
                    if href
                        .to_ascii_lowercase()
                        .split(['?', '#'])
                        .next()
                        .is_some_and(|path| path.ends_with(".zip"))
                    {
                        return None;
                    }
                    // Packs only on browsable folder hosts.
                    if pack && !super::hubcloud::is_browsable_folder_host(href) {
                        return None;
                    }
                    let label = text_of(Some(link)).unwrap_or_else(|| "Source".into());
                    if is_zip(&label) {
                        return None;
                    }
                    Some(SourceMirror {
                        // Resolver must know this mirror is a pack
                        // folder even when the link label is bare.
                        label: if pack && !super::hubcloud::is_season_pack_label(&label) {
                            format!("Complete Season {season} - {label}")
                        } else {
                            label
                        },
                        resolver_url: href.to_string(),
                        headers: Vec::new(),
                        // direct_file truth: only a media/manifest
                        // URL or known CDN endpoint is direct;
                        // host pages (gdflix/pixeldrain/telegram)
                        // must go through the resolver, not the
                        // player as an HTML "quality rung".
                        direct_file: super::hubcloud::is_direct_media_url(href),
                    })
                })
                .collect::<Vec<_>>();
            if mirrors.is_empty() {
                continue;
            }
            let size_text = item
                .select(&SEL_BADGE_SIZE)
                .filter_map(|node| text_of(Some(node)))
                .find(|text| crate::providers::models::parse_size_bytes(text).is_some());
            let key = normalize_filename(&filename);
            let release = grouped.entry(key).or_insert_with(|| Release {
                provider: ProviderKind::FourKHdHub,
                quality: detect_quality(&filename),
                codec: detect_codec(&filename),
                language: detect_language(&filename),
                // Pack size is the whole season, never episode size.
                size_bytes: if pack {
                    None
                } else {
                    size_text
                        .as_deref()
                        .and_then(crate::providers::models::parse_size_bytes)
                },
                season: if season > 0 {
                    Some(season)
                } else {
                    parsed_episode.map(|value| value.0)
                },
                episode: if season > 0 {
                    Some(episode)
                } else {
                    parsed_episode.map(|value| value.1)
                },
                filename: filename.clone(),
                mirrors: Vec::new(),
                resource_id: None,
                file_idx: None,
                seeders: None,
            });
            for mirror in mirrors {
                if !release
                    .mirrors
                    .iter()
                    .any(|existing| existing.resolver_url == mirror.resolver_url)
                {
                    release.mirrors.push(mirror);
                }
            }
        }
    }
    let mut releases = grouped.into_values().collect::<Vec<_>>();
    releases.sort_by(|left, right| {
        right
            .resolution_u64()
            .cmp(&left.resolution_u64())
            .then_with(|| right.size_bytes.cmp(&left.size_bytes))
    });
    Ok(releases)
}

fn parse_season_number(value: &str) -> Option<usize> {
    let lower = value.to_ascii_lowercase();
    let pos = lower.find("season")?;
    lower[pos + 6..]
        .trim_start_matches([' ', ':', '-'])
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()
}

fn parse_seasons(document: &Html) -> Result<Vec<Season>, FourKHdHubError> {
    let item = &*SEL_EPISODE_ITEM;
    let title = &*SEL_EPISODE_FILE_TITLE;
    let mut seasons: BTreeMap<usize, BTreeMap<usize, Episode>> = BTreeMap::new();
    for node in document.select(item) {
        let filename = text_of(node.select(title).next()).unwrap_or_default();
        let Some((season, episode)) = parse_season_episode(&filename) else {
            continue;
        };
        seasons
            .entry(season)
            .or_default()
            .entry(episode)
            .or_insert(Episode {
                season,
                number: episode,
                title: None,
                overview: None,
            });
    }
    Ok(seasons
        .into_iter()
        .map(|(number, episodes)| Season {
            number,
            episodes: episodes.into_values().collect(),
        })
        .collect())
}

fn text_of(node: Option<ElementRef<'_>>) -> Option<String> {
    node.map(|node| node.text().collect::<Vec<_>>().join(" "))
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty())
}

fn meta_content(document: &Html, selector: &Selector) -> Option<String> {
    document
        .select(selector)
        .next()
        .and_then(|node| node.value().attr("content"))
        .map(str::to_string)
}

fn find_metadata(document: &Html, label: &str) -> Option<String> {
    document.select(&SEL_METADATA_ITEM).find_map(|node| {
        let current = text_of(node.select(&SEL_METADATA_LABEL).next())?;
        (current == label).then(|| text_of(node.select(&SEL_METADATA_VALUE).next()))?
    })
}

fn first_four_digit_year(value: &str) -> Option<String> {
    let year = crate::providers::models::extract_4digit_year(value);
    (!year.is_empty()).then_some(year)
}

fn is_genre(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "action"
            | "adventure"
            | "animation"
            | "comedy"
            | "crime"
            | "documentary"
            | "drama"
            | "family"
            | "fantasy"
            | "history"
            | "horror"
            | "music"
            | "mystery"
            | "romance"
            | "science fiction"
            | "sci-fi"
            | "thriller"
            | "war"
            | "western"
    )
}

fn strip_trailing_year(value: &str) -> String {
    let trimmed = value.trim();
    let bytes = trimmed.as_bytes();
    let start = match bytes.len().checked_sub(6) {
        Some(index) if trimmed.is_char_boundary(index) => index,
        _ => return trimmed.to_string(),
    };
    let is_parenthesized_year = bytes[start] == b'('
        && bytes[bytes.len() - 1] == b')'
        && bytes[start + 1..bytes.len() - 1]
            .iter()
            .all(|byte| byte.is_ascii_digit());
    if is_parenthesized_year {
        trimmed[..start].trim_end().to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_season_count(value: &str) -> Option<usize> {
    let marker = value.find('S')?;
    let suffix = &value[marker..];
    suffix
        .split(['-', ' ', '•'])
        .filter_map(|part| part.strip_prefix('S')?.parse::<usize>().ok())
        .max()
}

fn parse_season_episode(value: &str) -> Option<(usize, usize)> {
    let upper = value.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    for index in 0..bytes.len().saturating_sub(4) {
        if bytes[index] != b'S' {
            continue;
        }
        let Some(season_end) = bytes[index + 1..]
            .iter()
            .position(|byte| !byte.is_ascii_digit())
            .map(|offset| index + 1 + offset)
        else {
            continue;
        };
        if season_end == index + 1 || bytes.get(season_end) != Some(&b'E') {
            continue;
        }
        let episode_end = bytes[season_end + 1..]
            .iter()
            .position(|byte| !byte.is_ascii_digit())
            .map(|offset| season_end + 1 + offset)
            .unwrap_or(bytes.len());
        if episode_end == season_end + 1 {
            continue;
        }
        if let (Ok(season), Ok(episode)) = (
            upper[index + 1..season_end].parse(),
            upper[season_end + 1..episode_end].parse(),
        ) {
            return Some((season, episode));
        }
    }
    None
}

fn has_token(lower: &str, token: &str) -> bool {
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

fn detect_quality(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    // Explicit pixel heights first: "1080p UHD ... (PSA-4kHDHub).mkv"
    // must be 1080p, never falsely promoted to 2160p by "4k" in the
    // release-group tag or "UHD" describing the master source.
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
        if tokens.iter().any(|t| has_token(&lower, t)) {
            return Some(label.to_string());
        }
    }
    for (tokens, label) in [
        (&["2160", "4k", "uhd"][..], "2160p"),
        (&["1080"][..], "1080p"),
        (&["720", "hd"][..], "720p"),
        (&["480", "sd"][..], "480p"),
    ] {
        if tokens.iter().any(|t| has_token(&lower, t)) {
            return Some(label.to_string());
        }
    }
    None
}

fn detect_codec(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if has_token(&lower, "av1") {
        Some("AV1".into())
    } else if has_token(&lower, "h.265") || has_token(&lower, "h265") || has_token(&lower, "x265") {
        Some("H.265".into())
    } else if has_token(&lower, "hevc") {
        Some("HEVC".into())
    } else if has_token(&lower, "h.264") || has_token(&lower, "h264") || has_token(&lower, "x264") {
        Some("H.264".into())
    } else if has_token(&lower, "remux") {
        Some("REMUX".into())
    } else {
        None
    }
}

fn detect_language(value: &str) -> Option<String> {
    // Shared signal precision (phase 1): ENG/Hindi SUB scrubbed
    // before matching, [HI]/Hinglish/JAP named, no multi/dual
    // labels, no bare flags on page titles (origin decoration).
    crate::providers::language::detect_language_label(value, false, ", ")
}

#[cfg(test)]
fn normalize_language_label(value: &str) -> Option<String> {
    if let Some(detected) = detect_language(value) {
        return Some(detected);
    }
    let value = value
        .split(['|', '/', '+', ','])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    // A subtitle phrase or vague multi/dual claim that survived
    // detection must not fall through as a raw audio label.
    let lower = value.to_ascii_lowercase();
    if value.is_empty()
        || value.len() > 80
        || matches!(lower.as_str(), "n/a" | "na" | "unknown")
        || [
            "sub",
            "subs",
            "subtitle",
            "subtitles",
            "subbed",
            "multi",
            "dual",
        ]
        .iter()
        .any(|w| {
            lower
                .split(|c: char| !c.is_ascii_alphabetic())
                .any(|t| t == *w)
        })
    {
        None
    } else {
        Some(value)
    }
}

fn is_zip(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.ends_with(".zip") || lower.contains(" zip") || lower.contains("[zip]")
}

fn normalize_filename(value: &str) -> String {
    value
        .to_ascii_lowercase()
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{detect_language, normalize_language_label, strip_trailing_year};

    #[test]
    fn language_subtitle_scrub_and_named_tags() {
        assert_eq!(detect_language("Show ENG SUB 1080p"), None);
        assert_eq!(detect_language("Show Hindi Sub 1080p"), None);
        assert_eq!(
            detect_language("Show Hindi Audio ENG SUB").as_deref(),
            Some("Hindi")
        );
        assert_eq!(detect_language("Show [HI] 1080p").as_deref(), Some("Hindi"));
        assert_eq!(
            detect_language("Show Hinglish 1080p").as_deref(),
            Some("Hindi")
        );
        assert_eq!(
            detect_language("Show JAP 1080p").as_deref(),
            Some("Japanese")
        );
        assert_eq!(detect_language("Show 🇮🇳 1080p"), None);
        // Raw-label fallback must not resurrect a subtitle phrase.
        assert_eq!(normalize_language_label("English Subtitles"), None);
        assert_eq!(normalize_language_label("Dual Audio"), None);
    }

    #[test]
    fn strips_parenthesized_year() {
        assert_eq!(strip_trailing_year("Movie Name (2024)"), "Movie Name");
        assert_eq!(strip_trailing_year("  X (1999)  "), "X");
    }

    #[test]
    fn keeps_non_year_suffixes() {
        assert_eq!(
            strip_trailing_year("Not A Year (20x4)"),
            "Not A Year (20x4)"
        );
        assert_eq!(strip_trailing_year("Season (Part 2)"), "Season (Part 2)");
        assert_eq!(strip_trailing_year("Short"), "Short");
    }

    #[test]
    fn never_panics_on_multibyte_titles() {
        assert_eq!(strip_trailing_year("英雄éé"), "英雄éé");
        assert_eq!(strip_trailing_year("英雄éé(2020)"), "英雄éé");
        assert_eq!(strip_trailing_year("Ünïcödé 🎬"), "Ünïcödé 🎬");
        assert_eq!(
            strip_trailing_year("アニメ タイトル (2023)"),
            "アニメ タイトル"
        );
    }

    #[test]
    fn handles_short_and_empty_input() {
        assert_eq!(strip_trailing_year(""), "");
        assert_eq!(strip_trailing_year("(2024)"), "");
        assert_eq!(strip_trailing_year("12345"), "12345");
        assert_eq!(strip_trailing_year("123456"), "123456");
    }
    #[test]
    fn season_pack_folder_kept_browsable_only_exact_episode_elsewhere() {
        let html = r#"<html><body>
        <div class="metadata-item"><span class="metadata-label">Audios:</span><span class="metadata-value">Hindi</span></div>
        <div id="episodes">
          <div class="episode-download-item">
            <div class="episode-file-title">Show S01E03 1080p Hindi.mkv</div>
            <span class="badge-size">1.2 GB</span>
            <a href="https://hubcloud.ist/drive/e3">HubCloud</a>
          </div>
          <div class="episode-download-item">
            <div class="episode-file-title">Show S01E04 1080p Hindi.mkv</div>
            <a href="https://hubcloud.ist/drive/e4">HubCloud</a>
          </div>
        </div>
        <div class="download-item">
          <div class="file-title">Show Complete Season 1 1080p Hindi [12GB]</div>
          <span class="badge-size">12 GB</span>
          <a href="https://hubcloud.ist/drive/pack1">HubCloud</a>
          <a href="https://pixeldrain.com/u/pack1">PixelDrain</a>
          <a href="https://hubcloud.ist/drive/pack.zip">Zip</a>
        </div>
        <div class="download-item">
          <div class="file-title">Show Complete Season 2 1080p Hindi [12GB]</div>
          <a href="https://gdflix.io/folder/pack2">GDFlix</a>
        </div>
        </body></html>"#;
        let rels = super::parse_releases(html, 1, 3).unwrap();
        assert_eq!(rels.len(), 2, "{rels:?}");
        let pack = rels
            .iter()
            .find(|r| r.filename.contains("Complete Season"))
            .expect("pack kept");
        assert_eq!(pack.mirrors.len(), 1, "browsable hubcloud only, no zip");
        assert_eq!(pack.size_bytes, None, "pack size is not episode size");
        assert_eq!((pack.season, pack.episode), (Some(1), Some(3)));
        assert!(pack.mirrors[0].label.contains("Complete Season"));
        // Movie request drops packs; exact episode still gated.
        assert!(
            super::parse_releases(html, 0, 0)
                .unwrap()
                .iter()
                .all(|r| !r.filename.contains("Complete"))
        );
    }

    #[test]
    fn test_detect_quality_tokens() {
        use super::detect_quality;
        assert_eq!(
            detect_quality("Inception (2010) 4K UHD BluRay REMUX").as_deref(),
            Some("2160p")
        );
        assert_eq!(
            detect_quality("Movie.2160p.HDR.x265").as_deref(),
            Some("2160p")
        );
        assert_eq!(
            detect_quality("Show.S01E01.FHD.1080p.mkv").as_deref(),
            Some("1080p")
        );
        assert_eq!(
            detect_quality("Video.1080.WEB-DL").as_deref(),
            Some("1080p")
        );
        assert_eq!(detect_quality("Film.720p.HD.x264").as_deref(), Some("720p"));
        assert_eq!(detect_quality("Old.Show.480p.SD").as_deref(), Some("480p"));
        assert_eq!(detect_quality("Unknown.Release.Title"), None);
    }
    #[test]
    fn page_audio_is_not_a_track_on_every_file() {
        let html = r#"<div class="metadata-item"><span class="metadata-label">Audios:</span><span class="metadata-value">Hindi, Japanese</span></div>
        <div class="download-item"><div class="file-title">Show 1080p WEB-DL.mkv</div><a href="https://example.com/file">Direct</a></div>"#;
        let releases = super::parse_releases(html, 0, 0).unwrap();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].language, None);
    }
}
