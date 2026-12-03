//! Persistence compatible with the Python playback, brightness, and activity files.

use crate::printable::is_printable;
use crate::{CURRENT_SCHEMA, SettingsError, SettingsRead, SettingsStore};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct StateStore {
    root: PathBuf,
}

impl StateStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn store(&self, name: &str) -> SettingsStore {
        SettingsStore::new(self.root.join(name))
    }

    /// Read compatible playback state, retaining storage recovery warnings.
    ///
    /// # Errors
    /// Returns storage or unsupported-schema errors.
    pub fn playback(&self) -> Result<SettingsRead, SettingsError> {
        self.store("state.json").read(&Value::Null, playback)
    }

    /// Save playback state after a successful display operation.
    ///
    /// # Errors
    /// Returns validation or persistence errors.
    pub fn save_playback(&self, value: &Value) -> Result<(), SettingsError> {
        self.store("state.json").write(value, playback, false)
    }

    /// Clear playback and its recovery backup so an old selection cannot return.
    ///
    /// # Errors
    /// Returns persistence errors.
    pub fn clear_playback(&self) -> Result<(), SettingsError> {
        self.store("state.json").write(&Value::Null, playback, true)
    }

    /// Read the legacy plain integer brightness file.
    ///
    /// # Errors
    /// Returns persistence errors.
    pub fn brightness(&self) -> Result<SettingsRead, SettingsError> {
        SettingsStore::plain_integer(self.root.join("brightness")).read(&json!(100), brightness)
    }

    /// Save brightness in the existing plain integer format.
    ///
    /// # Errors
    /// Returns validation or persistence errors.
    pub fn save_brightness(&self, value: &Value) -> Result<(), SettingsError> {
        SettingsStore::plain_integer(self.root.join("brightness")).write(value, brightness, false)
    }

    /// Read the deduplicated uploaded media history.
    ///
    /// # Errors
    /// Returns persistence errors.
    pub fn uploads(&self) -> Result<SettingsRead, SettingsError> {
        self.store("uploads.json").read(&json!([]), uploads)
    }

    /// Add a media path without losing concurrent history updates.
    ///
    /// # Errors
    /// Returns validation or persistence errors.
    pub fn log_upload(&self, path: &str) -> Result<(), SettingsError> {
        self.store("uploads.json")
            .update(&json!([]), uploads, |mut value| {
                value
                    .as_array_mut()
                    .ok_or("Upload history must be a list.")?
                    .push(json!(path));
                Ok(value)
            })?;
        Ok(())
    }

    /// Remove a media path from local history.
    ///
    /// # Errors
    /// Returns persistence errors.
    pub fn forget_upload(&self, path: &str) -> Result<(), SettingsError> {
        self.store("uploads.json")
            .update(&json!([]), uploads, |mut value| {
                value
                    .as_array_mut()
                    .ok_or("Upload history must be a list.")?
                    .retain(|entry| entry != path);
                Ok(value)
            })?;
        Ok(())
    }

    /// Read the last completed application record.
    ///
    /// # Errors
    /// Returns persistence or unsupported-schema errors.
    pub fn application(&self) -> Result<SettingsRead, SettingsError> {
        self.store("application.json")
            .read(&Value::Null, application)
    }

    /// Record a successful operation with a UTC timestamp including microseconds.
    ///
    /// # Errors
    /// Returns validation or persistence errors.
    pub fn record_application(
        &self,
        kind: &str,
        name: &str,
        id: Option<&str>,
    ) -> Result<(), SettingsError> {
        let clean: String = name
            .chars()
            .map(|ch| if is_printable(ch) { ch } else { ' ' })
            .collect();
        let clean: String = clean.trim().chars().take(256).collect();
        self.store("application.json").write(
            &json!({
                "kind": kind,
                "name": if clean.is_empty() { "Untitled" } else { &clean },
                "id": id,
                "applied_at": Utc::now().to_rfc3339_opts(SecondsFormat::Micros, false),
            }),
            application,
            false,
        )
    }
}

fn playback(value: &Value) -> Result<Value, String> {
    if value.is_null() {
        return Ok(Value::Null);
    }
    let Some(object) = value.as_object() else {
        return Err("Playback state must describe an image or video.".into());
    };
    if !matches!(
        object.get("kind").and_then(Value::as_str),
        Some("image" | "video")
    ) {
        return Err("Playback state must describe an image or video.".into());
    }
    if object
        .get("path")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        return Err("Playback state requires a local path.".into());
    }
    if let Some(name) = object.get("device_name").filter(|name| !name.is_null()) {
        if name.as_str().is_none_or(str::is_empty) {
            return Err("Stored-media name must be a nonempty string.".into());
        }
    }
    let rotate = object.get("rotate").unwrap_or(&Value::Null);
    let rotate = if object.contains_key("rotate") {
        rotate.as_u64()
    } else {
        Some(0)
    };
    if !matches!(rotate, Some(0 | 90 | 180 | 270)) {
        return Err("Playback rotation must be 0, 90, 180, or 270.".into());
    }
    let mut result = object.clone();
    result.insert("schema_version".into(), json!(CURRENT_SCHEMA));
    result.insert("rotate".into(), json!(rotate.unwrap()));
    Ok(Value::Object(result))
}

