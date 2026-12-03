//! Background runner for a shared `SensorHub` instance.

use crate::Sample;
use crate::hub::{HubError, SensorHub, SensorProvider};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

struct Shared {
    hub: Mutex<SensorHub>,
    wake: Condvar,
    stop: AtomicBool,
    epoch: Instant,
}

/// A single background sampler shared by rendering and preview clients.
pub struct HubRuntime {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl HubRuntime {
    /// Start a scheduler worker. It remains idle until a layout or preview asks
    /// for sensor channels.
    ///
    /// # Errors
    /// Returns an I/O error if the background thread cannot be created.
    pub fn start(providers: Vec<Box<dyn SensorProvider>>) -> std::io::Result<Self> {
        Self::from_hub(SensorHub::new(providers))
    }

    /// Start a worker around an already configured hub.
    ///
    /// # Errors
    /// Returns an I/O error if the background thread cannot be created.
    pub fn from_hub(hub: SensorHub) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            hub: Mutex::new(hub),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
            epoch: Instant::now(),
        });
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("lumi-sensor-hub".into())
            .spawn(move || run(&worker_shared))?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Activate live overlay channels and set the optional refresh interval.
    ///
    /// # Errors
    /// Returns `HubError::InvalidInterval` for an out-of-range refresh interval.
    pub fn activate<I, S>(&self, keys: I, interval: Option<f64>) -> Result<(), HubError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let now = self.shared.epoch.elapsed().as_secs_f64();
        self.shared
            .hub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .activate(keys, interval, now)?;
        self.shared.wake.notify_one();
        Ok(())
    }

    /// Read a stable snapshot. Preview reads acquire a temporary fast-sampling lease.
    pub fn snapshot<S: AsRef<str>>(&self, keys: &[S], preview: bool) -> BTreeMap<String, Sample> {
        let now = self.shared.epoch.elapsed().as_secs_f64();
        let result = self
            .shared
            .hub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .snapshot(keys, preview, now);
        if preview {
            self.shared.wake.notify_one();
        }
        result
    }

    /// Stop the worker and wait for its current provider poll to finish.
    pub fn close(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.wake.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for HubRuntime {
    fn drop(&mut self) {
        self.close();
    }
}

fn run(shared: &Shared) {
    let mut hub = shared
        .hub
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while !shared.stop.load(Ordering::Acquire) {
        let now = shared.epoch.elapsed().as_secs_f64();
        hub.poll_due(now);
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        match hub.next_wake_delay(now) {
            Some(delay) => {
                let (guard, _) = shared
                    .wake
                    .wait_timeout(hub, delay)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                hub = guard;
            }
            None => {
                hub = shared
                    .wake
                    .wait(hub)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::SensorProvider;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    struct Counter(Arc<AtomicUsize>);
    impl SensorProvider for Counter {
        fn supports(&self, key: &str) -> bool {
            key == "test.value"
        }
        fn poll(&mut self) -> BTreeMap<String, Sample> {
            let value = f64::from(u32::try_from(self.0.fetch_add(1, Ordering::SeqCst)).unwrap());
            BTreeMap::from([(
                "test.value".into(),
                Sample {
                    key: "test.value".into(),
                    value,
                    unit: String::new(),
                    rate: 0.0,
                    text: None,
                    history: VecDeque::new(),
                    age_seconds: None,
                    stale: false,
                },
            )])
        }
    }

    #[test]
    fn background_worker_samples_after_activation_and_stops_cleanly() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut runtime = HubRuntime::start(vec![Box::new(Counter(Arc::clone(&calls)))]).unwrap();
        runtime.activate(["test.value"], None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while calls.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let snapshot = runtime.snapshot(&["test.value"], false);
        assert_eq!(snapshot["test.value"].value, 0.0);
        runtime.close();
        assert!(runtime.worker.is_none());
    }
}
