use sha2::{Digest, Sha256};
use std::{io::Cursor, path::PathBuf};
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/mpeg4-avi")
}
fn dimensions(case: &serde_json::Value) -> [u32; 2] {
    [
        u32::try_from(case["width"].as_u64().unwrap()).unwrap(),
        u32::try_from(case["height"].as_u64().unwrap()).unwrap(),
    ]
}
fn cases() -> Vec<serde_json::Value> {
    serde_json::from_str(include_str!("../fixtures/mpeg4-avi/reference.json")).unwrap()
}
#[test]
fn mpeg4_avi_pixels_and_best_effort_timing_match_independent_reference() {
    for case in cases() {
        let source = std::fs::read(root().join(case["file"].as_str().unwrap())).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&source)),
            case["source_sha256"]
        );
        let mut frames = crate::decode::Frames::open(Cursor::new(source)).unwrap();
        let (n, d) = case["time_base"].as_str().unwrap().split_once('/').unwrap();
        let (n, d): (i64, u32) = (n.parse().unwrap(), d.parse().unwrap());
        for (count, expected) in case["frames"].as_array().unwrap().iter().enumerate() {
            let frame = frames
                .next()
                .unwrap()
                .unwrap_or_else(|error| panic!("{} frame {count}: {error}", case["file"]));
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
fn mpeg4_avi_cfr_preview_and_scaled_rotated_planes_match_reference() {
    for case in cases() {
        let source = std::fs::read(root().join(case["file"].as_str().unwrap())).unwrap();
        for kind in ["cfr", "scaled", "preview", "positioned"] {
            let origin = Some((
                0,
                crate::decode::Frames::open(Cursor::new(source.clone()))
                    .unwrap()
                    .movie()
                    .timescale,
            ));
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
                            Ok,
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
            if kind == "preview" {
                assert_preview_selection(&case, &frame_hashes);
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
fn mislabeled_avi_fails_once_without_replaying_packets() {
    let mut bytes = include_bytes!("../fixtures/avi/vp8-basic.avi").to_vec();
    let format = bytes.windows(4).position(|w| w == b"strf").unwrap() + 8;
    bytes[format + 16..format + 20].copy_from_slice(b"XVID");
    let mut frames = crate::decode::Frames::open(Cursor::new(bytes)).unwrap();
    assert!(frames.next().unwrap().is_err());
    assert!(frames.next().is_none());
}

#[test]
fn mpeg4_avi_previews_and_cached_native_uploads_work_without_external_codecs() {
    let directory = tempfile::tempdir().unwrap();
    let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
    let records = cases();
    for name in [
        "xvid-qpel-b0-q0.avi",
        "libxvid-b2-q0.avi",
        "mpeg4-b2-q1-qpel-crop.avi",
        "global-header.avi",
        "fractional.avi",
        "single-delayed.avi",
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

fn assert_preview_selection(case: &serde_json::Value, frame_hashes: &[String]) {
    let expected: Vec<String> = case["prepared"]["preview"]["frame_sha256"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let indices = |hashes: &[String]| {
        hashes
            .iter()
            .map(|hash| {
                case["frames"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .position(|f| f["sha256"] == *hash)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        frame_hashes,
        expected,
        "{} preview source selection: {:?} vs {:?}",
        case["file"],
        indices(frame_hashes),
        indices(&expected)
    );
}
