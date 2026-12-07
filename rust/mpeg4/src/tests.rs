use super::*;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
#[test]
fn complete_pixels_and_timing_match_independent_reference() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let records: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("reference.json")).unwrap()).unwrap();
    for record in records.as_array().unwrap() {
        let packet = fs::read(root.join(record["source"].as_str().unwrap())).unwrap();
        let mut decoder = Decoder::new();
        let mut frames = decoder.push(&packet).unwrap();
        frames.extend(decoder.finish().unwrap());
        assert_eq!(
            frames.len(),
            record["frames"].as_array().unwrap().len(),
            "{}",
            record["source"]
        );
        let mut complete = Sha256::new();
        for (frame, expected) in frames.iter().zip(record["frames"].as_array().unwrap()) {
            let mut hash = Sha256::new();
            for plane in &frame.planes {
                hash.update(plane);
                complete.update(plane);
            }
            assert_eq!(
                format!("{:x}", hash.finalize()),
                expected["sha256"].as_str().unwrap(),
                "{} @ {}",
                record["source"],
                frame.pts
            );
            assert_eq!(frame.pts, expected["pts"].as_i64().unwrap());
            assert_eq!(
                u64::from(frame.timescale),
                record["timescale"].as_u64().unwrap()
            );
        }
        assert_eq!(
            format!("{:x}", complete.finalize()),
            record["sha256"].as_str().unwrap()
        );
        assert!(decoder.finish().is_err());
        assert!(decoder.push(&packet).is_err());
    }
}
#[test]
fn packet_boundaries_keep_delayed_frames_and_references() {
    let bytes = include_bytes!("../fixtures/mpeg4-b2-mpeg.m4v");
    let offsets: Vec<_> = bytes
        .windows(3)
        .enumerate()
        .filter_map(|(i, w)| (w == [0, 0, 1]).then_some(i))
        .chain(std::iter::once(bytes.len()))
        .collect();
    let mut decoder = Decoder::new();
    let mut frames = Vec::new();
    for pair in offsets.windows(2) {
        frames.extend(decoder.push(&bytes[pair[0]..pair[1]]).unwrap());
    }
    frames.extend(decoder.finish().unwrap());
    assert_eq!(frames.len(), 24);
    assert!(frames.windows(2).all(|pair| pair[0].pts < pair[1].pts));
}
#[test]
fn malformed_input_latches_and_expired_streams_fail() {
    for packet in [
        &[][..],
        &[0, 0, 1][..],
        &[0, 0, 1, 0xb6][..],
        &[0, 0, 1, 0x20][..],
        &[0, 0, 0, 0][..],
    ] {
        let mut decoder = Decoder::new();
        assert!(decoder.push(packet).is_err());
        assert!(
            decoder
                .push(include_bytes!("../fixtures/mpeg4-b2-mpeg.m4v"))
                .is_err()
        );
        assert!(decoder.finish().is_err());
    }
    let mut decoder = Decoder::new();
    decoder.deadline = Instant::now();
    assert_eq!(
        decoder
            .push(include_bytes!("../fixtures/mpeg4-b2-mpeg.m4v"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::TimedOut
    );
}
#[test]
fn xvid_quarter_pixel_keeps_container_and_intrinsic_clocks_separate() {
    let mut decoder = Decoder::new();
    let mut frames = decoder
        .push_with_pts(
            include_bytes!("../fixtures/libxvid-b0-h263-qpel-crop.m4v"),
            Some(123),
        )
        .unwrap();
    frames.extend(decoder.finish().unwrap());
    assert_eq!(frames.len(), 24);
    assert!(
        frames.iter().all(
            |frame| frame.container_pts == Some(123) && [frame.width, frame.height] == [98, 82]
        )
    );
    assert_eq!(
        frames.iter().map(|frame| frame.pts).collect::<Vec<_>>(),
        (0..24).collect::<Vec<_>>()
    );
}

#[test]
fn geometry_and_unqualified_tools_are_rejected_before_reconstruction() {
    let mut decoder = Decoder::new();
    decoder
        .push(include_bytes!("../fixtures/mpeg4-b2-mpeg.m4v"))
        .unwrap();
    let vol = decoder.vol.unwrap();
    for (width, height, precision) in [
        (0, 48, 8),
        (4098, 48, 8),
        (64, 2162, 8),
        (65, 48, 8),
        (64, 49, 8),
        (64, 48, 10),
    ] {
        let mut changed = vol;
        changed.width = width;
        changed.height = height;
        changed.bits_per_pixel = precision;
        assert!(Decoder::validate_vol(&changed).is_err());
    }
    let mut changed = vol;
    changed.interlaced = true;
    assert!(Decoder::validate_vol(&changed).is_err());
}
