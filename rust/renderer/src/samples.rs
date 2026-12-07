//! Fixed synthetic readings shared by previews and offline benchmarks.
use crate::{RenderMetrics, Sample};

/// Match the stable application's ordinary and worst-case sample readings.
#[must_use]
pub fn metrics(extreme: bool) -> RenderMetrics {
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
            Sample {
                value: Some(value),
                unit: unit.into(),
                rate,
                ..Sample::default()
            },
        );
    }
    for (key, text) in [
        ("clock.time", if extreme { "23:58" } else { "14:35" }),
        ("clock.date", "Nov 29"),
    ] {
        metrics.samples.insert(
            key.into(),
            Sample {
                text: Some(text.into()),
                ..Sample::default()
            },
        );
    }
    metrics
}
