use super::models::{AddonManifest, MetaDetail, MetaItem, StreamItem};
use reqwest::Client;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct AddonClient {
    http: Client,
}

impl Default for AddonClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AddonClient {
    pub fn new() -> Self {
        let http = crate::net::http_client_builder()
            .timeout(Duration::from_secs(12))
            .connect_timeout(Duration::from_secs(8))
            .user_agent("Playora/1.0 (Addon-Client)")
            .build()
            .unwrap_or_default();
        Self { http }
    }

    pub fn normalize_manifest_url(raw: &str) -> String {
        let mut url = raw.trim().to_string();
        if url.starts_with("stremio://") {
            url = format!("https://{}", &url["stremio://".len()..]);
        } else if !crate::net::is_http_url(&url) {
            url = format!("https://{url}");
        }
        let (base, suffix) = match url.find(['?', '#']) {
            Some(idx) => (&url[..idx], &url[idx..]),
            None => (url.as_str(), ""),
        };
        if !base.ends_with("/manifest.json") {
            let trimmed_base = base.trim_end_matches('/');
            url = format!("{trimmed_base}/manifest.json{suffix}");
        }
        url
    }

    pub fn base_addon_url(manifest_url: &str) -> String {
        let normalized = Self::normalize_manifest_url(manifest_url);
        if let Some(pos) = normalized.rfind("/manifest.json") {
            normalized[..pos].to_string()
        } else {
            normalized.trim_end_matches('/').to_string()
        }
    }

    pub async fn fetch_manifest(&self, manifest_url: &str) -> Result<AddonManifest, String> {
        let url = Self::normalize_manifest_url(manifest_url);
        let url_clone = url.clone();
        if let Ok(Some(manifest)) = tokio::task::spawn_blocking(move || {
            crate::cache::get_addon_manifest_cache_typed(&url_clone)
        })
        .await
        {
            if !manifest.name.trim().is_empty() {
                return Ok(manifest);
            }
        }

        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Failed to reach manifest: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("Manifest returned HTTP {}", resp.status()));
        }

        let manifest: AddonManifest = resp
            .json()
            .await
            .map_err(|e| format!("Failed to parse manifest JSON: {e}"))?;

        if manifest.name.trim().is_empty() {
            return Err("Addon manifest missing valid name".to_string());
        }

        let url_clone = url.clone();
        let manifest_clone = manifest.clone();
        tokio::task::spawn_blocking(move || {
            crate::cache::set_addon_manifest_cache_typed(&url_clone, &manifest_clone);
        });

        Ok(manifest)
    }

    pub async fn fetch_catalog_search(
        &self,
        base_url: &str,
        r#type: &str,
        catalog_id: &str,
        query: &str,
    ) -> Result<Vec<MetaItem>, String> {
        let encoded_query =
            percent_encoding::utf8_percent_encode(query.trim(), percent_encoding::NON_ALPHANUMERIC)
                .to_string();

        let endpoint =
            format!("{base_url}/catalog/{type}/{catalog_id}/search={encoded_query}.json");
        let resp = self
            .http
            .get(&endpoint)
            .send()
            .await
            .map_err(|e| format!("Catalog search request failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("Catalog returned HTTP {}", resp.status()));
        }

        let raw: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("Invalid catalog response JSON: {e}"))?;

        parse_catalog_metas(raw)
    }

    pub async fn fetch_catalog(
        &self,
        base_url: &str,
        r#type: &str,
        catalog_id: &str,
        extra: Option<&str>,
    ) -> Result<Vec<MetaItem>, String> {
        let endpoint = if let Some(ext) = extra.filter(|s| !s.trim().is_empty()) {
            format!("{base_url}/catalog/{type}/{catalog_id}/{ext}.json")
        } else {
            format!("{base_url}/catalog/{type}/{catalog_id}.json")
        };
        let resp = self
            .http
            .get(&endpoint)
            .send()
            .await
            .map_err(|e| format!("Catalog request failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("Catalog returned HTTP {}", resp.status()));
        }

        let raw: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("Invalid catalog response JSON: {e}"))?;

        parse_catalog_metas(raw)
    }

    pub async fn fetch_meta(
        &self,
        base_url: &str,
        r#type: &str,
        id: &str,
    ) -> Result<MetaDetail, String> {
        let endpoint = format!("{base_url}/meta/{type}/{id}.json");
        let resp = self
            .http
            .get(&endpoint)
            .send()
            .await
            .map_err(|e| format!("Metadata request failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("Metadata returned HTTP {}", resp.status()));
        }

        let raw: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("Invalid metadata response JSON: {e}"))?;

        let meta_target = if let Some(m) = raw.get("meta").filter(|m| m.is_object()) {
            m.clone()
        } else {
            raw
        };

        let detail: MetaDetail = serde_json::from_value(meta_target)
            .map_err(|e| format!("Invalid metadata detail format: {e}"))?;

        Ok(detail)
    }

    pub async fn fetch_streams(
        &self,
        base_url: &str,
        r#type: &str,
        id: &str,
    ) -> Result<Vec<StreamItem>, String> {
        let endpoint = format!("{base_url}/stream/{type}/{id}.json");
        let resp = self
            .http
            .get(&endpoint)
            .send()
            .await
            .map_err(|e| format!("Streams request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let retry_after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(ra) = retry_after {
                return Err(format!("Streams returned HTTP {status} (retry-after={ra})"));
            }
            return Err(format!("Streams returned HTTP {status}"));
        }

        let mut raw: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("Invalid streams response JSON: {e}"))?;

        if let Some(val) = raw.get_mut("streams").map(serde_json::Value::take) {
            parse_stream_items(val)
        } else if raw.is_array() {
            parse_stream_items(raw)
        } else {
            // Missing streams key = gateway/error envelope,
            // CouldntCheck — never proven-empty (§1).
            Err("streams response missing streams key".to_string())
        }
    }
}

