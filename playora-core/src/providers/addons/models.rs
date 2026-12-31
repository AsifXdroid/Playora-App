use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AddonResource {
    Simple(String),
    Detailed {
        name: String,
        types: Option<Vec<String>>,
        #[serde(rename = "idPrefixes")]
        id_prefixes: Option<Vec<String>>,
    },
}

impl AddonResource {
    pub fn name(&self) -> &str {
        match self {
            Self::Simple(name) => name.as_str(),
            Self::Detailed { name, .. } => name.as_str(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogExtra {
    #[serde(deserialize_with = "crate::providers::serde_helpers::string_or_number")]
    pub name: String,
    #[serde(rename = "isRequired", default)]
    pub is_required: bool,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::opt_vec_items_tolerant"
    )]
    pub options: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogDefinition {
    #[serde(
        rename = "type",
        deserialize_with = "crate::providers::serde_helpers::string_or_number"
    )]
    pub r#type: String,
    #[serde(deserialize_with = "crate::providers::serde_helpers::string_or_number")]
    pub id: String,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::vec_items_tolerant"
    )]
    pub extra: Vec<CatalogExtra>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddonManifest {
    #[serde(deserialize_with = "crate::providers::serde_helpers::string_or_number")]
    pub id: String,
    #[serde(deserialize_with = "crate::providers::serde_helpers::string_or_number")]
    pub name: String,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub version: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub description: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::vec_items_tolerant"
    )]
    pub resources: Vec<AddonResource>,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::vec_items_tolerant"
    )]
    pub types: Vec<String>,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::vec_items_tolerant"
    )]
    pub catalogs: Vec<CatalogDefinition>,
    #[serde(
        rename = "idPrefixes",
        default,
        deserialize_with = "crate::providers::serde_helpers::vec_items_tolerant"
    )]
    pub id_prefixes: Vec<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub logo: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub background: Option<String>,
}

impl AddonManifest {
    pub fn provides_resource(&self, res_name: &str) -> bool {
        self.resources
            .iter()
            .any(|r| r.name().eq_ignore_ascii_case(res_name))
    }

    pub fn provides_stream(&self) -> bool {
        self.provides_resource("stream")
    }

    pub fn provides_meta(&self) -> bool {
        self.provides_resource("meta")
    }

    pub fn provides_catalog(&self) -> bool {
        self.provides_resource("catalog") || !self.catalogs.is_empty()
    }

    /// All ID prefixes: top-level plus resources[].idPrefixes.
    /// Torrentio declares them ONLY at resource level (top-level
    /// is null), so reading top-level alone dropped "kitsu" and
    /// anime IDs were never asked (2026-12-31).
    pub fn all_id_prefixes(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push = |p: &str| {
            let p = p.trim().to_string();
            if !p.is_empty() && !out.contains(&p) {
                out.push(p);
            }
        };
        for p in &self.id_prefixes {
            push(p);
        }
        for r in &self.resources {
            if let AddonResource::Detailed {
                id_prefixes: Some(prefixes),
                ..
            } = r
            {
                for p in prefixes {
                    push(p);
                }
            }
        }
        out
    }
}

fn de_opt_string_or_number<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct StringOrNumberVisitor;
    impl<'de> serde::de::Visitor<'de> for StringOrNumberVisitor {
        type Value = Option<String>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a string, number, or null")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        // A boolean is not a string: `false` (the PHP-style empty)
        // degrades to absent instead of killing the whole response.
        fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            if v.trim().is_empty() {
                Ok(None)
            } else {
                Ok(Some(v.trim().to_string()))
            }
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            if v.trim().is_empty() {
                Ok(None)
            } else {
                Ok(Some(v.trim().to_string()))
            }
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
    }

    deserializer.deserialize_any(StringOrNumberVisitor)
}

