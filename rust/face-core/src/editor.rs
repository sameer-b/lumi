//! Transactional Face editing model and bounded undo/redo history.
#![allow(clippy::missing_panics_doc)] // Internal expectations follow the validated-document invariant.

use crate::{FaceDocument, FaceError, MAX_MANIFEST_BYTES};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

const HISTORY_ENTRIES: usize = 50;
const HISTORY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub position: [f64; 2],
    pub offset: [f64; 2],
}

#[derive(Debug, Clone)]
pub struct FaceEditor {
    source_id: Option<String>,
    source_document: Value,
    document: FaceDocument,
    past: Vec<FaceDocument>,
    future: Vec<FaceDocument>,
}

impl FaceEditor {
    /// Create an editor model from a validated Face and optional local options.
    ///
    /// # Errors
    /// Returns a Face validation error if the merged document is invalid.
    pub fn new(
        definition: &FaceDocument,
        options: Option<&Value>,
        source_id: Option<&str>,
    ) -> Result<Self, FaceError> {
        let source_document = definition.as_value().clone();
        let mut document = source_document.clone();
        document["defaults"] = definition.normalized_options(options)?;
        let version = document["schema_version"].as_u64().unwrap_or(1).max(3);
        document["schema_version"] = Value::from(version);
        bump_schema_for_options(&mut document);
        attach_selected_builtin_font(&mut document)?;
        let document = FaceDocument::from_value(document)?;
        Ok(Self {
            source_id: source_id.map(str::to_owned),
            source_document,
            document,
            past: Vec::new(),
            future: Vec::new(),
        })
    }

    #[must_use]
    pub fn document(&self) -> &Value {
        self.document.as_value()
    }

    #[must_use]
    pub fn widgets(&self) -> &[Value] {
        self.document.as_value()["layout"]["widgets"]
            .as_array()
            .map_or(&[], Vec::as_slice)
    }

    /// Resolve one draggable anchor per authored layer, including group offsets.
    ///
    /// # Errors
    /// Returns invalid design-reference or geometry errors.
    pub fn anchors(&self) -> Result<Vec<Anchor>, FaceError> {
        let mut source = self
            .document
            .as_value()
            .as_object()
            .expect("validated document")
            .clone();
        self.widgets()
            .iter()
            .map(|widget| {
                source.get_mut("layout").expect("validated layout")["widgets"] =
                    serde_json::json!([widget]);
                let expanded = crate::expand_widgets(&source, self.document.schema_version())?;
                let concrete = expanded
                    .first()
                    .ok_or_else(|| invalid("Layer has no concrete anchor."))?;
                let coordinates = concrete
                    .get("pos")
                    .or_else(|| concrete.get("rect"))
                    .and_then(Value::as_array)
                    .ok_or_else(|| invalid("Layer has no position."))?;
                let position = [
                    coordinates[0]
                        .as_f64()
                        .ok_or_else(|| invalid("Invalid anchor X."))?,
                    coordinates[1]
                        .as_f64()
                        .ok_or_else(|| invalid("Invalid anchor Y."))?,
                ];
                let mut offset = [0.0; 2];
                if widget["type"] == "group" {
                    for axis in 0..2 {
                        let value = &widget["offset"][axis];
                        let coordinate = value
                            .as_f64()
                            .or_else(|| {
                                value
                                    .as_str()
                                    .and_then(|token| token.strip_prefix("$variable."))
                                    .and_then(|name| {
                                        self.document.as_value()["variables"][name].as_f64()
                                    })
                            })
                            .unwrap_or(0.0);
                        offset[axis] = position[axis] - coordinate;
                    }
                }
                Ok(Anchor { position, offset })
            })
            .collect()
    }

