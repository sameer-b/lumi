//! Bounded `.lumiface` ZIP import/export with manifest-to-blob integrity checks.

use crate::{FaceDocument, FaceError, MAX_MANIFEST_BYTES};
use image::{GenericImageView, ImageFormat, ImageReader, Limits};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read, Seek, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_PREVIEW_BYTES: u64 = 1024 * 1024;
const MAX_ASSETS: usize = 16;
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq)]
pub struct FaceBundle {
    pub face: FaceDocument,
    pub assets: BTreeMap<String, Vec<u8>>,
    pub preview_png: Option<Vec<u8>>,
}

/// Read a plain, bounded ZIP Face bundle and validate each required member.
///
/// # Errors
/// Returns an error for malformed manifests, unsafe/duplicate ZIP entries, oversize data, or hash mismatches.
pub fn read_bundle(path: &Path) -> Result<FaceBundle, FaceError> {
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(invalid("Select a regular Face bundle file."));
    }
    if !(22..=MAX_BUNDLE_BYTES).contains(&metadata.len()) {
        return Err(invalid("Bundles must fit 32 MiB."));
    }
    let bytes = fs::read(path).map_err(io_error)?;
    read_bundle_bytes(bytes)
}

/// Read a bundle supplied as bytes (useful for file pickers and in-memory imports).
///
/// # Errors
/// Returns an error for malformed manifests, unsafe/duplicate ZIP entries, oversize data, or hash mismatches.
pub fn read_bundle_bytes(bytes: Vec<u8>) -> Result<FaceBundle, FaceError> {
    let maximum = usize::try_from(MAX_BUNDLE_BYTES).unwrap_or(usize::MAX);
    if !(22..=maximum).contains(&bytes.len()) {
        return Err(invalid("Bundles must fit 32 MiB."));
    }
    preflight_zip(&bytes)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(zip_error)?;
    if !archive.comment().is_empty() || archive.len() > MAX_ASSETS + 2 {
        return Err(invalid(
            "Unsupported or oversized bundle directory; use a plain single-disk ZIP without comments/ZIP64.",
        ));
    }
    let mut names = BTreeSet::new();
    let mut unpacked_total = 0_u64;
    for index in 0..archive.len() {
        let file = archive.by_index(index).map_err(zip_error)?;
        let name = file.name().map_err(zip_error)?.into_owned();
        if !names.insert(name.clone()) {
            return Err(invalid("Duplicate or excessive bundle members."));
        }
        if file.is_dir()
            || file.is_symlink()
            || !file.comment().is_empty()
            || file.extra_data().is_some_and(|data| data.len() > 4096)
            || !matches!(
                file.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(invalid("Unsupported bundle member type."));
        }
        unpacked_total = unpacked_total
            .checked_add(file.size())
            .ok_or_else(|| invalid("Bundles must fit 32 MiB."))?;
        if unpacked_total > MAX_BUNDLE_BYTES {
            return Err(invalid("Bundle members exceed their 32 MiB budget."));
        }
    }
    let manifest_bytes = read_member(&mut archive, "face.json", MAX_MANIFEST_BYTES as u64)?;
    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|_| invalid("Invalid face JSON: input is not UTF-8."))?;
    let face = FaceDocument::parse(manifest_text)?;
    let manifest = face
        .as_value()
        .get("assets")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if manifest.len() > MAX_ASSETS {
        return Err(invalid("A Face can bundle at most 16 assets."));
    }
    let mut expected = BTreeSet::from(["face.json".to_owned()]);
    let mut assets = BTreeMap::new();
    for (name, asset) in manifest {
        let path = asset["path"]
            .as_str()
            .ok_or_else(|| invalid("Asset paths must be canonical assets/ID.extension paths."))?;
        if !expected.insert(path.to_owned()) {
            return Err(invalid("Duplicate or excessive bundle members."));
        }
        let length = asset["bytes"]
            .as_u64()
            .ok_or_else(|| invalid("Asset exceeds its image/font byte limit."))?;
        let blob = read_member(&mut archive, path, length)?;
        if blob.len() as u64 != length
            || format!("{:x}", Sha256::digest(&blob))
                != asset["sha256"].as_str().unwrap_or_default()
        {
            return Err(invalid(format!("Asset checksum/size mismatch: {name}")));
        }
        validate_asset_blob(asset["kind"].as_str().unwrap_or_default(), &blob)?;
        assets.insert(name, blob);
    }
    if names.contains("preview.png") {
        expected.insert("preview.png".into());
    }
    if names != expected {
        return Err(invalid(
            "Bundle members do not match the asset manifest or exceed its budget.",
        ));
    }
    let preview_png = if expected.contains("preview.png") {
        let preview = read_member(&mut archive, "preview.png", MAX_PREVIEW_BYTES)?;
        if !preview.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(invalid("Bundle preview must be a PNG image."));
        }
        Some(preview)
    } else {
        None
    };
    Ok(FaceBundle {
        face,
        assets,
        preview_png,
    })
}

