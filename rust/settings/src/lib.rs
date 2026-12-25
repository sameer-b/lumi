//! Atomic, process-locked JSON settings with schema guards and backup recovery.

mod casefold;
pub mod desktop;
pub mod gallery;
pub mod overlay;
mod printable;
pub mod state;

use fs2::FileExt;
use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{error, fmt};

pub const CURRENT_SCHEMA: u64 = 1;
const MAX_SETTINGS_BYTES: usize = 16 * 1024 * 1024;
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Match the stable application's Unicode printable-text classification.
#[must_use]
pub fn text_is_printable(value: &str) -> bool {
    value.chars().all(printable::is_printable)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    Invalid(String),
    UnsupportedSchema(u64),
    UnsupportedFormat(String),
    Persistence(String),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message)
            | Self::Persistence(message)
            | Self::UnsupportedFormat(message) => formatter.write_str(message),
            Self::UnsupportedSchema(version) => write!(
                formatter,
                "Settings schema {version} requires a newer Lumi; this version supports up to {CURRENT_SCHEMA}. The file has been left unchanged."
            ),
        }
    }
}
impl error::Error for SettingsError {}

impl SettingsError {
    fn is_protected(&self) -> bool {
        matches!(
            self,
            Self::UnsupportedSchema(_) | Self::UnsupportedFormat(_)
        )
    }
}

impl From<String> for SettingsError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsRead {
    pub value: Value,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
    plain_integer: bool,
    path_error: Option<String>,
}

