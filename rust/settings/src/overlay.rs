//! Existing overlay.json normalization and transactional selection updates.

use crate::{CURRENT_SCHEMA, SettingsError, SettingsRead, SettingsStore};
use lumi_face_core::{FaceDocument, FaceError};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

const STAT_KEYS: [&str; 3] = ["cpu.freq", "cpu.temp", "gpu.temp"];

pub struct OverlayStore {
    store: SettingsStore,
    initial: Value,
    selection_path: PathBuf,
}

impl OverlayStore {
    /// Construct a store using the qualified installation's public first-run profile.
    ///
    /// # Errors
    /// Returns an error if the embedded profile cannot be decoded or validated.
    pub fn new(path: impl Into<PathBuf>) -> Result<Self, SettingsError> {
        let selection_path = path.into();
        let initial: Value = serde_json::from_str(include_str!("../fixtures/initial-overlay.json"))
            .map_err(|error| SettingsError::Invalid(error.to_string()))?;
        Ok(Self {
            store: SettingsStore::new(selection_path.clone()),
            initial: normalize_config(&initial)?,
            selection_path,
        })
    }

    fn default_value(&self) -> Value {
        // Existing corrupt files retain the historical clock fallback. The
        // personalized default applies only to a genuinely absent selection.
        if std::fs::symlink_metadata(&self.selection_path).is_ok() {
            json!({"enabled":true, "layout":"clock"})
        } else {
            self.initial.clone()
        }
    }

    /// Load/create a compatible selection without repairing corrupt/newer files.
    ///
    /// # Errors
    /// Returns validation, unsupported-format, or storage errors.
    pub fn read(&self) -> Result<SettingsRead, SettingsError> {
        self.store
            .read_or_create(&self.default_value(), normalize_config)
    }

    /// Persist a complete overlay configuration after validation.
    ///
    /// # Errors
    /// Returns validation, unsupported-format, or storage errors.
    pub fn write(&self, value: &Value) -> Result<(), SettingsError> {
        self.store.write(value, normalize_config, false)
    }

    /// Commit a prepared overlay only if no other client edited its source.
    ///
    /// # Errors
    /// Rejects stale drafts, invalid settings, or persistence failures.
    pub fn replace_if_unchanged(
        &self,
        expected: &Value,
        replacement: &Value,
    ) -> Result<Value, SettingsError> {
        let expected = normalize_config(expected)?;
        let replacement = normalize_config(replacement)?;
        self.update(|current| {
            if current != expected {
                return Err(
                    "Overlay settings changed in another client; reload before applying.".into(),
                );
            }
            Ok(replacement)
        })
    }

    fn update(
        &self,
        change: impl FnOnce(Value) -> Result<Value, String>,
    ) -> Result<Value, SettingsError> {
        self.store
            .update(&self.default_value(), normalize_config, change)
    }

    /// Change only the enabled field, retaining concurrent styling/selection changes.
    ///
    /// # Errors
    /// Returns storage or validation errors.
    pub fn set_enabled(&self, enabled: bool) -> Result<Value, SettingsError> {
        self.update(|mut value| {
            value["enabled"] = json!(enabled);
            Ok(value)
        })
    }

    /// Select a layout without discarding concurrent sensor or Face edits.
    ///
    /// # Errors
    /// Rejects empty identifiers, an unselected Face, or storage errors.
    pub fn set_layout(&self, layout: &str) -> Result<Value, SettingsError> {
        if layout.is_empty() {
            return Err(SettingsError::Invalid("Layout cannot be empty.".into()));
        }
        self.update(|mut value| {
            if layout == "face" && value["face"].as_str().is_none_or(str::is_empty) {
                return Err("Choose a face from the Faces gallery first.".into());
            }
            value["layout"] = json!(layout);
            Ok(value)
        })
    }

    /// Select conservative or automatic transfer timing without replacing other settings.
    ///
    /// # Errors
    /// Returns validation or storage errors.
    pub fn set_transfer_mode(&self, mode: &str) -> Result<Value, SettingsError> {
        if !matches!(mode, "auto" | "conservative") {
            return Err(SettingsError::Invalid(
                "Transfer mode must be auto or conservative.".into(),
            ));
        }
        self.update(|mut value| {
            value["transfer_mode"] = json!(mode);
            Ok(value)
        })
    }

