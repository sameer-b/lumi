//! Coalesced preview rendering with typed pixel buffers and no device access.

use lumi_face_core::{FaceDocument, library::FaceLibrary};
use lumi_renderer::{FaceRenderer, RenderAssets, RenderMetrics, Sample};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};

struct Job {
    token: u64,
    face: FaceDocument,
    options: Value,
}
pub struct Frame {
    pub token: u64,
    pub result: Result<Vec<u8>, String>,
}
#[derive(Default)]
struct State {
    pending: Option<Job>,
    completed: Option<Frame>,
    stopped: bool,
}
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}
pub struct Preview {
    shared: Arc<Shared>,
}

impl Preview {
    /// # Errors
    /// Returns a worker-thread creation error.
    pub fn start(
        library: FaceLibrary,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("lumi-ui-preview".into())
            .spawn(move || {
                let mut renderer = FaceRenderer::default();
                loop {
                    let job = {
                        let mut state = worker
                            .state
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        while state.pending.is_none() && !state.stopped {
                            state = worker
                                .wake
                                .wait(state)
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                        }
                        if state.stopped {
                            return;
                        }
                        state.pending.take()
                    };
                    let Some(job) = job else {
                        continue;
                    };
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        render(&library, &mut renderer, &job)
                    }))
                    .unwrap_or_else(|_| Err("Preview rendering failed unexpectedly.".into()));
                    let mut state = worker
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if state.stopped {
                        return;
                    }
                    // A newer selection already queued supersedes this result.
                    if state.pending.is_none() {
                        state.completed = Some(Frame {
                            token: job.token,
                            result,
                        });
                    }
                    drop(state);
                    repaint();
                }
            })?;
        Ok(Self { shared })
    }

    /// Replace any not-yet-started preview; completed buffers are also bounded to one.
    ///
    /// # Errors
    /// Returns an error if the preview client has been closed.
    pub fn request(&self, token: u64, face: FaceDocument, options: Value) -> Result<(), String> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.stopped {
            return Err("Preview worker is closed.".into());
        }
        state.pending = Some(Job {
            token,
            face,
            options,
        });
        state.completed = None;
        self.shared.wake.notify_one();
        Ok(())
    }
    pub fn poll(&self) -> Option<Frame> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .completed
            .take()
    }
    pub fn close(&self) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.stopped = true;
        state.pending = None;
        state.completed = None;
        self.shared.wake.notify_all();
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.close();
    }
}

fn render(
    library: &FaceLibrary,
    renderer: &mut FaceRenderer,
    job: &Job,
) -> Result<Vec<u8>, String> {
    let compiled = job
        .face
        .compile(Some(&job.options))
        .map_err(|error| error.to_string())?;
    let assets = RenderAssets::with_system_default(
        library
            .inspect_assets(&job.face, &BTreeMap::new())
            .map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    renderer
        .render(&compiled, &samples(), &assets, 480, 480)
        .map_err(|error| error.to_string())
}

fn samples() -> RenderMetrics {
    let mut metrics = RenderMetrics::default();
    for (key, value, unit, rate) in [
        ("cpu.freq", 4250.0, "MHz", 0.0),
        ("cpu.temp", 55.0, "°C", 0.55),
        ("gpu.temp", 60.0, "°C", 0.6),
        ("cpu.load", 42.0, "%", 0.42),
        ("mem.load", 36.0, "%", 0.36),
        ("mem.used", 12.5, "GB", 0.36),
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
    for (key, text) in [("clock.time", "14:35"), ("clock.date", "Nov 29")] {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rapid_previews_keep_latest_pixels_and_shutdown_rejects_new_work() {
        let directory = tempfile::tempdir().unwrap();
        let library = FaceLibrary::embedded(directory.path().join("faces"));
        let first = library.get("builtin:telemetry").unwrap();
        let last = library.get("builtin:minimal-focus").unwrap();
        let worker = Preview::start(library, Arc::new(|| {})).unwrap();
        worker.request(1, first, json!({})).unwrap();
        worker
            .request(2, last, json!({"time_format":"12h"}))
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(frame) = worker.poll()
                && frame.token == 2
            {
                assert_eq!(frame.result.unwrap().len(), 480 * 480 * 4);
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        worker.close();
        assert!(
            worker
                .request(
                    3,
                    FaceLibrary::embedded(directory.path())
                        .get("builtin:telemetry")
                        .unwrap(),
                    json!({})
                )
                .is_err()
        );
        assert!(!directory.path().join("face-assets").exists());
    }
}
