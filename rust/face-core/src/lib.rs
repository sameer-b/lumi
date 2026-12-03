//! Initial Rust compatibility slice for Lumi's portable Face documents.
//!
//! The validated document remains a `serde_json::Value` so fields survive a
//! read/write round trip while the Rust schema implementation is expanded.

use serde_json::{Map, Value};
use std::fmt;

pub mod bundle;
pub mod compile;
pub mod editor;
pub mod font_catalog;
pub mod library;

pub const CURRENT_SCHEMA: u64 = 7;
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaceError {
    Invalid(String),
    UnsupportedSchema(u64),
}

impl fmt::Display for FaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => f.write_str(message),
            Self::UnsupportedSchema(version) => {
                write!(f, "Face schema {version} requires a newer Lumi.")
            }
        }
    }
}

impl std::error::Error for FaceError {}

/// A validated portable Face document. Raw JSON is retained to avoid dropping
/// forward-compatible fields when this compatibility layer is used to inspect
/// or re-export documents.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceDocument {
    raw: Value,
    schema_version: u64,
}

impl FaceDocument {
    /// Parse and validate a Face JSON manifest.
    ///
    /// # Errors
    /// Returns [`FaceError`] for invalid JSON, oversized manifests, malformed
    /// metadata, unsupported fields, or a schema newer than this implementation.
    pub fn parse(input: &str) -> Result<Self, FaceError> {
        if input.len() > MAX_MANIFEST_BYTES {
            return Err(invalid("Face manifest exceeds 256 KiB."));
        }
        let raw: Value = serde_json::from_str(input)
            .map_err(|error| invalid(format!("Invalid Face JSON: {error}")))?;
        Self::from_value(raw)
    }

    /// Validate an already parsed JSON value without discarding its fields.
    ///
    /// # Errors
    /// Returns [`FaceError`] when the value does not meet the supported Face
    /// document envelope or requires a newer schema implementation.
    pub fn from_value(raw: Value) -> Result<Self, FaceError> {
        let object = raw
            .as_object()
            .ok_or_else(|| invalid("A face must be a JSON object."))?;
        let version = object
            .get("schema_version")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid("Face schema_version must be 1 through 7."))?;
        if version > CURRENT_SCHEMA {
            return Err(FaceError::UnsupportedSchema(version));
        }
        if !(1..=CURRENT_SCHEMA).contains(&version) {
            return Err(invalid("Face schema_version must be 1 through 7."));
        }

        validate_top_level_fields(object, version)?;
        validate_identity(object)?;
        validate_panel(object)?;
        let assets = validate_assets(object, version)?;
        validate_defaults(object, version, &assets)?;
        validate_design(object, version)?;
        validate_layout(object)?;
        let expanded = expand_widgets(object, version)?;
        validate_widget_list(&expanded, version, &assets)?;
        validate_group_members(object, version, &assets)?;

        let document = Self {
            raw,
            schema_version: version,
        };
        document.normalized_options(None)?;
        Ok(document)
    }

    #[must_use]
    pub const fn schema_version(&self) -> u64 {
        self.schema_version
    }

    #[must_use]
    pub fn id(&self) -> &str {
        // Identity is validated at construction.
        self.raw["id"].as_str().unwrap_or_default()
    }

    #[must_use]
    pub fn name(&self) -> &str {
        self.raw["name"].as_str().unwrap_or_default()
    }

    #[must_use]
    pub fn as_value(&self) -> &Value {
        &self.raw
    }

    /// Return concrete widgets after resolving reusable groups, palette colors,
    /// design variables, and group offsets.
    ///
    /// # Errors
    /// Returns [`FaceError`] if the preserved document contains invalid design
    /// references or geometry.
    pub fn expanded_widgets(&self) -> Result<Vec<Value>, FaceError> {
        let object = self
            .raw
            .as_object()
            .ok_or_else(|| invalid("A face must be a JSON object."))?;
        expand_widgets(object, self.schema_version)
    }

    /// Merge authored defaults with local Face options using Lumi's current
    /// defaults and legacy-background migration rules.
    ///
    /// # Errors
    /// Returns [`FaceError`] for unknown option names, unsupported choices, or
    /// values outside the Face editor's bounds.
    pub fn normalized_options(&self, supplied: Option<&Value>) -> Result<Value, FaceError> {
        let mut result = merge_options(&self.raw, supplied)?;
        normalize_update_interval(&result)?;
        normalize_backing_shape(&mut result)?;
        normalize_readout_backing(&mut result)?;
        migrate_legacy_background(&mut result)?;
        normalize_font_options(&mut result, &self.raw)?;
        validate_normalized_options(&result)?;
        Ok(Value::Object(result))
    }

    /// Serialize the preserved manifest using stable pretty JSON formatting.
    ///
    /// # Errors
    /// Returns [`FaceError`] if JSON serialization fails.
    pub fn to_json(&self) -> Result<String, FaceError> {
        serde_json::to_string_pretty(&self.raw)
            .map_err(|error| invalid(format!("Could not serialize Face: {error}")))
    }
}

fn merge_options(
    document: &Value,
    supplied: Option<&Value>,
) -> Result<Map<String, Value>, FaceError> {
    let defaults = document
        .get("defaults")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("Invalid or unsupported face defaults fields."))?;
    let mut result = Map::from_iter([
        ("accent".into(), Value::String("#6FD8FF".into())),
        ("frequency_unit".into(), Value::String("MHz".into())),
        ("sources".into(), Value::Object(Map::new())),
    ]);
    result.extend(defaults.clone());
    if let Some(supplied) = supplied {
        let supplied = supplied
            .as_object()
            .ok_or_else(|| invalid("Invalid or unsupported face options fields."))?;
        validate_fields(
            supplied,
            &[
                "accent",
                "frequency_unit",
                "sources",
                "backing_enabled",
                "backing_color",
                "backing_opacity",
                "background_color",
                "background_opacity",
                "font_family",
                "font_style",
                "time_format",
                "backing_shape_enabled",
                "backing_padding",
                "backing_radius",
                "backing_border_color",
                "backing_border_width",
                "update_interval",
            ],
            "face options",
        )?;
        result.extend(supplied.clone());
    }
    Ok(result)
}