fn preflight_zip(bytes: &[u8]) -> Result<(), FaceError> {
    let end_at = bytes.len() - 22;
    let end = &bytes[end_at..];
    let read_u16 = |offset: usize| u16::from_le_bytes([end[offset], end[offset + 1]]);
    let read_u32 = |offset: usize| {
        u32::from_le_bytes([
            end[offset],
            end[offset + 1],
            end[offset + 2],
            end[offset + 3],
        ])
    };
    let zip64_locator = end_at >= 4 && &bytes[end_at - 4..end_at] == b"PK\x06\x07";
    if &end[..4] != b"PK\x05\x06"
        || read_u16(4) != 0
        || read_u16(6) != 0
        || read_u16(8) != read_u16(10)
        || read_u16(8) as usize > MAX_ASSETS + 2
        || read_u16(20) != 0
        || read_u32(12) > 65_536
        || u64::from(read_u32(16)) + u64::from(read_u32(12)) != end_at as u64
        || zip64_locator
        || bytes.starts_with(b"PK\x06\x07")
    {
        return Err(invalid(
            "Unsupported or oversized bundle directory; use a plain single-disk ZIP without comments/ZIP64.",
        ));
    }
    Ok(())
}

/// Write a validated Face and its content-addressed assets as a `.lumiface` bundle.
///
/// # Errors
/// Returns an error when assets do not match the manifest or the destination cannot be written.
pub fn write_bundle(
    path: &Path,
    face: &FaceDocument,
    assets: &BTreeMap<String, Vec<u8>>,
    preview_png: Option<&[u8]>,
) -> Result<(), FaceError> {
    let expected_assets = face
        .as_value()
        .get("assets")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if assets.len() != expected_assets.len() {
        return Err(invalid(
            "Bundle members do not match the asset manifest or exceed its budget.",
        ));
    }
    let mut members = vec![("face.json".to_owned(), face.to_json()?.into_bytes())];
    for (name, asset) in expected_assets {
        let blob = assets
            .get(&name)
            .ok_or_else(|| invalid(format!("Asset checksum/size mismatch: {name}")))?;
        if blob.len() as u64 != asset["bytes"].as_u64().unwrap_or_default()
            || format!("{:x}", Sha256::digest(blob)) != asset["sha256"].as_str().unwrap_or_default()
        {
            return Err(invalid(format!("Asset checksum/size mismatch: {name}")));
        }
        validate_asset_blob(asset["kind"].as_str().unwrap_or_default(), blob)?;
        members.push((
            asset["path"].as_str().unwrap_or_default().to_owned(),
            blob.clone(),
        ));
    }
    if let Some(preview) = preview_png {
        if preview.len() as u64 > MAX_PREVIEW_BYTES || !preview.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(invalid("Bundle preview must be a bounded PNG image."));
        }
        members.push(("preview.png".into(), preview.to_vec()));
    }
    if members
        .iter()
        .map(|(_, data)| data.len() as u64)
        .sum::<u64>()
        > MAX_BUNDLE_BYTES
    {
        return Err(invalid("Bundle members exceed their 32 MiB budget."));
    }
    write_atomic_zip(path, members)
}

pub(crate) fn validate_asset_blob(kind: &str, bytes: &[u8]) -> Result<(), FaceError> {
    match kind {
        "font" => {
            if bytes.len() > 2 * 1024 * 1024 {
                return Err(invalid("Font exceeds 2 MiB."));
            }
            let face = ttf_parser::Face::parse(bytes, 0)
                .map_err(|_| invalid("Font decoder could not open the bundled font."))?;
            if !face.names().into_iter().any(|name| {
                name.name_id == ttf_parser::name_id::FAMILY && name.to_string().is_some()
            }) {
                return Err(invalid("Font does not contain a readable family name."));
            }
        }
        "image" => {
            if bytes.len() > 16 * 1024 * 1024 {
                return Err(invalid("Image exceeds 16 MiB."));
            }
            let mut reader = ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .map_err(|_| invalid("Image decoder could not identify the bundled image."))?;
            let format = reader
                .format()
                .ok_or_else(|| invalid("Images must be static PNG/JPEG/WebP."))?;
            if !matches!(
                format,
                ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
            ) {
                return Err(invalid("Images must be static PNG/JPEG/WebP."));
            }
            if format == ImageFormat::WebP
                && image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
                    .map_err(|_| invalid("Image decoder could not open the bundled image."))?
                    .has_animation()
            {
                return Err(invalid("Images must be static PNG/JPEG/WebP."));
            }
            let mut limits = Limits::default();
            limits.max_image_width = Some(4096);
            limits.max_image_height = Some(4096);
            limits.max_alloc = Some(64 * 1024 * 1024);
            reader.limits(limits);
            let image = reader
                .decode()
                .map_err(|_| invalid("Image decoder could not load the bundled image."))?;
            let (width, height) = image.dimensions();
            if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 4 * 1024 * 1024 {
                return Err(invalid(
                    "Image dimensions exceed 4096 pixels or four million pixels.",
                ));
            }
        }
        _ => return Err(invalid("Assets support static images and TTF/OTF fonts.")),
    }
    Ok(())
}

