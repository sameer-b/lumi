//! Content-addressed conversion outputs with serialized upload leases.

use fs2::FileExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 128;

#[derive(Clone, Debug)]
pub struct ConversionCache {
    directory: PathBuf,
}

/// Holds the cross-process cache lock until the consumer finishes its upload.
pub struct Lease {
    _lock: File,
    file: File,
    path: PathBuf,
}

impl Lease {
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn file(&mut self) -> &mut File {
        &mut self.file
    }
}

impl ConversionCache {
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.directory)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.directory.join(".lock"))?;
        lock.lock_exclusive()?;
        Ok(lock)
    }

    /// Build only cache misses, publish only complete outputs, and keep outputs
    /// protected against pruning until the returned lease is dropped.
    ///
    /// # Errors
    /// Rejects unsupported suffixes, nonregular inputs, changed sources, empty
    /// or oversized output, and any conversion or persistence failure.
    pub fn prepared<F>(
        &self,
        source: &Path,
        recipe: &Value,
        suffix: &str,
        build: F,
    ) -> io::Result<Lease>
    where
        F: FnOnce(&mut File, &mut File) -> io::Result<()>,
    {
        self.prepared_checked(source, recipe, suffix, None, build)
    }

    /// Prepare against the exact source loaded by an interactive preview.
    /// # Errors
    /// Rejects changed preview sources before conversion or cached output reuse.
    pub fn prepared_checked<F>(
        &self,
        source: &Path,
        recipe: &Value,
        suffix: &str,
        expected: Option<&str>,
        build: F,
    ) -> io::Result<Lease>
    where
        F: FnOnce(&mut File, &mut File) -> io::Result<()>,
    {
        if !matches!(suffix, ".mp4" | ".png") {
            return Err(invalid("Unsupported conversion output type."));
        }
        let lock = self.lock()?;
        self.cleanup()?;
        self.prune(None)?;
        let mut input = regular(source)?;
        let fingerprint = digest(&mut input)?;
        if let Some(expected) = expected {
            if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(invalid("Invalid preview source fingerprint."));
            }
            if !expected.eq_ignore_ascii_case(&fingerprint) {
                return Err(invalid(
                    "Media source changed since preview; reload it before applying.",
                ));
            }
        }

        // Separate codec recipes from the Python/libx264 cache. Native encoder
        // output must never be mistaken for an already-qualified legacy output.
        let key = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&json!([
                "rust-native-1",
                fingerprint,
                source
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase(),
                suffix,
                recipe
            ]))?)
        );
        let output = self.directory.join(format!("{key}{suffix}"));
        if !valid(&output) {
            let mut temporary = tempfile::Builder::new()
                .prefix(".lumi-convert-")
                .suffix(suffix)
                .tempfile_in(&self.directory)?;
            build(&mut input, temporary.as_file_mut())?;
            let size = temporary.as_file().metadata()?.len();
            if size == 0 || size > MAX_BYTES {
                return Err(invalid("Prepared media must be nonempty and fit 512 MiB."));
            }
            if digest(&mut regular(source)?)? != fingerprint {
                return Err(invalid(
                    "Source changed during conversion; retry with a completed file.",
                ));
            }
            let record = json!({"schema_version": 1, "size": size,
                "sha256": digest(temporary.as_file_mut())?});
            temporary.as_file().sync_all()?;
            temporary.persist(&output).map_err(|error| error.error)?;
            let mut metadata = tempfile::Builder::new()
                .prefix(".lumi-convert-")
                .tempfile_in(&self.directory)?;
            metadata.write_all(&serde_json::to_vec(&record)?)?;
            metadata.as_file().sync_all()?;
            metadata
                .persist(output.with_extension("json"))
                .map_err(|error| error.error)?;
            File::open(&self.directory)?.sync_all()?;
        }
        let file = regular(&output)?;
        file.set_modified(SystemTime::now())?;
        self.prune(Some(&output))?;
        Ok(Lease {
            _lock: lock,
            file,
            path: output,
        })
    }

    /// # Errors
    /// Returns directory, locking, or deletion errors. Active leases finish first.
    pub fn clear(&self) -> io::Result<()> {
        let _lock = self.lock()?;
        for (_, path, _) in self.entries()? {
            remove(&path)?;
        }
        self.cleanup()
    }

    /// Inspect regenerable outputs without creating or locking an absent cache.
    ///
    /// # Errors
    /// Returns directory inspection or metadata errors.
    pub fn info(&self) -> io::Result<Value> {
        let entries = match self.entries() {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        Ok(
            json!({"directory":self.directory,"entries":entries.len(),"bytes":entries.iter().map(|entry|entry.2).sum::<u64>(),"max_entries":MAX_ENTRIES,"max_bytes":MAX_BYTES}),
        )
    }

    fn entries(&self) -> io::Result<Vec<(SystemTime, PathBuf, u64)>> {
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.directory)? {
            let item = item?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            if owned(&name) && item.file_type()?.is_file() {
                let info = match item.metadata() {
                    Ok(info) => info,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                entries.push((info.modified()?, item.path(), info.len()));
            }
        }
        entries.sort();
        Ok(entries)
    }

    fn prune(&self, protected: Option<&Path>) -> io::Result<()> {
        let entries = self.entries()?;
        let mut total: u64 = entries.iter().map(|entry| entry.2).sum();
        let mut count = entries.len();
        for (_, path, size) in entries {
            if total <= MAX_BYTES && count <= MAX_ENTRIES {
                break;
            }
            if Some(path.as_path()) != protected {
                remove(&path)?;
                total -= size;
                count -= 1;
            }
        }
        Ok(())
    }

    fn cleanup(&self) -> io::Result<()> {
        for item in fs::read_dir(&self.directory)? {
            let item = item?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            let path = item.path();
            let orphan = name.strip_suffix(".json").is_some_and(key)
                && !path.with_extension("mp4").is_file()
                && !path.with_extension("png").is_file();
            if (name.starts_with(".lumi-convert-") || orphan) && !item.file_type()?.is_dir() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }
}

fn key(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn owned(name: &str) -> bool {
    name.strip_suffix(".mp4")
        .or_else(|| name.strip_suffix(".png"))
        .is_some_and(key)
}
fn regular(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Media must be a regular file."));
    }
    Ok(file)
}
fn digest(file: &mut File) -> io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut block = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut block)?;
        if read == 0 {
            break;
        }
        hash.update(&block[..read]);
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(format!("{:x}", hash.finalize()))
}
fn valid(path: &Path) -> bool {
    (|| -> io::Result<bool> {
        let mut file = regular(path)?;
        let size = file.metadata()?.len();
        if size == 0 || size > MAX_BYTES {
            return Ok(false);
        }
        let metadata = regular(&path.with_extension("json"))?;
        let mut bytes = Vec::new();
        metadata.take(4097).read_to_end(&mut bytes)?;
        let record: Value = serde_json::from_slice(&bytes)?;
        Ok(record == json!({"schema_version": 1, "size": size, "sha256": digest(&mut file)?}))
    })()
    .unwrap_or(false)
}
fn remove(path: &Path) -> io::Result<()> {
    for path in [path.to_path_buf(), path.with_extension("json")] {
        match fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            result => result?,
        }
    }
    Ok(())
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_verified_outputs_and_rebuilds_tampered_content() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("input");
        fs::write(&source, b"source").unwrap();
        let cache = ConversionCache::new(dir.path().join("cache"));
        let lease = cache
            .prepared(&source, &json!({"rotate": 90}), ".mp4", |_, out| {
                out.write_all(b"converted")
            })
            .unwrap();
        let path = lease.path().to_path_buf();
        drop(lease);
        let lease = cache
            .prepared(&source, &json!({"rotate": 90}), ".mp4", |_, _| {
                panic!("cache miss")
            })
            .unwrap();
        drop(lease);
        fs::write(&path, b"tampered!").unwrap();
        let mut lease = cache
            .prepared(&source, &json!({"rotate": 90}), ".mp4", |_, out| {
                out.write_all(b"repaired")
            })
            .unwrap();
        let mut bytes = Vec::new();
        lease.file().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"repaired");
    }

    #[test]
    fn leases_hold_cross_process_lock_and_pruning_limits_count_and_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("input");
        fs::write(&source, b"source").unwrap();
        let cache = ConversionCache::new(dir.path().join("cache"));
        fs::create_dir_all(&cache.directory).unwrap();
        for index in 0..130 {
            fs::write(cache.directory.join(format!("{index:064x}.mp4")), b"old").unwrap();
        }
        let lease = cache
            .prepared(&source, &Value::Null, ".mp4", |_, out| {
                out.write_all(b"new")
            })
            .unwrap();
        assert_eq!(cache.entries().unwrap().len(), MAX_ENTRIES);
        let competing = OpenOptions::new()
            .read(true)
            .write(true)
            .open(cache.directory.join(".lock"))
            .unwrap();
        assert_eq!(
            competing.try_lock_exclusive().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        let protected = lease.path().to_path_buf();
        drop(lease);
        competing.try_lock_exclusive().unwrap();
        drop(competing);
        // A sparse oversized output exercises byte pruning without allocating
        // half a gigabyte of test memory or disk blocks.
        let oversized = cache.directory.join(format!("{:064x}.mp4", 999));
        let sparse = File::create(&oversized).unwrap();
        sparse.set_len(MAX_BYTES + 1).unwrap();
        drop(sparse);
        cache.prune(Some(&protected)).unwrap();
        assert!(!oversized.exists());
        assert!(protected.exists());
        cache.clear().unwrap();
        assert_eq!(cache.entries().unwrap(), Vec::new());
    }

    #[test]
    fn cache_symlinks_cannot_overwrite_or_delete_external_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("input");
        fs::write(&source, b"source").unwrap();
        let cache = ConversionCache::new(dir.path().join("cache"));
        let lease = cache
            .prepared(&source, &Value::Null, ".png", |_, out| {
                out.write_all(b"first")
            })
            .unwrap();
        let path = lease.path().to_path_buf();
        drop(lease);
        let external = dir.path().join("external");
        fs::write(&external, b"keep").unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&external, &path).unwrap();
        let lease = cache
            .prepared(&source, &Value::Null, ".png", |_, out| {
                out.write_all(b"rebuilt")
            })
            .unwrap();
        assert_eq!(fs::read(lease.path()).unwrap(), b"rebuilt");
        drop(lease);
        cache.clear().unwrap();
        assert_eq!(fs::read(&external).unwrap(), b"keep");
    }

    #[test]
    fn failed_or_changed_sources_never_publish_and_clear_preserves_unowned_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("input");
        fs::write(&source, b"source").unwrap();
        let cache = ConversionCache::new(dir.path().join("cache"));
        assert!(
            cache
                .prepared(&source, &Value::Null, ".mp4", |_, out| {
                    out.write_all(b"partial")?;
                    Err(io::Error::other("encoder failed"))
                })
                .is_err()
        );
        assert_eq!(cache.entries().unwrap(), Vec::new());
        assert!(
            cache
                .prepared(&source, &Value::Null, ".mp4", |_, out| {
                    out.write_all(b"converted")?;
                    fs::write(&source, b"changed")
                })
                .is_err()
        );
        assert_eq!(cache.entries().unwrap(), Vec::new());
        fs::write(cache.directory.join("personal.mp4"), b"keep").unwrap();
        cache.clear().unwrap();
        assert!(cache.directory.join("personal.mp4").exists());
    }
}