fn normalize_update_interval(options: &Map<String, Value>) -> Result<(), FaceError> {
    if let Some(value) = options.get("update_interval") {
        validate_integer(value, "Refresh delay", 2, 60)?;
    }
    Ok(())
}

fn normalize_backing_shape(options: &mut Map<String, Value>) -> Result<(), FaceError> {
    let fields = [
        "backing_shape_enabled",
        "backing_padding",
        "backing_radius",
        "backing_border_color",
        "backing_border_width",
    ];
    if !fields.iter().any(|key| options.contains_key(*key)) {
        return Ok(());
    }
    options
        .entry("backing_shape_enabled")
        .or_insert(Value::Bool(true));
    options.entry("backing_padding").or_insert(Value::from(6));
    options.entry("backing_radius").or_insert(Value::from(12));
    options
        .entry("backing_border_color")
        .or_insert(Value::String("#FFFFFF".into()));
    options
        .entry("backing_border_width")
        .or_insert(Value::from(0));
    if !options["backing_shape_enabled"].is_boolean() {
        return Err(invalid("Custom backing geometry must be a boolean."));
    }
    validate_integer(&options["backing_padding"], "backing_padding", 0, 64)?;
    validate_integer(&options["backing_radius"], "backing_radius", 0, 120)?;
    validate_integer(
        &options["backing_border_width"],
        "backing_border_width",
        0,
        12,
    )?;
    validate_color(&options["backing_border_color"], false)
}

fn normalize_readout_backing(options: &mut Map<String, Value>) -> Result<(), FaceError> {
    let fields = ["backing_enabled", "backing_color", "backing_opacity"];
    if !fields.iter().any(|key| options.contains_key(*key)) {
        return Ok(());
    }
    options
        .entry("backing_enabled")
        .or_insert(Value::Bool(false));
    options
        .entry("backing_color")
        .or_insert(Value::String("#0C0E16".into()));
    options.entry("backing_opacity").or_insert(Value::from(100));
    if !options["backing_enabled"].is_boolean() {
        return Err(invalid("Custom readout backing must be a boolean."));
    }
    validate_color(&options["backing_color"], false)?;
    validate_integer(&options["backing_opacity"], "Background opacity", 0, 100)
}

fn migrate_legacy_background(options: &mut Map<String, Value>) -> Result<(), FaceError> {
    if !options.contains_key("background_color") && !options.contains_key("background_opacity") {
        return Ok(());
    }
    let color = options
        .remove("background_color")
        .unwrap_or(Value::String("#000000".into()));
    let opacity = options
        .remove("background_opacity")
        .unwrap_or(Value::from(0));
    validate_color(&color, false)?;
    validate_integer(&opacity, "Background opacity", 0, 100)?;
    if opacity.as_u64().unwrap_or_default() > 0
        && !options
            .get("backing_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        options.insert("backing_enabled".into(), Value::Bool(true));
        options.insert("backing_color".into(), color);
        options.insert("backing_opacity".into(), opacity);
    }
    Ok(())
}

fn normalize_font_options(
    options: &mut Map<String, Value>,
    document: &Value,
) -> Result<(), FaceError> {
    if !options.contains_key("font_family") && !options.contains_key("font_style") {
        return Ok(());
    }
    let selector = options
        .entry("font_family")
        .or_insert(Value::String("face".into()))
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if selector.chars().count() > 80 {
        return Err(invalid("Choose a font from the font picker."));
    }
    let default_style = if let Some(asset) = selector.strip_prefix("asset:") {
        if document["assets"][asset]["kind"].as_str() != Some("font") {
            return Err(invalid("The selected font is not bundled with this Face."));
        }
        "file-default".to_owned()
    } else if let Some(builtin) = selector.strip_prefix("builtin:") {
        bundled_font_style(builtin).ok_or_else(|| invalid("Choose a font from the font picker."))?
    } else if selector == "face" {
        "file-default".into()
    } else {
        return Err(invalid("Choose a font from the font picker."));
    };
    let style = options
        .entry("font_style")
        .or_insert(Value::String(default_style))
        .as_str()
        .unwrap_or_default();
    if style != "file-default" && style != "Regular" {
        return Err(invalid("Unsupported font style."));
    }
    Ok(())
}

fn validate_normalized_options(options: &Map<String, Value>) -> Result<(), FaceError> {
    validate_color(&options["accent"], false)?;
    if options["frequency_unit"]
        .as_str()
        .is_none_or(|unit| unit != "MHz" && unit != "GHz")
    {
        return Err(invalid("Frequency unit must be MHz or GHz."));
    }
    if options.get("time_format").is_some_and(|value| {
        value
            .as_str()
            .is_none_or(|format| format != "12h" && format != "24h")
    }) {
        return Err(invalid("Time format must be 12h (AM/PM) or 24h."));
    }
    let sources = options["sources"]
        .as_object()
        .ok_or_else(|| invalid("Sensor sources must map known sensor roles to channel IDs."))?;
    for (role, source) in sources {
        if !is_sensor_role(role) || role.starts_with("clock.") {
            return Err(invalid(
                "Sensor sources must map known sensor roles to channel IDs.",
            ));
        }
        validate_text_value(source, "Sensor channel", 256, false)?;
    }
    Ok(())
}

fn validate_top_level_fields(object: &Map<String, Value>, version: u64) -> Result<(), FaceError> {
    let mut allowed = vec![
        "schema_version",
        "id",
        "name",
        "description",
        "author",
        "license",
        "version",
        "panel",
        "defaults",
        "layout",
    ];
    if version >= 2 {
        allowed.push("assets");
    }
    if version >= 3 {
        allowed.extend(["palette", "variables", "groups"]);
    }
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid("Invalid or unsupported face fields."));
    }
    Ok(())
}

