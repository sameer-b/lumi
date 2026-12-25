use super::*;
use crate::decode::PrecisionFrames;
use sha2::{Digest, Sha256};
use std::io::Cursor;
fn cases() -> Vec<serde_json::Value> {
    serde_json::from_str(include_str!("../../fixtures/hevc-main10/reference.json")).unwrap()
}
fn av1_cases() -> Vec<serde_json::Value> {
    let mut cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../fixtures/av1-main10/reference.json")).unwrap();
    for case in &mut cases {
        case["source_dir"] = serde_json::json!("av1-main10");
    }
    cases
}
fn input(case: &serde_json::Value) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(case["source_dir"].as_str().unwrap_or("hevc-main10"))
        .join(case["file"].as_str().unwrap());
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        case["source_sha256"]
    );
    bytes
}
fn check_decoded(cases: Vec<serde_json::Value>) {
    for case in cases {
        let decoder = PrecisionFrames::open(Cursor::new(input(&case))).unwrap();
        assert_eq!(
            u64::from(decoder.movie().rotation_cw),
            case["container_rotation"].as_u64().unwrap()
        );
        let mut hash = Sha256::new();
        let mut pts = Vec::new();
        let mut durations = Vec::new();
        for frame in decoder {
            let frame = frame.unwrap();
            assert_eq!(format!("1/{}", frame.timescale), case["time_base"]);
            pts.push(frame.pts);
            durations.push(frame.duration);
            let Pixels::Ten(pixels) = frame.pixels else {
                panic!("Main10 was quantized before preparation");
            };
            assert_eq!(pixels.width as u64, case["width"].as_u64().unwrap());
            assert_eq!(pixels.height as u64, case["height"].as_u64().unwrap());
            for plane in [&pixels.y, &pixels.u, &pixels.v] {
                for value in plane {
                    hash.update(value.to_le_bytes());
                }
            }
        }
        assert_eq!(serde_json::json!(pts), case["pts"], "{}", case["file"]);
        if let Some(expected) = case.get("durations") {
            assert_eq!(serde_json::json!(durations), *expected, "{}", case["file"]);
        }
        assert_eq!(
            format!("{:x}", hash.finalize()),
            case["decoded_sha256"],
            "{}",
            case["file"]
        );
    }
}
#[test]
fn main10_decoded_precision_timing_and_crops_match_15_independent_captures() {
    let cases = cases();
    assert_eq!(cases.len(), 15);
    check_decoded(cases);
}
#[test]
fn av1_ten_bit_decoded_planes_and_timing_match_21_independent_captures() {
    let cases = av1_cases();
    assert_eq!(cases.len(), 21);
    check_decoded(cases);
}
fn prepared<'a>(
    bytes: &'a [u8],
    case: &serde_json::Value,
    kind: &str,
) -> Box<dyn Iterator<Item = io::Result<YuvFrame>> + 'a> {
    let width = u16::try_from(case["display"][0].as_u64().unwrap()).unwrap();
    let height = u16::try_from(case["display"][1].as_u64().unwrap()).unwrap();
    match kind {
        "cfr" => Box::new(
            crate::transcode::Prepared::open(Cursor::new(bytes), width, height, 0).unwrap(),
        ),
        "scaled" => {
            Box::new(crate::transcode::Prepared::open(Cursor::new(bytes), 32, 48, 90).unwrap())
        }
        "preview" => {
            let source = PrecisionFrames::open(Cursor::new(bytes)).unwrap();
            let rotation = source.movie().rotation_cw;
            let chroma = source.chroma_plane();
            Box::new(
                crate::cfr::Resampled::new(source, 10, move |pixels: Pixels| {
                    let pixels = pixels.rotate(rotation)?;
                    let size = pixels.dimensions()?;
                    pixels.resize_eight(size, chroma)
                })
                .map(|result| result.map(|pixels| (*pixels).clone())),
            )
        }
        "position" | "position_odd" => Box::new(
            crate::position_video::Positioned::open(
                Cursor::new(bytes),
                crate::position::Geometry {
                    source: [u32::from(width), u32::from(height)],
                    scale: case["prepared"][kind]["scale"].as_f64().unwrap(),
                    offset: [
                        case["prepared"][kind]["offset"][0].as_f64().unwrap(),
                        case["prepared"][kind]["offset"][1].as_f64().unwrap(),
                    ],
                },
                64,
                0,
            )
            .unwrap(),
        ),
        _ => unreachable!(),
    }
}
fn check_prepared(cases: Vec<serde_json::Value>) {
    for case in cases {
        let bytes = input(&case);
        for kind in ["cfr", "preview", "scaled", "position", "position_odd"] {
            let mut hash = Sha256::new();
            let mut total = 0_u64;
            for frame in prepared(&bytes, &case, kind) {
                let frame = frame.unwrap();
                for plane in [frame.y, frame.u, frame.v] {
                    total += plane.len() as u64;
                    hash.update(plane);
                }
            }
            assert_eq!(
                total,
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
fn main10_preparation_matches_75_independent_complete_outputs() {
    check_prepared(cases());
}
#[test]
fn av1_ten_bit_preparation_matches_105_independent_complete_outputs() {
    check_prepared(av1_cases());
}
fn check_preview(cases: &[serde_json::Value], root: &std::path::Path, names: &[&str]) {
    let directory = tempfile::tempdir().unwrap();
    let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
    for &name in names {
        let case = cases.iter().find(|case| case["file"] == name).unwrap();
        let bytes = input(case);
        let image = crate::position::ImageSource::read_video(Cursor::new(&bytes)).unwrap();
        let display = [
            case["display"][0].as_u64().unwrap(),
            case["display"][1].as_u64().unwrap(),
        ];
        assert_eq!(image.dimensions().map(u64::from), display);
        let preview = crate::position::ImageSource::read_video_loop(Cursor::new(bytes)).unwrap();
        assert_eq!(preview.source.map(u64::from), display);
        assert_eq!(
            preview.frames.len() as u64,
            case["prepared"]["preview"]["bytes"].as_u64().unwrap()
                / (display[0] * display[1] * 3 / 2)
        );
        let lease = crate::prepare::video(&cache, &root.join(name), 48, 32, 90).unwrap();
        let mut frames =
            crate::decode::Frames::open(std::fs::File::open(lease.path()).unwrap()).unwrap();
        assert_eq!((frames.movie().width, frames.movie().height), (32, 48));
        let count = frames
            .try_fold(0_u64, |count, frame| frame.map(|_| count + 1))
            .unwrap();
        assert_eq!(
            count,
            case["prepared"]["cfr"]["bytes"].as_u64().unwrap() / (display[0] * display[1] * 3 / 2)
        );
    }
}
#[test]
fn main10_preview_and_leased_native_encoding_keep_geometry_and_frame_counts() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/hevc-main10");
    check_preview(
        &cases(),
        &root,
        &["gradient.mp4", "crop.mkv", "rotate90.mp4"],
    );
}
#[test]
fn av1_ten_bit_preview_and_leased_encoding_keep_geometry_and_counts() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/av1-main10");
    check_preview(
        &av1_cases(),
        &root,
        &["lossless.ivf", "grain.webm", "rotate90.mp4"],
    );
}
#[test]
fn eight_bit_decoder_view_rejects_ten_bit_without_silent_quantization() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/hevc-main10/basic.mp4");
    let mut frames = crate::decode::Frames::open(std::fs::File::open(root).unwrap()).unwrap();
    let error = frames.next().unwrap().err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert!(frames.next().is_none());
}
