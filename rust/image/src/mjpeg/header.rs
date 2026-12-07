//! Check referenced quantization slots before the coefficient API remaps them.
use super::invalid;
use std::io;
pub(super) fn quantization_slots(bytes: &[u8]) -> io::Result<[bool; 4]> {
    let mut at = 2;
    let mut slots = [false; 4];
    for _ in 0..4096 {
        if bytes.get(at) != Some(&0xff) {
            return Err(invalid("Invalid MJPEG header marker."));
        }
        while bytes.get(at) == Some(&0xff) {
            at += 1;
        }
        let marker = *bytes
            .get(at)
            .ok_or_else(|| invalid("Truncated MJPEG header."))?;
        at += 1;
        if marker == 0xda {
            return Ok(slots);
        }
        if matches!(marker, 0 | 0x01 | 0xd0..=0xd9) {
            return Err(invalid("Unexpected MJPEG header marker."));
        }
        let length = bytes
            .get(at..at + 2)
            .ok_or_else(|| invalid("Truncated MJPEG segment."))?;
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        let end = at
            .checked_add(length)
            .filter(|end| length >= 2 && *end <= bytes.len())
            .ok_or_else(|| invalid("Invalid MJPEG segment length."))?;
        if marker == 0xdb {
            let mut table = at + 2;
            while table < end {
                let info = bytes[table];
                let precision = info >> 4;
                let slot = usize::from(info & 15);
                if precision > 1 || slot >= 4 {
                    return Err(invalid("Invalid MJPEG quantization table."));
                }
                table += 1 + 64 * (usize::from(precision) + 1);
                if table > end {
                    return Err(invalid("Truncated MJPEG quantization table."));
                }
                slots[slot] = true;
            }
        }
        at = end;
    }
    Err(invalid("MJPEG header marker count exceeds its bound."))
}
