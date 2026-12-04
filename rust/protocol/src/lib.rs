//! Byte-level implementation of Lumi's rev C serial and overlay payload formats.

use std::fmt;

pub const COMMAND_BYTES: usize = 250;
pub const COMMAND_PAYLOAD_BYTES: usize = 240;
pub const BULK_DATA_BYTES: usize = 249;
pub const MAX_MASK_PIXELS: usize = 0x0100_0000;
pub const EMPTY_MASK_RECORD: [u8; 5] = [0, 0, 0, 0, 1];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    InvalidDimensions,
    InvalidColorBuffer,
    InvalidRunCap,
    AddressOverflow,
}
impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions => {
                f.write_str("Mask dimensions must fit the 24-bit pixel address space.")
            }
            Self::InvalidColorBuffer => {
                f.write_str("Overlay colors must contain one RGBA pixel per panel coordinate.")
            }
            Self::InvalidRunCap => f.write_str("Mask run cap must be between 1 and 65535."),
            Self::AddressOverflow => {
                f.write_str("Mask run address exceeds the 24-bit pixel range.")
            }
        }
    }
}
impl std::error::Error for ProtocolError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedOverlay {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub mask: Vec<u8>,
}

/// Build the fixed 250-byte `[cmd, EF69, argument, sub, reserved, payload]` packet.
#[must_use]
pub fn command_packet(
    command: u8,
    argument: u32,
    payload: &[u8],
    subcommand: u8,
) -> [u8; COMMAND_BYTES] {
    let mut packet = [0_u8; COMMAND_BYTES];
    packet[0] = command;
    packet[1..3].copy_from_slice(&[0xEF, 0x69]);
    packet[3..7].copy_from_slice(&argument.to_be_bytes());
    packet[7] = subcommand;
    let count = payload.len().min(COMMAND_PAYLOAD_BYTES);
    packet[10..10 + count].copy_from_slice(&payload[..count]);
    packet
}

/// Convert row-major straight RGBA pixels into the device's row-major BGRA buffer.
///
/// # Errors
/// Returns an error when panel dimensions exceed the mask address range or pixel bytes do not match.
pub fn encode_overlay(
    rgba: &[u8],
    width: u32,
    height: u32,
    cap: u16,
) -> Result<EncodedOverlay, ProtocolError> {
    let width_usize = usize::try_from(width).map_err(|_| ProtocolError::InvalidDimensions)?;
    let height_usize = usize::try_from(height).map_err(|_| ProtocolError::InvalidDimensions)?;
    let pixels = width_usize
        .checked_mul(height_usize)
        .ok_or(ProtocolError::InvalidDimensions)?;
    if pixels > MAX_MASK_PIXELS {
        return Err(ProtocolError::InvalidDimensions);
    }
    if rgba.len()
        != pixels
            .checked_mul(4)
            .ok_or(ProtocolError::InvalidColorBuffer)?
    {
        return Err(ProtocolError::InvalidColorBuffer);
    }
    let mut bgra = Vec::with_capacity(rgba.len());
    for pixel in rgba.as_chunks::<4>().0 {
        bgra.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
    }
    let mask = encode_mask(&bgra, width, height, cap)?;
    Ok(EncodedOverlay {
        width,
        height,
        bgra,
        mask: if mask.is_empty() {
            EMPTY_MASK_RECORD.to_vec()
        } else {
            mask
        },
    })
}

/// Encode alpha values above 15 as crossing-row visibility runs.
/// A capped run skips the immediately following pixel, matching the shipped reference loop.
///
/// # Errors
/// Returns an error for invalid dimensions, color length, or run cap.
pub fn encode_mask(
    bgra: &[u8],
    width: u32,
    height: u32,
    cap: u16,
) -> Result<Vec<u8>, ProtocolError> {
    let width_usize = usize::try_from(width).map_err(|_| ProtocolError::InvalidDimensions)?;
    let height_usize = usize::try_from(height).map_err(|_| ProtocolError::InvalidDimensions)?;
    let pixels = width_usize
        .checked_mul(height_usize)
        .ok_or(ProtocolError::InvalidDimensions)?;
    if pixels > MAX_MASK_PIXELS || (pixels > 0 && pixels - 1 > 0xFF_FFFF) {
        return Err(ProtocolError::InvalidDimensions);
    }
    if bgra.len()
        != pixels
            .checked_mul(4)
            .ok_or(ProtocolError::InvalidColorBuffer)?
    {
        return Err(ProtocolError::InvalidColorBuffer);
    }
    if cap == 0 {
        return Err(ProtocolError::InvalidRunCap);
    }
    let mut output = Vec::new();
    let mut pixel = 0_usize;
    while pixel < pixels {
        if bgra[pixel * 4 + 3] <= 15 {
            pixel += 1;
            continue;
        }
        let start = pixel;
        let limit = usize::from(cap);
        while pixel < pixels && bgra[pixel * 4 + 3] > 15 && pixel - start < limit {
            pixel += 1;
        }
        let length = pixel - start;
        if start > 0xFF_FFFF {
            return Err(ProtocolError::AddressOverflow);
        }
        let address = u32::try_from(start).map_err(|_| ProtocolError::AddressOverflow)?;
        output.extend_from_slice(&address.to_be_bytes()[1..]);
        output.extend_from_slice(
            &u16::try_from(length)
                .map_err(|_| ProtocolError::InvalidRunCap)?
                .to_be_bytes(),
        );
        if pixel < pixels && bgra[pixel * 4 + 3] > 15 {
            pixel += 1;
        }
    }
    Ok(output)
}

