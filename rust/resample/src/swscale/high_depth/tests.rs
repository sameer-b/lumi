use super::*;
use sha2::{Digest, Sha256};
fn source_planes(width: u32, height: u32, pattern: u64) -> (Vec<Source>, Vec<u8>) {
    let mut bytes = Vec::new();
    let planes = (0..3_u32)
        .map(|plane| {
            let divisor = if plane == 0 { 1 } else { 2 };
            Source::from_fn(width / divisor, height / divisor, |x, y| {
                let value = match pattern {
                    0 => (x * 97 + y * 137 + plane * 211 + (x * y % 17) * 31) % 1024,
                    1 => {
                        if (x + y + plane) % 2 == 1 {
                            1023
                        } else {
                            0
                        }
                    }
                    _ => [1, 513, 1022][plane as usize],
                } as u16;
                bytes.extend_from_slice(&value.to_le_bytes());
                Luma([value])
            })
        })
        .collect();
    (planes, bytes)
}
fn check(source: &Source, size: [u32; 2], plane: VideoPlane, v_plane: bool, expected: &[u8]) {
    let [width, height] = size;
    let full = region_10(source, size, [0, 0, width, height], plane, v_plane).unwrap();
    assert_eq!(full.as_raw(), expected, "{size:?} {plane:?} V={v_plane}");
    for visible in [
        [0, 0, width.min(3), height.min(5)],
        [
            width - width.min(5),
            height - height.min(3),
            width.min(5),
            height.min(3),
        ],
        [
            width / 3,
            height / 4,
            (width - width / 3).min(7),
            (height - height / 4).min(11),
        ],
        [width - 1, height - 1, 1, 1],
        [0, 0, 0, height],
    ] {
        let [left, top, columns, rows] = visible;
        let actual = region_10(source, size, visible, plane, v_plane).unwrap();
        let cropped: Vec<u8> = (top..top + rows)
            .flat_map(|row| {
                let start = (row * width + left) as usize;
                expected[start..start + columns as usize].iter().copied()
            })
            .collect();
        assert_eq!(
            actual.as_raw(),
            &cropped,
            "{size:?} {visible:?} {plane:?} V={v_plane}"
        );
    }
}
#[test]
fn ten_bit_scaling_and_clipped_dither_match_252_independent_i420_captures() {
    let sources: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../../fixtures/swscale-main10.json")).unwrap();
    let mut comparisons = 0;
    for source in sources {
        let width = source["size"][0].as_u64().unwrap() as u32;
        let height = source["size"][1].as_u64().unwrap() as u32;
        let (planes, bytes) = source_planes(width, height, source["pattern"].as_u64().unwrap());
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            source["source_sha256"]
        );
        let chroma = if source["chroma_left"].as_bool().unwrap() {
            VideoPlane::ChromaLeft
        } else {
            VideoPlane::ChromaCenter
        };
        for case in source["cases"].as_array().unwrap() {
            let size = [
                case["size"][0].as_u64().unwrap() as u32,
                case["size"][1].as_u64().unwrap() as u32,
            ];
            let expected: Vec<u8> = case["pixels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap() as u8)
                .collect();
            let mut at = 0;
            for (index, plane) in planes.iter().enumerate() {
                let divisor = if index == 0 { 1 } else { 2 };
                let phase = if index == 0 { VideoPlane::Luma } else { chroma };
                let target = size.map(|v| v / divisor);
                let length = (target[0] * target[1]) as usize;
                check(plane, target, phase, index == 2, &expected[at..at + length]);
                at += length;
            }
            assert_eq!(at, expected.len());
            comparisons += 1;
        }
    }
    assert_eq!(comparisons, 252);
}
#[test]
fn malformed_ten_bit_values_and_regions_are_rejected() {
    let mut source = Source::from_pixel(4, 4, Luma([512]));
    for (size, visible) in [
        ([0, 4], [0, 0, 1, 1]),
        ([4, 4], [u32::MAX, 0, 2, 1]),
        ([4, 4], [0, 0, 5, 1]),
        ([4096, 4096], [0, 0, 1921, 1]),
    ] {
        assert!(region_10(&source, size, visible, VideoPlane::Luma, false).is_err());
    }
    assert!(region_10(&source, [4, 4], [0, 0, 4, 4], VideoPlane::Luma, true).is_err());
    source.put_pixel(3, 3, Luma([1024]));
    assert!(region_10(&source, [4, 4], [0, 0, 1, 1], VideoPlane::Luma, false).is_err());
}