fn validate_identity(object: &Map<String, Value>) -> Result<(), FaceError> {
    let id = required_text(object, "id", 48, false)?;
    let mut chars = id.chars();
    let first = chars.next().unwrap_or_default();
    if !first.is_ascii_lowercase() && !first.is_ascii_digit()
        || !chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
    {
        return Err(invalid(
            "Face id must be a short lowercase slug (letters, numbers, hyphens).",
        ));
    }
    for (field, limit) in [
        ("name", 64),
        ("author", 80),
        ("license", 80),
        ("version", 32),
    ] {
        required_text(object, field, limit, false)?;
    }
    if object.contains_key("description") {
        required_text(object, "description", 300, true)?;
    }
    Ok(())
}

fn validate_panel(object: &Map<String, Value>) -> Result<(), FaceError> {
    let panel = object
        .get("panel")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("Faces currently support the 480×480 round panel only."))?;
    if panel.len() != 3
        || panel.get("width").and_then(Value::as_u64) != Some(480)
        || panel.get("height").and_then(Value::as_u64) != Some(480)
        || panel.get("shape").and_then(Value::as_str) != Some("round")
    {
        return Err(invalid(
            "Faces currently support the 480×480 round panel only.",
        ));
    }
    Ok(())
}

fn validate_layout(object: &Map<String, Value>) -> Result<(), FaceError> {
    let layout = object
        .get("layout")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("A face needs a layout object."))?;
    if layout
        .keys()
        .any(|key| key != "interval" && key != "widgets")
    {
        return Err(invalid("Invalid or unsupported layout fields."));
    }
    if let Some(interval) = layout.get("interval") {
        let value = interval
            .as_f64()
            .ok_or_else(|| invalid("Refresh interval must be a number between 2 and 60."))?;
        if !(2.0..=60.0).contains(&value) {
            return Err(invalid(
                "Refresh interval must be a number between 2 and 60.",
            ));
        }
    }
    let widgets = layout
        .get("widgets")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("A face needs 1–32 widgets."))?;
    if !(1..=32).contains(&widgets.len()) {
        return Err(invalid("A face needs 1–32 widgets."));
    }
    if widgets.iter().any(|widget| !widget.is_object()) {
        return Err(invalid("Widgets must be objects."));
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn validate_defaults(
    document: &Map<String, Value>,
    version: u64,
    assets: &Map<String, Value>,
) -> Result<(), FaceError> {
    let defaults = document
        .get("defaults")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("Invalid or unsupported face defaults fields."))?;
    let mut allowed = vec!["accent", "frequency_unit", "sources"];
    if version >= 4 {
        allowed.extend([
            "backing_enabled",
            "backing_color",
            "backing_opacity",
            "background_color",
            "background_opacity",
        ]);
    }
    if version >= 5 {
        allowed.extend(["font_family", "font_style"]);
    }
    if version >= 6 {
        allowed.push("time_format");
    }
    if version >= 7 {
        allowed.extend([
            "backing_shape_enabled",
            "backing_padding",
            "backing_radius",
            "backing_border_color",
            "backing_border_width",
            "update_interval",
        ]);
    }
    validate_fields(defaults, &allowed, "face defaults")?;
    if let Some(accent) = defaults.get("accent") {
        validate_color(accent, false)?;
    }
    if let Some(unit) = defaults.get("frequency_unit") {
        if unit
            .as_str()
            .is_none_or(|value| value != "MHz" && value != "GHz")
        {
            return Err(invalid("Frequency unit must be MHz or GHz."));
        }
    }
    if let Some(sources) = defaults.get("sources") {
        let sources = sources
            .as_object()
            .ok_or_else(|| invalid("Sensor sources must map known sensor roles to channel IDs."))?;
        for (role, source) in sources {
            if !is_sensor_role(role) || role.starts_with("clock.") {
                return Err(invalid(
                    "Sensor sources must map known sensor roles to channel IDs.",
                ));
            }
            validate_text_value(source, "Sensor channel", 256, false)?;
        }
    }
    if let Some(value) = defaults.get("time_format") {
        if value
            .as_str()
            .is_none_or(|value| value != "12h" && value != "24h")
        {
            return Err(invalid("Time format must be 12h (AM/PM) or 24h."));
        }
    }
    for (name, max) in [
        ("backing_opacity", 100),
        ("backing_padding", 64),
        ("backing_radius", 120),
        ("backing_border_width", 12),
        ("update_interval", 60),
    ] {
        if let Some(value) = defaults.get(name) {
            let min = if name == "update_interval" { 2 } else { 0 };
            validate_integer(value, name, min, max)?;
        }
    }
    for name in ["backing_enabled", "backing_shape_enabled"] {
        if let Some(value) = defaults.get(name) {
            if !value.is_boolean() {
                return Err(invalid(format!("{name} must be a boolean.")));
            }
        }
    }
    for name in ["backing_color", "background_color", "backing_border_color"] {
        if let Some(value) = defaults.get(name) {
            validate_color(value, false)?;
        }
    }
    if let Some(value) = defaults.get("background_opacity") {
        validate_integer(value, "Background opacity", 0, 100)?;
    }
    if let Some(value) = defaults.get("font_family") {
        let selector = value
            .as_str()
            .ok_or_else(|| invalid("Choose a font from the font picker."))?;
        if selector.chars().count() > 80
            || !(selector == "face"
                || selector.starts_with("builtin:")
                || selector.starts_with("asset:"))
        {
            return Err(invalid("Choose a font from the font picker."));
        }
        if let Some(asset) = selector.strip_prefix("asset:") {
            if assets.get(asset).and_then(|v| v["kind"].as_str()) != Some("font") {
                return Err(invalid("The selected font is not bundled with this Face."));
            }
        }
        if let Some(builtin) = selector.strip_prefix("builtin:") {
            let catalog: Value =
                serde_json::from_str(include_str!("../../../src/lumi/font_data/catalog.json"))
                    .expect("bundled font catalog is valid JSON");
            if !catalog["fonts"].as_array().is_some_and(|fonts| {
                fonts
                    .iter()
                    .any(|font| font["id"].as_str() == Some(builtin))
            }) {
                return Err(invalid("Choose a font from the font picker."));
            }
        }
    }
    if let Some(value) = defaults.get("font_style") {
        if value
            .as_str()
            .is_none_or(|style| style != "file-default" && style != "Regular")
        {
            return Err(invalid("Unsupported font style."));
        }
    }
    Ok(())
}

