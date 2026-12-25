//! The stable 240-tick synthetic renderer workloads, with no sensor/device I/O.
use crate::Result;
use lumi_face_core::library::FaceLibrary;
use lumi_renderer::{RenderAssets, live::LiveFace, samples};
use lumi_service::performance::Recorder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io::Write, path::Path, time::Instant};

fn metrics(case: &str, iteration: u32) -> lumi_renderer::RenderMetrics {
    let mut metrics = samples::metrics(false);
    if case != "pulse-static" {
        for (key, value) in [
            ("cpu.freq", 4200 + (iteration * 17) % 1800),
            ("cpu.temp", 35 + iteration % 50),
            ("gpu.temp", 40 + (iteration * 3) % 45),
            ("cpu.load", (iteration * 7) % 101),
            ("mem.load", (iteration * 3) % 101),
        ] {
            if let Some(sample) = metrics.samples.get_mut(key) {
                sample.value = Some(f64::from(value));
                sample.rate = if key == "cpu.freq" {
                    0.0
                } else {
                    (f64::from(value) / 100.0).min(1.0)
                };
            }
        }
        if let Some(clock) = metrics.samples.get_mut("clock.time") {
            clock.text = Some(format!("14:{:02}", 35 + (iteration / 30) % 20));
        }
    }
    metrics
}

fn measure(case: &str, default_font: Option<&[u8]>) -> Result<Value> {
    if !matches!(
        case,
        "pulse-static" | "pulse-changing" | "telemetry-changing"
    ) {
        return Err("Unknown text-cache benchmark case.".into());
    }
    let empty = tempfile::tempdir()?;
    let library = FaceLibrary::embedded(empty.path().join("faces"));
    let id = if case == "telemetry-changing" {
        "builtin:telemetry"
    } else {
        "builtin:rgb-pulse"
    };
    let document = library.get(id)?;
    let options = if case == "telemetry-changing" {
        json!({})
    } else {
        json!({"time_format":"12h"})
    };
    let assets = match default_font {
        Some(bytes) => RenderAssets {
            assets: library.render_assets(&document)?,
            default_font: bytes.to_vec(),
        },
        None => RenderAssets::with_system_default(library.render_assets(&document)?)?,
    };
    let default_font_sha256 = format!("{:x}", Sha256::digest(&assets.default_font));
    let mut renderer = LiveFace::new(document.compile(Some(&options))?, assets, None)?;
    let recorder = Recorder::new()?;
    let mut digest = Sha256::new();
    let mut frames = 0;
    let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
        .ok_or("Invalid fixed date")?
        .and_hms_opt(12, 0, 0)
        .ok_or("Invalid fixed time")?;
    for iteration in 0..240 {
        // The reference primes Samples once in OverlayRenderer construction;
        // its first rendered tick therefore uses iteration one, not zero.
        let samples = metrics(case, iteration + 1);
        let started = Instant::now();
        renderer.render_tick(&samples, now, |frame| {
            frames += 1;
            digest.update(&frame.bgra);
            digest.update(if frame.mask.is_empty() {
                &[0, 0, 0, 0, 1]
            } else {
                frame.mask.as_slice()
            });
            recorder.increment(
                "overlay.color_bytes",
                i64::try_from(frame.bgra.len()).unwrap_or(i64::MAX),
            );
            recorder.increment(
                "overlay.mask_bytes",
                i64::try_from(frame.mask.len()).unwrap_or(i64::MAX),
            );
            Ok(())
        })?;
        recorder.duration("overlay.render", started.elapsed().as_secs_f64(), false);
    }
    let mut report = recorder.snapshot();
    report["case"] = json!(case);
    report["frames"] = json!(frames);
    report["output_sha256"] = json!(format!("{:x}", digest.finalize()));
    report["cache"] = renderer.cache_info();
    report["benchmark"] = json!({"ticks":240,"hardware_io":false,"sensor_data":"synthetic",
        "face_id":id,"renderer":"FreeType/Harfbuzz with native bounded text tiles",
        "visual_verification":false,"lumi_version":env!("CARGO_PKG_VERSION"),
        "default_font_sha256":default_font_sha256,"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH});
    Ok(report)
}

pub fn write(case: &str, output: &Path) -> Result<Value> {
    if output.symlink_metadata().is_ok() {
        return Err("Choose a new benchmark output filename.".into());
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    let report = measure(case, None)?;
    serde_json::to_writer_pretty(staged.as_file_mut(), &report)?;
    staged.write_all(b"\n")?;
    staged.as_file().sync_all()?;
    staged.persist_noclobber(output)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    const FONT: &[u8] =
        include_bytes!("../../renderer/fixtures/text-reference/fonts/DejaVuSans.ttf");

    #[test]
    fn all_three_240_tick_sequences_match_the_independent_python_benchmark() {
        let expected: Value =
            serde_json::from_str(include_str!("../fixtures/text-benchmark-reference.json"))
                .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(FONT)),
            expected["default_font_sha256"]
        );
        for (case, reference) in expected["cases"].as_object().unwrap() {
            let report = measure(case, Some(FONT)).unwrap();
            assert_eq!(report["frames"], reference["frames"], "{case}");
            assert_eq!(
                report["output_sha256"], reference["output_sha256"],
                "{case}"
            );
            assert_eq!(report["stages"]["overlay.render"]["count"], 240);
            assert!(report["cache"]["hits"].as_u64().unwrap() > 0);
            assert!(report["cache"]["entries"].as_u64().unwrap() <= 128);
            assert!(report["cache"]["bytes"].as_u64().unwrap() <= 16 * 1024 * 1024);
            if case == "pulse-static" {
                assert_eq!(report["cache"]["evictions"], 0);
            } else if case == "pulse-changing" {
                assert!(report["cache"]["evictions"].as_u64().unwrap() > 0);
            }
        }
    }

    #[test]
    fn invalid_cases_and_existing_outputs_do_not_replace_personal_files() {
        assert!(measure("unknown", Some(FONT)).is_err());
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("personal.json");
        std::fs::write(&output, b"personal data").unwrap();
        assert!(write("pulse-static", &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"personal data");
        let missing = root.path().join("new.json");
        assert!(write("unknown", &missing).is_err());
        assert!(!missing.exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }
}
