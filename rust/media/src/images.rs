//! Image preparation for stored JPEGs and full-panel bitmap transfers.

use image::{DynamicImage, Limits, RgbImage};
use std::io::{self, Read, Seek, Write};

const MAX_DECODE_BYTES: u64 = 512 * 1024 * 1024;

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(65_535);
    limits.max_image_height = Some(65_535);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    limits
}
pub(crate) fn decode<R: Read + Seek>(source: R) -> io::Result<DynamicImage> {
    lumi_image::decode_for_render(source, limits())
}
pub(crate) fn decode_preview<R: Read + Seek>(source: R) -> io::Result<DynamicImage> {
    lumi_image::decode(source, limits())
}

fn rotate(image: DynamicImage, clockwise: u16) -> io::Result<DynamicImage> {
    match clockwise {
        0 => Ok(image),
        90 => Ok(image.rotate90()),
        180 => Ok(image.rotate180()),
        270 => Ok(image.rotate270()),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Rotation must be 0, 90, 180, or 270.",
        )),
    }
}

/// Prepare a stored image with the reference's rotate/convert/thumbnail order.
/// Thumbnail geometry preserves aspect ratio and never enlarges a small input.
///
/// # Errors
/// Returns decode, resource-limit, or rotation errors.
pub fn prepare_stored<R: Read + Seek>(source: R, clockwise: u16) -> io::Result<RgbImage> {
    let image = rotate(decode(source)?, clockwise)?.to_rgb8();
    let (width, height) = thumbnail_dimensions(image.width(), image.height());
    if (width, height) == image.dimensions() {
        Ok(image)
    } else {
        lumi_resample::rgb_thumbnail(image, [width, height])
    }
}

/// Encode the panel's stored JPEG format: quality 92 and 4:2:0 chroma sampling.
///
/// # Errors
/// Returns dimension, JPEG, or output I/O errors.
pub fn write_stored_jpeg(image: &RgbImage, output: impl Write) -> io::Result<()> {
    if image.width() == 0 || image.height() == 0 || image.width() > 480 || image.height() > 480 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Stored images must fit the 480x480 thumbnail bound.",
        ));
    }
    lumi_image::write_jpeg(image, output, 92)
}

/// Prepare the rotated BGRA byte order consumed by the rev C full-bitmap path.
/// The 8.8-inch panel uses its reference 180-degree orientation correction;
/// other portrait rev C panels use a 90-degree counterclockwise correction.
///
/// # Errors
/// Returns decode, rotation, or panel-dimension errors.
pub fn full_panel_bgra<R: Read + Seek>(
    source: R,
    clockwise: u16,
    width: u16,
    height: u16,
    eight_inch: bool,
) -> io::Result<Vec<u8>> {
    if width == 0 || height == 0 || usize::from(width) * usize::from(height) > 480 * 1920 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Bitmap dimensions exceed the supported panel bound.",
        ));
    }
    let mut image = rotate(decode(source)?, clockwise)?.to_rgb8();
    if image.dimensions() != (u32::from(width), u32::from(height)) {
        image = lumi_resample::rgb_image(image, [u32::from(width), u32::from(height)])?;
    }
    let image = if eight_inch {
        image::imageops::rotate180(&image)
    } else {
        image::imageops::rotate270(&image)
    };
    let mut bytes = Vec::with_capacity(usize::from(width) * usize::from(height) * 4);
    for pixel in image.pixels() {
        bytes.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
    }
    Ok(bytes)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Candidate sizes are clamped to 1..480.
