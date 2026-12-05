use super::*;
use std::io::{Cursor, SeekFrom};
fn element(id: u32, data: &[u8]) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    let mut out = bytes
        .iter()
        .skip_while(|v| **v == 0)
        .copied()
        .collect::<Vec<_>>();
    let size = u64::try_from(data.len()).unwrap();
    let width = (1..=8).find(|w| size < (1u64 << (7 * w)) - 1).unwrap();
    let encoded = (size | (1u64 << (7 * width))).to_be_bytes();
    out.extend_from_slice(&encoded[8 - width..]);
    out.extend_from_slice(data);
    out
}
fn unsigned(id: u32, value: u64) -> Vec<u8> {
    let data = value.to_be_bytes();
    let first = data.iter().position(|v| *v != 0).unwrap_or(7);
    element(id, &data[first..])
}
fn fixture(extra_track: &[u8], group: bool, unknown: bool, late_tracks: bool) -> Vec<u8> {
    let original = include_bytes!("../../fixtures/avc-5fps.mp4");
    let movie = crate::mp4_source::inspect(&mut Cursor::new(original)).unwrap();
    let sps = &movie.sequence_parameters[0];
    let mut private = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    private.extend_from_slice(&u16::try_from(sps.len()).unwrap().to_be_bytes());
    private.extend_from_slice(sps);
    private.push(1);
    let pps = &movie.picture_parameters[0];
    private.extend_from_slice(&u16::try_from(pps.len()).unwrap().to_be_bytes());
    private.extend_from_slice(pps);
    let track = [
        unsigned(0xd7, 1),
        unsigned(0x83, 1),
        element(0x86, b"V_MPEG4/ISO/AVC"),
        element(0x63a2, &private),
        unsigned(0x0023_e383, 200_000_000),
        element(0xe0, &[unsigned(0xb0, 48), unsigned(0xba, 32)].concat()),
        extra_track.to_vec(),
    ]
    .concat();
    let tracks = element(0x1654_ae6b, &element(0xae, &track));
    let sample = &movie.samples[0];
    let offset = usize::try_from(sample.offset).unwrap();
    let block = [
        vec![0x81, 0, 0, 0x80],
        original[offset..offset + usize::try_from(sample.size).unwrap()].to_vec(),
    ]
    .concat();
    let block = if group {
        element(0xa0, &[element(0xa1, &block), unsigned(0x9b, 200)].concat())
    } else {
        element(0xa3, &block)
    };
    let cluster_data = [unsigned(0xe7, 0), block].concat();
    let cluster = if unknown {
        [vec![0x1f, 0x43, 0xb6, 0x75, 0xff], cluster_data].concat()
    } else {
        element(CLUSTER, &cluster_data)
    };
    let info = element(0x1549_a966, &unsigned(0x002a_d7b1, 1_000_000));
    let body = if late_tracks {
        [info, cluster, tracks].concat()
    } else {
        [info, tracks, cluster].concat()
    };
    let segment = if unknown {
        [vec![0x18, 0x53, 0x80, 0x67, 0xff], body].concat()
    } else {
        element(0x1853_8067, &body)
    };
    [
        element(
            0x1a45_dfa3,
            &[
                element(0x4282, b"matroska"),
                unsigned(0x42f7, 1),
                unsigned(0x4285, 4),
            ]
            .concat(),
        ),
        segment,
    ]
    .concat()
}
#[test]
fn block_groups_unknown_masters_and_late_track_metadata_keep_the_same_access_unit() {
    for group in [false, true] {
        for unknown in [false, true] {
            for late in [false, true] {
                let bytes = fixture(&[], group, unknown, late);
                let movie = inspect(&mut Cursor::new(&bytes)).unwrap();
                assert_eq!(movie.samples.len(), 1);
                assert_eq!(movie.samples[0].duration, 200);
                assert_eq!(movie.samples[0].pts, 0);
                let frame = crate::decode::Frames::open(Cursor::new(bytes))
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap();
                assert_eq!((frame.pixels.width, frame.pixels.height), (48, 32));
            }
        }
    }
}
#[test]
fn malformed_sizes_truncation_codec_transforms_and_future_semantics_fail_closed() {
    let bytes = fixture(&[], false, false, false);
    for end in 0..bytes.len() {
        assert!(
            inspect(&mut Cursor::new(&bytes[..end])).is_err(),
            "accepted truncated prefix {end}"
        );
    }
    for extra in [
        element(0x6d80, &[]),
        unsigned(0x56aa, 1),
        element(0x0023_314f, &f64::NAN.to_be_bytes()),
    ] {
        assert!(inspect(&mut Cursor::new(fixture(&extra, false, false, false))).is_err());
    }
    let oversized = [vec![0x1a, 0x45, 0xdf, 0xa3, 0x01], vec![0xff; 7]].concat();
    assert!(inspect(&mut Cursor::new(oversized)).is_err());
    for position in (0..bytes.len()).step_by(7) {
        let mut corrupt = bytes.clone();
        corrupt[position] ^= 0xff;
        assert!(
            std::panic::catch_unwind(|| inspect(&mut Cursor::new(corrupt))).is_ok(),
            "panic at mutated byte {position}"
        );
    }
}
#[test]
fn file_limit_is_checked_before_any_payload_reads_or_allocations() {
    struct Oversized;
    impl Read for Oversized {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("oversized input was read")
        }
    }
    impl Seek for Oversized {
        fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
            Ok(512 * 1024 * 1024 + 1)
        }
    }
    assert!(inspect(&mut Oversized).is_err());
}
