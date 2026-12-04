//! Deterministic `SensorHub` scheduling and freshness rules.

use crate::Sample;
use crate::SensorSampler;
use chrono::{Local, Timelike};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

pub const PREVIEW_LEASE_SECONDS: f64 = 5.0;
pub const MAX_CHANNELS: usize = 1024;
pub const MIN_ACTIVE_INTERVAL: f64 = 2.0;
pub const MAX_ACTIVE_INTERVAL: f64 = 60.0;

/// Provider interface consumed by the scheduler. Native and optional providers
/// can share the same freshness, preview, and precedence behavior.
pub trait SensorProvider: Send {
    fn metadata(&self) -> ProviderMetadata;
    fn supports(&self, key: &str) -> bool {
        self.metadata().supports(key)
    }
    fn poll(&mut self) -> BTreeMap<String, Sample>;
    fn is_external(&self) -> bool {
        self.metadata().external
    }
    fn is_clock(&self) -> bool {
        self.metadata().clock
    }
    fn available(&self) -> bool {
        self.metadata().available
    }
}

/// Immutable provider selection rules, available while its poll runs unlocked.
#[derive(Clone)]
pub struct ProviderMetadata {
    selector: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    pub external: bool,
    pub clock: bool,
    pub available: bool,
}

impl ProviderMetadata {
    pub fn new(selector: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        Self {
            selector: Arc::new(selector),
            external: false,
            clock: false,
            available: true,
        }
    }
    fn supports(&self, key: &str) -> bool {
        (self.selector)(key)
    }
}

/// Native `/proc` and `sysfs` metrics exposed through the shared hub contract.
impl SensorProvider for SensorSampler {
    fn metadata(&self) -> ProviderMetadata {
        ProviderMetadata::new(|key| {
            matches!(
                key,
                "cpu.load"
                    | "mem.load"
                    | "mem.used"
                    | "cpu.freq"
                    | "cpu.temp"
                    | "gpu.temp"
                    | "disk.used"
                    | "disk.load"
                    | "swap.load"
            ) || key.strip_prefix("cpu.freq.core").is_some_and(|index| {
                !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit())
            }) || key.starts_with("temp.")
        })
    }

    fn poll(&mut self) -> BTreeMap<String, Sample> {
        SensorSampler::poll(self)
            .iter()
            .filter(|(key, _)| !key.starts_with("clock."))
            .map(|(key, sample)| (key.clone(), sample.clone()))
            .collect()
    }
}

/// Wall-clock provider kept separate so clock previews never trigger hardware reads.
pub struct ClockProvider;

impl SensorProvider for ClockProvider {
    fn metadata(&self) -> ProviderMetadata {
        let mut metadata = ProviderMetadata::new(|key| key.starts_with("clock."));
        metadata.clock = true;
        metadata
    }
    fn poll(&mut self) -> BTreeMap<String, Sample> {
        let now = Local::now();
        let second_fraction =
            f64::from(now.second()) + f64::from(now.timestamp_subsec_micros()) / 1_000_000.0;
        BTreeMap::from([
            (
                "clock.time".into(),
                Sample::new(
                    "clock.time",
                    0.0,
                    "",
                    0.0,
                    Some(now.format("%H:%M").to_string()),
                ),
            ),
            (
                "clock.date".into(),
                Sample::new(
                    "clock.date",
                    0.0,
                    "",
                    0.0,
                    Some(now.format("%b %d").to_string()),
                ),
            ),
            (
                "clock.hms".into(),
                Sample::new(
                    "clock.hms",
                    f64::from(now.hour() * 10_000 + now.minute() * 100 + now.second()),
                    "",
                    0.0,
                    None,
                ),
            ),
            (
                "clock.second".into(),
                Sample::new(
                    "clock.second",
                    f64::from(now.second()),
                    "",
                    second_fraction / 60.0,
                    None,
                ),
            ),
            (
                "clock.minute".into(),
                Sample::new(
                    "clock.minute",
                    f64::from(now.minute()),
                    "",
                    (f64::from(now.minute()) * 60.0 + second_fraction) / 3600.0,
                    None,
                ),
            ),
            (
                "clock.hour".into(),
                Sample::new(
                    "clock.hour",
                    f64::from(now.hour() % 12),
                    "",
                    (f64::from(now.hour() % 12)
                        + f64::from(now.minute()) / 60.0
                        + second_fraction / 3600.0)
                        / 12.0,
                    None,
                ),
            ),
        ])
    }
}

