//! Frame transfer policy matching the Python overlay renderer's refresh loop.

use lumi_protocol::{EncodedOverlay, encode_overlay};
use std::io;

pub const FACE_MASK_BUDGET: usize = 350;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameOutcome {
    Sent,
    Unchanged,
    OverBudget,
}

pub struct FrameRefresh {
    width: u32,
    height: u32,
    face_budget: bool,
    previous: Option<Vec<u8>>,
    ticks: u8,
}

impl FrameRefresh {
    #[must_use]
    pub fn new(width: u32, height: u32, face_budget: bool) -> Self {
        Self {
            width,
            height,
            face_budget,
            previous: None,
            ticks: 0,
        }
    }

    /// Force the next frame to reestablish the persistent overlay.
    pub fn reset(&mut self) {
        self.previous = None;
    }

    /// Count a failed render attempt without discarding the last good frame.
    /// The reference's 60-tick safety counter includes failed render attempts.
    pub fn record_render_failure(&mut self) {
        self.ticks = (self.ticks + 1) % 60;
    }

    /// Compare a rendered RGBA frame and transfer it if changed or periodically due.
    ///
    /// An over-budget changed frame preserves the last successful frame. A
    /// failed transfer invalidates history so the next tick always retries.
    ///
    /// # Errors
    /// Returns encoding errors or the transport error, allowing the owner to
    /// stop refreshing a lost serial connection and start its recovery flow.
    pub fn tick(
        &mut self,
        rgba: &[u8],
        mut send: impl FnMut(&EncodedOverlay) -> io::Result<()>,
    ) -> io::Result<FrameOutcome> {
        self.ticks = (self.ticks + 1) % 60;
        let changed = self.previous.as_deref() != Some(rgba);
        if !changed && self.ticks != 0 {
            return Ok(FrameOutcome::Unchanged);
        }
        let frame = encode_overlay(rgba, self.width, self.height, 65_000).map_err(|error| {
            self.previous = None;
            io::Error::new(io::ErrorKind::InvalidInput, error)
        })?;
        if changed && self.face_budget && frame.mask.len() / 5 > FACE_MASK_BUDGET {
            return Ok(FrameOutcome::OverBudget);
        }
        if let Err(error) = send(&frame) {
            self.previous = None;
            return Err(error);
        }
        self.previous = Some(rgba.to_vec());
        Ok(FrameOutcome::Sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_frames_skip_until_sixtieth_tick_and_reset_forces_send() {
        let mut refresh = FrameRefresh::new(1, 1, true);
        let pixels = [255, 10, 20, 255];
        let mut transfer_count = 0;
        let mut send = |_: &EncodedOverlay| {
            transfer_count += 1;
            Ok(())
        };
        assert_eq!(
            refresh.tick(&pixels, &mut send).unwrap(),
            FrameOutcome::Sent
        );
        for _ in 2..60 {
            assert_eq!(
                refresh.tick(&pixels, &mut send).unwrap(),
                FrameOutcome::Unchanged
            );
        }
        assert_eq!(
            refresh.tick(&pixels, &mut send).unwrap(),
            FrameOutcome::Sent
        );
        refresh.reset();
        assert_eq!(
            refresh.tick(&pixels, &mut send).unwrap(),
            FrameOutcome::Sent
        );
        assert_eq!(transfer_count, 3);
    }

    #[test]
    fn failed_transfer_retries_same_frame_and_overbudget_keeps_previous() {
        let mut refresh = FrameRefresh::new(702, 1, true);
        let mut valid = vec![0; 702 * 4];
        valid[3] = 255;
        assert!(
            refresh
                .tick(&valid, |_| Err(io::Error::from(io::ErrorKind::BrokenPipe)))
                .is_err()
        );
        assert_eq!(
            refresh.tick(&valid, |_| Ok(())).unwrap(),
            FrameOutcome::Sent
        );
        let mut too_complex = valid.clone();
        for index in (0..702).step_by(2) {
            too_complex[index * 4 + 3] = 255;
        }
        assert_eq!(
            refresh
                .tick(&too_complex, |_| panic!("over-budget frame reached device"))
                .unwrap(),
            FrameOutcome::OverBudget
        );
        assert_eq!(
            refresh
                .tick(&valid, |_| panic!("unchanged frame reached device"))
                .unwrap(),
            FrameOutcome::Unchanged
        );
    }

    #[test]
    fn safety_refresh_counter_includes_failed_render_attempts() {
        let mut refresh = FrameRefresh::new(1, 1, true);
        let pixels = [0, 0, 0, 255];
        assert_eq!(
            refresh.tick(&pixels, |_| Ok(())).unwrap(),
            FrameOutcome::Sent
        );
        for _ in 2..60 {
            refresh.record_render_failure();
        }
        assert_eq!(
            refresh.tick(&pixels, |_| Ok(())).unwrap(),
            FrameOutcome::Sent
        );
    }
}
