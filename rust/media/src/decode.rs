//! Streaming AVC decode with container presentation order and bounded reordering.

use crate::mp4_source::{self, Movie, Sample};
use rusty_h264_common::{YuvFrame, nal::emulation_unprevent};
use rusty_h264_decoder::{Decoder, Pps, Sps};
use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

const MAX_REORDER_BYTES: usize = 64 * 1024 * 1024;
const MAX_SOURCE_PIXELS: usize = 4096 * 2160;
const MAX_DECODE_ESTIMATE: usize = 256 * 1024 * 1024;

pub struct Frame<P = YuvFrame> {
    pub pixels: P,
    pub pts: i64,
    pub duration: u32,
    pub timescale: u32,
}
impl<P> Frame<P> {
    pub(crate) fn try_map<T>(self, map: impl FnOnce(P) -> io::Result<T>) -> io::Result<Frame<T>> {
        Ok(Frame {
            pixels: map(self.pixels)?,
            pts: self.pts,
            duration: self.duration,
            timescale: self.timescale,
        })
    }
}
/// Internal decoder view that never quantizes high-bit-depth source planes.
pub(crate) struct PrecisionFrames<R> {
    inner: Frames<R>,
}
impl<R: Read + Seek> PrecisionFrames<R> {
    pub(crate) fn open(source: R) -> io::Result<Self> {
        Ok(Self {
            inner: Frames::open(source)?,
        })
    }
    pub(crate) fn movie(&self) -> &Movie {
        self.inner.movie()
    }
    pub(crate) fn chroma_plane(&self) -> lumi_resample::VideoPlane {
        self.inner.chroma_plane()
    }
    pub(crate) fn cfr_origin(&self) -> Option<(i64, u32)> {
        self.inner.cfr_origin()
    }
    pub(crate) fn full_range(&self) -> bool {
        self.inner.full_range()
    }
    pub(crate) fn centered_signal(&self) -> bool {
        self.inner.centered_signal()
    }
    pub(crate) fn explicit_signal(&self) -> bool {
        self.inner.explicit_signal()
    }
}
impl<R: Read + Seek> Iterator for PrecisionFrames<R> {
    type Item = io::Result<Frame<crate::precision::Pixels>>;
    fn next(&mut self) -> Option<Self::Item> {
        if let Driver::Av1(frames) = &mut self.inner.driver {
            frames.next_native()
        } else if let Driver::Mjpeg(frames) = &mut self.inner.driver {
            frames.next_native()
        } else if let Driver::Hevc(frames) = &mut self.inner.driver {
            frames.next_native()
        } else {
            self.inner.next().map(|frame| {
                frame.and_then(|frame| {
                    frame.try_map(|pixels| Ok(crate::precision::Pixels::Eight(pixels)))
                })
            })
        }
    }
}
/// Incremental native decoder, dispatched by a bounded container signature.
pub struct Frames<R> {
    driver: Driver<R>,
}
enum Driver<R> {
    Mpeg4(Box<crate::mpeg4::Frames<R>>),
    Mjpeg(Box<crate::mjpeg::Frames<R>>),
    Av1(Box<crate::av1::Frames<R>>),
    Avc(Box<AvcFrames<R>>),
    Vp8(Box<crate::vp8::Frames<R>>),
    Vp9(Box<crate::vp9::Frames<R>>),
    Hevc(Box<crate::hevc::Frames<R>>),
}
impl<R: Read + Seek> Frames<R> {
    /// # Errors
    /// Rejects unsupported containers, codecs, timing and resource limits.
    pub fn open(mut source: R) -> io::Result<Self> {
        let mut signature = [0; 12];
        source.read_exact(&mut signature)?;
        source.seek(SeekFrom::Start(0))?;
        let driver = if &signature[..4] == b"DKIF" && &signature[8..12] == b"AV01" {
            Driver::Av1(Box::new(crate::av1::Frames::open(source)?))
        } else if &signature[..4] == b"DKIF" && &signature[8..12] == b"VP90" {
            Driver::Vp9(Box::new(crate::vp9::Frames::open(source)?))
        } else if &signature[..4] == b"DKIF" {
            Driver::Vp8(Box::new(crate::vp8::Frames::open(source)?))
        } else {
            let movie = if signature[..4] == [0x1a, 0x45, 0xdf, 0xa3] {
                crate::matroska::inspect(&mut source)?
            } else if &signature[..4] == b"RIFF" && &signature[8..12] == b"AVI " {
                crate::avi::inspect(&mut source)?
            } else {
                mp4_source::inspect(&mut source)?
            };
            match movie.codec {
                mp4_source::VideoCodec::Mpeg4 => {
                    Driver::Mpeg4(Box::new(crate::mpeg4::Frames::from_movie(source, movie)?))
                }
                mp4_source::VideoCodec::Mjpeg => {
                    Driver::Mjpeg(Box::new(crate::mjpeg::Frames::from_movie(source, movie)?))
                }
                mp4_source::VideoCodec::Av1 => {
                    Driver::Av1(Box::new(crate::av1::Frames::from_movie(source, movie)?))
                }
                mp4_source::VideoCodec::Avc => {
                    Driver::Avc(Box::new(AvcFrames::from_movie(source, movie)?))
                }
                mp4_source::VideoCodec::Vp8 => {
                    Driver::Vp8(Box::new(crate::vp8::Frames::from_movie(source, movie)?))
                }
                mp4_source::VideoCodec::Vp9 => {
                    Driver::Vp9(Box::new(crate::vp9::Frames::from_movie(source, movie)?))
                }
                mp4_source::VideoCodec::Hevc => {
                    Driver::Hevc(Box::new(crate::hevc::Frames::from_movie(source, movie)?))
                }
            }
        };
        Ok(Self { driver })
    }
    pub(crate) fn cfr_origin(&self) -> Option<(i64, u32)> {
        (matches!(&self.driver, Driver::Mpeg4(_))
            && self.movie().container == mp4_source::Container::Avi)
            .then_some((0, self.movie().timescale))
    }
    pub(crate) fn full_range(&self) -> bool {
        match &self.driver {
            Driver::Mjpeg(_) => true,
            Driver::Avc(_) => self
                .movie()
                .sequence_parameters
                .iter()
                .any(|nal| crate::color::signal(nal).is_some_and(|signal| signal.full_range)),
            _ => false,
        }
    }
    pub(crate) fn centered_signal(&self) -> bool {
        match &self.driver {
            Driver::Mjpeg(_) => true,
            Driver::Avc(_) => self
                .movie()
                .sequence_parameters
                .iter()
                .any(|nal| crate::color::signal(nal).is_some_and(|signal| signal.centered)),
            _ => false,
        }
    }
    pub(crate) fn explicit_signal(&self) -> bool {
        match &self.driver {
            Driver::Mjpeg(_) => true,
            Driver::Avc(_) => self
                .movie()
                .sequence_parameters
                .iter()
                .any(|nal| crate::color::signal(nal).is_some_and(|signal| signal.present)),
            _ => false,
        }
    }
    // Qualified codec defaults; explicit chroma-location metadata remains a parity gate.
    pub(crate) fn chroma_plane(&self) -> lumi_resample::VideoPlane {
        match &self.driver {
            Driver::Mjpeg(_) => lumi_resample::VideoPlane::ChromaCenter,
            Driver::Avc(_)
                if self
                    .movie()
                    .sequence_parameters
                    .iter()
                    .any(|nal| crate::color::signal(nal).is_some_and(|signal| signal.centered)) =>
            {
                lumi_resample::VideoPlane::ChromaCenter
            }
            Driver::Mpeg4(_) | Driver::Avc(_) | Driver::Hevc(_) => {
                lumi_resample::VideoPlane::ChromaLeft
            }
            Driver::Av1(_) | Driver::Vp8(_) | Driver::Vp9(_) => {
                lumi_resample::VideoPlane::ChromaCenter
            }
        }
    }
    #[must_use]
    pub fn movie(&self) -> &Movie {
        match &self.driver {
            Driver::Mpeg4(frames) => frames.movie(),
            Driver::Mjpeg(frames) => frames.movie(),
            Driver::Av1(frames) => frames.movie(),
            Driver::Avc(frames) => frames.movie(),
            Driver::Vp8(frames) => frames.movie(),
            Driver::Vp9(frames) => frames.movie(),
            Driver::Hevc(frames) => frames.movie(),
        }
    }
}
impl<R: Read + Seek> Iterator for Frames<R> {
    type Item = io::Result<Frame>;
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.driver {
            Driver::Mpeg4(frames) => frames.next(),
            Driver::Mjpeg(frames) => frames.next(),
            Driver::Av1(frames) => frames.next(),
            Driver::Avc(frames) => frames.next(),
            Driver::Vp8(frames) => frames.next(),
            Driver::Vp9(frames) => frames.next(),
            Driver::Hevc(frames) => frames.next(),
        }
    }
}

