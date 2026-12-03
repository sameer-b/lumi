//! Deterministic `SensorHub` scheduling and freshness rules.

use crate::Sample;
use std::collections::{BTreeMap, BTreeSet};

pub const PREVIEW_LEASE_SECONDS: f64 = 5.0;
pub const MAX_CHANNELS: usize = 1024;
pub const MIN_ACTIVE_INTERVAL: f64 = 2.0;
pub const MAX_ACTIVE_INTERVAL: f64 = 60.0;

/// Provider interface consumed by the scheduler. Native and optional providers
/// can share the same freshness, preview, and precedence behavior.
pub trait SensorProvider: Send {
    fn supports(&self, key: &str) -> bool;
    fn poll(&mut self) -> BTreeMap<String, Sample>;
    fn is_external(&self) -> bool {
        false
    }
    fn is_clock(&self) -> bool {
        false
    }
    fn available(&self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubError {
    InvalidInterval,
}

struct ProviderState {
    provider: Box<dyn SensorProvider>,
    data: BTreeMap<String, Sample>,
    sampled_at: Option<f64>,
    due_at: f64,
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
    #[must_use]
    pub fn new(providers: Vec<Box<dyn SensorProvider>>) -> Self {
        Self {
            providers: providers
                .into_iter()
                .map(|provider| ProviderState {
                    provider,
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
                let after = !state.provider.is_clock()
                    && state.provider.available()
                    && (self.active.iter().any(|key| state.provider.supports(key))
                        || self
                            .preview_expiry
                            .get(&i)
                            .is_some_and(|expiry| *expiry > now));
                if after && !before[i] {
                    state.due_at = now;
                } else if after && interval_changed {
                    let uses_interval = self.active.iter().any(|key| state.provider.supports(key));
                    state.due_at = state.sampled_at.unwrap_or(f64::NEG_INFINITY)
                        + period(state, interval, uses_interval, false);
                }
            }
        }
        Ok(())
    }

    /// Poll all providers that have reached their deadlines.
    pub fn poll_due(&mut self, now: f64) {
        self.expire_previews(now);
        for i in 0..self.providers.len() {
            if self.is_needed(i, now) && now >= self.providers[i].due_at {
                let samples = clean_samples(self.providers[i].provider.poll());
                let state = &mut self.providers[i];
                state.data = samples;
                state.sampled_at = Some(now);
                self.fresh.extend(state.data.keys().cloned());
                let active = self.active.iter().any(|key| state.provider.supports(key));
                state.due_at = now
                    + period(
                        state,
                        self.active_interval,
                        active,
                        self.preview_expiry.contains_key(&i),
                    );
            }
        }
        self.merge(now);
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
                if !state.provider.is_clock()
                    && state.provider.available()
                    && keys.iter().any(|key| state.provider.supports(key))
                {
                    let was_active = self
                        .preview_expiry
                        .get(&i)
                        .is_some_and(|expiry| *expiry > now);
                    if !was_active {
                        let preview_period = if state.provider.is_external() {
                            5.0
                        } else {
                            2.0
                        };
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
                if state.provider.is_clock() {
                    state.data = clean_samples(state.provider.poll());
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
            let active = self.active.iter().any(|key| state.provider.supports(key));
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

    fn is_needed(&self, index: usize, now: f64) -> bool {
        let state = &self.providers[index];
        !state.provider.is_clock()
            && state.provider.available()
            && (self.active.iter().any(|key| state.provider.supports(key))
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
            let active = self.active.iter().any(|key| state.provider.supports(key));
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
    let mut delay: f64 = if state.provider.is_external() {
        15.0
    } else {
        10.0
    };
    if active {
        if let Some(interval) = interval {
            delay = delay.max(interval);
        }
    }
    if preview {
        delay.min(if state.provider.is_external() {
            5.0
        } else {
            2.0
        })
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
        fn supports(&self, key: &str) -> bool {
            key == self.key
        }
        fn is_external(&self) -> bool {
            self.external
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
}
