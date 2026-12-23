use crate::providers::serde_helpers::{
    opt_bool, opt_false_as_none, opt_string, opt_usize_or_string, opt_vec_items_tolerant,
    string_or_number, vec_items_tolerant,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// Every field below is deserialized with a tolerant helper (see
// `providers::serde_helpers`): this API is PHP-style and sends `false`
// for an empty list, numbers for ids/years, and extra unknown fields.
// One wrong-typed field used to fail the WHOLE response —
// `"cast":false` on a cast-less title (2026-12-15, "The Thorn 2026")
// failed the entire title_v2 parse and turned a playable title into a
// dead "Details unavailable" card. `#[serde(default)]` alone only
// covers a MISSING field, never a present-but-wrong-type value.

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiSearchResponse {
    // One bad item must not kill the page: elements parse one at a
    // time, failures are skipped (see serde_helpers).
    #[serde(default, deserialize_with = "vec_items_tolerant")]
    pub data: Vec<DramachiSearchItem>,
    #[serde(default, deserialize_with = "opt_usize_or_string")]
    pub last_page: Option<usize>,
    #[serde(default, deserialize_with = "opt_usize_or_string")]
    pub next_page: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DramachiSearchItem {
    #[serde(deserialize_with = "string_or_number")]
    pub id: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub title: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub thumb: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub year: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub category: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub content: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub date: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiTitleDetailsResponse {
    #[serde(default, deserialize_with = "opt_vec_items_tolerant")]
    pub album: Option<Vec<DramachiAlbumItem>>,
    #[serde(default, deserialize_with = "opt_vec_items_tolerant")]
    pub cast: Option<Vec<DramachiCastMember>>,
    #[serde(default, deserialize_with = "opt_false_as_none")]
    pub seasons: Option<HashMap<String, DramachiSeasonGroup>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiAlbumItem {
    #[serde(default, deserialize_with = "string_or_number")]
    pub id: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub title: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub category: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub content: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub year: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub storyline: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub director: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub genres: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub thumb: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiCastMember {
    #[serde(default, deserialize_with = "string_or_number")]
    pub name: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub role: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiSeasonGroup {
    #[serde(default, deserialize_with = "string_or_number")]
    pub season_name: String,
    #[serde(default, deserialize_with = "opt_vec_items_tolerant")]
    pub versions: Option<Vec<DramachiSeasonVersion>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiSeasonVersion {
    #[serde(default, deserialize_with = "string_or_number")]
    pub version_name: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub rip: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub server: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiEpisodeListResponse {
    #[serde(default, deserialize_with = "opt_vec_items_tolerant")]
    pub episode_list: Option<Vec<DramachiEpisodeItem>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiEpisodeItem {
    #[serde(default, deserialize_with = "string_or_number")]
    pub title: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub rip: Option<String>,
    #[serde(default, deserialize_with = "string_or_number")]
    pub f_title: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub fid: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub disk: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub quality: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub size: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiFileInfoResponse {
    #[serde(
        default,
        rename = "fileInfo",
        deserialize_with = "opt_vec_items_tolerant"
    )]
    pub file_info: Option<Vec<DramachiFileInfo>>,
    #[serde(default, rename = "hostInfo", deserialize_with = "opt_false_as_none")]
    pub host_info: Option<DramachiHostInfo>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiFileInfo {
    #[serde(default, deserialize_with = "opt_string")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub thumbnail: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub rip: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub ext: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub f_title: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub fid: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub size: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub url: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub filename: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub disk: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DramachiHostInfo {
    #[serde(default, deserialize_with = "string_or_number")]
    pub host: String,
    #[serde(default, rename = "isDL", deserialize_with = "opt_bool")]
    pub is_dl: Option<bool>,
}