    /// Move a displayed anchor while preserving a reusable group's internal origin.
    ///
    /// # Errors
    /// Returns invalid selection, snapping, or geometry errors without committing.
    pub fn move_anchor(
        &mut self,
        index: usize,
        x: f64,
        y: f64,
        grid: i64,
    ) -> Result<(), FaceError> {
        let anchor = self
            .anchors()?
            .get(index)
            .copied()
            .ok_or_else(|| invalid("Choose a valid layer to move."))?;
        self.move_layer(index, x - anchor.offset[0], y - anchor.offset[1], grid)
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    #[must_use]
    pub fn can_overwrite(&self) -> bool {
        self.source_id
            .as_deref()
            .is_some_and(|id| id.strip_prefix("user:") == self.source_document["id"].as_str())
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.past.pop() {
            self.future.push(self.document.clone());
            self.document = previous;
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.past.push(self.document.clone());
            self.document = next;
        }
    }

    /// Apply a property patch to one widget and commit it as a history entry.
    ///
    /// # Errors
    /// Returns an error for an invalid layer, patch, schema transition, or Face.
    pub fn update_widget(
        &mut self,
        index: usize,
        changes: &Value,
        remove: &[&str],
    ) -> Result<(), FaceError> {
        let mut candidate = self.document.as_value().clone();
        let changes = changes
            .as_object()
            .ok_or_else(|| invalid("Widget changes must be an object."))?;
        if changes.contains_key("backing_override") {
            candidate["schema_version"] =
                Value::from(candidate["schema_version"].as_u64().unwrap_or(1).max(7));
        }
        let widget = candidate["layout"]["widgets"]
            .as_array_mut()
            .and_then(|widgets| widgets.get_mut(index))
            .and_then(Value::as_object_mut)
            .ok_or_else(|| invalid("Choose a valid layer to edit."))?;
        for key in remove {
            widget.remove(*key);
        }
        widget.extend(changes.clone());
        self.commit(candidate)
    }

    /// Snap a layer's first two coordinates to the requested grid.
    ///
    /// # Errors
    /// Returns an error for invalid coordinates, grid spacing, or Face geometry.
    pub fn move_layer(&mut self, index: usize, x: f64, y: f64, grid: i64) -> Result<(), FaceError> {
        if !(1..=40).contains(&grid) || !x.is_finite() || !y.is_finite() {
            return Err(invalid("Snap spacing must be 1–40 pixels."));
        }
        let widget = self
            .widgets()
            .get(index)
            .ok_or_else(|| invalid("Choose a valid layer to move."))?;
        let field = position_field(widget);
        let mut coords = widget
            .get(field)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_else(|| vec![Value::from(0), Value::from(0)]);
        if coords.len() < 2 {
            return Err(invalid("Resolve this layer position before moving it."));
        }
        let grid_integer = grid;
        let grid_float = f64::from(
            u32::try_from(grid).map_err(|_| invalid("Snap spacing must be 1–40 pixels."))?,
        );
        coords[0] = Value::from(
            round_ties_even(x / grid_float)?
                .checked_mul(grid_integer)
                .ok_or_else(|| invalid("Layer position is outside the supported numeric range."))?,
        );
        coords[1] = Value::from(
            round_ties_even(y / grid_float)?
                .checked_mul(grid_integer)
                .ok_or_else(|| invalid("Layer position is outside the supported numeric range."))?,
        );
        self.update_widget(
            index,
            &Value::Object(Map::from_iter([(field.into(), Value::Array(coords))])),
            &[],
        )
    }

    /// Move selected layers by whole panel pixels, resolving numeric variables.
    ///
    /// # Errors
    /// Returns an error for invalid indices, unresolved positions, or invalid geometry.
    pub fn nudge(&mut self, indices: &[usize], dx: i64, dy: i64) -> Result<(), FaceError> {
        let indices: BTreeSet<_> = indices.iter().copied().collect();
        if indices.is_empty() {
            return Ok(());
        }
        if indices.iter().any(|index| *index >= self.widgets().len()) {
            return Err(invalid("Choose valid layers to move."));
        }
        let mut candidate = self.document.as_value().clone();
        let variables = candidate
            .get("variables")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let widgets = candidate["layout"]["widgets"]
            .as_array_mut()
            .expect("validated layout");
        for index in indices {
            let widget = &mut widgets[index];
            let field = position_field(widget).to_owned();
            let coords = widget
                .get_mut(&field)
                .and_then(Value::as_array_mut)
                .ok_or_else(|| invalid("Resolve this layer position before moving it."))?;
            if coords.len() < 2 {
                return Err(invalid("Resolve this layer position before moving it."));
            }
            for (axis, delta) in [(0, dx), (1, dy)] {
                let value = if let Some(value) = coords[axis].as_i64() {
                    value
                } else {
                    let token = coords[axis]
                        .as_str()
                        .and_then(|value| value.strip_prefix("$variable."));
                    token
                        .and_then(|name| variables.get(name))
                        .and_then(Value::as_i64)
                        .ok_or_else(|| invalid("Resolve this layer position before moving it."))?
                };
                coords[axis] = Value::from(value.checked_add(delta).ok_or_else(|| {
                    invalid("Layer position is outside the supported numeric range.")
                })?);
            }
        }
        self.commit(candidate)
    }

    /// Add a default text, bar, or backing widget.
    ///
    /// # Errors
    /// Returns an error for an unsupported widget type or Face validation failure.
    pub fn add_widget(&mut self, kind: &str) -> Result<(), FaceError> {
        let widget = match kind {
            "text" => {
                serde_json::json!({"type":"text", "text":"Label", "pos":[240,240], "size":30, "color":"$accent", "plate":true})
            }
            "bar" => {
                serde_json::json!({"type":"bar", "data":"cpu.load", "rect":[120,300,240,18], "fg":"$accent", "bg":"#202030"})
            }
            "plate" => {
                serde_json::json!({"type":"plate", "rect":[120,200,240,80], "color":"#101020", "alpha":255})
            }
            _ => return Err(invalid("Choose a text, bar, or backing widget.")),
        };
        let mut candidate = self.document.as_value().clone();
        candidate["layout"]["widgets"]
            .as_array_mut()
            .expect("validated layout")
            .push(widget);
        self.commit(candidate)
    }

    /// Delete the selected widgets.
    ///
    /// # Errors
    /// Returns an error if the resulting Face has no valid widget layout.
    pub fn delete_widgets(&mut self, indices: &[usize]) -> Result<(), FaceError> {
        let delete: BTreeSet<_> = indices.iter().copied().collect();
        let mut candidate = self.document.as_value().clone();
        let widgets = candidate["layout"]["widgets"]
            .as_array_mut()
            .expect("validated layout");
        *widgets = widgets
            .iter()
            .enumerate()
            .filter(|(index, _)| !delete.contains(index))
            .map(|(_, value)| value.clone())
            .collect();
        self.commit(candidate)
    }

    /// Move one layer by a relative drawing-order offset.
    ///
    /// # Errors
    /// Returns an error for an invalid layer index or invalid resulting Face.
    pub fn reorder(&mut self, index: usize, delta: isize) -> Result<usize, FaceError> {
        if index >= self.widgets().len() {
            return Err(invalid("Choose a valid layer to reorder."));
        }
        let Some(target) = index.checked_add_signed(delta) else {
            return Ok(index);
        };
        if target >= self.widgets().len() {
            return Ok(index);
        }
        let mut candidate = self.document.as_value().clone();
        let widgets = candidate["layout"]["widgets"]
            .as_array_mut()
            .expect("validated layout");
        widgets.swap(index, target);
        self.commit(candidate)?;
        Ok(target)
    }

    /// Replace adjacent layers with a reusable named group.
    ///
    /// # Errors
    /// Returns an error for nonadjacent/invalid layers, duplicate names, or invalid Face data.
    pub fn group(&mut self, indices: &[usize], name: &str) -> Result<usize, FaceError> {
        let indices: Vec<_> = indices
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if indices.is_empty() || indices.windows(2).any(|pair| pair[1] != pair[0] + 1) {
            return Err(invalid(
                "Select adjacent widgets to preserve their drawing order.",
            ));
        }
        if indices.iter().any(|index| *index >= self.widgets().len()) {
            return Err(invalid("Choose valid layers to group."));
        }
        if indices
            .iter()
            .any(|index| self.widgets()[*index]["type"] == "group")
        {
            return Err(invalid(
                "Expand an existing group before grouping its widgets.",
            ));
        }
        let mut candidate = self.document.as_value().clone();
        let groups = candidate
            .as_object_mut()
            .expect("validated document")
            .entry("groups")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| invalid("groups must be an object."))?;
        if groups.contains_key(name) {
            return Err(invalid("A reusable group already has that name."));
        }
        groups.insert(
            name.into(),
            Value::Array(
                indices
                    .iter()
                    .map(|index| self.widgets()[*index].clone())
                    .collect(),
            ),
        );
        let widgets = candidate["layout"]["widgets"]
            .as_array_mut()
            .expect("validated layout");
        let first = indices[0];
        for _ in &indices {
            widgets.remove(first);
        }
        widgets.insert(
            first,
            serde_json::json!({"type":"group", "group":name, "offset":[0,0]}),
        );
        candidate["schema_version"] =
            Value::from(candidate["schema_version"].as_u64().unwrap_or(1).max(3));
        self.commit(candidate)?;
        Ok(first)
    }