/// Create the default native sampler and low-cost clock provider set.
#[must_use]
pub fn default_hub() -> SensorHub {
    SensorHub::new(vec![
        Box::new(SensorSampler::default()),
        Box::new(ClockProvider),
        Box::new(crate::lm_sensors::LmSensorsProvider::default()),
        Box::new(crate::external::NvidiaProvider::default()),
    ])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubError {
    InvalidInterval,
    Closed,
}

impl std::fmt::Display for HubError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidInterval => "Sensor update delay must be between 2 and 60 seconds.",
            Self::Closed => "Sensor hub is closed.",
        })
    }
}
impl std::error::Error for HubError {}

struct ProviderState {
    provider: Option<Box<dyn SensorProvider>>,
    metadata: ProviderMetadata,
    data: BTreeMap<String, Sample>,
    sampled_at: Option<f64>,
    due_at: f64,
}

pub(crate) struct PollJob {
    index: usize,
    provider: Box<dyn SensorProvider>,
}

pub(crate) struct CompletedPoll {
    job: PollJob,
    data: BTreeMap<String, Sample>,
}

impl PollJob {
    pub(crate) fn run(mut self) -> CompletedPoll {
        let data = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.provider.poll()))
            .unwrap_or_default();
        CompletedPoll {
            job: self,
            data: clean_samples(data),
        }
    }
}

/// Single-threaded scheduler core. A daemon can call `poll_due` from one
/// background worker while renderers read independent snapshots.
pub struct SensorHub {
    providers: Vec<ProviderState>,
    active: BTreeSet<String>,
    active_interval: Option<f64>,
    preview_expiry: BTreeMap<usize, f64>,
    registry: BTreeMap<String, Sample>,
    fresh: BTreeSet<String>,
}

impl SensorHub {
    pub(crate) fn clear(&mut self) {
        self.active.clear();
        self.active_interval = None;
        self.preview_expiry.clear();
        self.registry.clear();
        self.fresh.clear();
        for state in &mut self.providers {
            state.data.clear();
            state.sampled_at = None;
            state.due_at = 0.0;
        }
    }
    #[must_use]
    pub fn new(providers: Vec<Box<dyn SensorProvider>>) -> Self {
        Self {
            providers: providers
                .into_iter()
                .map(|provider| ProviderState {
                    metadata: provider.metadata(),
                    provider: Some(provider),
                    data: BTreeMap::new(),
                    sampled_at: None,
                    due_at: 0.0,
                })
                .collect(),
            active: BTreeSet::new(),
            active_interval: None,
            preview_expiry: BTreeMap::new(),
            registry: BTreeMap::new(),
            fresh: BTreeSet::new(),
        }
    }