fn validate_assets(
    document: &Map<String, Value>,
    version: u64,
) -> Result<Map<String, Value>, FaceError> {
    let Some(value) = document.get("assets") else {
        return Ok(Map::new());
    };
    if version < 2 {
        return Err(invalid("Invalid or unsupported face fields."));
    }
    let assets = value
        .as_object()
        .ok_or_else(|| invalid("A Face can bundle at most 16 assets."))?;
    if assets.len() > 16 {
        return Err(invalid("A Face can bundle at most 16 assets."));
    }
    let mut total = 0_u64;
    for (name, asset) in assets {
        if !valid_slug(name, 48) {
            return Err(invalid("Asset IDs must be lowercase slugs."));
        }
        let asset = asset
            .as_object()
            .ok_or_else(|| invalid("Asset IDs must be lowercase slugs."))?;
        validate_fields(
            asset,
            &[
                "path", "kind", "sha256", "bytes", "author", "license", "notice",
            ],
            "asset manifest",
        )?;
        let kind = asset
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Assets support static images and TTF/OTF fonts."))?;
        let extension = match kind {
            "image" => ["png", "jpg", "jpeg", "webp"],
            "font" => ["ttf", "otf", "", ""],
            _ => return Err(invalid("Assets support static images and TTF/OTF fonts.")),
        };
        let path = asset
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Asset paths must be canonical assets/ID.extension paths."))?;
        let extension_matches = extension
            .iter()
            .filter(|extension| !extension.is_empty())
            .any(|extension| path == format!("assets/{name}.{extension}"));
        if !extension_matches {
            return Err(invalid(
                "Asset paths must be canonical assets/ID.extension paths.",
            ));
        }
        let digest = asset
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Assets require a SHA-256 digest."))?;
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(invalid("Assets require a SHA-256 digest."));
        }
        let bytes = asset
            .get("bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid("Asset exceeds its image/font byte limit."))?;
        let maximum = if kind == "font" {
            2 * 1024 * 1024
        } else {
            16 * 1024 * 1024
        };
        if bytes == 0 || bytes > maximum {
            return Err(invalid("Asset exceeds its image/font byte limit."));
        }
        total += bytes;
        for field in ["author", "license"] {
            validate_text_value(
                asset.get(field).unwrap_or(&Value::Null),
                "Each asset needs printable author/license metadata.",
                80,
                false,
            )?;
        }
        if let Some(notice) = asset.get("notice") {
            validate_notice(notice)?;
        }
    }
    if total > 32 * 1024 * 1024 {
        return Err(invalid("Combined assets exceed 32 MiB."));
    }
    Ok(assets.clone())
}

fn validate_design(document: &Map<String, Value>, version: u64) -> Result<(), FaceError> {
    for (key, limit) in [("palette", 16), ("variables", 16), ("groups", 8)] {
        let Some(value) = document.get(key) else {
            continue;
        };
        if version < 3 {
            return Err(invalid("Invalid or unsupported face fields."));
        }
        let map = value.as_object().ok_or_else(|| {
            invalid(format!(
                "{key} must contain at most {limit} short named entries."
            ))
        })?;
        if map.len() > limit || map.keys().any(|name| !valid_name(name)) {
            return Err(invalid(format!(
                "{key} must contain at most {limit} short named entries."
            )));
        }
        match key {
            "palette" => {
                for color in map.values() {
                    validate_color(color, false)?;
                }
            }
            "variables" => {
                for value in map.values() {
                    if let Some(text) = value.as_str() {
                        if text.is_empty()
                            || text.chars().count() > 80
                            || text.chars().any(char::is_control)
                        {
                            return Err(invalid(
                                "Text variables must contain 1–80 printable characters.",
                            ));
                        }
                    } else if value
                        .as_f64()
                        .is_none_or(|number| !number.is_finite() || number.abs() > 1_000_000.0)
                    {
                        return Err(invalid(
                            "Variables must be bounded strings or finite numbers.",
                        ));
                    }
                }
            }
            "groups" => {
                for members in map.values() {
                    let members = members.as_array().ok_or_else(|| {
                        invalid("Groups need 1–32 widgets and cannot contain other groups.")
                    })?;
                    if !(1..=32).contains(&members.len())
                        || members.iter().any(|member| member["type"] == "group")
                    {
                        return Err(invalid(
                            "Groups need 1–32 widgets and cannot contain other groups.",
                        ));
                    }
                }
            }
            _ => unreachable!(),
        }
    }
    Ok(())
}

fn validate_widget_list(
    widgets: &[Value],
    version: u64,
    assets: &Map<String, Value>,
) -> Result<(), FaceError> {
    for widget in widgets {
        let widget = widget.as_object().expect("validated widget object");
        let kind = widget
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "text" => validate_text_widget(widget, version, assets)?,
            "image" if version >= 2 => validate_image_widget(widget, assets)?,
            "bar" => validate_bar_widget(widget)?,
            "plate" => validate_plate_widget(widget)?,
            _ => {
                return Err(invalid(
                    "Unsupported Face widget; images/fonts require schema 2 bundled assets, and scripts/external paths are not supported.",
                ));
            }
        }
    }
    Ok(())
}

