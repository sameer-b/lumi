use sha2::{Digest, Sha256};
use std::{io::Cursor, path::PathBuf};
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/mpeg4-matroska")
}
fn dimensions(case: &serde_json::Value) -> [u32; 2] {
    [
        u32::try_from(case["width"].as_u64().unwrap()).unwrap(),
        u32::try_from(case["height"].as_u64().unwrap()).unwrap(),
    ]
}
fn cases() -> Vec<serde_json::Value> {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../fixtures/mpeg4-matroska/reference.json")).unwrap();
    assert_eq!(cases.len(), 21);
    cases
}
#[test]
fn mpeg4_matroska_pixels_and_best_effort_timing_match_independent_reference() {
    for case in cases() {
        let source = std::fs::read(root().join(case["file"].as_str().unwrap())).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&source)),
            case["source_sha256"]
        );
        let mut frames = crate::decode::Frames::open(Cursor::new(source)).unwrap();
        assert_eq!(
            u64::from(frames.movie().rotation_cw),
            case["rotation_cw"].as_u64().unwrap_or(0)
        );
        let (n, d) = case["time_base"].as_str().unwrap().split_once('/').unwrap();
        let (n, d): (i64, u32) = (n.parse().unwrap(), d.parse().unwrap());
        for (count, expected) in case["frames"].as_array().unwrap().iter().enumerate() {
            let frame = frames
                .next()
                .unwrap()
                .unwrap_or_else(|error| panic!("{} frame {count}: {error}", case["file"]));
            assert_eq!(
                [frame.pixels.width as u64, frame.pixels.height as u64],
                [
                    case["coded_size"][0].as_u64().unwrap(),
                    case["coded_size"][1].as_u64().unwrap()
                ]
            );
            let mut hash = Sha256::new();
            for plane in [&frame.pixels.y, &frame.pixels.u, &frame.pixels.v] {
                hash.update(plane);
            }
            assert_eq!(
                format!("{:x}", hash.finalize()),
                expected["sha256"],
                "{} frame {count}",
                case["file"]
            );
            assert_eq!(
                frame.pts,
                expected["pts"].as_i64().unwrap() * n,
                "{} frame {count}",
                case["file"]
            );
            assert_eq!(
                i64::from(frame.duration),
                expected["duration"].as_i64().unwrap() * n,
                "{} frame {count}",
                case["file"]
            );
            assert_eq!(frame.timescale, d);
        }
        assert!(frames.next().is_none(), "{}", case["file"]);
    }
}
#[test]
fn mpeg4_matroska_cfr_preview_and_scaled_rotated_planes_match_reference() {
    for case in cases() {
        let source = std::fs::read(root().join(case["file"].as_str().unwrap())).unwrap();
        for kind in ["cfr", "scaled", "preview", "positioned"] {
            let rotation = u16::try_from(case["rotation_cw"].as_u64().unwrap_or(0)).unwrap();
            let origin = crate::decode::Frames::open(Cursor::new(source.clone()))
                .unwrap()
                .cfr_origin();
            let frames: Box<dyn Iterator<Item = std::io::Result<rusty_h264_common::YuvFrame>>> =
                match kind {
                    "cfr" => Box::new(
                        crate::transcode::Prepared::open(
                            Cursor::new(source.clone()),
                            u16::try_from(dimensions(&case)[0]).unwrap(),
                            u16::try_from(dimensions(&case)[1]).unwrap(),
                            0,
                        )
                        .unwrap(),
                    ),
                    "scaled" => Box::new(
                        crate::transcode::Prepared::open(Cursor::new(source.clone()), 64, 48, 90)
                            .unwrap(),
                    ),
                    "positioned" => Box::new(
                        crate::position_video::Positioned::open(
                            Cursor::new(source.clone()),
                            crate::position::Geometry {
                                source: [
                                    u32::try_from(case["width"].as_u64().unwrap()).unwrap(),
                                    u32::try_from(case["height"].as_u64().unwrap()).unwrap(),
                                ],
                                scale: 0.75,
                                offset: [0.0, 0.0],
                            },
                            64,
                            0,
                        )
                        .unwrap(),
                    ),
                    _ => Box::new(
                        crate::cfr::Resampled::new(
                            crate::decode::Frames::open(Cursor::new(source.clone())).unwrap(),
                            10,
                            move |frame| crate::transcode::rotate(frame, rotation),
                        )
                        .with_origin(origin)
                        .map(|f| f.map(|f| (*f).clone())),
                    ),
                };
            let mut hash = Sha256::new();
            let mut size = 0;
            let mut frame_hashes = Vec::new();
            for frame in frames {
                let frame = frame.unwrap();
                let mut frame_hash = Sha256::new();
                for plane in [frame.y, frame.u, frame.v] {
                    frame_hash.update(&plane);
                    size += plane.len();
                    hash.update(plane);
                }
                frame_hashes.push(format!("{:x}", frame_hash.finalize()));
            }
            assert_eq!(
                size as u64,
                case["prepared"][kind]["bytes"].as_u64().unwrap(),
                "{} {kind}",
                case["file"]
            );
            if let Some(expected) = case["prepared"][kind]["frame_sha256"].as_array() {
                for (index, (actual, expected)) in frame_hashes.iter().zip(expected).enumerate() {
                    assert_eq!(
                        actual,
                        expected.as_str().unwrap(),
                        "{} {kind} frame {index}: source {:?} vs {:?}",
                        case["file"],
                        case["composed_sha256"]
                            .as_array()
                            .and_then(|v| v.iter().position(|v| v == actual)),
                        case["composed_sha256"]
                            .as_array()
                            .and_then(|v| v.iter().position(|v| v == expected))
                    );
                }
            }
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
fn mpeg4_matroska_previews_and_cached_native_uploads_work_without_external_codecs() {
    let directory = tempfile::tempdir().unwrap();
    let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
    let records = cases();
    for name in [
        "xvid-qpel-b0-q0.mkv",
        "libxvid-b2-q0.mkv",
        "qpel-crop-b2-q1.mkv",
        "vfr.mkv",
        "fractional.mkv",
        "leading-gap.mkv",
        "audio-first.mkv",
        "single.mkv",
    ] {
        let case = records.iter().find(|case| case["file"] == name).unwrap();
        let path = root().join(name);
        let source = std::fs::read(&path).unwrap();
        let dimensions = [
            u32::try_from(case["width"].as_u64().unwrap()).unwrap(),
            u32::try_from(case["height"].as_u64().unwrap()).unwrap(),
        ];
        let preview = crate::position::ImageSource::read_video_loop(Cursor::new(&source)).unwrap();
        assert_eq!(preview.source, dimensions);
        assert_eq!(
            preview.frames.len() as u64,
            case["prepared"]["preview"]["bytes"].as_u64().unwrap()
                / (u64::from(dimensions[0]) * u64::from(dimensions[1]) * 3 / 2)
        );
        assert_eq!(
            crate::position::ImageSource::read_video(Cursor::new(&source))
                .unwrap()
                .dimensions(),
            dimensions
        );
        let mut lease = crate::prepare::video(&cache, &path, 64, 48, 90).unwrap();
        let artifact = lease.path().to_owned();
        let frames = crate::decode::Frames::open(lease.file()).unwrap();
        assert_eq!((frames.movie().width, frames.movie().height), (48, 64));
        assert!(!frames.full_range());
        let count = frames.inspect(|frame| assert!(frame.is_ok())).count();
        assert_eq!(
            count as u64,
            case["prepared"]["scaled"]["bytes"].as_u64().unwrap() / (48 * 64 * 3 / 2)
        );
        drop(lease);
        assert_eq!(
            crate::prepare::video(&cache, &path, 64, 48, 90)
                .unwrap()
                .path(),
            artifact
        );
        let geometry = crate::position::Geometry {
            source: dimensions,
            scale: 0.75,
            offset: [0.0, 0.0],
        };
        let mut lease =
            crate::prepare::positioned_video(&cache, &path, &geometry, 64, 0, None).unwrap();
        let frames = crate::decode::Frames::open(lease.file()).unwrap();
        assert!(!frames.full_range());
        let count = frames.inspect(|frame| assert!(frame.is_ok())).count();
        assert_eq!(
            count as u64,
            case["prepared"]["positioned"]["bytes"].as_u64().unwrap() / (64 * 64 * 3 / 2)
        );
    }
}