    /// Activate the channels in a live layout and set their optional refresh delay.
    ///
    /// # Errors
    /// Returns `InvalidInterval` unless the interval is finite and 2 to 60 seconds.
    pub fn activate<I, S>(
        &mut self,
        keys: I,
        interval: Option<f64>,
        now: f64,
    ) -> Result<(), HubError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if interval.is_some_and(|value| {
            !value.is_finite() || !(MIN_ACTIVE_INTERVAL..=MAX_ACTIVE_INTERVAL).contains(&value)
        }) {
            return Err(HubError::InvalidInterval);
        }
        let keys: BTreeSet<String> = keys.into_iter().map(Into::into).collect();
        let interval_changed = interval != self.active_interval;
        let keys_changed = keys != self.active;
        if interval_changed || keys_changed {
            let before: Vec<bool> = (0..self.providers.len())
                .map(|i| self.is_needed(i, now))
                .collect();
            self.active = keys;
            self.active_interval = interval;
            for (i, state) in self.providers.iter_mut().enumerate() {
                let after = !state.metadata.clock
                    && state.metadata.available
                    && (self.active.iter().any(|key| state.metadata.supports(key))
                        || self
                            .preview_expiry
                            .get(&i)
                            .is_some_and(|expiry| *expiry > now));
                if after && !before[i] {
                    state.due_at = now;
                } else if after && interval_changed {
                    let uses_interval = self.active.iter().any(|key| state.metadata.supports(key));
                    state.due_at = state.sampled_at.unwrap_or(f64::NEG_INFINITY)
                        + period(state, interval, uses_interval, false);
                }
            }
        }
        Ok(())
    }

    /// Poll all providers that have reached their deadlines.
    pub fn poll_due(&mut self, now: f64) {
        while let Some(job) = self.begin_poll(now) {
            self.finish_poll(job.run(), now);
        }
        self.merge(now);
    }

    pub(crate) fn begin_poll(&mut self, now: f64) -> Option<PollJob> {
        self.expire_previews(now);
        let index = (0..self.providers.len()).find(|index| {
            self.is_needed(*index, now)
                && now >= self.providers[*index].due_at
                && self.providers[*index].provider.is_some()
        })?;
        self.providers[index]
            .provider
            .take()
            .map(|provider| PollJob { index, provider })
    }

    pub(crate) fn finish_poll(&mut self, result: CompletedPoll, now: f64) {
        let index = result.job.index;
        let state = &mut self.providers[index];
        state.provider = Some(result.job.provider);
        state.data = result.data;
        state.sampled_at = Some(now);
        self.fresh.extend(state.data.keys().cloned());
        let active = self.active.iter().any(|key| state.metadata.supports(key));
        state.due_at = now
            + period(
                state,
                self.active_interval,
                active,
                self.preview_expiry.contains_key(&index),
            );
        self.merge(now);
    }

    /// Lease available hardware providers for a bounded discovery pass. Actual
    /// provider I/O still runs outside the shared lock in the sampler worker.
    pub fn discover(&mut self, now: f64) -> BTreeMap<String, Sample> {
        self.expire_previews(now);
        for (index, state) in self.providers.iter_mut().enumerate() {
            if state.metadata.clock || !state.metadata.available {
                continue;
            }
            if !self
                .preview_expiry
                .get(&index)
                .is_some_and(|expiry| *expiry > now)
            {
                let period = if state.metadata.external { 5.0 } else { 2.0 };
                state.due_at = state
                    .due_at
                    .min(state.sampled_at.unwrap_or(f64::NEG_INFINITY) + period);
            }
            self.preview_expiry
                .insert(index, now + PREVIEW_LEASE_SECONDS);
        }
        self.snapshot::<&str>(&[], false, now)
    }

    /// Read requested channels, optionally extending preview sampling for them.
    pub fn snapshot<S: AsRef<str>>(
        &mut self,
        keys: &[S],
        preview: bool,
        now: f64,
    ) -> BTreeMap<String, Sample> {
        let keys: Vec<&str> = keys.iter().map(AsRef::as_ref).collect();
        self.expire_previews(now);
        if preview {
            for (i, state) in self.providers.iter_mut().enumerate() {
                if !state.metadata.clock
                    && state.metadata.available
                    && keys.iter().any(|key| state.metadata.supports(key))
                {
                    let was_active = self
                        .preview_expiry
                        .get(&i)
                        .is_some_and(|expiry| *expiry > now);
                    if !was_active {
                        let preview_period = if state.metadata.external { 5.0 } else { 2.0 };
                        state.due_at = state
                            .due_at
                            .min(state.sampled_at.unwrap_or(f64::NEG_INFINITY) + preview_period);
                    }
                    self.preview_expiry.insert(i, now + PREVIEW_LEASE_SECONDS);
                }
            }
        }
        if keys.iter().any(|key| key.starts_with("clock.")) {
            for state in &mut self.providers {
                if state.metadata.clock {
                    state.data = state
                        .provider
                        .as_mut()
                        .map_or_else(BTreeMap::new, |provider| clean_samples(provider.poll()));
                    state.sampled_at = Some(now);
                    self.fresh.extend(state.data.keys().cloned());
                    break;
                }
            }
        }
        self.merge(now);
        let mut result: BTreeMap<String, Sample> = self
            .registry
            .iter()
            .filter(|(key, _)| keys.is_empty() || keys.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        for (i, state) in self.providers.iter().enumerate() {
            let Some(sampled_at) = state.sampled_at else {
                continue;
            };
            let age = (now - sampled_at).max(0.0);
            let active = self.active.iter().any(|key| state.metadata.supports(key));
            if age
                <= 10.0_f64.max(
                    2.0 * period(
                        state,
                        self.active_interval,
                        active,
                        self.preview_expiry.contains_key(&i),
                    ),
                )
            {
                for key in state.data.keys() {
                    if let Some(sample) = result.get_mut(key) {
                        let delay = period(
                            state,
                            self.active_interval,
                            active,
                            self.preview_expiry.contains_key(&i),
                        );
                        sample.age_seconds = Some(age);
                        sample.stale = age > delay;
                    }
                }
            }
        }
        result
    }

    /// Return the scheduler's next poll or preview-expiry wake delay.
    pub fn next_wake_delay(&mut self, now: f64) -> Option<Duration> {
        self.expire_previews(now);
        let mut deadlines: Vec<f64> = (0..self.providers.len())
            .filter(|index| self.is_needed(*index, now))
            .map(|index| self.providers[index].due_at)
            .collect();
        deadlines.extend(self.preview_expiry.values().copied());
        deadlines
            .into_iter()
            .reduce(f64::min)
            .map(|deadline| Duration::from_secs_f64((deadline - now).max(0.05)))
    }

    fn is_needed(&self, index: usize, now: f64) -> bool {
        let state = &self.providers[index];
        !state.metadata.clock
            && state.metadata.available
            && (self.active.iter().any(|key| state.metadata.supports(key))
                || self
                    .preview_expiry
                    .get(&index)
                    .is_some_and(|expiry| *expiry > now))
    }

    fn expire_previews(&mut self, now: f64) {
        self.preview_expiry.retain(|_, expiry| *expiry > now);
    }

    fn merge(&mut self, now: f64) {
        let previous = std::mem::take(&mut self.registry);
        for (index, state) in self.providers.iter().enumerate() {
            let Some(sampled_at) = state.sampled_at else {
                continue;
            };
            let active = self.active.iter().any(|key| state.metadata.supports(key));
            let preview = self.preview_expiry.contains_key(&index);
            if now - sampled_at
                <= 10.0_f64.max(2.0 * period(state, self.active_interval, active, preview))
            {
                for (key, value) in &state.data {
                    let mut merged = value.clone();
                    if let Some(old) = previous.get(key) {
                        merged.history.clone_from(&old.history);
                    }
                    self.registry.insert(key.clone(), merged);
                }
            }
        }
        for key in &self.fresh {
            if let Some(sample) = self.registry.get_mut(key) {
                if sample.history.len() == crate::HISTORY {
                    sample.history.pop_front();
                }
                sample.history.push_back(sample.value);
            }
        }
        self.fresh.clear();
    }
}

