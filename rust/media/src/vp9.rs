//! Bounded VP9 profile-zero decoding. Validate every subframe before allocation.
use crate::{
    decode::Frame,
    mp4_source::{MAX_SAMPLE_BYTES, Movie, Sample, VideoCodec},
};
use rusty_h264_common::YuvFrame;
use std::{
    io::{self, Read, Seek, SeekFrom},
    time::{Duration, Instant},
};
const MAX_PACKETS: usize = 200_000;
fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}
fn subframes(packet: &[u8]) -> io::Result<Vec<&[u8]>> {
    let marker = *packet.last().ok_or_else(|| invalid("Empty VP9 packet."))?;
    if marker & 0xe0 != 0xc0 {
        return Ok(vec![packet]);
    }
    let count = usize::from(marker & 7) + 1;
    let magnitude = usize::from((marker >> 3) & 3) + 1;
    let Some(start) = packet.len().checked_sub(count * magnitude + 2) else {
        return Ok(vec![packet]);
    };
    // Ordinary compressed data may end in a marker-looking byte. It is an
    // index only when the leading marker also matches, as in libvpx.
    if packet[start] != marker {
        return Ok(vec![packet]);
    }
    let mut output = Vec::with_capacity(count);
    let mut at = 0_usize;
    for index in 0..count {
        let mut length = 0_usize;
        for byte in 0..magnitude {
            length |= usize::from(packet[start + 1 + index * magnitude + byte]) << (byte * 8);
        }
        let end = at
            .checked_add(length)
            .filter(|end| *end <= start && *end > at)
            .ok_or_else(|| invalid("Invalid VP9 superframe size."))?;
        output.push(&packet[at..end]);
        at = end;
    }
    if at != start {
        return Err(invalid("VP9 superframe lengths do not cover the packet."));
    }
    Ok(output)
}
fn headers(packet: &[u8], width: u16, height: u16, first: bool) -> io::Result<(usize, bool, bool)> {
    let frames = subframes(packet)?;
    let mut visible = false;
    let mut sync = false;
    for (index, frame) in frames.iter().enumerate() {
        let header = std::panic::catch_unwind(|| {
            rusty_vp9::parse_uncompressed_header(
                &mut rusty_vp9::BitReader::new(frame),
                &[(u32::from(width), u32::from(height)); 8],
            )
        })
        .map_err(|_| invalid("Malformed VP9 header."))?
        .map_err(invalid)?;
        if first && index == 0 && (!header.key_frame || header.show_existing_frame) {
            return Err(invalid("VP9 input must start with a keyframe."));
        }
        if header.profile != 0 {
            return Err(invalid("Only VP9 profile zero is qualified."));
        }
        if !header.show_existing_frame {
            if (header.width, header.height) != (u32::from(width), u32::from(height)) {
                return Err(invalid("Changing VP9 dimensions are not qualified."));
            }
            if (header.key_frame || header.intra_only)
                && (header.bit_depth, header.subsampling_x, header.subsampling_y) != (8, 1, 1)
            {
                return Err(invalid("Only 8-bit 4:2:0 VP9 is qualified."));
            }
            if header
                .uncompressed_bytes
                .checked_add(header.header_size as usize)
                .is_none_or(|end| end > frame.len())
            {
                return Err(invalid("VP9 entropy header exceeds its frame."));
            }
        }
        visible |= header.show_existing_frame || header.show_frame;
        sync |= header.key_frame;
    }
    Ok((frames.len(), visible, sync))
}
fn inspect(source: &mut (impl Read + Seek)) -> io::Result<Movie> {
    let length = source.seek(SeekFrom::End(0))?;
    if !(32..=512 * 1024 * 1024).contains(&length) {
        return Err(invalid("IVF input must fit 512 MiB."));
    }
    source.seek(SeekFrom::Start(0))?;
    let mut header = [0; 32];
    source.read_exact(&mut header)?;
    let word = |at| u16::from_le_bytes([header[at], header[at + 1]]);
    let integer = |at| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
    if &header[..4] != b"DKIF" || word(4) != 0 || word(6) != 32 || &header[8..12] != b"VP90" {
        return Err(invalid("Only version-zero VP9 IVF is qualified."));
    }
    let (width, height, rate, scale, declared) =
        (word(12), word(14), integer(16), integer(20), integer(24));
    if rate == 0 || scale == 0 {
        return Err(invalid("Invalid VP9 IVF time base."));
    }
    let mut samples = Vec::new();
    let mut at = 32;
    while at < length {
        if samples.len() >= MAX_PACKETS || length - at < 12 {
            return Err(invalid("IVF packet metadata exceeds its bound."));
        }
        source.seek(SeekFrom::Start(at))?;
        let mut bytes = [0; 12];
        source.read_exact(&mut bytes)?;
        let size = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        let pts = u64::from_le_bytes(bytes[4..].try_into().unwrap());
        let end = (at + 12)
            .checked_add(u64::from(size))
            .filter(|end| *end <= length)
            .ok_or_else(|| invalid("IVF packet exceeds its source."))?;
        if size == 0 || size > MAX_SAMPLE_BYTES {
            return Err(invalid("VP9 packet size exceeds its bound."));
        }
        samples.push(Sample {
            visible: true,
            offset: at + 12,
            size,
            dts: pts,
            pts: i64::try_from(pts).map_err(invalid)?,
            duration: scale,
            sync: false,
        });
        at = end;
    }
    if declared != 0
        && declared != u32::MAX
        && usize::try_from(declared).map_err(invalid)? != samples.len()
    {
        return Err(invalid("IVF packet count does not match its source."));
    }
    Ok(Movie {
        container: crate::mp4_source::Container::Ivf,
        codec: VideoCodec::Vp9,
        width,
        height,
        timescale: rate,
        samples,
        sequence_parameters: Vec::new(),
        picture_parameters: Vec::new(),
        length_size: 0,
        rotation_cw: 0,
        presentation_end: None,
    })
}
pub(crate) struct Frames<R> {
    source: R,
    movie: Movie,
    shown: Vec<bool>,
    decoder: rusty_vp9::Vp9Decoder,
    index: usize,
    deadline: Instant,
    done: bool,
}
impl<R: Read + Seek> Frames<R> {
    pub(crate) fn open(mut source: R) -> io::Result<Self> {
        let movie = inspect(&mut source)?;
        Self::from_movie(source, movie)
    }
    pub(crate) fn from_movie(mut source: R, mut movie: Movie) -> io::Result<Self> {
        if movie.codec != VideoCodec::Vp9
            || movie.timescale == 0
            || movie.samples.is_empty()
            || movie.samples.len() > MAX_PACKETS
            || movie.width == 0
            || movie.height == 0
            || movie.width > 4096
            || movie.height > 2160
            || !movie.width.is_multiple_of(2)
            || !movie.height.is_multiple_of(2)
        {
            return Err(invalid("Unsupported VP9 geometry or packet count."));
        }
        let mut shown = Vec::with_capacity(movie.samples.len());
        let mut previous = None;
        for (index, sample) in movie.samples.iter_mut().enumerate() {
            if sample.size == 0 || sample.size > MAX_SAMPLE_BYTES {
                return Err(invalid("VP9 packet exceeds its size bound."));
            }
            source.seek(SeekFrom::Start(sample.offset))?;
            let mut bytes = vec![0; usize::try_from(sample.size).map_err(invalid)?];
            source.read_exact(&mut bytes)?;
            let (_, visible, sync) = headers(&bytes, movie.width, movie.height, index == 0)?;
            sample.visible &= visible;
            sample.sync = sync;
            if sample.visible {
                if previous.is_some_and(|pts| pts >= sample.pts) {
                    return Err(invalid("VP9 presentation times must increase."));
                }
                previous = Some(sample.pts);
            }
            shown.push(visible);
        }
        if previous.is_none() {
            return Err(invalid("VP9 source has no visible frames."));
        }
        if movie.samples.iter().any(|sample| sample.duration == 0) {
            let duration = crate::rate_guess::duration(&movie.samples, movie.timescale);
            for sample in &mut movie.samples {
                if sample.duration == 0 {
                    sample.duration = duration;
                }
            }
        }
        Ok(Self {
            source,
            movie,
            shown,
            decoder: rusty_vp9::Vp9Decoder::new(),
            index: 0,
            deadline: Instant::now() + Duration::from_secs(600),
            done: false,
        })
    }
    pub(crate) fn movie(&self) -> &Movie {
        &self.movie
    }
    fn frame(&mut self) -> io::Result<Option<Frame>> {
        while let Some(sample) = self.movie.samples.get(self.index) {
            if Instant::now() > self.deadline {
                return Err(invalid("VP9 decoding exceeded 600 seconds."));
            }
            let expected = self.shown[self.index];
            self.index += 1;
            self.source.seek(SeekFrom::Start(sample.offset))?;
            let mut bytes = vec![0; usize::try_from(sample.size).map_err(invalid)?];
            self.source.read_exact(&mut bytes)?;
            let (count, visible, _) =
                headers(&bytes, self.movie.width, self.movie.height, self.index == 1)?;
            if visible != expected {
                return Err(invalid("VP9 visibility changed after indexing."));
            }
            let pixels = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || -> io::Result<Option<YuvFrame>> {
                    self.decoder
                        .push(&bytes, Some(sample.pts))
                        .map_err(invalid)?;
                    let mut output = None;
                    for _ in 0..=count {
                        match self.decoder.next_frame() {
                            Ok(frame) => {
                                if output.is_some()
                                    || frame.width != u32::from(self.movie.width)
                                    || frame.height != u32::from(self.movie.height)
                                    || (frame.bit_depth, frame.subsampling_x, frame.subsampling_y)
                                        != (8, 1, 1)
                                    || frame.planes.len() != 3
                                    || frame.strides.len() != 3
                                    || frame.pts != Some(sample.pts)
                                {
                                    return Err(invalid("Invalid VP9 decoded output."));
                                }
                                let (width, height) = (
                                    usize::from(self.movie.width),
                                    usize::from(self.movie.height),
                                );
                                output = Some(YuvFrame {
                                    width,
                                    height,
                                    y: plane(&frame.planes[0], frame.strides[0], width, height)?,
                                    u: plane(
                                        &frame.planes[1],
                                        frame.strides[1],
                                        width / 2,
                                        height / 2,
                                    )?,
                                    v: plane(
                                        &frame.planes[2],
                                        frame.strides[2],
                                        width / 2,
                                        height / 2,
                                    )?,
                                });
                            }
                            Err(rusty_vp9::Error::Again) => {}
                            Err(error) => return Err(invalid(error)),
                        }
                    }
                    Ok(output)
                },
            ))
            .map_err(|_| invalid("Native VP9 decoder rejected malformed input."))??;
            if expected != pixels.is_some() {
                return Err(invalid("VP9 display flag disagrees with its decoder."));
            }
            if let Some(pixels) = pixels
                && sample.visible
            {
                return Ok(Some(Frame {
                    pixels,
                    pts: sample.pts,
                    duration: sample.duration,
                    timescale: self.movie.timescale,
                }));
            }
        }
        Ok(None)
    }
}
fn plane(source: &[u8], stride: usize, width: usize, height: usize) -> io::Result<Vec<u8>> {
    if height == 0
        || stride < width
        || stride
            .checked_mul(height - 1)
            .and_then(|n| n.checked_add(width))
            .is_none_or(|n| n > source.len())
    {
        return Err(invalid("Invalid VP9 output plane."));
    }
    let mut output = Vec::with_capacity(width * height);
    for row in 0..height {
        output.extend_from_slice(&source[row * stride..row * stride + width]);
    }
    Ok(output)
}
impl<R: Read + Seek> Iterator for Frames<R> {
    type Item = io::Result<Frame>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.frame() {
            Ok(Some(frame)) => Some(Ok(frame)),
            Ok(None) => {
                self.done = true;
                None
            }
            Err(error) => {
                self.done = true;
                Some(Err(error))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::Cursor;
    #[test]
    fn vp9_decoded_planes_and_timestamps_match_independent_captures() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/vp9/reference.json")).unwrap();
        assert_eq!(cases.len(), 18);
        for case in cases {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/vp9")
                .join(case["file"].as_str().unwrap());
            let source = std::fs::read(path).unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(&source)),
                case["source_sha256"].as_str().unwrap()
            );
            let mut frames = crate::decode::Frames::open(Cursor::new(source)).unwrap();
            assert_eq!(frames.movie().codec, VideoCodec::Vp9);
            let mut hash = Sha256::new();
            let mut pts = Vec::new();
            for frame in &mut frames {
                let frame = frame.unwrap();
                assert_eq!(
                    frame.pixels.width,
                    usize::try_from(case["width"].as_u64().unwrap()).unwrap()
                );
                assert_eq!(
                    frame.pixels.height,
                    usize::try_from(case["height"].as_u64().unwrap()).unwrap()
                );
                assert_eq!(
                    format!("1/{}", frame.timescale),
                    case["time_base"].as_str().unwrap()
                );
                pts.push(frame.pts);
                hash.update(&frame.pixels.y);
                hash.update(&frame.pixels.u);
                hash.update(&frame.pixels.v);
            }
            assert_eq!(serde_json::json!(pts), case["pts"], "{}", case["file"]);
            assert_eq!(
                format!("{:x}", hash.finalize()),
                case["decoded_sha256"].as_str().unwrap(),
                "{}",
                case["file"]
            );
        }
    }
    #[test]
    fn vp9_cfr_position_and_preview_match_54_independent_captures() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/vp9/reference.json")).unwrap();
        for case in cases {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/vp9")
                .join(case["file"].as_str().unwrap());
            let input = std::fs::read(path).unwrap();
            let width = u16::try_from(case["width"].as_u64().unwrap()).unwrap();
            let height = u16::try_from(case["height"].as_u64().unwrap()).unwrap();
            for kind in ["cfr", "position", "preview"] {
                let frames: Box<dyn Iterator<Item = io::Result<YuvFrame>> + '_> = match kind {
                    "cfr" => Box::new(
                        crate::transcode::Prepared::open(Cursor::new(&input), width, height, 0)
                            .unwrap(),
                    ),
                    "position" => Box::new(
                        crate::position_video::Positioned::open(
                            Cursor::new(&input),
                            crate::position::Geometry {
                                source: [u32::from(width), u32::from(height)],
                                scale: 1.0,
                                offset: [0.0, 0.0],
                            },
                            64,
                            0,
                        )
                        .unwrap(),
                    ),
                    "preview" => Box::new(
                        crate::cfr::Resampled::new(
                            crate::decode::Frames::open(Cursor::new(&input)).unwrap(),
                            10,
                            Ok,
                        )
                        .map(|result| result.map(|frame| (*frame).clone())),
                    ),
                    _ => unreachable!(),
                };
                let mut hash = Sha256::new();
                let mut size = 0;
                for pixels in frames {
                    let pixels = pixels.unwrap();
                    for plane in [pixels.y, pixels.u, pixels.v] {
                        size += plane.len();
                        hash.update(plane);
                    }
                }
                assert_eq!(
                    size,
                    usize::try_from(case["prepared"][kind]["bytes"].as_u64().unwrap()).unwrap(),
                    "{} {kind}",
                    case["file"]
                );
                assert_eq!(
                    format!("{:x}", hash.finalize()),
                    case["prepared"][kind]["sha256"].as_str().unwrap(),
                    "{} {kind}",
                    case["file"]
                );
            }
        }
    }
    #[test]
    fn vp9_sources_preview_and_prepare_leased_native_avc_without_helpers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/vp9");
        let directory = tempfile::tempdir().unwrap();
        let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/vp9/reference.json")).unwrap();
        for name in ["basic.webm", "hidden.ivf", "lossless.mkv"] {
            let case = cases.iter().find(|case| case["file"] == name).unwrap();
            let source = std::fs::read(root.join(name)).unwrap();
            let preview =
                crate::position::ImageSource::read_video_loop(Cursor::new(source)).unwrap();
            let (width, height) = (
                case["width"].as_u64().unwrap(),
                case["height"].as_u64().unwrap(),
            );
            assert_eq!(
                preview.source,
                [
                    u32::try_from(width).unwrap(),
                    u32::try_from(height).unwrap()
                ]
            );
            assert_eq!(
                preview.frames.len(),
                usize::try_from(
                    case["prepared"]["preview"]["bytes"].as_u64().unwrap()
                        / (width * height * 3 / 2)
                )
                .unwrap()
            );
            let lease = crate::prepare::video(&cache, &root.join(name), 48, 32, 90).unwrap();
            let mut frames =
                crate::decode::Frames::open(std::fs::File::open(lease.path()).unwrap()).unwrap();
            assert_eq!((frames.movie().width, frames.movie().height), (32, 48));
            let count = frames
                .try_fold(0_usize, |count, frame| frame.map(|_| count + 1))
                .unwrap();
            assert_eq!(
                count,
                usize::try_from(
                    case["prepared"]["cfr"]["bytes"].as_u64().unwrap() / (width * height * 3 / 2)
                )
                .unwrap()
            );
        }
    }
    #[test]
    fn vp9_read_and_header_failures_latch_without_replaying_packets() {
        let original = include_bytes!("../fixtures/vp9/basic.ivf");
        let mut frames = Frames::open(Cursor::new(original.to_vec())).unwrap();
        frames.source.get_mut().truncate(45);
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
        let mut frames = Frames::open(Cursor::new(original.to_vec())).unwrap();
        frames.source.get_mut()[44] ^= 0xc0;
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
    }
    #[test]
    fn ivf_geometry_counts_profiles_and_truncation_are_checked_before_decode() {
        let original = include_bytes!("../fixtures/vp9/basic.ivf");
        for end in 0..44 {
            assert!(Frames::open(Cursor::new(&original[..end])).is_err());
        }
        for end in [45, original.len() / 2, original.len() - 1] {
            assert!(Frames::open(Cursor::new(&original[..end])).is_err());
        }
        let mut bytes = original.to_vec();
        bytes[12..14].copy_from_slice(&16_u16.to_le_bytes());
        assert!(Frames::open(Cursor::new(bytes)).is_err());
        let mut bytes = original.to_vec();
        bytes[24..28].copy_from_slice(&1_u32.to_le_bytes());
        assert!(Frames::open(Cursor::new(bytes)).is_err());
        let mut bytes = original.to_vec();
        bytes[44] |= 0x20;
        assert!(Frames::open(Cursor::new(bytes)).is_err());
        assert!(subframes(&[]).is_err());
        assert_eq!(subframes(&[0xc0]).unwrap().len(), 1);
        assert_eq!(
            subframes(&[0x82, 1, 2, 0xc0]).unwrap(),
            vec![&[0x82, 1, 2, 0xc0][..]]
        );
        assert!(subframes(&[1, 2, 0xc0, 9, 0xc0]).is_err());
    }
}