struct AvcFrames<R> {
    source: R,
    movie: Movie,
    decoder: Decoder,
    order: Vec<usize>,
    decoded: usize,
    displayed: usize,
    reorder: BTreeMap<usize, YuvFrame>,
    reorder_bytes: usize,
    deadline: Instant,
    done: bool,
}

impl<R: Read + Seek> AvcFrames<R> {
    /// Inspect and prime a decoder without decoding the complete source movie.
    ///
    /// # Errors
    /// Returns container, AVC parameter, memory-bound, or unsupported-input errors.
    fn from_movie(source: R, mut movie: Movie) -> io::Result<Self> {
        let mut decoder = Decoder::new();
        let mut dimensions = None;
        for nal in movie
            .sequence_parameters
            .iter()
            .chain(&movie.picture_parameters)
        {
            let shape = validate_nal(nal)?;
            if let Some(shape) = shape {
                if dimensions.is_some_and(|old| old != shape) {
                    return Err(invalid("Changing AVC dimensions are not yet qualified."));
                }
                dimensions = Some(shape);
            }
            guarded(|| decoder.decode(&annex_b(nal)))?;
        }
        let (width, height) =
            dimensions.ok_or_else(|| invalid("Video has no supported sequence parameters."))?;
        movie.width = u16::try_from(width).map_err(invalid)?;
        movie.height = u16::try_from(height).map_err(invalid)?;
        let mut order: Vec<_> = (0..movie.samples.len())
            .filter(|&index| presented(&movie, index))
            .collect();
        order.sort_by_key(|&index| (movie.samples[index].pts, index));
        Ok(Self {
            source,
            movie,
            decoder,
            order,
            decoded: 0,
            displayed: 0,
            reorder: BTreeMap::new(),
            reorder_bytes: 0,
            deadline: Instant::now() + Duration::from_secs(600),
            done: false,
        })
    }