impl SettingsStore {
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self::build(path.into(), false)
    }

    /// Construct a store for legacy files whose entire content is one integer.
    #[must_use]
    pub fn plain_integer(path: impl Into<PathBuf>) -> Self {
        Self::build(path.into(), true)
    }

    fn build(path: PathBuf, plain_integer: bool) -> Self {
        match resolve_settings_path(&path, 40) {
            Ok(path) => Self {
                path,
                plain_integer,
                path_error: None,
            },
            Err(error) => Self {
                path,
                plain_integer,
                path_error: Some(error.to_string()),
            },
        }
    }

    fn check_path(&self) -> Result<(), SettingsError> {
        if let Some(error) = &self.path_error {
            return Err(persistence(format!(
                "Could not resolve settings {}: {error}",
                self.path.display()
            )));
        }
        Ok(())
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read the primary settings file, recovering from a valid `.bak` if needed.
    ///
    /// # Errors
    /// Returns errors for a future schema, invalid default, or unrecoverable I/O failures.
    pub fn read<E: Into<SettingsError>>(
        &self,
        default: &Value,
        normalize: impl Fn(&Value) -> Result<Value, E>,
    ) -> Result<SettingsRead, SettingsError> {
        self.read_unlocked(default, &normalize)
    }

    /// Read and create the defaults file if the user has not created it yet.
    ///
    /// # Errors
    /// Returns errors if locking, normalization, or the atomic initial write fails.
    pub fn read_or_create<E: Into<SettingsError>>(
        &self,
        default: &Value,
        normalize: impl Fn(&Value) -> Result<Value, E>,
    ) -> Result<SettingsRead, SettingsError> {
        self.with_lock(|| {
            if !self.path.exists() {
                let normalized = normalize(default).map_err(Into::into)?;
                self.write_locked(&normalized, &normalize, false)?;
            }
            self.read_unlocked(default, &normalize)
        })
    }

    /// Validate and atomically replace the primary settings value.
    ///
    /// # Errors
    /// Returns errors for future schemas, invalid normalized data, or failed disk operations.
    pub fn write<E: Into<SettingsError>>(
        &self,
        value: &Value,
        normalize: impl Fn(&Value) -> Result<Value, E>,
        reset_backup: bool,
    ) -> Result<(), SettingsError> {
        self.with_lock(|| self.write_locked(value, &normalize, reset_backup))
    }

    /// Lock a read/modify/write transaction across processes to prevent lost updates.
    ///
    /// # Errors
    /// Returns errors from reading, the caller's change, normalization, or persistence.
    pub fn update<E: Into<SettingsError>>(
        &self,
        default: &Value,
        normalize: impl Fn(&Value) -> Result<Value, E>,
        change: impl FnOnce(Value) -> Result<Value, String>,
    ) -> Result<Value, SettingsError> {
        self.with_lock(|| {
            let current = self.read_unlocked(default, &normalize)?.value;
            let changed = change(current).map_err(SettingsError::Invalid)?;
            let normalized = normalize(&changed).map_err(Into::into)?;
            self.write_locked(&normalized, &normalize, false)?;
            Ok(normalized)
        })
    }

    fn read_unlocked<E: Into<SettingsError>>(
        &self,
        default: &Value,
        normalize: &impl Fn(&Value) -> Result<Value, E>,
    ) -> Result<SettingsRead, SettingsError> {
        self.check_path()?;
        match self.read_one(&self.path, normalize) {
            Ok((value, _)) => Ok(SettingsRead {
                value,
                warnings: Vec::new(),
            }),
            Err(error) if error.is_protected() => Err(error),
            Err(_primary_error) if primary_error_is_missing(&self.path) => Ok(SettingsRead {
                value: normalize(default).map_err(Into::into)?,
                warnings: Vec::new(),
            }),
            Err(primary_error) => {
                let backup = backup_path(&self.path);
                match self.read_one(&backup, normalize) {
                    Ok((value, _)) => Ok(SettingsRead {
                        value,
                        warnings: vec![format!(
                            "{primary_error}; using backup {}. Original file is unchanged.",
                            backup.display()
                        )],
                    }),
                    Err(error) if error.is_protected() => Err(error),
                    Err(_) => Ok(SettingsRead {
                        value: normalize(default).map_err(Into::into)?,
                        warnings: vec![format!(
                            "{primary_error}; no valid backup. Using defaults without overwriting {}.",
                            self.path.display()
                        )],
                    }),
                }
            }
        }
    }

    fn read_one<E: Into<SettingsError>>(
        &self,
        path: &Path,
        normalize: &impl Fn(&Value) -> Result<Value, E>,
    ) -> Result<(Value, Vec<u8>), SettingsError> {
        let metadata = fs::metadata(path).map_err(|error| {
            persistence(format!(
                "Could not read settings {}: {error}",
                path.display()
            ))
        })?;
        if !metadata.is_file() || metadata.len() > MAX_SETTINGS_BYTES as u64 {
            return Err(invalid(format!(
                "Invalid settings in {}: file is not regular or exceeds 16 MiB.",
                path.display()
            )));
        }
        let mut data =
            Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(MAX_SETTINGS_BYTES));
        File::open(path)
            .map_err(io_error)?
            .take((MAX_SETTINGS_BYTES + 1) as u64)
            .read_to_end(&mut data)
            .map_err(io_error)?;
        if data.len() > MAX_SETTINGS_BYTES {
            return Err(invalid(format!(
                "Invalid settings in {}: file exceeds 16 MiB.",
                path.display()
            )));
        }
        let value = if self.plain_integer {
            let text = std::str::from_utf8(&data).map_err(|_| {
                invalid(format!(
                    "Invalid settings in {}: input is not UTF-8.",
                    path.display()
                ))
            })?;
            match text.trim().parse::<i64>() {
                Ok(number) => Value::from(number),
                Err(error) => {
                    return Err(invalid(format!(
                        "Invalid settings in {}: {error}.",
                        path.display()
                    )));
                }
            }
        } else {
            let value: Value = serde_json::from_slice(&data).map_err(|error| {
                invalid(format!("Invalid settings in {}: {error}.", path.display()))
            })?;
            check_schema(&value)?;
            value
        };
        let normalized = normalize(&value).map_err(|error| {
            let error: SettingsError = error.into();
            if error.is_protected() {
                error
            } else {
                invalid(format!("Invalid settings in {}: {error}", path.display()))
            }
        })?;
        Ok((normalized, data))
    }

    fn write_locked<E: Into<SettingsError>>(
        &self,
        value: &Value,
        normalize: &impl Fn(&Value) -> Result<Value, E>,
        reset_backup: bool,
    ) -> Result<(), SettingsError> {
        let normalized = normalize(value).map_err(Into::into)?;
        if !self.plain_integer {
            check_schema(&normalized)?;
        }
        let encoded = encode(&normalized, self.plain_integer)?;
        let backup = backup_path(&self.path);
        let backup_is_valid = match self.read_one(&backup, normalize) {
            Ok(_) => true,
            Err(error) if error.is_protected() => return Err(error),
            Err(_) => false,
        };
        let current = match self.read_one(&self.path, normalize) {
            Ok((_, bytes)) => Some(bytes),
            Err(error) if error.is_protected() => return Err(error),
            Err(_error) if primary_error_is_missing(&self.path) => None,
            Err(_) => {
                let bytes = read_bounded(&self.path)?;
                atomic_write(&corrupt_path(&self.path), &bytes)?;
                None
            }
        };
        if current.as_deref() == Some(encoded.as_slice()) && !reset_backup {
            return Ok(());
        }
        if reset_backup {
            atomic_write(&backup, &encoded)?;
        } else if let Some(current) = current {
            atomic_write(&backup, &current)?;
        } else if !backup_is_valid {
            atomic_write(&backup, &encoded)?;
        }
        atomic_write(&self.path, &encoded)
    }

    fn with_lock<T>(
        &self,
        action: impl FnOnce() -> Result<T, SettingsError>,
    ) -> Result<T, SettingsError> {
        self.check_path()?;
        let parent = self
            .path
            .parent()
            .filter(|value| !value.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(io_error)?;
        let file_name = self
            .path
            .file_name()
            .ok_or_else(|| invalid("Settings path needs a file name."))?
            .to_string_lossy();
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(parent.join(format!("{file_name}.lock")))
            .map_err(io_error)?;
        lock.lock_exclusive().map_err(io_error)?;
        let result = action();
        FileExt::unlock(&lock).map_err(io_error)?;
        result
    }
}

