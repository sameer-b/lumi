//! Bounded AV1 main-profile IVF decoding using the safe Rust decoder API.
use crate::{
    decode::Frame,
    mp4_source::{MAX_SAMPLE_BYTES, Movie, Sample, VideoCodec},
    precision::{Pixels, TenFrame},
};
use rusty_av1d::{
    Rav1dError,
    rust_api::{Decoder, Picture, PixelLayout, PlanarImageComponent as Plane, Settings},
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
fn guarded<T>(action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(action))
        .map_err(|_| invalid("Malformed AV1 input caused a decoder failure."))?
}
/// Check bounded low-overhead OBUs before handing a packet to the decoder.
fn packet(bytes: &[u8]) -> io::Result<()> {
    obus(bytes, false)
}
fn obus(bytes: &[u8], configuration: bool) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > MAX_SAMPLE_BYTES as usize {
        return Err(invalid("AV1 packet exceeds its size bound."));
    }
    let mut at = 0;
    let mut count = 0;
    while at < bytes.len() {
        count += 1;
        if count > 4096 {
            return Err(invalid("Too many AV1 OBUs in one packet."));
        }
        let header = bytes[at];
        at += 1;
        if header & 0x81 != 0 || (configuration && header & 2 == 0) {
            return Err(invalid("Invalid AV1 low-overhead OBU header."));
        }
        let kind = (header >> 3) & 15;
        if !matches!(kind, 1..=8 | 15) || (configuration && !matches!(kind, 1 | 5)) {
            return Err(invalid("Reserved AV1 OBU type."));
        }
        if header & 4 != 0 {
            let extension = *bytes
                .get(at)
                .ok_or_else(|| invalid("Missing AV1 OBU extension."))?;
            at += 1;
            if extension != 0 {
                return Err(invalid("Layered AV1 input needs separate qualification."));
            }
        }
        let mut size = 0_u64;
        let mut complete = false;
        for index in 0..if header & 2 == 0 { 0 } else { 8 } {
            let byte = *bytes
                .get(at)
                .ok_or_else(|| invalid("Truncated AV1 OBU size."))?;
            at += 1;
            size |= u64::from(byte & 127) << (index * 7);
            if byte & 128 == 0 {
                complete = true;
                break;
            }
        }
        if header & 2 == 0 {
            size = u64::try_from(bytes.len() - at).map_err(invalid)?;
            complete = true;
        }
        if !complete {
            return Err(invalid("AV1 OBU size exceeds eight bytes."));
        }
        let length = usize::try_from(size).map_err(invalid)?;
        let end = at
            .checked_add(length)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| invalid("AV1 OBU exceeds its packet."))?;
        if kind == 1 && (length == 0 || bytes[at] >> 5 != 0) {
            return Err(invalid("Only AV1 main profile is qualified."));
        }
        at = end;
    }
    Ok(())
}
// AV1CodecConfigurationRecord: AOM AV1-ISOBMFF section 2.3.
pub(crate) fn config(bytes: &[u8]) -> io::Result<crate::mp4_source::DecoderParameters> {
    if !(4..=256 * 1024).contains(&bytes.len())
        || bytes[0] != 0x81
        || bytes[1] >> 5 != 0
        || bytes[2] & 0x3f != 0x0c
        || bytes[3] & 0xe0 != 0
        || (bytes[3] & 0x10 == 0 && bytes[3] & 15 != 0)
    {
        return Err(invalid(
            "Only bounded 8/10-bit 4:2:0 main-profile AV1 configuration is qualified.",
        ));
    }
    let data = &bytes[4..];
    if data.is_empty() {
        return Ok((0, Vec::new(), Vec::new()));
    }
    obus(data, true)?;
    Ok((0, vec![data.to_vec()], Vec::new()))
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
    if &header[..4] != b"DKIF" || word(4) != 0 || word(6) != 32 || &header[8..12] != b"AV01" {
        return Err(invalid("Only version-zero AV1 IVF is qualified."));
    }
    let (width, height, rate, scale, declared) =
        (word(12), word(14), integer(16), integer(20), integer(24));
    if rate == 0 || scale == 0 {
        return Err(invalid("Invalid AV1 IVF time base."));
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
            return Err(invalid("AV1 packet size exceeds its bound."));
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
        codec: VideoCodec::Av1,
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
    decoder: Decoder,
    index: usize,
    pending: bool,
    previous: Option<i64>,
    precision: Option<u8>,
    shown: usize,
    deadline: Instant,
    done: bool,
}
impl<R: Read + Seek> Frames<R> {
    pub(crate) fn open(mut source: R) -> io::Result<Self> {
        let movie = inspect(&mut source)?;
        Self::from_movie(source, movie)
    }
    pub(crate) fn from_movie(source: R, mut movie: Movie) -> io::Result<Self> {
        // A conservative 48 bytes per source pixel covers reference/work planes
        // within the same 256 MiB decode budget used by the other native codecs.
        if movie.codec != VideoCodec::Av1
            || movie.timescale == 0
            || movie.samples.is_empty()
            || movie.samples.len() > MAX_PACKETS
            || movie.width == 0
            || movie.height == 0
            || movie.width > 4096
            || movie.height > 2160
            || !movie.width.is_multiple_of(2)
            || !movie.height.is_multiple_of(2)
            || u64::from(movie.width) * u64::from(movie.height) * 48 > 256 * 1024 * 1024
            || movie
                .samples
                .windows(2)
                .any(|pair| pair[0].pts >= pair[1].pts)
        {
            return Err(invalid("Unsupported AV1 geometry, timing or packet count."));
        }
        if movie.samples.iter().any(|sample| sample.duration == 0) {
            let inferred = crate::rate_guess::duration(&movie.samples, movie.timescale);
            for sample in &mut movie.samples {
                if sample.duration == 0 {
                    sample.duration = inferred;
                }
            }
        }
        if movie.sequence_parameters.len() > 1 || !movie.picture_parameters.is_empty() {
            return Err(invalid("Invalid AV1 initialization parameters."));
        }
        let decoder = guarded(|| {
            let mut settings = Settings::new();
            settings.set_n_threads(1);
            settings.set_max_frame_delay(1);
            settings.set_frame_size_limit(u32::from(movie.width) * u32::from(movie.height));
            settings.set_apply_grain(true);
            settings.set_all_layers(false);
            let mut decoder = Decoder::with_settings(&settings).map_err(invalid)?;
            for data in &movie.sequence_parameters {
                if data.len() > 256 * 1024 {
                    return Err(invalid("AV1 initialization exceeds its bound."));
                }
                obus(data, true)?;
                decoder
                    .send_data(data.clone().into_boxed_slice(), None, None, None)
                    .map_err(invalid)?;
            }
            Ok(decoder)
        })?;
        Ok(Self {
            source,
            movie,
            decoder,
            index: 0,
            pending: false,
            previous: None,
            precision: None,
            shown: 0,
            deadline: Instant::now() + Duration::from_secs(600),
            done: false,
        })
    }
    pub(crate) fn movie(&self) -> &Movie {
        &self.movie
    }
    fn output(&mut self, picture: &Picture) -> io::Result<Option<Frame<Pixels>>> {
        let depth = picture
            .bits_per_component()
            .ok_or_else(|| invalid("AV1 output has no sample precision."))?
            .0;
        if picture.width() != u32::from(self.movie.width)
            || picture.height() != u32::from(self.movie.height)
            || !matches!(depth, 8 | 10)
            || self.precision.is_some_and(|previous| previous != depth)
            || picture.pixel_layout() != PixelLayout::I420
        {
            return Err(invalid("AV1 decoder output dimensions or format changed."));
        }
        self.precision = Some(depth);
        let pts = picture
            .timestamp()
            .ok_or_else(|| invalid("AV1 output lacks a timestamp."))?;
        if self.previous.is_some_and(|previous| previous >= pts) {
            return Err(invalid("AV1 output presentation order changed."));
        }
        let index = self.movie.samples[..self.index]
            .binary_search_by_key(&pts, |sample| sample.pts)
            .map_err(|_| invalid("AV1 output lacks a source packet."))?;
        self.previous = Some(pts);
        self.shown += 1;
        let sample = &self.movie.samples[index];
        if !sample.visible || pts < 0 || self.movie.presentation_end.is_some_and(|end| pts >= end) {
            return Ok(None);
        }
        Ok(Some(Frame {
            pixels: pixels(picture)?,
            pts,
            duration: sample.duration,
            timescale: self.movie.timescale,
        }))
    }
    fn frame(&mut self) -> io::Result<Option<Frame<Pixels>>> {
        // Each packet may contain hidden updates, but progress must be bounded.
        let mut attempts = 0_usize;
        loop {
            attempts += 1;
            if attempts > MAX_PACKETS + 4096 || Instant::now() > self.deadline {
                return Err(invalid("AV1 decode exceeded its progress or time bound."));
            }
            match guarded(|| {
                self.decoder.get_picture().map_err(|error| {
                    if error == Rav1dError::TryAgain {
                        io::Error::from(io::ErrorKind::WouldBlock)
                    } else {
                        invalid(error)
                    }
                })
            }) {
                Ok(picture) => {
                    if let Some(frame) = guarded(|| self.output(&picture))? {
                        return Ok(Some(frame));
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => (),
                Err(error) => return Err(error),
            }
            let result = if self.pending {
                guarded(|| self.decoder.send_pending_data().map_err(codec_error))
            } else if let Some(sample) = self.movie.samples.get(self.index) {
                if sample.size == 0 || sample.size > MAX_SAMPLE_BYTES {
                    return Err(invalid("AV1 sample exceeds its bound."));
                }
                self.source.seek(SeekFrom::Start(sample.offset))?;
                let mut bytes = vec![0; usize::try_from(sample.size).map_err(invalid)?];
                self.source.read_exact(&mut bytes)?;
                packet(&bytes)?;
                self.index += 1;
                guarded(|| {
                    self.decoder
                        .send_data(
                            bytes.into_boxed_slice(),
                            Some(i64::try_from(sample.offset).map_err(invalid)?),
                            Some(sample.pts),
                            Some(i64::from(sample.duration)),
                        )
                        .map_err(codec_error)
                })
            } else {
                if self.shown == 0 {
                    return Err(invalid("AV1 source has no displayed frames."));
                }
                return Ok(None);
            };
            self.pending = match result {
                Ok(()) => false,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => true,
                Err(error) => return Err(error),
            };
        }
    }
}
fn codec_error(error: Rav1dError) -> io::Error {
    if error == Rav1dError::TryAgain {
        io::Error::from(io::ErrorKind::WouldBlock)
    } else {
        invalid(error)
    }
}
fn pixels(picture: &Picture) -> io::Result<Pixels> {
    if picture
        .bits_per_component()
        .is_some_and(|depth| depth.0 == 8)
    {
        return eight_pixels(picture).map(Pixels::Eight);
    }
    let width = usize::try_from(picture.width()).map_err(invalid)?;
    let height = usize::try_from(picture.height()).map_err(invalid)?;
    let plane = |component, divisor: usize| -> io::Result<Vec<u16>> {
        let width = width / divisor;
        let height = height / divisor;
        let stride = usize::try_from(picture.stride(component)).map_err(invalid)?;
        if stride
            < width
                .checked_mul(2)
                .ok_or_else(|| invalid("AV1 ten-bit width overflow."))?
        {
            return Err(invalid("AV1 ten-bit stride is too short."));
        }
        let data = picture.plane(component);
        let mut output = Vec::with_capacity(width * height);
        for row in 0..height {
            let start = row
                .checked_mul(stride)
                .ok_or_else(|| invalid("AV1 ten-bit stride overflow."))?;
            let end = start
                .checked_add(
                    width
                        .checked_mul(2)
                        .ok_or_else(|| invalid("AV1 ten-bit row overflow."))?,
                )
                .ok_or_else(|| invalid("AV1 ten-bit extent overflow."))?;
            for bytes in data
                .get(start..end)
                .ok_or_else(|| invalid("AV1 ten-bit plane is truncated."))?
                .as_chunks::<2>()
                .0
            {
                let value = u16::from_ne_bytes(*bytes);
                if value > 1023 {
                    return Err(invalid("AV1 ten-bit sample exceeds its precision."));
                }
                output.push(value);
            }
        }
        Ok(output)
    };
    Ok(Pixels::Ten(TenFrame {
        width,
        height,
        y: plane(Plane::Y, 1)?,
        u: plane(Plane::U, 2)?,
        v: plane(Plane::V, 2)?,
    }))
}
fn eight_pixels(picture: &Picture) -> io::Result<YuvFrame> {
    let width = usize::try_from(picture.width()).map_err(invalid)?;
    let height = usize::try_from(picture.height()).map_err(invalid)?;
    let plane = |component, divisor: usize| -> io::Result<Vec<u8>> {
        let width = width / divisor;
        let height = height / divisor;
        let stride = usize::try_from(picture.stride(component)).map_err(invalid)?;
        if stride < width {
            return Err(invalid("AV1 eight-bit stride is too short."));
        }
        let data = picture.plane(component);
        let mut output = Vec::with_capacity(width * height);
        for row in 0..height {
            let start = row
                .checked_mul(stride)
                .ok_or_else(|| invalid("AV1 stride overflow."))?;
            output.extend_from_slice(
                data.get(
                    start
                        ..start
                            .checked_add(width)
                            .ok_or_else(|| invalid("AV1 row overflow."))?,
                )
                .ok_or_else(|| invalid("AV1 plane is truncated."))?,
            );
        }
        Ok(output)
    };
    Ok(YuvFrame {
        width,
        height,
        y: plane(Plane::Y, 1)?,
        u: plane(Plane::U, 2)?,
        v: plane(Plane::V, 2)?,
    })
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
    fn av1_decoded_planes_and_timestamps_match_independent_captures() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/av1/reference.json")).unwrap();
        assert_eq!(cases.len(), 20);
        for case in cases {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/av1")
                .join(case["file"].as_str().unwrap());
            let source = std::fs::read(path).unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(&source)),
                case["source_sha256"].as_str().unwrap()
            );
            let mut frames = crate::decode::Frames::open(Cursor::new(source)).unwrap();
            assert_eq!(frames.movie().codec, VideoCodec::Av1);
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
    fn av1_preparation_matches_80_independent_captures() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/av1/reference.json")).unwrap();
        for case in cases {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/av1")
                .join(case["file"].as_str().unwrap());
            let input = std::fs::read(path).unwrap();
            let width = u16::try_from(case["width"].as_u64().unwrap()).unwrap();
            let height = u16::try_from(case["height"].as_u64().unwrap()).unwrap();
            for kind in ["cfr", "position", "preview", "scaled"] {
                let frames: Box<dyn Iterator<Item = io::Result<YuvFrame>> + '_> = match kind {
                    "scaled" => Box::new(
                        crate::transcode::Prepared::open(Cursor::new(&input), 32, 48, 90).unwrap(),
                    ),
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
    fn av1_sources_preview_and_prepare_leased_native_avc_without_helpers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/av1");
        let directory = tempfile::tempdir().unwrap();
        let cache = crate::cache::ConversionCache::new(directory.path().join("cache"));
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/av1/reference.json")).unwrap();
        for name in ["basic.webm", "altref.ivf", "grain.mp4"] {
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
    fn obu_and_container_limits_fail_before_unbounded_work() {
        for bytes in [
            vec![],
            vec![0x80],
            vec![0x88, 0],
            vec![0x0a, 0x80],
            vec![0x0a, 2, 0],
            vec![0x0e, 1, 1, 0],
            vec![0x0a, 1, 0x20],
            vec![0x4a, 0],
        ] {
            assert!(packet(&bytes).is_err(), "{bytes:?}");
        }
        assert!(packet(&[0x12, 0]).is_ok());
        assert!(packet(&[0x7a, 1, 0]).is_ok());
        let too_many = [0x12, 0].repeat(4097);
        assert!(packet(&too_many).is_err());
        let source = include_bytes!("../fixtures/av1/basic.ivf");
        for (at, value) in [
            (4, 1),
            (6, 31),
            (8, b'X'),
            (12, 0),
            (13, 0),
            (16, 0),
            (20, 0),
            (24, 255),
        ] {
            let mut bytes = source.to_vec();
            // Clear the complete little-endian field before setting its bad value.
            let width = if matches!(at, 4 | 6 | 12 | 13) {
                2
            } else if at == 8 {
                1
            } else {
                4
            };
            bytes[at..at + width].fill(0);
            bytes[at] = value;
            if at == 13 {
                bytes[12..14].copy_from_slice(&65534_u16.to_le_bytes());
            }
            assert!(Frames::open(Cursor::new(bytes)).is_err(), "field {at}");
        }
        for length in [0, 31, 33, 43, source.len() - 1] {
            assert!(
                Frames::open(Cursor::new(&source[..length])).is_err(),
                "length {length}"
            );
        }
    }
    #[test]
    fn configuration_and_unqualified_formats_fail_cleanly() {
        let valid = [0x81, 0, 0x0c, 0];
        assert!(config(&valid).is_ok());
        assert!(config(&[0x81, 0, 0x4c, 0]).is_ok());
        for length in 0..4 {
            assert!(config(&valid[..length]).is_err());
        }
        for (at, value) in [
            (0, 1),
            (0, 0x82),
            (1, 0x20),
            (2, 0x1c),
            (2, 0),
            (2, 0x0d),
            (3, 0x20),
            (3, 1),
        ] {
            let mut bytes = valid;
            bytes[at] = value;
            assert!(config(&bytes).is_err(), "{bytes:?}");
        }
        let mut bytes = valid.to_vec();
        bytes.extend_from_slice(&[0x32, 0]);
        assert!(config(&bytes).is_err());
        assert!(config(&vec![0; 256 * 1024 + 1]).is_err());
        for source in [
            include_bytes!("../fixtures/av1/rejected/main10.ivf").as_slice(),
            include_bytes!("../fixtures/av1/rejected/monochrome.ivf").as_slice(),
        ] {
            let mut frames = Frames::open(Cursor::new(source)).unwrap();
            assert!(frames.next().unwrap().is_err());
            assert!(frames.next().is_none());
        }
        let source = include_bytes!("../fixtures/av1/basic.ivf");
        let mut smaller = source.to_vec();
        smaller[12..16].copy_from_slice(&[16, 0, 16, 0]);
        let mut frames = Frames::open(Cursor::new(smaller)).unwrap();
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
    }
    #[test]
    fn late_packet_errors_and_deadlines_are_reported_once() {
        let source = include_bytes!("../fixtures/av1/basic.ivf");
        let mut bytes = source.to_vec();
        bytes[44] |= 0x80;
        let mut frames = Frames::open(Cursor::new(bytes)).unwrap();
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
        let mut frames = Frames::open(Cursor::new(source)).unwrap();
        frames.deadline = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
    }
    #[test]
    fn changing_stream_precision_latches_before_mixed_frame_preparation() {
        let eight = include_bytes!("../fixtures/av1/basic.ivf");
        let ten = include_bytes!("../fixtures/av1-main10/basic.ivf");
        let mut source = eight[..32].to_vec();
        source[24..28].copy_from_slice(&2_u32.to_le_bytes());
        for (pts, bytes) in [eight.as_slice(), ten.as_slice()].into_iter().enumerate() {
            let length = u32::from_le_bytes(bytes[32..36].try_into().unwrap()) as usize;
            source.extend_from_slice(&u32::try_from(length).unwrap().to_le_bytes());
            source.extend_from_slice(&u64::try_from(pts).unwrap().to_le_bytes());
            source.extend_from_slice(&bytes[44..44 + length]);
        }
        let mut frames = Frames::open(Cursor::new(source)).unwrap();
        assert!(matches!(
            frames.next_native().unwrap().unwrap().pixels,
            Pixels::Eight(_)
        ));
        assert!(frames.next_native().unwrap().is_err());
        assert!(frames.next_native().is_none());
    }
}