    /// Append an instance of an existing reusable group.
    ///
    /// # Errors
    /// Rejects missing groups or a resulting Face outside its geometry/budget limits.
    pub fn insert_group(&mut self, name: &str) -> Result<(), FaceError> {
        if self.document.as_value()["groups"].get(name).is_none() {
            return Err(invalid("Choose an existing reusable group."));
        }
        let mut candidate = self.document.as_value().clone();
        candidate["layout"]["widgets"]
            .as_array_mut()
            .expect("validated layout")
            .push(serde_json::json!({"type":"group","group":name,"offset":[0,0]}));
        self.commit(candidate)
    }

    /// Expand one group instance into its concrete widgets.
    ///
    /// # Errors
    /// Returns an error for a non-group selection or invalid references/geometry.
    pub fn ungroup(&mut self, index: usize) -> Result<(), FaceError> {
        let widget = self
            .widgets()
            .get(index)
            .ok_or_else(|| invalid("Choose a group instance to expand."))?;
        if widget["type"] != "group" {
            return Err(invalid("Choose a group instance to expand."));
        }
        let mut sample = self.document.as_value().clone();
        sample["layout"]["widgets"] = Value::Array(vec![widget.clone()]);
        let expanded = FaceDocument::from_value(sample)?.expanded_widgets()?;
        let mut candidate = self.document.as_value().clone();
        let widgets = candidate["layout"]["widgets"]
            .as_array_mut()
            .expect("validated layout");
        widgets.splice(index..=index, expanded);
        self.commit(candidate)
    }

