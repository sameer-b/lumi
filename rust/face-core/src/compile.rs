//! Turn a validated Face and local preferences into concrete render instructions.

use crate::{FaceDocument, FaceError};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledFace {
    pub id: String,
    pub label: String,
    pub strict: bool,
    pub interval_seconds: f64,
    pub widgets: Vec<Value>,
}

impl FaceDocument {
    /// Resolve Face groups, options, colors, sensor choices, and asset references for rendering.
    ///
    /// # Errors
    /// Returns an error if local options or resulting render instructions are invalid.
    pub fn compile(&self, supplied_options: Option<&Value>) -> Result<CompiledFace, FaceError> {
        let options = self.normalized_options(supplied_options)?;
        let accent = options["accent"].as_str().unwrap_or("#6FD8FF");
        let sources = options["sources"].as_object();
        let backing_enabled = options["backing_enabled"].as_bool().unwrap_or(false);
        let shape_enabled = options["backing_shape_enabled"].as_bool().unwrap_or(false);
        let font_selector = options["font_family"].as_str().unwrap_or("face");
        let font_style = options["font_style"].as_str().unwrap_or("file-default");
        let mut widgets = self.expanded_widgets()?;
        for widget in &mut widgets {
            compile_widget(
                widget,
                accent,
                sources,
                backing_enabled,
                shape_enabled,
                &options,
                font_selector,
                font_style,
                self.as_value(),
            )?;
        }
        let interval = options
            .get("update_interval")
            .and_then(Value::as_f64)
            .or_else(|| self.as_value()["layout"]["interval"].as_f64())
            .unwrap_or(2.0);
        Ok(CompiledFace {
            id: self.id().to_owned(),
            label: self.name().to_owned(),
            strict: self.schema_version() >= 2,
            interval_seconds: interval,
            widgets,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn compile_widget(
    widget: &mut Value,
    accent: &str,
    sources: Option<&Map<String, Value>>,
    backing_enabled: bool,
    shape_enabled: bool,
    options: &Value,
    font_selector: &str,
    font_style: &str,
    document: &Value,
) -> Result<(), FaceError> {
    for field in ["color", "fg", "bg"] {
        resolve_accent(widget, field, accent);
    }
    if let Some(plate) = widget.get_mut("plate").and_then(Value::as_object_mut) {
        for field in ["color", "border_color"] {
            resolve_accent_object(plate, field, accent);
        }
    }
    if widget["type"] == "text"
        && backing_enabled
        && !widget["backing_override"].as_bool().unwrap_or(false)
    {
        let mut plate = widget["plate"].as_object().cloned().unwrap_or_default();
        plate.insert("color".into(), options["backing_color"].clone());
        let opacity = options["backing_opacity"].as_u64().unwrap_or(100);
        plate.insert("alpha".into(), Value::from(percent_to_byte(opacity)));
        if shape_enabled {
            plate.insert("pad".into(), options["backing_padding"].clone());
            plate.insert("radius".into(), options["backing_radius"].clone());
            plate.insert(
                "border_color".into(),
                options["backing_border_color"].clone(),
            );
            plate.insert(
                "border_width".into(),
                options["backing_border_width"].clone(),
            );
        }
        widget["plate"] = Value::Object(plate);
    }
    if let Some(role) = widget
        .get("data")
        .and_then(Value::as_str)
        .map(str::to_owned)
    {
        if role == "clock.time" {
            widget["clock_format"] = options
                .get("time_format")
                .cloned()
                .unwrap_or_else(|| Value::String("24h".into()));
        }
        if let Some(source) = sources.and_then(|map| map.get(&role)) {
            widget["data"] = source.clone();
            widget["fallback"] = Value::String(role.clone());
        }
        if role == "cpu.freq" {
            let unit = options["frequency_unit"].as_str().unwrap_or("MHz");
            widget["unit"] = Value::String(unit.to_owned());
            let format = widget
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("{frequency}");
            widget["format"] = Value::String(expand_frequency_format(format, unit)?);
        }
    }
    compile_widget_font(widget, font_selector, font_style, document)?;
    Ok(())
}

fn compile_widget_font(
    widget: &mut Value,
    selected: &str,
    selected_style: &str,
    document: &Value,
) -> Result<(), FaceError> {
    if widget["type"] != "text" {
        return Ok(());
    }
    let (asset_name, style, builtin) =
        if let Some(name) = widget.get("font").and_then(Value::as_str) {
            let style = widget
                .get("font_style")
                .and_then(Value::as_str)
                .unwrap_or("file-default");
            (Some(name.to_owned()), style.to_owned(), None)
        } else if let Some(id) = selected.strip_prefix("builtin:") {
            (None, selected_style.to_owned(), Some(id.to_owned()))
        } else if let Some(name) = selected.strip_prefix("asset:") {
            (Some(name.to_owned()), selected_style.to_owned(), None)
        } else {
            return Ok(());
        };
    let descriptor = if let Some(name) = asset_name.as_deref() {
        let asset = document
            .get("assets")
            .and_then(Value::as_object)
            .and_then(|assets| assets.get(name))
            .ok_or_else(|| invalid("A bundled font is missing from the Face manifest."))?;
        serde_json::json!({
            "asset": name,
            "sha256": asset["sha256"],
            "bytes": asset["bytes"],
            "style": style,
        })
    } else if let Some(id) = builtin {
        let asset = crate::font_catalog::asset_description(&id, &format!("lumi-{id}"))
            .ok_or_else(|| invalid("Bundled font failed its checksum or is missing."))?;
        serde_json::json!({
            "builtin": id,
            "sha256": asset["sha256"],
            "bytes": asset["bytes"],
            "style": style,
        })
    } else {
        return Ok(());
    };
    widget
        .as_object_mut()
        .ok_or_else(|| invalid("Compiled widgets must be objects."))?
        .remove("font");
    widget
        .as_object_mut()
        .ok_or_else(|| invalid("Compiled widgets must be objects."))?
        .remove("font_style");
    widget["font_asset"] = descriptor;
    Ok(())
}

fn expand_frequency_format(format: &str, unit: &str) -> Result<String, FaceError> {
    let expansion = if unit == "GHz" {
        "{value:.1f}{unit}"
    } else {
        "{value:.0f}{unit}"
    };
    let chars: Vec<char> = format.chars().collect();
    let mut output = String::with_capacity(format.len() + 12);
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '{' && chars.get(index + 1) == Some(&'{') {
            output.push_str("{{");
            index += 2;
        } else if chars[index] == '}' && chars.get(index + 1) == Some(&'}') {
            output.push_str("}}");
            index += 2;
        } else if chars[index] == '{' {
            let Some(close) = chars[index + 1..].iter().position(|ch| *ch == '}') else {
                return Err(invalid("Invalid CPU frequency format."));
            };
            let end = index + 1 + close;
            let field: String = chars[index + 1..end].iter().collect();
            if field == "frequency" {
                output.push_str(expansion);
            } else {
                output.push('{');
                output.push_str(&field);
                output.push('}');
            }
            index = end + 1;
        } else {
            output.push(chars[index]);
            index += 1;
        }
    }
    Ok(output)
}

fn resolve_accent(widget: &mut Value, field: &str, accent: &str) {
    if widget.get(field).and_then(Value::as_str) == Some("$accent") {
        widget[field] = Value::String(accent.to_owned());
    }
}

fn resolve_accent_object(object: &mut Map<String, Value>, field: &str, accent: &str) {
    if object.get(field).and_then(Value::as_str) == Some("$accent") {
        object.insert(field.to_owned(), Value::String(accent.to_owned()));
    }
}

fn percent_to_byte(percent: u64) -> u64 {
    let scaled = percent * 255;
    let quotient = scaled / 100;
    let remainder = scaled % 100;
    if remainder > 50 || (remainder == 50 && quotient % 2 == 1) {
        quotient + 1
    } else {
        quotient
    }
}

fn invalid(message: impl Into<String>) -> FaceError {
    FaceError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_units_colors_time_and_refresh_options() {
        let face = FaceDocument::parse(include_str!(
            "../../../src/lumi/face_data/default-performance.json"
        ))
        .unwrap();
        let compiled = face.compile(Some(&serde_json::json!({
            "frequency_unit":"GHz", "accent":"#123456", "time_format":"12h", "update_interval":5,
            "backing_enabled":true, "backing_color":"#010203", "backing_opacity":80,
            "backing_shape_enabled":true, "backing_padding":9, "backing_radius":18,
            "backing_border_color":"#AABBCC", "backing_border_width":2
        }))).unwrap();
        assert_eq!(compiled.interval_seconds, 5.0);
        assert_eq!(compiled.widgets[0]["clock_format"], "12h");
        assert_eq!(compiled.widgets[1]["unit"], "GHz");
        assert_eq!(compiled.widgets[1]["format"], "{value:.1f}{unit}");
        assert_eq!(compiled.widgets[1]["color"], "#123456");
        assert_eq!(compiled.widgets[1]["plate"]["pad"], 24); // authored override remains unchanged
    }

    #[test]
    fn compiles_individual_plates_sources_and_builtin_font() {
        let face = FaceDocument::parse(include_str!(
            "../../../src/lumi/face_data/default-performance.json"
        ))
        .unwrap();
        let compiled = face
            .compile(Some(&serde_json::json!({
                "frequency_unit":"MHz", "sources":{"cpu.freq":"fastest-core"},
            })))
            .unwrap();
        assert_eq!(compiled.widgets[1]["data"], "fastest-core");
        assert_eq!(compiled.widgets[1]["fallback"], "cpu.freq");
        assert_eq!(compiled.widgets[1]["format"], "{value:.0f}{unit}");
        assert_eq!(compiled.widgets[0]["font_asset"]["builtin"], "oxanium");
        assert_eq!(compiled.widgets[0]["plate"]["radius"], 24);
        assert_eq!(compiled.widgets[1]["plate"]["pad"], 24);
    }

    #[test]
    fn formats_backing_percent_with_python_round_to_even() {
        assert_eq!(percent_to_byte(10), 26); // 25.5 -> 26, even
        assert_eq!(percent_to_byte(30), 76); // 76.5 -> 76, even
    }
}
