//! Bounded ISO-BMFF inspection for native AVC decoding. Fragmented files and
//! non-AVC video remain explicit qualification gaps, never silent raw uploads.

mod jpeg;

use std::io::{self, Read, Seek, SeekFrom};

const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_METADATA: usize = 16 * 1024 * 1024;
const MAX_SAMPLES: usize = 1_000_000;
pub const MAX_SAMPLE_BYTES: u32 = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Sample {
    /// A container may suppress presentation while retaining decoder references.
    pub visible: bool,
    pub offset: u64,
    pub size: u32,
    pub dts: u64,
    pub pts: i64,
    pub duration: u32,
    pub sync: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    Mpeg4,
    Mjpeg,
    Av1,
    Avc,
    Vp8,
    Vp9,
    Hevc,
}
/// Container timing semantics used by the shared native media pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Avi,
    IsoBmff,
    Matroska,
    Ivf,
}
#[derive(Clone, Debug)]
pub struct Movie {
    pub container: Container,
    pub codec: VideoCodec,
    pub width: u16,
    pub height: u16,
    pub timescale: u32,
    pub samples: Vec<Sample>,
    pub sequence_parameters: Vec<Vec<u8>>,
    pub picture_parameters: Vec<Vec<u8>>,
    pub length_size: u8,
    pub rotation_cw: u16,
    /// Exclusive end of the presentation edit, in track ticks.
    pub presentation_end: Option<i64>,
}

#[derive(Clone, Copy)]
struct Atom<'a> {
    kind: [u8; 4],
    data: &'a [u8],
}

/// Inspect a regular MP4/MOV stream without allocating from untrusted table
/// counts. Metadata, samples, atom count, offsets, edits, and sizes are bounded.
///
/// # Errors
/// Rejects malformed or unsupported containers, codecs, timing, and resource limits.
pub fn inspect<R: Read + Seek>(source: &mut R) -> io::Result<Movie> {
    let length = source.seek(SeekFrom::End(0))?;
    if !(8..=MAX_FILE).contains(&length) {
        return Err(invalid("Video input must fit 512 MiB."));
    }
    source.seek(SeekFrom::Start(0))?;
    let mut metadata = None;
    let mut media = Vec::new();
    let mut position = 0_u64;
    let mut count = 0;
    while position < length {
        count += 1;
        if count > 4096 {
            return Err(invalid("Video has too many top-level atoms."));
        }
        let mut header = [0; 8];
        source.read_exact(&mut header)?;
        let size = u64::from(u32::from_be_bytes(header[..4].try_into().map_err(invalid)?));
        let kind: [u8; 4] = header[4..].try_into().map_err(invalid)?;
        let (size, header_size) = if size == 1 {
            let mut extended = [0; 8];
            source.read_exact(&mut extended)?;
            (u64::from_be_bytes(extended), 16)
        } else if size == 0 {
            (length - position, 8)
        } else {
            (size, 8)
        };
        let end = position
            .checked_add(size)
            .filter(|end| *end <= length)
            .ok_or_else(|| invalid("Atom extends beyond the video input."))?;
        if size < header_size {
            return Err(invalid("Invalid video atom length."));
        }
        match &kind {
            b"moov" => {
                if metadata.is_some() {
                    return Err(invalid("Duplicate movie metadata."));
                }
                let size = usize::try_from(size - header_size).map_err(invalid)?;
                if size > MAX_METADATA {
                    return Err(invalid("Video metadata exceeds 16 MiB."));
                }
                let mut bytes = vec![0; size];
                source.read_exact(&mut bytes)?;
                metadata = Some(bytes);
            }
            b"mdat" => media.push((position + header_size, end)),
            b"moof" => {
                return Err(invalid(
                    "Fragmented MP4 video is not yet qualified for native conversion.",
                ));
            }
            _ => {}
        }
        source.seek(SeekFrom::Start(end))?;
        position = end;
    }
    let metadata = metadata.ok_or_else(|| invalid("Video has no movie metadata."))?;
    let root = children(&metadata)?;
    let movie_scale = media_timescale(required(&root, b"mvhd")?.data)?;
    let tracks: Vec<_> = root.iter().filter(|atom| &atom.kind == b"trak").collect();
    if tracks.len() > 32 {
        return Err(invalid("Video has too many tracks."));
    }
    for track in tracks {
        let atoms = children(track.data)?;
        let track_media = children(required(&atoms, b"mdia")?.data)?;
        if field(required(&track_media, b"hdlr")?.data, 8, 4)? != b"vide" {
            continue;
        }
        return parse_track(&atoms, &track_media, movie_scale, &media);
    }
    Err(invalid("No supported video track was found."))
}

