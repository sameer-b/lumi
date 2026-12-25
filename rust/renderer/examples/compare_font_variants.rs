//! Offline strict font/unit/clock/sensor parity gate against stable captures.
use lumi_face_core::{font_catalog, library::FaceLibrary};
use lumi_renderer::{FaceRenderer, RenderAssets, samples};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, error::Error, fs, io::Write, path::Path};
const EXPECTED: &str = include_str!("../fixtures/reference/font-variants.json");
const SOURCES: &str = include_str!("../fixtures/reference/font-variants-source.json");
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn verify_sources(root: &Path, source: &Value) -> Result<Vec<String>, Box<dyn Error>> {
    if source["schema_version"] != 1 {
        return Err("Unsupported source manifest".into());
    }
    for (id, expected) in source["faces"].as_object().ok_or("Missing Face hashes")? {
        if !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
            return Err("Invalid Face identity".into());
        }
        if hash(&fs::read(root.join(format!("{id}.json")))?)
            != expected.as_str().ok_or("Invalid Face hash")?
        {
            return Err(format!("Face source changed: {id}").into());
        }
    }
    let mut fonts = Vec::new();
    for (id, expected) in source["fonts"].as_object().ok_or("Missing font hashes")? {
        if hash(font_catalog::bytes(id).ok_or("Missing bundled font")?)
            != expected.as_str().ok_or("Invalid font hash")?
        {
            return Err(format!("Font source changed: {id}").into());
        }
        fonts.push(id.clone());
    }
    Ok(fonts)
}
fn compare_case(
    renderer: &mut FaceRenderer,
    face: &lumi_face_core::compile::CompiledFace,
    assets: &RenderAssets,
    n: usize,
    expected: &Value,
    key: &str,
) -> Result<Option<Value>, Box<dyn Error>> {
    let mut metrics = samples::metrics(n >= 4);
    metrics
        .samples
        .get_mut("clock.time")
        .ok_or("Missing clock sample")?
        .text = Some(["00:00", "11:59", "12:00", "23:59"][n % 4].into());
    if n == 8 {
        metrics.samples.remove("cpu.freq");
        metrics.samples.remove("gpu.temp");
    }
    if n == 9 {
        metrics.samples.clear();
    }
    let pixels = renderer.render(face, &metrics, assets, 480, 480)?;
    let actual = hash(&pixels);
    let wire = lumi_protocol::encode_overlay(&pixels, 480, 480, 65_000)?;
    let mut digest = Sha256::new();
    digest.update(&wire.bgra);
    digest.update(if wire.mask.is_empty() {
        &[0_u8, 0, 0, 0, 1]
    } else {
        wire.mask.as_slice()
    });
    let actual_wire = format!("{:x}", digest.finalize());
    let rgba = expected[0].as_str().ok_or("Missing reference pixel hash")?;
    let encoded = expected[1].as_str().ok_or("Missing reference wire hash")?;
    Ok((actual!=rgba || actual_wire!=encoded).then(||json!({"key":key,"rgba_expected":rgba,"rgba_actual":actual,"wire_expected":encoded,"wire_actual":actual_wire})))
}
fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let root = args
        .next()
        .ok_or("Pass built-in Face directory and new report filename")?;
    let output = args.next().ok_or("Missing new report filename")?;
    if args.next().is_some() {
        return Err("Unexpected argument".into());
    }
    let source: Value = serde_json::from_str(SOURCES)?;
    let expected: Value = serde_json::from_str(EXPECTED)?;
    let fonts = verify_sources(Path::new(&root), &source)?;
    let empty = tempfile::tempdir()?;
    let library = FaceLibrary::new(root, empty.path());
    let catalog = library.catalog();
    if !catalog.errors.is_empty() {
        return Err(catalog.errors.join("; ").into());
    }
    if catalog.faces.len()
        != source["faces"]
            .as_object()
            .ok_or("Missing Face sources")?
            .len()
    {
        return Err("Face catalog coverage changed".into());
    }
    let mut renderer = FaceRenderer::default();
    let mut seen = BTreeSet::new();
    let mut failures = Vec::new();
    for (id, document) in &catalog.faces {
        let assets = RenderAssets {
            assets: library.render_assets(document)?,
            default_font: font_catalog::bytes("inter")
                .ok_or("Missing Inter")?
                .to_vec(),
        };
        for font in &fonts {
            for unit in ["MHz", "GHz"] {
                for clock in ["24h", "12h"] {
                    let options = json!({"font_family":format!("builtin:{font}"),"frequency_unit":unit,"time_format":clock});
                    let face = document.compile(Some(&options))?;
                    for n in 0..10 {
                        let key = format!("{id}/{font}/{unit}/{clock}/{n}");
                        if let Some(failure) =
                            compare_case(&mut renderer, &face, &assets, n, &expected[&key], &key)?
                        {
                            failures.push(failure);
                        }
                        seen.insert(key);
                    }
                }
            }
        }
    }
    let keys: BTreeSet<_> = expected
        .as_object()
        .ok_or("Expected reference object")?
        .keys()
        .cloned()
        .collect();
    if seen != keys
        || seen.len() != usize::try_from(source["cases"].as_u64().ok_or("Missing case count")?)?
    {
        return Err("Incomplete reference coverage".into());
    }
    let report = json!({"cases":seen.len(),"exact":failures.is_empty(),"failures":failures});
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?
        .write_all(&serde_json::to_vec_pretty(&report)?)?;
    println!(
        "Compared {} pixel/wire cases. Exact parity: {}.",
        seen.len(),
        failures.is_empty()
    );
    if failures.is_empty() {
        Ok(())
    } else {
        Err("Font variant parity gate failed".into())
    }
}
