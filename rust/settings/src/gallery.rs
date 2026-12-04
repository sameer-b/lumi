//! Local gallery organization, separate from portable Faces and panel state.

use crate::{SettingsError, SettingsRead, SettingsStore};
use serde_json::{Value, json};
use std::path::PathBuf;

pub struct GalleryStore {
    store: SettingsStore,
}

/// Unicode-compatible search folding shared by the desktop gallery.
#[must_use]
pub fn search_key(text: &str) -> String {
    crate::casefold::fold(text)
}
impl GalleryStore {
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            store: SettingsStore::new(path),
        }
    }

    /// # Errors
    /// Returns storage errors, preserving unsupported future schemas.
    pub fn read(&self) -> Result<SettingsRead, SettingsError> {
        self.store.read_or_create(&json!({}), normalize)
    }

    /// # Errors
    /// Returns invalid Face identifier, capacity, or persistence errors.
    pub fn set_favorite(&self, id: &str, enabled: bool) -> Result<Value, SettingsError> {
        identifier(id)?;
        self.store.update(&json!({}), normalize, |mut value| {
            let favorites = value["favorites"]
                .as_array_mut()
                .ok_or_else(|| "Invalid gallery organization.".to_owned())?;
            favorites.retain(|key| key != id);
            if enabled {
                favorites.push(json!(id));
            }
            Ok(value)
        })
    }

    /// # Errors
    /// Returns invalid tags, Face identifier, capacity, or persistence errors.
    pub fn set_tags(&self, id: &str, tags: &Value) -> Result<Value, SettingsError> {
        identifier(id)?;
        let tags = normalize_tags(tags)?;
        self.store.update(&json!({}), normalize, |mut value| {
            let map = value["tags"]
                .as_object_mut()
                .ok_or_else(|| "Invalid gallery organization.".to_owned())?;
            if tags.as_array().is_some_and(Vec::is_empty) {
                map.remove(id);
            } else {
                map.insert(id.into(), tags);
            }
            Ok(value)
        })
    }
}

/// # Errors
/// Rejects malformed tags, more than eight tags, and long/nonprintable labels.
pub fn normalize_tags(value: &Value) -> Result<Value, SettingsError> {
    let tags = value
        .as_array()
        .filter(|tags| tags.len() <= 8)
        .ok_or_else(|| invalid("Use at most eight tags."))?;
    let mut normalized = Vec::new();
    for tag in tags {
        let tag = tag.as_str().ok_or_else(|| invalid("Tags must be text."))?;
        let tag =
            crate::casefold::fold(tag.trim_matches(|ch: char| {
                ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch)
            }));
        if tag.is_empty() {
            continue;
        }
        if tag.chars().count() > 24
            || !tag.chars().all(crate::printable::is_printable)
            || tag.contains(',')
        {
            return Err(invalid(
                "Tags need 1–24 printable characters without commas.",
            ));
        }
        let tag = Value::String(tag);
        if !normalized.contains(&tag) {
            normalized.push(tag);
        }
    }
    Ok(Value::Array(normalized))
}

/// # Errors
/// Rejects malformed, oversized, or unsupported gallery organization.
pub fn normalize(value: &Value) -> Result<Value, SettingsError> {
    let mut result = value
        .as_object()
        .cloned()
        .ok_or_else(|| invalid("Invalid gallery organization."))?;
    let empty_array = json!([]);
    let empty_map = json!({});
    let favorites = value.get("favorites").unwrap_or(&empty_array).as_array();
    let tags = value.get("tags").unwrap_or(&empty_map).as_object();
    let (Some(favorites), Some(tags)) = (favorites, tags) else {
        return Err(invalid("Gallery organization supports at most 500 Faces."));
    };
    if favorites.len() > 500 || tags.len() > 500 {
        return Err(invalid("Gallery organization supports at most 500 Faces."));
    }
    let mut unique = Vec::new();
    for id in favorites {
        identifier(
            id.as_str()
                .ok_or_else(|| invalid("Choose a valid gallery Face identifier."))?,
        )?;
        if !unique.contains(id) {
            unique.push(id.clone());
        }
    }
    let mut labels = serde_json::Map::new();
    for (id, tags) in tags {
        identifier(id)?;
        labels.insert(id.clone(), normalize_tags(tags)?);
    }
    result.insert("schema_version".into(), json!(1));
    result.insert("favorites".into(), Value::Array(unique));
    result.insert("tags".into(), Value::Object(labels));
    let result = Value::Object(result);
    // Match the reference's ensure_ascii storage budget, including JSON's
    // default separator spaces. Unicode labels must not bypass the byte cap.
    if ascii_json_size(&result) > 256 * 1024 {
        return Err(invalid("Gallery organization exceeds its storage budget."));
    }
    Ok(result)
}

fn identifier(id: &str) -> Result<(), SettingsError> {
    if id.is_empty()
        || id.chars().count() > 128
        || !id.chars().all(crate::printable::is_printable)
        || !(id.starts_with("builtin:") || id.starts_with("user:"))
    {
        return Err(invalid("Choose a valid gallery Face identifier."));
    }
    Ok(())
}