fn de_opt_usize_or_string<'de, D>(deserializer: D) -> Result<Option<usize>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct UsizeOrStringVisitor;
    impl<'de> serde::de::Visitor<'de> for UsizeOrStringVisitor {
        type Value = Option<usize>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a usize, string, or null")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        // `false` (the PHP-style empty) degrades to absent instead of
        // killing the whole response.
        fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v as usize))
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            if v >= 0 {
                Ok(Some(v as usize))
            } else {
                Ok(None)
            }
        }

        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            if v >= 0.0 {
                Ok(Some(v as usize))
            } else {
                Ok(None)
            }
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.trim().parse::<usize>().ok())
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            Ok(v.trim().parse::<usize>().ok())
        }
    }

    deserializer.deserialize_any(UsizeOrStringVisitor)
}

fn de_string_or_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct StringOrVecVisitor;

    impl<'de> serde::de::Visitor<'de> for StringOrVecVisitor {
        type Value = Vec<String>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a string, sequence of strings, or sequence of objects")
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect())
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect())
        }

        fn visit_seq<S>(self, mut seq: S) -> Result<Self::Value, S::Error>
        where
            S: serde::de::SeqAccess<'de>,
        {
            let mut list = Vec::new();
            while let Some(val) = seq.next_element::<serde_json::Value>()? {
                if let Some(s) = val.as_str() {
                    let s_trim = s.trim();
                    if !s_trim.is_empty() {
                        list.push(s_trim.to_string());
                    }
                } else if let Some(name) = val.get("name").and_then(|n| n.as_str()) {
                    let n_trim = name.trim();
                    if !n_trim.is_empty() {
                        list.push(n_trim.to_string());
                    }
                }
            }
            Ok(list)
        }

        fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            deserializer.deserialize_any(self)
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(vec![v.to_string()])
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(vec![v.to_string()])
        }

        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(vec![v.to_string()])
        }

        fn visit_none<E>(self) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(Vec::new())
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(Vec::new())
        }

        // `false` (the PHP-style empty list) degrades to empty instead
        // of killing the whole response.
        fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(Vec::new())
        }
    }

    deserializer.deserialize_any(StringOrVecVisitor)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaItem {
    #[serde(deserialize_with = "crate::providers::serde_helpers::string_or_number")]
    pub id: String,
    #[serde(
        rename = "type",
        default,
        deserialize_with = "crate::providers::serde_helpers::string_or_number"
    )]
    pub r#type: String,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::string_or_number"
    )]
    pub name: String,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub poster: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub cover: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub overview: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub synopsis: Option<String>,
    #[serde(
        rename = "releaseInfo",
        default,
        deserialize_with = "de_opt_string_or_number"
    )]
    pub release_info: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub year: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub released: Option<String>,
    #[serde(
        rename = "imdbRating",
        default,
        deserialize_with = "de_opt_string_or_number"
    )]
    pub imdb_rating: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub rating: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub genres: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub genre: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogResponse {
    #[serde(default)]
    pub metas: Vec<MetaItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaVideo {
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_usize_or_string")]
    pub season: Option<usize>,
    #[serde(default, deserialize_with = "de_opt_usize_or_string")]
    pub episode: Option<usize>,
    #[serde(default, deserialize_with = "de_opt_usize_or_string")]
    pub number: Option<usize>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub released: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub thumbnail: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub overview: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaDetail {
    #[serde(deserialize_with = "crate::providers::serde_helpers::string_or_number")]
    pub id: String,
    #[serde(
        rename = "type",
        default,
        deserialize_with = "crate::providers::serde_helpers::string_or_number"
    )]
    pub r#type: String,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::string_or_number"
    )]
    pub name: String,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub poster: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub cover: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub background: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub logo: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub overview: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub synopsis: Option<String>,
    #[serde(
        rename = "releaseInfo",
        default,
        deserialize_with = "de_opt_string_or_number"
    )]
    pub release_info: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub year: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub released: Option<String>,
    #[serde(
        rename = "imdbRating",
        default,
        deserialize_with = "de_opt_string_or_number"
    )]
    pub imdb_rating: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub rating: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub genres: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub genre: Vec<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub runtime: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub cast: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub stars: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub director: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub directors: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub writer: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_vec")]
    pub writers: Vec<String>,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::vec_items_tolerant"
    )]
    pub videos: Vec<MetaVideo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamBehaviorHints {
    #[serde(rename = "notWebReady", default)]
    pub not_web_ready: bool,
    #[serde(
        default,
        deserialize_with = "crate::providers::serde_helpers::opt_false_as_none"
    )]
    pub headers: Option<HashMap<String, String>>,
    #[serde(rename = "proxyHeaders", default)]
    pub proxy_headers: Option<serde_json::Value>,
    #[serde(
        rename = "videoSize",
        default,
        deserialize_with = "crate::providers::serde_helpers::opt_u64_or_string"
    )]
    pub video_size: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub filename: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamItem {
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_number")]
    pub url: Option<String>,
    /// Torrent info hash (`infoHash` in Stremio streams). Torrentio and
    /// other torrent addons return streams with NO `url` — only this hash
    /// (plus `fileIdx`). Without this field serde discards it and the
    /// stream is dropped before it can become a magnet link.
    #[serde(
        rename = "infoHash",
        default,
        deserialize_with = "de_opt_string_or_number"
    )]
    pub info_hash: Option<String>,
    /// File index inside a multi-file torrent (`fileIdx`). Magnet URIs
    /// cannot carry it, so it is kept for display/diagnostics only;
    /// multi-file torrents open the external app's own file picker.
    #[serde(
        rename = "fileIdx",
        default,
        deserialize_with = "de_opt_usize_or_string"
    )]
    pub file_idx: Option<usize>,
    #[serde(
        rename = "behaviorHints",
        default,
        deserialize_with = "crate::providers::serde_helpers::opt_false_as_none"
    )]
    pub behavior_hints: Option<StreamBehaviorHints>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstalledAddon {
    pub manifest_url: String,
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub enabled: bool,
    #[serde(default)]
    pub provides_catalog: bool,
    #[serde(default)]
    pub provides_meta: bool,
    #[serde(default)]
    pub provides_stream: bool,
    #[serde(default)]
    pub id_prefixes: Vec<String>,
    #[serde(default)]
    pub types: Vec<String>,
}