fn expand_widgets(document: &Map<String, Value>, version: u64) -> Result<Vec<Value>, FaceError> {
    let widgets = document["layout"]["widgets"]
        .as_array()
        .expect("validated layout");
    if version < 3 {
        return Ok(widgets.clone());
    }
    let palette = document.get("palette").and_then(Value::as_object);
    let variables = document.get("variables").and_then(Value::as_object);
    let groups = document.get("groups").and_then(Value::as_object);
    let mut expanded = Vec::new();
    for source in widgets {
        if source["type"] == "group" {
            let instance = source
                .as_object()
                .ok_or_else(|| invalid("Widgets must be objects."))?;
            validate_fields(instance, &["type", "group", "offset"], "group instance")?;
            let name = instance
                .get("group")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("Unknown reusable group."))?;
            let members = groups
                .and_then(|map| map.get(name))
                .and_then(Value::as_array)
                .ok_or_else(|| invalid("Unknown reusable group."))?;
            let offset = if let Some(offset) = instance.get("offset") {
                resolve_design_value(offset, palette, variables)?
            } else {
                Value::Array(vec![Value::from(0), Value::from(0)])
            };
            let offsets = offset
                .as_array()
                .filter(|values| values.len() == 2)
                .ok_or_else(|| invalid("Group offsets must be two integer panel coordinates."))?;
            let dx = offsets[0]
                .as_i64()
                .filter(|value| (-480..=480).contains(value))
                .ok_or_else(|| invalid("Group offsets must be two integer panel coordinates."))?;
            let dy = offsets[1]
                .as_i64()
                .filter(|value| (-480..=480).contains(value))
                .ok_or_else(|| invalid("Group offsets must be two integer panel coordinates."))?;
            for member in members {
                if expanded.len() >= 32 {
                    return Err(invalid("Expanded layout exceeds 32 widgets."));
                }
                let mut resolved = resolve_design_value(member, palette, variables)?;
                offset_widget(&mut resolved, dx, dy);
                expanded.push(resolved);
            }
        } else {
            if expanded.len() >= 32 {
                return Err(invalid("Expanded layout exceeds 32 widgets."));
            }
            expanded.push(resolve_design_value(source, palette, variables)?);
        }
    }
    Ok(expanded)
}

fn validate_group_members(
    document: &Map<String, Value>,
    version: u64,
    assets: &Map<String, Value>,
) -> Result<(), FaceError> {
    if version < 3 {
        return Ok(());
    }
    let Some(groups) = document.get("groups").and_then(Value::as_object) else {
        return Ok(());
    };
    let palette = document.get("palette").and_then(Value::as_object);
    let variables = document.get("variables").and_then(Value::as_object);
    let group_version = if version == 3 { 2 } else { version };
    for members in groups.values().filter_map(Value::as_array) {
        let mut resolved = Vec::with_capacity(members.len());
        for member in members {
            resolved.push(resolve_design_value(member, palette, variables)?);
        }
        validate_widget_list(&resolved, group_version, assets)?;
    }
    Ok(())
}

fn resolve_design_value(
    value: &Value,
    palette: Option<&Map<String, Value>>,
    variables: Option<&Map<String, Value>>,
) -> Result<Value, FaceError> {
    match value {
        Value::String(text) if text.starts_with("$palette.") => {
            let name = &text[9..];
            palette
                .and_then(|map| map.get(name))
                .cloned()
                .ok_or_else(|| invalid(format!("Unknown palette color: {name}")))
        }
        Value::String(text) if text.starts_with("$variable.") => {
            let name = &text[10..];
            variables
                .and_then(|map| map.get(name))
                .cloned()
                .ok_or_else(|| invalid(format!("Unknown variable: {name}")))
        }
        Value::String(text) => {
            let mut output = String::new();
            let mut rest = text.as_str();
            while let Some(start) = rest.find("${") {
                output.push_str(&rest[..start]);
                let token = &rest[start + 2..];
                let Some(end) = token.find('}') else {
                    output.push_str(&rest[start..]);
                    rest = "";
                    break;
                };
                let name = &token[..end];
                let value = variables
                    .and_then(|map| map.get(name))
                    .ok_or_else(|| invalid(format!("Unknown variable: {name}")))?;
                output.push_str(&design_scalar(value)?);
                rest = &token[end + 1..];
            }
            output.push_str(rest);
            Ok(Value::String(output))
        }
        Value::Array(values) => values
            .iter()
            .map(|value| resolve_design_value(value, palette, variables))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Value::Object(values) => values
            .iter()
            .map(|(key, value)| {
                Ok((
                    key.clone(),
                    resolve_design_value(value, palette, variables)?,
                ))
            })
            .collect::<Result<Map<_, _>, FaceError>>()
            .map(Value::Object),
        _ => Ok(value.clone()),
    }
}

fn design_scalar(value: &Value) -> Result<String, FaceError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        _ => Err(invalid(
            "Variables must be bounded strings or finite numbers.",
        )),
    }
}

