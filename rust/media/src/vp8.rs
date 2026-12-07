//! Bounded IVF indexing and incremental native VP8 decoding.
use crate::{
    decode::Frame,
    mp4_source::{MAX_SAMPLE_BYTES, Movie, Sample, VideoCodec},
};
use rusty_h264_common::YuvFrame;
use std::{
    io::{self, Read, Seek, SeekFrom},
    time::{Duration, Instant},
};
pub(crate) const MAX_PACKETS: usize = 200_000;
fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}
fn shape(info: vp8_decoder::FrameInfo, width: u16, height: u16) -> io::Result<()> {
    if let Some(d) = info.dimensions
        && ((d.width, d.height) != (width, height)
            || d.horizontal_scale != 0
            || d.vertical_scale != 0)
    {
        return Err(invalid(
            "Changing or display-scaled VP8 dimensions are not qualified.",
        ));
    }
    Ok(())
}
struct Header {
    length: u64,
    width: u16,
    height: u16,
    rate: u32,
    scale: u32,
    declared: u32,
}
fn header<R: Read + Seek>(source: &mut R) -> io::Result<Header> {
    let length = source.seek(SeekFrom::End(0))?;
    if !(32..=512 * 1024 * 1024).contains(&length) {
        return Err(invalid("IVF input must fit 512 MiB."));
    }
    source.seek(SeekFrom::Start(0))?;
    let mut header = [0; 32];
    source.read_exact(&mut header)?;
    let word = |at| u16::from_le_bytes([header[at], header[at + 1]]);
    let integer = |at| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
    if &header[..4] != b"DKIF" || word(4) != 0 || word(6) != 32 || &header[8..12] != b"VP80" {
        return Err(invalid("Only version-zero VP8 IVF input is qualified."));
    }
    let (width, height) = (word(12), word(14));
    let rate = integer(16);
    let scale = integer(20);
    let declared = integer(24);
    if width == 0
        || height == 0
        || width > 4096
        || height > 2160
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
        || rate == 0
        || scale == 0
    {
        return Err(invalid("Unsupported VP8 geometry or IVF time base."));
    }
    if declared != u32::MAX && usize::try_from(declared).map_err(invalid)? > MAX_PACKETS {
        return Err(invalid(
            "IVF declared packet count exceeds its metadata bound.",
        ));
    }
    Ok(Header {
        length,
        width,
        height,
        rate,
        scale,
        declared,
    })
}
fn inspect<R: Read + Seek>(source: &mut R) -> io::Result<(Movie, Vec<bool>)> {
    let Header {
        length,
        width,
        height,
        rate,
        scale,
        declared,
    } = header(source)?;
    let mut samples: Vec<Sample> = Vec::new();
    let mut shown = Vec::new();
    let mut visible: Vec<usize> = Vec::new();
    let mut at = 32;
    while at < length {
        if samples.len() >= MAX_PACKETS || length - at < 12 {
            return Err(invalid("IVF packet count or header exceeds its bound."));
        }
        source.seek(SeekFrom::Start(at))?;
        let mut packet = [0; 12];
        source.read_exact(&mut packet)?;
        let size = u32::from_le_bytes(packet[..4].try_into().unwrap());
        let timestamp = u64::from_le_bytes(packet[4..].try_into().unwrap());
        let offset = at + 12;
        let end = offset
            .checked_add(u64::from(size))
            .filter(|end| *end <= length)
            .ok_or_else(|| invalid("IVF packet extends beyond input."))?;
        if !(3..=MAX_SAMPLE_BYTES).contains(&size) {
            return Err(invalid("IVF packet size exceeds its bound."));
        }
        let mut prefix = [0; 10];
        source.read_exact(&mut prefix[..usize::try_from(size.min(10)).unwrap()])?;
        let info = vp8_decoder::frame_info(&prefix[..usize::try_from(size.min(10)).unwrap()])
            .map_err(invalid)?;
        shape(info, width, height)?;
        if samples.is_empty() && !info.keyframe {
            return Err(invalid("VP8 input must begin with a keyframe."));
        }
        let header_size = if info.keyframe { 10 } else { 3 };
        if info.first_partition_size == 0
            || info
                .first_partition_size
                .checked_add(header_size)
                .is_none_or(|n| n > size)
        {
            return Err(invalid("VP8 partition exceeds packet."));
        }
        let pts = i64::try_from(u128::from(timestamp) * u128::from(scale)).map_err(invalid)?;
        if info.show_frame {
            if let Some(&previous) = visible.last()
                && samples[previous].pts >= pts
            {
                return Err(invalid("VP8 presentation times must increase."));
            }
            visible.push(samples.len());
        }
        samples.push(Sample {
            visible: info.show_frame,
            offset,
            size,
            dts: u64::try_from(pts).map_err(invalid)?,
            pts,
            duration: 0,
            sync: info.keyframe,
        });
        shown.push(info.show_frame);
        at = end;
    }
    if samples.is_empty()
        || visible.is_empty()
        || (declared != 0
            && declared != u32::MAX
            && usize::try_from(declared).map_err(invalid)? != samples.len())
    {
        return Err(invalid(
            "IVF declared packet count does not match its input.",
        ));
    }
    for index in visible {
        samples[index].duration = scale;
    }
    Ok((
        Movie {
            container: crate::mp4_source::Container::Ivf,
            codec: VideoCodec::Vp8,
            width,
            height,
            timescale: rate,
            samples,
            sequence_parameters: Vec::new(),
            picture_parameters: Vec::new(),
            length_size: 0,
            rotation_cw: 0,
            presentation_end: None,
        },
        shown,
    ))
}

