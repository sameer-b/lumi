//! Offline regeneration of the curated catalog using native bundle/render checks.
use crate::{MAX_ENTRIES, MAX_PACKAGE, bundle, invalid, validate_index};
use lumi_renderer::{RenderAssets, live::LiveFace};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

/// Build a deterministic catalog without installing Faces or accessing a panel.
///
/// # Errors
/// Rejects unsafe bundles, filename/identity mismatches and rendering-budget failures.
pub fn build_index(root: &Path) -> io::Result<Vec<u8>> {
    let directory = root.join("community/faces");
    if !fs::symlink_metadata(&directory)?.is_dir() {
        return Err(invalid("Community Faces must be a regular directory."));
    }
    let mut paths = Vec::new();
    for (count, entry) in fs::read_dir(directory)?.enumerate() {
        if count >= 8192 {
            return Err(invalid("Community directory is too large."));
        }
        let entry = entry?;
        if entry
            .path()
            .extension()
            .is_some_and(|extension| extension == "lumiface")
        {
            paths.push(entry.path());
            if paths.len() > MAX_ENTRIES {
                return Err(invalid("Catalog supports at most 128 Faces."));
            }
        }
    }
    paths.sort();
    let mut entries = Vec::new();
    for path in paths {
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_file() || !(1..=MAX_PACKAGE as u64).contains(&metadata.len()) {
            return Err(invalid("Community bundles must be bounded regular files."));
        }
        let mut bytes = Vec::new();
        fs::File::open(&path)?
            .take(MAX_PACKAGE as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != metadata.len() || bytes.len() > MAX_PACKAGE {
            return Err(invalid(
                "Community bundle changed size or exceeds its byte limit.",
            ));
        }
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let length = bytes.len();
        let bundle = bundle::read_bundle_bytes(bytes).map_err(invalid)?;
        if path.file_stem().and_then(|stem| stem.to_str()) != Some(bundle.face.id()) {
            return Err(invalid("Bundle filename must match its Face ID."));
        }
        let mut live = LiveFace::new(
            bundle.face.compile(None).map_err(invalid)?,
            RenderAssets::with_system_default(bundle.assets).map_err(invalid)?,
            None,
        )
        .map_err(invalid)?;
        live.check_budget().map_err(invalid)?;
        let mut entry = serde_json::Map::new();
        for key in ["id", "name", "description", "author", "license"] {
            entry.insert(
                key.to_owned(),
                bundle
                    .face
                    .as_value()
                    .get(key)
                    .cloned()
                    .unwrap_or(json!("")),
            );
        }
        entry.insert(
            "path".into(),
            json!(format!("community/faces/{}.lumiface", bundle.face.id())),
        );
        entry.insert("sha256".into(), json!(digest));
        entry.insert("bytes".into(), json!(length));
        entries.push(Value::Object(entry));
    }
    let index = json!({"schema_version":1,"faces":entries});
    validate_index(&index)?;
    let mut output = serde_json::to_vec_pretty(&index)?;
    output.push(b'\n');
    if output.len() > crate::MAX_INDEX {
        return Err(invalid("Generated catalog exceeds its byte limit."));
    }
    Ok(output)
}

/// Validate every bundle before atomically replacing the curated index.
///
/// # Errors
/// Returns validation, rendering or durable-write failures.
pub fn update_index(root: &Path) -> io::Result<()> {
    let encoded = build_index(root)?;
    crate::atomic(&root.join("community/catalog.json"), &encoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shipped_catalog_regenerates_exactly_without_installation_or_networking() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(
            build_index(&root).unwrap(),
            include_bytes!("../../../community/catalog.json")
        );
    }
    #[test]
    fn bundle_filename_mismatch_is_rejected() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("community/faces");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("wrong-id.lumiface"),
            include_bytes!("../../../community/faces/focus-clock.lumiface"),
        )
        .unwrap();
        assert!(
            build_index(root.path())
                .unwrap_err()
                .to_string()
                .contains("filename")
        );
        let catalog = root.path().join("community/catalog.json");
        fs::write(&catalog, b"previous index").unwrap();
        assert!(update_index(root.path()).is_err());
        assert_eq!(fs::read(catalog).unwrap(), b"previous index");
    }
}
