//! Resolve existing built-in, sensor, and user JSON overlay layouts.

use lumi_face_core::compile::CompiledFace;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub struct LayoutCatalog {
    pub specs: BTreeMap<String, Value>,
    pub warnings: Vec<String>,
}

/// Read built-ins and user overrides in filename order with bounded inputs.
#[must_use]
pub fn catalog(directory: &Path) -> LayoutCatalog {
    let mut warnings = Vec::new();
    let mut specs: BTreeMap<String, Value> =
        match serde_json::from_str(include_str!("../fixtures/legacy-layouts.json")) {
            Ok(specs) => specs,
            Err(error) => {
                warnings.push(format!("Bundled layouts are invalid: {error}"));
                BTreeMap::new()
            }
        };
    if let Ok(entries) = std::fs::read_dir(directory) {
        let mut paths: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|item| item.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect();
        paths.sort();
        for path in paths {
            match read(&path) {
                Ok(spec)
                    if spec.is_object() && spec["id"].as_str().is_some_and(|id| !id.is_empty()) =>
                {
                    specs.insert(spec["id"].as_str().unwrap_or_default().into(), spec);
                }
                Ok(_) => warnings.push(format!("Ignoring invalid layout {}", path.display())),
                Err(error) => warnings.push(format!("Ignoring layout {}: {error}", path.display())),
            }
        }
    }
    LayoutCatalog { specs, warnings }
}

fn read(path: &Path) -> io::Result<Value> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Layout must be a regular JSON file."));
    }
    let mut bytes = Vec::new();
    file.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Err(io::Error::other("Layout exceeds one MiB."));
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

/// Resolve a normalized overlay selection, with the reference clock fallback.
///
/// # Errors
/// Returns an error for malformed strict layouts or unsupported refresh rates.
pub fn resolve(config: &Value, directory: &Path) -> Result<CompiledFace, String> {
    let name = config["layout"]
        .as_str()
        .or_else(|| config["preset"].as_str())
        .unwrap_or("clock");
    let spec = if name == "sensors" {
        sensors(config)
    } else {
        let catalog = catalog(directory);
        catalog
            .specs
            .get(name)
            .or_else(|| catalog.specs.get("clock"))
            .cloned()
            .ok_or("No clock layout is available.")?
    };
    let strict = spec["strict"].as_bool().unwrap_or(false);
    let interval = spec["interval"].as_f64().unwrap_or(1.0);
    if !interval.is_finite() || interval <= 0.0 || interval > 86_400.0 {
        return Err("Layout refresh interval is invalid.".into());
    }
    let mut widgets = Vec::new();
    if let Some(items) = spec["widgets"].as_array() {
        if items.len() > 256 {
            return Err("Layout exceeds 256 widgets.".into());
        }
        for widget in items {
            let valid = widget.is_object()
                && matches!(
                    widget["type"].as_str(),
                    Some("text" | "bar" | "plate" | "image" | "analog" | "arc" | "spark")
                );
            if valid {
                widgets.push(widget.clone());
            } else if strict {
                return Err("Layout contains an invalid or unknown widget.".into());
            }
        }
    }
    Ok(CompiledFace {
        id: spec["id"].as_str().unwrap_or("layout").into(),
        label: spec["label"]
            .as_str()
            .or_else(|| spec["id"].as_str())
            .unwrap_or("layout")
            .into(),
        strict,
        interval_seconds: interval,
        widgets,
    })
}

fn sensors(config: &Value) -> Value {
    let widgets:Vec<_> = ["cpu.freq","cpu.temp","gpu.temp"].into_iter().filter_map(|key| {
        let settings = &config["stats"][key];
        if settings["enabled"]!=true {return None;}
        let label = if key=="gpu.temp" {"GPU"} else {"CPU"};
        let format = if settings["unit"]=="GHz" {format!("{label} {{value:.1f}}{{unit}}")}
            else {format!("{label} {{value:.0f}}{{unit}}")};
        let scaled = settings["background_opacity"].as_u64().unwrap_or(0).min(100)*255;
        let alpha = scaled/100+u64::from(scaled%100>50 || (scaled%100==50 && !(scaled/100).is_multiple_of(2)));
        Some(json!({"type":"text","data":settings["source"],"format":format,"unit":settings["unit"],
            "placeholder":format!("{label} --"),"pos":[settings["x"],settings["y"]],
            "plate":{"color":settings["background_color"],"alpha":alpha,"pad":6,"radius":5},
            "size":settings["size"],"color":settings["color"]}))
    }).collect();
    json!({"id":"sensors","interval":2.0,"widgets":widgets})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sensor_widgets_match_captured_normalized_configurations() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/sensor-layouts.json")).unwrap();
        for case in cases {
            let layout = resolve(
                &case["config"],
                Path::new("/does-not-exist/lumi-layout-tests"),
            )
            .unwrap();
            assert_eq!(json!(layout.widgets), case["widgets"]);
        }
    }

    #[test]
    fn user_specs_override_builtins_in_filename_order_and_skip_bad_widgets() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("a.json"),
            r#"{"id":"clock","label":"first","widgets":[]}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("z.json"),r#"{"id":"clock","label":"second","widgets":[{"type":"unknown"},{"type":"text","text":"ok"}]}"#).unwrap();
        std::fs::write(dir.path().join("broken.json"), b"broken").unwrap();
        let layout = resolve(&json!({"layout":"clock"}), dir.path()).unwrap();
        assert_eq!(layout.label, "second");
        assert_eq!(layout.widgets.len(), 1);
        assert_eq!(catalog(dir.path()).warnings.len(), 1);
        std::fs::write(
            dir.path().join("z.json"),
            r#"{"id":"clock","strict":true,"widgets":[{"type":"unknown"}]}"#,
        )
        .unwrap();
        assert!(resolve(&json!({"layout":"clock"}), dir.path()).is_err());
    }

    #[test]
    fn builtins_and_unknown_selection_preserve_specs_and_clock_fallback() {
        let directory = Path::new("/does-not-exist/lumi-layout-tests");
        for (id, count) in [("clock", 1), ("sysstats", 5), ("analog", 2)] {
            let layout = resolve(&json!({"layout":id}), directory).unwrap();
            assert_eq!(layout.id, id);
            assert_eq!(layout.widgets.len(), count);
            assert!(!layout.strict);
        }
        assert_eq!(
            resolve(&json!({"layout":"missing"}), directory).unwrap().id,
            "clock"
        );
    }
}