fn offset_widget(widget: &mut Value, dx: i64, dy: i64) {
    let field = if widget["type"] == "text" || widget["type"] == "image" {
        "pos"
    } else {
        "rect"
    };
    if let Some(coords) = widget.get_mut(field).and_then(Value::as_array_mut) {
        if coords.len() >= 2 {
            if let (Some(x), Some(y)) = (coords[0].as_i64(), coords[1].as_i64()) {
                coords[0] = Value::from(x + dx);
                coords[1] = Value::from(y + dy);
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
fn validate_text_widget(
    widget: &Map<String, Value>,
    version: u64,
    assets: &Map<String, Value>,
) -> Result<(), FaceError> {
    let mut allowed = vec![
        "type",
        "text",
        "data",
        "format",
        "placeholder",
        "pos",
        "anchor",
        "size",
        "color",
        "plate",
    ];
    if version >= 2 {
        allowed.push("font");
    }
    if version >= 5 {
        allowed.push("font_style");
    }
    if version >= 7 {
        allowed.push("backing_override");
    }
    validate_fields(widget, &allowed, "text widget")?;
    if let Some(value) = widget.get("backing_override") {
        if !value.is_boolean() {
            return Err(invalid("Text background override must be a boolean."));
        }
    }
    if let Some(font) = widget.get("font") {
        let font = font
            .as_str()
            .ok_or_else(|| invalid("Text fonts must reference bundled font assets."))?;
        if assets.get(font).and_then(|asset| asset["kind"].as_str()) != Some("font") {
            return Err(invalid("Text fonts must reference bundled font assets."));
        }
    }
    if let Some(style) = widget.get("font_style") {
        if !widget.contains_key("font")
            || style
                .as_str()
                .is_none_or(|style| style != "file-default" && style != "Regular")
        {
            return Err(invalid("Font styles require a bundled font reference."));
        }
    }
    if widget.contains_key("text") == widget.contains_key("data") {
        return Err(invalid("Text needs either static text or a sensor role."));
    }
    if let Some(text) = widget.get("text") {
        validate_text_value(text, "Static text", 80, false)?;
    }
    if let Some(data) = widget.get("data") {
        if data.as_str().is_none_or(|role| !is_sensor_role(role)) {
            return Err(invalid("Unknown sensor role."));
        }
    }
    if let Some(format) = widget.get("format") {
        let role = widget
            .get("data")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !widget.contains_key("data") || role.starts_with("clock.") {
            return Err(invalid(
                "Formats apply to numeric readings; clocks and static text are already formatted.",
            ));
        }
        validate_text_value(format, "Text format", 120, false)?;
        validate_format(format.as_str().unwrap_or_default(), role)?;
    }
    if let Some(placeholder) = widget.get("placeholder") {
        validate_text_value(placeholder, "Placeholder", 40, false)?;
    }
    validate_coordinates(widget.get("pos"), 2, "Text position")?;
    if let Some(size) = widget.get("size") {
        validate_integer(size, "Font size", 8, 96)?;
    }
    if let Some(anchor) = widget.get("anchor") {
        if anchor.as_str().is_none_or(|value| {
            !["center", "n", "s", "e", "w", "nw", "ne", "sw", "se"].contains(&value)
        }) {
            return Err(invalid("Unknown text anchor."));
        }
    }
    if let Some(color) = widget.get("color") {
        validate_color(color, true)?;
    }
    if let Some(plate) = widget.get("plate") {
        if plate.is_boolean() {
            return Ok(());
        }
        let plate = plate
            .as_object()
            .ok_or_else(|| invalid("Text backing must be a boolean or an object."))?;
        let mut plate_allowed = vec!["color", "alpha", "pad", "radius"];
        if version >= 7 {
            plate_allowed.extend(["border_color", "border_width"]);
        }
        validate_fields(plate, &plate_allowed, "text backing")?;
        if let Some(color) = plate.get("color") {
            validate_color(color, true)?;
        }
        for (key, default, max) in [
            ("alpha", 255, 255),
            ("pad", 6, if version >= 7 { 64 } else { 20 }),
            ("radius", 5, if version >= 7 { 120 } else { 30 }),
        ] {
            if let Some(value) = plate.get(key) {
                validate_integer(value, key, 0, max)?;
            }
            let _ = default;
        }
        if version >= 7 {
            if let Some(color) = plate.get("border_color") {
                validate_color(color, true)?;
            }
            if let Some(value) = plate.get("border_width") {
                validate_integer(value, "Border thickness", 0, 12)?;
            }
        }
    }
    Ok(())
}

fn validate_format(format: &str, role: &str) -> Result<(), FaceError> {
    let mut chars = format.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '{' => {
                let mut field = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    if next == '{' {
                        return Err(invalid("Invalid text format: nested opening brace."));
                    }
                    field.push(next);
                }
                if !closed {
                    return Err(invalid("Invalid text format: unmatched opening brace."));
                }
                let (name, precision) = field.split_once(':').unwrap_or((&field, ""));
                if !["value", "unit", "rate", "frequency"].contains(&name) {
                    return Err(invalid(
                        "Formats only support value, unit, rate, and frequency fields.",
                    ));
                }
                if name == "frequency" && (role != "cpu.freq" || !precision.is_empty()) {
                    return Err(invalid("{frequency} is only supported for CPU frequency."));
                }
                if !["", ".0f", ".1f", ".2f", ".3f"].contains(&precision)
                    || (name == "unit" && !precision.is_empty())
                {
                    return Err(invalid("Unsupported text format precision."));
                }
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            '}' => return Err(invalid("Invalid text format: unmatched closing brace.")),
            _ => {}
        }
    }
    Ok(())
}

fn validate_image_widget(
    widget: &Map<String, Value>,
    assets: &Map<String, Value>,
) -> Result<(), FaceError> {
    validate_fields(
        widget,
        &["type", "asset", "pos", "size", "anchor"],
        "image widget",
    )?;
    let name = widget
        .get("asset")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("Images must reference bundled image assets."))?;
    if assets.get(name).and_then(|asset| asset["kind"].as_str()) != Some("image") {
        return Err(invalid("Images must reference bundled image assets."));
    }
    validate_coordinates(widget.get("pos"), 2, "Image position")?;
    let size = validate_coordinates(widget.get("size"), 2, "Image size")?;
    if size[0] < 1
        || size[1] < 1
        || widget
            .get("anchor")
            .and_then(Value::as_str)
            .is_some_and(|anchor| anchor != "center" && anchor != "nw")
    {
        return Err(invalid("Invalid image size or anchor."));
    }
    Ok(())
}

fn validate_bar_widget(widget: &Map<String, Value>) -> Result<(), FaceError> {
    validate_fields(
        widget,
        &["type", "rect", "radius", "data", "fg", "bg"],
        "bar widget",
    )?;
    let rect = validate_coordinates(widget.get("rect"), 4, "Rectangle")?;
    let _ = rect;
    if let Some(value) = widget.get("radius") {
        validate_integer(value, "Radius", 0, 30)?;
    }
    if widget
        .get("data")
        .and_then(Value::as_str)
        .is_none_or(|role| role != "cpu.load" && role != "mem.load")
    {
        return Err(invalid("Bars support CPU or memory usage roles."));
    }
    if let Some(value) = widget.get("fg") {
        validate_color(value, true)?;
    }
    if let Some(value) = widget.get("bg") {
        validate_color(value, true)?;
    }
    Ok(())
}

fn validate_plate_widget(widget: &Map<String, Value>) -> Result<(), FaceError> {
    validate_fields(
        widget,
        &["type", "rect", "radius", "color", "alpha"],
        "plate widget",
    )?;
    validate_coordinates(widget.get("rect"), 4, "Rectangle")?;
    if let Some(value) = widget.get("radius") {
        validate_integer(value, "Radius", 0, 30)?;
    }
    if let Some(value) = widget.get("color") {
        validate_color(value, true)?;
    }
    if let Some(value) = widget.get("alpha") {
        validate_integer(value, "Opacity", 0, 255)?;
    }
    Ok(())
}

fn validate_fields(
    object: &Map<String, Value>,
    allowed: &[&str],
    label: &str,
) -> Result<(), FaceError> {
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid(format!("Invalid or unsupported {label} fields.")));
    }
    Ok(())
}

