//! Bounded MPEG-4 Part 2 elementary packet decoding with reference-compatible IDCT.
use oxideav_mpeg4video::{
    compat::{DecodeOptions, InverseTransformSelection},
    decoder::Mpeg4VideoDecoder,
    framestore::DecodedFrame,
    vol::{SpriteEnable, VolHeader, parse_video_object_layer},
    vop::VopHeader,
};
use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    time::{Duration, Instant},
};

const MAX_PACKET: usize = 16 * 1024 * 1024;
const MAX_INPUT: usize = 512 * 1024 * 1024;
const MAX_UNITS: usize = 1_000_000;
const MAX_FRAMES: usize = 200_000;
fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}
/// A visible, cropped, limited-range planar 4:2:0 frame.
#[derive(Debug)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// Presentation timestamp in units of `1 / timescale`.
    pub pts: i64,
    /// Original packet presentation timestamp, retained across B-frame reorder.
    pub container_pts: Option<i64>,
    pub timescale: u32,
    pub planes: [Vec<u8>; 3],
}
/// Single-stream decoder. Every error permanently closes the instance.
/// Supply complete start-code-delimited configuration/VOP packets, not arbitrary
/// byte fragments. Packed `DivX` placeholders are discarded before reconstruction.
pub struct Decoder {
    codec: Mpeg4VideoDecoder,
    vol: Option<VolHeader>,
    packed: bool,
    xvid: bool,
    bytes: usize,
    units: usize,
    frames: usize,
    last_pts: Option<i64>,
    closed: bool,
    deadline: Instant,
}
impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}
impl Decoder {
    #[must_use]
    pub fn new() -> Self {
        let mut codec = Mpeg4VideoDecoder::with_options(
            DecodeOptions::ecosystem().with_inverse_transform(InverseTransformSelection::Simple),
        );
        codec.set_threads(1);
        Self {
            codec,
            vol: None,
            packed: false,
            xvid: false,
            bytes: 0,
            units: 0,
            frames: 0,
            last_pts: None,
            closed: false,
            deadline: Instant::now() + Duration::from_secs(600),
        }
    }
    /// Decode one complete elementary packet; delayed pictures are emitted later.
    ///
    /// # Errors
    /// Rejects malformed, unqualified, oversized, expired or closed streams.
    pub fn push(&mut self, packet: &[u8]) -> io::Result<Vec<Frame>> {
        self.push_with_pts(packet, None)
    }
    /// Decode a complete packet while preserving its container timestamp.
    ///
    /// # Errors
    /// Returns the same bounded, closed-stream or codec errors as `push`.
    pub fn push_with_pts(&mut self, packet: &[u8], pts: Option<i64>) -> io::Result<Vec<Frame>> {
        if self.closed {
            return Err(invalid("MPEG-4 decoder is closed."));
        }
        let result = self.packet(packet, pts);
        if result.is_err() {
            self.closed = true;
        }
        result
    }
    /// Release delayed pictures and close the decoder, including on error.
    ///
    /// # Errors
    /// Rejects a closed decoder or invalid delayed frames.
    pub fn finish(&mut self) -> io::Result<Vec<Frame>> {
        if self.closed {
            return Err(invalid("MPEG-4 decoder is closed."));
        }
        self.closed = true;
        self.check_deadline()?;
        let frames = catch_unwind(AssertUnwindSafe(|| self.codec.flush()))
            .map_err(|_| invalid("MPEG-4 decoder panicked."))?;
        self.convert(frames)
    }
    /// Whether the stream declares packed `DivX` picture packets.
    #[must_use]
    pub fn is_packed(&self) -> bool {
        self.packed
    }
    /// Recognize a bounded uncoded packed placeholder without reconstructing it.
    #[must_use]
    pub fn is_packed_placeholder(&self, packet: &[u8]) -> bool {
        self.packed
            && packet.len() <= MAX_PACKET
            && packet.starts_with(&[0, 0, 1, 0xb6])
            && packet[4..].windows(3).all(|word| word != [0, 0, 1])
            && self.vol.as_ref().is_some_and(|vol| {
                VopHeader::from_vol(vol, packet).is_ok_and(|header| !header.coded)
            })
    }
    /// Declared absence of B-VOPs, when the VOL carries control parameters.
    #[must_use]
    pub fn low_delay(&self) -> Option<bool> {
        self.vol
            .as_ref()
            .and_then(|vol| vol.vol_control.map(|control| control.low_delay))
    }
    fn check_deadline(&self) -> io::Result<()> {
        if Instant::now() >= self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "MPEG-4 decode exceeded 600 seconds.",
            ));
        }
        Ok(())
    }
    fn packet(&mut self, packet: &[u8], pts: Option<i64>) -> io::Result<Vec<Frame>> {
        self.check_deadline()?;
        if packet.len() < 4 || packet.len() > MAX_PACKET || !packet.starts_with(&[0, 0, 1]) {
            return Err(invalid(
                "MPEG-4 packet must contain bounded complete start-code units.",
            ));
        }
        self.bytes = self
            .bytes
            .checked_add(packet.len())
            .filter(|n| *n <= MAX_INPUT)
            .ok_or_else(|| invalid("MPEG-4 input exceeds 512 MiB."))?;
        let mut offsets = Vec::new();
        for (offset, word) in packet.windows(3).enumerate() {
            if word == [0, 0, 1] {
                self.units += 1;
                if self.units > MAX_UNITS {
                    return Err(invalid("Too many MPEG-4 units."));
                }
                offsets.push(offset);
            }
        }
        offsets.push(packet.len());
        let mut output = Vec::new();
        for pair in offsets.windows(2) {
            self.check_deadline()?;
            let unit = &packet[pair[0]..pair[1]];
            let tag = *unit
                .get(3)
                .ok_or_else(|| invalid("Truncated MPEG-4 start code."))?;
            match tag {
                0x20..=0x2f => {
                    let vol = parse_video_object_layer(unit, 0).map_err(invalid)?;
                    Self::validate_vol(&vol)?;
                    if self.vol.as_ref().is_some_and(|old| {
                        old.width != vol.width
                            || old.height != vol.height
                            || old.time_increment_resolution != vol.time_increment_resolution
                    }) {
                        return Err(invalid("Changing MPEG-4 geometry/timing is unqualified."));
                    }
                    self.vol = Some(vol);
                }
                0xb2 => {
                    let text = &unit[4..];
                    if text.starts_with(b"DivX") && text.last() == Some(&b'p') {
                        self.packed = true;
                    }
                    if text.starts_with(b"XviD") && text.get(4).is_some_and(u8::is_ascii_digit) {
                        self.xvid = true;
                    }
                }
                0xb6 => {
                    let vol = self
                        .vol
                        .as_ref()
                        .ok_or_else(|| invalid("MPEG-4 VOP precedes its VOL."))?;
                    if self.xvid && vol.quarter_sample {
                        return Err(invalid("Xvid quarter-pixel streams are not yet qualified."));
                    }
                    let header = VopHeader::from_vol(vol, unit).map_err(invalid)?;
                    if self.packed && !header.coded {
                        continue;
                    }
                }
                _ => {}
            }
            // Keep upstream's Xvid transform intact; use the qualified simple
            // transform for other streams. Evidence is applied before each VOP.
            let mode = if self.xvid {
                InverseTransformSelection::VariantRc
            } else {
                InverseTransformSelection::Simple
            };
            // The decoder keeps references; only its next VOP options change.
            self.codec.set_inverse_transform(mode);
            let decoded = catch_unwind(AssertUnwindSafe(|| self.codec.decode_with_pts(unit, pts)))
                .map_err(|_| invalid("MPEG-4 decoder panicked."))?
                .map_err(invalid)?;
            output.extend(self.convert(decoded)?);
            let output_bytes: usize = output
                .iter()
                .flat_map(|frame| &frame.planes)
                .map(Vec::len)
                .sum();
            if output_bytes > 64 * 1024 * 1024 {
                return Err(invalid("MPEG-4 packet output exceeds 64 MiB."));
            }
        }
        Ok(output)
    }
    fn validate_vol(vol: &VolHeader) -> io::Result<()> {
        if vol.width == 0
            || vol.height == 0
            || vol.width > 4096
            || vol.height > 2160
            || !vol.width.is_multiple_of(2)
            || !vol.height.is_multiple_of(2)
            || vol.bits_per_pixel != 8
            || vol.interlaced
            || vol.data_partitioned
            || vol.newpred.is_some()
            || vol.quant_precision != 5
            || vol.scalability
            || vol.reduced_resolution_vop_enable
            || vol.sprite_enable != SpriteEnable::NotUsed
        {
            return Err(invalid(
                "Unqualified MPEG-4 geometry, precision or coding tools.",
            ));
        }
        Ok(())
    }
    fn convert(&mut self, frames: Vec<DecodedFrame>) -> io::Result<Vec<Frame>> {
        let mut output = Vec::with_capacity(frames.len());
        for frame in frames {
            self.frames += 1;
            if self.frames > MAX_FRAMES {
                return Err(invalid("Too many MPEG-4 frames."));
            }
            let vol = self
                .vol
                .as_ref()
                .ok_or_else(|| invalid("MPEG-4 frame has no VOL."))?;
            let (width, height) = (usize::from(vol.width), usize::from(vol.height));
            let pts = frame
                .pts_ticks()
                .ok_or_else(|| invalid("MPEG-4 frame has no timestamp."))?;
            if pts < 0
                || self.last_pts.is_some_and(|old| pts <= old)
                || frame.bits_per_pixel() != 8
                || frame.width() < width
                || frame.height() < height
            {
                return Err(invalid(
                    "Invalid MPEG-4 frame dimensions or presentation order.",
                ));
            }
            self.last_pts = Some(pts);
            let mut planes: [Vec<u8>; 3] = std::array::from_fn(|_| Vec::new());
            for (index, (bytes, stride, w, h)) in [
                (frame.luma_samples(), frame.width(), width, height),
                (frame.cb_samples(), frame.width() / 2, width / 2, height / 2),
                (frame.cr_samples(), frame.width() / 2, width / 2, height / 2),
            ]
            .into_iter()
            .enumerate()
            {
                if stride < w
                    || bytes.len()
                        < stride
                            .checked_mul(h)
                            .ok_or_else(|| invalid("MPEG-4 plane overflow."))?
                {
                    return Err(invalid("Truncated MPEG-4 output plane."));
                }
                planes[index].reserve_exact(w * h);
                for row in bytes.chunks_exact(stride).take(h) {
                    planes[index].extend_from_slice(&row[..w]);
                }
            }
            output.push(Frame {
                width,
                height,
                pts,
                container_pts: frame.pts(),
                timescale: u32::from(vol.time_increment_resolution),
                planes,
            });
        }
        Ok(output)
    }
}
#[cfg(test)]
mod tests;
