//! Wall-clock boundary scheduling matching the reference overlay renderer.

use crate::RenderMetrics;
use chrono::{NaiveDateTime, Timelike};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClockBucket {
    time: Option<String>,
    date: Option<String>,
}

enum ClockFields {
    None,
    Time,
    Date,
    TimeAndDate,
}

impl ClockFields {
    fn has_time(&self) -> bool {
        matches!(self, Self::Time | Self::TimeAndDate)
    }
    fn has_date(&self) -> bool {
        matches!(self, Self::Date | Self::TimeAndDate)
    }
}

pub struct ClockSchedule {
    clock_only: bool,
    fields: ClockFields,
    fallback: Duration,
    has_frame: bool,
    checked: Option<ClockBucket>,
    sent: Option<ClockBucket>,
}

impl ClockSchedule {
    #[must_use]
    pub fn new(keys: &[String], fallback: Duration) -> Self {
        Self {
            clock_only: !keys.is_empty()
                && keys
                    .iter()
                    .all(|key| matches!(key.as_str(), "clock.time" | "clock.date")),
            fields: match (
                keys.iter().any(|key| key == "clock.time"),
                keys.iter().any(|key| key == "clock.date"),
            ) {
                (true, true) => ClockFields::TimeAndDate,
                (true, false) => ClockFields::Time,
                (false, true) => ClockFields::Date,
                (false, false) => ClockFields::None,
            },
            fallback,
            has_frame: false,
            checked: None,
            sent: None,
        }
    }

    fn bucket(&self, now: NaiveDateTime) -> ClockBucket {
        ClockBucket {
            time: self
                .fields
                .has_time()
                .then(|| now.format("%H:%M").to_string()),
            date: self
                .fields
                .has_date()
                .then(|| now.format("%b %d").to_string()),
        }
    }

    /// Remember the bucket actually used for the latest render attempt.
    pub fn record_checked(&mut self, now: NaiveDateTime, metrics: &RenderMetrics) {
        if !self.clock_only {
            return;
        }
        let mut bucket = self.bucket(now);
        if self.fields.has_time() {
            if let Some(text) = metrics
                .samples
                .get("clock.time")
                .and_then(|sample| sample.text.as_ref())
            {
                bucket.time = Some(text.clone());
            }
        }
        if self.fields.has_date() {
            if let Some(text) = metrics
                .samples
                .get("clock.date")
                .and_then(|sample| sample.text.as_ref())
            {
                bucket.date = Some(text.clone());
            }
        }
        self.checked = Some(bucket);
    }

    /// Mark the most recently checked render as successfully sent.
    pub fn record_sent(&mut self) {
        self.has_frame = true;
        self.sent.clone_from(&self.checked);
    }

    /// Invalidate after media change or failed transport, forcing normal cadence.
    pub fn invalidate_frame(&mut self) {
        self.has_frame = false;
    }

    /// Detect wall-clock jumps independently of a monotonic next-frame deadline.
    #[must_use]
    pub fn clock_changed(&self, now: NaiveDateTime) -> bool {
        self.clock_only
            && self.has_frame
            && self
                .checked
                .as_ref()
                .is_some_and(|checked| *checked != self.bucket(now))
    }

    /// Return time to the next minute/day boundary for an unchanged clock-only frame.
    #[must_use]
    pub fn interval(&self, now: NaiveDateTime) -> Duration {
        if !self.clock_only || !self.has_frame || self.sent.as_ref() != Some(&self.bucket(now)) {
            return self.fallback;
        }
        let boundary = if self.fields.has_time() {
            now.with_second(0)
                .and_then(|value| value.with_nanosecond(0))
                .and_then(|value| value.checked_add_signed(chrono::Duration::minutes(1)))
        } else {
            now.date()
                .succ_opt()
                .and_then(|date| date.and_hms_opt(0, 0, 0))
        };
        boundary
            .and_then(|boundary| (boundary - now).to_std().ok())
            .map_or(self.fallback, |remaining| {
                remaining.max(Duration::from_millis(100))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f").unwrap()
    }

    #[test]
    fn minute_clock_sleeps_to_boundary_and_detects_wall_clock_jumps() {
        let fallback = Duration::from_secs(2);
        let mut schedule = ClockSchedule::new(&["clock.time".into()], fallback);
        let now = moment("2026-12-03 12:34:45.250");
        assert_eq!(schedule.interval(now), fallback);
        schedule.record_checked(now, &RenderMetrics::default());
        schedule.record_sent();
        assert_eq!(schedule.interval(now), Duration::from_millis(14_750));
        assert!(!schedule.clock_changed(moment("2026-12-03 12:34:59")));
        assert!(schedule.clock_changed(moment("2026-12-03 12:35:00")));
        assert!(schedule.clock_changed(moment("2026-12-03 11:34:45")));
        assert_eq!(schedule.interval(moment("2026-12-03 12:35:00")), fallback);
        schedule.invalidate_frame();
        assert_eq!(schedule.interval(now), fallback);
        assert!(!schedule.clock_changed(moment("2026-12-03 12:35:00")));
    }

    #[test]
    fn date_only_clock_uses_midnight_but_hardware_layouts_keep_configured_cadence() {
        let now = moment("2026-12-31 23:59:59.975");
        let mut schedule = ClockSchedule::new(&["clock.date".into()], Duration::from_secs(2));
        schedule.record_checked(now, &RenderMetrics::default());
        schedule.record_sent();
        assert_eq!(schedule.interval(now), Duration::from_millis(100));
        assert!(schedule.clock_changed(moment("2027-01-01 00:00:00")));
        let mut mixed = ClockSchedule::new(
            &["clock.time".into(), "cpu.load".into()],
            Duration::from_secs(5),
        );
        mixed.record_checked(now, &RenderMetrics::default());
        mixed.record_sent();
        assert_eq!(mixed.interval(now), Duration::from_secs(5));
        assert!(!mixed.clock_changed(moment("2027-01-01 00:00:00")));
    }

    #[test]
    fn rendered_sensor_text_controls_checked_bucket_like_reference() {
        let now = moment("2026-12-03 12:34:45");
        let mut schedule = ClockSchedule::new(&["clock.time".into()], Duration::from_secs(2));
        let mut metrics = RenderMetrics::default();
        metrics.samples.insert(
            "clock.time".into(),
            crate::Sample {
                text: Some("12:33".into()),
                ..crate::Sample::default()
            },
        );
        schedule.record_checked(now, &metrics);
        schedule.record_sent();
        assert!(schedule.clock_changed(now));
        assert_eq!(schedule.interval(now), Duration::from_secs(2));
    }
}