fn ascii_string_size(text: &str) -> usize {
    2 + text
        .chars()
        .map(|ch| match ch {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            '\0'..='\u{1f}' => 6,
            '\u{20}'..='\u{7e}' => 1,
            _ => ch.len_utf16() * 6,
        })
        .sum::<usize>()
}
fn ascii_json_size(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(true) => 4,
        Value::Bool(false) => 5,
        Value::Number(number) => {
            // Rust's debug float formatter uses the same fixed/scientific
            // magnitude boundaries as Python repr; JSON's formatter does not.
            let text = if let Some(number) = number.as_f64().filter(|_| number.is_f64()) {
                format!("{number:?}")
            } else {
                number.to_string()
            };
            let Some((base, exponent)) = text.split_once('e') else {
                return text.len();
            };
            let digits = exponent.trim_start_matches(['+', '-']).len();
            base.len() + 1 + 1 + digits.max(2)
        }
        Value::String(text) => ascii_string_size(text),
        Value::Array(items) => {
            2 + items.iter().map(ascii_json_size).sum::<usize>() + items.len().saturating_sub(1) * 2
        }
        Value::Object(items) => {
            2 + items
                .iter()
                .map(|(key, value)| ascii_string_size(key) + 2 + ascii_json_size(value))
                .sum::<usize>()
                + items.len().saturating_sub(1) * 2
        }
    }
}
fn invalid(message: &str) -> SettingsError {
    SettingsError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_number_storage_sizes_match_reference_json() {
        let cases: Vec<(Value, usize)> =
            serde_json::from_str(include_str!("../fixtures/json-number-lengths.json")).unwrap();
        for (value, expected) in cases {
            assert_eq!(ascii_json_size(&value), expected, "{value}");
        }
    }

    #[test]
    fn normalization_matches_captured_python_gallery_fixtures() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/gallery-normalization.json")).unwrap();
        for (index, case) in cases.into_iter().enumerate() {
            let result = normalize(&case["input"]);
            if case["error"] == true {
                assert!(result.is_err(), "case {index}");
            } else {
                assert_eq!(result.unwrap(), case["expected"], "case {index}");
            }
        }
    }

    #[test]
    fn normalization_matches_reference_unicode_and_ordering() {
        assert_eq!(
            normalize_tags(&json!([
                " Straße ",
                "STRASSE",
                "Σς",
                "ΣΣ",
                "İ",
                "K",
                "ﬀ",
                " "
            ]))
            .unwrap(),
            json!(["strasse", "σσ", "i\u{307}", "k", "ff"])
        );
        assert_eq!(
            normalize_tags(&json!(["Ꭰ", "ꭰ", "\u{1c}RGB\u{1f}"])).unwrap(),
            json!(["Ꭰ", "rgb"])
        );
        assert!(normalize_tags(&json!(["x,y"])).is_err());
        assert!(normalize_tags(&json!(["ß".repeat(13)])).is_err());
        assert!(normalize_tags(&json!(["a\u{a0}b"])).is_err());
        let value = normalize(&json!({"favorites":["user:one","builtin:two","user:one"],"tags":{"user:one":["RGB"]},"extension":true})).unwrap();
        assert_eq!(value["favorites"], json!(["user:one", "builtin:two"]));
        assert_eq!(value["tags"]["user:one"], json!(["rgb"]));
        assert_eq!(value["extension"], true);
        assert_eq!(ascii_json_size(&json!({"😀":"é","x":[true,null,1e-7]})), 52);
    }

    #[test]
    fn face_count_and_ascii_storage_budgets_match_reference_limits() {
        let favorites: Vec<_> = (0..500).map(|index| format!("user:{index}")).collect();
        let value = json!({"favorites":favorites});
        assert!(normalize(&value).is_ok());
        let mut too_many = value.clone();
        too_many["favorites"]
            .as_array_mut()
            .unwrap()
            .push(json!("user:extra"));
        assert!(normalize(&too_many).is_err());
        assert!(normalize(&json!({"extension":"é".repeat(50_000)})).is_err());
        assert_eq!(ascii_string_size("\u{7f}"), 8);
        assert!(normalize(&json!({"favorites":["user:bad\n"]})).is_err());
    }

    #[test]
    fn updates_preserve_organization_and_guard_future_schemas() {
        let root = std::env::temp_dir().join(format!(
            "lumi-gallery-{}-{}",
            std::process::id(),
            crate::NEXT_TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let path = root.join("gallery.json");
        let store = GalleryStore::new(&path);
        store.set_favorite("builtin:clock", true).unwrap();
        store
            .set_tags("builtin:clock", &json!(["Minimal", "CLOCK"]))
            .unwrap();
        let value = store.set_favorite("user:new", true).unwrap();
        assert_eq!(value["tags"]["builtin:clock"], json!(["minimal", "clock"]));
        let value = store.set_favorite("builtin:clock", true).unwrap();
        assert_eq!(value["favorites"], json!(["user:new", "builtin:clock"]));
        store.set_tags("builtin:clock", &json!([])).unwrap();
        assert_eq!(store.read().unwrap().value["tags"], json!({}));
        std::fs::write(&path, b"{\"schema_version\":2}").unwrap();
        assert!(matches!(
            store.set_favorite("user:new", false),
            Err(SettingsError::UnsupportedSchema(2))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"schema_version\":2}");
        std::fs::remove_dir_all(root).unwrap();
    }
}
