//! Tolerant JSON deserializers for provider wire models.
//!
//! Several of these APIs are PHP-style: an empty list arrives as JSON
//! `false` instead of `[]`, ids arrive as numbers instead of strings,
//! and so on. A single such field used to fail the WHOLE response
//! (serde stops at the first type error), turning a playable title
//! into a dead "Details unavailable" card — Dramachi's `"cast":false`
//! did exactly that (2026-12-15, "The Thorn 2026": the API sends no
//! cast as `false`, our `Option<Vec<..>>` with only `#[serde(default)]`
//! rejected it, and the whole title_v2 parse failed). Every helper
//! here degrades a wrong-typed value to the empty/absent equivalent
//! instead of erroring, so one odd field can never kill a response.
//!
//! All deserialization in this crate is JSON (reqwest `.json()` and
//! `serde_json::from_str` / `from_value`), so the helpers go through
//! `serde_json::Value` — simple and exact for this codebase, no
//! format-agnostic visitor gymnastics.

use serde::{Deserialize, Deserializer};

/// `Option<T>`: JSON `null` or any boolean becomes `None`; anything
/// else deserializes as `T`. Covers `Option<Vec<..>>`,
/// `Option<HashMap<..>>` and `Option<struct>` fields alike — the
/// `false`-for-empty case and the `false`-for-absent case in one.
pub fn opt_false_as_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    match value {
        None => Ok(None),
        Some(serde_json::Value::Bool(_)) => Ok(None),
        Some(v) => T::deserialize(v)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

/// Required `Vec<T>`: JSON `null` or any boolean becomes an empty vec;
/// anything else deserializes as the vec.
pub fn vec_false_as_empty<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(opt_false_as_none(deserializer)?.unwrap_or_default())
}

/// Required `Vec<T>`, parsed one element at a time: an element that
/// fails to parse is skipped (with a warning) instead of failing the
/// whole list. JSON `null` / any boolean becomes an empty vec. Use
/// for list responses, where one bad item must never kill the page.
pub fn vec_items_tolerant<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    let Some(serde_json::Value::Array(arr)) = value else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        match T::deserialize(item) {
            Ok(v) => out.push(v),
            Err(e) => log::warn!("skipping unparseable list item: {e}"),
        }
    }
    Ok(out)
}

/// `Option<Vec<T>>`, parsed one element at a time: JSON `null` or any
/// boolean becomes `None`; an array element that fails to parse is
/// skipped instead of failing the whole response.
pub fn opt_vec_items_tolerant<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    match value {
        None => Ok(None),
        Some(serde_json::Value::Bool(_)) => Ok(None),
        Some(serde_json::Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                match T::deserialize(item) {
                    Ok(v) => out.push(v),
                    Err(e) => log::warn!("skipping unparseable list item: {e}"),
                }
            }
            Ok(Some(out))
        }
        Some(_) => Ok(None),
    }
}

/// `Option<String>`: JSON `null` or a boolean becomes `None`; a string
/// stays a string; a number becomes its string form (`2026` → `"2026"`).
/// Anything else (array / object) becomes `None` — garbage in one
/// field must not kill the response.
pub fn opt_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        None => None,
        Some(serde_json::Value::String(s)) => Some(s),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        Some(_) => None,
    })
}

/// Required `String`: a string stays a string; a number becomes its
/// string form; `null`, a boolean, or anything else becomes `""`.
/// Never errors — a wrong-typed id/title must degrade, not kill the
/// whole response.
pub fn string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        None => String::new(),
        Some(serde_json::Value::String(s)) => s,
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(_) => String::new(),
    })
}

/// `Option<u64>`: JSON `null` or a boolean becomes `None`; a number
/// becomes the value (negative numbers become `None`); a numeric
/// string parses (`"42"` → `Some(42)`, anything else → `None`).
pub fn opt_u64_or_string<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        None => None,
        Some(serde_json::Value::Number(n)) => n.as_u64(),
        Some(serde_json::Value::String(s)) => s.trim().parse::<u64>().ok(),
        Some(_) => None,
    })
}