fn read_member<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    maximum: u64,
) -> Result<Vec<u8>, FaceError> {
    let file = archive.by_name(name).map_err(zip_error)?;
    if file.size() > maximum {
        return Err(invalid(if name == "face.json" {
            "Face manifest exceeds 256 KiB."
        } else if name == "preview.png" {
            "Bundle preview is oversized."
        } else {
            "Asset exceeds its image/font byte limit."
        }));
    }
    let length = usize::try_from(file.size())
        .map_err(|_| invalid("Bundle member exceeds its byte limit."))?;
    let mut data = Vec::with_capacity(length);
    file.take(maximum + 1)
        .read_to_end(&mut data)
        .map_err(io_error)?;
    if data.len() != length {
        return Err(invalid("Bundle member size does not match its directory."));
    }
    Ok(data)
}

fn write_atomic_zip(path: &Path, members: Vec<(String, Vec<u8>)>) -> Result<(), FaceError> {
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(io_error)?;
    let name = path
        .file_name()
        .ok_or_else(|| invalid("Choose a destination file."))?
        .to_string_lossy();
    let (temp_path, file) = loop {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), id));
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
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, data) in members {
            zip.start_file(name, options).map_err(zip_error)?;
            zip.write_all(&data).map_err(io_error)?;
        }
        let file = zip.finish().map_err(zip_error)?;
        file.sync_all().map_err(io_error)?;
        fs::rename(&temp_path, path).map_err(io_error)
    })();
    if outcome.is_err() {
        let _ = fs::remove_file(temp_path);
    }
    outcome
}

#[allow(clippy::needless_pass_by_value)]
fn zip_error(error: ZipError) -> FaceError {
    invalid(format!("Invalid Face bundle: {error}"))
}
#[allow(clippy::needless_pass_by_value)]
fn io_error(error: std::io::Error) -> FaceError {
    invalid(format!("Face bundle I/O failed: {error}"))
}
fn invalid(message: impl Into<String>) -> FaceError {
    FaceError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_bundle() -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "lumi-bundle-{}-{nonce}.lumiface",
            std::process::id()
        ))
    }

    #[test]
    fn writes_and_reads_embedded_font_and_preview() {
        let mut value: Value = serde_json::from_str(include_str!(
            "../../../src/lumi/face_data/default-performance.json"
        ))
        .unwrap();
        let description =
            crate::font_catalog::asset_description("oxanium", "lumi-oxanium").unwrap();
        value["defaults"]["font_family"] = Value::String("asset:lumi-oxanium".into());
        value["assets"] = Value::Object(Map::from_iter([("lumi-oxanium".into(), description)]));
        let face = FaceDocument::from_value(value).unwrap();
        let mut assets = BTreeMap::new();
        assets.insert(
            "lumi-oxanium".into(),
            crate::font_catalog::bytes("oxanium").unwrap().to_vec(),
        );
        let path = temporary_bundle();
        let preview = b"\x89PNG\r\n\x1a\npreview";
        write_bundle(&path, &face, &assets, Some(preview)).unwrap();
        let imported = read_bundle(&path).unwrap();
        assert_eq!(imported.face, face);
        assert_eq!(imported.assets, assets);
        assert_eq!(imported.preview_png.as_deref(), Some(preview.as_slice()));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn refuses_bundle_asset_hash_mismatch_before_writing() {
        let face = FaceDocument::parse(include_str!("../../../src/lumi/face_data/telemetry.json"))
            .unwrap();
        let path = temporary_bundle();
        let mut assets = BTreeMap::new();
        assets.insert("unexpected".into(), vec![1]);
        assert!(write_bundle(&path, &face, &assets, None).is_err());
        assert!(!path.exists());
    }
}