pub(crate) struct Frames<R> {
    source: R,
    movie: Movie,
    shown: Vec<bool>,
    decoder: vp8_decoder::Decoder,
    index: usize,
    deadline: Instant,
    done: bool,
}
impl<R: Read + Seek> Frames<R> {
    pub(crate) fn open(mut source: R) -> io::Result<Self> {
        let (movie, shown) = inspect(&mut source)?;
        let mut decoder = vp8_decoder::Decoder::new();
        decoder.set_max_pixels(4096 * 2160);
        Ok(Self {
            source,
            movie,
            shown,
            decoder,
            index: 0,
            deadline: Instant::now() + Duration::from_secs(600),
            done: false,
        })
    }
    pub(crate) fn from_movie(mut source: R, mut movie: Movie) -> io::Result<Self> {
        if movie.codec != VideoCodec::Vp8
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
            return Err(invalid("Unsupported VP8 source geometry or packet count."));
        }
        let mut shown = Vec::new();
        let mut previous = None;
        for (index, sample) in movie.samples.iter_mut().enumerate() {
            if !(3..=MAX_SAMPLE_BYTES).contains(&sample.size) {
                return Err(invalid("VP8 packet size exceeds its bound."));
            }
            source.seek(SeekFrom::Start(sample.offset))?;
            let mut prefix = [0; 10];
            let count = usize::try_from(sample.size.min(10)).map_err(invalid)?;
            source.read_exact(&mut prefix[..count])?;
            let info = vp8_decoder::frame_info(&prefix[..count]).map_err(invalid)?;
            shape(info, movie.width, movie.height)?;
            if index == 0 && !info.keyframe {
                return Err(invalid("VP8 input must begin with a keyframe."));
            }
            let header_size = if info.keyframe { 10 } else { 3 };
            if info.first_partition_size == 0
                || info
                    .first_partition_size
                    .checked_add(header_size)
                    .is_none_or(|n| n > sample.size)
            {
                return Err(invalid("VP8 entropy partition is invalid."));
            }
            sample.visible &= info.show_frame;
            if sample.visible {
                if previous.is_some_and(|pts| pts >= sample.pts) {
                    return Err(invalid("VP8 presentation times must increase."));
                }
                previous = Some(sample.pts);
            }
            shown.push(info.show_frame);
        }
        if previous.is_none() {
            return Err(invalid("VP8 source has no display frames."));
        }
        if movie.samples.iter().any(|sample| sample.duration == 0) {
            let duration = crate::rate_guess::duration(&movie.samples, movie.timescale);
            for sample in &mut movie.samples {
                if sample.duration == 0 {
                    sample.duration = duration;
                }
            }
        }
        let mut decoder = vp8_decoder::Decoder::new();
        decoder.set_max_pixels(4096 * 2160);
        Ok(Self {
            source,
            movie,
            shown,
            decoder,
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
                return Err(invalid("VP8 decoding exceeded 600 seconds."));
            }
            let expected = self.shown[self.index];
            self.index += 1;
            self.source.seek(SeekFrom::Start(sample.offset))?;
            let mut packet = vec![0; usize::try_from(sample.size).map_err(invalid)?];
            self.source.read_exact(&mut packet)?;
            let info = vp8_decoder::frame_info(&packet).map_err(invalid)?;
            shape(info, self.movie.width, self.movie.height)?;
            let header_size = if info.keyframe { 10 } else { 3 };
            if info.first_partition_size == 0
                || info
                    .first_partition_size
                    .checked_add(header_size)
                    .is_none_or(|length| {
                        usize::try_from(length).map_or(true, |length| length > packet.len())
                    })
            {
                return Err(invalid("VP8 entropy partition is invalid."));
            }
            if info.show_frame != expected {
                return Err(invalid("VP8 packet changed after indexing."));
            }
            let pixels = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || -> io::Result<Option<YuvFrame>> {
                    let Some(picture) = self.decoder.decode(&packet).map_err(invalid)? else {
                        return Ok(None);
                    };
                    if (picture.width, picture.height)
                        != (u32::from(self.movie.width), u32::from(self.movie.height))
                    {
                        return Err(invalid("VP8 output dimensions changed."));
                    }
                    let width = usize::from(self.movie.width);
                    let height = usize::from(self.movie.height);
                    Ok(Some(YuvFrame {
                        width,
                        height,
                        y: plane(picture.y, picture.y_stride, width, height)?,
                        u: plane(picture.u, picture.uv_stride, width / 2, height / 2)?,
                        v: plane(picture.v, picture.uv_stride, width / 2, height / 2)?,
                    }))
                },
            ))
            .map_err(|_| invalid("Native VP8 decoder rejected malformed input."))??;
            if expected != pixels.is_some() {
                return Err(invalid("VP8 display flag disagrees with decoder."));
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
    let required = stride
        .checked_mul(height.saturating_sub(1))
        .and_then(|value| value.checked_add(width));
    if stride < width || height == 0 || required.is_none_or(|required| source.len() < required) {
        return Err(invalid("Invalid VP8 output plane."));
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
    use std::io::Cursor;
    #[test]
    fn webm_truncated_prefixes_fail_and_container_hidden_frames_still_update_references() {
        let bytes = include_bytes!("../fixtures/vp8/vp8-5fps.webm");
        for length in 0..bytes.len() {
            assert!(
                crate::decode::Frames::open(Cursor::new(&bytes[..length])).is_err(),
                "WebM prefix {length}"
            );
        }
        let mut movie = crate::matroska::inspect(&mut Cursor::new(bytes)).unwrap();
        movie.samples[0].visible = false;
        let frames = Frames::from_movie(Cursor::new(bytes), movie).unwrap();
        let mut actual = Vec::new();
        for frame in frames {
            let frame = frame.unwrap();
            actual.extend(frame.pixels.y);
            actual.extend(frame.pixels.u);
            actual.extend(frame.pixels.v);
        }
        let reference = include_bytes!("../fixtures/vp8/vp8-5fps-decoded.i420");
        assert_eq!(actual, &reference[48 * 32 * 3 / 2..]);
    }
    #[test]
    fn webm_vp8_decode_cfr_position_and_preview_match_independent_reference() {
        let root = root();
        let cases: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(root.join("webm-cases.json")).unwrap()).unwrap();
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let width = u16::try_from(case["width"].as_u64().unwrap()).unwrap();
            let height = u16::try_from(case["height"].as_u64().unwrap()).unwrap();
            let extension = case["extension"].as_str().unwrap_or("webm");
            let input = std::fs::read(root.join(format!("{name}.{extension}"))).unwrap();
            for kind in ["decoded", "cfr", "position", "preview"] {
                let mut actual = Vec::new();
                let mut collect = |pixels: YuvFrame| {
                    actual.extend(pixels.y);
                    actual.extend(pixels.u);
                    actual.extend(pixels.v);
                };
                match kind {
                    "decoded" => {
                        for frame in crate::decode::Frames::open(Cursor::new(&input)).unwrap() {
                            collect(frame.unwrap().pixels);
                        }
                    }
                    "cfr" => {
                        for frame in
                            crate::transcode::Prepared::open(Cursor::new(&input), width, height, 0)
                                .unwrap()
                        {
                            collect(frame.unwrap());
                        }
                    }
                    "position" => {
                        for frame in crate::position_video::Positioned::open(
                            Cursor::new(&input),
                            crate::position::Geometry {
                                source: [u32::from(width), u32::from(height)],
                                scale: 1.0,
                                offset: [0.0, 0.0],
                            },
                            64,
                            0,
                        )
                        .unwrap()
                        {
                            collect(frame.unwrap());
                        }
                    }
                    "preview" => {
                        for frame in crate::cfr::Resampled::new(
                            crate::decode::Frames::open(Cursor::new(&input)).unwrap(),
                            10,
                            Ok,
                        ) {
                            collect((*frame.unwrap()).clone());
                        }
                    }
                    _ => unreachable!(),
                }
                let expected =
                    std::fs::read(root.join(format!("{name}-webm-{kind}.i420"))).unwrap();
                assert_eq!(
                    actual.len(),
                    expected.len(),
                    "{name} WebM {kind}: frame count"
                );
                assert!(
                    actual == expected,
                    "{name} WebM {kind}: first plane difference {:?}",
                    actual.iter().zip(&expected).position(|(a, b)| a != b)
                );
            }
        }
    }
    #[test]
    fn hidden_altref_packets_update_references_without_emitting_display_frames() {
        let source = include_bytes!("../fixtures/vp8/vp8-altref.ivf");
        let frames = Frames::open(Cursor::new(source)).unwrap();
        assert_eq!(frames.movie.samples.len(), 63);
        assert_eq!(frames.shown.iter().filter(|shown| !**shown).count(), 3);
        let expected_pts: Vec<i64> =
            serde_json::from_str(include_str!("../fixtures/vp8/vp8-altref-pts.json")).unwrap();
        let mut actual = Vec::new();
        let mut count = 0;
        for frame in frames {
            let frame = frame.unwrap();
            assert_eq!(frame.pts, expected_pts[count]);
            count += 1;
            actual.extend(frame.pixels.y);
            actual.extend(frame.pixels.u);
            actual.extend(frame.pixels.v);
        }
        assert_eq!(count, 60);
        assert!(actual == include_bytes!("../fixtures/vp8/vp8-altref-decoded.i420"));
    }
    #[test]
    fn truncated_or_malformed_packets_latch_an_error_without_replaying_input() {
        let original = include_bytes!("../fixtures/vp8/vp8-5fps.ivf");
        let mut input = Frames::open(Cursor::new(original.to_vec())).unwrap();
        input.source.get_mut().truncate(45);
        assert!(input.next().unwrap().is_err());
        assert!(input.next().is_none());
        let mut frames = Frames::open(Cursor::new(original.to_vec())).unwrap();
        let bytes = frames.source.get_mut();
        bytes[44] &= 0x1f;
        bytes[45] = 0;
        bytes[46] = 0;
        assert!(frames.next().unwrap().is_err());
        assert!(frames.next().is_none());
    }
    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/vp8")
    }
    #[test]
    fn native_vp8_decode_cfr_and_positioning_match_independent_reference() {
        let root = root();
        let cases: Vec<String> =
            serde_json::from_slice(&std::fs::read(root.join("cases.json")).unwrap()).unwrap();
        for name in cases {
            let input = std::fs::read(root.join(format!("{name}.ivf"))).unwrap();
            for kind in ["decoded", "cfr", "position", "preview"] {
                let mut actual = Vec::new();
                let mut collect = |pixels: YuvFrame| {
                    actual.extend(pixels.y);
                    actual.extend(pixels.u);
                    actual.extend(pixels.v);
                };
                match kind {
                    "decoded" => {
                        for frame in crate::decode::Frames::open(Cursor::new(&input)).unwrap() {
                            collect(frame.unwrap().pixels);
                        }
                    }
                    "cfr" => {
                        for frame in
                            crate::transcode::Prepared::open(Cursor::new(&input), 48, 32, 0)
                                .unwrap()
                        {
                            collect(frame.unwrap());
                        }
                    }
                    "position" => {
                        for frame in crate::position_video::Positioned::open(
                            Cursor::new(&input),
                            crate::position::Geometry {
                                source: [48, 32],
                                scale: 1.0,
                                offset: [0.0, 0.0],
                            },
                            64,
                            0,
                        )
                        .unwrap()
                        {
                            collect(frame.unwrap());
                        }
                    }
                    "preview" => {
                        for frame in crate::cfr::Resampled::new(
                            crate::decode::Frames::open(Cursor::new(&input)).unwrap(),
                            10,
                            Ok,
                        ) {
                            let frame = frame.unwrap();
                            collect((*frame).clone());
                        }
                    }
                    _ => unreachable!(),
                }
                let expected = std::fs::read(root.join(format!("{name}-{kind}.i420"))).unwrap();
                assert_eq!(actual.len(), expected.len(), "{name} {kind}: frame count");
                assert!(
                    actual == expected,
                    "{name} {kind}: first plane difference {:?}",
                    actual.iter().zip(&expected).position(|(a, b)| a != b)
                );
            }
        }
    }
    #[test]
    fn ivf_index_is_bounded_and_rejects_every_truncated_prefix() {
        assert!(plane(&[], usize::MAX, 4096, 2160).is_err());
        let bytes = include_bytes!("../fixtures/vp8/vp8-5fps.ivf");
        for length in 0..bytes.len() {
            assert!(
                inspect(&mut Cursor::new(&bytes[..length])).is_err(),
                "prefix {length}"
            );
        }
        for (offset, data) in [
            (12, 5000_u16.to_le_bytes().to_vec()),
            (16, 0_u32.to_le_bytes().to_vec()),
            (32, u32::MAX.to_le_bytes().to_vec()),
        ] {
            let mut input = bytes.to_vec();
            input[offset..offset + data.len()].copy_from_slice(&data);
            assert!(Frames::open(Cursor::new(input)).is_err());
        }
    }
    #[test]
    fn vp8_sources_prepare_native_previews_and_encode_avc_output() {
        let input = include_bytes!("../fixtures/vp8/vp8-24fps.ivf");
        let preview = crate::position::ImageSource::read_video_loop(Cursor::new(input)).unwrap();
        assert_eq!(preview.source, [48, 32]);
        assert_eq!(preview.frames.len(), 12);
        let output =
            crate::transcode::encode(Cursor::new(input), Cursor::new(Vec::new()), 48, 32, 90)
                .unwrap();
        let frames = crate::decode::Frames::open(Cursor::new(output.into_inner())).unwrap();
        assert_eq!((frames.movie().width, frames.movie().height), (32, 48));
        assert_eq!(frames.count(), 24);
    }
}