    #[must_use]
    pub fn movie(&self) -> &Movie {
        &self.movie
    }

    fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        let Some(&wanted) = self.order.get(self.displayed) else {
            return Ok(None);
        };
        while !self.reorder.contains_key(&wanted) {
            if Instant::now() >= self.deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Video decoding exceeded 600 seconds.",
                ));
            }
            let sample = self
                .movie
                .samples
                .get(self.decoded)
                .ok_or_else(|| invalid("Video decode ended before the next display frame."))?;
            let bytes = access_unit(
                &mut self.source,
                sample,
                self.movie.length_size,
                (
                    usize::from(self.movie.width),
                    usize::from(self.movie.height),
                ),
            )?;
            let frame = guarded(|| self.decoder.decode(&bytes))?
                .ok_or_else(|| invalid("Video sample did not produce a complete picture."))?;
            if frame.width != usize::from(self.movie.width)
                || frame.height != usize::from(self.movie.height)
                || !frame.is_valid()
            {
                return Err(invalid("Decoded picture dimensions or planes changed."));
            }
            if !presented(&self.movie, self.decoded) {
                self.decoded += 1;
                continue;
            }
            let size = frame.y.len() + frame.u.len() + frame.v.len();
            if self.reorder.len() >= 32
                || self
                    .reorder_bytes
                    .checked_add(size)
                    .is_none_or(|size| size > MAX_REORDER_BYTES)
            {
                return Err(invalid(
                    "Video exceeds the bounded presentation-reorder buffer.",
                ));
            }
            self.reorder_bytes += size;
            self.reorder.insert(self.decoded, frame);
            self.decoded += 1;
        }
        let pixels = self
            .reorder
            .remove(&wanted)
            .ok_or_else(|| invalid("Display frame is unavailable."))?;
        self.reorder_bytes -= pixels.y.len() + pixels.u.len() + pixels.v.len();
        self.displayed += 1;
        let sample = &self.movie.samples[wanted];
        let next = self
            .order
            .get(self.displayed)
            .map(|&index| self.movie.samples[index].pts);
        let end = next.or(self.movie.presentation_end).map_or_else(
            || {
                sample
                    .pts
                    .checked_add(i64::from(sample.duration))
                    .ok_or_else(|| invalid("Display duration overflows."))
            },
            Ok,
        )?;
        let duration = u32::try_from(end - sample.pts).map_err(invalid)?;
        Ok(Some(Frame {
            pixels,
            pts: sample.pts,
            duration,
            timescale: self.movie.timescale,
        }))
    }
}

