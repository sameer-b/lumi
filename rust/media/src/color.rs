//! Bounded baseline AVC VUI inspection and native-encoder full-range metadata.
use rusty_h264_common::nal::{emulation_prevent_into, emulation_unprevent};
use std::io;
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Bits<'_> {
    fn get(&mut self, n: usize) -> Option<u32> {
        if n > 32 {
            return None;
        }
        let mut value = 0;
        for _ in 0..n {
            value =
                (value << 1) | u32::from((self.bytes.get(self.at / 8)? >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        Some(value)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.get(1)? == 0 {
            zeros += 1;
            if zeros > 30 {
                return None;
            }
        }
        Some(((1_u32 << zeros) - 1) + self.get(zeros)?)
    }
}
fn vui_offset(bytes: &[u8]) -> Option<usize> {
    let mut bits = Bits { bytes, at: 0 };
    if !matches!(bits.get(8)?, 66 | 77 | 88) {
        return None;
    }
    bits.get(16)?;
    bits.ue()?;
    bits.ue()?;
    match bits.ue()? {
        0 => {
            bits.ue()?;
        }
        1 => {
            bits.get(1)?;
            bits.ue()?;
            bits.ue()?;
            let n = bits.ue()?;
            if n > 256 {
                return None;
            }
            for _ in 0..n {
                bits.ue()?;
            }
        }
        2 => (),
        _ => return None,
    }
    bits.ue()?;
    bits.get(1)?;
    bits.ue()?;
    bits.ue()?;
    if bits.get(1)? == 0 {
        bits.get(1)?;
    }
    bits.get(1)?;
    if bits.get(1)? != 0 {
        for _ in 0..4 {
            bits.ue()?;
        }
    }
    Some(bits.at)
}
#[derive(Clone, Copy, Default)]
pub(crate) struct Signal {
    pub present: bool,
    pub full_range: bool,
    pub centered: bool,
}
pub(crate) fn signal(sequence: &[u8]) -> Option<Signal> {
    if sequence.len() > 65536 || sequence.first().is_none_or(|byte| byte & 31 != 7) {
        return None;
    }
    let rbsp = emulation_unprevent(&sequence[1..]);
    let mut bits = Bits {
        bytes: &rbsp,
        at: vui_offset(&rbsp)?,
    };
    if bits.get(1)? == 0 {
        return Some(Signal::default());
    }
    if bits.get(1)? != 0 && bits.get(8)? == 255 {
        bits.get(16)?;
        bits.get(16)?;
    }
    if bits.get(1)? != 0 {
        bits.get(1)?;
    }
    let mut output = Signal {
        present: true,
        ..Signal::default()
    };
    if bits.get(1)? != 0 {
        bits.get(3)?;
        output.full_range = bits.get(1)? != 0;
        if bits.get(1)? != 0 {
            bits.get(24)?;
        }
    }
    if bits.get(1)? != 0 {
        output.centered = bits.ue()? == 1;
        bits.ue()?;
    }
    Some(output)
}
pub(crate) fn native_signal(sequence: &[u8], signal: Signal) -> io::Result<Vec<u8>> {
    let invalid = || io::Error::other("Native encoder SPS has an unexpected VUI layout.");
    if sequence.first().is_none_or(|byte| byte & 31 != 7) {
        return Err(invalid());
    }
    let rbsp = emulation_unprevent(&sequence[1..]);
    let offset = vui_offset(&rbsp).ok_or_else(invalid)?;
    let mut reader = Bits {
        bytes: &rbsp,
        at: offset,
    };
    if reader.get(1) != Some(0) || reader.get(1) != Some(1) {
        return Err(invalid());
    }
    let mut bits: Vec<bool> = (0..offset)
        .map(|i| (rbsp[i / 8] >> (7 - i % 8)) & 1 != 0)
        .collect();
    // VUI with absent aspect/overscan. Full-range JPEG output carries
    // unknown primaries/transfer and BT.470BG matrix; positioned output keeps
    // color description unspecified, matching the reference black canvas.
    bits.extend([true, false, false, signal.full_range]);
    if signal.full_range {
        bits.extend([true, false, true, true, true]);
        for value in [2_u8, 2, 5] {
            bits.extend((0..8).rev().map(|n| (value >> n) & 1 != 0));
        }
    }
    bits.push(signal.centered || signal.present);
    if signal.centered {
        bits.extend([false, true, false, false, true, false]);
    } else if signal.present {
        bits.extend([true, true]);
    }
    // Timing, both HRD flags, picture structure and bitstream restriction.
    bits.extend([false; 5]);
    bits.push(true);
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let bytes: Vec<u8> = bits
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| {
            chunk
                .iter()
                .fold(0, |value, bit| (value << 1) | u8::from(*bit))
        })
        .collect();
    let mut nal = vec![sequence[0]];
    emulation_prevent_into(&bytes, &mut nal);
    Ok(nal)
}
