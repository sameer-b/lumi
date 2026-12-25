//! Offline renderer benchmarks and finite, read-only owner evidence.
use crate::Result;
use lumi_face_core::library::FaceLibrary;
use lumi_renderer::{RenderAssets, live::LiveFace};
use lumi_service::performance::Recorder;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::OpenOptions,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::{Duration, Instant},
};

pub fn benchmark(
    library: &FaceLibrary,
    face_id: &str,
    frames: u16,
    changing: bool,
) -> Result<Value> {
    if !(1..=1000).contains(&frames) {
        return Err("Benchmark frames must be between 1 and 1000.".into());
    }
    let face = library.get(face_id)?;
    let assets =
        RenderAssets::with_system_default(library.inspect_assets(&face, &BTreeMap::new())?)?;
    let recorder = Recorder::new()?;
    let mut renderer = LiveFace::new(face.compile(None)?, assets, None)?;
    renderer.check_budget()?;
    for iteration in 0..frames {
        let metrics = lumi_renderer::samples::metrics(changing && iteration % 2 != 0);
        let started = Instant::now();
        renderer.render_tick(&metrics, chrono::Local::now().naive_local(), |frame| {
            recorder.increment(
                "overlay.color_bytes",
                i64::try_from(frame.bgra.len()).unwrap_or(i64::MAX),
            );
            recorder.increment(
                "overlay.mask_bytes",
                i64::try_from(frame.mask.len()).unwrap_or(i64::MAX),
            );
            recorder.increment(
                "overlay.mask_runs",
                i64::try_from(frame.mask.len() / 5).unwrap_or(i64::MAX),
            );
            Ok(())
        })?;
        recorder.duration("overlay.tick", started.elapsed().as_secs_f64(), false);
    }
    let mut result = recorder.snapshot();
    result["benchmark"] = json!({"sensor_data":"synthetic","hardware_io":false,"face_id":face_id,
        "frames":frames,"changing":changing,"panel":[480,480],"lumi_version":concat!(env!("CARGO_PKG_VERSION"),"-rust"),
        "platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,
        "logical_cpus":std::thread::available_parallelism().map(std::num::NonZeroUsize::get).ok(),
        "renderer":"FreeType/Harfbuzz with native Rust composition"});
    Ok(result)
}