    /// Replace the palette or variable map.
    ///
    /// # Errors
    /// Returns an error for an unsupported map name or invalid Face references.
    pub fn set_named(&mut self, field: &str, values: &Value) -> Result<(), FaceError> {
        if !["palette", "variables"].contains(&field) {
            return Err(invalid("Unknown authoring map."));
        }
        let mut candidate = self.document.as_value().clone();
        candidate[field] = values.clone();
        candidate["schema_version"] =
            Value::from(candidate["schema_version"].as_u64().unwrap_or(1).max(3));
        self.commit(candidate)
    }

    /// Apply validated local Face options as authored defaults.
    ///
    /// # Errors
    /// Returns an error for unknown options or values outside the supported bounds.
    pub fn set_options(&mut self, supplied: &Value) -> Result<(), FaceError> {
        let options = self.document.normalized_options(Some(supplied))?;
        self.commit_options(options)
    }

    /// Replace a complete options draft, including removal of optional overrides.
    ///
    /// # Errors
    /// Returns the same validation and asset errors as [`Self::set_options`].
    pub fn replace_options(&mut self, supplied: &Value) -> Result<(), FaceError> {
        let mut base = self.document.as_value().clone();
        base["defaults"] = serde_json::json!({});
        let options = FaceDocument::from_value(base)?.normalized_options(Some(supplied))?;
        self.commit_options(options)
    }

