//! Bounded per-packet AVI MJPEG decoding; preserve full-range component planes.
use crate::{
    decode::Frame,
    mp4_source::{MAX_SAMPLE_BYTES, Movie, VideoCodec},
    precision::Pixels,
};
use std::{
    io::{self, Read, Seek, SeekFrom},
    time::{Duration, Instant},
};
fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}
pub(crate) struct Frames<R> {
    source: R,
    movie: Movie,
    index: usize,
    done: bool,
    deadline: Instant,
}
impl<R: Read + Seek> Frames<R> {
    pub(crate) fn from_movie(source: R, movie: Movie) -> io::Result<Self> {
        if movie.codec != VideoCodec::Mjpeg
            || movie.timescale == 0
            || movie.samples.is_empty()
            || movie.samples.len() > 200_000
            || movie.width == 0
            || movie.height == 0
            || movie.width > 4096
            || movie.height > 2160
        {
            return Err(invalid("Unsupported MJPEG source geometry or timing."));
        }
        let mut previous = None;
        for sample in movie.samples.iter().filter(|sample| {
            sample.visible
                && sample.pts >= 0
                && movie.presentation_end.is_none_or(|end| sample.pts < end)
        }) {
            if sample.duration == 0 || previous.is_some_and(|pts| pts >= sample.pts) {
                return Err(invalid(
                    "JPEG presentation timestamps must increase with positive duration.",
                ));
            }
            previous = Some(sample.pts);
        }
        Ok(Self {
            source,
            movie,
            index: 0,
            done: false,
            deadline: Instant::now() + Duration::from_secs(600),
        })
    }
    pub(crate) fn movie(&self) -> &Movie {
        &self.movie
    }
    fn frame(&mut self) -> io::Result<Option<Frame<Pixels>>> {
        while let Some(sample) = self.movie.samples.get(self.index) {
            if sample.visible
                && sample.pts >= 0
                && self
                    .movie
                    .presentation_end
                    .is_none_or(|end| sample.pts < end)
            {
                break;
            }
            self.index += 1;
        }
        let Some(sample) = self.movie.samples.get(self.index) else {
            return Ok(None);
        };
        if Instant::now() >= self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "MJPEG decode exceeded 600 seconds.",
            ));
        }
        if sample.size == 0 || sample.size > MAX_SAMPLE_BYTES {
            return Err(invalid("MJPEG packet exceeds its bound."));
        }
        self.source.seek(SeekFrom::Start(sample.offset))?;
        let mut bytes = vec![0; usize::try_from(sample.size).map_err(invalid)?];
        self.source.read_exact(&mut bytes)?;
        let pixels = lumi_image::mjpeg::decode(&bytes)?;
        if pixels.planes[0].dimensions()
            != (u32::from(self.movie.width), u32::from(self.movie.height))
        {
            return Err(invalid("MJPEG picture dimensions changed."));
        }
        self.index += 1;
        Ok(Some(Frame {
            pixels: Pixels::Jpeg(pixels),
            pts: sample.pts,
            duration: sample.duration,
            timescale: self.movie.timescale,
        }))
    }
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