/// Emit a 250-byte zero-padded payload packet for every 249 data bytes.
pub fn bulk_packets(data: &[u8]) -> impl Iterator<Item = [u8; COMMAND_BYTES]> + '_ {
    data.chunks(BULK_DATA_BYTES).map(|chunk| {
        let mut packet = [0_u8; COMMAND_BYTES];
        packet[..chunk.len()].copy_from_slice(chunk);
        packet
    })
}

/// RGB565 conversion used by screens that do not accept a raw RGB(A) stream.
#[must_use]
pub fn rgb565(rgb: &[[u8; 3]], big_endian: bool) -> Vec<u8> {
    let mut result = Vec::with_capacity(rgb.len() * 2);
    for [red, green, blue] in rgb {
        let word =
            (u16::from(red >> 3) << 11) | (u16::from(green >> 2) << 5) | u16::from(blue >> 3);
        let bytes = if big_endian {
            word.to_be_bytes()
        } else {
            word.to_le_bytes()
        };
        result.extend_from_slice(&bytes);
    }
    result
}

/// Convert the 0–100 brightness setting to the panel's 8-bit level by floor scaling.
#[must_use]
pub fn brightness_byte(percent: u8) -> Option<u8> {
    if percent > 100 {
        None
    } else {
        u8::try_from(u16::from(percent) * 255 / 100).ok()
    }
}

/// Turn the wire command headers into the 250-byte padded options packet.
#[must_use]
pub fn orientation_options_packet() -> [u8; COMMAND_BYTES] {
    let header = [0x7D, 0xEF, 0x69, 0, 0, 0, 5, 0, 0, 0, 0x2D];
    let mut packet = [0_u8; COMMAND_BYTES];
    packet[..header.len()].copy_from_slice(&header);
    packet[header.len()..header.len() + 4].copy_from_slice(&[0, 0, 0, 0]);
    packet
}

/// HELLO handshake packet, including its protocol-specific C5D3 trailer.
#[must_use]
pub fn hello_packet() -> [u8; COMMAND_BYTES] {
    let mut packet = [0_u8; COMMAND_BYTES];
    packet[..12].copy_from_slice(&[0x01, 0xEF, 0x69, 0, 0, 0, 1, 0, 0, 0, 0xC5, 0xD3]);
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_media_command_packet_layout() {
        let packet = command_packet(0xCA, 0x0102_0304, &[0xAA, 0xBB], 7);
        assert_eq!(
            &packet[..12],
            &[0xCA, 0xEF, 0x69, 1, 2, 3, 4, 7, 0, 0, 0xAA, 0xBB]
        );
        assert!(packet[12..].iter().all(|value| *value == 0));
    }

    #[test]
    fn hello_packet_matches_the_12_byte_handshake_header() {
        let packet = hello_packet();
        assert_eq!(
            &packet[..12],
            &[0x01, 0xEF, 0x69, 0, 0, 0, 1, 0, 0, 0, 0xC5, 0xD3]
        );
        assert!(packet[12..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn serializes_mask_runs_across_rows_and_honors_alpha_threshold() {
        let mut rgba = vec![0_u8; 4 * 6];
        for index in [1, 2, 3, 5] {
            rgba[index * 4 + 3] = if index == 3 { 15 } else { 16 };
        }
        let frame = encode_overlay(&rgba, 3, 2, 65_000).unwrap();
        assert_eq!(frame.mask, [0, 0, 1, 0, 2, 0, 0, 5, 0, 1]);
    }

    #[test]
    fn capped_runs_skip_one_visible_pixel_before_resuming() {
        let mut bgra = vec![0_u8; 12 * 4];
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        assert_eq!(
            encode_mask(&bgra, 12, 1, 5).unwrap(),
            [0, 0, 0, 0, 5, 0, 0, 6, 0, 5]
        );
    }

    #[test]
    fn pads_bulk_data_to_fixed_width_and_converts_rgb565_endian() {
        let packets: Vec<_> = bulk_packets(&vec![7; 250]).collect();
        assert_eq!(packets.len(), 2);
        assert!(packets[0][..249].iter().all(|byte| *byte == 7));
        assert_eq!(packets[0][249], 0);
        assert_eq!(packets[1][0], 7);
        assert_eq!(
            rgb565(&[[255, 0, 0], [0, 255, 0], [0, 0, 255]], true),
            [0xF8, 0, 7, 0xE0, 0, 0x1F]
        );
        assert_eq!(brightness_byte(50), Some(127));
        assert_eq!(brightness_byte(101), None);
    }

    #[test]
    fn empty_visibility_uses_the_known_nonempty_firmware_mask() {
        let frame = encode_overlay(&[0, 0, 0, 0], 1, 1, 65_000).unwrap();
        assert_eq!(frame.mask, EMPTY_MASK_RECORD);
    }
}