fn validate_text_value(
    value: &Value,
    label: &str,
    maximum: usize,
    empty: bool,
) -> Result<(), FaceError> {
    let text = value.as_str().ok_or_else(|| {
        invalid(format!(
            "{label} must be printable text, at most {maximum} characters."
        ))
    })?;
    if text.chars().count() > maximum
        || (!empty && text.is_empty())
        || text.chars().any(|ch| (ch as u32) < 32)
    {
        return Err(invalid(format!(
            "{label} must be printable text, at most {maximum} characters."
        )));
    }
    Ok(())
}

fn validate_notice(value: &Value) -> Result<(), FaceError> {
    let text = value.as_str().ok_or_else(|| {
        invalid("Asset notices must be bounded printable text, at most 8192 characters.")
    })?;
    if text.chars().count() > 8192
        || text
            .chars()
            .any(|character| (character as u32) < 32 && !matches!(character, '\n' | '\r' | '\t'))
    {
        return Err(invalid(
            "Asset notices must be bounded printable text, at most 8192 characters.",
        ));
    }
    Ok(())
}

fn validate_integer(
    value: &Value,
    label: &str,
    minimum: u64,
    maximum: u64,
) -> Result<(), FaceError> {
    if value
        .as_u64()
        .is_none_or(|number| number < minimum || number > maximum)
    {
        return Err(invalid(format!(
            "{label} must be an integer between {minimum} and {maximum}."
        )));
    }
    Ok(())
}

fn validate_color(value: &Value, accent: bool) -> Result<(), FaceError> {
    let Some(color) = value.as_str() else {
        return Err(invalid("Colors must be #RRGGBB or $accent."));
    };
    if accent && color == "$accent" {
        return Ok(());
    }
    if color.len() != 7
        || !color.starts_with('#')
        || !color[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(invalid("Colors must be #RRGGBB or $accent."));
    }
    Ok(())
}

fn validate_coordinates(
    value: Option<&Value>,
    length: usize,
    label: &str,
) -> Result<Vec<u64>, FaceError> {
    let values = value
        .and_then(Value::as_array)
        .ok_or_else(|| invalid(format!("{label} needs {length} coordinates.")))?;
    if values.len() != length {
        return Err(invalid(format!("{label} needs {length} coordinates.")));
    }
    let mut result = Vec::with_capacity(length);
    for value in values {
        let coordinate = value
            .as_u64()
            .filter(|value| *value <= 480)
            .ok_or_else(|| {
                invalid(format!(
                    "{label} coordinates must be integers in the 480-pixel panel."
                ))
            })?;
        result.push(coordinate);
    }
    if length == 4
        && (result[2] < 1
            || result[3] < 1
            || result[0] + result[2] > 480
            || result[1] + result[3] > 480)
    {
        return Err(invalid(format!("{label} must fit within the panel.")));
    }
    Ok(result)
}

fn is_sensor_role(role: &str) -> bool {
    [
        "clock.time",
        "clock.date",
        "cpu.freq",
        "cpu.temp",
        "gpu.temp",
        "cpu.load",
        "mem.load",
        "mem.used",
    ]
    .contains(&role)
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && name.len() <= 32
        && chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

fn valid_slug(name: &str, max: usize) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && name.len() <= max
        && chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

fn bundled_font_style(id: &str) -> Option<String> {
    let catalog: Value =
        serde_json::from_str(include_str!("../../../src/lumi/font_data/catalog.json")).ok()?;
    catalog["fonts"]
        .as_array()?
        .iter()
        .find(|font| font["id"].as_str() == Some(id))?
        .get("render_style")?
        .as_str()
        .map(str::to_owned)
}

fn required_text<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    limit: usize,
    empty: bool,
) -> Result<&'a str, FaceError> {
    let value = object.get(key).and_then(Value::as_str).ok_or_else(|| {
        invalid(format!(
            "{key} must be printable text, at most {limit} characters."
        ))
    })?;
    if value.chars().count() > limit
        || (!empty && value.is_empty())
        || value.chars().any(|ch| ch < '\u{20}')
    {
        return Err(invalid(format!(
            "{key} must be printable text, at most {limit} characters."
        )));
    }
    Ok(value)
}