/// One bad stream must not kill all streams: stream items parse one
/// at a time, failures are skipped (see serde_helpers).
fn parse_stream_items(val: serde_json::Value) -> Result<Vec<StreamItem>, String> {
    let serde_json::Value::Array(items) = val else {
        return Err("Failed to parse streams: expected an array".to_string());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match serde_json::from_value::<StreamItem>(item) {
            Ok(s) => out.push(s),
            Err(e) => log::warn!("skipping unparseable stream item: {e}"),
        }
    }
    Ok(out)
}

fn parse_catalog_metas(mut raw: serde_json::Value) -> Result<Vec<MetaItem>, String> {
    // One bad item must not kill the whole page: metas parse one at a
    // time, failures are skipped (see serde_helpers). Items without an
    // id are dropped too — they can never be opened.
    let arr = if let Some(val) = raw.get_mut("metas").map(serde_json::Value::take) {
        val
    } else if let Some(val) = raw.get_mut("items").map(serde_json::Value::take) {
        val
    } else if let Some(val) = raw.get_mut("results").map(serde_json::Value::take) {
        val
    } else if raw.is_array() {
        raw
    } else {
        return Err("catalog response missing metas key".to_string());
    };
    let serde_json::Value::Array(items) = arr else {
        return Err("Failed to parse metas: expected an array".to_string());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match serde_json::from_value::<MetaItem>(item) {
            Ok(m) => {
                if !m.id.trim().is_empty() {
                    out.push(m);
                }
            }
            Err(e) => log::warn!("skipping unparseable catalog meta: {e}"),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_catalog_metas_skips_bad_item() {
        let raw = serde_json::json!({
            "metas": [
                {"id": "tt1", "type": "movie", "name": "Good"},
                "junk",
                {"type": "movie", "name": "No id"},
                {"id": "tt2", "type": "series", "name": "Also good", "poster": false}
            ]
        });
        let items = parse_catalog_metas(raw).expect("parse metas");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "tt1");
        assert_eq!(items[1].id, "tt2");
        assert_eq!(items[1].poster, None);
    }

    #[test]
    fn test_parse_stream_items_skips_bad_item() {
        let raw = serde_json::json!([
            {"name": "Good", "url": "https://example.com/a.mp4"},
            42,
            {"name": "No url", "url": false}
        ]);
        let items = parse_stream_items(raw).expect("parse streams");
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0].url.as_deref(),
            Some("https://example.com/a.mp4")
        );
        assert_eq!(items[1].url, None);
    }
}