pub(crate) type DecoderParameters = (u8, Vec<Vec<u8>>, Vec<Vec<u8>>);
fn decoder_configuration(
    kind: [u8; 4],
    extensions: &[Atom<'_>],
) -> io::Result<(VideoCodec, DecoderParameters)> {
    Ok(match &kind {
        b"jpeg" => (VideoCodec::Mjpeg, (0, Vec::new(), Vec::new())),
        b"mp4v" => {
            let bytes = required(extensions, b"esds")?.data;
            let (object_type, setup) = jpeg::description(bytes)?;
            match object_type {
                0x6c => {
                    jpeg::configuration(bytes)?;
                    (VideoCodec::Mjpeg, (0, Vec::new(), Vec::new()))
                }
                0x20 if !setup.is_empty() => (VideoCodec::Mpeg4, (0, vec![setup], Vec::new())),
                _ => {
                    return Err(invalid(
                        "Unsupported MP4 video object type or decoder setup.",
                    ));
                }
            }
        }
        b"av01" => (
            VideoCodec::Av1,
            crate::av1::config(required(extensions, b"av1C")?.data)?,
        ),
        b"avc1" => (
            VideoCodec::Avc,
            avc_config(required(extensions, b"avcC")?.data)?,
        ),
        b"hvc1" | b"hev1" => (
            VideoCodec::Hevc,
            crate::hevc::config(required(extensions, b"hvcC")?.data)?,
        ),
        _ => {
            return Err(invalid(
                "Only qualified AV1/AVC/HEVC/JPEG movie sample entries are supported.",
            ));
        }
    })
}
fn presentation_durations(samples: &mut [Sample]) {
    let mut order: Vec<_> = samples
        .iter()
        .enumerate()
        .map(|(index, sample)| (sample.pts, index))
        .collect();
    order.sort_unstable();
    let updates: Option<Vec<_>> = order
        .windows(2)
        .map(|pair| {
            let duration = pair[1]
                .0
                .checked_sub(pair[0].0)
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| *value > 0)?;
            Some((pair[0].1, duration))
        })
        .collect();
    if let Some(updates) = updates {
        for (index, duration) in updates {
            samples[index].duration = duration;
        }
    }
}
fn parse_track(
    atoms: &[Atom<'_>],
    track_media: &[Atom<'_>],
    movie_scale: u32,
    media: &[(u64, u64)],
) -> io::Result<Movie> {
    let timescale = media_timescale(required(track_media, b"mdhd")?.data)?;
    let minf = children(required(track_media, b"minf")?.data)?;
    let table = children(required(&minf, b"stbl")?.data)?;
    let description = required(&table, b"stsd")?.data;
    if u32_at(description, 4)? != 1 {
        return Err(invalid(
            "Multiple video sample descriptions are not yet supported.",
        ));
    }
    let entries = children(field(description, 8, description.len().saturating_sub(8))?)?;
    let [entry] = entries.as_slice() else {
        return Err(invalid("Video needs one sample entry."));
    };
    let width = u16_at(entry.data, 24)?;
    let height = u16_at(entry.data, 26)?;
    if width == 0 || height == 0 {
        return Err(invalid("Video dimensions are empty."));
    }
    let extensions = children(field(entry.data, 78, entry.data.len().saturating_sub(78))?)?;
    let (codec, (length_size, sequence_parameters, picture_parameters)) =
        decoder_configuration(entry.kind, &extensions)?;
    let sizes = sample_sizes(required(&table, b"stsz")?.data)?;
    let durations = expand_table(required(&table, b"stts")?.data, sizes.len(), false)?;
    let offsets = if let Some(atom) = optional(&table, b"ctts")? {
        expand_table(atom.data, sizes.len(), true)?
    } else {
        vec![0; sizes.len()]
    };
    let chunks = chunk_offsets(&table)?;
    let positions = sample_positions(required(&table, b"stsc")?.data, &chunks, &sizes, media)?;
    let mut sync = vec![optional(&table, b"stss")?.is_none(); sizes.len()];
    if let Some(atom) = optional(&table, b"stss")? {
        let count = table_count(atom.data, 4, 4)?;
        for index in 0..count {
            let sample = usize::try_from(u32_at(atom.data, 8 + index * 4)?).map_err(invalid)?;
            let value = sync
                .get_mut(
                    sample
                        .checked_sub(1)
                        .ok_or_else(|| invalid("Invalid sync sample number."))?,
                )
                .ok_or_else(|| invalid("Sync sample is out of range."))?;
            *value = true;
        }
    }
    let (shift, mut presentation_end, delay) = edit_window(atoms, timescale, movie_scale)?;
    let mut dts = 0_u64;
    let mut samples = Vec::with_capacity(sizes.len());
    for index in 0..sizes.len() {
        let duration = u32::try_from(durations[index]).map_err(invalid)?;
        if duration == 0 {
            return Err(invalid("Video samples must have positive durations."));
        }
        let pts = i64::try_from(dts)
            .map_err(invalid)?
            .checked_add(offsets[index])
            .and_then(|pts| pts.checked_sub(shift))
            .ok_or_else(|| invalid("Video timestamps overflow."))?;
        samples.push(Sample {
            visible: true,
            offset: positions[index],
            size: sizes[index],
            dts,
            pts,
            duration,
            sync: sync[index],
        });
        dts = dts
            .checked_add(u64::from(duration))
            .ok_or_else(|| invalid("Video duration overflows."))?;
    }
    if codec == VideoCodec::Mjpeg {
        presentation_end = jpeg::align_edit(&mut samples, delay, presentation_end)?;
    }
    // Reordered VFR uses presentation intervals; a single STTS run remains
    // fixed-duration even when an edit leaves gaps in the visible timeline.
    if optional(&table, b"ctts")?.is_some() && u32_at(required(&table, b"stts")?.data, 4)? > 1 {
        presentation_durations(&mut samples);
    }
    let rotation_cw = rotation(required(atoms, b"tkhd")?.data)?;
    Ok(Movie {
        container: Container::IsoBmff,
        codec,
        width,
        height,
        timescale,
        samples,
        sequence_parameters,
        picture_parameters,
        length_size,
        rotation_cw,
        presentation_end,
    })
}

fn children(mut bytes: &[u8]) -> io::Result<Vec<Atom<'_>>> {
    let mut atoms = Vec::new();
    while !bytes.is_empty() {
        if atoms.len() >= 4096 {
            return Err(invalid("Metadata has too many child atoms."));
        }
        let mut size = u64::from(u32_at(bytes, 0)?);
        let kind = field(bytes, 4, 4)?.try_into().map_err(invalid)?;
        let mut header = 8;
        if size == 1 {
            size = u64_at(bytes, 8)?;
            header = 16;
        } else if size == 0 {
            size = bytes.len() as u64;
        }
        let size = usize::try_from(size).map_err(invalid)?;
        if size < header || size > bytes.len() {
            return Err(invalid("Invalid metadata atom length."));
        }
        atoms.push(Atom {
            kind,
            data: &bytes[header..size],
        });
        bytes = &bytes[size..];
    }
    Ok(atoms)
}
fn optional<'a>(atoms: &[Atom<'a>], kind: &[u8]) -> io::Result<Option<Atom<'a>>> {
    let mut found = atoms.iter().filter(|atom| atom.kind == kind);
    let first = found.next().copied();
    if found.next().is_some() {
        return Err(invalid("Duplicate required metadata atom."));
    }
    Ok(first)
}
fn required<'a>(atoms: &[Atom<'a>], kind: &[u8]) -> io::Result<Atom<'a>> {
    optional(atoms, kind)?.ok_or_else(|| {
        invalid(format!(
            "Missing video metadata atom {}.",
            String::from_utf8_lossy(kind)
        ))
    })
}
fn media_timescale(bytes: &[u8]) -> io::Result<u32> {
    let offset = match field(bytes, 0, 1)?[0] {
        0 => 12,
        1 => 20,
        _ => return Err(invalid("Unsupported media header version.")),
    };
    let scale = u32_at(bytes, offset)?;
    if scale == 0 {
        return Err(invalid("Video timescale cannot be zero."));
    }
    Ok(scale)
}
fn sample_sizes(bytes: &[u8]) -> io::Result<Vec<u32>> {
    let fixed = u32_at(bytes, 4)?;
    let count = usize::try_from(u32_at(bytes, 8)?).map_err(invalid)?;
    if count == 0 || count > MAX_SAMPLES {
        return Err(invalid(
            "Video sample count is empty or exceeds one million.",
        ));
    }
    if fixed == 0 {
        field(
            bytes,
            12,
            count
                .checked_mul(4)
                .ok_or_else(|| invalid("Sample table overflow."))?,
        )?;
    }
    let mut sizes = Vec::with_capacity(count);
    for index in 0..count {
        let size = if fixed == 0 {
            u32_at(bytes, 12 + index * 4)?
        } else {
            fixed
        };
        if size == 0 || size > MAX_SAMPLE_BYTES {
            return Err(invalid("Video sample is empty or exceeds 16 MiB."));
        }
        sizes.push(size);
    }
    Ok(sizes)
}
fn table_count(bytes: &[u8], offset: usize, stride: usize) -> io::Result<usize> {
    let count = usize::try_from(u32_at(bytes, offset)?).map_err(invalid)?;
    if count > MAX_SAMPLES {
        return Err(invalid("Video table count exceeds one million."));
    }
    field(
        bytes,
        offset + 4,
        count
            .checked_mul(stride)
            .ok_or_else(|| invalid("Video table size overflows."))?,
    )?;
    Ok(count)
}
fn expand_table(bytes: &[u8], samples: usize, signed: bool) -> io::Result<Vec<i64>> {
    let version = field(bytes, 0, 1)?[0];
    if version > u8::from(signed) {
        return Err(invalid("Unsupported timestamp table version."));
    }
    let count = table_count(bytes, 4, 8)?;
    let mut values = Vec::with_capacity(samples);
    for index in 0..count {
        let repeat = usize::try_from(u32_at(bytes, 8 + index * 8)?).map_err(invalid)?;
        if repeat > samples - values.len() {
            return Err(invalid("Timestamp table exceeds sample count."));
        }
        let value = if signed && version == 1 {
            i64::from(i32::from_be_bytes(
                field(bytes, 12 + index * 8, 4)?
                    .try_into()
                    .map_err(invalid)?,
            ))
        } else {
            i64::from(u32_at(bytes, 12 + index * 8)?)
        };
        values.extend(std::iter::repeat_n(value, repeat));
    }
    if values.len() != samples {
        return Err(invalid("Timestamp table does not cover every sample."));
    }
    Ok(values)
}
fn chunk_offsets(table: &[Atom<'_>]) -> io::Result<Vec<u64>> {
    let narrow = optional(table, b"stco")?;
    let wide = optional(table, b"co64")?;
    let (atom, stride) = match (narrow, wide) {
        (Some(atom), None) => (atom, 4),
        (None, Some(atom)) => (atom, 8),
        _ => return Err(invalid("Choose exactly one chunk-offset table.")),
    };
    let count = table_count(atom.data, 4, stride)?;
    (0..count)
        .map(|index| {
            if stride == 4 {
                Ok(u64::from(u32_at(atom.data, 8 + index * stride)?))
            } else {
                u64_at(atom.data, 8 + index * stride)
            }
        })
        .collect()
}
fn sample_positions(
    bytes: &[u8],
    chunks: &[u64],
    sizes: &[u32],
    media: &[(u64, u64)],
) -> io::Result<Vec<u64>> {
    let count = table_count(bytes, 4, 12)?;
    if count == 0 || chunks.is_empty() {
        return Err(invalid("Video has no sample-to-chunk mapping."));
    }
    let mut mapping = Vec::with_capacity(count);
    for index in 0..count {
        let first = usize::try_from(u32_at(bytes, 8 + index * 12)?).map_err(invalid)?;
        let samples = usize::try_from(u32_at(bytes, 12 + index * 12)?).map_err(invalid)?;
        if first == 0
            || first > chunks.len()
            || samples == 0
            || samples > sizes.len()
            || u32_at(bytes, 16 + index * 12)? != 1
            || mapping.last().is_some_and(|&(old, _)| old >= first)
        {
            return Err(invalid("Invalid sample-to-chunk mapping."));
        }
        mapping.push((first, samples));
    }
    if mapping[0].0 != 1 {
        return Err(invalid("Sample mapping must begin at chunk one."));
    }
    let mut output = Vec::with_capacity(sizes.len());
    let mut entry = 0;
    for (index, &chunk) in chunks.iter().enumerate() {
        while entry + 1 < mapping.len() && mapping[entry + 1].0 <= index + 1 {
            entry += 1;
        }
        let mut offset = chunk;
        for _ in 0..mapping[entry].1 {
            let size = *sizes
                .get(output.len())
                .ok_or_else(|| invalid("Chunk mapping exceeds sample count."))?;
            let end = offset
                .checked_add(u64::from(size))
                .ok_or_else(|| invalid("Sample position overflows."))?;
            let region = media.partition_point(|&(start, _)| start <= offset);
            if region == 0
                || !media
                    .get(region - 1)
                    .is_some_and(|&(start, limit)| offset >= start && end <= limit)
            {
                return Err(invalid("Video sample is outside media data."));
            }
            output.push(offset);
            offset = end;
        }
    }
    if output.len() != sizes.len() {
        return Err(invalid("Chunk mapping does not cover every sample."));
    }
    Ok(output)
}

pub(crate) type Parameters = (u8, Vec<Vec<u8>>, Vec<Vec<u8>>);
pub(crate) fn avc_config(bytes: &[u8]) -> io::Result<Parameters> {
    if bytes.len() > 256 * 1024 || field(bytes, 0, 1)? != [1] {
        return Err(invalid("Invalid AVC configuration."));
    }
    let length_size = (field(bytes, 4, 1)?[0] & 3) + 1;
    let count = usize::from(field(bytes, 5, 1)?[0] & 31);
    let mut cursor = 6;
    let sequences = parameters(bytes, &mut cursor, count, 7)?;
    let count = usize::from(field(bytes, cursor, 1)?[0]);
    cursor += 1;
    let pictures = parameters(bytes, &mut cursor, count, 8)?;
    if sequences.is_empty() || pictures.is_empty() {
        return Err(invalid(
            "AVC configuration needs sequence and picture parameters.",
        ));
    }
    Ok((length_size, sequences, pictures))
}
fn parameters(
    bytes: &[u8],
    cursor: &mut usize,
    count: usize,
    kind: u8,
) -> io::Result<Vec<Vec<u8>>> {
    let mut output = Vec::with_capacity(count);
    for _ in 0..count {
        let size = usize::from(u16_at(bytes, *cursor)?);
        *cursor += 2;
        let data = field(bytes, *cursor, size)?;
        if data.first().is_none_or(|byte| byte & 31 != kind) {
            return Err(invalid("Invalid AVC parameter-set type."));
        }
        output.push(data.to_vec());
        *cursor += size;
    }
    Ok(output)
}
fn edit_window(
    atoms: &[Atom<'_>],
    timescale: u32,
    movie_scale: u32,
) -> io::Result<(i64, Option<i64>, i64)> {
    let Some(edit_container) = optional(atoms, b"edts")? else {
        return Ok((0, None, 0));
    };
    let edits = children(edit_container.data)?;
    let bytes = required(&edits, b"elst")?.data;
    let version = field(bytes, 0, 1)?[0];
    let stride = match version {
        0 => 12,
        1 => 20,
        _ => return Err(invalid("Unsupported edit list version.")),
    };
    let count = table_count(bytes, 4, stride)?;
    if count == 0 || count > 2 {
        return Err(invalid("Complex movie edits are not yet qualified."));
    }
    let mut leading = 0_u64;
    for index in 0..count {
        let start = 8 + index * stride;
        let (duration, time, rate) = if version == 0 {
            (
                u64::from(u32_at(bytes, start)?),
                i64::from(i32::from_be_bytes(
                    field(bytes, start + 4, 4)?.try_into().map_err(invalid)?,
                )),
                start + 8,
            )
        } else {
            (
                u64_at(bytes, start)?,
                i64::from_be_bytes(field(bytes, start + 8, 8)?.try_into().map_err(invalid)?),
                start + 16,
            )
        };
        if field(bytes, rate, 4)? != [0, 1, 0, 0] {
            return Err(invalid("Variable-rate movie edits are not yet qualified."));
        }
        if time == -1 && index == 0 && count == 2 {
            leading = duration;
            continue;
        }
        if time < 0 || index + 1 != count {
            return Err(invalid("Unsupported movie edit timeline."));
        }
        let delay = i128::from(leading) * i128::from(timescale) / i128::from(movie_scale);
        let end = (i128::from(leading) + i128::from(duration)) * i128::from(timescale)
            / i128::from(movie_scale);
        return Ok((
            i64::try_from(i128::from(time) - delay).map_err(invalid)?,
            Some(i64::try_from(end).map_err(invalid)?),
            i64::try_from(delay).map_err(invalid)?,
        ));
    }
    Err(invalid("Movie edit has no media segment."))
}
fn rotation(bytes: &[u8]) -> io::Result<u16> {
    let offset = match field(bytes, 0, 1)?[0] {
        0 => 40,
        1 => 52,
        _ => return Err(invalid("Unsupported track header version.")),
    };
    let signed = |offset| -> io::Result<i32> {
        Ok(i32::from_be_bytes(
            field(bytes, offset, 4)?.try_into().map_err(invalid)?,
        ))
    };
    let values = (
        signed(offset)?,
        signed(offset + 4)?,
        signed(offset + 12)?,
        signed(offset + 16)?,
    );
    match values {
        (65536, 0, 0, 65536) => Ok(0),
        (0, 65536, -65536, 0) => Ok(90),
        (-65536, 0, 0, -65536) => Ok(180),
        (0, -65536, 65536, 0) => Ok(270),
        _ => Err(invalid(
            "Nonorthogonal display matrices are not yet qualified.",
        )),
    }
}
fn field(bytes: &[u8], offset: usize, length: usize) -> io::Result<&[u8]> {
    bytes
        .get(
            offset
                ..offset
                    .checked_add(length)
                    .ok_or_else(|| invalid("Metadata offset overflows."))?,
        )
        .ok_or_else(|| invalid("Video metadata is truncated."))
}
fn u16_at(bytes: &[u8], offset: usize) -> io::Result<u16> {
    Ok(u16::from_be_bytes(
        field(bytes, offset, 2)?.try_into().map_err(invalid)?,
    ))
}
fn u32_at(bytes: &[u8], offset: usize) -> io::Result<u32> {
    Ok(u32::from_be_bytes(
        field(bytes, offset, 4)?.try_into().map_err(invalid)?,
    ))
}
fn u64_at(bytes: &[u8], offset: usize) -> io::Result<u64> {
    Ok(u64::from_be_bytes(
        field(bytes, offset, 8)?.try_into().map_err(invalid)?,
    ))
}
fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn reads_native_clip_offsets_dimensions_and_frame_timing() {
        let bytes = crate::video::encode_mp4(
            Cursor::new(Vec::new()),
            (0..3).map(|_| Ok(rusty_h264_common::YuvFrame::black(16, 32))),
            16,
            32,
        )
        .unwrap()
        .into_inner();
        let movie = inspect(&mut Cursor::new(&bytes)).unwrap();
        assert_eq!(
            (
                movie.width,
                movie.height,
                movie.timescale,
                movie.samples.len()
            ),
            (16, 32, 24, 3)
        );
        assert_eq!(movie.rotation_cw, 0);
        assert_eq!(movie.length_size, 4);
        for (index, sample) in movie.samples.iter().enumerate() {
            assert_eq!(sample.pts, i64::try_from(index).unwrap());
            assert_eq!(sample.duration, 1);
            assert!(sample.offset + u64::from(sample.size) <= bytes.len() as u64);
        }
    }
    #[test]
    fn rejects_oversized_counts_truncated_atoms_and_offsets_outside_media() {
        assert!(children(&[0, 0, 0, 7, b'f', b'r', b'e', b'e']).is_err());
        assert!(sample_sizes(&[0, 0, 0, 0, 0, 0, 0, 1, 255, 255, 255, 255]).is_err());
        assert!(
            expand_table(
                &[0, 0, 0, 0, 0, 0, 0, 1, 255, 255, 255, 255, 0, 0, 0, 1],
                3,
                false
            )
            .is_err()
        );
        let mut bytes = crate::video::encode_mp4(
            Cursor::new(Vec::new()),
            [Ok(rusty_h264_common::YuvFrame::black(16, 16))],
            16,
            16,
        )
        .unwrap()
        .into_inner();
        let position = bytes
            .windows(4)
            .position(|window| window == b"stco")
            .unwrap()
            + 12;
        bytes[position..position + 4].copy_from_slice(&0_u32.to_be_bytes());
        assert!(inspect(&mut Cursor::new(bytes)).is_err());
    }
}
