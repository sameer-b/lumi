//! Offline pixel/mask parity gate against captured stable-application frames.
use image::ImageReader;
use lumi_face_core::{font_catalog, library::FaceLibrary};
use lumi_renderer::{FaceRenderer, RenderAssets, samples};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    error::Error,
    fs, io,
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let builtin = PathBuf::from(
        args.next()
            .ok_or("Pass built-in Face, reference and new output directories")?,
    );
    let reference = PathBuf::from(args.next().ok_or("Missing reference directory")?);
    let output = PathBuf::from(args.next().ok_or("Missing new output directory")?);
    if args.next().is_some() {
        return Err("Unexpected argument".into());
    }
    let manifest: Value = serde_json::from_slice(&fs::read(reference.join("manifest.json"))?)?;
    if manifest["schema_version"] != 1 || manifest["width"] != 480 || manifest["height"] != 480 {
        return Err("Unsupported reference manifest".into());
    }
    let font = font_catalog::bytes("inter").ok_or("Embedded Inter missing")?;
    verify_hash(font, &manifest["font_sha256"])?;
    fs::create_dir(&output)?;
    let library = FaceLibrary::new(&builtin, output.join("assets"));
    let catalog = library.catalog();
    if !catalog.errors.is_empty() {
        return Err(catalog.errors.join("; ").into());
    }
    let mut renderer = FaceRenderer::default();
    let mut reports = Vec::new();
    let mut exact = true;
    let mut seen = BTreeSet::new();
    let cases = manifest["cases"].as_array().ok_or("Missing cases")?;
    if catalog.faces.is_empty() || cases.len() != catalog.faces.len() * 2 {
        return Err("Every catalog Face requires normal and extreme captures".into());
    }
    for case in cases {
        let (id, stem, extreme) = case_identity(case, &builtin)?;
        if !seen.insert((id, extreme)) {
            return Err("Duplicate reference case".into());
        }
        let (expected, expected_mask) = expected_frame(&reference, &stem, case)?;
        let face = catalog
            .faces
            .get(id)
            .ok_or("Reference Face missing from catalog")?;
        let assets = RenderAssets {
            assets: library.render_assets(face)?,
            default_font: font.to_vec(),
        };
        let actual = renderer.render(
            &face.compile(None)?,
            &samples::metrics(extreme),
            &assets,
            480,
            480,
        )?;
        let bgra: Vec<u8> = actual
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        let actual_mask = lumi_protocol::encode_mask(&bgra, 480, 480, 65000)?;
        let (report, difference) =
            compare(&actual, expected.as_raw(), &actual_mask, &expected_mask);
        exact &= report["exact"] == true;
        image::save_buffer(
            output.join(format!("{stem}.png")),
            &actual,
            480,
            480,
            image::ColorType::Rgba8,
        )?;
        image::save_buffer(
            output.join(format!("{stem}-difference.png")),
            &difference,
            480,
            480,
            image::ColorType::Rgba8,
        )?;
        fs::write(output.join(format!("{stem}.mask")), actual_mask)?;
        reports.push(json!({"id":id, "extreme":extreme, "comparison":report}));
    }
    let report = json!({"exact":exact, "cases":reports});
    fs::write(
        output.join("report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!(
        "Compared {} cases. Exact parity: {exact}. Report: {}",
        reports.len(),
        output.join("report.json").display()
    );
    if !exact {
        return Err(io::Error::other(
            "Renderer parity gate failed; inspect the report and difference images",
        )
        .into());
    }
    Ok(())
}