fn presented(movie: &Movie, index: usize) -> bool {
    let sample = &movie.samples[index];
    sample.pts >= 0 && movie.presentation_end.is_none_or(|end| sample.pts < end)
}

impl<R: Read + Seek> Iterator for AvcFrames<R> {
    type Item = io::Result<Frame>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.next_frame() {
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

fn access_unit<R: Read + Seek>(
    source: &mut R,
    sample: &Sample,
    length_size: u8,
    dimensions: (usize, usize),
) -> io::Result<Vec<u8>> {
    source.seek(SeekFrom::Start(sample.offset))?;
    let mut bytes = vec![0; usize::try_from(sample.size).map_err(invalid)?];
    source.read_exact(&mut bytes)?;
    let mut rest = bytes.as_slice();
    let mut output = Vec::with_capacity(bytes.len());
    let mut count = 0;
    while !rest.is_empty() {
        count += 1;
        if count > 4096 {
            return Err(invalid("Video picture exceeds its NAL count limit."));
        }
        let header = rest
            .get(..usize::from(length_size))
            .ok_or_else(|| invalid("Truncated video NAL length."))?;
        let length = header
            .iter()
            .fold(0_usize, |value, &byte| (value << 8) | usize::from(byte));
        let end = usize::from(length_size)
            .checked_add(length)
            .ok_or_else(|| invalid("NAL length overflows."))?;
        let nal = rest
            .get(usize::from(length_size)..end)
            .filter(|nal| !nal.is_empty())
            .ok_or_else(|| invalid("Video NAL is empty or truncated."))?;
        if validate_nal(nal)?.is_some_and(|shape| shape != dimensions) {
            return Err(invalid("Changing video dimensions are not yet qualified."));
        }
        output.extend_from_slice(&[0, 0, 0, 1]);
        output.extend_from_slice(nal);
        rest = &rest[end..];
    }
    Ok(output)
}

fn annex_b(nal: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(nal.len() + 4);
    bytes.extend_from_slice(&[0, 0, 0, 1]);
    bytes.extend_from_slice(nal);
    bytes
}

fn validate_nal(nal: &[u8]) -> io::Result<Option<(usize, usize)>> {
    let header = *nal.first().ok_or_else(|| invalid("Empty AVC NAL."))?;
    if header & 0x80 != 0 {
        return Err(invalid("AVC forbidden bit is set."));
    }
    match header & 31 {
        7 => {
            let rbsp = emulation_unprevent(&nal[1..]);
            let sps = guarded(|| Sps::parse(&rbsp))?;
            let width = sps
                .pic_width_in_mbs
                .checked_mul(16)
                .ok_or_else(|| invalid("Coded width overflows."))?;
            let height = sps
                .pic_height_in_mbs
                .checked_mul(16)
                .ok_or_else(|| invalid("Coded height overflows."))?;
            let pixels = width
                .checked_mul(height)
                .filter(|value| *value <= MAX_SOURCE_PIXELS)
                .ok_or_else(|| invalid("Video exceeds supported source dimensions."))?;
            if sps.seq_parameter_set_id > 31
                || sps.max_num_ref_frames > 16
                || sps.gaps_in_frame_num_allowed
            {
                return Err(invalid(
                    "AVC reference configuration is outside the qualified bounds.",
                ));
            }
            let memory = pixels
                .checked_mul(usize::try_from(sps.max_num_ref_frames).map_err(invalid)? + 3)
                .and_then(|size| size.checked_mul(12));
            if memory.is_none_or(|size| size > MAX_DECODE_ESTIMATE) {
                return Err(invalid(
                    "AVC reference-frame memory exceeds the native decode bound.",
                ));
            }
            let horizontal = (u64::from(sps.frame_crop_left) + u64::from(sps.frame_crop_right)) * 2;
            let vertical = (u64::from(sps.frame_crop_top) + u64::from(sps.frame_crop_bottom))
                * u64::try_from(sps.crop_unit_y()).map_err(invalid)?;
            let width = width
                .checked_sub(usize::try_from(horizontal).map_err(invalid)?)
                .ok_or_else(|| invalid("Invalid horizontal video crop."))?;
            let height = height
                .checked_sub(usize::try_from(vertical).map_err(invalid)?)
                .ok_or_else(|| invalid("Invalid vertical video crop."))?;
            if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
                return Err(invalid("Video crop does not describe an even I420 frame."));
            }
            Ok(Some((width, height)))
        }
        8 => {
            let rbsp = emulation_unprevent(&nal[1..]);
            let pps = guarded(|| Pps::parse(&rbsp))?;
            if pps.pic_parameter_set_id > 255 || pps.seq_parameter_set_id > 31 {
                return Err(invalid("AVC picture parameters exceed their ID bounds."));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn guarded<T, E: std::fmt::Display>(decode: impl FnOnce() -> Result<T, E>) -> io::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(decode))
        .map_err(|_| invalid("Native AVC decoder rejected malformed input."))?
        .map_err(invalid)
}
fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn truncated_and_invalid_length_prefixed_samples_fail_without_partial_frames() {
        let input = include_bytes!("../fixtures/avc-bframes.mp4");
        for length in [0, 4, 8, 16, input.len() / 2, input.len() - 1] {
            assert!(Frames::open(Cursor::new(&input[..length])).is_err());
        }
        let mut bytes = input.to_vec();
        let movie = mp4_source::inspect(&mut Cursor::new(&bytes)).unwrap();
        let offset = usize::try_from(movie.samples[0].offset).unwrap();
        bytes[offset..offset + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        let mut frames = Frames::open(Cursor::new(bytes)).unwrap();
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
        assert!(validate_nal(&[0x87]).is_err());
        assert!(validate_nal(&[0x67]).is_err());
    }
    #[test]
    fn high_profile_b_frames_match_independent_decoder_in_display_order() {
        let input = include_bytes!("../fixtures/avc-bframes.mp4");
        let reference = include_bytes!("../fixtures/avc-bframes.i420");
        let frames = Frames::open(Cursor::new(input)).unwrap();
        let timescale = frames.movie().timescale;
        let mut actual = Vec::new();
        let mut count = 0;
        for frame in frames {
            let frame = frame.unwrap();
            assert_eq!(frame.pts * 12, count * i64::from(timescale));
            actual.extend_from_slice(&frame.pixels.y);
            actual.extend_from_slice(&frame.pixels.u);
            actual.extend_from_slice(&frame.pixels.v);
            count += 1;
        }
        assert_eq!(count, 12);
        assert_eq!(actual.as_slice(), reference);
    }
    #[test]
    fn presentation_edit_discards_preroll_and_frames_past_its_end() {
        let frames =
            Frames::open(Cursor::new(include_bytes!("../fixtures/avc-edited.mp4"))).unwrap();
        let end = frames.movie().presentation_end.unwrap();
        let decoded: Vec<_> = frames.map(Result::unwrap).collect();
        assert_eq!(decoded.len(), 8);
        assert_eq!(decoded[0].pts, 0);
        let mut actual = Vec::new();
        for frame in decoded {
            assert!(frame.pts >= 0 && frame.pts < end);
            actual.extend_from_slice(&frame.pixels.y);
            actual.extend_from_slice(&frame.pixels.u);
            actual.extend_from_slice(&frame.pixels.v);
        }
        assert_eq!(
            actual.as_slice(),
            include_bytes!("../fixtures/avc-edited.i420")
        );
    }
    #[test]
    fn native_mp4_decodes_incrementally_with_container_timestamps() {
        let mut expected = YuvFrame::black(16, 32);
        expected.y.fill(50);
        expected.u.fill(90);
        expected.v.fill(160);
        let input = crate::video::encode_mp4(
            Cursor::new(Vec::new()),
            (0..4).map(|_| Ok(expected.clone())),
            16,
            32,
        )
        .unwrap()
        .into_inner();
        let frames = Frames::open(Cursor::new(input)).unwrap();
        assert_eq!(frames.movie().samples.len(), 4);
        for (index, frame) in frames.enumerate() {
            let frame = frame.unwrap();
            assert_eq!(frame.pts, i64::try_from(index).unwrap());
            assert_eq!(frame.timescale, 24);
            assert_eq!((frame.pixels.width, frame.pixels.height), (16, 32));
        }
    }
}