pub fn soak(
    path: &Path,
    duration: f64,
    interval: f64,
    label: &str,
    socket: &Path,
) -> Result<Value> {
    validate_soak(duration, interval, label)?;
    let started = Instant::now();
    capture(
        path,
        duration,
        interval,
        label,
        || started.elapsed().as_secs_f64(),
        |seconds| std::thread::sleep(Duration::from_secs_f64(seconds)),
        || {
            Ok(lumi_service::client_request(
                socket,
                &json!({"version":1,"operation":"performance","params":{}}),
                Duration::from_secs(5),
                |_, _| {},
            )?)
        },
    )
}
fn validate_soak(duration: f64, interval: f64, label: &str) -> Result<()> {
    if !duration.is_finite() || !(1.0..=86400.0).contains(&duration) {
        return Err("Soak duration must be between one second and 24 hours.".into());
    }
    if !interval.is_finite() || !(10.0..=3600.0).contains(&interval) {
        return Err("Soak sample spacing must be between 10 seconds and one hour.".into());
    }
    if label.chars().count() > 300 || !lumi_settings::text_is_printable(label) {
        return Err("Soak label must be at most 300 printable characters.".into());
    }
    Ok(())
}
#[allow(clippy::too_many_arguments)] // Inject clock/sleep/request so qualification never needs hours or hardware.
fn capture(
    path: &Path,
    duration: f64,
    interval: f64,
    label: &str,
    elapsed: impl Fn() -> f64,
    sleep: impl Fn(f64),
    mut request: impl FnMut() -> Result<Value>,
) -> Result<Value> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    let mut used = 0;
    let mut write = |record: Value| -> Result<()> {
        let mut data = serde_json::to_vec(&record)?;
        data.push(b'\n');
        if data.len() > 128 * 1024 || used + data.len() > 64 * 1024 * 1024 {
            return Err(io::Error::other("Soak evidence reached its bounded output limit.").into());
        }
        file.write_all(&data)?;
        file.flush()?;
        used += data.len();
        Ok(())
    };
    write(
        json!({"type":"header","schema_version":1,"version":concat!(env!("CARGO_PKG_VERSION"),"-rust"),
        "platform":std::env::consts::OS,"label":label,"duration_s":duration,"interval_s":interval,
        "started_utc":chrono::Utc::now().to_rfc3339(),"hardware_validation":"Not established by this recorder"}),
    )?;
    let mut samples = 0;
    let mut errors = 0;
    let completed = loop {
        let time = elapsed();
        match request() {
            Ok(report) => {
                write(json!({"type":"sample","elapsed_s":time,"report":report}))?;
                samples += 1;
            }
            Err(error) => {
                write(
                    json!({"type":"error","elapsed_s":time,"error":error.to_string().chars().take(1000).collect::<String>()}),
                )?;
                errors += 1;
                break false; // An accepted timed-out read may still be queued; never pile up more.
            }
        }
        let now = elapsed();
        if now >= duration {
            break true;
        }
        let next = duration.min(((now / interval).floor() + 1.0) * interval);
        sleep((next - now).max(0.0));
    };
    let summary =
        json!({"samples":samples,"errors":errors,"completed":completed,"elapsed_s":elapsed()});
    let mut record = summary.clone();
    record["type"] = json!("summary");
    write(record)?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, os::unix::fs::PermissionsExt};
    #[test]
    fn finite_sampling_has_private_exclusive_evidence_and_stops_on_first_error() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("evidence.jsonl");
        let clock = Cell::new(0.0);
        let result = capture(
            &path,
            25.0,
            10.0,
            "test",
            || clock.get(),
            |n| clock.set(clock.get() + n),
            || Ok(json!({"schema_version":1})),
        )
        .unwrap();
        assert_eq!(result["samples"], 4);
        assert_eq!(result["completed"], true);
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let before = std::fs::read(&path).unwrap();
        assert!(capture(&path, 1.0, 10.0, "", || 0.0, |_| panic!(), || panic!()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let mut calls = 0;
        let result = capture(
            &root.path().join("failed.jsonl"),
            25.0,
            10.0,
            "",
            || 0.0,
            |_| panic!(),
            || {
                calls += 1;
                Err("owner unavailable".into())
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(result["completed"], false);
        assert_eq!(result["errors"], 1);
        for (duration, interval, label) in [
            (f64::NAN, 10.0, ""),
            (1.0, f64::INFINITY, ""),
            (0.0, 10.0, ""),
            (1.0, 9.0, ""),
            (1.0, 10.0, "bad\nlabel"),
        ] {
            assert!(validate_soak(duration, interval, label).is_err());
        }
    }
    #[test]
    fn benchmark_uses_real_refresh_policy_and_keeps_synthetic_inputs_offline() {
        let root = tempfile::tempdir().unwrap();
        let library = FaceLibrary::embedded(root.path().join("faces"));
        let static_report = benchmark(&library, "builtin:telemetry", 3, false).unwrap();
        let changing = benchmark(&library, "builtin:telemetry", 3, true).unwrap();
        assert_eq!(static_report["benchmark"]["hardware_io"], false);
        assert_eq!(static_report["stages"]["overlay.tick"]["count"], 3);
        assert!(
            changing["counters"]["overlay.color_bytes"]
                .as_u64()
                .unwrap()
                > static_report["counters"]["overlay.color_bytes"]
                    .as_u64()
                    .unwrap()
        );
        assert!(!root.path().join("faces").exists());
        assert!(benchmark(&library, "builtin:telemetry", 0, false).is_err());
    }
}
