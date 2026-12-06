//! Bounded native source-frame preparation. Timing/resampling is under qualification.

use image::{DynamicImage, RgbImage};
use rusty_h264_common::YuvFrame;
use std::io::{self, BufRead, Seek, Write};
use std::time::{Duration, Instant};

/// Decoded source planes may have odd dimensions; final encoder frames remain even.
pub(crate) struct Source420 {
    pub width: u32,
    pub height: u32,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}
impl TryFrom<YuvFrame> for Source420 {
    type Error = io::Error;
    fn try_from(frame: YuvFrame) -> io::Result<Self> {
        Ok(Self {
            width: u32::try_from(frame.width).map_err(io::Error::other)?,
            height: u32::try_from(frame.height).map_err(io::Error::other)?,
            y: frame.y,
            u: frame.u,
            v: frame.v,
        })
    }
}

/// Encode one pass through an animated GIF, retaining only the decoder's
/// disposal canvas and current prepared frame. GIF loop counts are ignored.
///
/// This is a qualification API: `FFmpeg` timing/scaling equivalence and panel
/// playback must pass before it replaces production media conversion.
///
/// # Errors
/// Returns malformed-input, resource, geometry, rotation, and encoder errors.
pub fn encode_gif<R: BufRead + Seek, W: Write + Seek>(
    source: R,
    output: W,
    width: u16,
    height: u16,
    rotate: u16,
) -> io::Result<W> {
    let frames = GifFrames::open(source, width, height, rotate)?;
    let (output_width, output_height) = if matches!(rotate, 90 | 270) {
        (height, width)
    } else {
        (width, height)
    };
    crate::video::encode_mp4(output, frames, output_width, output_height)
}

struct GifFrames<'a> {
    source: crate::gif_decode::Frames<Box<dyn std::io::Read + 'a>>,
    current: Option<YuvFrame>,
    remaining: u64,
    // Milliseconds multiplied by 24; output timestamps advance by 1000.
    end_ticks: u64,
    tick: u64,
    read: u64,
    width: u16,
    height: u16,
    rotate: u16,
    done: bool,
    deadline: Instant,
}

impl Iterator for GifFrames<'_> {
    type Item = io::Result<YuvFrame>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let result = self.frame();
        match result {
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

impl<'a> GifFrames<'a> {
    fn open<R: BufRead + Seek + 'a>(
        source: R,
        width: u16,
        height: u16,
        rotate: u16,
    ) -> io::Result<Self> {
        dimensions(width, height)?;
        if !matches!(rotate, 0 | 90 | 180 | 270) {
            return Err(invalid("Invalid rotation."));
        }
        let decoder = crate::gif_decode::Frames::open(
            Box::new(source) as Box<dyn std::io::Read + '_>,
            crate::gif_decode::Mode::Upload,
        )?;
        Ok(Self {
            source: decoder,
            current: None,
            remaining: 0,
            end_ticks: 0,
            tick: 0,
            read: 0,
            width,
            height,
            rotate,
            done: false,
            deadline: Instant::now() + Duration::from_secs(600),
        })
    }

    fn frame(&mut self) -> io::Result<Option<YuvFrame>> {
        while self.remaining == 0 {
            if self.read >= 1_000_000 || Instant::now() >= self.deadline {
                return Err(invalid(
                    "GIF exceeds source-frame or conversion-time limit.",
                ));
            }
            let Some(frame) = self.source.next() else {
                return Ok(None);
            };
            let frame = frame.map_err(io::Error::other)?;
            self.read += 1;
            let (numerator, denominator) = frame.delay().numer_denom_ms();
            let delay_ms = u64::from(numerator) / u64::from(denominator.max(1));
            // The reference demuxer defaults zero-delay GIF frames to 100 ms;
            // a one-centisecond frame retains its explicit 10 ms duration.
            let delay_ms = if delay_ms < 10 { 100 } else { delay_ms };
            self.end_ticks = self
                .end_ticks
                .checked_add(delay_ms * 24)
                .ok_or_else(|| invalid("GIF duration overflow."))?;
            // Match the reference constant-frame-rate drift thresholds and
            // nearest-even duplication count for contiguous GIF timestamps.
            // Short frames are retained until drift is more than 1.1 frames.
            let delta = i128::from(self.end_ticks) - i128::from(self.tick);
            self.remaining = if delta < -1100 {
                0
            } else if delta > 1100 {
                let whole = u64::try_from(delta / 1000).map_err(io::Error::other)?;
                let fraction = delta % 1000;
                whole + u64::from(fraction > 500 || (fraction == 500 && whole % 2 != 0))
            } else {
                1
            };
            if self.remaining == 0 {
                continue;
            }
            let image = DynamicImage::ImageRgba8(frame.into_buffer()).to_rgb8();
            let scaled = image::imageops::resize(
                &image,
                u32::from(self.width),
                u32::from(self.height),
                image::imageops::FilterType::Triangle,
            );
            let scaled = match self.rotate {
                90 => image::imageops::rotate90(&scaled),
                180 => image::imageops::rotate180(&scaled),
                270 => image::imageops::rotate270(&scaled),
                _ => scaled,
            };
            self.current = Some(crate::gif_color::opaque_frame(scaled)?);
        }
        self.tick += 1000;
        self.remaining -= 1;
        Ok(self.current.clone())
    }
}

