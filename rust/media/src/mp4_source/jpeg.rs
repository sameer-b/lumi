//! Bounded MPEG-4 Systems descriptor classification for self-contained JPEG.
use super::{field, invalid};
use std::io;
fn descriptor(bytes: &[u8]) -> io::Result<(u8, &[u8], &[u8])> {
    let tag = *bytes
        .first()
        .ok_or_else(|| invalid("Missing MPEG-4 descriptor tag."))?;
    let (mut length, mut at) = (0_usize, 1);
    for _ in 0..4 {
        let value = *bytes
            .get(at)
            .ok_or_else(|| invalid("Truncated MPEG-4 descriptor length."))?;
        at += 1;
        length = (length << 7) | usize::from(value & 127);
        if value & 128 == 0 {
            let body = field(bytes, at, length)?;
            return Ok((tag, body, &bytes[at + length..]));
        }
    }
    Err(invalid("MPEG-4 descriptor length exceeds four bytes."))
}
pub(super) fn configuration(bytes: &[u8]) -> io::Result<()> {
    if field(bytes, 0, 4)? != [0, 0, 0, 0] {
        return Err(invalid("Unsupported JPEG esds version/flags."));
    }
    let (tag, es, rest) = descriptor(&bytes[4..])?;
    if tag != 3 || !rest.is_empty() {
        return Err(invalid("JPEG esds needs one ES descriptor."));
    }
    let flags = field(es, 2, 1)?[0];
    let mut at = 3;
    if flags & 0x80 != 0 {
        field(es, at, 2)?;
        at += 2;
    }
    if flags & 0x40 != 0 {
        let size = usize::from(field(es, at, 1)?[0]);
        field(es, at + 1, size)?;
        at += 1 + size;
    }
    if flags & 0x20 != 0 {
        field(es, at, 2)?;
        at += 2;
    }
    let mut children = &es[at..];
    let mut found = false;
    for _ in 0..64 {
        if children.is_empty() {
            return if found {
                Ok(())
            } else {
                Err(invalid("JPEG esds has no decoder configuration."))
            };
        }
        let (tag, body, rest) = descriptor(children)?;
        children = rest;
        if tag != 4 {
            continue;
        }
        if found {
            return Err(invalid("Duplicate MPEG-4 decoder configuration."));
        }
        // MP4 ObjectTypeIndication 0x6c is ISO/IEC 10918-1 JPEG; 0x20 is
        // MPEG-4 Part 2 and must never be passed to the JPEG decoder.
        if field(body, 0, 13)?[0] != 0x6c || body[1] >> 2 != 4 || body[1] & 3 != 1 {
            return Err(invalid(
                "This MP4 uses a video codec the native converter does not support yet.",
            ));
        }
        let mut extra = &body[13..];
        for _ in 0..64 {
            if extra.is_empty() {
                break;
            }
            let (tag, data, rest) = descriptor(extra)?;
            extra = rest;
            if tag == 5 && !data.is_empty() {
                return Err(invalid("External JPEG decoder tables are not qualified."));
            }
        }
        if !extra.is_empty() {
            return Err(invalid("Too many MPEG-4 decoder descriptors."));
        }
        found = true;
    }
    Err(invalid("Too many MPEG-4 ES descriptors."))
}
pub(super) fn align_edit(
    samples: &mut [super::Sample],
    delay: i64,
    mut presentation_end: Option<i64>,
) -> io::Result<Option<i64>> {
    // MOV aligns an intra-only edit to its first retained sample, discards
    // preroll, and places that sample at the leading-empty-edit delay.
    let first = samples
        .iter()
        .filter(|sample| sample.pts >= delay && presentation_end.is_none_or(|end| sample.pts < end))
        .map(|sample| sample.pts)
        .min();
    if let Some(first) = first {
        let correction = first
            .checked_sub(delay)
            .ok_or_else(|| invalid("JPEG edit origin overflows."))?;
        for sample in samples.iter_mut() {
            sample.visible =
                sample.pts >= delay && presentation_end.is_none_or(|end| sample.pts < end);
            sample.pts = sample
                .pts
                .checked_sub(correction)
                .ok_or_else(|| invalid("JPEG edit timestamp overflows."))?;
        }
        presentation_end = presentation_end
            .map(|end| {
                end.checked_sub(correction)
                    .ok_or_else(|| invalid("JPEG edit end overflows."))
            })
            .transpose()?;
    } else {
        for sample in samples.iter_mut() {
            sample.visible = false;
        }
    }
    Ok(presentation_end)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descriptor_lengths_are_bounded_and_never_classify_part_two_as_jpeg() {
        for bytes in [&[][..], &[3, 0x80, 0x80, 0x80, 0x80][..], &[3, 127, 0][..]] {
            assert!(descriptor(bytes).is_err());
        }
        let config = [0x6c, 0x11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut bytes = vec![0, 0, 0, 0, 3, 18, 0, 1, 0, 4, 13];
        bytes.extend(config);
        assert!(configuration(&bytes).is_ok());
        bytes[11] = 0x20;
        assert!(configuration(&bytes).is_err());
        for length in 0..bytes.len() {
            assert!(configuration(&bytes[..length]).is_err());
        }
    }
}