    /// Merge individual readout fields without overwriting another client's edits.
    ///
    /// # Errors
    /// Returns validation or storage errors.
    pub fn set_stats(&self, changes: &Map<String, Value>) -> Result<Value, SettingsError> {
        self.update(|mut value| {
            let stats = value["stats"]
                .as_object_mut()
                .ok_or("Invalid overlay stats.")?;
            for (key, change) in changes {
                let merged = match (
                    stats.get(key).and_then(Value::as_object),
                    change.as_object(),
                ) {
                    (Some(previous), Some(change)) => {
                        let mut result = previous.clone();
                        result.extend(change.clone());
                        Value::Object(result)
                    }
                    _ => change.clone(),
                };
                stats.insert(key.clone(), merged);
            }
            Ok(value)
        })
    }

    /// Remove saved editing options while retaining the active panel snapshot.
    ///
    /// # Errors
    /// Returns storage or validation errors.
    pub fn forget_face_options(&self, face_id: &str) -> Result<Value, SettingsError> {
        self.update(|mut value| {
            if let Some(options) = value.get_mut("face_options").and_then(Value::as_object_mut) {
                options.remove(face_id);
            }
            Ok(value)
        })
    }

    /// Commit/restore only Face fields after panel I/O, preserving unrelated edits.
    ///
    /// # Errors
    /// Returns validation, unsupported-format, or storage errors.
    pub fn save_face_selection(
        &self,
        selection: &Value,
        face_id: &str,
    ) -> Result<Value, SettingsError> {
        let clean = normalize_config(selection)?;
        self.update(|mut value| {
            value["enabled"] = clean["enabled"].clone();
            value["layout"] = clean["layout"].clone();
            let config = value
                .as_object_mut()
                .ok_or("Overlay settings must be an object.")?;
            if let Some(face) = clean.get("face") {
                config.insert("face".into(), face.clone());
            } else {
                config.remove("face");
            }
            let mut options = config
                .get("face_options")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(chosen) = selection
                .get("face_options")
                .and_then(Value::as_object)
                .and_then(|options| options.get(face_id))
            {
                options.insert(face_id.into(), chosen.clone());
            } else {
                options.remove(face_id);
            }
            config.insert("face_options".into(), Value::Object(options));
            Ok(value)
        })
    }
}

/// Normalize the Python overlay format while retaining extension/custom-layout fields.
///
/// # Errors
/// Returns validation errors or protected errors for newer embedded Face formats.
pub fn normalize_config(user: &Value) -> Result<Value, SettingsError> {
    let user = user
        .as_object()
        .ok_or_else(|| SettingsError::Invalid("Overlay settings must be an object.".into()))?;
    let mut config = Map::from_iter([
        ("enabled".into(), json!(true)),
        ("layout".into(), json!("clock")),
    ]);
    config.extend(user.clone());
    config.insert("schema_version".into(), json!(CURRENT_SCHEMA));
    config.insert("enabled".into(), json!(truthy(&config["enabled"])));
    if !matches!(
        config
            .get("transfer_mode")
            .and_then(Value::as_str)
            .unwrap_or("auto"),
        "auto" | "conservative"
    ) || config
        .get("transfer_mode")
        .is_some_and(|mode| !mode.is_string())
    {
        return Err(SettingsError::Invalid(
            "Transfer mode must be auto or conservative.".into(),
        ));
    }
    let layout = user
        .get("layout")
        .filter(|value| truthy(value))
        .or_else(|| user.get("preset").filter(|value| truthy(value)))
        .and_then(Value::as_str)
        .filter(|layout| !layout.is_empty())
        .unwrap_or("clock");
    config.insert("layout".into(), json!(layout));
    config.insert("preset".into(), json!(layout));
    let stats = stat_settings(user);
    config.insert("stats".into(), Value::Object(stats));
    if let Some(saved) = config.get("face") {
        let object = saved
            .as_object()
            .filter(|object| object.get("id").is_some_and(Value::is_string))
            .ok_or_else(|| SettingsError::Invalid("Invalid saved face selection.".into()))?;
        let definition =
            FaceDocument::from_value(object.get("definition").cloned().unwrap_or(Value::Null))
                .map_err(face_error)?;
        let options = definition
            .normalized_options(object.get("options").filter(|value| !value.is_null()))
            .map_err(face_error)?;
        config.insert(
            "face".into(),
            json!({"id":object["id"], "definition":definition.as_value(), "options":options}),
        );
    } else if layout == "face" {
        return Err(SettingsError::Invalid(
            "Face layout needs a saved definition.".into(),
        ));
    }
    Ok(Value::Object(config))
}

