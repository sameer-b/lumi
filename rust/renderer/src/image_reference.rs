//! Independent image-widget captures cover sampling, clipping and paste modes.
use crate::{CompiledFace, FaceRenderer, RenderAssets, RenderMetrics};
use image::{DynamicImage, ImageFormat, RgbaImage};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Cursor};
#[test]
fn image_widgets_match_3900_independent_resize_alpha_and_clipping_captures() {
    let fixture: Value =
        serde_json::from_str(include_str!("../fixtures/image-widget-cases.json")).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let mut renderer = FaceRenderer::default();
    let mut count = 0;
    for (index, item) in fixture["sources"].as_array().unwrap().iter().enumerate() {
        let width = u32::try_from(item["size"][0].as_u64().unwrap()).unwrap();
        let height = u32::try_from(item["size"][1].as_u64().unwrap()).unwrap();
        let bytes: Vec<u8> = item["rgba"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| u8::try_from(value.as_u64().unwrap()).unwrap())
            .collect();
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            item["sha256"].as_str().unwrap()
        );
        let source = RgbaImage::from_raw(width, height, bytes).unwrap();
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(source)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let path = directory.path().join(format!("{index}.png"));
        std::fs::write(&path, &png).unwrap();
        let assets = RenderAssets {
            assets: BTreeMap::from([("source".into(), png.clone())]),
            default_font: Vec::new(),
        };
        for case in item["cases"].as_array().unwrap() {
            let mut widget = json!({"type":"image","size":case["size"],"pos":case["pos"],"anchor":case["anchor"],"required":true});
            if case["kind"] == "asset" {
                widget["asset"] = json!("source");
            } else {
                widget["path"] = json!(path);
                widget["sha256"] = json!(format!("{:x}", Sha256::digest(&png)));
                widget["alpha_composite"] = json!(case["kind"] == "external-composite");
            }
            let face = CompiledFace {
                id: "image-capture".into(),
                label: "Image".into(),
                strict: true,
                interval_seconds: 1.0,
                widgets: vec![
                    json!({"type":"plate","rect":[0,0,64,64],"radius":0,"color":"#1E2832","alpha":case["background_alpha"]}),
                    widget,
                ],
            };
            let pixels = renderer
                .render(&face, &RenderMetrics::default(), &assets, 64, 64)
                .unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(pixels)),
                case["sha256"].as_str().unwrap(),
                "source {index}, {case}"
            );
            count += 1;
        }
    }
    assert_eq!(count, fixture["cases"].as_u64().unwrap());
}

#[test]
fn jpeg_widgets_match_pillow_through_asset_and_external_paths() {
    let cases: Vec<Value> = serde_json::from_str(include_str!(
        "../../image/fixtures/jpeg/widget-reference.json"
    ))
    .unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../image/fixtures/jpeg");
    compare_captured_image_widgets(&root, &cases, 36);
}
#[test]
fn grayscale16_widgets_match_pillow_through_asset_and_external_paths() {
    let cases: Vec<Value> = serde_json::from_str(include_str!(
        "../../image/fixtures/grayscale16/widget-reference.json"
    ))
    .unwrap();
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../image/fixtures/grayscale16");
    compare_captured_image_widgets(&root, &cases, 18);
}
fn compare_captured_image_widgets(root: &std::path::Path, cases: &[Value], expected: usize) {
    let mut renderer = FaceRenderer::default();
    let mut count = 0;
    for case in cases {
        let path = root.join(case["file"].as_str().unwrap());
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            case["source_sha256"]
        );
        let assets = RenderAssets {
            assets: BTreeMap::from([("source".into(), bytes)]),
            default_font: Vec::new(),
        };
        for kind in ["asset", "external", "external-composite"] {
            let mut widget = json!({"type":"image","size":case["size"],"pos":case["pos"],"anchor":"nw","required":true});
            if kind == "asset" {
                widget["asset"] = json!("source");
            } else {
                widget["path"] = json!(path);
                widget["sha256"] = case["source_sha256"].clone();
                widget["alpha_composite"] = json!(kind == "external-composite");
            }
            let face = CompiledFace {
                id: "image-reference".into(),
                label: "Image".into(),
                strict: true,
                interval_seconds: 1.0,
                widgets: vec![
                    json!({"type":"plate","rect":[0,0,64,64],"radius":0,"color":"#1E2832","alpha":255}),
                    widget,
                ],
            };
            let pixels = renderer
                .render(&face, &RenderMetrics::default(), &assets, 64, 64)
                .unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(pixels)),
                case["sha256"],
                "{kind} {case}"
            );
            count += 1;
        }
    }
    assert_eq!(count, expected);
}
