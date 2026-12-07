//! Opt-in, commit-pinned community Faces. Construction never starts networking.
use fs2::FileExt;
use lumi_face_core::{
    bundle::{self, FaceBundle},
    library::FaceLibrary,
};
use lumi_renderer::{RenderAssets, live::LiveFace};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub mod bundled;
#[cfg(feature = "network")]
pub mod https;
pub mod maintenance;

pub const REPOSITORY: &str = "sameer-b/lumi";
pub const MAX_INDEX: usize = 256 * 1024;
pub const MAX_PACKAGE: usize = 8 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 128;
const MAX_CACHED: usize = 16;
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024;

pub trait Fetch: Send {
    /// # Errors
    /// Returns download, HTTPS-policy, deadline, or byte-limit failures.
    fn fetch(&mut self, url: &str, limit: usize) -> io::Result<Vec<u8>>;
}
#[derive(Clone, Debug)]
pub struct Record {
    revision: String,
    index: Value,
}
#[derive(Clone, Debug)]
pub struct Entry {
    value: Value,
}
impl Record {
    #[must_use]
    pub fn revision(&self) -> &str {
        &self.revision
    }
    /// # Errors
    /// Rejects unsupported schemas, unsafe metadata, or an unpinned revision.
    pub fn from_value(value: &Value) -> io::Result<Self> {
        let revision = value["revision"]
            .as_str()
            .filter(|value| hex(value, 40))
            .ok_or_else(|| invalid("Catalog revision must be a repository commit SHA."))?;
        validate_index(&value["index"])?;
        Ok(Self {
            revision: revision.into(),
            index: value["index"].clone(),
        })
    }
    #[must_use]
    pub fn as_value(&self) -> Value {
        json!({"revision":self.revision,"index":self.index})
    }
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        self.index["faces"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|value| Entry {
                value: value.clone(),
            })
            .collect()
    }
    #[must_use]
    pub fn entry(&self, id: &str) -> Option<Entry> {
        self.entries()
            .into_iter()
            .find(|entry| entry.value["id"] == id)
    }
}
impl Entry {
    #[must_use]
    pub fn as_value(&self) -> &Value {
        &self.value
    }
}

