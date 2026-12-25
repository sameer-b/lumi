//! Shipped public community examples remain available without networking.
use crate::{Fetch, REPOSITORY, Record, hex, invalid};
use serde_json::{Value, json};
use std::io;

pub const REVISION: &str = "579a052da4814e728566320d84641b21d63fe6b4";
pub struct Bundled;
/// Hash the local catalog and every embedded community bundle without network I/O.
///
/// # Errors
/// Rejects invalid catalog metadata or missing/damaged embedded bundles.
pub fn resource_manifest() -> io::Result<Value> {
    use sha2::{Digest, Sha256};
    let mut records = serde_json::Map::new();
    let catalog = include_bytes!("../../../community/catalog.json");
    records.insert(
        "community/catalog.json".into(),
        json!({"bytes":catalog.len(),"sha256":format!("{:x}",Sha256::digest(catalog))}),
    );
    for entry in Record::bundled()?.entries() {
        let path = entry.as_value()["path"]
            .as_str()
            .ok_or_else(|| invalid("Missing bundled catalog path."))?
            .to_owned();
        let bytes = Bundled.fetch(
            &format!("https://raw.githubusercontent.com/{REPOSITORY}/{REVISION}/{path}"),
            crate::MAX_PACKAGE,
        )?;
        let hash = format!("{:x}", Sha256::digest(&bytes));
        if entry.as_value()["sha256"] != hash || entry.as_value()["bytes"] != bytes.len() {
            return Err(invalid("Embedded community bundle differs from catalog."));
        }
        records.insert(path, json!({"bytes":bytes.len(),"sha256":hash}));
    }
    Ok(Value::Object(records))
}
impl Record {
    /// # Errors
    /// Returns an error if the embedded public catalog is invalid.
    pub fn bundled() -> io::Result<Self> {
        let index: Value = serde_json::from_str(include_str!("../../../community/catalog.json"))
            .map_err(invalid)?;
        Self::from_value(&json!({"revision":REVISION,"index":index}))
    }
}
impl Fetch for Bundled {
    fn fetch(&mut self, url: &str, limit: usize) -> io::Result<Vec<u8>> {
        let prefix = format!("https://raw.githubusercontent.com/{REPOSITORY}/");
        let (revision, path) = url
            .strip_prefix(&prefix)
            .and_then(|path| path.split_once('/'))
            .filter(|(revision, _)| hex(revision, 40))
            .ok_or_else(|| invalid("Online catalog is unavailable."))?;
        let _ = revision;
        let bytes = match path {
            "community/faces/focus-clock.lumiface" => {
                include_bytes!("../../../community/faces/focus-clock.lumiface").as_slice()
            }
            "community/faces/warm-telemetry.lumiface" => {
                include_bytes!("../../../community/faces/warm-telemetry.lumiface").as_slice()
            }
            _ => {
                return Err(invalid(
                    "This Face is not available in the bundled offline catalog.",
                ));
            }
        };
        if bytes.len() > limit {
            return Err(invalid("Catalog response exceeds its byte limit."));
        }
        Ok(bytes.to_vec())
    }
}
#[must_use]
pub fn fetcher() -> Box<dyn Fetch> {
    #[cfg(feature = "network")]
    {
        Box::new(Online {
            remote: crate::https::Https::default(),
        })
    }
    #[cfg(not(feature = "network"))]
    {
        Box::new(Bundled)
    }
}
#[cfg(feature = "network")]
struct Online {
    remote: crate::https::Https,
}
#[cfg(feature = "network")]
impl Fetch for Online {
    fn fetch(&mut self, url: &str, limit: usize) -> io::Result<Vec<u8>> {
        self.remote
            .fetch(url, limit)
            .or_else(|error| Bundled.fetch(url, limit).or(Err(error)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_inventory_matches_every_shipped_catalog_bundle() {
        use sha2::{Digest, Sha256};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest = resource_manifest().unwrap();
        let records = manifest.as_object().unwrap();
        let mut paths = vec!["community/catalog.json".to_owned()];
        for entry in std::fs::read_dir(root.join("community/faces")).unwrap() {
            let entry = entry.unwrap();
            if entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "lumiface")
            {
                paths.push(format!(
                    "community/faces/{}",
                    entry.file_name().to_str().unwrap()
                ));
            }
        }
        assert_eq!(records.len(), paths.len());
        for path in paths {
            let bytes = std::fs::read(root.join(&path)).unwrap();
            assert_eq!(records[&path]["bytes"], bytes.len());
            assert_eq!(
                records[&path]["sha256"],
                format!("{:x}", Sha256::digest(bytes))
            );
        }
    }
    #[test]
    fn shipped_community_faces_work_offline_without_installing_during_preview() {
        let root = tempfile::tempdir().unwrap();
        let catalog = crate::Catalog::new(root.path().join("cache"));
        assert!(!root.path().join("cache").exists());
        let (record, message) = catalog.refresh_or_bundled(&mut Bundled).unwrap();
        assert_eq!(record.revision(), REVISION);
        assert!(message.contains("bundled offline"));
        let library = lumi_face_core::library::FaceLibrary::embedded(root.path().join("faces"));
        let entry = record.entry("focus-clock").unwrap();
        let bundle = catalog
            .prepared(&mut Bundled, &record, &entry, &library)
            .unwrap();
        assert_eq!(bundle.face.id(), "focus-clock");
        assert!(!root.path().join("faces").exists());
        assert!(
            Bundled
                .fetch("https://example.invalid/untrusted", 1024)
                .is_err()
        );
    }
}
