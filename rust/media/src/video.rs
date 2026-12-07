//! Bounded streaming H.264/MP4 encoding with no C codec or executable helper.

use mp4::{AvcConfig, Mp4Config, Mp4Sample, Mp4Writer, TrackConfig};
use rusty_h264_common::{YuvFrame, nal::split_annex_b};
use rusty_h264_encoder::{Encoder, EncoderConfig};
use std::io::{self, Seek, SeekFrom, Write};
use std::time::{Duration, Instant};

pub const FRAME_RATE: u32 = 24;
pub const BITRATE: u32 = 2_400_000;
pub const MAX_OUTPUT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_PIXELS: usize = 480 * 1920;
const MAX_FRAMES: u64 = 1_000_000;

/// Encode a stream of tightly packed I420 frames into a new empty MP4 writer.
///
/// Dimensions remain fixed; the output is Constrained Baseline, 4:2:0, 24 fps,
/// with a 2.4 Mbps target and no audio. Codec features enabling native assembly
/// or C helpers are disabled. Physical panel qualification remains required.
///
/// # Errors
/// Returns an error for invalid planes/dimensions, encoder failures, output
/// exceeding 512 MiB, excessive sample tables, or a 600-second encode deadline.
pub fn encode_mp4<W, I>(writer: W, frames: I, width: u16, height: u16) -> io::Result<W>
where
    W: Write + Seek,
    I: IntoIterator<Item = io::Result<YuvFrame>>,
{
    encode_mp4_with_signal(
        writer,
        frames,
        width,
        height,
        crate::color::Signal::default(),
    )
}
pub(crate) fn encode_mp4_with_signal<W, I>(
    writer: W,
    frames: I,
    width: u16,
    height: u16,
    signal: crate::color::Signal,
) -> io::Result<W>
where
    W: Write + Seek,
    I: IntoIterator<Item = io::Result<YuvFrame>>,
{
    let width_usize = usize::from(width);
    let height_usize = usize::from(height);
    if width < 16
        || height < 16
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
        || width_usize
            .checked_mul(height_usize)
            .is_none_or(|pixels| pixels > MAX_PIXELS)
    {
        return Err(invalid(
            "Video dimensions must be even and fit a supported panel.",
        ));
    }
    let mut config = EncoderConfig::baseline(width_usize, height_usize);
    config.bitrate = BITRATE;
    config.framerate = 24.0;
    config.gop_size = FRAME_RATE;
    config.level_idc = if width_usize.div_ceil(16) * height_usize.div_ceil(16) * 24 > 40_500 {
        31
    } else {
        30
    };
    let mut encoder = Encoder::new(config).map_err(io::Error::other)?;
    let mut muxer = None;
    let mut destination = Some(LimitedWriter::new(writer, MAX_OUTPUT_BYTES)?);
    let deadline = Instant::now() + Duration::from_secs(600);
    let mut count = 0_u64;
    for frame in frames {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Media encoding exceeded 600 seconds.",
            ));
        }
        if count >= MAX_FRAMES {
            return Err(invalid("Video sample table exceeds the supported bound."));
        }
        let frame = frame?;
        validate_frame(&frame, width_usize, height_usize)?;
        let access_unit = encoder.try_encode(&frame).map_err(io::Error::other)?;
        let nals = split_annex_b(&access_unit);
        if nals.is_empty() {
            return Err(invalid("Streaming encoder unexpectedly buffered a frame."));
        }
        if muxer.is_none() {
            let output = destination
                .take()
                .ok_or_else(|| invalid("Video output is unavailable."))?;
            muxer = Some(start_muxer(output, width, height, &nals, signal)?);
        }
        let mut bytes = Vec::new();
        let mut sync = false;
        let mut slices = false;
        for nal in nals {
            let kind = nal.first().map_or(0, |byte| byte & 31);
            if matches!(kind, 7..=9) {
                continue;
            }
            sync |= kind == 5;
            slices |= matches!(kind, 1 | 5);
            let length =
                u32::try_from(nal.len()).map_err(|_| invalid("Encoded NAL is too large."))?;
            bytes.extend_from_slice(&length.to_be_bytes());
            bytes.extend_from_slice(nal);
        }
        if !slices {
            return Err(invalid("Encoded frame contains no picture slices."));
        }
        muxer
            .as_mut()
            .ok_or_else(|| invalid("Video muxer is unavailable."))?
            .write_sample(
                1,
                &Mp4Sample {
                    start_time: count,
                    duration: 1,
                    rendering_offset: 0,
                    is_sync: sync,
                    bytes: bytes.into(),
                },
            )
            .map_err(io::Error::other)?;
        count += 1;
    }
    if !encoder.flush().is_empty() {
        return Err(invalid(
            "Streaming encoder retained unexpected delayed frames.",
        ));
    }
    let mut muxer = muxer.ok_or_else(|| invalid("Cannot encode an empty video."))?;
    muxer.write_end().map_err(io::Error::other)?;
    let mut writer = muxer.into_writer().inner;
    writer.flush()?;
    Ok(writer)
}

