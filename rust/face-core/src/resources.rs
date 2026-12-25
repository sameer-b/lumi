//! Read-only inventory of the exact resources used by the native Face library.
use crate::{FaceDocument, FaceError, builtin, font_catalog};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// Inventory embedded definitions, artwork, fonts and complete font notices.
///
/// # Errors
/// Rejects invalid definitions/catalog entries or missing embedded font resources.
pub fn manifest() -> Result<Value, FaceError> {
    let mut records = Map::new();
    let mut add = |path: String, bytes: &[u8]| -> Result<(), FaceError> {
        if records
            .insert(
                path,
                json!({"bytes":bytes.len(),"sha256":format!("{:x}",Sha256::digest(bytes))}),
            )
            .is_some()
        {
            return Err(FaceError::Invalid(
                "Duplicate embedded resource path.".into(),
            ));
        }
        Ok(())
    };
    for raw in builtin::FACES {
        let face = FaceDocument::parse(raw)?;
        add(
            format!("src/lumi/face_data/{}.json", face.id()),
            raw.as_bytes(),
        )?;
    }
    for (digest, bytes) in builtin::ARTWORK {
        if format!("{:x}", Sha256::digest(bytes)) != *digest {
            return Err(FaceError::Invalid(
                "Embedded artwork digest mismatch.".into(),
            ));
        }
        add(format!("src/lumi/face_data/artwork/{digest}.png"), bytes)?;
    }
    add(
        "src/lumi/font_data/catalog.json".into(),
        font_catalog::CATALOG_JSON.as_bytes(),
    )?;
    let catalog: Value = serde_json::from_str(font_catalog::CATALOG_JSON)
        .map_err(|error| FaceError::Invalid(error.to_string()))?;
    for font in catalog["fonts"]
        .as_array()
        .ok_or_else(|| FaceError::Invalid("Missing embedded font catalog.".into()))?
    {
        let text = |key: &str| {
            font[key]
                .as_str()
                .filter(|value| !value.is_empty() && !value.contains(['/', '\\']))
                .ok_or_else(|| FaceError::Invalid("Invalid embedded font catalog field.".into()))
        };
        let id = text("id")?;
        let description = font_catalog::asset_description(id, id)
            .ok_or_else(|| FaceError::Invalid("Missing or damaged embedded font.".into()))?;
        let bytes = font_catalog::bytes(id)
            .ok_or_else(|| FaceError::Invalid("Missing embedded font bytes.".into()))?;
        let notice = description["notice"]
            .as_str()
            .ok_or_else(|| FaceError::Invalid("Missing embedded font notice.".into()))?;
        add(format!("src/lumi/font_data/{}", text("file")?), bytes)?;
        add(
            format!("src/lumi/font_data/{}", text("license_file")?),
            notice.as_bytes(),
        )?;
    }
    Ok(Value::Object(records))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, fs, path::Path};
    #[test]
    fn embedded_inventory_matches_every_shipped_face_artwork_font_and_notice_byte() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut expected = BTreeMap::new();
        for directory in [
            "src/lumi/face_data",
            "src/lumi/face_data/artwork",
            "src/lumi/font_data",
        ] {
            for entry in fs::read_dir(root.join(directory)).unwrap() {
                let entry = entry.unwrap();
                if !entry.file_type().unwrap().is_file() {
                    continue;
                }
                let name = entry.file_name().into_string().unwrap();
                if ![".json", ".png", ".ttf", "-OFL.txt"]
                    .iter()
                    .any(|suffix| name.ends_with(suffix))
                {
                    continue;
                }
                let bytes = fs::read(entry.path()).unwrap();
                expected.insert(
                    format!("{directory}/{name}"),
                    json!({"bytes":bytes.len(),"sha256":format!("{:x}",Sha256::digest(bytes))}),
                );
            }
        }
        assert_eq!(manifest().unwrap(), json!(expected));
        assert!(
            builtin::ARTWORK
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0)
        );
    }
}
