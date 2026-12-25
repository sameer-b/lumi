//! Bounded reference CFR selection, including prior-frame holds and EOF flush.
use crate::decode::Frame;
use rusty_h264_common::YuvFrame;
use std::{io, sync::Arc};
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
#[derive(Default)]
struct Schedule {
    rate: u32,
    tick: u64,
    origin: Option<(i64, u32)>,
    fixed_point_pts: bool,
    history: [u64; 3],
}
impl Schedule {
    fn push<P>(&mut self, frame: &Frame<P>) -> io::Result<(u64, u64)> {
        let scale = i128::from(frame.timescale);
        if scale == 0 {
            return Err(invalid("Zero source timescale."));
        }
        let (origin, origin_scale) = *self.origin.get_or_insert((frame.pts, frame.timescale));
        if origin_scale != frame.timescale {
            return Err(invalid("Changing source timescales are not qualified."));
        }
        let source_pts = (i128::from(frame.pts) - i128::from(origin)) * i128::from(self.rate);
        let (mut drift, delta, scale) = if self.fixed_point_pts {
            // FFmpeg n9.1 adjust_frame_pts_to_encoder_tb: a 16-bit
            // sub-tick rescale plus a signed 1/2^17 bias off integer ticks.
            // Preserve that rounding for AVI's explicit zero clock.
            let fine = source_pts * 65_536;
            let fine = ((fine.abs() + scale / 2) / scale) * fine.signum();
            let bias = if fine % 65_536 == 0 { 0 } else { fine.signum() };
            let units = 131_072;
            let drift = (fine * 2 + bias) * scale - i128::from(self.tick) * scale * units;
            (
                drift,
                drift + i128::from(frame.duration) * i128::from(self.rate) * units,
                scale * units,
            )
        } else {
            let drift = source_pts - i128::from(self.tick) * scale;
            (
                drift,
                drift + i128::from(frame.duration) * i128::from(self.rate),
                scale,
            )
        };
        if drift < 0 && delta > 0 {
            drift = 0;
        }
        let total = if delta * 10 < -11 * scale {
            0
        } else if delta * 10 > 11 * scale {
            nearest_even(delta, scale)?
        } else {
            1
        };
        let previous = if drift * 10 > 11 * scale {
            nearest_even(drift * 5 - 3 * scale, scale * 5)?.min(total)
        } else {
            0
        };
        self.history.rotate_right(1);
        self.history[0] = previous;
        self.tick = self
            .tick
            .checked_add(total)
            .ok_or_else(|| invalid("CFR output count overflows."))?;
        Ok((previous, total - previous))
    }
    fn finish(&mut self) -> u64 {
        let mut sorted = self.history;
        sorted.sort_unstable();
        sorted[1]
    }
}
fn nearest_even(numerator: i128, denominator: i128) -> io::Result<u64> {
    let whole = numerator / denominator;
    let remainder = numerator % denominator;
    u64::try_from(
        whole
            + i128::from(
                remainder * 2 > denominator || (remainder * 2 == denominator && whole % 2 != 0),
            ),
    )
    .map_err(|_| invalid("CFR repetition count overflows."))
}
struct Pending<P, T> {
    raw: Option<P>,
    mapped: Option<Arc<T>>,
}
impl<P, T> Pending<P, T> {
    fn image<F: FnMut(P) -> io::Result<T>>(&mut self, map: &mut F) -> io::Result<Arc<T>> {
        if self.mapped.is_none() {
            self.mapped = Some(Arc::new(map(self
                .raw
                .take()
                .ok_or_else(|| invalid("Missing source frame."))?)?));
        }
        self.mapped
            .clone()
            .ok_or_else(|| invalid("Missing mapped frame."))
    }
}
pub(crate) struct Resampled<I, F, T, P = YuvFrame> {
    source: I,
    map: F,
    schedule: Schedule,
    previous: Option<Pending<P, T>>,
    current: Option<Pending<P, T>>,
    previous_left: u64,
    current_left: u64,
    ended: bool,
    done: bool,
}
impl<I, F, T, P> Resampled<I, F, T, P>
where
    I: Iterator<Item = io::Result<Frame<P>>>,
    F: FnMut(P) -> io::Result<T>,
{
    pub(crate) fn new(source: I, rate: u32, map: F) -> Self {
        Self {
            source,
            map,
            schedule: Schedule {
                rate,
                ..Schedule::default()
            },
            previous: None,
            current: None,
            previous_left: 0,
            current_left: 0,
            ended: false,
            done: false,
        }
    }
    pub(crate) fn with_origin(mut self, origin: Option<(i64, u32)>) -> Self {
        self.schedule.origin = origin;
        self.schedule.fixed_point_pts = origin.is_some();
        self
    }
    fn frame(&mut self) -> io::Result<Option<Arc<T>>> {
        loop {
            if self.previous_left > 0 {
                self.previous_left -= 1;
                return self
                    .previous
                    .as_mut()
                    .ok_or_else(|| invalid("Missing prior CFR frame."))?
                    .image(&mut self.map)
                    .map(Some);
            }
            if self.current_left > 0 {
                self.current_left -= 1;
                return self
                    .current
                    .as_mut()
                    .ok_or_else(|| invalid("Missing current CFR frame."))?
                    .image(&mut self.map)
                    .map(Some);
            }
            if self.ended {
                return Ok(None);
            }
            if let Some(frame) = self.source.next() {
                let frame = frame?;
                let (previous, current) = self.schedule.push(&frame)?;
                self.previous = self.current.take();
                self.current = Some(Pending {
                    raw: Some(frame.pixels),
                    mapped: None,
                });
                if self.previous.is_none() {
                    // A container may begin after its zero clock origin. The
                    // first picture supplies its own leading holds.
                    self.previous_left = 0;
                    self.current_left = previous + current;
                } else {
                    self.previous_left = previous;
                    self.current_left = current;
                }
            } else {
                self.ended = true;
                self.current_left = self.schedule.finish();
            }
        }
    }
}
impl<I, F, T, P> Iterator for Resampled<I, F, T, P>
where
    I: Iterator<Item = io::Result<Frame<P>>>,
    F: FnMut(P) -> io::Result<T>,
{
    type Item = io::Result<Arc<T>>;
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
    #[test]
    fn irregular_pts_duplicate_previous_frames_and_flush_the_reference_eof_median() {
        let source = [0, 1, 3, 7, 11]
            .into_iter()
            .enumerate()
            .map(|(index, pts)| {
                let mut pixels = YuvFrame::black(16, 16);
                pixels.y.fill(u8::try_from(index).unwrap());
                Ok(Frame {
                    pixels,
                    pts,
                    duration: 1,
                    timescale: 12,
                })
            });
        let frames: Vec<_> = Resampled::new(source, 24, Ok)
            .map(|f| f.unwrap().y[0])
            .collect();
        let expected: Vec<_> = [(0, 2), (1, 3), (2, 8), (3, 8), (4, 8)]
            .into_iter()
            .flat_map(|(id, count)| std::iter::repeat_n(id, count))
            .collect();
        assert_eq!(frames, expected);
    }
    #[test]
    fn maps_only_displayed_sources_once_and_reuses_their_pixels() {
        let source = (0..5).map(|pts| {
            Ok(Frame {
                pixels: YuvFrame::black(16, 16),
                pts,
                duration: 1,
                timescale: 5,
            })
        });
        let mut mapped = 0;
        let frames: Vec<_> = Resampled::new(source, 10, |pixels| {
            mapped += 1;
            Ok(pixels)
        })
        .map(Result::unwrap)
        .collect();
        assert_eq!(mapped, 5);
        assert_eq!(frames.len(), 10);
        assert!(Arc::ptr_eq(&frames[0], &frames[1]));
    }
}