impl InstalledAddon {
    pub const CINEMETA_MANIFEST: &'static str = "https://v3-cinemeta.strem.io/manifest.json";

    /// One-tap stream-addon preset (Chunk 3). Torrentio is the default
    /// and the only preset: free, no key, live-verified (manifest
    /// v0.0.15). Paid/debrid addons (MediaFusion, Comet) were removed.
    /// Hindi-first Torrentio: same streams, Hindi sorted front
    /// (live-verified 2026-12-31: 36/36 Hindi first on Dune).
    pub const TORRENTIO_MANIFEST: &'static str =
        "https://torrentio.strem.fun/language=hindi/manifest.json";
    pub const PEERFLIX_MANIFEST: &'static str = "https://peerflix.mov/manifest.json";
    /// Meteor: tt/kitsu/anilist/mal/anidb/tvdb, live-verified
    /// 2026-12-31 (1,022 Dune streams, 73 Hindi — 2x Torrentio).
    pub const METEOR_MANIFEST: &'static str =
        "https://meteorfortheweebs.midnightignite.me/manifest.json";
    pub const TORRENTSDB_MANIFEST: &'static str = "https://torrentsdb.com/manifest.json";

    pub fn cinemeta_default() -> Self {
        Self {
            manifest_url: Self::CINEMETA_MANIFEST.to_string(),
            name: "Cinemeta".to_string(),
            version: Some("3.0.14".to_string()),
            description: Some("Official Catalog and Metadata".to_string()),
            enabled: true,
            provides_catalog: true,
            provides_meta: true,
            provides_stream: false,
            id_prefixes: vec!["tt".to_string()],
            types: vec!["movie".to_string(), "series".to_string()],
        }
    }

