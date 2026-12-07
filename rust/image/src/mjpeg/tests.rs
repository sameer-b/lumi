use super::*;
use sha2::{Digest, Sha256};
#[test]
fn component_planes_match_twelve_independent_ffmpeg_streams() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../fixtures/mjpeg/reference.json")).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/mjpeg");
    assert_eq!(cases.len(), 12);
    for case in cases {
        let source = std::fs::read(root.join(case["file"].as_str().unwrap())).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&source)),
            case["source_sha256"]
        );
        let mut hash = Sha256::new();
        let mut size = 0;
        for packet in case["packets"].as_array().unwrap() {
            let start = usize::try_from(packet["offset"].as_u64().unwrap()).unwrap();
            let length = usize::try_from(packet["size"].as_u64().unwrap()).unwrap();
            let frame = decode(&source[start..start + length]).unwrap();
            for plane in frame.planes {
                size += plane.as_raw().len();
                hash.update(plane.as_raw());
            }
        }
        assert_eq!(size as u64, case["bytes"].as_u64().unwrap());
        assert_eq!(
            format!("{:x}", hash.finalize()),
            case["sha256"],
            "{}",
            case["file"]
        );
    }
}
#[test]
fn malformed_packets_and_unqualified_formats_fail_boundedly() {
    for bytes in [&[][..], &[0xff, 0xd8][..], b"not a jpeg"] {
        assert!(decode(bytes).is_err());
    }
    let bytes = include_bytes!("../../fixtures/jpeg/37x29-p0-RGB-q92-s2-p1.jpg");
    assert!(decode(bytes).is_err());
    let bytes = include_bytes!("../../fixtures/jpeg/37x29-p0-CMYK-q92-s0-p0.jpg");
    assert!(decode(bytes).is_err());
    let mut bytes = include_bytes!("../../fixtures/jpeg/37x29-p0-RGB-q92-s2-p0.jpg").to_vec();
    let at = bytes
        .windows(2)
        .position(|pair| pair == [0xff, 0xc0])
        .unwrap();
    bytes[at + 5..at + 9].fill(0xff);
    assert!(decode(&bytes).is_err());
}

#[test]
fn missing_referenced_quantization_slot_cannot_fall_back_to_another_table() {
    let original = include_bytes!("../../fixtures/jpeg/37x29-p0-RGB-q92-s2-p0.jpg");
    let mut bytes = original.to_vec();
    let table = bytes
        .windows(2)
        .position(|pair| pair == [0xff, 0xdb])
        .unwrap();
    // The fixture defines each quantization table in a separate segment.
    let length = usize::from(u16::from_be_bytes([bytes[table + 2], bytes[table + 3]])) + 2;
    bytes.drain(table..table + length);
    assert!(
        decode(&bytes)
            .err()
            .unwrap()
            .to_string()
            .contains("quantization")
    );
}