    fn commit_options(&mut self, options: Value) -> Result<(), FaceError> {
        let mut candidate = self.document.as_value().clone();
        candidate["defaults"] = options;
        bump_schema_for_options(&mut candidate);
        attach_selected_builtin_font(&mut candidate)?;
        self.commit(candidate)
    }

    /// Set the preferred clock display to 12-hour or 24-hour format.
    ///
    /// # Errors
    /// Returns an error unless the choice is `12h` or `24h`.
    pub fn set_time_format(&mut self, format: &str) -> Result<(), FaceError> {
        self.set_options(&serde_json::json!({"time_format":format}))
    }

    /// Set or clear the Face-specific refresh interval.
    ///
    /// # Errors
    /// Returns an error when the interval is outside the supported 2–60 second range.
    pub fn set_interval(&mut self, seconds: Option<u64>) -> Result<(), FaceError> {
        let mut candidate = self.document.as_value().clone();
        if let Some(seconds) = seconds {
            let options = self
                .document
                .normalized_options(Some(&serde_json::json!({"update_interval":seconds})))?;
            candidate["defaults"] = options;
            bump_schema_for_options(&mut candidate);
        } else {
            candidate["defaults"]
                .as_object_mut()
                .ok_or_else(|| invalid("Invalid or unsupported face defaults fields."))?
                .remove("update_interval");
        }
        self.commit(candidate)
    }

    /// Set a text layer's own plate and its global-style override flag.
    ///
    /// # Errors
    /// Returns an error for a non-text selection or invalid plate properties.
    pub fn set_layer_background(
        &mut self,
        index: usize,
        plate: &Value,
        override_enabled: bool,
    ) -> Result<(), FaceError> {
        if self
            .widgets()
            .get(index)
            .is_none_or(|widget| widget["type"] != "text")
        {
            return Err(invalid("Choose a text layer to customize its background."));
        }
        let mut candidate = self.document.as_value().clone();
        candidate["schema_version"] =
            Value::from(candidate["schema_version"].as_u64().unwrap_or(1).max(7));
        candidate["layout"]["widgets"][index]["plate"] = plate.clone();
        candidate["layout"]["widgets"][index]["backing_override"] = Value::Bool(override_enabled);
        self.commit(candidate)
    }

    /// Select an embedded or Face font for one text layer, retaining its license.
    ///
    /// # Errors
    /// Rejects non-text layers, unsupported selectors/styles, or asset budgets.
    pub fn set_layer_font(
        &mut self,
        index: usize,
        selector: &str,
        style: Option<&str>,
    ) -> Result<(), FaceError> {
        if self
            .widgets()
            .get(index)
            .is_none_or(|widget| widget["type"] != "text")
        {
            return Err(invalid("Choose a text layer to set its font."));
        }
        let mut candidate = self.document.as_value().clone();
        if selector == "face" {
            let widget = candidate["layout"]["widgets"][index]
                .as_object_mut()
                .expect("validated widget");
            widget.remove("font");
            widget.remove("font_style");
        } else {
            let (name, default_style) = if let Some(id) = selector.strip_prefix("builtin:") {
                (
                    attach_builtin_font(&mut candidate, id)?,
                    crate::font_catalog::style(id).unwrap_or_else(|| "file-default".into()),
                )
            } else if let Some(name) = selector
                .strip_prefix("asset:")
                .filter(|name| candidate["assets"][*name]["kind"] == "font")
            {
                (
                    name.to_owned(),
                    crate::font_catalog::asset_style(&candidate["assets"][name])
                        .unwrap_or_else(|| "file-default".into()),
                )
            } else {
                return Err(invalid("Choose a bundled or Face font."));
            };
            candidate["layout"]["widgets"][index]["font"] = Value::String(name);
            let chosen = style.unwrap_or(&default_style);
            if chosen == "file-default" {
                candidate["layout"]["widgets"][index]
                    .as_object_mut()
                    .expect("validated widget")
                    .remove("font_style");
            } else {
                candidate["layout"]["widgets"][index]["font_style"] = Value::String(chosen.into());
                candidate["schema_version"] =
                    Value::from(candidate["schema_version"].as_u64().unwrap_or(1).max(5));
            }
        }
        self.commit(candidate)
    }

