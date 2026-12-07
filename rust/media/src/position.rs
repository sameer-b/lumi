//! Stable preview geometry and bounded positioned image composition.
use image::{ImageEncoder, Rgba, RgbaImage};
use serde_json::{Value, json};
use std::io::{self, Read, Seek, Write};

#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub source: [u32; 2],
    pub scale: f64,
    pub offset: [f64; 2],
}
impl Geometry {
    /// # Errors
    /// Rejects missing/nonfinite geometry and unreasonable coordinate ranges.
    pub fn from_value(value: &Value) -> io::Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("Media geometry must be an object."))?;
        if object
            .keys()
            .any(|key| !matches!(key.as_str(), "src_w" | "src_h" | "scale" | "offset"))
        {
            return Err(invalid("Unknown media geometry field."));
        }
        let dimension = |key: &str| -> io::Result<u32> {
            value[key]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0 && *n <= 65535)
                .ok_or_else(|| invalid("Source preview dimensions must fit 1..65535."))
        };
        let scale = value["scale"]
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.0)
            .ok_or_else(|| invalid("Media scale must be finite and positive."))?;
        let offset = value["offset"]
            .as_array()
            .filter(|items| items.len() == 2)
            .ok_or_else(|| invalid("Media offset requires two coordinates."))?;
        let coordinate = |index: usize| -> io::Result<f64> {
            offset[index]
                .as_f64()
                .filter(|n| n.is_finite() && n.abs() <= 1_000_000_000.0)
                .ok_or_else(|| invalid("Media offsets must be finite and bounded."))
        };
        let geometry = Self {
            source: [dimension("src_w")?, dimension("src_h")?],
            scale,
            offset: [coordinate(0)?, coordinate(1)?],
        };
        geometry.placement(480)?;
        Ok(geometry)
    }
    #[must_use]
    pub fn as_value(&self) -> Value {
        json!({"src_w":self.source[0],"src_h":self.source[1],"scale":self.scale,"offset":self.offset})
    }
    /// # Errors
    /// Rejects invalid scales, dimensions, panel bounds or overflowing extents.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Finite dimensions/coordinates are bounded before casts.
    pub fn placement(&self, panel: u32) -> io::Result<Placement> {
        if panel == 0
            || panel > 1920
            || !self.scale.is_finite()
            || self.scale <= 0.0
            || self.source.contains(&0)
            || self.source.iter().any(|n| *n > 65535)
            || self
                .offset
                .iter()
                .any(|n| !n.is_finite() || n.abs() > 1_000_000_000.0)
        {
            return Err(invalid("Invalid positioned media geometry."));
        }
        let dimension = |size: u32| -> io::Result<u32> {
            let value = (f64::from(size) * self.scale).trunc().max(1.0);
            if value > 1_000_000_000.0 {
                return Err(invalid("Projected media exceeds coordinate limits."));
            }
            Ok(value as u32)
        };
        let size = [dimension(self.source[0])?, dimension(self.source[1])?];
        let origin = [
            ((f64::from(panel) - f64::from(size[0])) / 2.0 + self.offset[0]).trunc() as i64,
            ((f64::from(panel) - f64::from(size[1])) / 2.0 + self.offset[1]).trunc() as i64,
        ];
        Ok(Placement { size, origin })
    }
}
#[derive(Clone, Debug)]
pub struct Placement {
    pub size: [u32; 2],
    pub origin: [i64; 2],
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Inclusive circle spans on the same integer grid as the stable image mask.
/// The doubled-coordinate closest-curve stepping avoids fractional-radius drift.
pub(crate) fn circle_spans(size: u32) -> Vec<(u32, u32)> {
    if size == 1 {
        return vec![(1, 0)];
    }
    let radius = i64::from(size.saturating_sub(1));
    let mut x = radius;
    let mut y = radius % 2;
    let mut spans = vec![(size, 0); usize::try_from(size).unwrap_or(0)];
    loop {
        let left = u32::try_from((radius - x) / 2).unwrap_or(0);
        let right = u32::try_from(i64::midpoint(radius, x)).unwrap_or(0);
        for row in [(radius - y) / 2, i64::midpoint(radius, y)] {
            if let Ok(row) = usize::try_from(row)
                && let Some(span) = spans.get_mut(row)
            {
                span.0 = span.0.min(left);
                span.1 = span.1.max(right);
            }
        }
        if x == radius % 2 && y == radius {
            break;
        }
        let deviation = |x: i64, y: i64| (x * x + y * y - radius * radius).abs();
        let mut next = (x, y + 2);
        let mut best = deviation(next.0, next.1);
        if x > 1 {
            for candidate in [(x - 2, y + 2), (x - 2, y)] {
                let error = deviation(candidate.0, candidate.1);
                if error < best {
                    next = candidate;
                    best = error;
                }
            }
        }
        (x, y) = next;
    }
    spans
}
/// Compose already-decoded media onto the panel, retaining stable paste/alpha,
/// integer placement, circle clipping and clockwise mounting rotation behavior.
/// # Errors
/// Rejects invalid geometry/rotation or resource bounds.
pub fn compose(
    source: &RgbaImage,
    geometry: &Geometry,
    panel: u32,
    circle_mask: bool,
    rotation: u16,
) -> io::Result<RgbaImage> {
    if source.width() == 0 || source.height() == 0 {
        return Err(invalid("Source image cannot be empty."));
    }
    if !matches!(rotation, 0 | 90 | 180 | 270) {
        return Err(invalid("Invalid mounting rotation."));
    }
    let placement = geometry.placement(panel)?;
    let [px, py] = placement.origin;
    let [width, height] = placement.size;
    let left = px.max(0);
    let top = py.max(0);
    let right = (px + i64::from(width)).min(i64::from(panel));
    let bottom = (py + i64::from(height)).min(i64::from(panel));
    let mut canvas = RgbaImage::new(panel, panel);
    if right > left && bottom > top {
        let convert = |value: i64| u32::try_from(value).map_err(io::Error::other);
        let sampled = crate::resample::rgba_region(
            source,
            [width, height],
            [
                convert(left - px)?,
                convert(top - py)?,
                convert(right - left)?,
                convert(bottom - top)?,
            ],
        )?;
        for (x, y, pixel) in sampled.enumerate_pixels() {
            let mut result = pixel.0;
            let alpha = u32::from(result[3]);
            for value in &mut result {
                *value = u8::try_from((u32::from(*value) * alpha + 127) / 255).unwrap_or(0);
            }
            canvas.put_pixel(convert(left)? + x, convert(top)? + y, Rgba(result));
        }
    }
    if circle_mask {
        for (y, (left, right)) in circle_spans(panel).into_iter().enumerate() {
            for x in 0..panel {
                canvas
                    .get_pixel_mut(x, u32::try_from(y).map_err(io::Error::other)?)
                    .0[3] = if x >= left && x <= right { 255 } else { 0 };
            }
        }
    }
    Ok(match rotation {
        90 => image::imageops::rotate90(&canvas),
        180 => image::imageops::rotate180(&canvas),
        270 => image::imageops::rotate270(&canvas),
        _ => canvas,
    })
}
/// Decode, position and write a portable PNG without a subprocess.
/// # Errors
/// Returns bounded decode/composition/PNG errors.
pub fn encode_image<R: Read + Seek, W: Write>(
    source: R,
    output: W,
    geometry: &Geometry,
    panel: u32,
    circle_mask: bool,
    rotation: u16,
) -> io::Result<()> {
    let source = crate::images::decode(source)?.into_rgba8();
    let image = compose(&source, geometry, panel, circle_mask, rotation)?;
    image::codecs::png::PngEncoder::new(output)
        .write_image(
            image.as_raw(),
            panel,
            panel,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(io::Error::other)
}

/// One decoded source retained by a media preview worker across pan/zoom edits.
pub struct ImageSource(RgbaImage);
/// A bounded 10-fps, at-most-72-frame native video preview, as in the reference UI.
pub struct VideoLoop {
    pub frames: Vec<std::sync::Arc<ImageSource>>,
    pub source: [u32; 2],
    pub frame_delays: Vec<std::time::Duration>,
    pub plays: Option<u32>,
}
impl ImageSource {
    /// # Errors
    /// Returns bounded native image decoder errors.
    pub fn read(source: impl Read + Seek) -> io::Result<Self> {
        Ok(Self(crate::images::decode_preview(source)?.into_rgba8()))
    }
    /// Decode the first display frame of a qualified native movie for framing.
    /// GIF sources use the image decoder's first composited frame.
    /// # Errors
    /// Returns bounded container/codec errors or empty-video errors.
    pub fn read_video(mut source: impl Read + Seek) -> io::Result<Self> {
        use std::io::SeekFrom;
        let mut header = [0; 6];
        source.read_exact(&mut header)?;
        source.seek(SeekFrom::Start(0))?;
        if matches!(&header, b"GIF87a" | b"GIF89a") {
            return Self::read(source);
        }
        let mut frames = crate::decode::PrecisionFrames::open(source)?;
        let rotation = frames.movie().rotation_cw;
        let frame = frames
            .next()
            .transpose()?
            .ok_or_else(|| invalid("Video has no display frames."))?;
        let frame = frame.pixels.rotate(rotation)?;
        let size = frame.dimensions()?;
        Self::from_yuv(
            &frame.resize_eight(size, frames.chroma_plane())?,
            frames.full_range(),
        )
    }
    pub(crate) fn preview_rgba(mut image: RgbaImage) -> Self {
        if image.width() > 520 || image.height() > 520 {
            image = image::imageops::thumbnail(&image, 520, 520);
        }
        Self(image)
    }
    fn from_yuv(frame: &rusty_h264_common::YuvFrame, full_range: bool) -> io::Result<Self> {
        let mut image = RgbaImage::new(
            u32::try_from(frame.width).map_err(io::Error::other)?,
            u32::try_from(frame.height).map_err(io::Error::other)?,
        );
        for y in 0..frame.height {
            for x in 0..frame.width {
                let c = i32::from(frame.y[y * frame.width + x]) - 16;
                let d = i32::from(frame.u[(y / 2) * frame.width.div_ceil(2) + x / 2]) - 128;
                let e = i32::from(frame.v[(y / 2) * frame.width.div_ceil(2) + x / 2]) - 128;
                let channel =
                    |value: i32| u8::try_from(((value + 128) >> 8).clamp(0, 255)).unwrap_or(0);
                image.put_pixel(
                    u32::try_from(x).map_err(io::Error::other)?,
                    u32::try_from(y).map_err(io::Error::other)?,
                    if full_range {
                        let luma = i32::from(frame.y[y * frame.width + x]) * 256;
                        Rgba([
                            channel(luma + 359 * e),
                            channel(luma - 88 * d - 183 * e),
                            channel(luma + 454 * d),
                            255,
                        ])
                    } else {
                        Rgba([
                            channel(298 * c + 409 * e),
                            channel(298 * c - 100 * d - 208 * e),
                            channel(298 * c + 516 * d),
                            255,
                        ])
                    },
                );
            }
        }
        Ok(Self(image))
    }
    /// Decode the reference UI's short 10-fps movie loop without a subprocess.
    /// Only 72 thumbnails (maximum edge 520) are retained; duplicated source
    /// frames share one image allocation. GIF timing is qualified separately.
    /// # Errors
    /// Returns bounded decode, timing, or empty-source failures.
    pub fn read_video_loop(input: impl Read + Seek) -> io::Result<VideoLoop> {
        Self::read_video_loop_cancellable(input, || false)
    }
    /// As above, but stop decoding promptly when a worker is superseded/closed.
    /// # Errors
    /// Also returns `Interrupted` when cancellation is requested.
    pub fn read_video_loop_cancellable(
        mut input: impl Read + Seek,
        mut cancelled: impl FnMut() -> bool,
    ) -> io::Result<VideoLoop> {
        use std::io::SeekFrom;
        let mut header = [0; 6];
        input.read_exact(&mut header)?;
        input.seek(SeekFrom::Start(0))?;
        if matches!(&header, b"GIF87a" | b"GIF89a") {
            return crate::gif_preview::read(input, &mut cancelled);
        }
        let decoder = crate::decode::PrecisionFrames::open(input)?;
        let rotation = decoder.movie().rotation_cw;
        let chroma = decoder.chroma_plane();
        let full_range = decoder.full_range();
        let mut dimensions = [
            u32::from(decoder.movie().width),
            u32::from(decoder.movie().height),
        ];
        if matches!(rotation, 90 | 270) {
            dimensions.swap(0, 1);
        }
        let origin = decoder.cfr_origin();
        let resampled = crate::cfr::Resampled::new(decoder, 10, move |pixels| {
            let pixels = pixels.rotate(rotation)?;
            let size = pixels.dimensions()?;
            let image = Self::from_yuv(&pixels.resize_eight(size, chroma)?, full_range)?;
            Ok(Self::preview_rgba(image.0))
        })
        .with_origin(origin);
        let mut frames = Vec::new();
        for frame in resampled {
            if cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Media preview was superseded.",
                ));
            }
            frames.push(frame?);
            if frames.len() == 72 {
                break;
            }
        }
        if frames.is_empty() {
            return Err(invalid("Video has no display frames."));
        }
        Ok(VideoLoop {
            frame_delays: vec![std::time::Duration::from_millis(100); frames.len()],
            plays: None,
            frames,
            source: dimensions,
        })
    }
    #[must_use]
    pub fn dimensions(&self) -> [u32; 2] {
        [self.0.width(), self.0.height()]
    }
    /// # Errors
    /// Returns invalid placement/rotation or resource-bound errors.
    pub fn render(&self, geometry: &Geometry, panel: u32, rotation: u16) -> io::Result<Vec<u8>> {
        Ok(compose(&self.0, geometry, panel, true, rotation)?.into_raw())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_disposal_and_transparency_match_captured_qt_composited_frames() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/gif-disposal");
        let cases: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("cases.json")).unwrap()).unwrap();
        for case in cases.as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let gif = std::fs::read(root.join(format!("{name}.gif"))).unwrap();
            let reference = std::fs::read(root.join(format!("{name}.rgba"))).unwrap();
            let movie = ImageSource::read_video_loop(std::io::Cursor::new(gif)).unwrap();
            assert_eq!(
                movie.source[0],
                u32::try_from(case["size"][0].as_u64().unwrap()).unwrap(),
                "{name}"
            );
            assert_eq!(
                movie.source[1],
                u32::try_from(case["size"][1].as_u64().unwrap()).unwrap(),
                "{name}"
            );
            assert_eq!(movie.frames.len(), 4, "{name}");
            let actual: Vec<u8> = movie
                .frames
                .iter()
                .flat_map(|frame| frame.0.as_raw().iter().copied())
                .collect();
            assert_eq!(actual, reference, "{name}");
        }
    }
    use sha2::{Digest, Sha256};
    #[test]
    fn superseded_video_decoding_stops_before_building_a_whole_loop() {
        let mut checks = 0;
        let result = ImageSource::read_video_loop_cancellable(
            std::io::Cursor::new(include_bytes!("../fixtures/avc-60fps.mp4")),
            || {
                checks += 1;
                checks > 2
            },
        );
        assert_eq!(result.err().unwrap().kind(), io::ErrorKind::Interrupted);
        assert_eq!(checks, 3);
    }
    #[test]
    fn long_video_previews_stop_at_72_frames_and_keep_only_bounded_thumbnails() {
        let frame = rusty_h264_common::YuvFrame {
            width: 16,
            height: 16,
            y: vec![80; 256],
            u: vec![128; 64],
            v: vec![128; 64],
        };
        let encoded = crate::video::encode_mp4(
            std::io::Cursor::new(Vec::new()),
            (0..200).map(|_| Ok(frame.clone())),
            16,
            16,
        )
        .unwrap();
        let preview =
            ImageSource::read_video_loop(std::io::Cursor::new(encoded.into_inner())).unwrap();
        assert_eq!(preview.frames.len(), 72);
        assert!(
            preview
                .frames
                .iter()
                .all(|image| image.0.width() <= 520 && image.0.height() <= 520)
        );
    }
    #[test]
    fn video_preview_loop_matches_reference_rate_limit_and_reuses_duplicate_frames() {
        let movie = ImageSource::read_video_loop(std::io::Cursor::new(include_bytes!(
            "../fixtures/avc-5fps.mp4"
        )))
        .unwrap();
        assert_eq!(movie.source, [48, 32]);
        assert_eq!(movie.frames.len(), 10);
        assert!(std::sync::Arc::ptr_eq(&movie.frames[0], &movie.frames[1]));
        assert!(!std::sync::Arc::ptr_eq(&movie.frames[0], &movie.frames[2]));
        let raw = include_bytes!("../fixtures/avc-preview-10fps.rgba");
        let pixels: Vec<_> = movie
            .frames
            .iter()
            .flat_map(|frame| frame.0.as_raw().iter().copied())
            .collect();
        assert_eq!(pixels.len(), raw.len());
        let delta = pixels
            .iter()
            .zip(raw)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(delta <= 3, "maximum preview-loop color delta {delta}");
    }
    #[test]
    fn avc_first_display_frame_matches_independent_rgb_capture_with_bounded_color_rounding() {
        let image = ImageSource::read_video(std::io::Cursor::new(include_bytes!(
            "../fixtures/avc-5fps.mp4"
        )))
        .unwrap();
        assert_eq!(image.dimensions(), [48, 32]);
        let reference = include_bytes!("../fixtures/avc-poster.rgba");
        let maximum = image
            .0
            .as_raw()
            .iter()
            .zip(reference)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(maximum <= 3, "maximum RGB rounding delta {maximum}");
    }
    #[test]
    fn circle_alpha_masks_match_reference_for_odd_even_and_panel_sizes() {
        let cases: Vec<(u32, String)> =
            serde_json::from_str(include_str!("../fixtures/position-circle-masks.json")).unwrap();
        for (size, expected) in cases {
            let mut bytes = vec![0; usize::try_from(size * size).unwrap()];
            for (y, (left, right)) in circle_spans(size).into_iter().enumerate() {
                for x in left..=right {
                    bytes[y * usize::try_from(size).unwrap() + usize::try_from(x).unwrap()] = 255;
                }
            }
            assert_eq!(
                format!("{:x}", Sha256::digest(bytes)),
                expected,
                "size {size}"
            );
        }
    }
    #[test]
    fn positioned_rgba_matches_captured_reference_across_alpha_scale_crop_offset_and_rotation() {
        let fixture: Value =
            serde_json::from_str(include_str!("../fixtures/positioned-images.json")).unwrap();
        let bytes = fixture["source_rgba"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
            .collect();
        let source = RgbaImage::from_raw(4, 3, bytes).unwrap();
        for (index, case) in fixture["cases"].as_array().unwrap().iter().enumerate() {
            let geometry = Geometry::from_value(&case["geometry"]).unwrap();
            let image = compose(
                &source,
                &geometry,
                u32::try_from(case["panel"].as_u64().unwrap()).unwrap(),
                case["circle_mask"].as_bool().unwrap(),
                u16::try_from(case["rotation"].as_u64().unwrap()).unwrap(),
            )
            .unwrap();
            let expected: Vec<u8> = case["rgba"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
                .collect();
            assert_eq!(image.as_raw(), &expected, "case {index}");
        }
    }
    #[test]
    fn huge_zoom_is_clipped_without_allocating_the_projected_image() {
        let source = RgbaImage::from_pixel(2, 2, Rgba([255, 40, 70, 255]));
        let geometry = Geometry {
            source: [2, 2],
            scale: 100_000_000.0,
            offset: [0.0, 0.0],
        };
        let image = compose(&source, &geometry, 16, true, 90).unwrap();
        assert_eq!(image.dimensions(), (16, 16));
        assert_eq!(image.get_pixel(8, 8).0, [255, 40, 70, 255]);
        for value in [
            json!({}),
            json!({"src_w":1,"src_h":1,"scale":0,"offset":[0,0]}),
            json!({"src_w":1,"src_h":1,"scale":1,"offset":[0]}),
        ] {
            assert!(Geometry::from_value(&value).is_err());
        }
    }
}
