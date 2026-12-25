//! Deterministic synthetic Face captures; never opens a panel or user library.
use crate::Result;
use lumi_face_core::{font_catalog, library::FaceLibrary};
use lumi_renderer::{FaceRenderer, RenderAssets, samples};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

fn capture_case(
    renderer: &mut FaceRenderer,
    face: &lumi_face_core::compile::CompiledFace,
    assets: &RenderAssets,
    index: usize,
) -> Result<Value> {
    let mut metrics = samples::metrics(index >= 4);
    metrics
        .samples
        .get_mut("clock.time")
        .ok_or("Missing sample clock")?
        .text = Some(["00:00", "11:59", "12:00", "23:59"][index % 4].into());
    if index == 8 {
        metrics.samples.remove("cpu.freq");
        metrics.samples.remove("gpu.temp");
    }
    if index == 9 {
        metrics.samples.clear();
    }
    let rgba = renderer.render(face, &metrics, assets, 480, 480)?;
    let wire = lumi_protocol::encode_overlay(&rgba, 480, 480, 65_000)?;
    let mut hash = Sha256::new();
    hash.update(&wire.bgra);
    // The stable encoder emits a single clear run for a fully empty mask.
    hash.update(if wire.mask.is_empty() {
        &[0, 0, 0, 0, 1]
    } else {
        wire.mask.as_slice()
    });
    Ok(json!([
        format!("{:x}", Sha256::digest(&rgba)),
        format!("{:x}", hash.finalize())
    ]))
}

pub fn capture(output: &Path) -> Result<usize> {
    if fs::symlink_metadata(output).is_ok() {
        return Err("Choose a new frame capture output filename.".into());
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    let empty = tempfile::tempdir()?;
    let library = FaceLibrary::embedded(empty.path().join("faces"));
    let catalog = library.catalog();
    if !catalog.errors.is_empty() || catalog.faces.is_empty() {
        return Err(format!("Invalid embedded Face catalog: {:?}", catalog.errors).into());
    }
    let font_catalog: Value = serde_json::from_str(font_catalog::CATALOG_JSON)?;
    let fonts = font_catalog["fonts"]
        .as_array()
        .filter(|fonts| !fonts.is_empty())
        .ok_or("Missing font catalog")?;
    let mut renderer = FaceRenderer::default();
    let mut results = Map::new();
    for (id, document) in &catalog.faces {
        let assets = RenderAssets {
            assets: library.render_assets(document)?,
            default_font: font_catalog::bytes("inter")
                .ok_or("Missing Inter")?
                .to_vec(),
        };
        for font in fonts {
            let font = font["id"].as_str().ok_or("Invalid font ID")?;
            for unit in ["MHz", "GHz"] {
                for clock in ["24h", "12h"] {
                    let options = json!({"font_family":format!("builtin:{font}"),"frequency_unit":unit,"time_format":clock});
                    let face = document.compile(Some(&options))?;
                    for index in 0..10 {
                        results.insert(
                            format!("{id}/{font}/{unit}/{clock}/{index}"),
                            capture_case(&mut renderer, &face, &assets, index)?,
                        );
                    }
                }
            }
        }
    }
    let count = results.len();
    serde_json::to_writer(staged.as_file_mut(), &results)?;
    staged.write_all(b"\n")?;
    staged.as_file().sync_all()?;
    staged.persist_noclobber(output)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_boundaries_missing_sensors_and_wire_bytes_match_independent_reference() {
        let expected: Value = serde_json::from_str(include_str!(
            "../../renderer/fixtures/reference/font-variants.json"
        ))
        .unwrap();
        let empty = tempfile::tempdir().unwrap();
        let library = FaceLibrary::embedded(empty.path().join("faces"));
        let document = library.get("builtin:telemetry").unwrap();
        let assets = RenderAssets {
            assets: library.render_assets(&document).unwrap(),
            default_font: font_catalog::bytes("inter").unwrap().to_vec(),
        };
        let face = document
            .compile(Some(
                &json!({"font_family":"builtin:inter","frequency_unit":"MHz","time_format":"24h"}),
            ))
            .unwrap();
        let mut renderer = FaceRenderer::default();
        for index in 0..10 {
            let key = format!("builtin:telemetry/inter/MHz/24h/{index}");
            assert_eq!(
                capture_case(&mut renderer, &face, &assets, index).unwrap(),
                expected[&key],
                "{key}"
            );
        }
    }
    #[test]
    fn existing_files_and_links_are_never_replaced() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("personal.json");
        fs::write(&target, b"personal data").unwrap();
        assert!(capture(&target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"personal data");
        let link = root.path().join("dangling.json");
        std::os::unix::fs::symlink(root.path().join("absent"), &link).unwrap();
        assert!(capture(&link).is_err());
        assert!(link.symlink_metadata().unwrap().is_symlink());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    }
}