/// # Errors
/// Rejects unknown fields, unsafe paths, duplicate IDs, or unbounded metadata.
pub fn validate_index(index: &Value) -> io::Result<()> {
    exact(index, &["schema_version", "faces"])?;
    if index["schema_version"].as_u64() != Some(1) {
        return Err(invalid("Unsupported community catalog schema."));
    }
    let faces = index["faces"]
        .as_array()
        .filter(|entries| entries.len() <= MAX_ENTRIES)
        .ok_or_else(|| invalid("Catalog supports at most 128 Faces."))?;
    let mut seen = BTreeSet::new();
    for entry in faces {
        exact(
            entry,
            &[
                "id",
                "name",
                "description",
                "author",
                "license",
                "path",
                "sha256",
                "bytes",
            ],
        )?;
        let id = entry["id"]
            .as_str()
            .filter(|id| slug(id))
            .ok_or_else(|| invalid("Catalog IDs must be unique slugs."))?;
        if !seen.insert(id) {
            return Err(invalid("Catalog IDs must be unique slugs."));
        }
        if entry["path"] != format!("community/faces/{id}.lumiface") {
            return Err(invalid(
                "Catalog paths must be canonical repository bundle paths.",
            ));
        }
        if !entry["sha256"].as_str().is_some_and(|value| hex(value, 64)) {
            return Err(invalid("Catalog bundles require SHA-256 digests."));
        }
        if !entry["bytes"]
            .as_u64()
            .is_some_and(|value| (1..=MAX_PACKAGE as u64).contains(&value))
        {
            return Err(invalid("Community bundles must fit 8 MiB."));
        }
        for (field, max) in [
            ("name", 64),
            ("description", 300),
            ("author", 80),
            ("license", 80),
        ] {
            let valid = entry[field].as_str().is_some_and(|text| {
                text.chars().count() <= max
                    && (field == "description" || !text.is_empty())
                    && lumi_settings::text_is_printable(text)
            });
            if !valid {
                return Err(invalid("Invalid catalog text metadata."));
            }
        }
    }
    Ok(())
}
#[derive(Clone)]
pub struct Catalog {
    directory: PathBuf,
}
impl Catalog {
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }
    /// Explicitly refresh at one commit; fall back only to a validated offline index.
    ///
    /// # Errors
    /// Returns a download/validation error when no valid cached record exists.
    pub fn refresh(&self, fetch: &mut dyn Fetch) -> io::Result<(Record, String)> {
        let refreshed = (|| {
            let reference: Value = serde_json::from_slice(&bounded(
                fetch,
                &format!("https://api.github.com/repos/{REPOSITORY}/git/ref/heads/master"),
                16_384,
            )?)
            .map_err(invalid)?;
            let revision = reference["object"]["sha"]
                .as_str()
                .filter(|value| hex(value, 40))
                .ok_or_else(|| invalid("Invalid catalog commit response."))?;
            let index: Value = serde_json::from_slice(&bounded(fetch,&format!("https://raw.githubusercontent.com/{REPOSITORY}/{revision}/community/catalog.json"),MAX_INDEX)?).map_err(invalid)?;
            Record::from_value(&json!({"revision":revision,"index":index}))
        })();
        let record = match refreshed {
            Ok(record) => record,
            Err(error) => {
                let cached = (|| {
                    let _lock = self.lock()?;
                    Record::from_value(
                        &serde_json::from_slice(&read(
                            &self.directory.join("index.json"),
                            MAX_INDEX + 1024,
                        )?)
                        .map_err(invalid)?,
                    )
                })();
                return cached
                    .map(|record| (record, format!("Offline cached catalog: {error}")))
                    .map_err(|_| invalid(format!("Community catalog unavailable: {error}")));
            }
        };
        let save = (|| {
            let _lock = self.lock()?;
            atomic(
                &self.directory.join("index.json"),
                &serde_json::to_vec(&record.as_value()).map_err(invalid)?,
            )
        })();
        let message = if save.is_ok() {
            "Catalog refreshed. Downloads are verified before import."
        } else {
            "Catalog refreshed; offline cache could not be saved."
        };
        Ok((record, message.into()))
    }

    /// Refresh explicitly, retaining the shipped examples when networking/cache fail.
    ///
    /// # Errors
    /// Returns an error if neither a fetched, cached, nor bundled catalog is valid.
    pub fn refresh_or_bundled(&self, fetch: &mut dyn Fetch) -> io::Result<(Record, String)> {
        self.refresh(fetch).or_else(|error| {
            Record::bundled().map(|record| {
                (
                    record,
                    format!("Using bundled offline community Faces. {error}"),
                )
            })
        })
    }
    /// Download the exact entry in a pinned record, checking cache and network bytes.
    ///
    /// # Errors
    /// Rejects entries outside the record and size/checksum mismatches.
    pub fn download(
        &self,
        fetch: &mut dyn Fetch,
        record: &Record,
        entry: &Entry,
    ) -> io::Result<Vec<u8>> {
        if !record
            .entries()
            .iter()
            .any(|known| known.value == entry.value)
        {
            return Err(invalid("Face is not in this pinned catalog."));
        }
        let size = usize::try_from(entry.value["bytes"].as_u64().unwrap_or(0)).map_err(invalid)?;
        let hash = entry.value["sha256"].as_str().unwrap_or("");
        let path = self.directory.join(format!("{hash}.lumiface"));
        if let Ok(_lock) = self.lock()
            && let Ok(bytes) = read(&path, size)
            && verified(&bytes, size, hash)
        {
            if let Ok(file) = regular(&path) {
                let _ = file.set_modified(SystemTime::now());
            }
            return Ok(bytes);
        }
        let bytes = bounded(
            fetch,
            &format!(
                "https://raw.githubusercontent.com/{REPOSITORY}/{}/{}",
                record.revision,
                entry.value["path"].as_str().unwrap_or("")
            ),
            size,
        )?;
        if !verified(&bytes, size, hash) {
            return Err(invalid("Community bundle checksum/size mismatch."));
        }
        if let Ok(_lock) = self.lock()
            && atomic(&path, &bytes).is_ok()
        {
            let _ = self.prune();
        }
        Ok(bytes)
    }
    /// Inspect a verified bundle and render its budget without installing any assets.
    ///
    /// # Errors
    /// Returns download, bundle metadata, asset, or rendering-budget errors.
    pub fn prepared(
        &self,
        fetch: &mut dyn Fetch,
        record: &Record,
        entry: &Entry,
        library: &FaceLibrary,
    ) -> io::Result<FaceBundle> {
        let bundle =
            bundle::read_bundle_bytes(self.download(fetch, record, entry)?).map_err(invalid)?;
        for field in ["id", "name", "description", "author", "license"] {
            if bundle.face.as_value().get(field).unwrap_or(&json!("")) != &entry.value[field] {
                return Err(invalid(
                    "Community bundle metadata does not match the catalog.",
                ));
            }
        }
        let assets = library
            .inspect_assets(&bundle.face, &bundle.assets)
            .map_err(invalid)?;
        let mut live = LiveFace::new(
            bundle.face.compile(None).map_err(invalid)?,
            RenderAssets::with_system_default(assets).map_err(invalid)?,
            None,
        )
        .map_err(invalid)?;
        live.check_budget().map_err(invalid)?;
        Ok(bundle)
    }
    /// # Errors
    /// Returns validation or conflict/persistence errors without applying to a panel.
    pub fn install(
        &self,
        fetch: &mut dyn Fetch,
        record: &Record,
        entry: &Entry,
        library: &FaceLibrary,
    ) -> io::Result<String> {
        let bundle = self.prepared(fetch, record, entry, library)?;
        library
            .import_document(&bundle.face, &bundle.assets)
            .map_err(invalid)
    }
    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.directory.join(".lock"))?;
        file.lock_exclusive()?;
        Ok(file)
    }
    fn prune(&self) -> io::Result<()> {
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.directory)? {
            let path = item?.path();
            if path.extension().is_none_or(|ext| ext != "lumiface")
                || !path
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| hex(value, 64))
            {
                continue;
            }
            let metadata = fs::symlink_metadata(&path)?;
            if metadata.is_file() && !metadata.file_type().is_symlink() {
                entries.push((metadata.modified()?, path, metadata.len()));
            }
        }
        entries.sort();
        let mut bytes = entries
            .iter()
            .fold(0_u64, |total, (_, _, size)| total.saturating_add(*size));
        let mut count = entries.len();
        for (_, path, size) in entries {
            if count <= MAX_CACHED && bytes <= MAX_CACHE_BYTES {
                break;
            }
            fs::remove_file(path)?;
            bytes -= size;
            count -= 1;
        }
        Ok(())
    }
}
fn regular(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Cache entry is not a regular file."));
    }
    Ok(file)
}
fn read(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let file = regular(path)?;
    if file.metadata()?.len() > limit as u64 {
        return Err(invalid("Cached catalog exceeds its byte limit."));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("Cached catalog exceeds its byte limit."));
    }
    Ok(bytes)
}
fn atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| invalid("Cache path has no parent."))?,
    )?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    File::open(
        path.parent()
            .ok_or_else(|| invalid("Cache path has no parent."))?,
    )?
    .sync_all()
}
fn bounded(fetch: &mut dyn Fetch, url: &str, limit: usize) -> io::Result<Vec<u8>> {
    let bytes = fetch.fetch(url, limit)?;
    if bytes.len() > limit {
        return Err(invalid("Catalog response exceeds its byte limit."));
    }
    Ok(bytes)
}
fn verified(bytes: &[u8], size: usize, hash: &str) -> bool {
    bytes.len() == size && format!("{:x}", Sha256::digest(bytes)) == hash
}
fn slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 48
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}
fn hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
fn exact(value: &Value, fields: &[&str]) -> io::Result<()> {
    if value.as_object().is_none_or(|map| {
        map.len() != fields.len() || map.keys().any(|key| !fields.contains(&key.as_str()))
    }) {
        return Err(invalid("Invalid catalog entry fields."));
    }
    Ok(())
}
fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, os::unix::fs::symlink};
    const INDEX: &str = include_str!("../../../community/catalog.json");
    const FIRST: &[u8] = include_bytes!("../../../community/faces/focus-clock.lumiface");
    const SECOND: &[u8] = include_bytes!("../../../community/faces/warm-telemetry.lumiface");
    struct MockFetch {
        responses: VecDeque<Vec<u8>>,
        urls: Vec<String>,
    }
    impl MockFetch {
        fn new(responses: Vec<Vec<u8>>) -> Self {
            Self {
                responses: responses.into(),
                urls: Vec::new(),
            }
        }
    }
    impl Fetch for MockFetch {
        fn fetch(&mut self, url: &str, _: usize) -> io::Result<Vec<u8>> {
            self.urls.push(url.into());
            self.responses
                .pop_front()
                .ok_or_else(|| io::Error::other("Offline"))
        }
    }
    fn record() -> Record {
        Record::from_value(&json!({"revision":"a".repeat(40),"index":serde_json::from_str::<Value>(INDEX).unwrap()})).unwrap()
    }
    #[test]
    fn shipped_catalog_bundles_are_verified_preflighted_and_only_explicitly_installed() {
        let root = tempfile::tempdir().unwrap();
        let library = FaceLibrary::embedded(root.path().join("faces"));
        let catalog = Catalog::new(root.path().join("cache"));
        for (entry, bytes) in record().entries().iter().zip([FIRST, SECOND]) {
            let mut fetch = MockFetch::new(vec![bytes.to_vec()]);
            let before = library.catalog().faces.len();
            let bundle = catalog
                .prepared(&mut fetch, &record(), entry, &library)
                .unwrap();
            assert_eq!(bundle.face.name(), entry.value["name"].as_str().unwrap());
            assert_eq!(library.catalog().faces.len(), before);
            let imported = catalog
                .install(&mut fetch, &record(), entry, &library)
                .unwrap();
            assert_eq!(library.get(&imported).unwrap().name(), bundle.face.name());
            assert_eq!(
                fetch.urls.len(),
                1,
                "Import must reuse verified cached bytes"
            );
        }
    }
    #[test]
    fn refresh_pins_one_revision_and_validates_offline_fallback() {
        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::new(root.path());
        let mut fetch = MockFetch::new(vec![
            serde_json::to_vec(&json!({"object":{"sha":"a".repeat(40)}})).unwrap(),
            INDEX.as_bytes().to_vec(),
        ]);
        let (fresh, _) = catalog.refresh(&mut fetch).unwrap();
        assert_eq!(fresh.as_value(), record().as_value());
        assert!(fetch.urls[1].contains(&format!("/{}/community/catalog.json", "a".repeat(40))));
        let (cached, message) = catalog.refresh(&mut fetch).unwrap();
        assert_eq!(cached.as_value(), fresh.as_value());
        assert!(message.starts_with("Offline cached"));
        fs::write(root.path().join("index.json"), b"{}").unwrap();
        assert!(
            catalog
                .refresh(&mut fetch)
                .unwrap_err()
                .to_string()
                .contains("unavailable")
        );
    }
    #[test]
    fn unsafe_metadata_unknown_fields_and_entries_outside_the_pin_are_rejected() {
        let original: Value = serde_json::from_str(INDEX).unwrap();
        for (key, value) in [
            ("path", json!("../../file")),
            ("sha256", json!("bad")),
            ("bytes", json!(MAX_PACKAGE + 1)),
            ("bytes", json!(true)),
            ("name", json!("bad\nname")),
            ("name", json!("hidden\u{200b}")),
            ("url", json!("https://malicious.invalid")),
            ("id", json!("../bad")),
        ] {
            let mut index = original.clone();
            index["faces"][0][key] = value;
            assert!(validate_index(&index).is_err(), "{key}");
        }
        let mut duplicate = original.clone();
        duplicate["faces"][1] = duplicate["faces"][0].clone();
        assert!(validate_index(&duplicate).is_err());
        let mut changed = record().as_value();
        changed["index"]["faces"][0]["name"] = json!("Changed");
        let other = Record::from_value(&changed).unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut fetch = MockFetch::new(vec![FIRST.to_vec()]);
        assert!(
            Catalog::new(root.path())
                .download(&mut fetch, &record(), &other.entries()[0])
                .is_err()
        );
        assert_eq!(fetch.urls.len(), 0);
    }
    #[test]
    fn tampered_cache_symlinks_bad_hashes_and_bundle_metadata_never_bypass_checks() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let catalog = Catalog::new(&cache);
        let record = record();
        let entry = &record.entries()[0];
        let mut fetch = MockFetch::new(vec![FIRST.to_vec()]);
        catalog.download(&mut fetch, &record, entry).unwrap();
        let path = cache.join(format!(
            "{}.lumiface",
            entry.value["sha256"].as_str().unwrap()
        ));
        fs::write(&path, b"tampered").unwrap();
        assert!(catalog.download(&mut fetch, &record, entry).is_err());
        let victim = root.path().join("victim");
        fs::write(&victim, b"preserve").unwrap();
        fs::remove_file(&path).unwrap();
        symlink(&victim, &path).unwrap();
        fetch.responses.push_back(FIRST.to_vec());
        assert_eq!(catalog.download(&mut fetch, &record, entry).unwrap(), FIRST);
        assert_eq!(fs::read(&victim).unwrap(), b"preserve");
        assert!(
            !fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let mut changed = record.as_value();
        changed["index"]["faces"][0]["name"] = json!("Imposter");
        let wrong = Record::from_value(&changed).unwrap();
        let library = FaceLibrary::embedded(root.path().join("faces"));
        let error = catalog
            .install(&mut fetch, &wrong, &wrong.entries()[0], &library)
            .unwrap_err();
        assert!(error.to_string().contains("metadata"));
        assert!(!root.path().join("faces").exists());
        fetch.responses.push_back(vec![0; MAX_INDEX + 1]);
        assert!(bounded(&mut fetch, "https://example.invalid", MAX_INDEX).is_err());
    }
    #[test]
    fn cache_pruning_limits_count_and_bytes_and_preserves_unowned_files() {
        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::new(root.path());
        fs::write(root.path().join("keep"), b"unowned").unwrap();
        for index in 0..17 {
            let path = root.path().join(format!("{index:064x}.lumiface"));
            fs::write(&path, b"x").unwrap();
            File::open(path)
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(index))
                .unwrap();
        }
        catalog.prune().unwrap();
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 17);
        assert!(!root.path().join(format!("{:064x}.lumiface", 0)).exists());
        for index in 1..17 {
            fs::remove_file(root.path().join(format!("{index:064x}.lumiface"))).unwrap();
        }
        for index in 0..9 {
            let file = File::create(root.path().join(format!("{index:064x}.lumiface"))).unwrap();
            file.set_len(MAX_PACKAGE as u64).unwrap();
        }
        catalog.prune().unwrap();
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 9);
        assert_eq!(fs::read(root.path().join("keep")).unwrap(), b"unowned");
    }
}
