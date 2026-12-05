//! Local JSON Face library with bounded reads and atomic, conflict-aware writes.

use crate::{FaceDocument, FaceError, MAX_MANIFEST_BYTES};
use fs2::FileExt;
use serde_json::Value;
use sha2::Digest;
use std::collections::{BTreeMap, btree_map::Entry};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
#[allow(clippy::struct_field_names)]
pub struct FaceLibrary {
    builtin_dir: PathBuf,
    user_dir: PathBuf,
    asset_dir: PathBuf,
    artwork_dir: PathBuf,
    embedded: bool,
}

#[derive(Debug, Default)]
pub struct Catalog {
    pub faces: BTreeMap<String, FaceDocument>,
    pub errors: Vec<String>,
}

impl FaceLibrary {
    #[must_use]
    pub fn new(builtin_dir: impl Into<PathBuf>, user_dir: impl Into<PathBuf>) -> Self {
        let builtin_dir = builtin_dir.into();
        let user_dir = user_dir.into();
        let asset_dir = user_dir.with_file_name("face-assets");
        let artwork_dir = builtin_dir.join("artwork");
        Self {
            builtin_dir,
            user_dir,
            asset_dir,
            artwork_dir,
            embedded: false,
        }
    }

    /// Use packaged resources without requiring an installed resource directory.
    #[must_use]
    pub fn embedded(user_dir: impl Into<PathBuf>) -> Self {
        let mut library = Self::new(PathBuf::new(), user_dir);
        library.embedded = true;
        library
    }

    /// Set the content-addressed user asset directory.
    #[must_use]
    pub fn with_asset_dir(mut self, asset_dir: impl Into<PathBuf>) -> Self {
        self.asset_dir = asset_dir.into();
        self
    }

    /// Set the directory containing checksum-named packaged Face artwork.
    #[must_use]
    pub fn with_artwork_dir(mut self, artwork_dir: impl Into<PathBuf>) -> Self {
        self.artwork_dir = artwork_dir.into();
        self
    }