    /// Free built-in stream addon: Torrentio needs no key and no setup.
    /// Used for the first-run auto-install in `config::load_addons` so
    /// streams work out of the box; the entry is a plain stored addon
    /// afterwards (user can disable/remove it like any other).
    /// `provides_stream` is what the stream aggregator gates on, and the
    /// manifest is fetched live from the URL at query time, so no
    /// manifest fetch is needed to install it.
    pub fn torrentio_default() -> Self {
        Self {
            manifest_url: Self::TORRENTIO_MANIFEST.to_string(),
            name: "Torrentio".to_string(),
            version: None,
            description: Some("Free torrent streams, no key needed.".to_string()),
            enabled: true,
            provides_catalog: false,
            provides_meta: false,
            provides_stream: true,
            id_prefixes: vec!["tt".to_string(), "kitsu".to_string()],
            types: vec!["movie".to_string(), "series".to_string()],
        }
    }

    pub fn meteor_default() -> Self {
        Self {
            manifest_url: Self::METEOR_MANIFEST.to_string(),
            name: "Meteor".to_string(),
            version: None,
            description: Some("Anime + Hindi torrent streams, no key needed.".to_string()),
            enabled: true,
            provides_catalog: false,
            provides_meta: false,
            provides_stream: true,
            id_prefixes: ["tt", "kitsu", "anilist", "mal", "anidb", "tvdb"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            types: vec![
                "movie".to_string(),
                "series".to_string(),
                "anime".to_string(),
            ],
        }
    }

    pub fn torrentsdb_default() -> Self {
        Self {
            manifest_url: Self::TORRENTSDB_MANIFEST.to_string(),
            name: "TorrentsDB".to_string(),
            version: None,
            description: Some("Torrent backup streams, no key needed.".to_string()),
            enabled: true,
            provides_catalog: false,
            provides_meta: false,
            provides_stream: true,
            id_prefixes: vec!["tt".to_string(), "kitsu".to_string()],
            types: vec!["movie".to_string(), "series".to_string()],
        }
    }

    pub fn peerflix_default() -> Self {
        Self {
            manifest_url: Self::PEERFLIX_MANIFEST.to_string(),
            name: "Peerflix".to_string(),
            version: None,
            description: Some("Fast torrent backup, no key needed.".to_string()),
            enabled: true,
            provides_catalog: false,
            provides_meta: false,
            provides_stream: true,
            id_prefixes: vec!["tt".to_string()],
            types: vec!["movie".to_string(), "series".to_string()],
        }
    }

    pub fn is_core(&self) -> bool {
        self.name.eq_ignore_ascii_case("cinemeta")
            || self.manifest_url.to_lowercase().contains("cinemeta")
    }

    pub fn from_manifest(manifest_url: String, manifest: &AddonManifest) -> Self {
        Self {
            // Legacy cleanup: drop any debrid `<provider>=<key>` segment a
            // manifest URL saved before paid/debrid support was removed
            // may still carry, so it can never be sent to an addon again.
            manifest_url: strip_legacy_debrid_segment(&manifest_url),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            description: manifest.description.clone(),
            enabled: true,
            provides_catalog: manifest.provides_catalog(),
            provides_meta: manifest.provides_meta(),
            provides_stream: manifest.provides_stream(),
            id_prefixes: manifest.all_id_prefixes(),
            types: manifest.types.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonCatalogTarget {
    pub label: String,
    pub addon_name: String,
    pub manifest_url: String,
    pub r#type: String,
    pub catalog_id: String,
}

pub fn curated_catalog_presets(addons: &[InstalledAddon]) -> Vec<AddonCatalogTarget> {
    let mut targets = Vec::new();
    let enabled_catalogs: Vec<&InstalledAddon> = addons
        .iter()
        .filter(|a| a.enabled && a.provides_catalog)
        .collect();

    let multi = enabled_catalogs.len() > 1;

    for addon in &enabled_catalogs {
        let suffix = if multi {
            format!(" ({})", addon.name)
        } else {
            String::new()
        };

        let has_movies =
            addon.types.is_empty() || addon.types.iter().any(|t| t.eq_ignore_ascii_case("movie"));
        let has_series =
            addon.types.is_empty() || addon.types.iter().any(|t| t.eq_ignore_ascii_case("series"));

        if has_movies {
            targets.push(AddonCatalogTarget {
                label: format!("Top Movies{suffix}"),
                addon_name: addon.name.clone(),
                manifest_url: addon.manifest_url.clone(),
                r#type: "movie".to_string(),
                catalog_id: "top".to_string(),
            });
        }
        if has_series {
            targets.push(AddonCatalogTarget {
                label: format!("Top Series{suffix}"),
                addon_name: addon.name.clone(),
                manifest_url: addon.manifest_url.clone(),
                r#type: "series".to_string(),
                catalog_id: "top".to_string(),
            });
        }
        if has_movies && addon.is_core() {
            targets.push(AddonCatalogTarget {
                label: format!("Top Rated Movies{suffix}"),
                addon_name: addon.name.clone(),
                manifest_url: addon.manifest_url.clone(),
                r#type: "movie".to_string(),
                catalog_id: "imdbRating".to_string(),
            });
        }
        if has_series && addon.is_core() {
            targets.push(AddonCatalogTarget {
                label: format!("Top Rated Series{suffix}"),
                addon_name: addon.name.clone(),
                manifest_url: addon.manifest_url.clone(),
                r#type: "series".to_string(),
                catalog_id: "imdbRating".to_string(),
            });
        }
        if targets.len() >= 6 {
            break;
        }
    }

    if targets.is_empty() {
        let cinemeta = InstalledAddon::cinemeta_default();
        targets.push(AddonCatalogTarget {
            label: "Top Movies".to_string(),
            addon_name: cinemeta.name.clone(),
            manifest_url: cinemeta.manifest_url.clone(),
            r#type: "movie".to_string(),
            catalog_id: "top".to_string(),
        });
        targets.push(AddonCatalogTarget {
            label: "Top Series".to_string(),
            addon_name: cinemeta.name.clone(),
            manifest_url: cinemeta.manifest_url.clone(),
            r#type: "series".to_string(),
            catalog_id: "top".to_string(),
        });
        targets.push(AddonCatalogTarget {
            label: "Top Rated Movies".to_string(),
            addon_name: cinemeta.name.clone(),
            manifest_url: cinemeta.manifest_url.clone(),
            r#type: "movie".to_string(),
            catalog_id: "imdbRating".to_string(),
        });
        targets.push(AddonCatalogTarget {
            label: "Top Rated Series".to_string(),
            addon_name: cinemeta.name.clone(),
            manifest_url: cinemeta.manifest_url.clone(),
            r#type: "series".to_string(),
            catalog_id: "imdbRating".to_string(),
        });
    }

    targets.truncate(6);
    targets
}

// --- Chunk 3: one-tap addon presets ----------------------------------------
// Torrentio is the only preset: free, no key. Paid/debrid support was
// removed — no debrid keys are accepted, stored, or sent anywhere. The
// only debrid remnant is `strip_legacy_debrid_segment` below, which drops
// a `<provider>=<key>` segment from manifest URLs saved before the
// removal, so an old stored URL can never leak a key to an addon again.

/// A one-tap installable stream addon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddonPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub manifest_url: &'static str,
    /// True when the preset does NOT work out of the box (needs its own
    /// setup): the UI must say so, never present it as ready to play.
    pub needs_setup: bool,
    pub blurb: &'static str,
}

pub const ADDON_PRESETS: &[AddonPreset] = &[
    AddonPreset {
        id: "torrentio",
        name: "Torrentio",
        manifest_url: InstalledAddon::TORRENTIO_MANIFEST,
        needs_setup: false,
        blurb: "Full-length torrent streams.",
    },
    AddonPreset {
        id: "meteor",
        name: "Meteor",
        manifest_url: InstalledAddon::METEOR_MANIFEST,
        needs_setup: false,
        blurb: "Anime + Hindi torrent streams.",
    },
    AddonPreset {
        id: "torrentsdb",
        name: "TorrentsDB",
        manifest_url: InstalledAddon::TORRENTSDB_MANIFEST,
        needs_setup: false,
        blurb: "Torrent backup streams.",
    },
];

pub fn addon_preset(id: &str) -> Option<&'static AddonPreset> {
    ADDON_PRESETS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id.trim()))
}