fn resolve_settings_path(path: &Path, remaining_links: usize) -> std::io::Result<PathBuf> {
    use std::path::Component;
    if remaining_links == 0 {
        return Err(std::io::Error::other(
            "Settings symlink chain exceeds 40 links",
        ));
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
            Component::Normal(name) => {
                resolved.push(name);
                match fs::symlink_metadata(&resolved) {
                    Ok(metadata) if metadata.file_type().is_symlink() => {
                        let target = fs::read_link(&resolved)?;
                        let target = if target.is_absolute() {
                            target
                        } else {
                            resolved.parent().unwrap_or(Path::new("/")).join(target)
                        };
                        resolved = resolve_settings_path(&target, remaining_links - 1)?;
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(resolved)
}

/// Reject malformed and too-new settings document schema numbers.
///
/// # Errors
/// Returns an error when `schema_version` is not a nonnegative integer or is newer than supported.
pub fn check_schema(value: &Value) -> Result<(), SettingsError> {
    let Some(object) = value.as_object() else {
        return Ok(());
    };
    let version = object
        .get("schema_version")
        .map_or(Some(0), Value::as_u64)
        .ok_or_else(|| invalid("Invalid settings schema version."))?;
    if version > CURRENT_SCHEMA {
        return Err(SettingsError::UnsupportedSchema(version));
    }
    Ok(())
}

fn encode(value: &Value, plain_integer: bool) -> Result<Vec<u8>, SettingsError> {
    let mut bytes = if plain_integer {
        value
            .as_i64()
            .ok_or_else(|| invalid("Legacy settings value must be an integer."))?
            .to_string()
            .into_bytes()
    } else {
        serde_json::to_vec_pretty(value).map_err(|error| invalid(error.to_string()))?
    };
    bytes.push(b'\n');
    if bytes.len() > MAX_SETTINGS_BYTES {
        return Err(invalid("Settings file exceeds 16 MiB."));
    }
    Ok(bytes)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), SettingsError> {
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(io_error)?;
    let name = path
        .file_name()
        .ok_or_else(|| invalid("Settings path needs a file name."))?
        .to_string_lossy();
    let (temporary_path, mut temporary) = loop {
        let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), sequence));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_error(error)),
        }
    };
    let outcome = (|| {
        temporary.write_all(bytes).map_err(io_error)?;
        temporary.sync_all().map_err(io_error)?;
        drop(temporary);
        fs::rename(&temporary_path, path).map_err(io_error)?;
        File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(io_error)
    })();
    if outcome.is_err() {
        let _ = fs::remove_file(temporary_path);
    }
    outcome
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, SettingsError> {
    let metadata = fs::metadata(path).map_err(io_error)?;
    if metadata.len() > MAX_SETTINGS_BYTES as u64 {
        return Err(invalid("Settings file exceeds 16 MiB."));
    }
    fs::read(path).map_err(io_error)
}
fn primary_error_is_missing(path: &Path) -> bool {
    fs::metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}
