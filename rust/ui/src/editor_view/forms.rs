//! Structured layer fields retain authored variables and validate at commit.
use super::Editor;
use serde_json::{Value, json};
impl Editor {
    pub(super) fn face_options(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Face appearance and timing", |ui| {
            crate::view::appearance(ui, &mut self.options_draft);
            let mut unit = self.options_draft["frequency_unit"]
                .as_str()
                .unwrap_or("MHz")
                .to_owned();
            ui.horizontal(|ui| {
                ui.label("CPU frequency");
                ui.selectable_value(&mut unit, "MHz".into(), "MHz");
                ui.selectable_value(&mut unit, "GHz".into(), "GHz");
            });
            self.options_draft["frequency_unit"] = json!(unit);
            let mut format = self.options_draft["time_format"]
                .as_str()
                .unwrap_or("24h")
                .to_owned();
            ui.horizontal(|ui| {
                ui.label("Time format");
                ui.selectable_value(&mut format, "24h".into(), "24-hour");
                ui.selectable_value(&mut format, "12h".into(), "12-hour AM/PM");
            });
            self.options_draft["time_format"] = json!(format);
            let mut interval = self.options_draft["update_interval"].as_u64().unwrap_or(1);
            if ui
                .add(
                    egui::Slider::new(&mut interval, 1..=60)
                        .text("Update interval (1 = automatic)"),
                )
                .changed()
            {
                if interval == 1 {
                    self.options_draft
                        .as_object_mut()
                        .map(|map| map.remove("update_interval"));
                } else {
                    self.options_draft["update_interval"] = json!(interval);
                }
            }
            if ui.button("Update Face options").clicked() {
                let result = self.model.replace_options(&self.options_draft);
                self.edit(result);
            }
        });
    }
    pub(super) fn layer_form(&mut self, ui: &mut egui::Ui) {
        if self.layer_draft.is_null() {
            ui.label("Choose a layer.");
            return;
        }
        ui.heading("Layer properties");
        let kind = self.layer_draft["type"].as_str().unwrap_or("").to_owned();
        let field = if kind == "group" {
            "offset"
        } else if matches!(kind.as_str(), "text" | "image") {
            "pos"
        } else {
            "rect"
        };
        let mut coordinates = self
            .layer_draft
            .get(field)
            .cloned()
            .unwrap_or_else(|| json!([0, 0]));
        let mut moved = false;
        for (axis, title) in ["X", "Y", "Width", "Height"]
            .into_iter()
            .enumerate()
            .take(if field == "rect" { 4 } else { 2 })
        {
            moved |= edit_value(ui, &mut coordinates[axis], title, true);
        }
        if moved {
            self.layer_draft[field] = coordinates;
        }
        match kind.as_str() {
            "text" => self.text_form(ui),
            "bar" => {
                scalar(ui, &mut self.layer_draft["data"], "Reading");
                color(ui, &mut self.layer_draft, "fg", "Fill");
                color(ui, &mut self.layer_draft, "bg", "Track");
            }
            "plate" => {
                color(ui, &mut self.layer_draft, "color", "Color");
                number_field(ui, &mut self.layer_draft, "alpha", "Alpha (0–255)", 255);
            }
            "image" => {
                for (axis, title) in ["Image width", "Image height"].into_iter().enumerate() {
                    edit_value(ui, &mut self.layer_draft["size"][axis], title, true);
                }
            }
            "group" => {
                ui.label(format!(
                    "Reusable group: {}",
                    self.layer_draft["group"].as_str().unwrap_or("")
                ));
            }
            _ => {}
        }
        if ui.button("Update layer").clicked() {
            self.properties = serde_json::to_string_pretty(&self.layer_draft).unwrap_or_default();
            self.update_properties();
        }
        if kind == "text" {
            self.layer_font(ui);
        }
    }
    fn text_form(&mut self, ui: &mut egui::Ui) {
        let old = self.layer_draft["data"]
            .as_str()
            .unwrap_or("Static text")
            .to_owned();
        let mut role = old.clone();
        egui::ComboBox::from_id_salt("layer-reading")
            .selected_text(&role)
            .show_ui(ui, |ui| {
                for role_name in [
                    "Static text",
                    "clock.time",
                    "clock.date",
                    "cpu.freq",
                    "cpu.temp",
                    "gpu.temp",
                    "cpu.load",
                    "mem.load",
                    "mem.used",
                ] {
                    ui.selectable_value(&mut role, role_name.into(), role_name);
                }
            });
        if role != old {
            let fields = self.layer_draft.as_object_mut().expect("selected widget");
            fields.remove("format");
            if role == "Static text" {
                fields.remove("data");
                fields.insert("text".into(), json!("Label"));
            } else {
                fields.remove("text");
                fields.insert("data".into(), json!(role));
            }
        }
        if role == "Static text" {
            scalar(ui, &mut self.layer_draft["text"], "Text / ${variable}");
        }
        number_field(ui, &mut self.layer_draft, "size", "Font pixels", 30);
        color(ui, &mut self.layer_draft, "color", "Text color");
        let inherited = self.model.document()["defaults"]["backing_enabled"] == true
            && self.layer_draft["backing_override"] != true;
        let mut backing =
            self.layer_draft["plate"].is_object() || self.layer_draft["plate"] == true || inherited;
        if ui.checkbox(&mut backing, "Text background").changed() {
            self.layer_draft["plate"] = json!(backing);
            self.layer_draft["backing_override"] = json!(true);
        }
        if backing {
            ui.collapsing("Individual background and border", |ui| {
                if !self.background_opened || !self.layer_draft["plate"].is_object() {
                    let mut document = self.model.document().clone();
                    document["layout"]["widgets"] =
                        json!([self.model.widgets()
                            [*self.selected.first().expect("selected text layer")]]);
                    let effective = lumi_face_core::FaceDocument::from_value(document)
                        .and_then(|face| face.compile(None))
                        .ok()
                        .and_then(|face| face.widgets.first().map(|widget| widget["plate"].clone()))
                        .filter(Value::is_object);
                    self.layer_draft["plate"] = effective.unwrap_or_else(
                        || json!({"color":"#101018","alpha":255,"pad":6,"radius":5}),
                    );
                    self.background_opened = true;
                }
                self.layer_draft["backing_override"] = json!(true);
                let plate = &mut self.layer_draft["plate"];
                color(ui, plate, "color", "Background");
                for (key, label, default, max) in [
                    ("alpha", "Alpha", 255, 255),
                    ("pad", "Padding px", 6, 64),
                    ("radius", "Corner radius px", 5, 120),
                    ("border_width", "Border px", 0, 12),
                ] {
                    let mut value = plate[key].as_u64().unwrap_or(default);
                    if ui
                        .add(egui::Slider::new(&mut value, 0..=max).text(label))
                        .changed()
                    {
                        plate[key] = json!(value);
                    }
                }
                color(ui, plate, "border_color", "Border");
            });
        }
    }
    fn layer_font(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Layer font", |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.font_query).hint_text("Search fonts…"));
            let query = self.font_query.to_lowercase();
            egui::ComboBox::from_id_salt("layer-font")
                .selected_text(&self.font_selector)
                .show_ui(ui, |ui| {
                    for (selector, name) in crate::view::font_choices() {
                        if name.to_lowercase().contains(&query) {
                            ui.selectable_value(&mut self.font_selector, selector.clone(), name);
                        }
                    }
                    for (name, asset) in self.model.document()["assets"]
                        .as_object()
                        .into_iter()
                        .flatten()
                    {
                        if asset["kind"] == "font" && name.to_lowercase().contains(&query) {
                            ui.selectable_value(
                                &mut self.font_selector,
                                format!("asset:{name}"),
                                format!("Face font: {name}"),
                            );
                        }
                    }
                });
            if ui.button("Apply layer font").clicked()
                && let Some(index) = self.selected.first().copied()
            {
                let draft = self.layer_draft.clone();
                let result = self.model.set_layer_font(index, &self.font_selector, None);
                let success = result.is_ok();
                self.edit(result);
                if success {
                    let current = self.layer_draft.clone();
                    self.layer_draft = draft;
                    for field in ["font", "font_style"] {
                        if let Some(value) = current.get(field) {
                            self.layer_draft[field] = value.clone();
                        } else {
                            self.layer_draft
                                .as_object_mut()
                                .map(|map| map.remove(field));
                        }
                    }
                }
            }
        });
    }
}
fn scalar(ui: &mut egui::Ui, value: &mut Value, label: &str) {
    edit_value(ui, value, label, false);
}
fn edit_value(ui: &mut egui::Ui, value: &mut Value, label: &str, numeric: bool) -> bool {
    let mut text = value.as_str().map_or_else(
        || {
            if value.is_null() {
                String::new()
            } else {
                value.to_string()
            }
        },
        str::to_owned,
    );
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        if ui.text_edit_singleline(&mut text).changed() {
            changed = true;
            *value = if !numeric || text.starts_with('$') {
                json!(text)
            } else {
                serde_json::from_str(&text).unwrap_or_else(|_| json!(text))
            };
        }
    });
    changed
}
fn color(ui: &mut egui::Ui, widget: &mut Value, key: &str, label: &str) {
    let mut color = widget.get(key).cloned().unwrap_or_else(|| json!("#FFFFFF"));
    if edit_value(ui, &mut color, label, false) {
        widget[key] = color;
    }
    crate::view::color_picker(ui, widget, key, "Choose color", "#FFFFFF");
}
fn number_field(ui: &mut egui::Ui, widget: &mut Value, key: &str, label: &str, default: u64) {
    let mut value = widget.get(key).cloned().unwrap_or_else(|| json!(default));
    if edit_value(ui, &mut value, label, true) {
        widget[key] = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_face_core::library::FaceLibrary;
    #[test]
    fn structured_forms_preserve_every_packaged_layer_when_only_viewed() {
        let root = tempfile::tempdir().unwrap();
        let catalog = FaceLibrary::embedded(root.path()).catalog();
        let context = egui::Context::default();
        for (id, definition) in catalog.faces {
            let mut editor = Editor::new(&id, &definition, &json!({})).unwrap();
            let original = editor.model.document().clone();
            for index in 0..editor.model.widgets().len() {
                editor.selected = std::collections::BTreeSet::from([index]);
                editor.sync_properties();
                let draft = editor.layer_draft.clone();
                let _ = context.run(egui::RawInput::default(), |context| {
                    egui::CentralPanel::default().show(context, |ui| editor.layer_form(ui));
                });
                assert_eq!(
                    editor.layer_draft, draft,
                    "Viewing {id} layer {index} must not edit it"
                );
                assert_eq!(editor.model.document(), &original);
                assert!(editor.error.is_none(), "{id}: {:?}", editor.error);
            }
        }
    }
}