fn period(state: &ProviderState, interval: Option<f64>, active: bool, preview: bool) -> f64 {
    let mut delay: f64 = if state.metadata.external { 15.0 } else { 10.0 };
    if active && let Some(interval) = interval {
        delay = delay.max(interval);
    }
    if preview {
        delay.min(if state.metadata.external { 5.0 } else { 2.0 })
    } else {
        delay
    }
}

fn clean_samples(mut samples: BTreeMap<String, Sample>) -> BTreeMap<String, Sample> {
    let mut clean = BTreeMap::new();
    for (key, sample) in samples.iter_mut().take(MAX_CHANNELS) {
        if key.len() > 256
            || sample.unit.len() > 128
            || !sample.value.is_finite()
            || !sample.rate.is_finite()
        {
            continue;
        }
        clean.insert(key.clone(), sample.clone());
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct FakeProvider {
        key: &'static str,
        external: bool,
        calls: Arc<AtomicUsize>,
    }

    impl SensorProvider for FakeProvider {
        fn metadata(&self) -> ProviderMetadata {
            let channel = self.key;
            let mut metadata = ProviderMetadata::new(move |key| key == channel);
            metadata.external = self.external;
            metadata
        }
        fn poll(&mut self) -> BTreeMap<String, Sample> {
            let value =
                f64::from(u32::try_from(self.calls.fetch_add(1, Ordering::SeqCst)).unwrap()) + 1.0;
            BTreeMap::from([(
                self.key.to_owned(),
                Sample {
                    key: self.key.to_owned(),
                    value,
                    unit: "%".into(),
                    rate: value / 100.0,
                    text: None,
                    history: VecDeque::new(),
                    age_seconds: None,
                    stale: false,
                },
            )])
        }
    }

    fn source(
        key: &'static str,
        external: bool,
        calls: &Arc<AtomicUsize>,
    ) -> Box<dyn SensorProvider> {
        Box::new(FakeProvider {
            key,
            external,
            calls: Arc::clone(calls),
        })
    }

    #[test]
    fn active_sampling_interval_and_provider_staleness_match_python_hub() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut hub = SensorHub::new(vec![source("cpu.load", false, &calls)]);
        hub.activate(["cpu.load"], Some(60.0), 0.0).unwrap();
        hub.poll_due(0.0);
        let first = hub.snapshot(&["cpu.load"], false, 0.0);
        assert_eq!(first["cpu.load"].age_seconds, Some(0.0));
        hub.snapshot(&["cpu.load"], false, 1.0);
        assert_eq!(
            hub.snapshot(&["cpu.load"], false, 1.5)["cpu.load"]
                .history
                .len(),
            1
        );
        hub.poll_due(59.0);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let old_but_fresh = hub.snapshot(&["cpu.load"], false, 59.0);
        assert!(!old_but_fresh["cpu.load"].stale);
        hub.poll_due(60.0);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let updated = hub.snapshot(&["cpu.load"], false, 60.0);
        assert_eq!(
            updated["cpu.load"]
                .history
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![1.0, 2.0]
        );
    }

    #[test]
    fn discovery_leases_all_providers_without_polling_inline_and_expires_when_unused() {
        let native = Arc::new(AtomicUsize::new(0));
        let external = Arc::new(AtomicUsize::new(0));
        let mut hub = SensorHub::new(vec![
            source("cpu.load", false, &native),
            source("vendor.temp", true, &external),
        ]);
        assert!(hub.snapshot::<&str>(&[], true, 0.0).is_empty());
        hub.poll_due(0.0);
        assert_eq!(native.load(Ordering::SeqCst), 0);
        assert!(hub.discover(0.0).is_empty());
        assert_eq!(native.load(Ordering::SeqCst), 0);
        assert_eq!(external.load(Ordering::SeqCst), 0);
        hub.poll_due(0.0);
        assert_eq!(native.load(Ordering::SeqCst), 1);
        assert_eq!(external.load(Ordering::SeqCst), 1);
        assert_eq!(hub.snapshot::<&str>(&[], false, 0.1).len(), 2);
        hub.poll_due(6.0);
        assert_eq!(native.load(Ordering::SeqCst), 1);
        assert_eq!(external.load(Ordering::SeqCst), 1);
        assert!(hub.next_wake_delay(6.0).is_none());
    }

    #[test]
    fn preview_lease_accelerates_provider_then_returns_to_normal_period() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut hub = SensorHub::new(vec![source("gpu.temp", true, &calls)]);
        hub.activate(["gpu.temp"], None, 0.0).unwrap();
        hub.snapshot(&["gpu.temp"], true, 0.0);
        hub.poll_due(0.0);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        hub.snapshot(&["gpu.temp"], true, 4.9);
        hub.poll_due(4.9);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        hub.poll_due(5.0);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        hub.poll_due(10.0);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        hub.poll_due(24.9);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        hub.poll_due(25.0);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn freshness_expires_values_and_rejects_invalid_intervals_and_samples() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut hub = SensorHub::new(vec![source("cpu.load", false, &calls)]);
        assert_eq!(
            hub.activate(["cpu.load"], Some(1.0), 0.0),
            Err(HubError::InvalidInterval)
        );
        hub.activate(["cpu.load"], None, 0.0).unwrap();
        hub.poll_due(0.0);
        assert!(hub.snapshot(&["cpu.load"], false, 21.0).is_empty());
    }

    #[test]
    fn default_clock_is_independent_of_native_hardware_provider() {
        let native = SensorSampler::default();
        assert!(native.supports("cpu.load"));
        assert!(native.supports("cpu.freq.core7"));
        assert!(native.supports("temp.coretemp.Package"));
        assert!(!native.supports("clock.time"));
        assert!(native.supports("disk.load"));

        let mut clock = ClockProvider;
        let samples = clock.poll();
        assert_eq!(samples.len(), 6);
        assert!(
            samples["clock.time"]
                .text
                .as_deref()
                .is_some_and(|text| text.len() == 5)
        );
        assert_eq!(samples["clock.second"].unit, "");
    }

    #[test]
    fn provider_samples_are_timestamped_at_poll_completion() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut hub = SensorHub::new(vec![source("cpu.load", false, &calls)]);
        hub.activate(["cpu.load"], None, 0.0).unwrap();
        let job = hub.begin_poll(0.0).unwrap();
        assert!(hub.snapshot(&["cpu.load"], false, 1.0).is_empty());
        hub.finish_poll(job.run(), 3.0);
        let snapshot = hub.snapshot(&["cpu.load"], false, 3.0);
        assert_eq!(snapshot["cpu.load"].age_seconds, Some(0.0));
        assert_eq!(hub.next_wake_delay(3.0), Some(Duration::from_secs(10)));
    }
}