fn thumbnail_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width <= 480 && height <= 480 {
        return (width, height);
    }
    let aspect = f64::from(width) / f64::from(height);
    let candidate = if aspect <= 1.0 {
        480.0 * aspect
    } else {
        480.0 / aspect
    };
    let error = |value: f64| {
        if aspect <= 1.0 {
            (aspect - value / 480.0).abs()
        } else if value == 0.0 {
            0.0
        } else {
            (aspect - 480.0 / value).abs()
        }
    };
    let rounded = if error(candidate.floor()) <= error(candidate.ceil()) {
        candidate.floor()
    } else {
        candidate.ceil()
    };
    let rounded = rounded.clamp(1.0, 480.0) as u32;
    if aspect <= 1.0 {
        (rounded, 480)
    } else {
        (480, rounded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn thumbnails_match_python_geometry_and_preserve_small_image_dimensions() {
        let cases: Vec<([u32; 2], [u32; 2])> =
            serde_json::from_str(include_str!("../fixtures/thumbnail-dimensions.json")).unwrap();
        for (source, expected) in cases {
            assert_eq!(
                thumbnail_dimensions(source[0], source[1]),
                (expected[0], expected[1]),
                "{source:?}"
            );
        }
    }

    #[test]
    fn rotations_and_alpha_drop_match_reference_before_jpeg_encoding() {
        let source = include_bytes!("../fixtures/rgba.png");
        let cases: Vec<(u16, [u32; 2], Vec<u8>)> =
            serde_json::from_str(include_str!("../fixtures/rgba-rotations.json")).unwrap();
        for (rotation, dimensions, expected) in cases {
            let pixels = prepare_stored(Cursor::new(source), rotation).unwrap();
            assert_eq!(pixels.dimensions(), (dimensions[0], dimensions[1]));
            assert_eq!(pixels.into_raw(), expected);
        }
        assert!(prepare_stored(Cursor::new(source), 45).is_err());
    }

    #[test]
    fn native_jpeg_roundtrips_with_reference_sampling_and_quality() {
        let image = RgbImage::from_pixel(32, 24, image::Rgb([200, 40, 20]));
        let mut bytes = Vec::new();
        write_stored_jpeg(&image, &mut bytes).unwrap();
        let frame_header = bytes
            .windows(2)
            .position(|bytes| bytes == [0xFF, 0xC0])
            .unwrap();
        assert_eq!(bytes[frame_header + 11], 0x22);
        let decoded = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (32, 24));
        for pixel in decoded.pixels() {
            for (actual, expected) in pixel.0.into_iter().zip([200_u8, 40, 20]) {
                assert!(actual.abs_diff(expected) <= 3);
            }
        }
    }

    #[test]
    fn stored_thumbnails_match_64_independent_rgb_captures() {
        use sha2::{Digest, Sha256};
        let sources: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/stored-thumbnails.json")).unwrap();
        let mut count = 0;
        for source in sources {
            let width = u32::try_from(source["size"][0].as_u64().unwrap()).unwrap();
            let height = u32::try_from(source["size"][1].as_u64().unwrap()).unwrap();
            let image = image::RgbaImage::from_fn(width, height, |x, y| {
                image::Rgba([
                    u8::try_from((x * 29 + y * 7) % 256).unwrap(),
                    u8::try_from((x * 3 + y * 31) % 256).unwrap(),
                    u8::try_from((x * 17 + y * 11) % 256).unwrap(),
                    u8::try_from((x * 13 + y * 19) % 256).unwrap(),
                ])
            });
            assert_eq!(
                format!("{:x}", Sha256::digest(image.as_raw())),
                source["source_sha256"].as_str().unwrap()
            );
            let mut png = Cursor::new(Vec::new());
            DynamicImage::ImageRgba8(image)
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            for case in source["cases"].as_array().unwrap() {
                let image = prepare_stored(
                    Cursor::new(png.get_ref()),
                    u16::try_from(case["rotation"].as_u64().unwrap()).unwrap(),
                )
                .unwrap();
                assert_eq!(
                    [image.width(), image.height()],
                    [
                        u32::try_from(case["size"][0].as_u64().unwrap()).unwrap(),
                        u32::try_from(case["size"][1].as_u64().unwrap()).unwrap()
                    ]
                );
                let bytes = image.into_raw();
                assert_eq!(
                    format!("{:x}", Sha256::digest(bytes)),
                    case["sha256"].as_str().unwrap(),
                    "source {width}x{height}, {case}"
                );
                count += 1;
            }
        }
        assert_eq!(count, 64);
    }
    #[test]
    fn stored_jpeg_pipeline_matches_24_independent_pillow_captures() {
        use sha2::{Digest, Sha256};
        let sources: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/jpeg-stored/reference.json")).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/jpeg-stored");
        let mut count = 0;
        for source in sources {
            let bytes = std::fs::read(root.join(source["file"].as_str().unwrap())).unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(&bytes)),
                source["source_sha256"]
            );
            for case in source["cases"].as_array().unwrap() {
                let rotation = u16::try_from(case["rotation"].as_u64().unwrap()).unwrap();
                let image = prepare_stored(Cursor::new(&bytes), rotation).unwrap();
                assert_eq!(
                    serde_json::json!([image.width(), image.height()]),
                    case["size"]
                );
                assert_eq!(
                    format!("{:x}", Sha256::digest(image.as_raw())),
                    case["rgb_sha256"],
                    "{} rotation {rotation}",
                    source["file"]
                );
                let mut jpeg = Vec::new();
                write_stored_jpeg(&image, &mut jpeg).unwrap();
                assert_eq!(
                    format!("{:x}", Sha256::digest(jpeg)),
                    case["jpeg_sha256"],
                    "{} rotation {rotation}",
                    source["file"]
                );
                count += 1;
            }
        }
        assert_eq!(count, 24);
    }

    #[test]
    fn grayscale16_stored_pipeline_matches_six_independent_captures() {
        use sha2::{Digest, Sha256};
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../image/fixtures/grayscale16/reference.json"
        ))
        .unwrap();
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../image/fixtures/grayscale16");
        for case in cases {
            let source = std::fs::read(root.join(case["file"].as_str().unwrap())).unwrap();
            let image = prepare_stored(Cursor::new(&source), 0).unwrap();
            assert_eq!(
                serde_json::json!([image.width(), image.height()]),
                case["stored_size"]
            );
            assert_eq!(
                format!("{:x}", Sha256::digest(image.as_raw())),
                case["stored_rgb_sha256"],
                "{}",
                case["file"]
            );
            let mut bytes = Vec::new();
            write_stored_jpeg(&image, &mut bytes).unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(bytes)),
                case["stored_jpeg_sha256"],
                "{}",
                case["file"]
            );
            if let Some(expected) = case.get("qt_rgba_sha256") {
                let image = decode_preview(Cursor::new(&source)).unwrap().to_rgba8();
                assert_eq!(format!("{:x}", Sha256::digest(image.as_raw())), *expected);
            }
        }
    }

    #[test]
    fn scaled_bitmaps_match_384_independent_complete_bgra_captures() {
        use sha2::{Digest, Sha256};
        let sources: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/scaled-bitmaps.json")).unwrap();
        let mut count = 0;
        for source in sources {
            let width = u32::try_from(source["size"][0].as_u64().unwrap()).unwrap();
            let height = u32::try_from(source["size"][1].as_u64().unwrap()).unwrap();
            let image = image::RgbaImage::from_fn(width, height, |x, y| {
                image::Rgba([
                    u8::try_from((x * 29 + y * 7) % 256).unwrap(),
                    u8::try_from((x * 3 + y * 31) % 256).unwrap(),
                    u8::try_from((x * 17 + y * 11) % 256).unwrap(),
                    u8::try_from((x * 13 + y * 19) % 256).unwrap(),
                ])
            });
            assert_eq!(
                format!("{:x}", Sha256::digest(image.as_raw())),
                source["source_sha256"].as_str().unwrap()
            );
            let mut png = Cursor::new(Vec::new());
            DynamicImage::ImageRgba8(image)
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            for case in source["cases"].as_array().unwrap() {
                let bytes = full_panel_bgra(
                    Cursor::new(png.get_ref()),
                    u16::try_from(case["rotation"].as_u64().unwrap()).unwrap(),
                    u16::try_from(case["target"][0].as_u64().unwrap()).unwrap(),
                    u16::try_from(case["target"][1].as_u64().unwrap()).unwrap(),
                    case["eight_inch"].as_bool().unwrap(),
                )
                .unwrap();
                assert_eq!(
                    format!("{:x}", Sha256::digest(bytes)),
                    case["sha256"].as_str().unwrap(),
                    "source {width}x{height}, {case}"
                );
                count += 1;
            }
        }
        assert_eq!(count, 384);
    }
    #[test]
    fn physical_bitmap_orientation_and_channel_order_match_python_fixtures() {
        let source = include_bytes!("../fixtures/rgba.png");
        let cases: Vec<(u16, [u16; 2], bool, Vec<u8>)> =
            serde_json::from_str(include_str!("../fixtures/rgba-bitmaps.json")).unwrap();
        for (rotation, dimensions, eight_inch, expected) in cases {
            let actual = full_panel_bgra(
                Cursor::new(source),
                rotation,
                dimensions[0],
                dimensions[1],
                eight_inch,
            )
            .unwrap();
            assert_eq!(
                actual, expected,
                "rotation={rotation}, eight_inch={eight_inch}"
            );
        }
    }
}
