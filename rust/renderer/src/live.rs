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
        let keys = required_keys(&face);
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

    /// Create a legacy overlay without the portable Face's 350-run mask limit.
    ///
    /// # Errors
    /// Returns invalid refresh interval errors.
    pub fn legacy(face: CompiledFace, assets: RenderAssets) -> Result<Self, LiveError> {
        let mut live = Self::new(face, assets, None)?;
        live.refresh = FrameRefresh::new(480, 480, false);
        Ok(live)
    }

    /// Check normal and extreme reference readings before committing a Face.
    ///
    /// # Errors
    /// Returns render errors or a Face-mask budget violation.
    pub fn check_budget(&mut self) -> Result<(), LiveError> {
        for extreme in [false, true] {
            let mut metrics = RenderMetrics::default();
            for (key, value, unit, rate) in [
                (
                    "cpu.freq",
                    if extreme { 5999.0 } else { 4250.0 },
                    "MHz",
                    0.0,
                ),
                ("cpu.temp", if extreme { 100.0 } else { 55.0 }, "°C", 0.55),
                ("gpu.temp", if extreme { 100.0 } else { 60.0 }, "°C", 0.6),
                (
                    "cpu.load",
                    if extreme { 100.0 } else { 42.0 },
                    "%",
                    if extreme { 1.0 } else { 0.42 },
                ),
                (
                    "mem.load",
                    if extreme { 100.0 } else { 36.0 },
                    "%",
                    if extreme { 1.0 } else { 0.36 },
                ),
                ("mem.used", if extreme { 128.0 } else { 12.5 }, "GB", 0.36),
            ] {
                metrics.samples.insert(
                    key.into(),
                    crate::Sample {
                        value: Some(value),
                        unit: unit.into(),
                        rate,
                        text: None,
                        history: Vec::new(),
                    },
                );
            }
            for (key, text) in [
                ("clock.time", if extreme { "23:58" } else { "14:35" }),
                ("clock.date", "Nov 29"),
            ] {
                metrics.samples.insert(
                    key.into(),
                    crate::Sample {
                        text: Some(text.into()),
                        ..crate::Sample::default()
                    },
                );
            }
            let pixels = self
                .renderer
                .render(&self.face, &metrics, &self.assets, 480, 480)
                .map_err(LiveError::Render)?;
            let frame = lumi_protocol::encode_overlay(&pixels, 480, 480, 65_000)
                .map_err(|error| LiveError::Invalid(error.to_string()))?;
            if frame.mask.len() / 5 > crate::refresh::FACE_MASK_BUDGET {
                return Err(LiveError::Invalid("Face is too complex for the panel's overlay mask (limit 350 runs). Simplify its widgets or backings.".into()));
            }
        }
        Ok(())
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
            .map_err(|error| LiveError::Invalid(error.to_string()))?;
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

/// Collect deterministic, deduplicated sensor dependencies for rendering and previews.
#[must_use]
pub fn required_keys(face: &CompiledFace) -> Vec<String> {
    face.widgets
        .iter()
        .flat_map(|widget| {
            let mut keys: Vec<_> = ["data", "fallback"]
                .into_iter()
                .filter_map(move |field| {
                    widget[field]
                        .as_str()
                        .filter(|key| !key.is_empty())
                        .map(str::to_owned)
                })
                .collect();
            if widget["type"] == "analog" {
                keys.extend(["clock.hour".into(), "clock.minute".into()]);
                if widget["show_second"] != false {
                    keys.push("clock.second".into());
                }
            }
            keys
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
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
    fn legacy_layouts_subscribe_analog_hands_and_do_not_apply_face_mask_budget() {
        let assets = RenderAssets {
            assets: BTreeMap::new(),
            default_font: Vec::new(),
        };
        let face = CompiledFace {
            id: "legacy".into(),
            label: "legacy".into(),
            strict: false,
            interval_seconds: 1.0,
            widgets: vec![
                serde_json::json!({"type":"plate","rect":[0,0,1,480],"radius":0}),
                serde_json::json!({"type":"plate","rect":[2,0,1,480],"radius":0}),
            ],
        };
        let mut legacy = LiveFace::legacy(face.clone(), assets.clone()).unwrap();
        let outcome = legacy
            .render_tick(&RenderMetrics::default(), now(), |frame| {
                assert!(frame.mask.len() / 5 > 350);
                Ok(())
            })
            .unwrap();
        assert_eq!(outcome, FrameOutcome::Sent);
        let mut portable = LiveFace::new(face.clone(), assets.clone(), None).unwrap();
        assert_eq!(
            portable
                .render_tick(&RenderMetrics::default(), now(), |_| panic!(
                    "over-budget portable frame was sent"
                ))
                .unwrap(),
            FrameOutcome::OverBudget
        );
        let analog = LiveFace::legacy(
            CompiledFace {
                widgets: vec![serde_json::json!({"type":"analog"})],
                ..face
            },
            assets,
        )
        .unwrap();
        assert_eq!(
            analog.keys(),
            ["clock.hour", "clock.minute", "clock.second"]
        );
        assert_eq!(analog.interval(now()), Duration::from_secs(1));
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

    #[test]
    fn preflight_rejects_fragmented_faces_before_transfer() {
        let mut live = clock_face();
        live.face.widgets = (0..32).map(|index| json!({"type":"plate", "rect":[index * 2,0,1,400],"radius":0,"color":"#FFFFFF","alpha":255})).collect();
        assert!(matches!(live.check_budget(), Err(LiveError::Invalid(_))));
    }
}
