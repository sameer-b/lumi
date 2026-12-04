//! Live Face rendering with shared sensor snapshots and persistent-frame policy.

use crate::clock_schedule::ClockSchedule;
use crate::refresh::{FrameOutcome, FrameRefresh};
use crate::{FaceRenderer, RenderAssets, RenderError, RenderMetrics};
use chrono::NaiveDateTime;
use lumi_face_core::compile::CompiledFace;
use lumi_protocol::EncodedOverlay;
use lumi_sensors::runtime::HubRuntime;
use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::time::Duration;

#[derive(Debug)]
pub enum LiveError {
    Render(RenderError),
    Transport(io::Error),
    Invalid(String),
}

impl fmt::Display for LiveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Render(error) => error.fmt(formatter),
            Self::Transport(error) => error.fmt(formatter),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}
impl std::error::Error for LiveError {}

pub struct LiveFace {
    face: CompiledFace,
    assets: RenderAssets,
    renderer: FaceRenderer,
    refresh: FrameRefresh,
    clock: ClockSchedule,
    keys: Vec<String>,
    sensor_interval: Option<f64>,
}

impl LiveFace {
    /// Prepare a live 480x480 Face. Pass a sensor interval only when explicitly
    /// configured, preserving the reference's default provider sampling periods.
    ///
    /// # Errors
    /// Returns an error for invalid render or sensor refresh intervals.
    pub fn new(
        face: CompiledFace,
        assets: RenderAssets,
        sensor_interval: Option<f64>,
    ) -> Result<Self, LiveError> {
        if sensor_interval
            .is_some_and(|seconds| !seconds.is_finite() || !(2.0..=60.0).contains(&seconds))
        {
            return Err(LiveError::Invalid(
                "Sensor update delay must be between 2 and 60 seconds.".into(),
            ));
        }
        let interval = Duration::try_from_secs_f64(face.interval_seconds)
            .map_err(|error| LiveError::Invalid(error.to_string()))?;
        if interval.is_zero() {
            return Err(LiveError::Invalid(
                "Face refresh interval must be positive.".into(),
            ));
        }
        let keys: Vec<String> = face
            .widgets
            .iter()
            .flat_map(|widget| {
                ["data", "fallback"].into_iter().filter_map(move |field| {
                    widget[field]
                        .as_str()
                        .filter(|key| !key.is_empty())
                        .map(str::to_owned)
                })
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(Self {
            clock: ClockSchedule::new(&keys, interval),
            face,
            assets,
            keys,
            sensor_interval,
            renderer: FaceRenderer::default(),
            refresh: FrameRefresh::new(480, 480, true),
        })
    }

    #[must_use]
    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    /// Poll through the shared hub, render, and send only changed/due frames.
    ///
    /// # Errors
    /// Returns sensor activation, render, or transport errors. Transport errors
    /// must be handed to the panel owner's connection-recovery flow.
    pub fn tick(
        &mut self,
        hub: &HubRuntime,
        now: NaiveDateTime,
        send: impl FnMut(&EncodedOverlay) -> io::Result<()>,
    ) -> Result<FrameOutcome, LiveError> {
        hub.activate(self.keys.clone(), self.sensor_interval)
            .map_err(|_| {
                LiveError::Invalid("Sensor update delay must be between 2 and 60 seconds.".into())
            })?;
        let metrics = RenderMetrics::from(&hub.snapshot(&self.keys, false));
        self.render_tick(&metrics, now, send)
    }

    /// Render a stable snapshot, also usable by previews and deterministic tests.
    ///
    /// # Errors
    /// Returns render or transport errors. A render failure retains the last
    /// successful frame; a failed transfer forces a full retry on the next tick.
    pub fn render_tick(
        &mut self,
        metrics: &RenderMetrics,
        now: NaiveDateTime,
        send: impl FnMut(&EncodedOverlay) -> io::Result<()>,
    ) -> Result<FrameOutcome, LiveError> {
        self.clock.record_checked(now, metrics);
        let pixels = self
            .renderer
            .render(&self.face, metrics, &self.assets, 480, 480)
            .map_err(|error| {
                self.refresh.record_render_failure();
                LiveError::Render(error)
            })?;
        match self.refresh.tick(&pixels, send) {
            Ok(outcome) => {
                if outcome == FrameOutcome::Sent {
                    self.clock.record_sent();
                }
                Ok(outcome)
            }
            Err(error) => {
                self.clock.invalidate_frame();
                Err(LiveError::Transport(error))
            }
        }
    }

    pub fn reset(&mut self) {
        self.refresh.reset();
        self.clock.invalidate_frame();
    }

    #[must_use]
    pub fn interval(&self, now: NaiveDateTime) -> Duration {
        self.clock.interval(now)
    }

    #[must_use]
    pub fn clock_changed(&self, now: NaiveDateTime) -> bool {
        self.clock.clock_changed(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_face_core::FaceDocument;
    use serde_json::json;
    use std::collections::BTreeMap;

    fn clock_face() -> LiveFace {
        let document = FaceDocument::parse(include_str!(
            "../../../src/lumi/face_data/minimal-focus.json"
        ))
        .unwrap();
        LiveFace::new(
            document.compile(None).unwrap(),
            RenderAssets {
                assets: BTreeMap::new(),
                default_font: lumi_face_core::font_catalog::bytes("inter")
                    .unwrap()
                    .to_vec(),
            },
            None,
        )
        .unwrap()
    }

    fn now() -> NaiveDateTime {
        NaiveDateTime::parse_from_str("2026-12-03 12:34:30", "%Y-%m-%d %H:%M:%S").unwrap()
    }

    fn metrics() -> RenderMetrics {
        RenderMetrics {
            samples: BTreeMap::from([
                (
                    "clock.time".into(),
                    crate::Sample {
                        text: Some("12:34".into()),
                        ..crate::Sample::default()
                    },
                ),
                (
                    "clock.date".into(),
                    crate::Sample {
                        text: Some("Dec 03".into()),
                        ..crate::Sample::default()
                    },
                ),
            ]),
        }
    }

    #[test]
    fn live_face_skips_unchanged_frames_and_retains_previous_after_render_error() {
        let mut live = clock_face();
        let metrics = metrics();
        assert_eq!(live.keys(), ["clock.date", "clock.time"]);
        assert_eq!(
            live.render_tick(&metrics, now(), |_| Ok(())).unwrap(),
            FrameOutcome::Sent
        );
        assert_eq!(live.interval(now()), Duration::from_secs(30));
        assert_eq!(
            live.render_tick(&metrics, now(), |_| panic!("unchanged frame sent"))
                .unwrap(),
            FrameOutcome::Unchanged
        );
        live.face.widgets.push(json!({"type":"invalid"}));
        assert!(matches!(
            live.render_tick(&metrics, now(), |_| panic!("failed render sent")),
            Err(LiveError::Render(_))
        ));
        live.face.widgets.pop();
        assert_eq!(
            live.render_tick(&metrics, now(), |_| panic!(
                "last frame lost after render error"
            ))
            .unwrap(),
            FrameOutcome::Unchanged
        );
    }

    #[test]
    fn transport_failure_forces_retry_and_reset_reestablishes_frame() {
        let mut live = clock_face();
        let metrics = metrics();
        assert!(matches!(
            live.render_tick(&metrics, now(), |_| Err(io::Error::from(
                io::ErrorKind::BrokenPipe
            ))),
            Err(LiveError::Transport(_))
        ));
        assert_eq!(live.interval(now()), Duration::from_secs(2));
        assert_eq!(
            live.render_tick(&metrics, now(), |_| Ok(())).unwrap(),
            FrameOutcome::Sent
        );
        live.reset();
        assert_eq!(
            live.render_tick(&metrics, now(), |_| Ok(())).unwrap(),
            FrameOutcome::Sent
        );
    }

    #[test]
    fn shared_clock_hub_supplies_text_to_complete_frame_pipeline() {
        let mut live = clock_face();
        let mut hub = HubRuntime::start(vec![Box::new(lumi_sensors::hub::ClockProvider)]).unwrap();
        let outcome = live
            .tick(&hub, now(), |frame| {
                assert_eq!(frame.bgra.len(), 480 * 480 * 4);
                assert!(frame.mask.len() >= 5);
                assert_eq!(frame.mask.len() % 5, 0);
                Ok(())
            })
            .unwrap();
        assert_eq!(outcome, FrameOutcome::Sent);
        hub.close();
    }

    #[test]
    fn selected_sensor_keeps_fallback_channel_in_active_subscription() {
        let mut live = clock_face();
        live.face.widgets[0]["data"] = json!("clock.custom");
        live.face.widgets[0]["fallback"] = json!("clock.time");
        let restored = LiveFace::new(live.face, live.assets, None).unwrap();
        assert_eq!(
            restored.keys(),
            ["clock.custom", "clock.date", "clock.time"]
        );
    }
}