fn case_identity<'a>(
    case: &'a Value,
    builtin: &Path,
) -> Result<(&'a str, String, bool), Box<dyn Error>> {
    let id = case["id"].as_str().ok_or("Missing Face ID")?;
    let name = id
        .strip_prefix("builtin:")
        .ok_or("Expected built-in Face")?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("Unsafe Face ID".into());
    }
    verify_hash(
        &fs::read(builtin.join(format!("{name}.json")))?,
        &case["face_sha256"],
    )?;
    let extreme = case["extreme"].as_bool().ok_or("Missing sample mode")?;
    let stem = format!("{name}-{}", if extreme { "extreme" } else { "normal" });
    if case["stem"] != stem {
        return Err("Unexpected reference filename".into());
    }
    Ok((id, stem, extreme))
}

fn expected_frame(
    reference: &Path,
    stem: &str,
    case: &Value,
) -> Result<(image::RgbaImage, Vec<u8>), Box<dyn Error>> {
    let mut reader = ImageReader::open(reference.join(format!("{stem}.png")))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(480);
    limits.max_image_height = Some(480);
    limits.max_alloc = Some(2 * 1024 * 1024);
    reader.limits(limits);
    let expected = reader.decode()?.into_rgba8();
    if expected.dimensions() != (480, 480) {
        return Err("Wrong reference dimensions".into());
    }
    verify_hash(expected.as_raw(), &case["rgba_sha256"])?;
    let mask = fs::read(reference.join(format!("{stem}.mask")))?;
    verify_hash(&mask, &case["mask_sha256"])?;
    Ok((expected, mask))
}

fn verify_hash(bytes: &[u8], expected: &Value) -> Result<(), Box<dyn Error>> {
    if expected.as_str() != Some(format!("{:x}", Sha256::digest(bytes)).as_str()) {
        return Err("Reference/input hash mismatch".into());
    }
    Ok(())
}

fn compare(actual: &[u8], expected: &[u8], mask: &[u8], expected_mask: &[u8]) -> (Value, Vec<u8>) {
    let mut changed_pixels = 0_u64;
    let mut changed_alpha = 0_u64;
    let mut absolute_error = 0_u64;
    let mut maximum = 0_u8;
    let mut difference = Vec::with_capacity(actual.len());
    for (a, b) in actual
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.as_chunks::<4>().0)
    {
        changed_pixels += u64::from(a != b);
        changed_alpha += u64::from(a[3] != b[3]);
        for (x, y) in a.iter().zip(b) {
            let delta = x.abs_diff(*y);
            maximum = maximum.max(delta);
            absolute_error += u64::from(delta);
        }
        difference.extend([
            a[0].abs_diff(b[0]),
            a[1].abs_diff(b[1]),
            a[2].abs_diff(b[2]),
            255,
        ]);
    }
    // Integer totals avoid hiding small regressions through rounded means.
    (
        json!({"exact": actual == expected && mask == expected_mask,
        "changed_pixels":changed_pixels, "changed_alpha_pixels":changed_alpha,
        "absolute_channel_error":absolute_error, "maximum_channel_error":maximum,
        "mask_exact":mask == expected_mask, "actual_mask_runs":mask.len()/5,
        "reference_mask_runs":expected_mask.len()/5}),
        difference,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parity_report_detects_color_alpha_and_protocol_differences_independently() {
        let (same, _) = compare(&[1, 2, 3, 4], &[1, 2, 3, 4], &[1], &[1]);
        assert_eq!(same["exact"], true);
        let (color, _) = compare(&[2, 2, 3, 4], &[1, 2, 3, 4], &[1], &[1]);
        assert_eq!(color["exact"], false);
        assert_eq!(color["absolute_channel_error"], 1);
        assert_eq!(color["changed_alpha_pixels"], 0);
        let (alpha, _) = compare(&[1, 2, 3, 5], &[1, 2, 3, 4], &[1], &[1]);
        assert_eq!(alpha["changed_alpha_pixels"], 1);
        let (mask, _) = compare(&[1, 2, 3, 4], &[1, 2, 3, 4], &[1], &[2]);
        assert_eq!(mask["exact"], false);
        assert_eq!(mask["changed_pixels"], 0);
        assert_eq!(mask["mask_exact"], false);
    }
}