fn stat_settings(user: &Map<String, Value>) -> Map<String, Value> {
    let mut stats = user
        .get("stats")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (index, key) in STAT_KEYS.into_iter().enumerate() {
        let mut settings = stats
            .get(key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        settings.insert(
            "enabled".into(),
            json!(settings.get("enabled").is_none_or(truthy)),
        );
        let source = settings
            .get("source")
            .and_then(Value::as_str)
            .filter(|source| !source.is_empty())
            .unwrap_or(key)
            .to_owned();
        settings.insert("source".into(), json!(source));
        for (name, fallback, low, high) in [
            ("x", 240, 0, 479),
            ("y", 180 + i64::try_from(index).unwrap_or(0) * 60, 0, 479),
            ("size", 30, 8, 96),
            ("background_opacity", 100, 0, 100),
        ] {
            let number = settings
                .get(name)
                .and_then(integer)
                .unwrap_or(fallback)
                .clamp(low, high);
            settings.insert(name.into(), json!(number));
        }
        for (name, fallback) in [("color", "#FFFFFF"), ("background_color", "#0C0E16")] {
            let chosen = settings
                .get(name)
                .and_then(Value::as_str)
                .filter(|text| {
                    text.len() == 7
                        && text.starts_with('#')
                        && text.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
                })
                .unwrap_or(fallback)
                .to_owned();
            settings.insert(name.into(), json!(chosen));
        }
        if key == "cpu.freq" {
            let unit = if settings.get("unit").is_some_and(|unit| unit == "GHz") {
                "GHz"
            } else {
                "MHz"
            };
            settings.insert("unit".into(), json!(unit));
        }
        stats.insert(key.into(), Value::Object(settings));
    }
    stats
}

fn face_error(error: FaceError) -> SettingsError {
    match error {
        FaceError::UnsupportedSchema(version) => SettingsError::UnsupportedFormat(format!(
            "Face schema {version} requires a newer Lumi."
        )),
        error @ FaceError::Invalid(_) => SettingsError::Invalid(error.to_string()),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

#[allow(clippy::cast_possible_truncation)] // Only clamped UI integer fields use this coercion.
fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(value) => Some(i64::from(*value)),
        Value::Number(value) => value
            .as_f64()
            .filter(|value| value.is_finite())
            .map(|value| value as i64),
        Value::String(value) => {
            let value = value
                .trim_matches(|ch: char| ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch));
            let (negative, digits) = if let Some(digits) = value.strip_prefix('-') {
                (true, digits)
            } else {
                (false, value.strip_prefix('+').unwrap_or(value))
            };
            let mut magnitude = 0_u64;
            let mut last_digit = false;
            for ch in digits.chars() {
                if let Some(digit) = crate::printable::decimal_digit(ch) {
                    magnitude = magnitude
                        .saturating_mul(10)
                        .saturating_add(u64::from(digit));
                    last_digit = true;
                } else if ch == '_' && last_digit {
                    last_digit = false;
                } else {
                    return None;
                }
            }
            if !last_digit {
                return None;
            }
            Some(if negative {
                i64::try_from(magnitude).map_or(i64::MIN, |value| -value)
            } else {
                i64::try_from(magnitude).unwrap_or(i64::MAX)
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn store(label: &str) -> (OverlayStore, PathBuf) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumi-overlay-{label}-{unique}"));
        (OverlayStore::new(root.join("overlay.json")).unwrap(), root)
    }

    #[test]
    fn normalization_matches_captured_python_reference_cases() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/overlay-normalization.json")).unwrap();
        for (index, case) in cases.iter().enumerate() {
            let result = normalize_config(&case["input"]);
            if let Some(expected) = case.get("expected") {
                assert_eq!(result.unwrap(), *expected, "reference case {index}");
            } else if case["error"] == "UnsupportedSchema" {
                assert!(
                    matches!(result, Err(SettingsError::UnsupportedFormat(_))),
                    "reference case {index}"
                );
            } else {
                assert!(result.is_err(), "reference case {index}");
            }
        }
    }

    #[test]
    fn prepared_overlay_commit_rejects_concurrent_sensor_edits() {
        let (store, root) = store("overlay-conflict");
        let original = store.read().unwrap().value;
        let mut draft = original.clone();
        draft["layout"] = json!("sensors");
        store
            .set_stats(&Map::from_iter([("cpu.freq".into(), json!({"size":44}))]))
            .unwrap();
        assert!(
            store
                .replace_if_unchanged(&original, &draft)
                .unwrap_err()
                .to_string()
                .contains("changed")
        );
        assert_eq!(store.read().unwrap().value["stats"]["cpu.freq"]["size"], 44);
        let updated = store.read().unwrap().value;
        let mut candidate = updated.clone();
        candidate["layout"] = json!("sensors");
        store.replace_if_unchanged(&updated, &candidate).unwrap();
        assert_eq!(store.read().unwrap().value["layout"], "sensors");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fresh_install_profile_and_corrupt_file_recovery_keep_distinct_defaults() {
        let (store, root) = store("defaults");
        let initial = store.read().unwrap().value;
        assert_eq!(initial["layout"], "face");
        assert_eq!(initial["face"]["id"], "builtin:default-performance");
        fs::remove_file(root.join("overlay.json.bak")).unwrap();
        fs::write(root.join("overlay.json"), "broken").unwrap();
        let fallback = store.read().unwrap();
        assert_eq!(fallback.value["layout"], "clock");
        assert_eq!(fallback.warnings.len(), 1);
        assert_eq!(
            fs::read_to_string(root.join("overlay.json")).unwrap(),
            "broken"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn newer_embedded_faces_are_never_recovered_over_or_replaced() {
        let (store, root) = store("future");
        let initial = store.read().unwrap().value;
        let mut future = initial.clone();
        future["face"]["definition"]["schema_version"] = json!(999);
        let encoded = serde_json::to_vec(&future).unwrap();
        fs::write(root.join("overlay.json"), &encoded).unwrap();
        let backup = fs::read(root.join("overlay.json.bak")).unwrap();
        assert!(matches!(
            store.read(),
            Err(SettingsError::UnsupportedFormat(_))
        ));
        assert!(matches!(
            store.set_enabled(false),
            Err(SettingsError::UnsupportedFormat(_))
        ));
        assert_eq!(fs::read(root.join("overlay.json")).unwrap(), encoded);
        assert_eq!(fs::read(root.join("overlay.json.bak")).unwrap(), backup);
        fs::write(
            root.join("overlay.json"),
            serde_json::to_vec(&initial).unwrap(),
        )
        .unwrap();
        fs::write(root.join("overlay.json.bak"), &encoded).unwrap();
        assert!(matches!(
            store.set_enabled(false),
            Err(SettingsError::UnsupportedFormat(_))
        ));
        assert_eq!(fs::read(root.join("overlay.json.bak")).unwrap(), encoded);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn face_commit_retains_settings_edited_while_panel_transfer_is_running() {
        let (store, root) = store("merge");
        let mut selection = store.read().unwrap().value;
        let id = selection["face"]["id"].as_str().unwrap().to_owned();
        selection["face_options"] = json!({id.clone(): {"accent":"#FF00FF"}});
        store
            .set_stats(json!({"cpu.freq":{"x":300}}).as_object().unwrap())
            .unwrap();
        store.set_transfer_mode("conservative").unwrap();
        store.save_face_selection(&selection, &id).unwrap();
        let saved = store.read().unwrap().value;
        assert_eq!(saved["stats"]["cpu.freq"]["x"], 300);
        assert_eq!(saved["transfer_mode"], "conservative");
        assert_eq!(saved["face_options"][&id]["accent"], "#FF00FF");
        store.forget_face_options(&id).unwrap();
        let forgotten = store.read().unwrap().value;
        assert!(forgotten["face_options"].get(&id).is_none());
        assert_eq!(forgotten["face"], saved["face"]);
        fs::remove_dir_all(root).unwrap();
    }
}
