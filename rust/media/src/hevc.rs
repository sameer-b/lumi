//! Bounded HEVC Main/Main10 decoding with guarded parameter sets and preserved precision.
use crate::{
    decode::Frame,
    mp4_source::{MAX_SAMPLE_BYTES, Movie, Parameters, VideoCodec},
    precision::{Pixels, TenFrame},
};
use rusty_h264_common::YuvFrame;
use std::{
    collections::BTreeMap,
    io::{self, Read, Seek, SeekFrom},
    time::{Duration, Instant},
};
const MAX_PACKETS: usize = 200_000;
const MAX_DECODE_ESTIMATE: u64 = 256 * 1024 * 1024;
fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}
fn guarded<T>(call: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
        .map_err(|_| invalid("Native HEVC decoder rejected malformed input."))?
}
pub(crate) fn config(bytes: &[u8]) -> io::Result<Parameters> {
    if bytes.len() < 23 || bytes.len() > 256 * 1024 || bytes[0] != 1 {
        return Err(invalid("Invalid bounded HEVC decoder configuration."));
    }
    let length_size = (bytes[21] & 3) + 1;
    let mut at = 23;
    let mut sequences = Vec::new();
    let mut pictures = Vec::new();
    let mut kinds = [false; 3];
    let mut count = 0;
    for _ in 0..bytes[22] {
        let header = bytes
            .get(at..at + 3)
            .ok_or_else(|| invalid("Truncated HEVC parameter array."))?;
        let kind = header[0] & 63;
        if header[0] & 0x40 != 0 || !matches!(kind, 32..=34 | 39 | 40) {
            return Err(invalid("Unsupported HEVC configuration array."));
        }
        let number = u16::from_be_bytes([header[1], header[2]]);
        at += 3;
        for _ in 0..number {
            count += 1;
            if count > 64 {
                return Err(invalid("HEVC parameter count exceeds its bound."));
            }
            let size = bytes
                .get(at..at + 2)
                .ok_or_else(|| invalid("Truncated HEVC parameter length."))?;
            let size = usize::from(u16::from_be_bytes([size[0], size[1]]));
            at += 2;
            let nal = bytes
                .get(at..at + size)
                .filter(|nal| nal.len() >= 2)
                .ok_or_else(|| invalid("Invalid HEVC parameter extent."))?;
            at += size;
            if (nal[0] >> 1) & 63 != kind {
                return Err(invalid("HEVC configuration type disagrees with its NAL."));
            }
            if (32..=34).contains(&kind) {
                kinds[usize::from(kind - 32)] = true;
            }
            if kind == 34 {
                pictures.push(nal.to_vec());
            } else {
                sequences.push(nal.to_vec());
            }
        }
    }
    if at != bytes.len() || kinds.iter().any(|found| !found) {
        return Err(invalid("HEVC configuration lacks complete parameter sets."));
    }
    Ok((length_size, sequences, pictures))
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shape {
    coded: [u32; 2],
    output: [u32; 2],
    depth: u8,
}
#[allow(clippy::verbose_bit_mask)] // Protocol bit fields are clearest in their encoded form.
fn validate_nal(nal: &[u8]) -> io::Result<Option<Shape>> {
    if nal.len() < 2
        || nal.len() > MAX_SAMPLE_BYTES as usize
        || nal[0] & 0x80 != 0
        || nal[1] & 7 == 0
        || nal[0] & 1 != 0
        || nal[1] & 0xf8 != 0
    {
        return Err(invalid("Unsupported HEVC NAL header or layer."));
    }
    if (nal[0] >> 1) & 63 != 33 {
        return Ok(None);
    }
    guarded(|| {
        let rbsp = rusty_h265::nal::unescape(&nal[2..]);
        let sps = rusty_h265::ps::parse_sps(&rbsp.data).map_err(invalid)?;
        if sps.chroma_format_idc != 1
            || sps.separate_colour_plane_flag
            || !matches!(sps.bit_depth_luma, 8 | 10)
            || sps.bit_depth_chroma != sps.bit_depth_luma
            || sps.width == 0
            || sps.height == 0
            || sps.width > 4096
            || sps.height > 2160
        {
            return Err(invalid("Only bounded 8/10-bit 4:2:0 HEVC is qualified."));
        }
        let output = sps.output_size();
        if output.0 == 0
            || output.1 == 0
            || !output.0.is_multiple_of(2)
            || !output.1.is_multiple_of(2)
        {
            return Err(invalid("HEVC crop dimensions must be nonempty and even."));
        }
        let mut references = 0;
        for order in sps.ordering {
            if order.max_dec_pic_buffering_minus1 > 15 || order.max_num_reorder_pics > 15 {
                return Err(invalid("HEVC reference count exceeds its bound."));
            }
            references = references.max(u64::from(order.max_dec_pic_buffering_minus1) + 1);
        }
        let estimate = u64::from(sps.width) * u64::from(sps.height) * (references + 3) * 12;
        if estimate > MAX_DECODE_ESTIMATE {
            return Err(invalid("HEVC reference memory exceeds its decode bound."));
        }
        Ok(Some(Shape {
            coded: [sps.width, sps.height],
            output: [output.0, output.1],
            depth: sps.bit_depth_luma,
        }))
    })
}
fn packet<R: Read + Seek>(
    source: &mut R,
    sample: &crate::mp4_source::Sample,
    length_size: u8,
    shape: Shape,
) -> io::Result<Vec<Vec<u8>>> {
    if sample.size == 0 || sample.size > MAX_SAMPLE_BYTES || !(1..=4).contains(&length_size) {
        return Err(invalid("Invalid HEVC packet extent."));
    }
    source.seek(SeekFrom::Start(sample.offset))?;
    let mut bytes = vec![0; usize::try_from(sample.size).map_err(invalid)?];
    source.read_exact(&mut bytes)?;
    let mut at = 0;
    let mut nals = Vec::new();
    let mut pictures = 0;
    while at < bytes.len() {
        if nals.len() >= 4096 {
            return Err(invalid("HEVC access unit has excessive NALs."));
        }
        let length = bytes
            .get(at..at + usize::from(length_size))
            .ok_or_else(|| invalid("Truncated HEVC NAL length."))?;
        let size = length
            .iter()
            .fold(0_usize, |value, byte| (value << 8) | usize::from(*byte));
        at += usize::from(length_size);
        let end = at
            .checked_add(size)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| invalid("HEVC NAL exceeds its access unit."))?;
        let nal = &bytes[at..end];
        at = end;
        if validate_nal(nal)?.is_some_and(|found| found != shape) {
            return Err(invalid("Changing HEVC dimensions are not qualified."));
        }
        if (nal[0] >> 1) & 63 < 32 && nal.get(2).is_some_and(|byte| byte & 0x80 != 0) {
            pictures += 1;
        }
        if pictures > 1 {
            return Err(invalid(
                "Multiple HEVC pictures per packet need qualification.",
            ));
        }
        nals.push(nal.to_vec());
    }
    if pictures != 1 {
        return Err(invalid("HEVC access units must contain one picture."));
    }
    Ok(nals)
}
pub(crate) struct Frames<R> {
    source: R,
    movie: Movie,
    decoder: rusty_h265::Decoder,
    shape: Shape,
    index: usize,
    flushed: bool,
    done: bool,
    pending: BTreeMap<i64, usize>,
    durations: BTreeMap<i64, u32>,
    previous: Option<i64>,
    deadline: Instant,
}
impl<R: Read + Seek> Frames<R> {
    pub(crate) fn from_movie(source: R, movie: Movie) -> io::Result<Self> {
        if movie.codec != VideoCodec::Hevc
            || movie.timescale == 0
            || movie.samples.is_empty()
            || movie.samples.len() > MAX_PACKETS
        {
            return Err(invalid("Unsupported HEVC source metadata."));
        }
        let mut decoder = rusty_h265::Decoder::new();
        decoder.max_luma_samples = 4096 * 2160;
        let mut shape = None;
        for nal in movie
            .sequence_parameters
            .iter()
            .chain(&movie.picture_parameters)
        {
            if let Some(found) = validate_nal(nal)? {
                if shape.is_some_and(|previous| previous != found) {
                    return Err(invalid("Changing HEVC parameter geometry."));
                }
                shape = Some(found);
            }
            guarded(|| decoder.push_nal(nal, None).map_err(invalid))?;
        }
        let shape =
            shape.ok_or_else(|| invalid("HEVC input has no qualified sequence parameters."))?;
        if shape.output != [u32::from(movie.width), u32::from(movie.height)] {
            return Err(invalid(
                "HEVC container dimensions disagree with its sequence.",
            ));
        }
        let mut pending = BTreeMap::new();
        for (index, sample) in movie.samples.iter().enumerate() {
            if pending.insert(sample.pts, index).is_some() {
                return Err(invalid("Duplicate HEVC presentation times."));
            }
        }
        let mut durations = BTreeMap::new();
        let order: Vec<_> = pending
            .iter()
            .filter(|(pts, index)| {
                **pts >= 0
                    && movie.samples[**index].visible
                    && movie.presentation_end.is_none_or(|end| **pts < end)
            })
            .map(|(pts, _)| *pts)
            .collect();
        if order.is_empty() {
            return Err(invalid("HEVC source has no presented pictures."));
        }
        for pts in order {
            let duration = movie.samples[pending[&pts]].duration;
            if duration == 0 {
                return Err(invalid("HEVC display duration is empty."));
            }
            durations.insert(pts, duration);
        }
        Ok(Self {
            source,
            movie,
            decoder,
            shape,
            index: 0,
            flushed: false,
            done: false,
            pending,
            durations,
            previous: None,
            deadline: Instant::now() + Duration::from_secs(600),
        })
    }
    pub(crate) fn movie(&self) -> &Movie {
        &self.movie
    }
    fn frame(&mut self) -> io::Result<Option<Frame<Pixels>>> {
        loop {
            if Instant::now() > self.deadline {
                return Err(invalid("HEVC decode exceeded 600 seconds."));
            }
            if let Some(frame) = guarded(|| match self.decoder.next_frame() {
                Ok(frame) => Ok(Some(frame)),
                Err(rusty_h265::Error::Again | rusty_h265::Error::Eof) => Ok(None),
                Err(error) => Err(invalid(error)),
            })? {
                let pts = frame
                    .pts
                    .ok_or_else(|| invalid("HEVC output has no presentation identity."))?;
                let index = self
                    .pending
                    .remove(&pts)
                    .ok_or_else(|| invalid("HEVC output repeated or lacks a source sample."))?;
                if self.previous.is_some_and(|previous| previous >= pts) {
                    return Err(invalid("HEVC output presentation order changed."));
                }
                self.previous = Some(pts);
                if frame.width != usize::try_from(self.shape.output[0]).map_err(invalid)?
                    || frame.height != usize::try_from(self.shape.output[1]).map_err(invalid)?
                    || frame.bit_depth() != self.shape.depth
                    || frame.picture.chroma_format_idc != 1
                {
                    return Err(invalid("HEVC decoder output dimensions or format changed."));
                }
                if pts < 0
                    || !self.movie.samples[index].visible
                    || self.movie.presentation_end.is_some_and(|end| pts >= end)
                {
                    continue;
                }
                let pixels = guarded(|| pixels(&frame))?;
                return Ok(Some(Frame {
                    pixels,
                    pts,
                    duration: self.durations[&pts],
                    timescale: self.movie.timescale,
                }));
            }
            if let Some(sample) = self.movie.samples.get(self.index) {
                self.index += 1;
                let nals = packet(&mut self.source, sample, self.movie.length_size, self.shape)?;
                guarded(|| {
                    for (index, nal) in nals.iter().enumerate() {
                        self.decoder
                            .push_nal(nal, (index == 0).then_some(sample.pts))
                            .map_err(invalid)?;
                    }
                    Ok(())
                })?;
            } else if !self.flushed {
                guarded(|| {
                    self.decoder.flush();
                    Ok(())
                })?;
                self.flushed = true;
            } else {
                if !self.pending.is_empty() {
                    return Err(invalid(
                        "HEVC decoder did not output every indexed picture.",
                    ));
                }
                return Ok(None);
            }
        }
    }
}
fn crop_plane<T: TryFrom<u16>>(
    frame: &rusty_h265::Frame,
    index: usize,
    divisor: usize,
) -> io::Result<Vec<T>> {
    let (left, top, width, height) = frame.picture.crop;
    let plane = &frame.picture.planes[index];
    let (left, top, width, height) = (
        left / divisor,
        top / divisor,
        width / divisor,
        height / divisor,
    );
    if width == 0
        || height == 0
        || left.checked_add(width).is_none_or(|end| end > plane.stride)
        || top
            .checked_add(height)
            .and_then(|rows| rows.checked_sub(1))
            .and_then(|row| row.checked_mul(plane.stride))
            .and_then(|start| start.checked_add(left + width))
            .is_none_or(|end| end > plane.data.len())
    {
        return Err(invalid("Invalid HEVC output plane."));
    }
    let mut output = Vec::with_capacity(width * height);
    for row in top..top + height {
        for value in &plane.data[row * plane.stride + left..row * plane.stride + left + width] {
            if *value >= (1 << frame.bit_depth()) {
                return Err(invalid("HEVC sample exceeds its bit depth."));
            }
            output.push(
                T::try_from(*value)
                    .map_err(|_| invalid("HEVC sample exceeds target precision."))?,
            );
        }
    }
    Ok(output)
}
fn pixels(frame: &rusty_h265::Frame) -> io::Result<Pixels> {
    let (_, _, width, height) = frame.picture.crop;
    if (width, height) != (frame.width, frame.height) {
        return Err(invalid("HEVC crop and output dimensions disagree."));
    }
    if frame.bit_depth() == 10 {
        Ok(Pixels::Ten(TenFrame {
            width,
            height,
            y: crop_plane(frame, 0, 1)?,
            u: crop_plane(frame, 1, 2)?,
            v: crop_plane(frame, 2, 2)?,
        }))
    } else {
        Ok(Pixels::Eight(YuvFrame {
            width,
            height,
            y: crop_plane(frame, 0, 1)?,
            u: crop_plane(frame, 1, 2)?,
            v: crop_plane(frame, 2, 2)?,
        }))
    }
}
impl<R: Read + Seek> Frames<R> {
    pub(crate) fn next_native(&mut self) -> Option<io::Result<Frame<Pixels>>> {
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

impl<R: Read + Seek> Iterator for Frames<R> {
    type Item = io::Result<Frame>;
    fn next(&mut self) -> Option<Self::Item> {
        self.next_native().map(|frame| {
            let result = frame.and_then(|frame| frame.try_map(Pixels::into_eight));
            if result.is_err() {
                self.done = true;
            }
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::Cursor;
    #[test]
    fn hevc_configuration_rejects_truncated_excessive_and_inconsistent_arrays() {
        let bytes = include_bytes!("../fixtures/hevc/basic-hvcc.bin");
        for length in 0..bytes.len() {
            assert!(config(&bytes[..length]).is_err(), "prefix {length}");
        }
        let (length, sequences, pictures) = config(bytes).unwrap();
        assert_eq!(length, 4);
        assert_ne!(sequences, [] as [Vec<u8>; 0]);
        assert_ne!(pictures, [] as [Vec<u8>; 0]);
        for nal in sequences.iter().chain(&pictures) {
            validate_nal(nal).unwrap();
        }
        let mut bad = bytes.to_vec();
        bad[0] = 0;
        assert!(config(&bad).is_err());
        let mut bad = bytes.to_vec();
        bad[28] ^= 2;
        assert!(config(&bad).is_err());
        let mut bad = bytes.to_vec();
        bad[24..26].copy_from_slice(&u16::MAX.to_be_bytes());
        assert!(config(&bad).is_err());
        assert!(config(&vec![0; 256 * 1024 + 1]).is_err());
        assert!(validate_nal(&[0x80, 1]).is_err());
        assert!(validate_nal(&[0, 0]).is_err());
        assert!(validate_nal(&[1, 1]).is_err());
    }
    #[test]
    fn hevc_source_and_header_failures_latch_without_replaying_packets() {
        let original = include_bytes!("../fixtures/hevc/basic.mp4");
        let movie = crate::mp4_source::inspect(&mut Cursor::new(original)).unwrap();
        let mut frames = Frames::from_movie(Cursor::new(original.to_vec()), movie.clone()).unwrap();
        frames
            .source
            .get_mut()
            .truncate(usize::try_from(movie.samples[0].offset).unwrap() + 2);
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
        let mut frames = Frames::from_movie(Cursor::new(original.to_vec()), movie.clone()).unwrap();
        let at = usize::try_from(movie.samples[0].offset).unwrap() + usize::from(movie.length_size);
        frames.source.get_mut()[at] |= 0x80;
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
        let mut frames = Frames::from_movie(Cursor::new(original.to_vec()), movie).unwrap();
        frames.deadline = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
    }
    #[test]
    fn hevc_one_through_four_byte_nal_lengths_preserve_independent_pixels() {
        let original = include_bytes!("../fixtures/hevc/flat.mp4");
        let movie = crate::mp4_source::inspect(&mut Cursor::new(original)).unwrap();
        assert_eq!(movie.length_size, 4);
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/hevc/reference.json")).unwrap();
        let expected = cases
            .iter()
            .find(|case| case["file"] == "flat.mp4")
            .unwrap();
        for width in 1..=4_u8 {
            let mut modified = movie.clone();
            let mut source = Vec::new();
            for sample in &mut modified.samples {
                let at = usize::try_from(sample.offset).unwrap();
                let end = at + usize::try_from(sample.size).unwrap();
                let bytes = &original[at..end];
                let mut at = 0;
                sample.offset = u64::try_from(source.len()).unwrap();
                while at < bytes.len() {
                    let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
                    at += 4;
                    assert!(size <= 255, "flat fixture must fit one-byte NAL lengths");
                    source.extend_from_slice(&size.to_be_bytes()[4 - usize::from(width)..]);
                    source.extend_from_slice(&bytes[at..at + usize::try_from(size).unwrap()]);
                    at += usize::try_from(size).unwrap();
                }
                sample.size =
                    u32::try_from(source.len() - usize::try_from(sample.offset).unwrap()).unwrap();
            }
            modified.length_size = width;
            let mut hash = Sha256::new();
            let mut count = 0;
            for frame in Frames::from_movie(Cursor::new(source), modified).unwrap() {
                let pixels = frame.unwrap().pixels;
                hash.update(pixels.y);
                hash.update(pixels.u);
                hash.update(pixels.v);
                count += 1;
            }
            assert_eq!(count, expected["pts"].as_array().unwrap().len());
            assert_eq!(
                format!("{:x}", hash.finalize()),
                expected["decoded_sha256"].as_str().unwrap()
            );
        }
    }
    #[test]
    fn hevc_sources_preview_and_prepare_leased_native_avc_without_helpers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/hevc");
        let directory = tempfile::tempdir().unwrap();
        let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/hevc/reference.json")).unwrap();
        for name in ["basic.mkv", "bframes.mp4", "hev1.mp4"] {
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
    fn hevc_decoded_planes_and_timestamps_match_independent_captures() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/hevc/reference.json")).unwrap();
        assert_eq!(cases.len(), 9);
        for case in cases {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/hevc")
                .join(case["file"].as_str().unwrap());
            let source = std::fs::read(path).unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(&source)),
                case["source_sha256"].as_str().unwrap()
            );
            let mut frames = crate::decode::Frames::open(Cursor::new(source)).unwrap();
            assert_eq!(frames.movie().codec, VideoCodec::Hevc);
            let mut hash = Sha256::new();
            let mut pts = Vec::new();
            let mut durations = Vec::new();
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
                durations.push(frame.duration);
                hash.update(&frame.pixels.y);
                hash.update(&frame.pixels.u);
                hash.update(&frame.pixels.v);
            }
            assert_eq!(serde_json::json!(pts), case["pts"], "{}", case["file"]);
            assert_eq!(
                serde_json::json!(durations),
                case["durations"],
                "{} durations",
                case["file"]
            );
            assert_eq!(
                format!("{:x}", hash.finalize()),
                case["decoded_sha256"].as_str().unwrap(),
                "{}",
                case["file"]
            );
        }
    }
    #[test]
    fn hevc_cfr_position_and_preview_match_27_independent_captures() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/hevc/reference.json")).unwrap();
        for case in cases {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/hevc")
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
                let mut frame_hashes = Vec::new();
                for pixels in frames {
                    let pixels = pixels.unwrap();
                    let mut frame_hash = Sha256::new();
                    for plane in [pixels.y, pixels.u, pixels.v] {
                        frame_hash.update(&plane);
                        size += plane.len();
                        hash.update(plane);
                    }
                    frame_hashes.push(format!("{:x}", frame_hash.finalize()));
                }
                assert_eq!(
                    serde_json::json!(frame_hashes),
                    case["prepared"][kind]["frame_sha256"],
                    "{} {kind}",
                    case["file"]
                );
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
}