fn backup_path(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        "{}.bak",
        path.file_name().unwrap_or_default().to_string_lossy()
    ))
}
fn corrupt_path(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        "{}.corrupt",
        path.file_name().unwrap_or_default().to_string_lossy()
    ))
}
fn invalid(message: impl Into<String>) -> SettingsError {
    SettingsError::Invalid(message.into())
}
#[allow(clippy::needless_pass_by_value)]
fn io_error(error: std::io::Error) -> SettingsError {
    SettingsError::Persistence(format!("Settings storage failed: {error}"))
}
fn persistence(message: impl Into<String>) -> SettingsError {
    SettingsError::Persistence(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn path() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "lumi-settings-{}-{nonce}/state.json",
            std::process::id()
        ))
    }
    #[allow(clippy::unnecessary_wraps)]
    fn identity(value: &Value) -> Result<Value, String> {
        Ok(value.clone())
    }

    #[test]
    fn writes_recovers_backup_and_keeps_corrupt_primary_untouched() {
        let path = path();
        let store = SettingsStore::new(&path);
        let value = serde_json::json!({"schema_version":1,"brightness":80});
        store.write(&value, identity, false).unwrap();
        fs::write(&path, b"broken json").unwrap();
        let read = store.read(&serde_json::json!({}), identity).unwrap();
        assert_eq!(read.value, value);
        assert_eq!(read.warnings.len(), 1);
        assert_eq!(fs::read(&path).unwrap(), b"broken json");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn protects_files_written_by_a_newer_schema() {
        let path = path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, br#"{"schema_version":2,"unknown":true}"#).unwrap();
        let before = fs::read(&path).unwrap();
        assert_eq!(
            SettingsStore::new(&path).read(&Value::Null, identity),
            Err(SettingsError::UnsupportedSchema(2))
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn update_is_a_normalized_read_modify_write() {
        let path = path();
        let store = SettingsStore::new(&path);
        let default = serde_json::json!({"schema_version":1,"count":0});
        let updated = store
            .update(&default, identity, |mut value| {
                value["count"] = Value::from(value["count"].as_i64().unwrap() + 1);
                Ok(value)
            })
            .unwrap();
        assert_eq!(updated["count"], 1);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn symlinked_settings_share_target_lock_backups_and_preserve_link() {
        use std::os::unix::fs::symlink;
        let target = path();
        let root = target.parent().unwrap();
        fs::create_dir_all(root).unwrap();
        let alias = root.join("alias.json");
        symlink("state.json", &alias).unwrap();
        let store = SettingsStore::new(&alias);
        assert_eq!(store.path(), target);
        store
            .write(&serde_json::json!({"value":1}), identity, false)
            .unwrap();
        assert!(
            fs::symlink_metadata(&alias)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(root.join("state.json.lock").is_file());
        assert!(!root.join("alias.json.lock").exists());
        assert_eq!(
            SettingsStore::new(&target)
                .read(&Value::Null, identity)
                .unwrap()
                .value,
            serde_json::json!({"value":1})
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cyclic_settings_links_fail_without_replacing_either_link() {
        use std::os::unix::fs::symlink;
        let first = path();
        let root = first.parent().unwrap();
        fs::create_dir_all(root).unwrap();
        let second = root.join("second.json");
        symlink("second.json", &first).unwrap();
        symlink("state.json", &second).unwrap();
        let store = SettingsStore::new(&first);
        assert!(
            store
                .read_or_create(&serde_json::json!({}), identity)
                .is_err()
        );
        assert!(
            store
                .write(&serde_json::json!({}), identity, false)
                .is_err()
        );
        assert!(
            fs::symlink_metadata(&first)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            fs::symlink_metadata(&second)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        fs::remove_dir_all(root).unwrap();
    }
}