/// Convert RGB to limited-range BT.601 I420 with 2x2 box chroma reduction.
///
/// # Errors
/// Rejects odd, zero, or oversized source-frame dimensions. Encoder output
/// dimensions are checked separately; small sources can be positioned/scaled.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Explicit clamping to byte range.
pub fn rgb_to_i420(image: &RgbImage) -> io::Result<YuvFrame> {
    let width = u16::try_from(image.width()).map_err(io::Error::other)?;
    let height = u16::try_from(image.height()).map_err(io::Error::other)?;
    if width == 0
        || height == 0
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
        || usize::from(width) * usize::from(height) > 4096 * 2160
    {
        return Err(invalid(
            "RGB source must have even, nonzero bounded dimensions.",
        ));
    }
    let width = usize::from(width);
    let height = usize::from(height);
    let mut frame = YuvFrame::black(width, height);
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let mut rgb = [0_i32; 3];
            for dy in 0..2 {
                for dx in 0..2 {
                    let index = (y + dy) * width + x + dx;
                    let pixel = &image.as_raw()[index * 3..index * 3 + 3];
                    let [r, g, b] = [
                        i32::from(pixel[0]),
                        i32::from(pixel[1]),
                        i32::from(pixel[2]),
                    ];
                    frame.y[index] = (((16829 * r + 33039 * g + 6416 * b + 32768) >> 16) + 16)
                        .clamp(16, 235) as u8;
                    rgb[0] += r;
                    rgb[1] += g;
                    rgb[2] += b;
                }
            }
            let [r, g, b] = rgb;
            let index = (y / 2) * (width / 2) + x / 2;
            frame.u[index] =
                (((-9714 * r - 19071 * g + 28784 * b + 131_072) >> 18) + 128).clamp(16, 240) as u8;
            frame.v[index] =
                (((28784 * r - 24103 * g - 4681 * b + 131_072) >> 18) + 128).clamp(16, 240) as u8;
        }
    }
    Ok(frame)
}

