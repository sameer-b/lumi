//! Desktop setup preferences, independent of panel ownership.
use crate::{SettingsError, SettingsStore};
use serde_json::{Value, json};
use std::path::PathBuf;

pub struct DesktopStore {
    store: SettingsStore,
}
impl DesktopStore {
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            store: SettingsStore::new(path),
        }
    }
    /// # Errors
    /// Returns persistence or unsupported-schema errors.
    pub fn setup_seen(&self) -> Result<bool, SettingsError> {
        Ok(self.store.read_or_create(&json!({}), normalize)?.value["setup_seen"] == true)
    }
    /// # Errors
    /// Returns persistence or unsupported-schema errors.
    pub fn finish_setup(&self) -> Result<(), SettingsError> {
        self.store.update(&json!({}), normalize, |mut value| {
            value["setup_seen"] = json!(true);
            Ok(value)
        })?;
        Ok(())
    }
}
fn normalize(value: &Value) -> Result<Value, String> {
    let mut result = value
        .as_object()
        .cloned()
        .ok_or("Invalid desktop preferences.")?;
    let seen = value.get("setup_seen").unwrap_or(&Value::Bool(false));
    if !seen.is_boolean() {
        return Err("Invalid desktop preferences.".into());
    }
    result.insert("schema_version".into(), json!(1));
    result.insert("setup_seen".into(), seen.clone());
    Ok(Value::Object(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_preferences_preserve_extensions_and_reject_truthy_nonbooleans() {
        assert_eq!(
            normalize(&json!({"extension":42})).unwrap(),
            json!({"extension":42,"schema_version":1,"setup_seen":false})
        );
        for value in [
            json!({"setup_seen":1}),
            json!({"setup_seen":"yes"}),
            json!([]),
        ] {
            assert!(normalize(&value).is_err());
        }
    }
}
