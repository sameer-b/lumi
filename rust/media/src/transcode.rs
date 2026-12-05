//! Streaming native AVC conversion. Scaling and CFR behavior remain under qualification.
use crate::decode::{Frame, Frames};
use image::{GrayImage, imageops};
use rusty_h264_common::YuvFrame;
use std::io::{self, Read, Seek, Write};

/// Decode AVC MP4, apply container rotation, scale, apply user rotation, and
/// encode a bounded 24-fps MP4 without an executable codec helper.
///
/// # Errors
/// Returns unsupported-container, decode, geometry, timing, or encode errors.
pub fn encode<R: Read + Seek, W: Write + Seek>(
    source: R,
    output: W,
    width: u16,
    height: u16,
    rotation: u16,
) -> io::Result<W> {
    if !matches!(rotation, 0 | 90 | 180 | 270)
        || width < 16
        || height < 16
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
        || usize::from(width) * usize::from(height) > 480 * 1920
    {
        return Err(invalid("Unsupported target geometry or rotation."));
    }
    let source = Frames::open(source)?;
    let container_rotation = source.movie().rotation_cw;
    let frames = Prepared {
        source,
        current: None,
        remaining: 0,
        tick: 0,
        done: false,
        width,
        height,
        rotation,
        container_rotation,
    };
    let (width, height) = if matches!(rotation, 90 | 270) {
        (height, width)
    } else {
        (width, height)
    };
    crate::video::encode_mp4(output, frames, width, height)
}