fn dimensions(width: u16, height: u16) -> io::Result<()> {
    if width < 16
        || height < 16
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
        || usize::from(width) * usize::from(height) > 480 * 1920
    {
        return Err(invalid("Frames must have even supported panel dimensions."));
    }
    Ok(())
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn plain_gif_upload_retains_reference_transparent_rgb_timing_and_color() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/gif-disposal");
        let cases: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(root.join("plain-upload-cases.json")).unwrap())
                .unwrap();
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let source = std::fs::read(root.join(format!("{name}.gif"))).unwrap();
            let reference = std::fs::read(root.join(format!("{name}.i420"))).unwrap();
            let frames = GifFrames::open(Cursor::new(source), 16, 16, 0).unwrap();
            let mut actual = Vec::new();
            for frame in frames {
                let frame = frame.unwrap();
                actual.extend(frame.y);
                actual.extend(frame.u);
                actual.extend(frame.v);
            }
            assert_eq!(actual.len(), reference.len(), "{name}: timing");
            let luma = actual
                .as_chunks::<384>()
                .0
                .iter()
                .zip(reference.as_chunks::<384>().0.iter())
                .flat_map(|(a, b)| a[..256].iter().zip(&b[..256]))
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            let color = actual
                .iter()
                .zip(&reference)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert_eq!(luma, 0, "{name}: luma");
            assert!(color <= 1, "{name}: chroma {color}");
        }
    }

    #[test]
    fn small_even_sources_are_valid_before_positioning_but_encoder_outputs_stay_bounded() {
        for (width, height) in [(2, 2), (4, 12), (4096, 2)] {
            let frame =
                rgb_to_i420(&RgbImage::from_pixel(width, height, image::Rgb([0; 3]))).unwrap();
            assert_eq!(frame.y.len(), usize::try_from(width * height).unwrap());
            assert!(frame.y.iter().all(|value| *value == 16));
        }
        assert!(rgb_to_i420(&RgbImage::new(0, 2)).is_err());
        assert!(rgb_to_i420(&RgbImage::new(3, 2)).is_err());
        assert!(rgb_to_i420(&RgbImage::new(65536, 2)).is_err());
        assert!(encode_gif(Cursor::new(b"invalid"), Cursor::new(Vec::new()), 2, 2, 0).is_err());
    }

    #[test]
    fn rgb_primaries_have_limited_range_bt601_values() {
        for (rgb, expected) in [
            ([0, 0, 0], [16, 128, 128]),
            ([255, 255, 255], [235, 128, 128]),
            ([255, 0, 0], [81, 90, 240]),
            ([0, 255, 0], [145, 54, 34]),
            ([0, 0, 255], [41, 240, 110]),
        ] {
            let frame = rgb_to_i420(&RgbImage::from_pixel(16, 16, image::Rgb(rgb))).unwrap();
            assert!(frame.y.iter().all(|value| *value == expected[0]));
            assert!(frame.u.iter().all(|value| *value == expected[1]));
            assert!(frame.v.iter().all(|value| *value == expected[2]));
        }
        assert!(rgb_to_i420(&RgbImage::new(17, 16)).is_err());
    }

    #[test]
    fn variable_delays_match_captured_reference_frame_selection() {
        let frames = GifFrames::open(
            Cursor::new(include_bytes!("../fixtures/variable-delay.gif")),
            16,
            16,
            0,
        )
        .unwrap();
        let expected: Vec<u8> =
            serde_json::from_str(include_str!("../fixtures/variable-delay-luma.json")).unwrap();
        let actual: Vec<_> = frames.map(|frame| frame.unwrap().y[0]).collect();
        assert_eq!(actual.len(), expected.len());
        for (index, (actual, expected)) in actual.into_iter().zip(expected).enumerate() {
            assert!(
                actual.abs_diff(expected) <= 1,
                "frame {index}: {actual} != {expected}"
            );
        }
    }

    #[test]
    fn gif_is_read_once_and_resampled_without_collecting_whole_animation() {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            encoder
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .unwrap();
            for rgb in [[255, 0, 0, 255], [0, 0, 255, 255]] {
                encoder
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(16, 32, image::Rgba(rgb)),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(250, 1),
                    ))
                    .unwrap();
            }
        }
        let output = encode_gif(Cursor::new(bytes), Cursor::new(Vec::new()), 16, 32, 90)
            .unwrap()
            .into_inner();
        let mut mp4 =
            mp4::Mp4Reader::read_header(Cursor::new(&output), output.len() as u64).unwrap();
        assert_eq!(mp4.sample_count(1).unwrap(), 12);
        let track = &mp4.tracks()[&1];
        assert_eq!((track.width(), track.height()), (32, 16));
        assert!(mp4.read_sample(1, 12).unwrap().is_some());
    }
}
