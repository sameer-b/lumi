//! Bounded RIFF AVI/OpenDML packet indexing for native codecs.
//! Indexes are optional; files requiring index-defined ordering are rejected.
use crate::mp4_source::{MAX_SAMPLE_BYTES, Movie, Sample, VideoCodec};
use std::io::{self, Read, Seek, SeekFrom};
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_CHUNKS: usize = 1_000_000;
const MAX_PACKETS: usize = 200_000;
fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}
fn integer(bytes: &[u8], at: usize) -> io::Result<u32> {
    Ok(u32::from_le_bytes(
        bytes
            .get(at..at + 4)
            .ok_or_else(|| invalid("Truncated AVI integer."))?
            .try_into()
            .map_err(invalid)?,
    ))
}
struct Chunk {
    kind: [u8; 4],
    data: u64,
    end: u64,
    next: u64,
}
fn chunk<R: Read + Seek>(
    source: &mut R,
    at: u64,
    end: u64,
    count: &mut usize,
) -> io::Result<Chunk> {
    *count += 1;
    if *count > MAX_CHUNKS || end.saturating_sub(at) < 8 {
        return Err(invalid("AVI chunk count or header exceeds its bound."));
    }
    source.seek(SeekFrom::Start(at))?;
    let mut header = [0; 8];
    source.read_exact(&mut header)?;
    let size = u64::from(integer(&header, 4)?);
    let data = at + 8;
    let finish = data
        .checked_add(size)
        .filter(|finish| *finish <= end)
        .ok_or_else(|| invalid("AVI chunk extends beyond its parent."))?;
    let next = finish
        .checked_add(size % 2)
        .filter(|next| *next <= end)
        .ok_or_else(|| invalid("AVI chunk padding exceeds its parent."))?;
    Ok(Chunk {
        kind: header[..4].try_into().map_err(invalid)?,
        data,
        end: finish,
        next,
    })
}
fn fourcc<R: Read + Seek>(source: &mut R, part: &Chunk) -> io::Result<[u8; 4]> {
    if part.end - part.data < 4 {
        return Err(invalid("Truncated AVI list type."));
    }
    source.seek(SeekFrom::Start(part.data))?;
    let mut kind = [0; 4];
    source.read_exact(&mut kind)?;
    Ok(kind)
}
fn payload<R: Read + Seek>(source: &mut R, part: &Chunk, limit: u64) -> io::Result<Vec<u8>> {
    let size = part.end - part.data;
    if size > limit {
        return Err(invalid("AVI metadata exceeds its bound."));
    }
    source.seek(SeekFrom::Start(part.data))?;
    let mut bytes = vec![0; usize::try_from(size).map_err(invalid)?];
    source.read_exact(&mut bytes)?;
    Ok(bytes)
}
struct Track {
    stream: u8,
    codec: VideoCodec,
    width: u16,
    height: u16,
    rate: u32,
    scale: u32,
    configuration: Vec<Vec<u8>>,
}
fn track<R: Read + Seek>(
    source: &mut R,
    list: &Chunk,
    stream: u8,
    count: &mut usize,
) -> io::Result<Option<Track>> {
    let mut at = list.data + 4;
    let (mut header, mut format) = (None, None);
    while at < list.end {
        let part = chunk(source, at, list.end, count)?;
        match &part.kind {
            b"strh" if header.is_none() => header = Some(payload(source, &part, 4096)?),
            b"strf" if format.is_none() => format = Some(payload(source, &part, 1024 * 1024)?),
            b"strh" | b"strf" => return Err(invalid("Duplicate AVI stream metadata.")),
            _ => (),
        }
        at = part.next;
    }
    let header = header.ok_or_else(|| invalid("AVI stream has no header."))?;
    if header.get(..4) != Some(b"vids") {
        return Ok(None);
    }
    if header.len() < 56
        || integer(&header, 8)? & 1 != 0
        || integer(&header, 28)? != 0
        || integer(&header, 44)? != 0
    {
        return Err(invalid(
            "Disabled, offset or fixed-sample AVI video is not qualified.",
        ));
    }
    let (scale, rate) = (integer(&header, 20)?, integer(&header, 24)?);
    if scale == 0 || rate == 0 {
        return Err(invalid("Invalid AVI video time base."));
    }
    let format = format.ok_or_else(|| invalid("AVI video has no bitmap format."))?;
    if format.len() < 40
        || integer(&format, 0)? < 40
        || usize::try_from(integer(&format, 0)?).map_err(invalid)? > format.len()
    {
        return Err(invalid("Invalid AVI bitmap header."));
    }
    let (width, height) = (integer(&format, 4)?, integer(&format, 8)?);
    if width == 0 || height == 0 || width > 4096 || height > 2160 {
        return Err(invalid("Unsupported AVI video dimensions."));
    }
    let codec = match format.get(16..20) {
        Some(b"XVID" | b"xvid" | b"DIVX" | b"DX50" | b"FMP4" | b"MP4V") => VideoCodec::Mpeg4,
        Some(b"VP80") => VideoCodec::Vp8,
        Some(b"VP90") => VideoCodec::Vp9,
        Some(b"AV01") => VideoCodec::Av1,
        Some(b"MJPG" | b"JPEG") => VideoCodec::Mjpeg,
        _ => return Err(invalid("AVI video codec is not yet qualified.")),
    };
    if codec != VideoCodec::Mjpeg && (!width.is_multiple_of(2) || !height.is_multiple_of(2)) {
        return Err(invalid("Unsupported odd AVI video dimensions."));
    }
    Ok(Some(Track {
        stream,
        codec,
        width: u16::try_from(width).map_err(invalid)?,
        height: u16::try_from(height).map_err(invalid)?,
        rate,
        scale,
        // MPEG-4 AVI stores codec setup after the 40-byte bitmap header;
        // FFmpeg includes that setup in biSize rather than separating it.
        configuration: if codec == VideoCodec::Mpeg4 && format.len() > 40 {
            vec![format[40..].to_vec()]
        } else {
            Vec::new()
        },
    }))
}
fn headers<R: Read + Seek>(source: &mut R, list: &Chunk, count: &mut usize) -> io::Result<Track> {
    let mut at = list.data + 4;
    let (mut selected, mut main, mut streams) = (None, false, 0_u8);
    while at < list.end {
        let part = chunk(source, at, list.end, count)?;
        if part.kind == *b"avih" {
            if main {
                return Err(invalid("Duplicate AVI main header."));
            }
            let bytes = payload(source, &part, 4096)?;
            if bytes.len() < 56 || integer(&bytes, 12)? & 0x20 != 0 {
                return Err(invalid(
                    "Truncated or index-ordered AVI header is not qualified.",
                ));
            }
            main = true;
        } else if part.kind == *b"LIST" && fourcc(source, &part)? == *b"strl" {
            if streams >= 32 {
                return Err(invalid("AVI has too many streams."));
            }
            if selected.is_none() {
                selected = track(source, &part, streams, count)?;
            }
            streams += 1;
        }
        at = part.next;
    }
    if !main {
        return Err(invalid("AVI has no main header."));
    }
    selected.ok_or_else(|| invalid("AVI has no supported video stream."))
}
fn packets<R: Read + Seek>(
    source: &mut R,
    range: std::ops::Range<u64>,
    track: &Track,
    count: &mut usize,
    samples: &mut Vec<Sample>,
    ticks: &mut u64,
    depth: u8,
) -> io::Result<()> {
    if depth > 8 {
        return Err(invalid("AVI record nesting exceeds its bound."));
    }
    let mut at = range.start;
    while at < range.end {
        let part = chunk(source, at, range.end, count)?;
        if part.kind == *b"LIST" && fourcc(source, &part)? == *b"rec " {
            packets(
                source,
                part.data + 4..part.end,
                track,
                count,
                samples,
                ticks,
                depth + 1,
            )?;
        } else if part.kind[..2] == [b'0' + track.stream / 10, b'0' + track.stream % 10]
            && matches!(&part.kind[2..], b"dc" | b"db")
        {
            if *ticks >= MAX_PACKETS as u64 {
                return Err(invalid("AVI video packet count exceeds its bound."));
            }
            let size = part.end - part.data;
            if size > u64::from(MAX_SAMPLE_BYTES) {
                return Err(invalid("AVI video packet exceeds its bound."));
            }
            let pts = ticks
                .checked_mul(u64::from(track.scale))
                .ok_or_else(|| invalid("AVI timestamp overflows."))?;
            if size != 0 {
                samples.push(Sample {
                    visible: true,
                    offset: part.data,
                    size: u32::try_from(size).map_err(invalid)?,
                    dts: pts,
                    pts: i64::try_from(pts).map_err(invalid)?,
                    duration: track.scale,
                    sync: false,
                });
            }
            *ticks += 1;
        }
        at = part.next;
    }
    Ok(())
}
pub(crate) fn inspect<R: Read + Seek>(source: &mut R) -> io::Result<Movie> {
    let length = source.seek(SeekFrom::End(0))?;
    if !(12..=MAX_FILE).contains(&length) {
        return Err(invalid("AVI input must fit 512 MiB."));
    }
    let (mut at, mut count, mut ticks) = (0, 0, 0);
    let (mut selected, mut samples, mut saw_movie) = (None, Vec::new(), false);
    while at < length {
        let riff = chunk(source, at, length, &mut count)?;
        if riff.kind != *b"RIFF"
            || fourcc(source, &riff)? != if at == 0 { *b"AVI " } else { *b"AVIX" }
        {
            return Err(invalid("Invalid AVI/OpenDML RIFF form."));
        }
        let mut child = riff.data + 4;
        while child < riff.end {
            let part = chunk(source, child, riff.end, &mut count)?;
            if part.kind == *b"LIST" {
                match &fourcc(source, &part)? {
                    b"hdrl" if at == 0 && selected.is_none() => {
                        selected = Some(headers(source, &part, &mut count)?);
                    }
                    b"hdrl" => return Err(invalid("Duplicate or misplaced AVI headers.")),
                    b"movi" => {
                        let track = selected
                            .as_ref()
                            .ok_or_else(|| invalid("AVI media precedes its headers."))?;
                        packets(
                            source,
                            part.data + 4..part.end,
                            track,
                            &mut count,
                            &mut samples,
                            &mut ticks,
                            0,
                        )?;
                        saw_movie = true;
                    }
                    _ => (),
                }
            }
            child = part.next;
        }
        at = riff.next;
    }
    let track = selected.ok_or_else(|| invalid("AVI has no stream metadata."))?;
    if !saw_movie || samples.is_empty() {
        return Err(invalid("AVI has no video packets."));
    }
    Ok(Movie {
        container: crate::mp4_source::Container::Avi,
        codec: track.codec,
        width: track.width,
        height: track.height,
        timescale: track.rate,
        samples,
        sequence_parameters: track.configuration,
        picture_parameters: Vec::new(),
        length_size: 0,
        rotation_cw: 0,
        presentation_end: None,
    })
}
#[cfg(test)]
mod tests;