/// Debrid providers whose `<provider>=<key>` manifest-URL segments are
/// stripped as legacy cleanup. Paid/debrid support was removed; this list
/// exists only so URLs saved before the removal are sanitised on load /
/// install instead of ever being sent to an addon again.
const LEGACY_DEBRID_SEGMENTS: &[&str] = &[
    "realdebrid",
    "alldebrid",
    "debridlink",
    "easydebrid",
    "premiumize",
    "torbox",
    "putio",
    "highway",
    "offcloud",
];

fn is_legacy_debrid_segment(segment: &str) -> bool {
    let Some((key, _)) = segment.split_once('=') else {
        return false;
    };
    LEGACY_DEBRID_SEGMENTS.contains(&key)
}

/// Manifest URL with any legacy `<provider>=<key>` debrid segment removed.
/// No key is ever returned or logged by this function. Apply it wherever
/// addon manifest URLs are loaded or installed — `InstalledAddon::
/// from_manifest` (install path) already does; the load path
/// (`load_addons` in config.rs) should too, so a stored URL is cleaned
/// the moment it is read.
pub fn strip_legacy_debrid_segment(manifest_url: &str) -> String {
    let (scheme, rest) = match manifest_url.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, manifest_url),
    };
    let mut parts: Vec<&str> = rest.split('/').collect();
    parts.retain(|seg| !is_legacy_debrid_segment(seg));
    let cleaned = parts.join("/");
    match scheme {
        Some(scheme) => format!("{scheme}://{cleaned}"),
        None => cleaned,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Same class as the Dramachi `"cast":false` bug (2026-12-15): a
    // Stremio addon sending a wrong-typed field must degrade, not fail
    // the whole meta / manifest.
    #[test]
    fn test_meta_detail_false_fields_parse_as_absent() {
        let raw = r#"{
            "id": "tt1234567",
            "type": "movie",
            "name": "Test",
            "year": false,
            "genres": false,
            "cast": false,
            "videos": false,
            "poster": false
        }"#;
        let detail: MetaDetail = serde_json::from_str(raw).expect("false fields parse");
        assert_eq!(detail.id, "tt1234567");
        assert_eq!(detail.year, None);
        assert!(detail.genres.is_empty());
        assert!(detail.cast.is_empty());
        assert!(detail.videos.is_empty());
        assert_eq!(detail.poster, None);
    }

    #[test]
    fn test_stream_item_false_url_and_hints_parse_as_absent() {
        let raw = r#"{"name": "X", "url": false, "behaviorHints": false}"#;
        let item: StreamItem = serde_json::from_str(raw).expect("false url/hints parse");
        assert_eq!(item.url, None);
        assert_eq!(item.behavior_hints, None);
    }

    #[test]
    fn resource_level_id_prefixes_are_merged() {
        // Torrentio shape: top-level idPrefixes null, resource-level set.
        let raw = r#"{"id":"x","name":"Torrentio","resources":[
            {"name":"stream","types":["movie","series"],"idPrefixes":["tt","kitsu"]}],
            "types":["movie","series"],"catalogs":[],"idPrefixes":null}"#;
        let manifest: AddonManifest = serde_json::from_str(raw).unwrap();
        assert_eq!(manifest.all_id_prefixes(), vec!["tt", "kitsu"]);
        let installed = InstalledAddon::from_manifest(
            InstalledAddon::TORRENTIO_MANIFEST.to_string(),
            &manifest,
        );
        assert_eq!(installed.id_prefixes, vec!["tt", "kitsu"]);
        assert_eq!(
            InstalledAddon::torrentio_default().id_prefixes,
            vec!["tt", "kitsu"]
        );
        assert!(
            InstalledAddon::meteor_default()
                .id_prefixes
                .contains(&"anilist".to_string())
        );
    }

    #[test]
    fn test_manifest_false_lists_parse_as_empty() {
        let raw = r#"{
            "id": "com.example",
            "name": "Example",
            "resources": false,
            "types": false,
            "catalogs": false,
            "idPrefixes": false
        }"#;
        let manifest: AddonManifest =
            serde_json::from_str(raw).expect("false manifest lists parse");
        assert!(manifest.resources.is_empty());
        assert!(manifest.types.is_empty());
        assert!(manifest.catalogs.is_empty());
        assert!(manifest.id_prefixes.is_empty());
    }
}