    fn commit(&mut self, candidate: Value) -> Result<(), FaceError> {
        let validated = FaceDocument::from_value(candidate)?;
        let bytes = serde_json::to_vec(validated.as_value())
            .map_err(|error| invalid(error.to_string()))?
            .len();
        if bytes > MAX_MANIFEST_BYTES {
            return Err(invalid("Edited Face exceeds its manifest budget."));
        }
        if validated.as_value() == self.document.as_value() {
            return Ok(());
        }
        self.past.push(self.document.clone());
        self.document = validated;
        self.future.clear();
        while self.past.len() > HISTORY_ENTRIES || history_bytes(&self.past) > HISTORY_BYTES {
            self.past.remove(0);
        }
        Ok(())
    }
}

fn position_field(widget: &Value) -> &'static str {
    if widget["type"] == "group" {
        "offset"
    } else if widget["type"] == "text" || widget["type"] == "image" {
        "pos"
    } else {
        "rect"
    }
}

impl FaceDocument {
    /// Bake selected options into portable defaults, upgrading only schemas
    /// required by those options rather than the full editor's schema floor.
    ///
    /// # Errors
    /// Returns invalid options, fonts, or resulting manifest errors.
    pub fn with_options(&self, options: Option<&Value>) -> Result<Self, FaceError> {
        let mut document = self.as_value().clone();
        document["defaults"] = self.normalized_options(options)?;
        bump_schema_for_options(&mut document);
        attach_selected_builtin_font(&mut document)?;
        Self::from_value(document)
    }
}

fn bump_schema_for_options(document: &mut Value) {
    let defaults = document.get("defaults").and_then(Value::as_object);
    let Some(defaults) = defaults else { return };
    let mut version = document["schema_version"].as_u64().unwrap_or(1);
    if [
        "backing_shape_enabled",
        "backing_padding",
        "backing_radius",
        "backing_border_color",
        "backing_border_width",
        "update_interval",
    ]
    .iter()
    .any(|key| defaults.contains_key(*key))
    {
        version = version.max(7);
    }
    if defaults.contains_key("time_format") {
        version = version.max(6);
    }
    if ["font_family", "font_style"]
        .iter()
        .any(|key| defaults.contains_key(*key))
    {
        version = version.max(5);
    }
    if ["backing_enabled", "backing_color", "backing_opacity"]
        .iter()
        .any(|key| defaults.contains_key(*key))
    {
        version = version.max(4);
    }
    document["schema_version"] = Value::from(version);
}

fn attach_selected_builtin_font(document: &mut Value) -> Result<(), FaceError> {
    let Some(selector) = document["defaults"]["font_family"].as_str() else {
        return Ok(());
    };
    let Some(font_id) = selector.strip_prefix("builtin:") else {
        return Ok(());
    };
    let font_id = font_id.to_owned();
    let name = attach_builtin_font(document, &font_id)?;
    document["defaults"]["font_family"] = Value::String(format!("asset:{name}"));
    Ok(())
}