fn brightness(value: &Value) -> Result<Value, String> {
    if let Some(number) = value.as_i64() {
        return Ok(json!(number.clamp(0, 100)));
    }
    if value.as_u64().is_some() {
        return Ok(json!(100));
    }
    Err("Brightness must be an integer.".into())
}

fn uploads(value: &Value) -> Result<Value, String> {
    let Some(entries) = value.as_array() else {
        return Err("Upload history must be a list of nonempty file names.".into());
    };
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for entry in entries {
        let Some(name) = entry.as_str().filter(|name| !name.is_empty()) else {
            return Err("Upload history must be a list of nonempty file names.".into());
        };
        if seen.insert(name) {
            result.push(entry.clone());
        }
    }
    Ok(Value::Array(result))
}

fn application(value: &Value) -> Result<Value, String> {
    if value.is_null() {
        return Ok(Value::Null);
    }
    let Some(object) = value.as_object() else {
        return Err("Invalid last-application record.".into());
    };
    if !matches!(
        object.get("kind").and_then(Value::as_str),
        Some("face" | "image" | "video" | "overlay")
    ) {
        return Err("Invalid last-application record.".into());
    }
    if !object
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|name| {
            !name.is_empty() && name.chars().count() <= 256 && name.chars().all(is_printable)
        })
    {
        return Err("Application name must be bounded printable text.".into());
    }
    if let Some(id) = object.get("id").filter(|id| !id.is_null()) {
        if !id.as_str().is_some_and(|id| {
            !id.is_empty() && id.chars().count() <= 256 && id.chars().all(is_printable)
        }) {
            return Err("Invalid application identifier.".into());
        }
    }
    let time = object
        .get("applied_at")
        .and_then(Value::as_str)
        .ok_or("Application time must include a timezone.")?;
    DateTime::parse_from_rfc3339(time).map_err(|_| "Application time must include a timezone.")?;
    let mut result = object.clone();
    result.insert("schema_version".into(), json!(CURRENT_SCHEMA));
    Ok(Value::Object(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn validates_legacy_playback_and_preserves_extra_fields() {
        let clean = playback(&json!({"kind":"video", "path":"/old/clip.mp4", "extra":42})).unwrap();
        assert_eq!(clean["rotate"], 0);
        assert_eq!(clean["extra"], 42);
        for invalid in [
            json!({"kind":"video", "path":""}),
            json!({"kind":"video", "path":"clip", "rotate":true}),
            json!({"kind":"video", "path":"clip", "rotate":90.0}),
            json!({"kind":"video", "path":"clip", "device_name":""}),
        ] {
            assert!(playback(&invalid).is_err());
        }
        assert_eq!(brightness(&json!(-10)).unwrap(), 0);
        assert_eq!(brightness(&json!(1000)).unwrap(), 100);
        assert!(brightness(&json!(true)).is_err());
        assert!(brightness(&json!(50.0)).is_err());
        assert_eq!(uploads(&json!(["b", "a", "b"])).unwrap(), json!(["b", "a"]));
    }

    #[test]
    fn application_printability_matches_python_unicode_categories() {
        for name in ["é漢字", "🌈 Face", "a\u{301}", "ordinary space"] {
            assert!(application(&json!({"kind":"face", "name":name, "id":"x", "applied_at":"2026-12-03T12:30:00+00:00"})).is_ok());
        }
        for name in [
            "",
            "x\n",
            "x\u{a0}",
            "x\u{200b}",
            "x\u{e000}",
            "x\u{2028}",
            "x\u{378}",
        ] {
            assert!(application(&json!({"kind":"face", "name":name, "id":"x", "applied_at":"2026-12-03T12:30:00+00:00"})).is_err());
        }
        assert!(application(&json!({"kind":"face", "name":"Face", "id":"", "applied_at":"2026-12-03T12:30:00+00:00"})).is_err());
        assert!(
            application(&json!({"kind":"face", "name":"Face", "applied_at":"2026-12-03T12:30:00"}))
                .is_err()
        );
    }

    #[test]
    fn persisted_state_roundtrips_and_clear_prevents_old_backup_restore() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumi-state-{unique}"));
        let state = StateStore::new(&root);
        assert_eq!(state.brightness().unwrap().value, 100);
        state.save_brightness(&json!(75)).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("brightness")).unwrap().trim(),
            "75"
        );
        state.save_playback(&json!({"kind":"video", "path":"local.mp4", "device_name":"/mnt/SDCARD/video/a.mp4"})).unwrap();
        assert_eq!(state.playback().unwrap().value["rotate"], 0);
        state.log_upload("a.mp4").unwrap();
        state.log_upload("a.mp4").unwrap();
        state.log_upload("b.mp4").unwrap();
        state.forget_upload("a.mp4").unwrap();
        assert_eq!(state.uploads().unwrap().value, json!(["b.mp4"]));
        state
            .record_application("face", " Example\nFace ", Some("example"))
            .unwrap();
        let applied = state.application().unwrap().value;
        assert_eq!(applied["name"], "Example Face");
        assert_eq!(applied["id"], "example");
        assert!(DateTime::parse_from_rfc3339(applied["applied_at"].as_str().unwrap()).is_ok());
        state.clear_playback().unwrap();
        fs::write(root.join("state.json"), "broken").unwrap();
        assert!(state.playback().unwrap().value.is_null());
        fs::remove_dir_all(root).unwrap();
    }
}
