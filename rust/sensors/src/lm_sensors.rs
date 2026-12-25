//! Optional lm-sensors provider preserving the reference's ordered alias selection.

use crate::external::{find_program, run_bounded};
use crate::{
    CPU_CHIPS, CPU_TEMP_PREF, GPU_CHIPS, Sample,
    hub::{ProviderMetadata, SensorProvider},
};
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::{Value, value::RawValue};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

pub struct LmSensorsProvider {
    binary: Option<PathBuf>,
}

impl Default for LmSensorsProvider {
    fn default() -> Self {
        Self {
            binary: find_program("sensors"),
        }
    }
}

impl SensorProvider for LmSensorsProvider {
    fn metadata(&self) -> ProviderMetadata {
        let mut metadata = ProviderMetadata::new(|key| {
            key.starts_with("cpu.temp") || key.starts_with("gpu.temp") || key.starts_with("temp.")
        });
        metadata.available = self.binary.is_some();
        metadata.external = true;
        metadata
    }
    fn poll(&mut self) -> BTreeMap<String, Sample> {
        let Some(binary) = &self.binary else {
            return BTreeMap::new();
        };
        let mut command = Command::new(binary);
        command.arg("-j");
        run_bounded(&mut command, Duration::from_secs(3)).map_or_else(
            |_| BTreeMap::new(),
            |output| parse_lm_sensors_output(&output),
        )
    }
}

// Avoid enabling serde_json's workspace-wide preserve_order feature: that
// could change Face serialization and content hashes in unrelated crates.
struct OrderedObject(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for OrderedObject {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;
        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = OrderedObject;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut entries: Vec<(String, Box<RawValue>)> = Vec::new();
                let mut indices: HashMap<String, usize> = HashMap::new();
                while let Some((key, value)) = map.next_entry::<String, Box<RawValue>>()? {
                    if let Some(index) = indices.get(&key) {
                        entries[*index].1 = value;
                    } else {
                        indices.insert(key.clone(), entries.len());
                        entries.push((key, value));
                    }
                }
                Ok(OrderedObject(entries))
            }
        }
        deserializer.deserialize_map(ObjectVisitor)
    }
}

fn first_temperature(feature: &RawValue) -> Option<f64> {
    let object: OrderedObject = serde_json::from_str(feature.get()).ok()?;
    object.0.iter().find_map(|(key, value)| {
        if !key.ends_with("_input") || !key.contains("temp") {
            return None;
        }
        let scalar: Value = serde_json::from_str(value.get()).ok()?;
        let value = match scalar {
            Value::Number(number) => number.as_f64()?,
            Value::String(text) => text.trim().parse::<f64>().ok()?,
            Value::Bool(value) => f64::from(u8::from(value)),
            _ => return None,
        };
        value.is_finite().then_some(value)
    })
}

/// Classify sensor JSON with the reference's feature preferences and first-chip aliases.
/// Missing or malformed input yields no samples, allowing placeholders/fallbacks.
#[must_use]
pub fn parse_lm_sensors_output(bytes: &[u8]) -> BTreeMap<String, Sample> {
    let Ok(chips) = serde_json::from_slice::<OrderedObject>(bytes) else {
        return BTreeMap::new();
    };
    let mut output = BTreeMap::new();
    let mut cpu_best = None;
    let mut gpu_best = None;
    for (chip, body) in chips.0 {
        let Ok(features) = serde_json::from_str::<OrderedObject>(body.get()) else {
            continue;
        };
        let features: Vec<_> = features
            .0
            .iter()
            .filter(|(name, _)| name != "Adapter")
            .filter_map(|(name, value)| first_temperature(value).map(|value| (name, value)))
            .collect();
        for (name, value) in &features {
            let key = format!("temp.{chip}.{name}");
            output.insert(
                key.clone(),
                Sample::new(&key, *value, "°C", value / 100.0, None),
            );
        }
        let chip = chip.to_lowercase();
        let is_cpu = CPU_CHIPS.iter().any(|name| chip.contains(name));
        let gpu_adapter = GPU_CHIPS.iter().any(|name| chip.contains(name));
        if !is_cpu && !gpu_adapter {
            continue;
        }
        let preferences = if is_cpu {
            CPU_TEMP_PREF
        } else {
            &["edge", "junction", "temp1"]
        };
        let chosen = preferences
            .iter()
            .find_map(|preference| {
                features
                    .iter()
                    .find(|(label, _)| label.to_lowercase().contains(preference))
                    .map(|(_, value)| *value)
            })
            .or_else(|| features.first().map(|(_, value)| *value));
        if is_cpu && cpu_best.is_none() {
            cpu_best = chosen;
        } else if gpu_adapter && gpu_best.is_none() {
            gpu_best = chosen;
        }
    }
    for (key, chosen) in [("cpu.temp", cpu_best), ("gpu.temp", gpu_best)] {
        if let Some(value) = chosen {
            output.insert(
                key.into(),
                Sample::new(key, value, "°C", value / 100.0, None),
            );
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_chip_and_feature_order_and_reference_temperature_preferences() {
        let samples = parse_lm_sensors_output(
            br#"{
            "k10temp-pci-ffff": {
                "Adapter": "PCI adapter", "Tdie": {"temp1_input": 40},
                "Tctl": {"temp2_input": "65.5"}, "Package id 0": {"temp3_input": 70}
            },
            "coretemp-isa-0000": {"Package id 0": {"temp1_input": 90}},
            "amdgpu-pci-ffff": {"junction": {"temp2_input": 80}, "edge": {"temp1_input": 50}},
            "amdgpu-pci-0000": {"edge": {"temp1_input": 60}},
            "other": {"Ambient": {"fan1_input": 1000, "temp9_input": 25, "temp1_input": 30}}
        }"#,
        );
        assert_eq!(samples["cpu.temp"].value, 70.0);
        assert_eq!(samples["gpu.temp"].value, 50.0);
        assert_eq!(samples["temp.other.Ambient"].value, 25.0);
        assert_eq!(samples["temp.k10temp-pci-ffff.Tctl"].value, 65.5);
    }

    #[test]
    fn malformed_and_nonfinite_readings_degrade_without_hiding_valid_channels() {
        let samples = parse_lm_sensors_output(br#"{
            "k10temp": {"bad": {"temp1_input": "NaN"}, "Tctl": {"temp2_input": null, "temp3_input": 45}},
            "invalid": [], "other": {"boolean": {"temp1_input": true}}
        }"#);
        assert_eq!(samples["cpu.temp"].value, 45.0);
        assert_eq!(samples["temp.other.boolean"].value, 1.0);
        assert_eq!(samples.len(), 3);
        assert!(parse_lm_sensors_output(b"not json").is_empty());
        assert!(parse_lm_sensors_output(b"[]").is_empty());
    }

    #[test]
    fn repeated_json_keys_replace_values_while_retaining_original_position() {
        let samples = parse_lm_sensors_output(br#"{
            "coretemp": {"z": {"temp9_input": 10, "temp1_input": 20, "temp9_input": 35}, "a": {"temp1_input": 50}}
        }"#);
        assert_eq!(samples["cpu.temp"].value, 35.0);
    }
}