fn attach_builtin_font(document: &mut Value, font_id: &str) -> Result<String, FaceError> {
    let base_name = format!("lumi-{font_id}");
    let mut assets = document
        .get("assets")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let candidate = crate::font_catalog::asset_description(font_id, &base_name)
        .ok_or_else(|| invalid("Bundled font failed its checksum or is missing."))?;
    let sha = candidate["sha256"].as_str().unwrap_or_default();
    let name = assets
        .iter()
        .find_map(|(name, asset)| {
            (asset["kind"] == "font"
                && asset["sha256"].as_str() == Some(sha)
                && ["author", "license", "notice"]
                    .iter()
                    .all(|key| asset.get(*key) == candidate.get(*key)))
            .then(|| name.clone())
        })
        .unwrap_or_else(|| {
            let mut name = base_name.clone();
            let mut suffix = 2;
            while assets.contains_key(&name) {
                name = format!("{base_name}-{suffix}");
                suffix += 1;
            }
            name
        });
    if !assets.contains_key(&name) {
        if assets.len() >= 16 {
            return Err(invalid(
                "This Face already has 16 assets; remove an unused asset before adding a font.",
            ));
        }
        let mut description = candidate;
        description["path"] = Value::String(format!("assets/{name}.ttf"));
        assets.insert(name.clone(), description);
        document["assets"] = Value::Object(assets);
    }
    Ok(name)
}

