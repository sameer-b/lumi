//! Coalesced preview rendering with typed pixel buffers and no device access.

use lumi_face_core::{FaceDocument, library::FaceLibrary};
use lumi_renderer::{FaceRenderer, RenderAssets, RenderMetrics, Sample};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

struct Job {
    token: u64,
    content: Content,
}
enum Content {
    Face(FaceDocument, Value),
    Overlay(Value),
    Community(lumi_community::Record, lumi_community::Entry, PathBuf),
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
    running: bool,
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
        Self::start_with_layouts(
            library,
            PathBuf::from("/does-not-exist/lumi-preview-layouts"),
            repaint,
        )
    }

    /// # Errors
    /// Returns a worker-thread creation error.
    pub fn start_with_layouts(
        library: FaceLibrary,
        layout_dir: PathBuf,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        Self::start_worker(library, layout_dir, None, repaint)
    }
    /// # Errors
    /// Returns a worker creation error. Metrics I/O uses a two-second timeout.
    pub fn start_live(
        library: FaceLibrary,
        layout_dir: PathBuf,
        socket: PathBuf,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        Self::start_worker(library, layout_dir, Some(socket), repaint)
    }
    fn start_worker(
        library: FaceLibrary,
        layout_dir: PathBuf,
        socket: Option<PathBuf>,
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
                        state.running = true;
                        state.pending.take()
                    };
                    let Some(job) = job else {
                        continue;
                    };
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        render_with_metrics(
                            &library,
                            &layout_dir,
                            &mut renderer,
                            &job,
                            socket.as_deref(),
                        )
                    }))
                    .unwrap_or_else(|_| Err("Preview rendering failed unexpectedly.".into()));
                    let mut state = worker
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.running = false;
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
        self.submit(token, Content::Face(face, options))
    }
    /// # Errors
    /// Returns an error if the worker is closed.
    pub fn request_overlay(&self, token: u64, config: Value) -> Result<(), String> {
        self.submit(token, Content::Overlay(config))
    }
    /// # Errors
    /// Returns an error if the preview worker is closed.
    pub fn request_community(
        &self,
        token: u64,
        record: lumi_community::Record,
        entry: lumi_community::Entry,
        cache: PathBuf,
    ) -> Result<(), String> {
        self.submit(token, Content::Community(record, entry, cache))
    }
    fn submit(&self, token: u64, content: Content) -> Result<(), String> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.stopped {
            return Err("Preview worker is closed.".into());
        }
        state.pending = Some(Job { token, content });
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
    #[must_use]
    pub fn is_busy(&self) -> bool {
        let state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.running || state.pending.is_some()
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

#[cfg(test)]
fn render(
    library: &FaceLibrary,
    layout_dir: &Path,
    renderer: &mut FaceRenderer,
    job: &Job,
) -> Result<Vec<u8>, String> {
    render_with_metrics(library, layout_dir, renderer, job, None)
}
fn render_with_metrics(
    library: &FaceLibrary,
    layout_dir: &Path,
    renderer: &mut FaceRenderer,
    job: &Job,
    socket: Option<&Path>,
) -> Result<Vec<u8>, String> {
    let (compiled, blobs) = match &job.content {
        Content::Community(record, entry, cache) => {
            let mut fetch: Box<dyn lumi_community::Fetch> =
                if record.revision() == lumi_community::bundled::REVISION {
                    Box::new(lumi_community::bundled::Bundled)
                } else {
                    lumi_community::bundled::fetcher()
                };
            let bundle = lumi_community::Catalog::new(cache)
                .prepared(fetch.as_mut(), record, entry, library)
                .map_err(|error| error.to_string())?;
            (
                bundle
                    .face
                    .compile(None)
                    .map_err(|error| error.to_string())?,
                bundle.assets,
            )
        }
        Content::Face(face, options) => (
            face.compile(Some(options))
                .map_err(|error| error.to_string())?,
            library
                .inspect_assets(face, &BTreeMap::new())
                .map_err(|error| error.to_string())?,
        ),
        Content::Overlay(config) => {
            if config["enabled"] != true {
                return Ok(vec![0; 480 * 480 * 4]);
            }
            if config["layout"] == "face" {
                let face = FaceDocument::from_value(config["face"]["definition"].clone())
                    .map_err(|error| error.to_string())?;
                (
                    face.compile(Some(&config["face"]["options"]))
                        .map_err(|error| error.to_string())?,
                    library
                        .inspect_assets(&face, &BTreeMap::new())
                        .map_err(|error| error.to_string())?,
                )
            } else {
                (
                    lumi_renderer::layouts::resolve(config, layout_dir)?,
                    BTreeMap::new(),
                )
            }
        }
    };
    let assets = RenderAssets::with_system_default(blobs).map_err(|error| error.to_string())?;
    let metrics = if matches!(&job.content, Content::Overlay(_)) {
        socket.map_or_else(samples, |socket| {
            live_metrics(socket, &lumi_renderer::live::required_keys(&compiled))
        })
    } else {
        samples()
    };
    renderer
        .render(&compiled, &metrics, &assets, 480, 480)
        .map_err(|error| error.to_string())
}

fn live_metrics(socket: &Path, keys: &[String]) -> RenderMetrics {
    use lumi_sensors::hub::SensorProvider;
    let mut metrics = RenderMetrics::from(&lumi_sensors::hub::ClockProvider.poll());
    let response = lumi_service::client_request(
        socket,
        &serde_json::json!({"version":1,"operation":"metrics","params":{"keys":keys}}),
        std::time::Duration::from_secs(2),
        |_, _| {},
    );
    if let Ok(response) = response {
        for key in keys {
            let sample = &response["samples"][key];
            if !sample.is_object() {
                continue;
            }
            metrics.samples.insert(
                key.clone(),
                Sample {
                    value: sample["value"].as_f64().filter(|value| value.is_finite()),
                    text: sample["text"].as_str().map(str::to_owned),
                    unit: sample["unit"].as_str().unwrap_or("").to_owned(),
                    rate: sample["rate"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0),
                    history: sample["history"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_f64)
                        .filter(|value| value.is_finite())
                        .take(120)
                        .collect(),
                },
            );
        }
    }
    metrics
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
    fn face_gallery_preview_keeps_reference_sample_pixels_and_never_requests_live_metrics() {
        let root = tempfile::tempdir().unwrap();
        let library = FaceLibrary::embedded(root.path().join("faces"));
        let socket = root.path().join("unused-metrics.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let job = Job {
            token: 1,
            content: Content::Face(library.get("builtin:telemetry").unwrap(), json!({})),
        };
        let mut renderer = FaceRenderer::default();
        let expected = render(&library, root.path(), &mut renderer, &job).unwrap();
        let actual =
            render_with_metrics(&library, root.path(), &mut renderer, &job, Some(&socket)).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    #[test]
    fn live_preview_reads_shared_metrics_and_offline_values_never_use_demo_hardware_samples() {
        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("metrics.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let bytes = lumi_service::read_record(&mut std::io::BufReader::new(
                stream.try_clone().unwrap(),
            ))
            .unwrap();
            let request: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(request["operation"], "metrics");
            assert_eq!(request["params"]["keys"], json!(["cpu.freq"]));
            lumi_service::write_record(&mut stream, &lumi_service::success(&json!({"available":true,"samples":{"cpu.freq":{"value":4700,"unit":"MHz","rate":0.5,"history":[4600,4700]}}}))).unwrap();
        });
        let metrics = live_metrics(&socket, &["cpu.freq".into()]);
        assert_eq!(metrics.samples["cpu.freq"].value, Some(4700.0));
        assert_eq!(metrics.samples["cpu.freq"].history, [4600.0, 4700.0]);
        server.join().unwrap();
        let offline = live_metrics(&directory.path().join("missing.sock"), &["cpu.freq".into()]);
        assert!(!offline.samples.contains_key("cpu.freq"));
        assert!(offline.samples["clock.time"].text.is_some());
        assert!(!directory.path().join("overlay.json").exists());
    }
    #[test]
    fn overlay_previews_cover_disabled_legacy_sensors_and_saved_faces_without_persistence() {
        let directory = tempfile::tempdir().unwrap();
        let library = FaceLibrary::embedded(directory.path().join("faces"));
        let mut renderer = FaceRenderer::default();
        let layout_dir = directory.path().join("overlays");
        let sensors =
            lumi_settings::overlay::normalize_config(&json!({"layout":"sensors"})).unwrap();
        for config in [json!({"enabled":false}), sensors] {
            let disabled = config["enabled"] != true;
            let pixels = render(
                &library,
                &layout_dir,
                &mut renderer,
                &Job {
                    token: 1,
                    content: Content::Overlay(config),
                },
            )
            .unwrap();
            assert_eq!(pixels.len(), 480 * 480 * 4);
            assert_eq!(pixels.iter().all(|byte| *byte == 0), disabled);
        }
        let face = library.get("builtin:telemetry").unwrap();
        let config = json!({"enabled":true,"layout":"face","face":{"definition":face.as_value(),"options":{}}});
        let overlay = render(
            &library,
            &layout_dir,
            &mut renderer,
            &Job {
                token: 2,
                content: Content::Overlay(config),
            },
        )
        .unwrap();
        let expected = render(
            &library,
            &layout_dir,
            &mut renderer,
            &Job {
                token: 3,
                content: Content::Face(face, json!({})),
            },
        )
        .unwrap();
        assert_eq!(overlay, expected);
        assert!(!layout_dir.exists());
        assert!(!directory.path().join("overlay.json").exists());
    }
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
