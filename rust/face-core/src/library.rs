//! Local JSON Face library with bounded reads and atomic, conflict-aware writes.

use crate::{FaceDocument, FaceError, MAX_MANIFEST_BYTES};
use fs2::FileExt;
use serde_json::Value;
use std::collections::{BTreeMap, btree_map::Entry};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct FaceLibrary {
    builtin_dir: PathBuf,
    user_dir: PathBuf,
}

#[derive(Debug, Default)]
pub struct Catalog {
    pub faces: BTreeMap<String, FaceDocument>,
    pub errors: Vec<String>,
}

impl FaceLibrary {
    #[must_use]
    pub fn new(builtin_dir: impl Into<PathBuf>, user_dir: impl Into<PathBuf>) -> Self {
        Self {
            builtin_dir: builtin_dir.into(),
            user_dir: user_dir.into(),
        }
    }

    /// Read both bundled and user Faces, reporting invalid entries without hiding valid ones.
    pub fn catalog(&self) -> Catalog {
        let mut result = Catalog::default();
        for (namespace, directory) in [("builtin", &self.builtin_dir), ("user", &self.user_dir)] {
            let entries = match fs::read_dir(directory) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    result
                        .errors
                        .push(format!("{}: {error}", directory.display()));
                    continue;
                }
            };
            let mut paths: Vec<_> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
                .collect();
            paths.sort();
            for path in paths {
                let loaded = read_definition(&path);
                match loaded {
                    Ok(face) => {
                        let key = format!("{namespace}:{}", face.id());
                        match result.faces.entry(key.clone()) {
                            Entry::Vacant(entry) => {
                                entry.insert(face);
                            }
                            Entry::Occupied(_) => result
                                .errors
                                .push(format!("{}: duplicate face ID {key}", path.display())),
                        }
                    }
                    Err(error) => result.errors.push(format!("{}: {error}", path.display())),
                }
            }
        }
        result
    }

    /// Look up a Face by its `builtin:` or `user:` catalog identifier.
    ///
    /// # Errors
    /// Returns an error if the ID is malformed, missing, or its catalog entry is invalid.
    pub fn get(&self, id: &str) -> Result<FaceDocument, FaceError> {
        if !id.starts_with("builtin:") && !id.starts_with("user:") {
            return Err(invalid("A face ID is required."));
        }
        self.catalog()
            .faces
            .remove(id)
            .ok_or_else(|| invalid(format!("Face is unavailable: {id}")))
    }

    /// Add a user Face unless its identity already exists.
    ///
    /// # Errors
    /// Returns an error if the ID conflicts or the library cannot write the document.
    pub fn save_new(&self, face: &FaceDocument) -> Result<String, FaceError> {
        self.with_library_lock(|| {
            let destination = self.user_dir.join(format!("{}.json", face.id()));
            if destination.exists() || destination.symlink_metadata().is_ok() {
                return Err(invalid(
                    "A face already uses this ID. Change the Face ID to save a separate copy.",
                ));
            }
            self.persist(face, &destination)?;
            Ok(format!("user:{}", face.id()))
        })
    }

    /// Import a standalone JSON Face into the user library.
    ///
    /// # Errors
    /// Returns an error if parsing, validation, identity checks, or the write fails.
    pub fn import_json(&self, path: &Path) -> Result<String, FaceError> {
        let face = read_definition(path)?;
        self.save_new(&face)
    }

    /// Create and store a separately named copy of a catalog Face.
    ///
    /// # Errors
    /// Returns an error if the source Face is unavailable or writing fails.
    pub fn duplicate(&self, id: &str, name: Option<&str>) -> Result<String, FaceError> {
        let source = self.get(id)?;
        self.with_library_lock(|| {
            let mut value = source.as_value().clone();
            let original_id = source.id();
            let prefix = format!("{}-copy", &original_id[..original_id.len().min(36)]);
            let mut slug = prefix.clone();
            let mut number = 2_u64;
            loop {
                let path = self.user_dir.join(format!("{slug}.json"));
                if !self.catalog().faces.contains_key(&format!("user:{slug}"))
                    && fs::symlink_metadata(&path).is_err()
                {
                    break;
                }
                slug = format!("{prefix}-{number}");
                number = number
                    .checked_add(1)
                    .ok_or_else(|| invalid("Could not generate a unique Face ID."))?;
            }
            value["id"] = Value::String(slug.clone());
            if let Some(name) = name {
                value["name"] = Value::String(name.to_owned());
            } else {
                let original_name = source.name();
                let copy_name = format!(
                    "{} copy",
                    original_name.chars().take(59).collect::<String>()
                );
                value["name"] = Value::String(copy_name);
            }
            let copy = FaceDocument::from_value(value)?;
            self.persist(&copy, &self.user_dir.join(format!("{slug}.json")))?;
            Ok(format!("user:{slug}"))
        })
    }

    /// Delete a user Face by ID.
    ///
    /// # Errors
    /// Returns an error if the ID is not a user Face, is missing, or cannot be removed.
    pub fn delete_user(&self, id: &str) -> Result<(), FaceError> {
        let Some(slug) = id.strip_prefix("user:") else {
            return Err(invalid("Only user-created Faces can be deleted."));
        };
        if !valid_slug(slug) {
            return Err(invalid("A face ID is required."));
        }
        self.with_library_lock(|| {
            let path = self.user_dir.join(format!("{slug}.json"));
            let metadata = fs::symlink_metadata(&path).map_err(io_error)?;
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(invalid("Select a regular user Face to delete."));
            }
            fs::remove_file(path).map_err(io_error)
        })
    }

    /// Replace an opened user Face only if its source has not changed since editing began.
    ///
    /// # Errors
    /// Returns an error for non-user IDs, changed or missing sources, and failed writes.
    pub fn replace_user(
        &self,
        id: &str,
        expected: &FaceDocument,
        candidate: &FaceDocument,
    ) -> Result<String, FaceError> {
        let Some(slug) = id.strip_prefix("user:") else {
            return Err(invalid(
                "Only user-created Faces can be overwritten; save a copy instead.",
            ));
        };
        if slug != candidate.id() || slug != expected.id() || !valid_slug(slug) {
            return Err(invalid("Saving in place cannot change the Face ID."));
        }
        self.with_library_lock(|| {
            let destination = self.user_dir.join(format!("{slug}.json"));
            let metadata = fs::symlink_metadata(&destination).map_err(|_| invalid("The original Face is missing or moved; save a copy instead."))?;
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(invalid("The original Face is missing or moved; save a copy instead."));
            }
            if read_definition(&destination)? != *expected {
                return Err(invalid("This Face changed since you opened it. Reopen it or save a copy to keep your edits."));
            }
            self.persist(candidate, &destination)?;
            Ok(id.to_owned())
        })
    }

    /// Export JSON Faces. Faces with embedded assets require the bundle implementation.
    ///
    /// # Errors
    /// Returns an error if lookup fails, the Face contains assets, or the destination cannot be written.
    pub fn export_json(&self, id: &str, path: &Path) -> Result<(), FaceError> {
        let face = self.get(id)?;
        if face
            .as_value()
            .get("assets")
            .and_then(Value::as_object)
            .is_some_and(|assets| !assets.is_empty())
        {
            return Err(invalid(
                "Faces with assets must be exported as .lumiface bundles.",
            ));
        }
        atomic_write(path, &pretty_json(&face)?)
    }

    fn persist(&self, face: &FaceDocument, path: &Path) -> Result<(), FaceError> {
        let data = pretty_json(face)?;
        if data.len() > MAX_MANIFEST_BYTES {
            return Err(invalid("Saved Face exceeds its manifest budget."));
        }
        fs::create_dir_all(&self.user_dir).map_err(io_error)?;
        atomic_write(path, &data)
    }

    fn with_library_lock<T>(
        &self,
        action: impl FnOnce() -> Result<T, FaceError>,
    ) -> Result<T, FaceError> {
        fs::create_dir_all(&self.user_dir).map_err(io_error)?;
        let lock_path = self.user_dir.join(".library.lock");
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)
            .map_err(io_error)?;
        lock.lock_exclusive().map_err(io_error)?;
        let result = action();
        FileExt::unlock(&lock).map_err(io_error)?;
        result
    }
}

