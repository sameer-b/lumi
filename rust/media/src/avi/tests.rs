use super::*;
use sha2::{Digest, Sha256};
use std::io::Cursor;
#[test]
fn avi_decoding_matches_independent_frames_and_timestamps() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../fixtures/avi/reference.json")).unwrap();
    assert_eq!(cases.len(), 12);
    for case in cases {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/avi")
            .join(case["file"].as_str().unwrap());
        let source = std::fs::read(path).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&source)),
            case["source_sha256"]
        );
        let mut frames = crate::decode::Frames::open(Cursor::new(&source)).unwrap();
        let (numerator, denominator) = case["time_base"].as_str().unwrap().split_once('/').unwrap();
        let numerator: i64 = numerator.parse().unwrap();
        let denominator: u32 = denominator.parse().unwrap();
        let mut hash = Sha256::new();
        let (mut pts, mut durations) = (Vec::new(), Vec::new());
        for frame in &mut frames {
            let frame = frame.unwrap();
            assert_eq!(frame.timescale, denominator);
            assert_eq!(
                [frame.pixels.width as u64, frame.pixels.height as u64],
                [
                    case["width"].as_u64().unwrap(),
                    case["height"].as_u64().unwrap()
                ]
            );
            assert_eq!(frame.pts % numerator, 0);
            assert_eq!(i64::from(frame.duration) % numerator, 0);
            pts.push(frame.pts / numerator);
            durations.push(i64::from(frame.duration) / numerator);
            hash.update(&frame.pixels.y);
            hash.update(&frame.pixels.u);
            hash.update(&frame.pixels.v);
        }
        assert_eq!(serde_json::json!(pts), case["pts"], "{}", case["file"]);
        assert_eq!(
            serde_json::json!(durations),
            case["durations"],
            "{}",
            case["file"]
        );
        assert_eq!(
            format!("{:x}", hash.finalize()),
            case["decoded_sha256"],
            "{}",
            case["file"]
        );
        assert!(frames.next().is_none());
    }
}
#[test]
fn avi_rejects_truncation_invalid_bounds_and_unqualified_headers() {
    let source = include_bytes!("../../fixtures/avi/vp8-basic.avi");
    for length in [0, 4, 12, 100, source.len() - 1] {
        assert!(inspect(&mut Cursor::new(&source[..length])).is_err());
    }
    let mut source = source.to_vec();
    let strh = source.windows(4).position(|w| w == b"strh").unwrap() + 8;
    for (offset, value) in [(20, 0_u32), (24, 0), (28, 1), (44, 1)] {
        let mut invalid = source.clone();
        invalid[strh + offset..strh + offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(inspect(&mut Cursor::new(invalid)).is_err());
    }
    let format = source.windows(4).position(|w| w == b"strf").unwrap() + 8;
    for offset in [4, 8] {
        let mut invalid = source.clone();
        invalid[format + offset..format + offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(inspect(&mut Cursor::new(invalid)).is_err());
    }
    source[format + 16..format + 20].copy_from_slice(b"MP43");
    assert!(inspect(&mut Cursor::new(source)).is_err());
}

#[test]
fn avi_preparation_matches_36_independent_complete_outputs() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../fixtures/avi/reference.json")).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/avi");
    for case in cases {
        let input = std::fs::read(root.join(case["file"].as_str().unwrap())).unwrap();
        for kind in ["cfr", "preview", "scaled"] {
            let frames: Box<dyn Iterator<Item = io::Result<rusty_h264_common::YuvFrame>> + '_> =
                match kind {
                    "cfr" => Box::new(
                        crate::transcode::Prepared::open(Cursor::new(&input), 64, 48, 0).unwrap(),
                    ),
                    "scaled" => Box::new(
                        crate::transcode::Prepared::open(Cursor::new(&input), 32, 48, 90).unwrap(),
                    ),
                    "preview" => Box::new(
                        crate::cfr::Resampled::new(
                            crate::decode::Frames::open(Cursor::new(&input)).unwrap(),
                            10,
                            Ok,
                        )
                        .map(|frame| frame.map(|frame| (*frame).clone())),
                    ),
                    _ => unreachable!(),
                };
            let mut hash = Sha256::new();
            let mut size = 0;
            for pixels in frames {
                let pixels = pixels.unwrap();
                for plane in [pixels.y, pixels.u, pixels.v] {
                    size += plane.len();
                    hash.update(plane);
                }
            }
            assert_eq!(
                size as u64,
                case["prepared"][kind]["bytes"].as_u64().unwrap(),
                "{} {kind}",
                case["file"]
            );
            assert_eq!(
                format!("{:x}", hash.finalize()),
                case["prepared"][kind]["sha256"],
                "{} {kind}",
                case["file"]
            );
        }
    }
}
#[test]
fn avi_sources_preview_and_prepare_cached_native_avc() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/avi");
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../fixtures/avi/reference.json")).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
    for name in ["vp8-opendml.avi", "vp9-audio.avi", "av1-fractional.avi"] {
        let source = std::fs::read(root.join(name)).unwrap();
        let preview = crate::position::ImageSource::read_video_loop(Cursor::new(source)).unwrap();
        assert_eq!(preview.source, [64, 48]);
        let mut lease = crate::prepare::video(&cache, &root.join(name), 32, 48, 90).unwrap();
        let frames = crate::decode::Frames::open(lease.file()).unwrap();
        assert_eq!((frames.movie().width, frames.movie().height), (48, 32));
        assert_eq!(frames.movie().codec, VideoCodec::Avc);
        let mut count = 0;
        for frame in frames {
            frame.unwrap();
            count += 1;
        }
        let reference = cases.iter().find(|case| case["file"] == name).unwrap();
        assert_eq!(
            count,
            reference["prepared"]["scaled"]["bytes"].as_u64().unwrap() / (48 * 32 * 3 / 2),
            "{name}"
        );
    }
}

#[test]
fn avi_rejects_index_ordering_and_excessive_record_nesting() {
    let bytes = include_bytes!("../../fixtures/avi/vp8-basic.avi");
    let mut ordered = bytes.to_vec();
    let flags = ordered.windows(4).position(|w| w == b"avih").unwrap() + 8 + 12;
    let value = u32::from_le_bytes(ordered[flags..flags + 4].try_into().unwrap()) | 0x20;
    ordered[flags..flags + 4].copy_from_slice(&value.to_le_bytes());
    assert!(inspect(&mut Cursor::new(ordered)).is_err());
    let movi = bytes.windows(4).position(|w| w == b"movi").unwrap();
    let mut media = Vec::new();
    for _ in 0..10 {
        let mut record = b"rec ".to_vec();
        record.extend_from_slice(&media);
        media = wrap(*b"LIST", &record);
    }
    let mut body = bytes[8..movi - 8].to_vec();
    let mut list = b"movi".to_vec();
    list.extend_from_slice(&media);
    body.extend_from_slice(&wrap(*b"LIST", &list));
    assert!(
        inspect(&mut Cursor::new(wrap(*b"RIFF", &body)))
            .unwrap_err()
            .to_string()
            .contains("nesting")
    );
}

fn wrap(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut bytes = kind.to_vec();
    bytes.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        bytes.push(0);
    }
    bytes
}