fn start_muxer<W: Write + Seek>(
    output: LimitedWriter<W>,
    width: u16,
    height: u16,
    nals: &[&[u8]],
    signal: crate::color::Signal,
) -> io::Result<Mp4Writer<LimitedWriter<W>>> {
    let sequence = nals
        .iter()
        .find(|nal| nal.first().is_some_and(|byte| byte & 31 == 7))
        .ok_or_else(|| invalid("Encoded video has no sequence parameter set."))?;
    let picture = nals
        .iter()
        .find(|nal| nal.first().is_some_and(|byte| byte & 31 == 8))
        .ok_or_else(|| invalid("Encoded video has no picture parameter set."))?;
    let config = Mp4Config {
        major_brand: "isom".parse().map_err(io::Error::other)?,
        minor_version: 512,
        compatible_brands: ["isom", "iso2", "avc1", "mp41"]
            .iter()
            .map(|brand| brand.parse())
            .collect::<Result<_, _>>()
            .map_err(io::Error::other)?,
        timescale: FRAME_RATE,
    };
    let mut writer = Mp4Writer::write_start(output, &config).map_err(io::Error::other)?;
    let mut track = TrackConfig::from(AvcConfig {
        width,
        height,
        seq_param_set: if signal.present || signal.full_range || signal.centered {
            crate::color::native_signal(sequence, signal)?
        } else {
            sequence.to_vec()
        },
        pic_param_set: picture.to_vec(),
    });
    track.timescale = FRAME_RATE;
    writer.add_track(&track).map_err(io::Error::other)?;
    Ok(writer)
}

fn validate_frame(frame: &YuvFrame, width: usize, height: usize) -> io::Result<()> {
    let pixels = width * height;
    if frame.width != width
        || frame.height != height
        || frame.y.len() != pixels
        || frame.u.len() != pixels / 4
        || frame.v.len() != pixels / 4
    {
        return Err(invalid(
            "Input frame dimensions or I420 plane lengths changed.",
        ));
    }
    Ok(())
}

struct LimitedWriter<W> {
    inner: W,
    position: u64,
    extent: u64,
    limit: u64,
}
impl<W: Write + Seek> LimitedWriter<W> {
    fn new(mut inner: W, limit: u64) -> io::Result<Self> {
        if inner.stream_position()? != 0 || inner.seek(SeekFrom::End(0))? != 0 {
            return Err(invalid("Video destination must be a new empty file."));
        }
        Ok(Self {
            inner,
            position: 0,
            extent: 0,
            limit,
        })
    }
}
impl<W: Write> Write for LimitedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self
            .position
            .checked_add(u64::try_from(bytes.len()).map_err(io::Error::other)?)
            .is_none_or(|end| end > self.limit)
        {
            return Err(io::Error::other(
                "Encoded media exceeds its output byte limit.",
            ));
        }
        let count = self.inner.write(bytes)?;
        self.position += u64::try_from(count).map_err(io::Error::other)?;
        self.extent = self.extent.max(self.position);
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
impl<W: Seek> Seek for LimitedWriter<W> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let position = match from {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
            SeekFrom::End(offset) => self.extent.checked_add_signed(offset),
        }
        .filter(|position| *position <= self.limit)
        .ok_or_else(|| invalid("Media output seek exceeds its byte limit."))?;
        self.position = self.inner.seek(SeekFrom::Start(position))?;
        Ok(self.position)
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn rust_encoded_mp4_has_expected_timing_and_decodes_without_external_codecs() {
        let mut frame = YuvFrame::black(16, 16);
        frame.y.fill(16);
        let output = encode_mp4(
            Cursor::new(Vec::new()),
            (0..3).map(|_| Ok(frame.clone())),
            16,
            16,
        )
        .unwrap()
        .into_inner();
        let mut reader =
            mp4::Mp4Reader::read_header(Cursor::new(&output), u64::try_from(output.len()).unwrap())
                .unwrap();
        assert_eq!(reader.tracks().len(), 1);
        assert_eq!(reader.sample_count(1).unwrap(), 3);
        assert_eq!(reader.duration(), Duration::from_millis(125));
        let track = &reader.tracks()[&1];
        assert_eq!(
            (track.width(), track.height(), track.timescale()),
            (16, 16, 24)
        );
        let mut annex_b = Vec::new();
        for parameter in [
            track.sequence_parameter_set().unwrap(),
            track.picture_parameter_set().unwrap(),
        ] {
            annex_b.extend_from_slice(&[0, 0, 0, 1]);
            annex_b.extend_from_slice(parameter);
        }
        for index in 1..=3 {
            let sample = reader.read_sample(1, index).unwrap().unwrap();
            assert_eq!(sample.duration, 1);
            let mut bytes = sample.bytes.as_ref();
            while !bytes.is_empty() {
                let size =
                    usize::try_from(u32::from_be_bytes(bytes[..4].try_into().unwrap())).unwrap();
                annex_b.extend_from_slice(&[0, 0, 0, 1]);
                annex_b.extend_from_slice(&bytes[4..4 + size]);
                bytes = &bytes[4 + size..];
            }
        }
        let decoded = rusty_h264_decoder::Decoder::new()
            .decode_stream(&annex_b)
            .unwrap();
        assert_eq!(decoded.len(), 3);
        assert!(decoded.iter().all(|frame| frame.width == 16
            && frame.height == 16
            && frame.y.iter().all(|pixel| *pixel == 16)));
    }

    #[test]
    fn invalid_planes_empty_videos_and_output_limit_fail_cleanly() {
        let mut frame = YuvFrame::black(16, 16);
        frame.y.clear();
        assert!(encode_mp4(Cursor::new(Vec::new()), [Ok(frame)], 16, 16).is_err());
        assert!(encode_mp4(Cursor::new(Vec::new()), std::iter::empty(), 16, 16).is_err());
        let mut writer = LimitedWriter::new(Cursor::new(Vec::new()), 16).unwrap();
        writer.write_all(&[0; 16]).unwrap();
        assert!(writer.write_all(&[0]).is_err());
        assert!(writer.seek(SeekFrom::Start(17)).is_err());
        writer.seek(SeekFrom::Start(0)).unwrap();
        writer.write_all(&[1; 16]).unwrap();
        assert_eq!(writer.inner.into_inner(), vec![1; 16]);
    }
}
