//! Bounded background IPC; the UI never owns or opens the serial device.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

pub trait Transport: Send + 'static {
    /// # Errors
    /// Returns the service or transport failure without retrying writes.
    fn request(
        &mut self,
        operation: &str,
        params: Value,
        progress: &mut dyn FnMut(&str, &[Value]),
    ) -> Result<Value, String>;
}

pub struct SocketTransport(pub PathBuf, pub Option<lumi_service::launcher::Launch>);
impl Transport for SocketTransport {
    fn request(
        &mut self,
        operation: &str,
        params: Value,
        progress: &mut dyn FnMut(&str, &[Value]),
    ) -> Result<Value, String> {
        if !matches!(
            operation,
            "status" | "metrics" | "ping" | "performance" | "shutdown"
        ) && let Some(launch) = &self.1
        {
            if launch.socket != self.0 {
                return Err("Service launch socket differs from the client socket.".into());
            }
            progress("progress", &[json!("Connecting to Lumi…"), json!(-1.0)]);
            launch.ensure().map_err(|error| error.to_string())?;
        }
        lumi_service::client_request(
            &self.0,
            &json!({"version":1,"operation":operation,"params":params}),
            Duration::from_secs(600),
            |event, args| progress(event, args),
        )
        .map_err(|error| error.to_string())
    }
}

struct Job {
    id: u64,
    operation: String,
    params: Value,
}
pub struct Completed {
    pub id: u64,
    pub operation: String,
    pub result: Result<Value, String>,
}
#[derive(Clone, Debug)]
pub struct Progress {
    pub id: u64,
    pub message: String,
    pub fraction: f64,
}

pub struct Bridge {
    requests: mpsc::SyncSender<Job>,
    completed: mpsc::Receiver<Completed>,
    progress: Arc<Mutex<Option<Progress>>>,
    busy: AtomicBool,
    next_id: u64,
}

impl Bridge {
    /// # Errors
    /// Returns a thread creation error.
    pub fn start(path: PathBuf, repaint: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        Self::with_transport(SocketTransport(path, None), repaint)
    }

    /// Create a testable client with a fixed one-operation bound. Dropping this
    /// client does not shut down the owner or cancel its accepted transfer.
    ///
    /// # Errors
    /// Returns a thread creation error.
    pub fn with_transport<T: Transport>(
        mut transport: T,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let (requests, receiver) = mpsc::sync_channel::<Job>(1);
        let (finished, completed) = mpsc::sync_channel(1);
        let progress = Arc::new(Mutex::new(None));
        let updates = Arc::clone(&progress);
        std::thread::Builder::new()
            .name("lumi-ui-service".into())
            .spawn(move || {
                while let Ok(job) = receiver.recv() {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        transport.request(&job.operation, job.params, &mut |event, args| {
                            if event == "progress" {
                                let message = args
                                    .first()
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .chars()
                                    .take(256)
                                    .collect();
                                let fraction = args
                                    .get(1)
                                    .and_then(Value::as_f64)
                                    .filter(|value| value.is_finite())
                                    .unwrap_or(-1.0);
                                *updates
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                                    Some(Progress {
                                        id: job.id,
                                        message,
                                        fraction,
                                    });
                                repaint();
                            }
                        })
                    }))
                    .unwrap_or_else(|_| {
                        Err("Background service request failed unexpectedly.".into())
                    });
                    if finished
                        .send(Completed {
                            id: job.id,
                            operation: job.operation,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    repaint();
                }
            })?;
        Ok(Self {
            requests,
            completed,
            progress,
            busy: AtomicBool::new(false),
            next_id: 0,
        })
    }

    /// # Errors
    /// Rejects another operation while one is pending, exhausted IDs, or a
    /// disconnected worker. Rejected operations are never sent to the owner.
    pub fn submit(&mut self, operation: &str, params: Value) -> Result<u64, String> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("Another operation is in progress.".into());
        }
        let Some(id) = self.next_id.checked_add(1) else {
            self.busy.store(false, Ordering::Release);
            return Err("Operation identifiers exhausted.".into());
        };
        self.next_id = id;
        *self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        if self
            .requests
            .try_send(Job {
                id,
                operation: operation.into(),
                params,
            })
            .is_err()
        {
            self.busy.store(false, Ordering::Release);
            return Err("Background service worker is unavailable.".into());
        }
        Ok(id)
    }

    pub fn poll(&self) -> Option<Completed> {
        let completed = self.completed.try_recv().ok()?;
        self.progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        self.busy.store(false, Ordering::Release);
        Some(completed)
    }

    pub fn take_progress(&self) -> Option<Progress> {
        self.progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake {
        started: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    }
    impl Transport for Fake {
        fn request(
            &mut self,
            operation: &str,
            _: Value,
            progress: &mut dyn FnMut(&str, &[Value]),
        ) -> Result<Value, String> {
            progress("progress", &[json!("Applying…"), json!(0.5)]);
            self.started.send(()).unwrap();
            self.release.recv().unwrap();
            Ok(json!({"operation":operation,"last_applied":{"timestamp":"reference"}}))
        }
    }
    #[test]
    fn long_operations_coalesce_progress_reject_duplicate_writes_and_deliver_completion() {
        let (started, entered) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let mut bridge = Bridge::with_transport(
            Fake {
                started,
                release: blocked,
            },
            Arc::new(|| {}),
        )
        .unwrap();
        let id = bridge.submit("apply_face", json!({})).unwrap();
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(bridge.is_busy());
        assert!(bridge.submit("apply_face", json!({})).is_err());
        assert_eq!(bridge.take_progress().unwrap().fraction, 0.5);
        assert!(bridge.poll().is_none());
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let result = loop {
            if let Some(result) = bridge.poll() {
                break result;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        };
        assert_eq!(result.id, id);
        assert_eq!(result.result.unwrap()["operation"], "apply_face");
        assert!(!bridge.is_busy());
    }
}
