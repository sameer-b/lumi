//! Incremental qualified MPEG-4 Part 2 AVI preparation.
use crate::{
    decode::Frame,
    mp4_source::{MAX_SAMPLE_BYTES, Movie, VideoCodec},
};
use rusty_h264_common::YuvFrame;
use std::{
    collections::VecDeque,
    io::{self, Read, Seek, SeekFrom},
};
fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}
pub(crate) struct Frames<R> {
    source: R,
    movie: Movie,
    decoder: lumi_mpeg4::Decoder,
    index: usize,
    pending: VecDeque<Frame>,
    packed_packets: VecDeque<Vec<u8>>,
    shift: Option<i64>,
    duration: u32,
    last_output: Option<i64>,
    flushed: bool,
    done: bool,
}
impl<R: Read + Seek> Frames<R> {
    pub(crate) fn from_movie(source: R, movie: Movie) -> io::Result<Self> {
        let duration = movie
            .samples
            .first()
            .ok_or_else(|| invalid("Empty MPEG-4 movie."))?
            .duration;
        if movie.codec != VideoCodec::Mpeg4
            || movie.timescale == 0
            || duration == 0
            || movie.samples.len() > 200_000
            || movie.samples.iter().any(|s| {
                s.duration != duration || !s.visible || s.size == 0 || s.size > MAX_SAMPLE_BYTES
            })
        {
            return Err(invalid("Unqualified MPEG-4 AVI timing or packet bounds."));
        }
        let mut decoder = lumi_mpeg4::Decoder::new();
        for configuration in &movie.sequence_parameters {
            if !decoder.push(configuration)?.is_empty() {
                return Err(invalid("AVI configuration contains visible MPEG-4 frames."));
            }
        }
        Ok(Self {
            source,
            movie,
            decoder,
            index: 0,
            pending: VecDeque::new(),
            packed_packets: VecDeque::new(),
            shift: None,
            duration,
            last_output: None,
            flushed: false,
            done: false,
        })
    }
    pub(crate) fn movie(&self) -> &Movie {
        &self.movie
    }
    fn enqueue(
        &mut self,
        frames: Vec<lumi_mpeg4::Frame>,
        packet_dts: Option<i64>,
    ) -> io::Result<()> {
        for (index, frame) in frames.into_iter().enumerate() {
            if frame.width != usize::from(self.movie.width)
                || frame.height != usize::from(self.movie.height)
                || frame.timescale == 0
            {
                return Err(invalid("MPEG-4 output disagrees with AVI geometry."));
            }
            let numerator = i128::from(frame.pts) * i128::from(self.movie.timescale);
            if numerator % i128::from(frame.timescale) != 0 {
                return Err(invalid("MPEG-4 VOP timing does not fit AVI ticks."));
            }
            let pts = i64::try_from(numerator / i128::from(frame.timescale)).map_err(invalid)?;
            let low_delay = self
                .decoder
                .low_delay()
                .ok_or_else(|| invalid("AVI MPEG-4 requires an explicit low-delay declaration."))?;
            let pts = if low_delay {
                let shift = *self.shift.get_or_insert(self.movie.samples[0].pts - pts);
                pts.checked_add(shift)
                    .ok_or_else(|| invalid("MPEG-4 presentation time overflows."))?
            } else {
                // AVI lacks composition timestamps. Its best-effort clock is
                // the packet DTS at display emission, including packed units.
                let base = packet_dts.unwrap_or_else(|| {
                    self.last_output.map_or(self.movie.samples[0].pts, |last| {
                        last + i64::from(self.duration)
                    })
                });
                let delta = i64::try_from(index)
                    .map_err(invalid)?
                    .checked_mul(i64::from(self.duration))
                    .ok_or_else(|| invalid("MPEG-4 timestamp delta overflows."))?;
                let candidate = base
                    .checked_add(delta)
                    .ok_or_else(|| invalid("MPEG-4 presentation time overflows."))?;
                if let Some(last) = self.last_output {
                    candidate.max(
                        last.checked_add(i64::from(self.duration))
                            .ok_or_else(|| invalid("MPEG-4 presentation time overflows."))?,
                    )
                } else {
                    candidate
                }
            };
            if self.last_output.is_some_and(|last| last >= pts) {
                return Err(invalid(format!(
                    "AVI MPEG-4 presentation times must increase: {:?} -> {pts} (packet {packet_dts:?}, index {index}).",
                    self.last_output
                )));
            }
            self.last_output = Some(pts);
            let [y, u, v] = frame.planes;
            self.pending.push_back(Frame {
                pixels: YuvFrame {
                    width: frame.width,
                    height: frame.height,
                    y,
                    u,
                    v,
                },
                pts,
                duration: self.duration,
                timescale: self.movie.timescale,
            });
        }
        Ok(())
    }
    fn frame(&mut self) -> io::Result<Option<Frame>> {
        loop {
            if let Some(frame) = self.pending.pop_front() {
                return Ok(Some(frame));
            }
            if let Some(sample) = self.movie.samples.get(self.index) {
                self.index += 1;
                self.source.seek(SeekFrom::Start(sample.offset))?;
                let mut bytes = vec![0; usize::try_from(sample.size).map_err(invalid)?];
                self.source.read_exact(&mut bytes)?;
                let dts = i64::try_from(sample.dts).map_err(invalid)?;
                if !self.decoder.is_packed_placeholder(&bytes) {
                    let vops: Vec<_> = bytes
                        .windows(4)
                        .enumerate()
                        .filter_map(|(i, word)| (word == [0, 0, 1, 0xb6]).then_some(i))
                        .collect();
                    if vops.len() > 2 {
                        return Err(invalid("Too many pictures in one AVI MPEG-4 packet."));
                    }
                    if vops.len() == 2 {
                        if !self.decoder.is_packed() {
                            return Err(invalid(
                                "Multiple AVI pictures require packed stream metadata.",
                            ));
                        }
                        self.packed_packets.push_back(bytes[..vops[1]].to_vec());
                        self.packed_packets.push_back(bytes[vops[1]..].to_vec());
                    } else {
                        self.packed_packets.push_back(bytes);
                    }
                }
                let queued: usize = self.packed_packets.iter().map(Vec::len).sum();
                if self.packed_packets.len() > 4 || queued > 32 * 1024 * 1024 {
                    return Err(invalid("Packed AVI reorder queue exceeds its bound."));
                }
                let frames = if let Some(packet) = self.packed_packets.pop_front() {
                    self.decoder.push(&packet)?
                } else {
                    Vec::new()
                };
                self.enqueue(frames, Some(dts))?;
            } else if !self.flushed {
                self.flushed = true;
                // An unconsumed packed picture has no following AVI slot.
                // Match the reference: drop that tail, then release the anchor.
                self.packed_packets.clear();
                let frames = self.decoder.finish()?;
                self.enqueue(frames, None)?;
            } else {
                return Ok(None);
            }
        }
    }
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
                self.pending.clear();
                Some(Err(error))
            }
        }
    }
}