fn round_ties_even(value: f64) -> Result<i64, FaceError> {
    let rounded = value.round_ties_even();
    if !rounded.is_finite()
        || rounded < -9_223_372_036_854_775_808.0
        || rounded >= 9_223_372_036_854_775_808.0
    {
        return Err(invalid(
            "Layer position is outside the supported numeric range.",
        ));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(rounded as i64)
}

fn history_bytes(history: &[FaceDocument]) -> usize {
    history
        .iter()
        .map(|document| serde_json::to_vec(document.as_value()).map_or(0, |bytes| bytes.len()))
        .sum()
}

fn invalid(message: impl Into<String>) -> FaceError {
    FaceError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TELEMETRY: &str = include_str!("../../../src/lumi/face_data/telemetry.json");

    fn editor() -> FaceEditor {
        let face = FaceDocument::parse(TELEMETRY).unwrap();
        FaceEditor::new(&face, None, Some("user:telemetry")).unwrap()
    }

    #[test]
    fn maintains_bounded_undo_redo_and_source_identity() {
        let mut editor = editor();
        assert!(editor.can_overwrite());
        let original_name = editor.document()["name"].clone();
        editor.add_widget("plate").unwrap();
        assert_eq!(editor.widgets().len(), 4);
        assert!(editor.can_undo());
        editor.undo();
        assert_eq!(editor.widgets().len(), 3);
        assert_eq!(editor.document()["name"], original_name);
        assert!(editor.can_redo());
        editor.redo();
        assert_eq!(editor.widgets().len(), 4);
    }

    #[test]
    fn snaps_with_python_ties_to_even_rounding() {
        let mut editor = editor();
        editor.move_layer(0, 25.0, 35.0, 10).unwrap();
        assert_eq!(editor.widgets()[0]["pos"], serde_json::json!([20, 40]));
    }

    #[test]
    fn dragging_group_anchor_preserves_internal_origin_and_undoes_as_one_change() {
        let mut editor = editor();
        editor.group(&[0, 1], "pair").unwrap();
        let before = editor.document().clone();
        let anchor = editor.anchors().unwrap()[0];
        editor
            .move_anchor(0, anchor.position[0] + 26.0, anchor.position[1] + 34.0, 10)
            .unwrap();
        assert_eq!(editor.widgets()[0]["offset"], serde_json::json!([30, 30]));
        let shifted = editor.anchors().unwrap()[0];
        assert_eq!(
            shifted.position,
            [anchor.position[0] + 30.0, anchor.position[1] + 30.0]
        );
        editor.undo();
        assert_eq!(editor.document(), &before);
        assert_eq!(editor.anchors().unwrap()[0], anchor);
        assert!(editor.move_anchor(999, 0.0, 0.0, 10).is_err());
        assert_eq!(editor.document(), &before);
    }

    #[test]
    fn individual_font_keeps_defaults_license_and_deduplicates_assets() {
        let mut editor = editor();
        let original = editor.document().clone();
        let defaults = original["defaults"].clone();
        editor.set_layer_font(0, "builtin:inter", None).unwrap();
        let font = editor.widgets()[0]["font"].as_str().unwrap().to_owned();
        assert_eq!(editor.document()["defaults"], defaults);
        assert_eq!(editor.document()["assets"][&font]["license"], "OFL-1.1");
        assert_eq!(editor.widgets()[0]["font_style"], "Regular");
        let count = editor.document()["assets"].as_object().unwrap().len();
        editor.set_layer_font(1, "builtin:inter", None).unwrap();
        assert_eq!(
            editor.document()["assets"].as_object().unwrap().len(),
            count
        );
        editor
            .set_layer_font(1, &format!("asset:{font}"), None)
            .unwrap();
        assert_eq!(editor.widgets()[1]["font_style"], "Regular");
        editor.set_layer_font(0, "face", None).unwrap();
        assert!(editor.widgets()[0].get("font").is_none());
        let before = editor.document().clone();
        assert!(editor.set_layer_font(0, "builtin:missing", None).is_err());
        assert_eq!(editor.document(), &before);
    }

    #[test]
    fn complete_options_draft_can_remove_interval_in_one_undoable_change() {
        let mut editor = editor();
        editor.set_interval(Some(12)).unwrap();
        let previous = editor.document().clone();
        let mut draft = previous["defaults"].clone();
        draft.as_object_mut().unwrap().remove("update_interval");
        draft["time_format"] = serde_json::json!("12h");
        editor.replace_options(&draft).unwrap();
        assert!(
            editor.document()["defaults"]
                .get("update_interval")
                .is_none()
        );
        assert_eq!(editor.document()["defaults"]["time_format"], "12h");
        editor.undo();
        assert_eq!(editor.document(), &previous);
    }

    #[test]
    fn group_and_ungroup_preserve_concrete_order() {
        let mut editor = editor();
        let before = editor.widgets().to_vec();
        assert_eq!(editor.group(&[0, 1], "telemetry-text").unwrap(), 0);
        assert_eq!(editor.widgets().len(), 2);
        editor.ungroup(0).unwrap();
        assert_eq!(editor.widgets(), before);
    }

    #[test]
    fn inserting_reusable_group_preserves_the_template_and_is_one_undo_entry() {
        let mut editor = editor();
        editor.group(&[0, 1], "readouts").unwrap();
        let before = editor.document().clone();
        editor.insert_group("readouts").unwrap();
        assert_eq!(editor.widgets().len(), 3);
        assert_eq!(editor.document()["groups"], before["groups"]);
        assert_eq!(editor.document.expanded_widgets().unwrap().len(), 5);
        editor.undo();
        assert_eq!(editor.document(), &before);
        assert!(editor.insert_group("missing").is_err());
        assert_eq!(editor.document(), &before);
    }

    #[test]
    fn rejects_invalid_background_and_keeps_previous_edit() {
        let mut editor = editor();
        let before = editor.document().clone();
        assert!(
            editor
                .set_layer_background(0, &serde_json::json!({"alpha":999}), true)
                .is_err()
        );
        assert_eq!(editor.document(), &before);
    }

    #[test]
    fn selected_builtin_font_becomes_a_portable_licensed_asset() {
        let source = include_str!("../../../src/lumi/face_data/default-performance.json");
        let face = FaceDocument::parse(source).unwrap();
        let editor = FaceEditor::new(&face, None, None).unwrap();
        let selector = editor.document()["defaults"]["font_family"]
            .as_str()
            .unwrap();
        let asset_name = selector.strip_prefix("asset:").unwrap();
        let asset = &editor.document()["assets"][asset_name];
        assert_eq!(asset["kind"], "font");
        assert_eq!(asset["path"], format!("assets/{asset_name}.ttf"));
        assert_eq!(asset["license"], "OFL-1.1");
        assert!(crate::font_catalog::bytes("oxanium").is_some());
    }
}
