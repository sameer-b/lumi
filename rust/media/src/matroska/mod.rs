//! Native AVC/HEVC/VP8/VP9 Matroska indexing. Payloads remain in the pinned source descriptor.
mod ebml;
#[cfg(test)]
mod tests;
use crate::mp4_source::{MAX_SAMPLE_BYTES, Movie, Sample, VideoCodec};
use ebml::{Element, Input, invalid};
use std::io::{self, BufReader, Read, Seek};
const CLUSTER: u32 = 0x1f43_b675;
struct Track {
    codec: VideoCodec,
    number: u64,
    width: u16,
    height: u16,
    default_ns: u64,
    private: Vec<u8>,
}
fn top_level(id: u32) -> bool {
    matches!(
        id,
        CLUSTER
            | 0x1549_a966
            | 0x1654_ae6b
            | 0x114d_9b74
            | 0x1c53_bb6b
            | 0x1941_a469
            | 0x1043_a770
            | 0x1254_c367
    )
}
/// Inspect AVC/HEVC/VP8/VP9 Matroska or VP8/VP9 `WebM` with bounded metadata/sample indices.
/// # Errors
/// Rejects malformed boundaries, encryption/transforms, unsupported codecs,
/// lacing, timestamp scales and excessive metadata. Unsupported inputs are
/// explicit failures, never unconverted uploads.
pub fn inspect(source: &mut (impl Read + Seek)) -> io::Result<Movie> {
    let mut input = Input::new(BufReader::new(source))?;
    let length = input.length;
    let webm = read_header(&mut input)?;
    let segment = loop {
        let element = input
            .next(length)?
            .ok_or_else(|| invalid("Missing Matroska Segment."))?;
        if element.id == 0x1853_8067 {
            break element;
        }
        if element.id != 0xec {
            return Err(invalid("Unexpected element before Matroska Segment."));
        }
        input.seek(element.end)?;
    };
    let mut track = None;
    let mut scale_ns = 1_000_000;
    let mut clusters = Vec::new();
    let mut info_seen = false;
    input.seek(segment.data)?;
    while let Some(mut element) = input.next(segment.end)? {
        match element.id {
            0x1549_a966 => {
                if info_seen {
                    return Err(invalid("Multiple Matroska Info elements."));
                }
                info_seen = true;
                let mut timestamp_seen = false;
                for field in input.children(element)? {
                    if field.id == 0x002a_d7b1 {
                        if timestamp_seen {
                            return Err(invalid("Duplicate Matroska timestamp scale."));
                        }
                        timestamp_seen = true;
                        scale_ns = input.unsigned(field)?;
                    }
                }
            }
            0x1654_ae6b => {
                if track.is_some() {
                    return Err(invalid(
                        "Multiple Matroska Tracks elements are unsupported.",
                    ));
                }
                track = Some(read_track(&mut input, element)?);
            }
            0x1853_8067 => return Err(invalid("Multiple Matroska segments need qualification.")),
            CLUSTER => {
                if clusters.len() >= 65536 {
                    return Err(invalid("Too many Matroska clusters."));
                }
                if element.unknown {
                    element.end = unknown_cluster_end(&mut input, element)?;
                }
                clusters.push(element);
            }
            _ => {}
        }
        input.seek(element.end)?;
    }
    if scale_ns == 0 || scale_ns > 1_000_000_000 {
        return Err(invalid("Unsupported Matroska timestamp scale."));
    }
    let divisor = gcd(1_000_000_000, scale_ns);
    let factor = scale_ns / divisor;
    let timescale = u32::try_from(1_000_000_000 / divisor).map_err(io::Error::other)?;
    let track = track.ok_or_else(|| invalid("No Matroska video track."))?;
    if webm
        && !matches!(
            track.codec,
            VideoCodec::Av1 | VideoCodec::Vp8 | VideoCodec::Vp9
        )
    {
        return Err(invalid("Only AV1/VP8/VP9 WebM is qualified."));
    }
    let parameters = decoder_parameters(&track)?;
    let mut samples = Vec::new();
    for cluster in clusters {
        read_cluster(&mut input, cluster, &track, factor, divisor, &mut samples)?;
    }
    finish(&track, timescale, samples, parameters)
}
fn read_header<R: Read + Seek>(input: &mut Input<R>) -> io::Result<bool> {
    let length = input.length;
    let header = input
        .next(length)?
        .filter(|e| e.id == 0x1a45_dfa3)
        .ok_or_else(|| invalid("Missing EBML header."))?;
    let fields = input.children(header)?;
    let kind = fields
        .iter()
        .find(|e| e.id == 0x4282)
        .ok_or_else(|| invalid("Missing Matroska document type."))?;
    let kind = input.string(*kind)?;
    if !matches!(kind.as_str(), "matroska" | "webm") {
        return Err(invalid("Unsupported EBML document type."));
    }
    for field in fields {
        let maximum = match field.id {
            0x42f7 => Some(1),
            0x4285 | 0x42f2 => Some(4),
            0x42f3 => Some(8),
            _ => None,
        };
        if maximum
            .is_some_and(|maximum| input.unsigned(field).map_or(true, |value| value > maximum))
        {
            return Err(invalid(
                "Unsupported EBML document read version or VINT width.",
            ));
        }
    }
    input.seek(header.end)?;
    Ok(kind == "webm")
}

