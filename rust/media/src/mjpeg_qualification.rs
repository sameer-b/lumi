//! Independent native MJPEG container and preparation qualification.
use sha2::{Digest, Sha256};
#[test]
fn full_range_mjpeg_scaling_matches_48_independent_outputs() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../image/fixtures/mjpeg/reference.json")).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../image/fixtures/mjpeg");
    let mut count = 0;
    for case in cases {
        let source = std::fs::read(root.join(case["file"].as_str().unwrap())).unwrap();
        for (name, expected) in case["prepared"].as_object().unwrap() {
            let mut hash = Sha256::new();
            let mut length = 0;
            for packet in case["packets"].as_array().unwrap() {
                let start = usize::try_from(packet["offset"].as_u64().unwrap()).unwrap();
                let size = usize::try_from(packet["size"].as_u64().unwrap()).unwrap();
                let frame = lumi_image::mjpeg::decode(&source[start..start + size]).unwrap();
                let size = [
                    u32::try_from(expected["size"][0].as_u64().unwrap()).unwrap(),
                    u32::try_from(expected["size"][1].as_u64().unwrap()).unwrap(),
                ];
                for (p, plane) in frame.planes.iter().enumerate() {
                    let size = if p == 0 { size } else { size.map(|n| n / 2) };
                    let phase = if p == 0 {
                        lumi_resample::VideoPlane::Luma
                    } else {
                        lumi_resample::VideoPlane::ChromaCenter
                    };
                    let output = lumi_resample::video_plane_image(plane, size, phase).unwrap();
                    length += output.as_raw().len();
                    hash.update(output.as_raw());
                }
            }
            assert_eq!(
                length as u64,
                expected["bytes"].as_u64().unwrap(),
                "{} {name}",
                case["file"]
            );
            assert_eq!(
                format!("{:x}", hash.finalize()),
                expected["sha256"],
                "{} {name}",
                case["file"]
            );
            count += 1;
        }
    }
    assert_eq!(count, 48);
}
#[test]
fn mjpeg_avi_native_pipeline_matches_72_independent_outputs() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../image/fixtures/mjpeg/reference.json")).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../image/fixtures/mjpeg");
    let mut count = 0;
    for case in cases {
        let bytes = std::fs::read(root.join(case["file"].as_str().unwrap())).unwrap();
        for (name, reference) in case["pipeline"].as_object().unwrap() {
            let (w, h, rotation) = if name == "native" {
                (
                    u16::try_from(case["width"].as_u64().unwrap().div_ceil(2) * 2).unwrap(),
                    u16::try_from(case["height"].as_u64().unwrap().div_ceil(2) * 2).unwrap(),
                    0,
                )
            } else {
                (32, 48, if name == "rotated" { 90 } else { 0 })
            };
            let frames =
                crate::transcode::Prepared::open(std::io::Cursor::new(&bytes), w, h, rotation)
                    .unwrap();
            check_output(frames, reference, &format!("{} {name}", case["file"]));
            count += 1;
        }
        for reference in case["positions"].as_array().unwrap() {
            let geometry = crate::position::Geometry {
                source: [
                    u32::try_from(case["width"].as_u64().unwrap()).unwrap(),
                    u32::try_from(case["height"].as_u64().unwrap()).unwrap(),
                ],
                scale: reference["scale"].as_f64().unwrap(),
                offset: [
                    reference["offset"][0].as_f64().unwrap(),
                    reference["offset"][1].as_f64().unwrap(),
                ],
            };
            let frames = crate::position_video::Positioned::open(
                std::io::Cursor::new(&bytes),
                geometry,
                64,
                0,
            )
            .unwrap();
            check_output(frames, reference, &format!("{} {reference}", case["file"]));
            count += 1;
        }
    }
    assert_eq!(count, 72);
}
fn check_output(
    frames: impl Iterator<Item = std::io::Result<rusty_h264_common::YuvFrame>>,
    reference: &serde_json::Value,
    label: &str,
) {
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
        "{label}"
    );
    assert_eq!(
        format!("{:x}", hash.finalize()),
        reference["sha256"],
        "{label}"
    );
}
#[test]
fn mjpeg_preview_cache_and_native_avc_metadata_preserve_each_upload_path() {
    use std::io::Cursor;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../image/fixtures/mjpeg");
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../image/fixtures/mjpeg/reference.json")).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
    for name in [
        "64x48-yuvj420p.avi",
        "64x48-yuvj422p.avi",
        "64x48-yuvj444p.avi",
        "65x49-yuvj420p.avi",
        "65x49-yuvj422p.avi",
        "65x49-yuvj444p.avi",
    ] {
        let case = cases.iter().find(|case| case["file"] == name).unwrap();
        let dimensions = [
            u32::try_from(case["width"].as_u64().unwrap()).unwrap(),
            u32::try_from(case["height"].as_u64().unwrap()).unwrap(),
        ];
        let source = std::fs::read(root.join(name)).unwrap();
        let preview = crate::position::ImageSource::read_video_loop(Cursor::new(&source)).unwrap();
        assert_eq!(preview.source, dimensions);
        assert!(!preview.frames.is_empty());
        assert_eq!(
            crate::position::ImageSource::read_video(Cursor::new(&source))
                .unwrap()
                .dimensions(),
            dimensions
        );
        let mut lease = crate::prepare::video(&cache, &root.join(name), 32, 48, 90).unwrap();
        let frames = crate::decode::Frames::open(lease.file()).unwrap();
        assert_eq!((frames.movie().width, frames.movie().height), (48, 32));
        assert!(frames.full_range());
        assert_eq!(
            frames.chroma_plane(),
            lumi_resample::VideoPlane::ChromaCenter
        );
        let mut count = 0;
        for frame in frames {
            frame.unwrap();
            count += 1;
        }
        assert_eq!(
            count,
            case["pipeline"]["rotated"]["bytes"].as_u64().unwrap() / (48 * 32 * 3 / 2)
        );
        let preview = crate::position::ImageSource::read_video_loop(
            std::fs::File::open(lease.path()).unwrap(),
        )
        .unwrap();
        assert_eq!(preview.source, [48, 32]);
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
        assert_eq!(frames.centered_signal(), !name.contains("444"));
        let mut count = 0;
        for frame in frames {
            frame.unwrap();
            count += 1;
        }
        assert_eq!(
            count,
            case["positions"][1]["bytes"].as_u64().unwrap() / (64 * 64 * 3 / 2)
        );
        let mut legacy = crate::decode::Frames::open(Cursor::new(&source)).unwrap();
        assert_eq!(
            legacy.next().unwrap().err().unwrap().kind(),
            std::io::ErrorKind::Unsupported
        );
        assert!(legacy.next().is_none());
        let mut broken = source.clone();
        let first = usize::try_from(case["packets"][0]["offset"].as_u64().unwrap()).unwrap();
        broken[first] = 0;
        let mut frames = crate::decode::PrecisionFrames::open(Cursor::new(broken)).unwrap();
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
    }
}
#[test]
fn full_range_native_avc_reimports_match_nine_independent_captures() {
    use std::io::Cursor;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/full-range-avc");
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../fixtures/full-range-avc/reference.json")).unwrap();
    assert_eq!(cases.len(), 3);
    for case in cases {
        let source = std::fs::read(root.join(case["file"].as_str().unwrap())).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&source)),
            case["source_sha256"]
        );
        let frames = crate::decode::Frames::open(Cursor::new(&source)).unwrap();
        assert_eq!(frames.full_range(), case["color_range"] == "pc");
        assert_eq!(
            frames.chroma_plane() == lumi_resample::VideoPlane::ChromaCenter,
            case["chroma_location"] == "center"
        );
        check_output(
            frames.map(|frame| frame.map(|frame| frame.pixels)),
            &case["prepared"]["decoded"],
            "full-range native AVC decode",
        );
        let frames = crate::transcode::Prepared::open(Cursor::new(&source), 32, 48, 0).unwrap();
        check_output(
            frames,
            &case["prepared"]["scaled"],
            "full-range native AVC resize",
        );
        let geometry = crate::position::Geometry {
            source: [48, 32],
            scale: 0.75,
            offset: [0.0, 0.0],
        };
        let frames =
            crate::position_video::Positioned::open(Cursor::new(&source), geometry, 64, 0).unwrap();
        check_output(
            frames,
            &case["prepared"]["positioned"],
            "full-range native AVC positioned",
        );
    }
}