/// `Option<usize>`: JSON `null` or a boolean becomes `None`; a number
/// becomes the value (negative numbers become `None`); a numeric
/// string parses (`"42"` → `Some(42)`, anything else → `None`).
pub fn opt_usize_or_string<'de, D>(deserializer: D) -> Result<Option<usize>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        None => None,
        Some(serde_json::Value::Number(n)) => n.as_u64().map(|v| v as usize),
        Some(serde_json::Value::String(s)) => s.trim().parse::<usize>().ok(),
        Some(_) => None,
    })
}

/// Required `u64`: a number stays a number; a numeric string parses.
/// Anything else errors — an id that is neither is not a usable id,
/// and the caller parses per-item where one bad item must not kill
/// the page (see the CircleFTP parser).
pub fn u64_or_string<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::Number(n) => n.as_u64().ok_or_else(|| {
            serde::de::Error::invalid_type(
                serde::de::Unexpected::Other("non-u64 number"),
                &"a u64 or numeric string",
            )
        }),
        serde_json::Value::String(s) => s.trim().parse::<u64>().map_err(|_| {
            serde::de::Error::invalid_type(
                serde::de::Unexpected::Str(&s),
                &"a u64 or numeric string",
            )
        }),
        other => Err(serde::de::Error::invalid_type(
            match other {
                serde_json::Value::Bool(b) => serde::de::Unexpected::Bool(b),
                serde_json::Value::Null => serde::de::Unexpected::Unit,
                _ => serde::de::Unexpected::Other("non-numeric value"),
            },
            &"a u64 or numeric string",
        )),
    }
}

/// `Option<bool>`: JSON `null` becomes `None`; a boolean stays a
/// boolean; `0`/`1` and `"true"`/`"false"`/`"1"`/`"0"` coerce.
/// Anything else becomes `None`.
pub fn opt_bool<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        None => None,
        Some(serde_json::Value::Bool(b)) => Some(b),
        Some(serde_json::Value::Number(n)) => n.as_u64().map(|v| v != 0),
        Some(serde_json::Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        Some(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    struct OptVec {
        #[serde(default, deserialize_with = "opt_false_as_none")]
        items: Option<Vec<String>>,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct ReqVec {
        #[serde(default, deserialize_with = "vec_false_as_empty")]
        items: Vec<String>,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Strings {
        #[serde(default, deserialize_with = "opt_string")]
        opt: Option<String>,
        #[serde(default, deserialize_with = "string_or_number")]
        req: String,
    }

    #[test]
    fn opt_false_as_none_tolerates_false_null_and_array() {
        assert_eq!(
            serde_json::from_str::<OptVec>(r#"{"items": false}"#).unwrap(),
            OptVec { items: None }
        );
        assert_eq!(
            serde_json::from_str::<OptVec>(r#"{"items": null}"#).unwrap(),
            OptVec { items: None }
        );
        assert_eq!(
            serde_json::from_str::<OptVec>(r#"{"items": ["a"]}"#).unwrap(),
            OptVec {
                items: Some(vec!["a".to_string()])
            }
        );
        assert_eq!(
            serde_json::from_str::<OptVec>(r#"{}"#).unwrap(),
            OptVec { items: None }
        );
    }

    #[test]
    fn vec_false_as_empty_tolerates_false_null_and_array() {
        assert_eq!(
            serde_json::from_str::<ReqVec>(r#"{"items": false}"#).unwrap(),
            ReqVec { items: vec![] }
        );
        assert_eq!(
            serde_json::from_str::<ReqVec>(r#"{"items": ["a", "b"]}"#).unwrap(),
            ReqVec {
                items: vec!["a".to_string(), "b".to_string()]
            }
        );
    }

    #[test]
    fn string_helpers_coerce_numbers_and_booleans() {
        let v = serde_json::from_str::<Strings>(r#"{"opt": 2026, "req": 77351}"#).unwrap();
        assert_eq!(v.opt.as_deref(), Some("2026"));
        assert_eq!(v.req, "77351");
        let v = serde_json::from_str::<Strings>(r#"{"opt": false, "req": null}"#).unwrap();
        assert_eq!(v.opt, None);
        assert_eq!(v.req, "");
        let v = serde_json::from_str::<Strings>(r#"{"opt": "hi", "req": "x"}"#).unwrap();
        assert_eq!(v.opt.as_deref(), Some("hi"));
        assert_eq!(v.req, "x");
    }
}