    /// Read both bundled and user Faces, reporting invalid entries without hiding valid ones.
    pub fn catalog(&self) -> Catalog {
        let mut result = Catalog::default();
        if self.embedded {
            for source in crate::builtin::FACES {
                match FaceDocument::parse(source) {
                    Ok(face) => {
                        result.faces.insert(format!("builtin:{}", face.id()), face);
                    }
                    Err(error) => result
                        .errors
                        .push(format!("Bundled Face is invalid: {error}")),
                }
            }
        }
        for (namespace, directory) in [("builtin", &self.builtin_dir), ("user", &self.user_dir)] {
            if self.embedded && namespace == "builtin" {
                continue;
            }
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
        self.save_new_with_assets(face, &BTreeMap::new())
    }

    /// Add a user Face and materialize any supplied bundled assets.
    ///
    /// # Errors
    /// Returns an error if the ID conflicts, an asset cannot be verified, or writing fails.
    pub fn save_new_with_assets(
        &self,
        face: &FaceDocument,
        supplied: &BTreeMap<String, Vec<u8>>,
    ) -> Result<String, FaceError> {
        self.with_library_lock(|| {
            let destination = self.user_dir.join(format!("{}.json", face.id()));
            if destination.exists() || destination.symlink_metadata().is_ok() {
                return Err(invalid(
                    "A face already uses this ID. Change the Face ID to save a separate copy.",
                ));
            }
            self.materialize_assets(face, supplied)?;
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
        self.import_document(&face, &BTreeMap::new())
    }

    /// Import an already inspected snapshot without reopening its source path.
    ///
    /// # Errors
    /// Returns identity, asset, or persistence errors.
    pub fn import_document(
        &self,
        face: &FaceDocument,
        supplied: &BTreeMap<String, Vec<u8>>,
    ) -> Result<String, FaceError> {
        self.with_library_lock(|| {
            let destination = self.user_dir.join(format!("{}.json", face.id()));
            Self::check_import_destination(face, &destination)?;
            self.materialize_assets(face, supplied)?;
            self.persist(face, &destination)?;
            Ok(format!("user:{}", face.id()))
        })
    }

    /// Import a `.lumiface` bundle and materialize validated assets before adding its Face.
    ///
    /// # Errors
    /// Returns an error if the bundle is invalid, conflicts with the library, or storage fails.
    pub fn import_bundle(&self, path: &Path) -> Result<String, FaceError> {
        let bundle = crate::bundle::read_bundle(path)?;
        self.import_document(&bundle.face, &bundle.assets)
    }

    /// Save an edited copy with the reference's `-edit` naming, under the same
    /// library lock used by overwrite/import operations.
    ///
    /// # Errors
    /// Returns identity, asset, or persistence errors.
    pub fn save_edited_copy(&self, candidate: &FaceDocument) -> Result<String, FaceError> {
        self.with_library_lock(|| {
            let prefix = format!(
                "{}-edit",
                candidate.id().chars().take(30).collect::<String>()
            );
            let mut slug = prefix.clone();
            let mut number = 2_u64;
            loop {
                match self
                    .user_dir
                    .join(format!("{slug}.json"))
                    .symlink_metadata()
                {
                    Ok(_) => {
                        slug = format!("{prefix}-{number}");
                        number = number
                            .checked_add(1)
                            .ok_or_else(|| invalid("Could not generate a unique Face ID."))?;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                    Err(error) => return Err(io_error(error)),
                }
            }
            let mut value = candidate.as_value().clone();
            value["id"] = Value::String(slug.clone());
            let face = FaceDocument::from_value(value)?;
            self.materialize_assets(&face, &BTreeMap::new())?;
            self.persist(&face, &self.user_dir.join(format!("{slug}.json")))?;
            Ok(format!("user:{slug}"))
        })
    }

    /// Create and store a separately named copy of a catalog Face.
    ///
    /// # Errors
    /// Returns an error if the source Face is unavailable or writing fails.
    pub fn duplicate(&self, id: &str, name: Option<&str>) -> Result<String, FaceError> {
        self.duplicate_with_options(id, name, None)
    }

    /// Duplicate a Face while baking its selected options into portable defaults.
    ///
    /// # Errors
    /// Returns lookup, option validation, asset, or persistence errors.
    pub fn duplicate_with_options(
        &self,
        id: &str,
        name: Option<&str>,
        options: Option<&Value>,
    ) -> Result<String, FaceError> {
        let source = self.selected_document(id, options)?;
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
            self.materialize_assets(&copy, &BTreeMap::new())?;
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
        self.replace_user_with_assets(id, expected, candidate, &BTreeMap::new())
    }

    /// Replace a user Face while supplying updated or newly added asset bytes.
    ///
    /// # Errors
    /// Returns an error for stale/missing sources, invalid assets, or failed writes.
    pub fn replace_user_with_assets(
        &self,
        id: &str,
        expected: &FaceDocument,
        candidate: &FaceDocument,
        supplied: &BTreeMap<String, Vec<u8>>,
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
            self.materialize_assets(candidate, supplied)?;
            self.persist(candidate, &destination)?;
            Ok(id.to_owned())
        })
    }

    /// Export JSON Faces. Faces with embedded assets require the bundle implementation.
    ///
    /// # Errors
    /// Returns an error if lookup fails, the Face contains assets, or the destination cannot be written.
    pub fn export_json(&self, id: &str, path: &Path) -> Result<(), FaceError> {
        self.export_json_with_options(id, path, None)
    }

    /// Export selected options as defaults, retaining the plain-JSON asset guard.
    ///
    /// # Errors
    /// Returns lookup, option, asset-format, or persistence errors.
    pub fn export_json_with_options(
        &self,
        id: &str,
        path: &Path,
        options: Option<&Value>,
    ) -> Result<(), FaceError> {
        let face = self.selected_document(id, options)?;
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

    /// Export a Face and its stored assets as a `.lumiface` bundle.
    ///
    /// # Errors
    /// Returns an error if lookup/assets fail validation or the destination cannot be written.
    pub fn export_bundle(&self, id: &str, path: &Path) -> Result<(), FaceError> {
        self.export_bundle_with_options(id, path, None)
    }

    /// Export portable selected defaults and their validated assets.
    ///
    /// # Errors
    /// Returns lookup, option, asset, or persistence errors.
    pub fn export_bundle_with_options(
        &self,
        id: &str,
        path: &Path,
        options: Option<&Value>,
    ) -> Result<(), FaceError> {
        let face = self.selected_document(id, options)?;
        let assets = self.render_assets(&face)?;
        crate::bundle::write_bundle(path, &face, &assets, None)
    }

    fn selected_document(
        &self,
        id: &str,
        options: Option<&Value>,
    ) -> Result<FaceDocument, FaceError> {
        let source = self.get(id)?;
        source.with_options(options)
    }

    /// Load validated assets for an active Face snapshot, materializing packaged
    /// fonts/artwork only when their content-addressed user copy is absent.
    ///
    /// # Errors
    /// Returns an error for missing, changed, symlinked, or invalid assets.
    pub fn render_assets(
        &self,
        face: &FaceDocument,
    ) -> Result<BTreeMap<String, Vec<u8>>, FaceError> {
        let mut output = BTreeMap::new();
        if let Some(manifest) = face.as_value().get("assets").and_then(Value::as_object) {
            for (name, asset) in manifest {
                let path = self
                    .asset_dir
                    .join(asset["sha256"].as_str().unwrap_or_default());
                let data = match fs::symlink_metadata(path) {
                    Ok(_) => self.read_asset(asset)?,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        let data = self.read_packaged_asset(asset)?;
                        self.install_asset(asset, &data)?;
                        data
                    }
                    Err(error) => return Err(io_error(error)),
                };
                output.insert(name.clone(), data);
            }
        }
        Ok(output)
    }

    /// Inspect render assets without installing them. This permits bundle
    /// budget checks before any imported assets or Face files are published.
    ///
    /// # Errors
    /// Returns missing, changed, or invalid asset errors.
    pub fn inspect_assets(
        &self,
        face: &FaceDocument,
        supplied: &BTreeMap<String, Vec<u8>>,
    ) -> Result<BTreeMap<String, Vec<u8>>, FaceError> {
        let mut output = BTreeMap::new();
        if let Some(manifest) = face.as_value()["assets"].as_object() {
            for (name, asset) in manifest {
                let data = if let Some(data) = supplied.get(name) {
                    data.clone()
                } else {
                    let digest = asset["sha256"].as_str().unwrap_or_default();
                    match fs::symlink_metadata(self.asset_dir.join(digest)) {
                        Ok(_) => self.read_asset(asset)?,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            self.read_packaged_asset(asset)?
                        }
                        Err(error) => return Err(io_error(error)),
                    }
                };
                Self::verify_asset_bytes(asset, &data)?;
                crate::bundle::validate_asset_blob(
                    asset["kind"].as_str().unwrap_or_default(),
                    &data,
                )?;
                output.insert(name.clone(), data);
            }
        }
        Ok(output)
    }

    fn read_asset(&self, manifest: &Value) -> Result<Vec<u8>, FaceError> {
        let digest = manifest
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Assets require a SHA-256 digest."))?;
        let path = self.asset_dir.join(digest);
        let metadata = fs::symlink_metadata(&path).map_err(|_| {
            invalid("A bundled asset is missing; import the original .lumiface again.")
        })?;
        if metadata.file_type().is_symlink()
            || !metadata.is_file()
            || metadata.len() != manifest["bytes"].as_u64().unwrap_or_default()
        {
            return Err(invalid(
                "Bundled asset size changed; import the original .lumiface again.",
            ));
        }
        let data = fs::read(path).map_err(io_error)?;
        if format!("{:x}", sha2::Sha256::digest(&data)) != digest {
            return Err(invalid(
                "Bundled asset checksum changed; import the original .lumiface again.",
            ));
        }
        crate::bundle::validate_asset_blob(manifest["kind"].as_str().unwrap_or_default(), &data)?;
        Ok(data)
    }

    fn materialize_assets(
        &self,
        face: &FaceDocument,
        supplied: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(), FaceError> {
        let Some(manifest) = face.as_value().get("assets").and_then(Value::as_object) else {
            return Ok(());
        };
        for (name, asset) in manifest {
            let data = if let Some(data) = supplied.get(name) {
                data.clone()
            } else {
                let digest = asset["sha256"].as_str().unwrap_or_default();
                match fs::symlink_metadata(self.asset_dir.join(digest)) {
                    Ok(_) => self.read_asset(asset)?,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        self.read_packaged_asset(asset)?
                    }
                    Err(error) => return Err(io_error(error)),
                }
            };
            self.install_asset(asset, &data)?;
        }
        Ok(())
    }

    fn read_packaged_asset(&self, manifest: &Value) -> Result<Vec<u8>, FaceError> {
        let digest = manifest
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Assets require a SHA-256 digest."))?;
        if manifest["kind"] == "image" {
            if self.embedded {
                let bytes = crate::builtin::artwork(digest)
                    .ok_or_else(|| invalid("Packaged artwork is unavailable."))?;
                Self::verify_asset_bytes(manifest, bytes)?;
                crate::bundle::validate_asset_blob("image", bytes)?;
                return Ok(bytes.to_vec());
            }
            let path = self.artwork_dir.join(format!("{digest}.png"));
            let metadata = fs::symlink_metadata(&path).map_err(|_| {
                invalid("A bundled asset is missing; import the original .lumiface again.")
            })?;
            if metadata.file_type().is_symlink()
                || !metadata.is_file()
                || metadata.len() > 16 * 1024 * 1024
            {
                return Err(invalid(
                    "Packaged artwork changed; reinstall Lumi to repair it.",
                ));
            }
            let bytes = fs::read(path).map_err(io_error)?;
            Self::verify_asset_bytes(manifest, &bytes)?;
            crate::bundle::validate_asset_blob("image", &bytes)?;
            return Ok(bytes);
        }
        if manifest["kind"] == "font" {
            for id in [
                "inter",
                "roboto",
                "opensans",
                "jetbrainsmono",
                "firacode",
                "ibmplexmono",
                "sourcecodepro",
                "robotomono",
                "atkinsonhyperlegible",
                "spacegrotesk",
                "orbitron",
                "oxanium",
            ] {
                if let Some(bytes) = crate::font_catalog::bytes(id) {
                    let packaged_digest = crate::font_catalog::asset_description(id, "font")
                        .and_then(|asset| asset["sha256"].as_str().map(str::to_owned));
                    if packaged_digest.as_deref() == Some(digest) {
                        Self::verify_asset_bytes(manifest, bytes)?;
                        return Ok(bytes.to_vec());
                    }
                }
            }
        }
        Err(invalid(
            "A bundled asset is missing; import the original .lumiface again.",
        ))
    }

    fn verify_asset_bytes(manifest: &Value, data: &[u8]) -> Result<(), FaceError> {
        if manifest["bytes"].as_u64() != u64::try_from(data.len()).ok()
            || format!("{:x}", sha2::Sha256::digest(data))
                != manifest["sha256"].as_str().unwrap_or_default()
        {
            return Err(invalid("Asset checksum/size mismatch."));
        }
        Ok(())
    }

    fn check_import_destination(face: &FaceDocument, path: &Path) -> Result<(), FaceError> {
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                Err(invalid("Select a regular JSON face file."))
            }
            Ok(_) if read_definition(path)? != *face => Err(invalid(
                "A different face already uses this ID. Change the JSON id to import a separate face.",
            )),
            Ok(_) => Ok(()),
        }
    }

    fn install_asset(&self, manifest: &Value, data: &[u8]) -> Result<(), FaceError> {
        let digest = manifest
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Assets require a SHA-256 digest."))?;
        if manifest["bytes"].as_u64() != u64::try_from(data.len()).ok()
            || format!("{:x}", sha2::Sha256::digest(data)) != digest
        {
            return Err(invalid("Asset checksum/size mismatch."));
        }
        crate::bundle::validate_asset_blob(manifest["kind"].as_str().unwrap_or_default(), data)?;
        let destination = self.asset_dir.join(digest);
        if destination.exists() || destination.symlink_metadata().is_ok() {
            let stored = self.read_asset(manifest)?;
            if stored == data {
                return Ok(());
            }
            return Err(invalid(
                "Bundled asset checksum changed; import the original .lumiface again.",
            ));
        }
        fs::create_dir_all(&self.asset_dir).map_err(io_error)?;
        atomic_write(&destination, data)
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
    fn edited_copies_are_unique_under_concurrent_saves_and_keep_source_unchanged() {
        let (_, user) = roots();
        let library = FaceLibrary::embedded(&user);
        let original = library.get("builtin:telemetry").unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let threads: Vec<_> = (0..2)
            .map(|_| {
                let library = library.clone();
                let original = original.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    library.save_edited_copy(&original).unwrap()
                })
            })
            .collect();
        let mut ids: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        ids.sort();
        assert_eq!(ids, ["user:telemetry-edit", "user:telemetry-edit-2"]);
        assert_eq!(library.get("builtin:telemetry").unwrap(), original);
        fs::remove_dir_all(user.parent().unwrap()).unwrap();
    }

    #[test]
    fn portable_selected_options_do_not_upgrade_legacy_schema_without_a_feature_need() {
        let original = face();
        assert_eq!(original.schema_version(), 1);
        assert_eq!(original.with_options(None).unwrap().schema_version(), 1);
        assert_eq!(
            original
                .with_options(Some(&serde_json::json!({"frequency_unit":"MHz"})))
                .unwrap()
                .schema_version(),
            1
        );
        assert_eq!(
            original
                .with_options(Some(&serde_json::json!({"time_format":"12h"})))
                .unwrap()
                .schema_version(),
            6
        );
    }

    #[test]
    fn embedded_catalog_and_artwork_match_packaged_files_without_runtime_paths() {
        let (builtin, user) = roots();
        let embedded = FaceLibrary::embedded(&user);
        let disk = FaceLibrary::new(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/lumi/face_data"),
            &user,
        );
        let catalog = embedded.catalog();
        assert_eq!(catalog.faces.len(), 17);
        assert_eq!(catalog.errors, Vec::<String>::new());
        for (id, face) in catalog.faces {
            assert_eq!(face, disk.get(&id).unwrap());
            let blobs = embedded.render_assets(&face).unwrap();
            if let Some(assets) = face.as_value()["assets"].as_object() {
                for (name, manifest) in assets {
                    assert_eq!(
                        blobs[name].len() as u64,
                        manifest["bytes"].as_u64().unwrap()
                    );
                }
            }
        }
        assert!(!builtin.exists());
        fs::remove_dir_all(user.parent().unwrap()).unwrap();
    }

    #[test]
    fn selected_defaults_survive_duplicate_and_portable_bundle_export() {
        let (builtin, user) = roots();
        let library = FaceLibrary::new(&builtin, &user);
        let id = library.save_new(&face()).unwrap();
        let options = serde_json::json!({"frequency_unit":"GHz","time_format":"12h","font_family":"builtin:inter"});
        let duplicate = library
            .duplicate_with_options(&id, None, Some(&options))
            .unwrap();
        let copy = library.get(&duplicate).unwrap();
        assert_eq!(copy.as_value()["defaults"]["frequency_unit"], "GHz");
        assert_eq!(copy.as_value()["defaults"]["time_format"], "12h");
        assert!(
            copy.as_value()["defaults"]["font_family"]
                .as_str()
                .unwrap()
                .starts_with("asset:")
        );
        let path = user.parent().unwrap().join("selected.lumiface");
        library
            .export_bundle_with_options(&id, &path, Some(&options))
            .unwrap();
        let receiver = FaceLibrary::new(&builtin, user.parent().unwrap().join("imported"));
        let imported = receiver.import_bundle(&path).unwrap();
        assert_eq!(
            receiver.get(&imported).unwrap().as_value()["defaults"],
            copy.as_value()["defaults"]
        );
        assert!(
            library
                .export_json_with_options(&id, &path.with_extension("json"), Some(&options))
                .is_err()
        );
        fs::remove_dir_all(user.parent().unwrap()).unwrap();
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
    fn imports_and_reexports_bundled_font_assets() {
        let (builtin, user) = roots();
        let asset_root = user.with_file_name("asset-store");
        let incoming = user.with_file_name("incoming.lumiface");
        let outgoing = user.with_file_name("outgoing.lumiface");
        let mut value: Value = serde_json::from_str(include_str!(
            "../../../src/lumi/face_data/default-performance.json"
        ))
        .unwrap();
        value["id"] = Value::String("portable-font-test".into());
        value["defaults"]["font_family"] = Value::String("asset:lumi-oxanium".into());
        value["assets"] = Value::Object(serde_json::Map::from_iter([(
            "lumi-oxanium".into(),
            crate::font_catalog::asset_description("oxanium", "lumi-oxanium").unwrap(),
        )]));
        let face = FaceDocument::from_value(value).unwrap();
        let mut blobs = BTreeMap::new();
        blobs.insert(
            "lumi-oxanium".into(),
            crate::font_catalog::bytes("oxanium").unwrap().to_vec(),
        );
        crate::bundle::write_bundle(&incoming, &face, &blobs, None).unwrap();
        let library = FaceLibrary::new(&builtin, &user).with_asset_dir(&asset_root);
        let id = library.import_bundle(&incoming).unwrap();
        library.export_bundle(&id, &outgoing).unwrap();
        let round_trip = crate::bundle::read_bundle(&outgoing).unwrap();
        assert_eq!(round_trip.face, face);
        assert_eq!(round_trip.assets, blobs);
        fs::remove_file(incoming).unwrap();
        fs::remove_file(outgoing).unwrap();
        fs::remove_dir_all(user.parent().unwrap()).unwrap();
    }

    #[test]
    fn saving_a_face_with_a_selected_builtin_font_materializes_the_font() {
        let (builtin, user) = roots();
        let asset_root = user.with_file_name("asset-store");
        let source = FaceDocument::parse(include_str!(
            "../../../src/lumi/face_data/default-performance.json"
        ))
        .unwrap();
        let edited = crate::editor::FaceEditor::new(&source, None, None).unwrap();
        let face = FaceDocument::from_value(edited.document().clone()).unwrap();
        let library = FaceLibrary::new(&builtin, &user).with_asset_dir(&asset_root);
        let render_assets = library.render_assets(&face).unwrap();
        assert_eq!(
            render_assets["lumi-oxanium"],
            crate::font_catalog::bytes("oxanium").unwrap()
        );
        let id = library.save_new(&face).unwrap();
        let digest = face.as_value()["assets"]["lumi-oxanium"]["sha256"]
            .as_str()
            .unwrap();
        assert!(asset_root.join(digest).is_file());
        let exported = user.with_file_name("saved-face.lumiface");
        library.export_bundle(&id, &exported).unwrap();
        assert_eq!(crate::bundle::read_bundle(&exported).unwrap().face, face);
        fs::remove_file(exported).unwrap();
        fs::remove_dir_all(user.parent().unwrap()).unwrap();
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