struct Prepared<R> {
    source: Frames<R>,
    current: Option<YuvFrame>,
    remaining: u64,
    tick: u64,
    done: bool,
    width: u16,
    height: u16,
    rotation: u16,
    container_rotation: u16,
}
impl<R: Read + Seek> Prepared<R> {
    fn frame(&mut self) -> io::Result<Option<YuvFrame>> {
        while self.remaining == 0 {
            let Some(frame) = self.source.next() else {
                return Ok(None);
            };
            let frame = frame?;
            self.remaining = repetitions(&frame, self.tick)?;
            if self.remaining == 0 {
                continue;
            }
            let rotated = rotate(frame.pixels, self.container_rotation)?;
            let scaled = resize(rotated, u32::from(self.width), u32::from(self.height))?;
            self.current = Some(rotate(scaled, self.rotation)?);
        }
        self.tick = self
            .tick
            .checked_add(1)
            .ok_or_else(|| invalid("Output frame count overflows."))?;
        self.remaining -= 1;
        Ok(self.current.clone())
    }
}
impl<R: Read + Seek> Iterator for Prepared<R> {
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
fn repetitions(frame: &Frame, tick: u64) -> io::Result<u64> {
    repetitions_at_rate(frame, tick, 24)
}
pub(crate) fn repetitions_at_rate(frame: &Frame, tick: u64, rate: u32) -> io::Result<u64> {
    // Same +/-1.1-frame drift thresholds and nearest-even duplication rule as
    // the legacy CFR path. Integer arithmetic avoids long-clip clock drift.
    let scale = i128::from(frame.timescale);
    if scale == 0 {
        return Err(invalid("Zero source timescale."));
    }
    let end = (i128::from(frame.pts) + i128::from(frame.duration)) * i128::from(rate);
    let delta = end - i128::from(tick) * scale;
    if delta * 10 < -11 * scale {
        return Ok(0);
    }
    if delta * 10 <= 11 * scale {
        return Ok(1);
    }
    let whole = delta / scale;
    let remainder = delta % scale;
    let count =
        whole + i128::from(remainder * 2 > scale || (remainder * 2 == scale && whole % 2 != 0));
    u64::try_from(count).map_err(io::Error::other)
}
fn resize(frame: YuvFrame, width: u32, height: u32) -> io::Result<YuvFrame> {
    if frame.width == width as usize && frame.height == height as usize {
        return Ok(frame);
    }
    let source_width = u32::try_from(frame.width).map_err(io::Error::other)?;
    let source_height = u32::try_from(frame.height).map_err(io::Error::other)?;
    let plane = |bytes, divisor| -> io::Result<Vec<u8>> {
        let image = GrayImage::from_raw(source_width / divisor, source_height / divisor, bytes)
            .ok_or_else(|| invalid("Invalid source plane."))?;
        Ok(imageops::resize(
            &image,
            width / divisor,
            height / divisor,
            imageops::FilterType::CatmullRom,
        )
        .into_raw())
    };
    Ok(YuvFrame {
        width: width as usize,
        height: height as usize,
        y: plane(frame.y, 1)?,
        u: plane(frame.u, 2)?,
        v: plane(frame.v, 2)?,
    })
}
pub(crate) fn rotate(frame: YuvFrame, angle: u16) -> io::Result<YuvFrame> {
    if angle == 0 {
        return Ok(frame);
    }
    let width = u32::try_from(frame.width).map_err(io::Error::other)?;
    let height = u32::try_from(frame.height).map_err(io::Error::other)?;
    let plane = |bytes, divisor| -> io::Result<Vec<u8>> {
        let image = GrayImage::from_raw(width / divisor, height / divisor, bytes)
            .ok_or_else(|| invalid("Invalid rotation plane."))?;
        Ok(match angle {
            90 => imageops::rotate90(&image),
            180 => imageops::rotate180(&image),
            270 => imageops::rotate270(&image),
            _ => return Err(invalid("Invalid rotation.")),
        }
        .into_raw())
    };
    let (output_width, output_height) = if matches!(angle, 90 | 270) {
        (frame.height, frame.width)
    } else {
        (frame.width, frame.height)
    };
    Ok(YuvFrame {
        width: output_width,
        height: output_height,
        y: plane(frame.y, 1)?,
        u: plane(frame.u, 2)?,
        v: plane(frame.v, 2)?,
    })
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn constant_rate_selection_matches_independent_reference() {
        for (input, expected) in [
            (
                include_bytes!("../fixtures/avc-vfr.mp4").as_slice(),
                include_bytes!("../fixtures/avc-vfr-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-5fps.mp4").as_slice(),
                include_bytes!("../fixtures/avc-5fps-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-24fps.mp4").as_slice(),
                include_bytes!("../fixtures/avc-24fps-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-30fps.mp4").as_slice(),
                include_bytes!("../fixtures/avc-30fps-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-60fps.mp4").as_slice(),
                include_bytes!("../fixtures/avc-60fps-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-5fps.mkv").as_slice(),
                include_bytes!("../fixtures/avc-5fps-mkv-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-24fps.mkv").as_slice(),
                include_bytes!("../fixtures/avc-24fps-mkv-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-30fps.mkv").as_slice(),
                include_bytes!("../fixtures/avc-30fps-mkv-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-60fps.mkv").as_slice(),
                include_bytes!("../fixtures/avc-60fps-mkv-cfr.i420").as_slice(),
            ),
            (
                include_bytes!("../fixtures/avc-vfr.mkv").as_slice(),
                include_bytes!("../fixtures/avc-vfr-mkv-cfr.i420").as_slice(),
            ),
        ] {
            let frames = Prepared {
                source: Frames::open(Cursor::new(input)).unwrap(),
                current: None,
                remaining: 0,
                tick: 0,
                done: false,
                width: 48,
                height: 32,
                rotation: 0,
                container_rotation: 0,
            };
            let mut actual = Vec::new();
            for frame in frames {
                let frame = frame.unwrap();
                actual.extend_from_slice(&frame.y);
                actual.extend_from_slice(&frame.u);
                actual.extend_from_slice(&frame.v);
            }
            assert_eq!(actual.len(), expected.len(), "CFR output length");
            assert!(
                actual.as_slice() == expected,
                "CFR frame selection differs at byte {:?}",
                actual.iter().zip(expected).position(|(a, b)| a != b)
            );
        }
    }
    #[test]
    fn streams_b_frames_to_24fps_with_rotated_target_dimensions() {
        let source = Cursor::new(include_bytes!("../fixtures/avc-bframes.mp4"));
        let output = encode(source, Cursor::new(Vec::new()), 32, 16, 90)
            .unwrap()
            .into_inner();
        let frames = Frames::open(Cursor::new(output)).unwrap();
        assert_eq!((frames.movie().width, frames.movie().height), (16, 32));
        assert_eq!(frames.movie().samples.len(), 24);
        assert_eq!(frames.count(), 24);
    }
    #[test]
    fn plane_rotations_are_lossless_and_preserve_chroma() {
        let mut frame = YuvFrame::black(16, 32);
        for (index, value) in frame.y.iter_mut().enumerate() {
            *value = u8::try_from(index % 251).unwrap();
        }
        frame.u.fill(40);
        frame.v.fill(210);
        let expected = frame.clone();
        let rotated = rotate(rotate(frame, 90).unwrap(), 270).unwrap();
        assert_eq!(rotated.y, expected.y);
        assert_eq!(rotated.u, expected.u);
        assert_eq!(rotated.v, expected.v);
        assert!(
            encode(
                Cursor::new(Vec::new()),
                Cursor::new(Vec::new()),
                65534,
                65534,
                0
            )
            .is_err()
        );
    }
}
