//! Bounded shared owner measurements with no polling or log sink.

use crate::{ProgressSender, Request, server::OperationExecutor};
use lumi_platform::{ProcessUsage, process_usage};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone)]
pub struct Recorder(Arc<Shared>);
struct Shared {
    started: Instant,
    usage: ProcessUsage,
    values: Mutex<Values>,
}
#[derive(Default)]
struct Values {
    stages: BTreeMap<String, Stage>,
    counters: BTreeMap<String, i64>,
}
#[derive(Default)]
struct Stage {
    count: u64,
    failures: u64,
    total_ms: f64,
    min_ms: f64,
    max_ms: f64,
    last_ms: f64,
}

impl Recorder {
    /// # Errors
    /// Returns an error if process resource counters cannot be read.
    pub fn new() -> std::io::Result<Self> {
        Ok(Self(Arc::new(Shared {
            started: Instant::now(),
            usage: process_usage()?,
            values: Mutex::default(),
        })))
    }

    pub fn duration(&self, name: &str, seconds: f64, failed: bool) {
        if !seconds.is_finite() || seconds < 0.0 {
            return;
        }
        let milliseconds = seconds * 1000.0;
        if !milliseconds.is_finite() {
            return;
        }
        let mut values = self
            .0
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !values.stages.contains_key(name) && values.stages.len() >= 64 {
            return;
        }
        let stage = values.stages.entry(name.into()).or_insert_with(|| Stage {
            min_ms: milliseconds,
            ..Stage::default()
        });
        stage.count = stage.count.saturating_add(1);
        stage.failures = stage.failures.saturating_add(u64::from(failed));
        stage.total_ms += milliseconds;
        stage.min_ms = stage.min_ms.min(milliseconds);
        stage.max_ms = stage.max_ms.max(milliseconds);
        stage.last_ms = milliseconds;
    }

    pub fn increment(&self, name: &str, amount: i64) {
        let mut values = self
            .0
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !values.counters.contains_key(name) && values.counters.len() >= 32 {
            return;
        }
        let counter = values.counters.entry(name.into()).or_default();
        *counter = counter.saturating_add(amount);
    }

    #[must_use]
    #[allow(clippy::cast_precision_loss)] // Counts are bounded by practical service lifetime.
    pub fn snapshot(&self) -> Value {
        let elapsed = self.0.started.elapsed().as_secs_f64();
        let usage = process_usage().unwrap_or(self.0.usage);
        let cpu = usage.cpu.saturating_sub(self.0.usage.cpu).as_secs_f64();
        let memory: BTreeMap<String, u64> = std::fs::read_to_string("/proc/self/status")
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                if !matches!(name, "VmRSS" | "VmHWM") {
                    return None;
                }
                Some((
                    name.into(),
                    value
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()?
                        .checked_mul(1024)?,
                ))
            })
            .collect();
        let values = self
            .0
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let stages: BTreeMap<_, _> = values
            .stages
            .iter()
            .map(|(name, stage)| {
                (
                    name,
                    json!({
                        "count":stage.count,"failures":stage.failures,"total_ms":stage.total_ms,
                        "min_ms":stage.min_ms,"max_ms":stage.max_ms,"last_ms":stage.last_ms,
                        "mean_ms":stage.total_ms / stage.count as f64
                    }),
                )
            })
            .collect();
        json!({"schema_version":1,"elapsed_s":elapsed,"process":{
            "pid":std::process::id(),"cpu_s":cpu,"cpu_percent":if elapsed > 0.0 {100.0*cpu/elapsed} else {0.0},
            "rss_bytes":memory.get("VmRSS"),"peak_rss_bytes":memory.get("VmHWM"),
            "voluntary_context_switches":usage.voluntary_switches.saturating_sub(self.0.usage.voluntary_switches),
            "involuntary_context_switches":usage.involuntary_switches.saturating_sub(self.0.usage.involuntary_switches),
        },"stages":stages,"counters":values.counters})
    }

    pub fn wrap<E: OperationExecutor>(&self, executor: E) -> Metered<E> {
        Metered {
            executor,
            recorder: self.clone(),
        }
    }
}

pub struct Metered<E> {
    executor: E,
    recorder: Recorder,
}
impl<E: OperationExecutor> OperationExecutor for Metered<E> {
    fn execute(&mut self, request: Request, progress: ProgressSender) -> Result<Value, String> {
        let name = format!("operation.{}", request.operation);
        let start = Instant::now();
        let result = self.executor.execute(request, progress);
        self.recorder
            .duration(&name, start.elapsed().as_secs_f64(), result.is_err());
        result
    }
    fn tick(&mut self) -> Result<(), String> {
        self.recorder.increment("service.loop_iterations", 1);
        let start = Instant::now();
        let result = self.executor.tick();
        self.recorder.duration(
            "service.tick",
            start.elapsed().as_secs_f64(),
            result.is_err(),
        );
        result
    }
    fn close(&mut self, power_off: bool) {
        self.executor.close(power_off);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn records_bounded_stages_failures_and_process_usage() {
        let recorder = Recorder::new().unwrap();
        recorder.duration("transfer", 0.010, false);
        recorder.duration("transfer", 0.030, true);
        recorder.duration("bad", f64::NAN, true);
        for index in 0..100 {
            recorder.duration(&format!("stage{index}"), 0.001, false);
            recorder.increment(&format!("count{index}"), 1);
        }
        recorder.increment("count0", 2);
        let report = recorder.snapshot();
        assert_eq!(report["stages"].as_object().unwrap().len(), 64);
        assert_eq!(report["counters"].as_object().unwrap().len(), 32);
        assert_eq!(report["counters"]["count0"], 3);
        assert_eq!(report["stages"]["transfer"]["count"], 2);
        assert_eq!(report["stages"]["transfer"]["failures"], 1);
        assert_eq!(report["stages"]["transfer"]["mean_ms"], 20.0);
        assert!(report["process"]["rss_bytes"].as_u64().unwrap() > 0);
        assert_eq!(report["process"]["pid"], std::process::id());
    }
}