fn invalid(message: impl Into<String>) -> FaceError {
    FaceError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILTINS: &[&str] = &[
        include_str!("../../../src/lumi/face_data/color-confetti.json"),
        include_str!("../../../src/lumi/face_data/color-lagoon.json"),
        include_str!("../../../src/lumi/face_data/color-sunrise.json"),
        include_str!("../../../src/lumi/face_data/compact-stats.json"),
        include_str!("../../../src/lumi/face_data/default-performance.json"),
        include_str!("../../../src/lumi/face_data/glass-glacier.json"),
        include_str!("../../../src/lumi/face_data/glass-midnight.json"),
        include_str!("../../../src/lumi/face_data/glass-orchid.json"),
        include_str!("../../../src/lumi/face_data/maximal-command.json"),
        include_str!("../../../src/lumi/face_data/maximal-festival.json"),
        include_str!("../../../src/lumi/face_data/minimal-clock.json"),
        include_str!("../../../src/lumi/face_data/minimal-focus.json"),
        include_str!("../../../src/lumi/face_data/minimal-paper.json"),
        include_str!("../../../src/lumi/face_data/rgb-arcade.json"),
        include_str!("../../../src/lumi/face_data/rgb-pulse.json"),
        include_str!("../../../src/lumi/face_data/rgb-spectrum.json"),
        include_str!("../../../src/lumi/face_data/telemetry.json"),
    ];

    #[test]
    fn every_current_builtin_is_readable() {
        let faces: Vec<_> = BUILTINS
            .iter()
            .map(|source| FaceDocument::parse(source).unwrap())
            .collect();
        assert_eq!(faces.len(), 17);
        assert!(faces.iter().any(|face| face.id() == "default-performance"));
        assert!(faces.iter().all(|face| !face.name().is_empty()));
    }

    #[test]
    fn unknown_top_level_fields_are_rejected() {
        let mut value: Value = serde_json::from_str(BUILTINS[0]).unwrap();
        value["executable"] = Value::String("no".into());
        assert!(FaceDocument::from_value(value).is_err());
    }

    #[test]
    fn future_schema_is_distinguished_from_malformed_input() {
        let mut value: Value = serde_json::from_str(BUILTINS[0]).unwrap();
        value["schema_version"] = Value::from(CURRENT_SCHEMA + 1);
        assert_eq!(
            FaceDocument::from_value(value),
            Err(FaceError::UnsupportedSchema(CURRENT_SCHEMA + 1))
        );
    }

    #[test]
    fn preserves_document_when_round_tripping() {
        let source = BUILTINS[4];
        let face = FaceDocument::parse(source).unwrap();
        let parsed_again = FaceDocument::parse(&face.to_json().unwrap()).unwrap();
        assert_eq!(face.as_value(), parsed_again.as_value());
    }

    #[test]
    fn enforces_manifest_byte_limit() {
        let source = format!("{}{}", " ".repeat(MAX_MANIFEST_BYTES), "{}");
        assert!(FaceDocument::parse(&source).is_err());
    }

    #[test]
    fn text_limits_match_unicode_character_count() {
        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["name"] = Value::String("界".repeat(64));
        assert!(FaceDocument::from_value(value).is_ok());
    }

    #[test]
    fn rejects_formats_the_python_face_engine_rejects() {
        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["layout"]["widgets"][1]["format"] = Value::String("CPU {value:.4f}".into());
        assert!(FaceDocument::from_value(value).is_err());

        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["layout"]["widgets"][1]["format"] = Value::String("CPU {frequency:.1f}".into());
        assert!(FaceDocument::from_value(value).is_err());
    }

    #[test]
    fn only_accepts_fonts_from_the_bundled_catalog() {
        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["defaults"]["font_family"] = Value::String("builtin:not-a-font".into());
        assert!(FaceDocument::from_value(value).is_err());
    }

    #[test]
    fn rejects_unknown_sensor_roles_and_widget_fields() {
        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["layout"]["widgets"][1]["data"] = Value::String("shell.command".into());
        assert!(FaceDocument::from_value(value).is_err());

        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["layout"]["widgets"][1]["device_path"] = Value::String("/tmp/anything".into());
        assert!(FaceDocument::from_value(value).is_err());
    }

    #[test]
    fn expands_reusable_groups_and_design_tokens() {
        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["palette"] = serde_json::json!({"accent": "#12AB34"});
        value["variables"] = serde_json::json!({"label": "CPU"});
        value["groups"] = serde_json::json!({
            "stats": [{
                "type": "text", "data": "cpu.load", "format": "${label} {value:.0f}%",
                "pos": [100, 120], "size": 24, "color": "$palette.accent"
            }]
        });
        value["layout"]["widgets"] = serde_json::json!([
            {"type": "group", "group": "stats", "offset": [10, 20]}
        ]);
        let face = FaceDocument::from_value(value).unwrap();
        let expanded = face.expanded_widgets().unwrap();
        assert_eq!(expanded.len(), 1);
        assert_eq!(expanded[0]["pos"], serde_json::json!([110, 140]));
        assert_eq!(expanded[0]["color"], "#12AB34");
        assert_eq!(expanded[0]["format"], "CPU {value:.0f}%");
    }

    #[test]
    fn rejects_invalid_group_references_offsets_and_asset_paths() {
        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["layout"]["widgets"] = serde_json::json!([
            {"type": "group", "group": "missing"}
        ]);
        assert!(FaceDocument::from_value(value).is_err());

        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["groups"] = serde_json::json!({
            "stats": [{"type":"text", "data":"cpu.load", "pos":[450, 120], "size":24}]
        });
        value["layout"]["widgets"] = serde_json::json!([
            {"type": "group", "group": "stats", "offset": [40, 0]}
        ]);
        assert!(FaceDocument::from_value(value).is_err());

        let mut value: Value = serde_json::from_str(BUILTINS[4]).unwrap();
        value["assets"] = serde_json::json!({"logo": {
            "kind":"image", "path":"assets/../logo.png", "sha256":"a".repeat(64),
            "bytes":1, "author":"A", "license":"CC0"
        }});
        assert!(FaceDocument::from_value(value).is_err());
    }

    #[test]
    fn normalizes_defaults_and_migrates_legacy_text_backgrounds() {
        let performance = FaceDocument::parse(BUILTINS[4]).unwrap();
        let options = performance.normalized_options(None).unwrap();
        assert_eq!(options["accent"], "#8DFF5C");
        assert_eq!(options["frequency_unit"], "GHz");
        assert_eq!(options["font_family"], "builtin:oxanium");
        assert_eq!(options["font_style"], "Regular");

        let mut value: Value = serde_json::from_str(BUILTINS[16]).unwrap();
        value["schema_version"] = Value::from(4);
        value["defaults"]["background_color"] = Value::String("#123456".into());
        value["defaults"]["background_opacity"] = Value::from(55);
        let legacy = FaceDocument::from_value(value).unwrap();
        let migrated = legacy.normalized_options(None).unwrap();
        assert_eq!(migrated["backing_enabled"], true);
        assert_eq!(migrated["backing_color"], "#123456");
        assert_eq!(migrated["backing_opacity"], 55);
        assert!(migrated.get("background_color").is_none());

        let local = legacy
            .normalized_options(Some(&serde_json::json!({"frequency_unit":"MHz"})))
            .unwrap();
        assert_eq!(local["frequency_unit"], "MHz");
    }
}
