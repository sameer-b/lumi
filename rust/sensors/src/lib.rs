//! Linux `/proc` and `sysfs` telemetry provider for Lumi overlays.

pub mod external;
pub mod hub;
pub mod lm_sensors;
pub mod runtime;

use chrono::{Local, Timelike};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

pub const HISTORY: usize = 120;
const CPU_CHIPS: &[&str] = &[
    "k10temp",
    "coretemp",
    "zenpower",
    "cpu_thermal",
    "cpu-thermal",
    "acpitz",
    "scpi_sensors",
    "via_cputemp",
    "fam15h_power",
];
const GPU_CHIPS: &[&str] = &["amdgpu", "nvidia", "nouveau", "radeon", "radeondrm"];
const CPU_TEMP_PREF: &[&str] = &["package", "tctl", "tdie", "cpu", "composite", "temp1"];

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub key: String,
    pub value: f64,
    pub unit: String,
    pub rate: f64,
    pub text: Option<String>,
    pub history: VecDeque<f64>,
    pub age_seconds: Option<f64>,
    pub stale: bool,
}

impl Sample {
    pub(crate) fn new(key: &str, value: f64, unit: &str, rate: f64, text: Option<String>) -> Self {
        Self {
            key: key.to_owned(),
            value,
            unit: unit.to_owned(),
            rate: clamp01(rate),
            text,
            history: VecDeque::new(),
            age_seconds: Some(0.0),
            stale: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SensorPaths {
    pub proc_stat: PathBuf,
    pub proc_meminfo: PathBuf,
    pub proc_cpuinfo: PathBuf,
    pub cpu_root: PathBuf,
    pub hwmon_root: PathBuf,
    pub disk_root: PathBuf,
}

impl Default for SensorPaths {
    fn default() -> Self {
        Self {
            proc_stat: "/proc/stat".into(),
            proc_meminfo: "/proc/meminfo".into(),
            proc_cpuinfo: "/proc/cpuinfo".into(),
            cpu_root: "/sys/devices/system/cpu".into(),
            hwmon_root: "/sys/class/hwmon".into(),
            disk_root: "/".into(),
        }
    }
}

#[derive(Debug)]
pub struct SensorSampler {
    paths: SensorPaths,
    previous_cpu: Option<(u64, u64)>,
    samples: BTreeMap<String, Sample>,
}

impl Default for SensorSampler {
    fn default() -> Self {
        Self::new(SensorPaths::default())
    }
}

impl SensorSampler {
    #[must_use]
    pub fn new(paths: SensorPaths) -> Self {
        let previous_cpu = fs::read_to_string(&paths.proc_stat)
            .ok()
            .and_then(|text| parse_cpu_ticks(&text));
        Self {
            paths,
            previous_cpu,
            samples: BTreeMap::new(),
        }
    }

    /// Sample current Linux CPU, memory, frequency, temperature, and local clock values.
    #[allow(clippy::too_many_lines)]
    pub fn poll(&mut self) -> &BTreeMap<String, Sample> {
        let now = Local::now();
        let timestamp_text = now.format("%H:%M").to_string();
        let date_text = now.format("%b %d").to_string();
        let mut fresh = BTreeMap::new();
        fresh.insert(
            "clock.time".into(),
            Sample::new("clock.time", 0.0, "", 0.0, Some(timestamp_text)),
        );
        fresh.insert(
            "clock.date".into(),
            Sample::new("clock.date", 0.0, "", 0.0, Some(date_text)),
        );
        fresh.insert(
            "clock.hms".into(),
            Sample::new(
                "clock.hms",
                f64::from(now.hour() * 10_000 + now.minute() * 100 + now.second()),
                "",
                0.0,
                None,
            ),
        );
        let second_fraction =
            f64::from(now.second()) + f64::from(now.timestamp_subsec_micros()) / 1_000_000.0;
        fresh.insert(
            "clock.second".into(),
            Sample::new(
                "clock.second",
                f64::from(now.second()),
                "",
                second_fraction / 60.0,
                None,
            ),
        );
        fresh.insert(
            "clock.minute".into(),
            Sample::new(
                "clock.minute",
                f64::from(now.minute()),
                "",
                (f64::from(now.minute()) * 60.0 + second_fraction) / 3600.0,
                None,
            ),
        );
        fresh.insert(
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
        );

        if let Ok(contents) = fs::read_to_string(&self.paths.proc_stat) {
            if let Some(current) = parse_cpu_ticks(&contents) {
                if let Some(previous) = self.previous_cpu {
                    if let Some(load) = cpu_load(previous, current) {
                        fresh.insert(
                            "cpu.load".into(),
                            Sample::new("cpu.load", load, "%", load / 100.0, None),
                        );
                    }
                }
                self.previous_cpu = Some(current);
            }
        }
        if let Ok(contents) = fs::read_to_string(&self.paths.proc_meminfo) {
            if let Some(percent) = parse_swap(&contents) {
                fresh.insert(
                    "swap.load".into(),
                    Sample::new("swap.load", percent, "%", 0.0, None),
                );
            }
            if let Some((total, used)) = parse_memory(&contents) {
                let percent = used * 100.0 / total;
                fresh.insert(
                    "mem.load".into(),
                    Sample::new("mem.load", percent, "%", percent / 100.0, None),
                );
                fresh.insert(
                    "mem.used".into(),
                    Sample::new(
                        "mem.used",
                        used / 1_073_741_824.0,
                        "GB",
                        percent / 100.0,
                        None,
                    ),
                );
            }
        }
        if let Ok(space) = lumi_platform::filesystem_space(&self.paths.disk_root) {
            if let Some((used_gb, percent)) = disk_metrics(space) {
                fresh.insert(
                    "disk.used".into(),
                    Sample::new("disk.used", used_gb, "GB", percent / 100.0, None),
                );
                fresh.insert(
                    "disk.load".into(),
                    Sample::new("disk.load", percent, "%", percent / 100.0, None),
                );
            }
        }
        if let Some(frequencies) = cpu_frequencies(&self.paths) {
            for (index, mhz) in &frequencies {
                fresh.insert(
                    format!("cpu.freq.core{index}"),
                    Sample::new(&format!("cpu.freq.core{index}"), *mhz, "MHz", 0.0, None),
                );
            }
            if let Some(fastest) = frequencies.iter().map(|(_, mhz)| *mhz).reduce(f64::max) {
                fresh.insert(
                    "cpu.freq".into(),
                    Sample::new("cpu.freq", fastest, "MHz", 0.0, None),
                );
            }
        }
        for (key, (value, unit, rate)) in temperatures(&self.paths.hwmon_root) {
            fresh.insert(key.clone(), Sample::new(&key, value, &unit, rate, None));
        }
        self.samples.retain(|key, _| fresh.contains_key(key));
        for (key, mut sample) in fresh {
            if let Some(previous) = self.samples.get(&key) {
                sample.history.clone_from(&previous.history);
            }
            if sample.history.len() == HISTORY {
                sample.history.pop_front();
            }
            sample.history.push_back(sample.value);
            self.samples.insert(key, sample);
        }
        &self.samples
    }

    #[must_use]
    pub fn snapshot(&self, keys: &[String]) -> BTreeMap<String, Sample> {
        if keys.is_empty() {
            return self.samples.clone();
        }
        keys.iter()
            .filter_map(|key| {
                self.samples
                    .get(key)
                    .map(|sample| (key.clone(), sample.clone()))
            })
            .collect()
    }
}

#[must_use]
pub fn parse_cpu_ticks(contents: &str) -> Option<(u64, u64)> {
    let line = contents.lines().find(|line| line.starts_with("cpu "))?;
    let values: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if values.len() < 4 {
        return None;
    }
    // Linux includes guest ticks in user/nice already. Match psutil by
    // excluding those counters rather than counting virtual CPU work twice.
    let total = values
        .iter()
        .take(8)
        .try_fold(0_u64, |sum, value| sum.checked_add(*value))?;
    let idle = values[3].saturating_add(values.get(4).copied().unwrap_or(0));
    Some((total.saturating_sub(idle), total))
}

#[must_use]
#[allow(clippy::cast_precision_loss)] // Tick deltas are one poll apart and stay far below f64's exact integer limit.
pub fn cpu_load(previous: (u64, u64), current: (u64, u64)) -> Option<f64> {
    let total = current.1.checked_sub(previous.1)?;
    let busy = current.0.checked_sub(previous.0)?;
    Some(if total == 0 {
        0.0
    } else {
        (clamp01(busy as f64 / total as f64) * 1000.0).round_ties_even() / 10.0
    })
}

#[must_use]
pub fn parse_memory(contents: &str) -> Option<(f64, f64)> {
    let mut fields = BTreeMap::new();
    for line in contents.lines() {
        let (key, rest) = line.split_once(':')?;
        let kib = rest.split_whitespace().next()?.parse::<f64>().ok()?;
        fields.insert(key, kib * 1024.0);
    }
    let total = *fields.get("MemTotal")?;
    let available = fields.get("MemAvailable").copied().unwrap_or_else(|| {
        fields.get("MemFree").copied().unwrap_or(0.0)
            + fields.get("Buffers").copied().unwrap_or(0.0)
            + fields.get("Cached").copied().unwrap_or(0.0)
    });
    (total > 0.0).then_some((total, (total - available).max(0.0)))
}

fn parse_swap(contents: &str) -> Option<f64> {
    let field = |key: &str| {
        contents.lines().find_map(|line| {
            let (name, rest) = line.split_once(':')?;
            (name == key)
                .then(|| rest.split_whitespace().next()?.parse::<f64>().ok())
                .flatten()
        })
    };
    let total = field("SwapTotal")?;
    let free = field("SwapFree")?;
    if !total.is_finite() || !free.is_finite() || total < 0.0 || free < 0.0 {
        return None;
    }
    Some(if total == 0.0 {
        0.0
    } else {
        (((total - free).max(0.0) / total) * 1000.0).round_ties_even() / 10.0
    })
}

#[allow(clippy::cast_precision_loss)] // Filesystem counters are converted to display-only percentages/GB.
fn disk_metrics(space: lumi_platform::FilesystemSpace) -> Option<(f64, f64)> {
    let used = space
        .blocks
        .checked_sub(space.free_blocks)?
        .checked_mul(space.fragment_size)?;
    let available = space.available_blocks.checked_mul(space.fragment_size)?;
    let denominator = used.checked_add(available)?;
    let percent = if denominator == 0 {
        0.0
    } else {
        (used as f64 / denominator as f64 * 1000.0).round_ties_even() / 10.0
    };
    Some((used as f64 / 1_073_741_824.0, percent))
}

fn cpu_frequencies(paths: &SensorPaths) -> Option<Vec<(usize, f64)>> {
    let mut values = Vec::new();
    if let Ok(entries) = fs::read_dir(&paths.cpu_root) {
        let mut cpus: Vec<_> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_name().and_then(|name| name.to_str())?;
                let index = name.strip_prefix("cpu")?.parse::<usize>().ok()?;
                Some((index, path))
            })
            .collect();
        cpus.sort_by_key(|(index, _)| *index);
        for (index, cpu) in cpus {
            let mut frequency = None;
            for file in ["scaling_cur_freq", "cpuinfo_cur_freq"] {
                if let Ok(raw) = fs::read_to_string(cpu.join("cpufreq").join(file)) {
                    if let Ok(khz) = raw.trim().parse::<f64>() {
                        if khz.is_finite() && khz > 0.0 {
                            frequency = Some(khz / 1000.0);
                            break;
                        }
                    }
                }
            }
            if let Some(mhz) = frequency {
                values.push((index, mhz));
            }
        }
    }
    if values.is_empty() {
        if let Ok(contents) = fs::read_to_string(&paths.proc_cpuinfo) {
            let mut current_processor = None;
            for line in contents.lines() {
                if let Some(raw) = line.strip_prefix("processor") {
                    current_processor = raw
                        .split_once(':')
                        .and_then(|(_, value)| value.trim().parse().ok());
                } else if let Some(raw) = line.strip_prefix("cpu MHz") {
                    let mhz = raw
                        .split_once(':')
                        .and_then(|(_, value)| value.trim().parse::<f64>().ok());
                    if let (Some(index), Some(mhz)) = (current_processor, mhz) {
                        if mhz.is_finite() && mhz > 0.0 {
                            values.push((index, mhz));
                        }
                    }
                }
            }
        }
    }
    (!values.is_empty()).then_some(values)
}

#[allow(clippy::too_many_lines)]
fn temperatures(root: &Path) -> BTreeMap<String, (f64, String, f64)> {
    let mut output = BTreeMap::new();
    let Ok(entries) = fs::read_dir(root) else {
        return output;
    };
    let mut chips: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    chips.sort();
    let mut cpu_best = None;
    let mut gpu_best = None;
    for chip_path in chips {
        let chip_name = fs::read_to_string(chip_path.join("name"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        if chip_name.is_empty() {
            continue;
        }
        let cpu_adapter = CPU_CHIPS
            .iter()
            .any(|name| chip_name.to_lowercase().contains(name));
        let gpu_adapter = GPU_CHIPS
            .iter()
            .any(|name| chip_name.to_lowercase().contains(name));
        let Ok(files) = fs::read_dir(&chip_path) else {
            continue;
        };
        let mut inputs: Vec<_> = files
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("temp") && name.ends_with("_input"))
            })
            .collect();
        inputs.sort();
        let mut chip_values = Vec::new();
        for (index, input) in inputs.into_iter().enumerate() {
            let Some(stem) = input
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix("_input"))
            else {
                continue;
            };
            let Ok(raw) = fs::read_to_string(&input) else {
                continue;
            };
            let Ok(milli) = raw.trim().parse::<f64>() else {
                continue;
            };
            let celsius = milli / 1000.0;
            if !celsius.is_finite() {
                continue;
            }
            let label = fs::read_to_string(chip_path.join(format!("{stem}_label")))
                .unwrap_or_default()
                .trim()
                .to_owned();
            let label = if label.is_empty() {
                index.to_string()
            } else {
                label
            };
            let key = format!("temp.{chip_name}.{label}");
            output.insert(key, (celsius, "°C".to_owned(), clamp01(celsius / 100.0)));
            chip_values.push((label, celsius));
        }
        let preferences: &[&str] = if cpu_adapter {
            CPU_TEMP_PREF
        } else if gpu_adapter {
            &["edge", "junction", "temp1"]
        } else {
            &[]
        };
        let selected = preferences
            .iter()
            .find_map(|preference| {
                chip_values
                    .iter()
                    .find(|(label, _)| label.to_lowercase().contains(preference))
                    .map(|(_, value)| *value)
            })
            .or_else(|| chip_values.first().map(|(_, value)| *value));
        if cpu_adapter && cpu_best.is_none() {
            cpu_best = selected;
        }
        if gpu_adapter && gpu_best.is_none() {
            gpu_best = selected;
        }
    }
    for (key, value) in [("cpu.temp", cpu_best), ("gpu.temp", gpu_best)] {
        if let Some(value) = value {
            output.insert(
                key.to_owned(),
                (value, "°C".to_owned(), clamp01(value / 100.0)),
            );
        }
    }
    output
}

fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_cpu_load_from_proc_stat_deltas() {
        let before = parse_cpu_ticks("cpu 10 0 10 70 10 0 0 0\n").unwrap();
        let after = parse_cpu_ticks("cpu 20 0 20 130 10 0 0 0\n").unwrap();
        assert_eq!(cpu_load(before, after), Some(25.0));
    }

    #[test]
    fn cpu_load_excludes_guest_ticks_rejects_malformed_input_and_rounds_like_psutil() {
        let before = parse_cpu_ticks("cpu 10 0 10 70 10 0 0 0 5 0\n").unwrap();
        let after = parse_cpu_ticks("cpu 20 0 20 130 10 0 0 0 15 0\n").unwrap();
        assert_eq!(cpu_load(before, after), Some(25.0));
        assert_eq!(cpu_load((0, 0), (1, 3)), Some(33.3));
        assert_eq!(cpu_load((10, 20), (10, 20)), Some(0.0));
        assert!(parse_cpu_ticks("cpu 10 broken 10 70 10\n").is_none());
        assert!(parse_cpu_ticks("cpu 18446744073709551615 1 1 1\n").is_none());
    }

    #[test]
    fn computes_memory_from_available_pages() {
        let input = "MemTotal: 1000 kB\nMemFree: 100 kB\nMemAvailable: 250 kB\nBuffers: 50 kB\nCached: 200 kB\n";
        assert_eq!(parse_memory(input), Some((1_024_000.0, 768_000.0)));
    }

    #[test]
    fn disk_percent_excludes_reserved_blocks_from_user_capacity() {
        let space = lumi_platform::FilesystemSpace {
            blocks: 100,
            free_blocks: 50,
            available_blocks: 40,
            fragment_size: 1_073_741_824,
        };
        assert_eq!(disk_metrics(space), Some((50.0, 55.6)));
        assert!(
            disk_metrics(lumi_platform::FilesystemSpace {
                blocks: u64::MAX,
                free_blocks: 0,
                ..space
            })
            .is_none()
        );
    }

    #[test]
    fn swap_percent_handles_disabled_and_unavailable_swap() {
        assert_eq!(
            parse_swap("SwapTotal: 1000 kB\nSwapFree: 750 kB\n"),
            Some(25.0)
        );
        assert_eq!(parse_swap("SwapTotal: 0 kB\nSwapFree: 0 kB\n"), Some(0.0));
        assert_eq!(parse_swap("SwapTotal: NaN kB\nSwapFree: 750 kB\n"), None);
        assert_eq!(parse_swap("MemTotal: 1000 kB\n"), None);
    }

    #[test]
    fn clamps_temperature_and_usage_rates() {
        assert_eq!(clamp01(-2.0), 0.0);
        assert_eq!(clamp01(1.5), 1.0);
    }

    #[test]
    fn chooses_the_fastest_core_without_renumbering_sysfs_cpu_ids() {
        let root = std::env::temp_dir().join(format!("lumi-sensors-{}", std::process::id()));
        let cpu_root = root.join("cpu");
        for (id, khz) in [(0, 3_900_000), (2, 4_300_000)] {
            let directory = cpu_root.join(format!("cpu{id}/cpufreq"));
            fs::create_dir_all(&directory).unwrap();
            fs::write(directory.join("scaling_cur_freq"), khz.to_string()).unwrap();
        }
        let paths = SensorPaths {
            proc_stat: root.join("stat"),
            proc_meminfo: root.join("meminfo"),
            proc_cpuinfo: root.join("cpuinfo"),
            cpu_root,
            hwmon_root: root.join("hwmon"),
            disk_root: root.clone(),
        };
        fs::create_dir_all(&root).unwrap();
        fs::write(&paths.proc_stat, "cpu 10 0 10 70 10 0 0 0\n").unwrap();
        fs::write(
            &paths.proc_meminfo,
            "MemTotal: 1000 kB\nMemAvailable: 250 kB\n",
        )
        .unwrap();
        let mut sampler = SensorSampler::new(paths.clone());
        fs::write(&paths.proc_stat, "cpu 20 0 20 130 10 0 0 0\n").unwrap();
        let readings = sampler.poll();
        assert_eq!(readings["cpu.freq"].value, 4300.0);
        assert_eq!(readings["cpu.freq.core0"].value, 3900.0);
        assert_eq!(readings["cpu.freq.core2"].value, 4300.0);
        assert_eq!(readings["cpu.load"].value, 25.0);
        fs::remove_dir_all(root).unwrap();
    }
}
