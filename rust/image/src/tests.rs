use super::*;
use sha2::{Digest, Sha256};
use std::{io::Cursor, path::Path};
fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/jpeg")
}
#[test]
fn jpeg_pixels_match_360_independent_pillow_rgb_and_rgba_captures() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/jpeg/decode-reference.json")).unwrap();
    let cases = reference["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 360);
    for case in cases {
        let bytes = std::fs::read(root().join(case["file"].as_str().unwrap())).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            case["source_sha256"]
        );
        let decoded = decode(Cursor::new(bytes), Limits::default()).unwrap();
        assert_eq!(
            [u64::from(decoded.width()), u64::from(decoded.height())],
            [
                case["width"].as_u64().unwrap(),
                case["height"].as_u64().unwrap()
            ]
        );
        if case["mode"] == "L" {
            assert!(matches!(decoded, DynamicImage::ImageLuma8(_)));
        }
        assert_eq!(
            format!("{:x}", Sha256::digest(decoded.to_rgb8().as_raw())),
            case["rgb_sha256"],
            "{} RGB",
            case["file"]
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(decoded.to_rgba8().as_raw())),
            case["rgba_sha256"],
            "{} RGBA",
            case["file"]
        );
    }
}
#[test]
fn stored_jpeg_bytes_match_16_independent_pillow_quality_92_files() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/jpeg/encode-reference.json")).unwrap();
    let cases = reference["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 16);
    for case in cases {
        let width = u32::try_from(case["width"].as_u64().unwrap()).unwrap();
        let height = u32::try_from(case["height"].as_u64().unwrap()).unwrap();
        let pattern = case["pattern"].as_u64().unwrap();
        let image = RgbImage::from_fn(width, height, |x, y| {
            image::Rgb(std::array::from_fn(|p| {
                let p = u32::try_from(p).unwrap();
                u8::try_from(if pattern == 0 {
                    (x * 73 + y * 29 + p * 41 + (x * y % 17) * 13) % 256
                } else {
                    (x * 3 + y * 5 + p * 67) % 256
                })
                .unwrap()
            }))
        });
        assert_eq!(
            format!("{:x}", Sha256::digest(image.as_raw())),
            case["source_sha256"]
        );
        let mut bytes = Vec::new();
        write_jpeg(&image, &mut bytes, 92).unwrap();
        assert_eq!(
            bytes.len() as u64,
            case["bytes"].as_u64().unwrap(),
            "{}",
            case["name"]
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            case["jpeg_sha256"],
            "{}",
            case["name"]
        );
    }
}
#[test]
fn malformed_jpegs_and_caller_limits_fail_without_large_output() {
    let bytes = include_bytes!("../fixtures/jpeg/37x29-p0-RGB-q92-s2-p0.jpg");
    for length in [0, 1, 2, 3, 16, bytes.len() / 2] {
        assert!(
            decode(Cursor::new(&bytes[..length]), Limits::default()).is_err(),
            "prefix {length}"
        );
    }
    let mut fake_eoi = bytes[..bytes.len() - 2].to_vec();
    fake_eoi.extend_from_slice(&[0xff, 0xe1, 0, 4, 0xff, 0xd9]);
    // Pillow also accepts this complete baseline entropy stream despite no
    // outer EOI. Do not impose a stricter marker policy than the reference.
    assert!(decode(Cursor::new(fake_eoi), Limits::default()).is_ok());
    let mut padded = bytes.to_vec();
    padded.extend_from_slice(b"permitted trailing bytes");
    assert!(decode(Cursor::new(padded), Limits::default()).is_ok());
    let mut limits = Limits::default();
    limits.max_image_width = Some(16);
    assert!(decode(Cursor::new(bytes), limits).is_err());
    let mut limits = Limits::default();
    limits.max_alloc = Some(10);
    assert!(decode(Cursor::new(bytes), limits).is_err());
    let mut bomb = bytes.to_vec();
    let at = bomb
        .windows(2)
        .position(|pair| pair == [0xff, 0xc0])
        .unwrap();
    bomb[at + 5..at + 9].fill(0xff);
    assert!(decode(Cursor::new(bomb), Limits::default()).is_err());
}
struct BrokenOutput;
impl Write for BrokenOutput {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("simulated output failure"))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
#[test]
fn jpeg_geometry_and_output_errors_are_reported() {
    assert!(write_jpeg(&RgbImage::new(0, 0), Vec::new(), 92).is_err());
    assert!(write_jpeg(&RgbImage::new(1, 1), Vec::new(), 101).is_err());
    assert!(write_jpeg(&RgbImage::new(16, 16), BrokenOutput, 92).is_err());
}

#[test]
fn sixteen_bit_grayscale_render_conversion_preserves_distinct_reference_semantics() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../fixtures/grayscale16/reference.json")).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/grayscale16");
    assert_eq!(cases.len(), 6);
    for case in cases {
        let source = std::fs::read(root.join(case["file"].as_str().unwrap())).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&source)),
            case["source_sha256"]
        );
        let rendered = decode_for_render(Cursor::new(&source), Limits::default()).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(rendered.to_rgb8().as_raw())),
            case["rgb_sha256"],
            "{}",
            case["file"]
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(rendered.to_rgba8().as_raw())),
            case["rgba_sha256"],
            "{}",
            case["file"]
        );
        if let Some(expected) = case.get("qt_rgba_sha256") {
            let preview = decode(Cursor::new(&source), Limits::default()).unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(preview.to_rgba8().as_raw())),
                *expected,
                "{} Qt",
                case["file"]
            );
        }
    }
}
