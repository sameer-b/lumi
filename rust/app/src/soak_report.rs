//! Bounded read-only soak analysis, preserving the stable report's lifetime rules.
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeSet,
    fs::OpenOptions,
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

const MAX_BYTES: u64 = 64 * 1024 * 1024;
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
pub fn read_report(path: &Path) -> io::Result<Value> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > MAX_BYTES {
        return Err(invalid(
            "Soak input must be a regular file no larger than 64 MiB.",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("Soak file exceeds 64 MiB."));
    }
    let mut records = Vec::new();
    let mut partial = false;
    for (index, line) in bytes.split_inclusive(|byte| *byte == b'\n').enumerate() {
        if index >= 10_000 {
            return Err(invalid("Soak file exceeds 10,000 records."));
        }
        match serde_json::from_slice::<Value>(line) {
            Ok(value) if value.is_object() => records.push(value),
            Ok(_) => return Err(invalid("Soak records must be JSON objects.")),
            Err(_) if !line.ends_with(b"\n") => partial = true,
            Err(error) => return Err(invalid(&format!("Invalid complete soak record: {error}"))),
        }
    }
    summarize(&records, partial)
}
pub fn write_report(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Report output must be a regular file."));
    }
    file.write_all(bytes)?;
    file.write_all(b"\n")?;
    file.sync_all()
}
fn number(value: &Value) -> io::Result<f64> {
    value
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or_else(|| invalid("Soak times must be finite nonnegative numbers."))
}
fn counter(value: Option<&Value>) -> io::Result<i64> {
    value.map_or(Ok(0), |value| {
        value
            .as_i64()
            .filter(|value| *value >= 0)
            .ok_or_else(|| invalid("Soak counters must be bounded nonnegative integers."))
    })
}
fn deltas(first: &Value, last: &Value, stages: bool) -> io::Result<Value> {
    let a = first
        .as_object()
        .ok_or_else(|| invalid("Missing soak counters or stages."))?;
    let b = last
        .as_object()
        .ok_or_else(|| invalid("Missing soak counters or stages."))?;
    let mut result = Map::new();
    for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        let get = |map: &Map<String, Value>| {
            counter(if stages {
                map.get(key).and_then(|value| value.get("failures"))
            } else {
                map.get(key)
            })
        };
        result.insert(key.clone(), json!(get(b)? - get(a)?));
    }
    Ok(Value::Object(result))
}
fn positive(value: &Value, allowed: Option<&[&str]>) -> Value {
    Value::Object(
        value
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, value)| {
                value.as_i64().is_some_and(|value| value > 0)
                    && allowed.is_none_or(|allowed| allowed.contains(&key.as_str()))
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    )
}
fn summarize(records: &[Value], partial: bool) -> io::Result<Value> {
    let samples: Vec<_> = records
        .iter()
        .filter(|row| row["type"] == "sample")
        .map(|row| &row["report"])
        .collect();
    let errors = records.iter().filter(|row| row["type"] == "error").count();
    let ending = records.iter().rev().find(|row| row["type"] == "summary");
    let header = records.iter().find(|row| row["type"] == "header");
    let mut pids = BTreeSet::new();
    let mut states = BTreeSet::new();
    let mut rss = Vec::new();
    let mut reset = false;
    let mut previous = None;
    for sample in &samples {
        let pid = sample["process"]["pid"]
            .as_u64()
            .ok_or_else(|| invalid("Soak sample has no process ID."))?;
        let elapsed = number(&sample["elapsed_s"])?;
        let cpu = number(&sample["process"]["cpu_s"])?;
        if let Some((old_pid, old_elapsed, old_cpu)) = previous {
            reset |= pid != old_pid || elapsed < old_elapsed || cpu < old_cpu;
        }
        previous = Some((pid, elapsed, cpu));
        pids.insert(pid);
        states.insert(sample["owner"]["state"].as_str().unwrap_or("unknown"));
        if let Some(bytes) = sample["process"]["rss_bytes"].as_u64() {
            rss.push(bytes);
        }
    }
    let playing = !samples.is_empty()
        && samples
            .iter()
            .all(|sample| sample["owner"]["media_playing"] == true);
    let mut result = json!({"checked_utc":chrono::Utc::now().to_rfc3339(),"samples":samples.len(),"read_errors":errors,"partial_last_record":partial,"capture_summary":ending,"owner_pids":pids,"states":states,"all_media_playing":playing,"physical_visual_validation":false,"owner_lifetime_changed":reset,"failure_deltas":{},"counter_deltas":{}});
    if let (Some(first), Some(last), Some(minimum), Some(maximum)) =
        (rss.first(), rss.last(), rss.iter().min(), rss.iter().max())
    {
        result["rss_bytes"] = json!({"first":first,"last":last,"min":minimum,"max":maximum});
    }
    if samples.len() > 1 && !reset {
        let first = samples[0];
        let last = samples[samples.len() - 1];
        let elapsed = number(&last["elapsed_s"])? - number(&first["elapsed_s"])?;
        result["observed_s"] = json!(elapsed);
        result["cpu_percent_one_core"] = if elapsed > 0.0 {
            json!(
                100.0 * (number(&last["process"]["cpu_s"])? - number(&first["process"]["cpu_s"])?)
                    / elapsed
            )
        } else {
            Value::Null
        };
        result["failure_deltas"] = deltas(&first["stages"], &last["stages"], true)?;
        result["counter_deltas"] = deltas(&first["counters"], &last["counters"], false)?;
    }
    result["recorded_stage_failures"] = positive(&result["failure_deltas"], None);
    result["reliability_events"] = positive(
        &result["counter_deltas"],
        Some(&[
            "overlay.render_failures",
            "overlay.send_failures",
            "overlay.budget_skips",
        ]),
    );
    let required = header
        .and_then(|header| header["duration_s"].as_f64())
        .unwrap_or(0.0);
    let completed = (1.0..=86400.0).contains(&required)
        && ending.is_some_and(|ending| {
            ending["completed"] == true
                && ending["elapsed_s"]
                    .as_f64()
                    .is_some_and(|elapsed| elapsed >= required)
        })
        && !partial
        && samples.len() > 1;
    let review = errors > 0
        || result["recorded_stage_failures"] != json!({})
        || result["reliability_events"] != json!({})
        || reset
        || states != BTreeSet::from(["ready"])
        || !playing;
    result["verdict"] = json!(if !completed {
        "in_progress_or_incomplete"
    } else if review {
        "needs_review"
    } else {
        "completed_without_recorded_application_failures"
    });
    result["limits"] = json!(
        "Sampled application telemetry only; no bus, physical visual/lifecycle, kernel-wakeup or wall-power qualification."
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn twelve_complete_reports_match_the_independent_stable_reference() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/soak-reference.json")).unwrap();
        assert_eq!(cases.len(), 12);
        for case in cases {
            let mut report = summarize(
                case["records"].as_array().unwrap(),
                case["partial"].as_bool().unwrap(),
            )
            .unwrap();
            report.as_object_mut().unwrap().remove("checked_utc");
            assert_eq!(report, case["expected"], "{}", case["name"]);
        }
    }
    fn records() -> Vec<Value> {
        let a = json!({"process":{"pid":1,"cpu_s":1.0,"rss_bytes":100},"elapsed_s":100.0,"owner":{"state":"ready","media_playing":true},"stages":{"usb":{"failures":0}},"counters":{"overlay.frames_sent":2}});
        let mut b = a.clone();
        b["elapsed_s"] = json!(110);
        b["process"]["cpu_s"] = json!(1.1);
        b["counters"]["overlay.frames_sent"] = json!(4);
        vec![
            json!({"type":"header","duration_s":10}),
            json!({"type":"sample","report":a}),
            json!({"type":"sample","report":b}),
            json!({"type":"summary","completed":true,"elapsed_s":10}),
        ]
    }
    #[test]
    fn duration_owner_lifetime_and_failures_preserve_reference_verdicts() {
        let rows = records();
        let report = summarize(&rows, false).unwrap();
        assert_eq!(
            report["verdict"],
            "completed_without_recorded_application_failures"
        );
        assert!((report["cpu_percent_one_core"].as_f64().unwrap() - 1.0).abs() < 0.0001);
        assert_eq!(report["counter_deltas"]["overlay.frames_sent"], 2);
        assert_eq!(
            summarize(&rows[1..], false).unwrap()["verdict"],
            "in_progress_or_incomplete"
        );
        assert_eq!(
            summarize(&rows, true).unwrap()["verdict"],
            "in_progress_or_incomplete"
        );
        let mut changed = rows.clone();
        changed[2]["report"]["process"]["pid"] = json!(2);
        let report = summarize(&changed, false).unwrap();
        assert_eq!(report["verdict"], "needs_review");
        assert!(report.get("cpu_percent_one_core").is_none());
        let mut failed = rows;
        failed[2]["report"]["stages"]["usb"]["failures"] = json!(1);
        assert_eq!(
            summarize(&failed, false).unwrap()["recorded_stage_failures"],
            json!({"usb":1})
        );
    }
    #[test]
    fn truncated_last_record_is_incomplete_and_bad_complete_record_fails() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("capture.jsonl");
        let mut bytes = Vec::new();
        for row in records() {
            serde_json::to_writer(&mut bytes, &row).unwrap();
            bytes.push(b'\n');
        }
        bytes.extend_from_slice(b"{\"unfinished\":");
        std::fs::write(&file, &bytes).unwrap();
        assert_eq!(
            read_report(&file).unwrap()["verdict"],
            "in_progress_or_incomplete"
        );
        bytes.push(b'\n');
        std::fs::write(&file, bytes).unwrap();
        assert!(read_report(&file).is_err());
        let target = root.path().join("existing-evidence");
        std::fs::write(&target, b"keep existing evidence").unwrap();
        let link = root.path().join("output-link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(write_report(&link, b"replacement").is_err());
        assert_eq!(std::fs::read(target).unwrap(), b"keep existing evidence");
    }
}