fn read_definition(path: &Path) -> Result<FaceDocument, FaceError> {
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(invalid("Select a regular JSON face file."));
    }
    if metadata.len() > MAX_MANIFEST_BYTES as u64 {
        return Err(invalid("Face files must be at most 256 KiB."));
    }
    let capacity = usize::try_from(metadata.len()).unwrap_or(MAX_MANIFEST_BYTES);
    let mut bytes = Vec::with_capacity(capacity);
    File::open(path)
        .map_err(io_error)?
        .take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(invalid("Face files must be at most 256 KiB."));
    }
    let input = std::str::from_utf8(&bytes)
        .map_err(|_| invalid("Invalid face JSON: input is not UTF-8."))?;
    FaceDocument::parse(input)
}

fn pretty_json(face: &FaceDocument) -> Result<Vec<u8>, FaceError> {
    let mut bytes =
        serde_json::to_vec_pretty(face.as_value()).map_err(|error| invalid(error.to_string()))?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), FaceError> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Choose a destination directory."))?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    fs::create_dir_all(parent).map_err(io_error)?;
    let file_name = path
        .file_name()
        .ok_or_else(|| invalid("Choose a destination file."))?
        .to_string_lossy();
    let (temporary_path, mut temporary) = loop {
        let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{file_name}.{}.{}.tmp", std::process::id(), nonce));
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
    let write_result = (|| {
        temporary.write_all(bytes).map_err(io_error)?;
        temporary.sync_all().map_err(io_error)?;
        drop(temporary);
        fs::rename(&temporary_path, path).map_err(io_error)?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(temporary_path);
    }
    write_result
}

fn valid_slug(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 48
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

#[allow(clippy::needless_pass_by_value)]
fn io_error(error: std::io::Error) -> FaceError {
    invalid(format!("Face library I/O failed: {error}"))
}
fn invalid(message: impl Into<String>) -> FaceError {
    FaceError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn roots() -> (PathBuf, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("lumi-face-lib-{}-{nonce}", std::process::id()));
        (root.join("builtin"), root.join("user"))
    }

    fn face() -> FaceDocument {
        FaceDocument::parse(include_str!("../../../src/lumi/face_data/telemetry.json")).unwrap()
    }

    #[test]
    fn saves_lists_overwrites_and_rejects_stale_drafts() {
        let (builtin, user) = roots();
        let library = FaceLibrary::new(&builtin, &user);
        let mut value = face().as_value().clone();
        value["id"] = Value::String("rust-library-test".into());
        let original = FaceDocument::from_value(value).unwrap();
        assert_eq!(
            library.save_new(&original).unwrap(),
            "user:rust-library-test"
        );
        let loaded = library.get("user:rust-library-test").unwrap();
        let mut changed = loaded.as_value().clone();
        changed["name"] = Value::String("Edited".into());
        let changed = FaceDocument::from_value(changed).unwrap();
        library
            .replace_user("user:rust-library-test", &loaded, &changed)
            .unwrap();
        assert!(
            library
                .replace_user("user:rust-library-test", &loaded, &original)
                .is_err()
        );
        assert_eq!(
            library.catalog().faces["user:rust-library-test"].name(),
            "Edited"
        );
        fs::remove_dir_all(user.parent().unwrap()).unwrap();
    }

    #[test]
    fn duplicates_and_deletes_only_user_faces() {
        let (builtin, user) = roots();
        fs::create_dir_all(&builtin).unwrap();
        let source = face();
        fs::write(
            builtin.join(format!("{}.json", source.id())),
            source.to_json().unwrap(),
        )
        .unwrap();
        let library = FaceLibrary::new(&builtin, &user);
        let id = library
            .duplicate(&format!("builtin:{}", source.id()), Some("Copied Face"))
            .unwrap();
        let copied = library.get(&id).unwrap();
        assert_eq!(copied.name(), "Copied Face");
        assert_ne!(copied.id(), source.id());
        assert!(library.delete_user(&id).is_ok());
        assert!(library.get(&id).is_err());
        assert!(
            library
                .delete_user(&format!("builtin:{}", source.id()))
                .is_err()
        );
        fs::remove_dir_all(builtin.parent().unwrap()).unwrap();
    }

    #[test]
    fn refuses_symlinked_user_face() {
        let (builtin, user) = roots();
        fs::create_dir_all(&user).unwrap();
        let target = user.join("target.json");
        fs::write(&target, face().to_json().unwrap()).unwrap();
        let link = user.join("link.json");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let library = FaceLibrary::new(builtin, &user);
        assert!(
            library
                .catalog()
                .errors
                .iter()
                .any(|error| error.contains("regular JSON"))
        );
        fs::remove_dir_all(user.parent().unwrap()).unwrap();
    }
}
