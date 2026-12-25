//! Independent JPEG sample-entry, container timing and edit qualification.
use sha2::{Digest, Sha256};
use std::io::Cursor;
fn cases() -> Vec<serde_json::Value> {
    serde_json::from_str(include_str!("../fixtures/mjpeg-movie/reference.json")).unwrap()
}
fn source(case: &serde_json::Value) -> Vec<u8> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/mjpeg-movie");
    let source = std::fs::read(root.join(case["file"].as_str().unwrap())).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&source)),
        case["source_sha256"]
    );
    source
}
#[test]
fn jpeg_movie_frames_and_timing_match_fifty_five_independent_captures() {
    let cases = cases();
    assert_eq!(cases.len(), 55);
    for case in cases {
        let source = source(&case);
        let frames = crate::decode::PrecisionFrames::open(Cursor::new(&source)).unwrap();
        assert!(frames.full_range());
        assert_eq!(
            u64::from(frames.movie().rotation_cw),
            case["rotation"].as_u64().unwrap()
        );
        assert_eq!(frames.movie().codec, crate::mp4_source::VideoCodec::Mjpeg);
        let mut hash = Sha256::new();
        let mut length = 0;
        let (mut pts, mut durations) = (Vec::new(), Vec::new());
        for frame in frames {
            let frame = frame.unwrap();
            assert_eq!(format!("1/{}", frame.timescale), case["time_base"]);
            pts.push(frame.pts);
            durations.push(frame.duration);
            let crate::precision::Pixels::Jpeg(frame) = frame.pixels else {
                panic!("Expected native JPEG planes")
            };
            for plane in frame.planes {
                length += plane.as_raw().len();
                hash.update(plane.as_raw());
            }
        }
        assert_eq!(serde_json::json!(pts), case["pts"], "{}", case["file"]);
        assert_eq!(
            serde_json::json!(durations),
            case["durations"],
            "{}",
            case["file"]
        );
        assert_eq!(
            length as u64,
            case["decoded_bytes"].as_u64().unwrap(),
            "{}",
            case["file"]
        );
        assert_eq!(
            format!("{:x}", hash.finalize()),
            case["decoded_sha256"],
            "{}",
            case["file"]
        );
    }
}
#[test]
fn jpeg_movie_preparation_matches_165_independent_complete_outputs() {
    for case in cases() {
        let source = source(&case);
        let width = u32::try_from(case["width"].as_u64().unwrap()).unwrap();
        let height = u32::try_from(case["height"].as_u64().unwrap()).unwrap();
        let rotation = u16::try_from(case["rotation"].as_u64().unwrap()).unwrap();
        let oriented = if matches!(rotation, 90 | 270) {
            [height, width]
        } else {
            [width, height]
        };
        for (kind, reference) in case["prepared"].as_object().unwrap() {
            let frames: Box<
                dyn Iterator<Item = std::io::Result<rusty_h264_common::YuvFrame>> + '_,
            > = match kind.as_str() {
                "cfr" => Box::new(
                    crate::cfr::Resampled::new(
                        crate::decode::PrecisionFrames::open(Cursor::new(&source)).unwrap(),
                        24,
                        move |pixels: crate::precision::Pixels| {
                            pixels
                                .rotate(rotation)?
                                .resize_eight(oriented, lumi_resample::VideoPlane::ChromaCenter)
                        },
                    )
                    .map(|frame| frame.map(|frame| (*frame).clone())),
                ),
                "scaled" => Box::new(
                    crate::transcode::Prepared::open(
                        Cursor::new(&source),
                        u16::try_from(case["scaled_size"][0].as_u64().unwrap()).unwrap(),
                        u16::try_from(case["scaled_size"][1].as_u64().unwrap()).unwrap(),
                        90,
                    )
                    .unwrap(),
                ),
                "positioned" => Box::new(
                    crate::position_video::Positioned::open(
                        Cursor::new(&source),
                        crate::position::Geometry {
                            source: oriented,
                            scale: 0.75,
                            offset: [0.0, 0.0],
                        },
                        64,
                        0,
                    )
                    .unwrap(),
                ),
                _ => unreachable!(),
            };
            let mut hash = Sha256::new();
            let mut length = 0;
            for frame in frames {
                let frame = frame.unwrap();
                for plane in [frame.y, frame.u, frame.v] {
                    length += plane.len();
                    hash.update(plane);
                }
            }
            assert_eq!(
                length as u64,
                reference["bytes"].as_u64().unwrap(),
                "{} {kind}",
                case["file"]
            );
            assert_eq!(
                format!("{:x}", hash.finalize()),
                reference["sha256"],
                "{} {kind}",
                case["file"]
            );
        }
    }
}
#[test]
fn jpeg_movies_preview_and_cache_normal_and_positioned_native_avc() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/mjpeg-movie");
    let directory = tempfile::tempdir().unwrap();
    let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
    let cases = cases();
    for name in [
        "65x49-yuvj422p.mov",
        "rotate-odd-422-270.mp4",
        "rotate-444-180.mov",
        "trimmed.mp4",
        "vfr.mov",
        "leading-gap.mov",
        "audio-first.mp4",
        "large-422-90.mov",
    ] {
        let case = cases.iter().find(|case| case["file"] == name).unwrap();
        let source = source(case);
        let mut dimensions = [
            u32::try_from(case["width"].as_u64().unwrap()).unwrap(),
            u32::try_from(case["height"].as_u64().unwrap()).unwrap(),
        ];
        if matches!(case["rotation"].as_u64().unwrap(), 90 | 270) {
            dimensions.swap(0, 1);
        }
        let preview = crate::position::ImageSource::read_video_loop(Cursor::new(&source)).unwrap();
        assert_eq!(preview.source, dimensions);
        assert!(!preview.frames.is_empty());
        assert_eq!(
            crate::position::ImageSource::read_video(Cursor::new(&source))
                .unwrap()
                .dimensions(),
            dimensions
        );
        let target = [
            u16::try_from(case["scaled_size"][0].as_u64().unwrap()).unwrap(),
            u16::try_from(case["scaled_size"][1].as_u64().unwrap()).unwrap(),
        ];
        let mut lease =
            crate::prepare::video(&cache, &root.join(name), target[0], target[1], 90).unwrap();
        let frames = crate::decode::Frames::open(lease.file()).unwrap();
        assert_eq!(
            (frames.movie().width, frames.movie().height),
            (target[1], target[0])
        );
        assert!(frames.full_range());
        assert!(frames.centered_signal());
        let mut count = 0;
        for frame in frames {
            frame.unwrap();
            count += 1;
        }
        assert_eq!(
            count,
            case["prepared"]["scaled"]["bytes"].as_u64().unwrap()
                / (u64::from(target[0]) * u64::from(target[1]) * 3 / 2)
        );
        drop(lease);
        let geometry = crate::position::Geometry {
            source: dimensions,
            scale: 0.75,
            offset: [0.0, 0.0],
        };
        let mut lease =
            crate::prepare::positioned_video(&cache, &root.join(name), &geometry, 64, 0, None)
                .unwrap();
        let frames = crate::decode::Frames::open(lease.file()).unwrap();
        assert!(!frames.full_range());
        assert_eq!(
            frames.centered_signal(),
            case["positioned_metadata"]["chroma_location"] == "center"
        );
        let mut count = 0;
        for frame in frames {
            frame.unwrap();
            count += 1;
        }
        assert_eq!(
            count,
            case["prepared"]["positioned"]["bytes"].as_u64().unwrap() / (64 * 64 * 3 / 2)
        );
    }
}
#[test]
fn unqualified_jpeg_cascade_is_an_error_instead_of_an_uncorrected_range_fallback() {
    let case = cases()
        .into_iter()
        .find(|case| case["file"] == "large-422-90.mov")
        .unwrap();
    let bytes = source(&case);
    let mut frames = crate::transcode::Prepared::open(Cursor::new(bytes), 32, 48, 0).unwrap();
    assert_eq!(
        frames.next().unwrap().err().unwrap().kind(),
        std::io::ErrorKind::Unsupported
    );
    assert!(frames.next().is_none());
}
