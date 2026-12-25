//! Streaming native AVC conversion. Scaling and CFR behavior remain under qualification.
use crate::{decode::PrecisionFrames, precision::Pixels};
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
    let frames = Prepared::open(source, width, height, rotation)?;
    let (width, height) = if matches!(rotation, 90 | 270) {
        (height, width)
    } else {
        (width, height)
    };
    let signal = frames.signal;
    crate::video::encode_mp4_with_signal(output, frames, width, height, signal)
}

type Transform = Box<dyn FnMut(Pixels) -> io::Result<YuvFrame>>;
pub(crate) struct Prepared<R> {
    signal: crate::color::Signal,
    source: crate::cfr::Resampled<PrecisionFrames<R>, Transform, YuvFrame, Pixels>,
}
impl<R: Read + Seek> Prepared<R> {
    pub(crate) fn open(source: R, width: u16, height: u16, rotation: u16) -> io::Result<Self> {
        if !matches!(rotation, 0 | 90 | 180 | 270)
            || width < 16
            || height < 16
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || usize::from(width) * usize::from(height) > 480 * 1920
        {
            return Err(invalid("Unsupported target geometry or rotation."));
        }
        let source = PrecisionFrames::open(source)?;
        let container_rotation = source.movie().rotation_cw;
        let origin = source.cfr_origin();
        let signal = crate::color::Signal {
            present: source.explicit_signal(),
            full_range: source.full_range(),
            centered: source.centered_signal(),
        };
        let chroma = source.chroma_plane();
        let map: Transform = Box::new(move |pixels| {
            let pixels = pixels.rotate(container_rotation)?;
            let pixels = pixels.resize_eight([u32::from(width), u32::from(height)], chroma)?;
            rotate(pixels, rotation)
        });
        Ok(Self {
            signal,
            source: crate::cfr::Resampled::new(source, 24, map).with_origin(origin),
        })
    }
}
impl<R: Read + Seek> Iterator for Prepared<R> {
    type Item = io::Result<YuvFrame>;
    fn next(&mut self) -> Option<Self::Item> {
        self.source
            .next()
            .map(|result| result.map(|frame| (*frame).clone()))
    }
}
pub(crate) fn resize(
    frame: YuvFrame,
    width: u32,
    height: u32,
    chroma: lumi_resample::VideoPlane,
) -> io::Result<YuvFrame> {
    if frame.width == width as usize && frame.height == height as usize {
        return Ok(frame);
    }
    let source_width = u32::try_from(frame.width).map_err(io::Error::other)?;
    let source_height = u32::try_from(frame.height).map_err(io::Error::other)?;
    let plane = |bytes, divisor, phase| -> io::Result<Vec<u8>> {
        let image = GrayImage::from_raw(source_width / divisor, source_height / divisor, bytes)
            .ok_or_else(|| invalid("Invalid source plane."))?;
        match lumi_resample::video_plane_image(&image, [width / divisor, height / divisor], phase) {
            Ok(output) => Ok(output.into_raw()),
            // Preserve previously accepted geometry until cascaded filtering is qualified.
            Err(error) if error.kind() == io::ErrorKind::Unsupported => Ok(imageops::resize(
                &image,
                width / divisor,
                height / divisor,
                imageops::FilterType::CatmullRom,
            )
            .into_raw()),
            Err(error) => Err(error),
        }
    };
    Ok(YuvFrame {
        width: width as usize,
        height: height as usize,
        y: plane(frame.y, 1, lumi_resample::VideoPlane::Luma)?,
        u: plane(frame.u, 2, chroma)?,
        v: plane(frame.v, 2, chroma)?,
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
    use crate::decode::Frames;
    use std::io::Cursor;
    #[test]
    fn scaled_video_matches_independent_reference() {
        use sha2::{Digest, Sha256};
        let mut cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/scaled-video-cases.json")).unwrap();
        cases.extend(
            serde_json::from_str::<Vec<serde_json::Value>>(include_str!(
                "../fixtures/container-rotation/reference.json"
            ))
            .unwrap(),
        );
        for case in cases {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures")
                .join(case["file"].as_str().unwrap());
            let input = std::fs::read(path).unwrap();
            if let Some(rotation) = case.get("container_rotation") {
                let source = Frames::open(Cursor::new(&input)).unwrap();
                assert_eq!(
                    u64::from(source.movie().rotation_cw),
                    rotation.as_u64().unwrap()
                );
            }
            assert_eq!(
                format!("{:x}", Sha256::digest(&input)),
                case["source_sha256"]
            );
            let width = u16::try_from(case["size"][0].as_u64().unwrap()).unwrap();
            let height = u16::try_from(case["size"][1].as_u64().unwrap()).unwrap();
            let rotation = u16::try_from(case["rotation"].as_u64().unwrap()).unwrap();
            let mut hash = Sha256::new();
            let mut bytes = 0;
            for frame in Prepared::open(Cursor::new(input), width, height, rotation).unwrap() {
                let frame = frame.unwrap();
                for plane in [&frame.y, &frame.u, &frame.v] {
                    hash.update(plane);
                    bytes += plane.len();
                }
            }
            assert_eq!(bytes as u64, case["bytes"].as_u64().unwrap(), "{case}");
            assert_eq!(format!("{:x}", hash.finalize()), case["sha256"], "{case}");
        }
    }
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
            let frames = Prepared::open(Cursor::new(input), 48, 32, 0).unwrap();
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