fn decoder_parameters(track: &Track) -> io::Result<crate::mp4_source::Parameters> {
    Ok(match track.codec {
        VideoCodec::Mjpeg => return Err(invalid("Matroska JPEG is not yet qualified.")),
        VideoCodec::Mpeg4 => (
            0,
            if track.private.is_empty() {
                Vec::new()
            } else {
                vec![track.private.clone()]
            },
            Vec::new(),
        ),
        VideoCodec::Avc => crate::mp4_source::avc_config(&track.private)?,
        VideoCodec::Hevc => crate::hevc::config(&track.private)?,
        VideoCodec::Av1 => crate::av1::config(&track.private)?,
        VideoCodec::Vp8 | VideoCodec::Vp9 => (0, Vec::new(), Vec::new()),
    })
}

fn finish(
    track: &Track,
    timescale: u32,
    mut samples: Vec<Sample>,
    parameters: crate::mp4_source::Parameters,
) -> io::Result<Movie> {
    let (length_size, sequence_parameters, picture_parameters) = parameters;
    let first = samples
        .iter()
        .map(|sample| sample.pts)
        .min()
        .ok_or_else(|| invalid("Matroska video has no frames."))?;
    for (index, sample) in samples.iter_mut().enumerate() {
        if track.codec != VideoCodec::Mpeg4 {
            sample.pts = sample
                .pts
                .checked_sub(first)
                .ok_or_else(|| invalid("Matroska timestamp overflow."))?;
        }
        sample.dts = u64::try_from(index).map_err(io::Error::other)?;
    }
    // VP8 has no intrinsic frame rate. Missing durations must stay zero,
    // as in the reference demuxer; inferring a hold changes CFR selection.
    if matches!(track.codec, VideoCodec::Avc | VideoCodec::Hevc)
        && samples.iter().any(|sample| sample.duration == 0)
    {
        let mut order: Vec<_> = samples.iter().map(|sample| sample.pts).collect();
        order.sort_unstable();
        let inferred = order
            .windows(2)
            .rev()
            .find_map(|v| u32::try_from(v[1] - v[0]).ok().filter(|v| *v > 0))
            .unwrap_or((timescale / 24).max(1));
        for sample in &mut samples {
            if sample.duration == 0 {
                sample.duration = inferred;
            }
        }
    }
    Ok(Movie {
        container: crate::mp4_source::Container::Matroska,
        codec: track.codec,
        width: track.width,
        height: track.height,
        timescale,
        samples,
        sequence_parameters,
        picture_parameters,
        length_size,
        rotation_cw: 0,
        presentation_end: None,
    })
}
fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
fn unknown_cluster_end<R: Read + Seek>(input: &mut Input<R>, cluster: Element) -> io::Result<u64> {
    input.seek(cluster.data)?;
    loop {
        let position = input.position()?;
        let Some(child) = input.next(cluster.end)? else {
            return Ok(cluster.end);
        };
        if top_level(child.id) {
            return Ok(position);
        }
        if child.unknown {
            return Err(invalid("Unsupported nested unknown-size master."));
        }
        input.seek(child.end)?;
    }
}
fn track_codec(codec: &str, private: Option<Vec<u8>>) -> io::Result<(VideoCodec, Vec<u8>)> {
    Ok(match codec {
        "V_MPEG4/ISO/SP" | "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/AP" => {
            (VideoCodec::Mpeg4, private.unwrap_or_default())
        }
        "V_MPEG4/ISO/AVC" => (
            VideoCodec::Avc,
            private.ok_or_else(|| invalid("Matroska AVC private parameters are missing."))?,
        ),
        "V_AV1" => (
            VideoCodec::Av1,
            private.ok_or_else(|| invalid("AV1 track has no decoder configuration."))?,
        ),
        "V_VP8" if private.as_ref().is_none_or(Vec::is_empty) => (VideoCodec::Vp8, Vec::new()),
        "V_VP9" if private.as_ref().is_none_or(Vec::is_empty) => (VideoCodec::Vp9, Vec::new()),
        "V_MPEGH/ISO/HEVC" => (
            VideoCodec::Hevc,
            private.ok_or_else(|| invalid("HEVC track has no decoder configuration."))?,
        ),
        _ => {
            return Err(invalid(
                "Unsupported Matroska video codec or private parameters.",
            ));
        }
    })
}
fn read_track<R: Read + Seek>(input: &mut Input<R>, tracks: Element) -> io::Result<Track> {
    let mut selected = None;
    for entry in input.children(tracks)?.into_iter().filter(|e| e.id == 0xae) {
        let fields = input.children(entry)?;
        let mut kind = 0;
        let mut enabled = true;
        for field in &fields {
            match field.id {
                0x83 => kind = input.unsigned(*field)?,
                0xb9 => enabled = input.unsigned(*field)? != 0,
                _ => {}
            }
        }
        if kind != 1 || !enabled {
            continue;
        }
        if selected.is_some() {
            return Err(invalid("Multiple enabled video tracks need qualification."));
        }
        let mut number = 0;
        let mut codec = String::new();
        let mut private = None;
        let mut default_ns = 0;
        let mut size = (0, 0);
        for field in fields {
            match field.id {
                0xd7 => number = input.unsigned(field)?,
                0x86 => codec = input.string(field)?,
                0x63a2 => private = Some(input.bytes(field, 256 * 1024)?),
                0x0023_e383 => default_ns = input.unsigned(field)?,
                0x56aa if input.unsigned(field)? != 0 => {
                    return Err(invalid("Matroska codec delay needs qualification."));
                }
                0x6d80 => {
                    return Err(invalid(
                        "Encoded/encrypted Matroska tracks need qualification.",
                    ));
                }
                0x0023_314f => {
                    let data = input.bytes(field, 8)?;
                    let scale = match data.len() {
                        4 => f64::from(f32::from_be_bytes(
                            data.as_slice().try_into().map_err(io::Error::other)?,
                        )),
                        8 => f64::from_be_bytes(
                            data.as_slice().try_into().map_err(io::Error::other)?,
                        ),
                        _ => return Err(invalid("Invalid track timestamp scale.")),
                    };
                    if !scale.is_finite() || (scale - 1.0).abs() > f64::EPSILON {
                        return Err(invalid(
                            "Nonstandard track timestamp scales need qualification.",
                        ));
                    }
                }
                0xe0 => {
                    for dimension in input.children(field)? {
                        match dimension.id {
                            0xb0 => {
                                size.0 = u16::try_from(input.unsigned(dimension)?)
                                    .map_err(io::Error::other)?;
                            }
                            0xba => {
                                size.1 = u16::try_from(input.unsigned(dimension)?)
                                    .map_err(io::Error::other)?;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if number == 0 || size.0 == 0 || size.1 == 0 {
            return Err(invalid("Unsupported Matroska track identity or geometry."));
        }
        let (codec, private) = track_codec(&codec, private)?;
        selected = Some(Track {
            codec,
            number,
            width: size.0,
            height: size.1,
            default_ns,
            private,
        });
    }
    selected.ok_or_else(|| invalid("No enabled supported video track."))
}
fn read_cluster<R: Read + Seek>(
    input: &mut Input<R>,
    cluster: Element,
    track: &Track,
    factor: u64,
    divisor: u64,
    samples: &mut Vec<Sample>,
) -> io::Result<()> {
    let mut timestamp = None;
    input.seek(cluster.data)?;
    while let Some(child) = input.next(cluster.end)? {
        if child.id == 0xe7 {
            timestamp = Some(input.unsigned(child)?);
            break;
        }
        input.seek(child.end)?;
    }
    let timestamp = timestamp.ok_or_else(|| invalid("Matroska cluster timestamp is missing."))?;
    input.seek(cluster.data)?;
    while let Some(child) = input.next(cluster.end)? {
        match child.id {
            0xa3 => block(
                input, child, track, timestamp, factor, divisor, None, true, samples,
            )?,
            0xa0 => {
                let mut payload = None;
                let mut duration = None;
                let mut keyframe = true;
                input.seek(child.data)?;
                while let Some(field) = input.next(child.end)? {
                    match field.id {
                        0xa1 => {
                            if payload.replace(field).is_some() {
                                return Err(invalid("Multiple blocks in one block group."));
                            }
                        }
                        0x9b => duration = Some(input.unsigned(field)?),
                        0xfb => keyframe = false,
                        0xa4 => {
                            return Err(invalid(
                                "Changing Matroska codec state needs qualification.",
                            ));
                        }
                        _ => {}
                    }
                    input.seek(field.end)?;
                }
                if let Some(payload) = payload {
                    block(
                        input, payload, track, timestamp, factor, divisor, duration, keyframe,
                        samples,
                    )?;
                }
            }
            _ => {}
        }
        input.seek(child.end)?;
    }
    Ok(())
}
#[allow(clippy::too_many_arguments)] // Keep the Matroska timing/source limits at the packet boundary.
fn block<R: Read + Seek>(
    input: &mut Input<R>,
    element: Element,
    track: &Track,
    cluster: u64,
    factor: u64,
    divisor: u64,
    duration: Option<u64>,
    keyframe: bool,
    samples: &mut Vec<Sample>,
) -> io::Result<()> {
    input.seek(element.data)?;
    let (number, _, _) = input.vint(false, 8)?;
    if input
        .position()?
        .checked_add(3)
        .is_none_or(|end| end > element.end)
    {
        return Err(invalid("Truncated Matroska block header."));
    }
    if number != track.number {
        return Ok(());
    }
    let mut header = [0; 3];
    input.source.read_exact(&mut header)?;
    if input.position()? > element.end {
        return Err(invalid("Truncated Matroska block header."));
    }
    if header[2] & 8 != 0 && track.codec == VideoCodec::Avc {
        return Err(invalid("Invisible AVC blocks need qualification."));
    }
    if header[2] & 6 != 0 {
        return Err(invalid("Video block lacing needs qualification."));
    }
    let pts = (i128::from(cluster) + i128::from(i16::from_be_bytes([header[0], header[1]])))
        * i128::from(factor);
    let offset = input.position()?;
    let size = u32::try_from(element.end - offset).map_err(io::Error::other)?;
    let maximum = if matches!(
        track.codec,
        VideoCodec::Av1 | VideoCodec::Vp8 | VideoCodec::Vp9 | VideoCodec::Hevc
    ) {
        crate::vp8::MAX_PACKETS
    } else {
        1_000_000
    };
    if size == 0 || size > MAX_SAMPLE_BYTES || samples.len() >= maximum {
        return Err(invalid("Matroska video packet exceeds its bound."));
    }
    let duration = duration.map_or(
        track.default_ns.saturating_add(divisor / 2) / divisor,
        |value| value.saturating_mul(factor),
    );
    samples.push(Sample {
        visible: header[2] & 8 == 0,
        offset,
        size,
        pts: i64::try_from(pts).map_err(io::Error::other)?,
        dts: 0,
        duration: u32::try_from(duration).map_err(io::Error::other)?,
        sync: keyframe && (element.id != 0xa3 || header[2] & 0x80 != 0),
    });
    Ok(())
}

#[cfg(test)]
mod decode_tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn native_matroska_avc_decode_preserves_b_frame_order_and_independent_pixels() {
        let bytes = include_bytes!("../../fixtures/avc-bframes.mkv");
        let movie = inspect(&mut Cursor::new(bytes)).unwrap();
        assert_eq!((movie.width, movie.height, movie.timescale), (48, 32, 1000));
        assert_eq!(movie.samples.len(), 12);
        assert!(movie.samples.windows(2).any(|v| v[0].pts > v[1].pts));
        let frames = crate::decode::Frames::open(Cursor::new(bytes)).unwrap();
        let mut raw = Vec::new();
        for frame in frames {
            let frame = frame.unwrap();
            raw.extend(frame.pixels.y);
            raw.extend(frame.pixels.u);
            raw.extend(frame.pixels.v);
        }
        assert_eq!(raw, include_bytes!("../../fixtures/avc-bframes.i420"));
    }
}
