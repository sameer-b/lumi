//! Positioned AVC composition against a 24-Hz black canvas. This deliberately
//! follows the legacy overlay graph's frame selection and final-timestamp EOF.
use crate::{
    decode::{Frame, PrecisionFrames},
    position::Geometry,
    precision::Pixels,
};
use rusty_h264_common::YuvFrame;
use std::io::{self, Read, Seek, Write};
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn validate(geometry: &Geometry, panel: u16, rotation: u16) -> io::Result<()> {
    geometry.placement(u32::from(panel))?;
    if panel < 16
        || !panel.is_multiple_of(2)
        || usize::from(panel) * usize::from(panel) > 480 * 1920
        || !matches!(rotation, 0 | 90 | 180 | 270)
    {
        return Err(invalid(
            "Unsupported positioned video geometry or rotation.",
        ));
    }
    Ok(())
}
/// Encode positioned AVC MP4 without blocking the panel owner.
/// # Errors
/// Returns bounded decode, geometry, composition, or encode errors.
pub fn encode<R: Read + Seek, W: Write + Seek>(
    source: R,
    output: W,
    geometry: Geometry,
    panel: u16,
    rotation: u16,
) -> io::Result<W> {
    let frames = Positioned::open(source, geometry, panel, rotation)?;
    let centered = match frames.next.as_ref().map(|frame| &frame.pixels) {
        Some(Pixels::Jpeg(frame)) => match frame.sampling {
            // The reference keeps the original subsampled JPEG's centered
            // tag through positioning/rotation; pure 4:4:4 negotiates left.
            lumi_image::mjpeg::Sampling::S420 | lumi_image::mjpeg::Sampling::S422 => true,
            lumi_image::mjpeg::Sampling::S444 => false,
        },
        _ => frames.source.centered_signal(),
    };
    let signal = crate::color::Signal {
        present: frames.source.explicit_signal(),
        full_range: false,
        centered,
    };
    crate::video::encode_mp4_with_signal(output, frames, panel, panel, signal)
}
pub(crate) struct Positioned<R> {
    source: PrecisionFrames<R>,
    next: Option<Frame<Pixels>>,
    base: i64,
    tick: u64,
    current: Option<YuvFrame>,
    remaining: u64,
    geometry: Geometry,
    panel: u16,
    rotation: u16,
    container_rotation: u16,
    done: bool,
}
impl<R: Read + Seek> Positioned<R> {
    pub(crate) fn open(
        source: R,
        geometry: Geometry,
        panel: u16,
        rotation: u16,
    ) -> io::Result<Self> {
        validate(&geometry, panel, rotation)?;
        let mut source = PrecisionFrames::open(source)?;
        let container_rotation = source.movie().rotation_cw;
        let next = source.next().transpose()?;
        let base = source.cfr_origin().map_or_else(
            || next.as_ref().map_or(0, |frame| frame.pts),
            |(pts, _)| pts,
        );
        let remaining = if let Some(frame) = &next {
            if frame.timescale == 0 {
                return Err(invalid("Invalid source timescale."));
            }
            let scale = i128::from(frame.timescale);
            u64::try_from(
                ((i128::from(frame.pts) - i128::from(base)) * 24 + scale - 1).max(0) / scale,
            )
            .map_err(io::Error::other)?
        } else {
            0
        };
        let current = (remaining > 0).then(|| {
            let mut black = YuvFrame::black(usize::from(panel), usize::from(panel));
            black.y.fill(16);
            black
        });
        Ok(Self {
            source,
            next,
            base,
            tick: 0,
            current,
            remaining,
            geometry,
            panel,
            rotation,
            container_rotation,
            done: false,
        })
    }
    fn frame(&mut self) -> io::Result<Option<YuvFrame>> {
        while self.remaining == 0 {
            let Some(current) = self.next.take() else {
                return Ok(None);
            };
            self.next = self.source.next().transpose()?;
            // Overlay framesync retains the first picture at a repeated time.
            // Some MPEG-4 movies repeat the terminal presentation timestamp.
            while self
                .next
                .as_ref()
                .is_some_and(|next| next.pts == current.pts && next.timescale == current.timescale)
            {
                self.next = self.source.next().transpose()?;
            }
            let scale = i128::from(current.timescale);
            if scale == 0 {
                return Err(invalid("Invalid source timescale."));
            }
            let end = if let Some(next) = &self.next {
                ((i128::from(next.pts) - i128::from(self.base)) * 24 + scale - 1) / scale
            } else {
                (i128::from(current.pts) - i128::from(self.base)) * 24 / scale + 1
            };
            let end = if self
                .next
                .as_ref()
                .is_some_and(|next| next.pts < current.pts)
                && (i128::from(current.pts) - i128::from(self.base)) * 24 % scale == 0
            {
                // At an exact background tick, framesync presents this picture
                // before consuming a following timestamp regression. Between
                // ticks both input events happen before the next output.
                let start =
                    ((i128::from(current.pts) - i128::from(self.base)) * 24 + scale - 1) / scale;
                end.max(start + 1)
            } else {
                end
            };
            let end = u64::try_from(end).map_err(io::Error::other)?;
            self.remaining = end.saturating_sub(self.tick);
            if self.remaining == 0 {
                continue;
            }
            let frame = current.pixels.rotate(self.container_rotation)?;
            self.current = Some(crate::transcode::rotate(
                match frame {
                    Pixels::Jpeg(frame) => compose_planes(
                        frame.planes,
                        &self.geometry,
                        self.panel,
                        Some(lumi_resample::VideoPlane::ChromaCenter),
                        true,
                    )?,
                    Pixels::Eight(frame) => compose(
                        frame.try_into()?,
                        &self.geometry,
                        self.panel,
                        Some(self.source.chroma_plane()),
                        self.source.full_range(),
                    )?,
                    Pixels::Ten(frame) => {
                        frame.positioned(&self.geometry, self.panel, self.source.chroma_plane())?
                    }
                },
                self.rotation,
            )?);
        }
        self.tick = self
            .tick
            .checked_add(1)
            .ok_or_else(|| invalid("Output frame count overflow."))?;
        self.remaining -= 1;
        Ok(self.current.clone())
    }
}
impl<R: Read + Seek> Iterator for Positioned<R> {
    type Item = io::Result<YuvFrame>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.frame() {
            Ok(Some(frame)) => Some(Ok(frame)),
            Ok(None) => {
                self.done = true;
                None
            }
            Err(error) => {
                self.done = true;
                Some(Err(error))
            }
        }
    }
}
fn compose(
    frame: crate::frames::Source420,
    geometry: &Geometry,
    panel: u16,
    chroma: Option<lumi_resample::VideoPlane>,
    jpeg_range: bool,
) -> io::Result<YuvFrame> {
    let to_plane = |bytes, divisor| {
        image::GrayImage::from_raw(
            frame.width.div_ceil(divisor),
            frame.height.div_ceil(divisor),
            bytes,
        )
        .ok_or_else(|| invalid("Invalid source plane."))
    };
    compose_planes(
        [
            to_plane(frame.y, 1)?,
            to_plane(frame.u, 2)?,
            to_plane(frame.v, 2)?,
        ],
        geometry,
        panel,
        chroma,
        jpeg_range,
    )
}
fn compose_planes(
    planes: [image::GrayImage; 3],
    geometry: &Geometry,
    panel: u16,
    chroma: Option<lumi_resample::VideoPlane>,
    jpeg_range: bool,
) -> io::Result<YuvFrame> {
    let placement = geometry.placement(u32::from(panel))?;
    // FFmpeg's 4:2:0 overlay aligns both axes to the chroma grid, including
    // negative coordinates. Keep this distinct from positioned RGBA images.
    let origin = placement.origin.map(|value| value & !1);
    let plane = |source: image::GrayImage, divisor: u32, background: u8| -> io::Result<Vec<u8>> {
        let size = placement.size.map(|value| value.div_ceil(divisor));
        let panel_side = u32::from(panel) / divisor;
        let [px, py] = origin.map(|value| value / i64::from(divisor));
        let left = px.max(0);
        let top = py.max(0);
        let right = (px + i64::from(size[0])).min(i64::from(panel_side));
        let bottom = (py + i64::from(size[1])).min(i64::from(panel_side));
        let mut canvas =
            image::GrayImage::from_pixel(panel_side, panel_side, image::Luma([background]));
        if right > left && bottom > top {
            let convert = |value: i64| u32::try_from(value).map_err(io::Error::other);
            let visible = [
                convert(left - px)?,
                convert(top - py)?,
                convert(right - left)?,
                convert(bottom - top)?,
            ];
            let previous = || crate::resample::gray_region(&source, size, visible, divisor == 2);
            let sampled = if let Some(chroma) = chroma {
                let phase = if divisor == 1 {
                    lumi_resample::VideoPlane::Luma
                } else {
                    chroma
                };
                let sampled = if jpeg_range {
                    lumi_resample::jpeg_video_plane_region(&source, size, visible, phase)
                } else {
                    lumi_resample::video_plane_region(&source, size, visible, phase)
                };
                match sampled {
                    Ok(output) => output,
                    Err(error) if error.kind() == io::ErrorKind::Unsupported && !jpeg_range => {
                        previous()?
                    }
                    Err(error) => return Err(error),
                }
            } else {
                previous()?
            };
            for (x, y, pixel) in sampled.enumerate_pixels() {
                canvas.put_pixel(convert(left)? + x, convert(top)? + y, *pixel);
            }
        }
        Ok(canvas.into_raw())
    };
    let [y, u, v] = planes;
    Ok(YuvFrame {
        width: usize::from(panel),
        height: usize::from(panel),
        y: plane(y, 1, 16)?,
        u: plane(u, 2, 128)?,
        v: plane(v, 2, 128)?,
    })
}
/// Encode one positioned GIF pass using the legacy black-canvas EOF policy.
/// # Errors
/// Returns bounded decode, geometry, composition, or encode errors.
pub fn encode_gif<R: std::io::BufRead + Seek, W: Write + Seek>(
    source: R,
    output: W,
    geometry: Geometry,
    panel: u16,
    rotation: u16,
) -> io::Result<W> {
    let frames = PositionedGif::open(source, geometry, panel, rotation)?;
    crate::video::encode_mp4(output, frames, panel, panel)
}
struct PositionedGif<'a> {
    source: crate::gif_decode::Frames<Box<dyn Read + 'a>>,
    next: Option<image::Frame>,
    geometry: Geometry,
    panel: u16,
    rotation: u16,
    elapsed: u64,
    tick: u64,
    remaining: u64,
    current: Option<YuvFrame>,
    read: u64,
    done: bool,
    deadline: std::time::Instant,
}
impl<'a> PositionedGif<'a> {
    fn open<R: std::io::BufRead + Seek + 'a>(
        source: R,
        geometry: Geometry,
        panel: u16,
        rotation: u16,
    ) -> io::Result<Self> {
        validate(&geometry, panel, rotation)?;
        let mut source = crate::gif_decode::Frames::open(
            Box::new(source) as Box<dyn Read + 'a>,
            crate::gif_decode::Mode::Upload,
        )?;
        let next = source.next().transpose().map_err(io::Error::other)?;
        Ok(Self {
            source,
            next,
            geometry,
            panel,
            rotation,
            elapsed: 0,
            tick: 0,
            remaining: 0,
            current: None,
            read: 0,
            done: false,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(600),
        })
    }
    fn frame(&mut self) -> io::Result<Option<YuvFrame>> {
        while self.remaining == 0 {
            if self.read >= 1_000_000 || std::time::Instant::now() >= self.deadline {
                return Err(invalid(
                    "GIF exceeds source-frame or conversion-time limit.",
                ));
            }
            let Some(frame) = self.next.take() else {
                return Ok(None);
            };
            self.read += 1;
            self.next = self.source.next().transpose().map_err(io::Error::other)?;
            let (numerator, denominator) = frame.delay().numer_denom_ms();
            let delay = u64::from(numerator) / u64::from(denominator.max(1));
            let delay = if delay < 10 { 100 } else { delay };
            let end = if self.next.is_some() {
                self.elapsed
                    .checked_add(delay * 24)
                    .ok_or_else(|| invalid("GIF duration overflow."))?
                    .div_ceil(1000)
            } else {
                self.elapsed / 1000 + 1
            };
            self.elapsed = self
                .elapsed
                .checked_add(delay * 24)
                .ok_or_else(|| invalid("GIF duration overflow."))?;
            self.remaining = end.saturating_sub(self.tick);
            if self.remaining == 0 {
                continue;
            }
            let rgba = frame.into_buffer();
            self.current = Some(crate::transcode::rotate(
                compose(
                    crate::gif_color::for_overlay(&rgba)?,
                    &self.geometry,
                    self.panel,
                    None,
                    false,
                )?,
                self.rotation,
            )?);
        }
        self.remaining -= 1;
        self.tick = self
            .tick
            .checked_add(1)
            .ok_or_else(|| invalid("GIF frame count overflow."))?;
        Ok(self.current.clone())
    }
}
impl Iterator for PositionedGif<'_> {
    type Item = io::Result<YuvFrame>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.frame() {
            Ok(Some(frame)) => Some(Ok(frame)),
            Ok(None) => {
                self.done = true;
                None
            }
            Err(error) => {
                self.done = true;
                Some(Err(error))
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Frames;
    use serde_json::Value;
    use std::io::Cursor;
    #[test]
    fn positioned_scaling_matches_independent_reference() {
        use sha2::{Digest, Sha256};
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/positioned-scale-cases.json")).unwrap();
        for case in cases {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures")
                .join(case["file"].as_str().unwrap());
            let input = std::fs::read(path).unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(&input)),
                case["source_sha256"]
            );
            let geometry = Geometry {
                source: [
                    u32::try_from(case["source"][0].as_u64().unwrap()).unwrap(),
                    u32::try_from(case["source"][1].as_u64().unwrap()).unwrap(),
                ],
                scale: case["scale"].as_f64().unwrap(),
                offset: [
                    case["offset"][0].as_f64().unwrap(),
                    case["offset"][1].as_f64().unwrap(),
                ],
            };
            let mut hash = Sha256::new();
            let mut bytes = 0_u64;
            for frame in Positioned::open(
                Cursor::new(input),
                geometry,
                64,
                u16::try_from(case["rotation"].as_u64().unwrap()).unwrap(),
            )
            .unwrap()
            {
                let frame = frame.unwrap();
                for plane in [&frame.y, &frame.u, &frame.v] {
                    hash.update(plane);
                    bytes += plane.len() as u64;
                }
            }
            assert_eq!(bytes, case["bytes"].as_u64().unwrap(), "{case}");
            assert_eq!(format!("{:x}", hash.finalize()), case["sha256"], "{case}");
        }
    }
    #[test]
    fn tiny_odd_gif_sources_encode_only_even_panel_frames() {
        let source = include_bytes!("../fixtures/gif-disposal/odd-3x3-transparent.gif");
        let output = encode_gif(
            Cursor::new(source),
            Cursor::new(Vec::new()),
            Geometry {
                source: [3, 3],
                scale: 1.0,
                offset: [0.0, 0.0],
            },
            32,
            90,
        )
        .unwrap();
        let frames = Frames::open(Cursor::new(output.into_inner())).unwrap();
        let mut count = 0;
        for frame in frames {
            let frame = frame.unwrap();
            assert_eq!((frame.pixels.width, frame.pixels.height), (32, 32));
            assert!(frame.pixels.is_valid());
            count += 1;
        }
        assert_eq!(count, 3);
    }
    #[test]
    fn positioned_gif_disposal_keeps_exact_luma_and_one_value_chroma_bound() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/gif-disposal");
        let mut cases: Vec<Value> =
            serde_json::from_slice(&std::fs::read(root.join("upload-cases.json")).unwrap())
                .unwrap();
        cases.extend(
            serde_json::from_slice::<Vec<Value>>(
                &std::fs::read(root.join("odd-upload-cases.json")).unwrap(),
            )
            .unwrap(),
        );
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let source = std::fs::read(root.join(format!("{name}.gif"))).unwrap();
            let expected = std::fs::read(root.join(format!("{name}-position.i420"))).unwrap();
            let geometry = Geometry {
                source: [
                    u32::try_from(case["size"][0].as_u64().unwrap()).unwrap(),
                    u32::try_from(case["size"][1].as_u64().unwrap()).unwrap(),
                ],
                scale: 1.0,
                offset: [0.0, 0.0],
            };
            let frames = PositionedGif::open(Cursor::new(source), geometry, 32, 0).unwrap();
            let mut actual = Vec::new();
            for frame in frames {
                let frame = frame.unwrap();
                actual.extend(frame.y);
                actual.extend(frame.u);
                actual.extend(frame.v);
            }
            assert_eq!(actual.len(), expected.len(), "{name}: frame count");
            let maximum = actual
                .iter()
                .zip(&expected)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            let luma = actual
                .as_chunks::<1536>()
                .0
                .iter()
                .zip(expected.as_chunks::<1536>().0.iter())
                .flat_map(|(a, b)| a[..1024].iter().zip(&b[..1024]))
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert_eq!(luma, 0, "{name}: disposal/background luma");
            assert!(
                u64::from(maximum) <= case["maximum_open_chroma_error"].as_u64().unwrap(),
                "{name}: I420 rounding {maximum}"
            );
        }
    }
    fn input(name: &str) -> &'static [u8] {
        match name {
            "avc-5fps.mp4" => include_bytes!("../fixtures/avc-5fps.mp4"),
            "avc-24fps.mp4" => include_bytes!("../fixtures/avc-24fps.mp4"),
            "avc-30fps.mp4" => include_bytes!("../fixtures/avc-30fps.mp4"),
            "avc-60fps.mp4" => include_bytes!("../fixtures/avc-60fps.mp4"),
            "avc-vfr.mp4" => include_bytes!("../fixtures/avc-vfr.mp4"),
            _ => panic!("Unknown reference source"),
        }
    }
    fn expected(name: &str) -> &'static [u8] {
        match name {
            "positioned-5fps.i420" => include_bytes!("../fixtures/positioned-5fps.i420"),
            "positioned-24fps.i420" => include_bytes!("../fixtures/positioned-24fps.i420"),
            "positioned-30fps.i420" => include_bytes!("../fixtures/positioned-30fps.i420"),
            "positioned-60fps.i420" => include_bytes!("../fixtures/positioned-60fps.i420"),
            "positioned-vfr.i420" => include_bytes!("../fixtures/positioned-vfr.i420"),
            "positioned-crop.i420" => include_bytes!("../fixtures/positioned-crop.i420"),
            "positioned-rotate.i420" => include_bytes!("../fixtures/positioned-rotate.i420"),
            "positioned-upscaled.i420" => include_bytes!("../fixtures/positioned-upscaled.i420"),
            "positioned-fractional.i420" => {
                include_bytes!("../fixtures/positioned-fractional.i420")
            }
            "positioned-scaled.i420" => include_bytes!("../fixtures/positioned-scaled.i420"),
            _ => panic!("Unknown positioned reference"),
        }
    }
    #[test]
    fn matroska_quantized_timestamps_keep_reference_positioned_frame_selection() {
        for (source, expected) in [
            (
                include_bytes!("../fixtures/avc-5fps.mkv").as_slice(),
                include_bytes!("../fixtures/avc-5fps-mkv-position.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-24fps.mkv").as_slice(),
                include_bytes!("../fixtures/avc-24fps-mkv-position.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-30fps.mkv").as_slice(),
                include_bytes!("../fixtures/avc-30fps-mkv-position.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-60fps.mkv").as_slice(),
                include_bytes!("../fixtures/avc-60fps-mkv-position.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-vfr.mkv").as_slice(),
                include_bytes!("../fixtures/avc-vfr-mkv-position.i420").as_slice(),
            ),
        ] {
            let frames = Positioned::open(
                Cursor::new(source),
                Geometry {
                    source: [48, 32],
                    scale: 1.0,
                    offset: [0.0, 0.0],
                },
                64,
                0,
            )
            .unwrap();
            let mut actual = Vec::new();
            for frame in frames {
                let frame = frame.unwrap();
                actual.extend(frame.y);
                actual.extend(frame.u);
                actual.extend(frame.v);
            }
            assert_eq!(
                actual.len(),
                expected.len(),
                "Matroska positioned frame count"
            );
            assert!(
                actual == expected,
                "Matroska frame selection differs at {:?}",
                actual.iter().zip(expected).position(|(a, b)| a != b)
            );
        }
    }
    #[test]
    fn positioned_gif_preserves_reference_final_timestamp_and_colors() {
        let fixture: Value =
            serde_json::from_str(include_str!("../fixtures/positioned-video.json")).unwrap();
        let case = fixture["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["input"] == "variable-delay.gif")
            .unwrap();
        let frames = PositionedGif::open(
            Cursor::new(include_bytes!("../fixtures/variable-delay.gif")),
            Geometry::from_value(&case["geometry"]).unwrap(),
            32,
            0,
        )
        .unwrap();
        let mut actual = Vec::new();
        let mut count = 0;
        for frame in frames {
            let frame = frame.unwrap();
            actual.extend(frame.y);
            actual.extend(frame.u);
            actual.extend(frame.v);
            count += 1;
        }
        assert_eq!(count, case["frames"].as_u64().unwrap());
        let reference = include_bytes!("../fixtures/positioned-gif.i420");
        assert_eq!(actual.len(), reference.len());
        let error = actual
            .iter()
            .zip(reference)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(
            u64::from(error) <= case["max_channel_error"].as_u64().unwrap(),
            "maximum plane error {error}"
        );
    }
    #[test]
    fn positioned_avc_timing_crop_chroma_alignment_and_rotation_match_reference() {
        let fixture: Value =
            serde_json::from_str(include_str!("../fixtures/positioned-video.json")).unwrap();
        for case in fixture["cases"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|case| case["input"] != "variable-delay.gif")
        {
            let geometry = Geometry::from_value(&case["geometry"]).unwrap();
            let panel = u16::try_from(case["panel"].as_u64().unwrap()).unwrap();
            let rotation = u16::try_from(case["rotation"].as_u64().unwrap()).unwrap();
            let frames = Positioned::open(
                Cursor::new(input(case["input"].as_str().unwrap())),
                geometry,
                panel,
                rotation,
            )
            .unwrap();
            let mut actual = Vec::new();
            let mut count = 0;
            for frame in frames {
                let frame = frame.unwrap();
                actual.extend(frame.y);
                actual.extend(frame.u);
                actual.extend(frame.v);
                count += 1;
            }
            let expected = expected(case["expected"].as_str().unwrap());
            assert_eq!(
                count,
                case["frames"].as_u64().unwrap(),
                "{}",
                case["expected"]
            );
            assert_eq!(actual.len(), expected.len());
            let error = actual
                .iter()
                .zip(expected)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert!(
                u64::from(error) <= case["max_channel_error"].as_u64().unwrap(),
                "{}: maximum plane error {error}",
                case["expected"]
            );
        }
    }
}
