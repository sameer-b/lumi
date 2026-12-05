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

/// Cloneable access to snapshots/activation without owning the sampler thread.
#[derive(Clone)]
pub struct HubHandle {
    shared: Arc<Shared>,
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
        self.handle().activate(keys, interval)
    }

    /// Read a stable snapshot. Preview reads acquire a temporary fast-sampling lease.
    pub fn snapshot<S: AsRef<str>>(&self, keys: &[S], preview: bool) -> BTreeMap<String, Sample> {
        self.handle().snapshot(keys, preview)
    }

    #[must_use]
    pub fn handle(&self) -> HubHandle {
        HubHandle {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Stop the worker and wait for its current provider poll to finish.
    pub fn close(&mut self) {
        {
            // Hold the wait mutex while changing the predicate. Otherwise a
            // worker can observe stop=false, miss notify_all, then sleep forever.
            let _guard = self
                .shared
                .hub
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.shared.stop.store(true, Ordering::Release);
            self.shared.wake.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.shared
            .hub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

impl HubHandle {
    /// Lease a bounded discovery scan without polling under the shared lock.
    pub fn discover(&self) -> BTreeMap<String, Sample> {
        let mut hub = self
            .shared
            .hub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.shared.stop.load(Ordering::Acquire) {
            return BTreeMap::new();
        }
        let samples = hub.discover(self.shared.epoch.elapsed().as_secs_f64());
        drop(hub);
        self.shared.wake.notify_one();
        samples
    }
    /// Activate channels without acquiring ownership of the worker's lifetime.
    ///
    /// # Errors
    /// Returns `HubError::Closed` after owner shutdown, or `InvalidInterval`.
    pub fn activate<I, S>(&self, keys: I, interval: Option<f64>) -> Result<(), HubError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut hub = self
            .shared
            .hub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.shared.stop.load(Ordering::Acquire) {
            return Err(HubError::Closed);
        }
        hub.activate(keys, interval, self.shared.epoch.elapsed().as_secs_f64())?;
        self.shared.wake.notify_one();
        Ok(())
    }

    /// Read snapshots for rendering or service clients; shutdown returns no samples.
    pub fn snapshot<S: AsRef<str>>(&self, keys: &[S], preview: bool) -> BTreeMap<String, Sample> {
        if self.shared.stop.load(Ordering::Acquire) {
            return BTreeMap::new();
        }
        let now = self.shared.epoch.elapsed().as_secs_f64();
        let mut hub = self
            .shared
            .hub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.shared.stop.load(Ordering::Acquire) {
            return BTreeMap::new();
        }
        let result = hub.snapshot(keys, preview, now);
        drop(hub);
        if preview {
            self.shared.wake.notify_one();
        }
        result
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
        if let Some(job) = hub.begin_poll(now) {
            // Keep the scheduling state available to previews and activation
            // while a provider performs filesystem or external-process I/O.
            drop(hub);
            let result = job.run();
            hub = shared
                .hub
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if shared.stop.load(Ordering::Acquire) {
                break;
            }
            hub.finish_poll(result, shared.epoch.elapsed().as_secs_f64());
            continue;
        }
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
        fn metadata(&self) -> crate::hub::ProviderMetadata {
            crate::hub::ProviderMetadata::new(|key| key == "test.value")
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
    fn idle_workers_never_miss_shutdown_notification() {
        let (completed, observed) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            for _ in 0..200 {
                let mut runtime = HubRuntime::start(Vec::new()).unwrap();
                thread::yield_now();
                runtime.close();
            }
            completed.send(()).unwrap();
        });
        observed
            .recv_timeout(Duration::from_secs(10))
            .expect("idle sensor shutdown lost its wake notification");
        worker.join().unwrap();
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

    #[test]
    fn stalled_provider_does_not_block_snapshots_or_layout_activation() {
        use std::sync::mpsc;
        struct StalledProvider {
            started: mpsc::Sender<()>,
            release: mpsc::Receiver<()>,
        }
        impl SensorProvider for StalledProvider {
            fn metadata(&self) -> crate::hub::ProviderMetadata {
                crate::hub::ProviderMetadata::new(|key| key == "test.value")
            }
            fn poll(&mut self) -> BTreeMap<String, Sample> {
                self.started.send(()).unwrap();
                self.release.recv().unwrap();
                BTreeMap::from([(
                    "test.value".into(),
                    Sample::new("test.value", 42.0, "", 0.0, None),
                )])
            }
        }
        let (started, entered) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let mut runtime = HubRuntime::start(vec![
            Box::new(StalledProvider {
                started,
                release: blocked,
            }),
            Box::new(crate::hub::ClockProvider),
        ])
        .unwrap();
        runtime.activate(["test.value"], None).unwrap();
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        let (completed, observed) = mpsc::channel();
        thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let snapshot = runtime.snapshot(&["clock.time", "test.value"], true);
                runtime.activate(["clock.time"], None).unwrap();
                completed.send(snapshot).unwrap();
            });
            let response = observed.recv_timeout(Duration::from_secs(1));
            // Always release the provider before asserting, so a regression
            // reports a test failure instead of hanging the test process.
            release.send(()).unwrap();
            reader.join().unwrap();
            let snapshot = response.expect("snapshot/activation waited for provider I/O");
            assert!(snapshot.contains_key("clock.time"));
            assert!(!snapshot.contains_key("test.value"));
        });
        runtime.close();
    }

    #[test]
    fn cloned_handles_cannot_restart_sampling_after_owner_shutdown() {
        let mut runtime = HubRuntime::start(vec![Box::new(crate::hub::ClockProvider)]).unwrap();
        let handle = runtime.handle();
        let second = handle.clone();
        assert!(
            handle
                .snapshot(&["clock.time"], true)
                .contains_key("clock.time")
        );
        runtime.close();
        assert!(second.snapshot(&["clock.time"], true).is_empty());
        assert_eq!(handle.activate(["clock.time"], None), Err(HubError::Closed));
        drop(runtime);
        assert!(handle.snapshot(&["clock.time"], false).is_empty());
    }
}
