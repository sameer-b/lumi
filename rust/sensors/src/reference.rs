//! Expected samples captured from the unchanged stable provider implementations.
use crate::{Sample, external::parse_nvidia_output, lm_sensors::parse_lm_sensors_output};
use serde_json::Value;
use std::collections::BTreeMap;
fn compare(actual: &BTreeMap<String, Sample>, case: &Value) {
    let expected = case["expected"].as_object().unwrap();
    assert_eq!(actual.len(), expected.len(), "{case}");
    for (key, sample) in actual {
        let row = &expected[key];
        assert_eq!(sample.key, *key, "{case}");
        assert_eq!(
            sample.value.to_bits(),
            row[3].as_u64().unwrap(),
            "{case}, {key}"
        );
        assert_eq!(sample.unit, row[1].as_str().unwrap(), "{case}, {key}");
        assert_eq!(
            sample.rate.to_bits(),
            row[4].as_u64().unwrap(),
            "{case}, {key}"
        );
        assert!(sample.text.is_none());
    }
}
#[test]
fn lm_sensors_matches_512_independent_channel_and_alias_captures() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/lm-sensors-reference.json")).unwrap();
    assert_eq!(cases.len(), 512);
    for case in cases {
        compare(
            &parse_lm_sensors_output(case["input"].as_str().unwrap().as_bytes()),
            &case,
        );
    }
}
#[test]
fn nvidia_matches_256_independent_alias_and_duplicate_captures() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/nvidia-reference.json")).unwrap();
    assert_eq!(cases.len(), 256);
    for case in cases {
        compare(&parse_nvidia_output(case["input"].as_str().unwrap()), &case);
    }
}
