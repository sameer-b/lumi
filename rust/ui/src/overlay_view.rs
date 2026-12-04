//! Overlay drafts remain local until explicit apply; no I/O occurs while drawing.
use crate::media_view::Request;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Overlay {
    original: Value,
    draft: Value,
    revision: u64,
}
impl Overlay {
    /// Draw a complete legacy sensor draft, retaining edits until reload or apply.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        config: &Value,
        layouts: &Value,
        samples: &Value,
        revision: u64,
        busy: bool,
    ) -> Option<Request> {
        if config.is_null() {
            ui.spinner();
            return None;
        }
        if self.original.is_null() || self.revision != revision {
            self.original = config.clone();
            self.draft = config.clone();
            self.revision = revision;
        }
        let mut request = None;
        ui.heading("Overlay");
        ui.add_enabled_ui(!busy, |ui| {
            let mut enabled = self.draft["enabled"] == true;
            if ui
                .checkbox(&mut enabled, "Enable overlay over playing media")
                .changed()
            {
                self.draft["enabled"] = json!(enabled);
            }
            let mut layout = self.draft["layout"].as_str().unwrap_or("clock").to_owned();
            egui::ComboBox::from_id_salt("overlay-layout")
                .selected_text(&layout)
                .show_ui(ui, |ui| {
                    if let Some(layouts) = layouts.as_object() {
                        for (id, spec) in layouts {
                            ui.selectable_value(
                                &mut layout,
                                id.clone(),
                                spec["label"].as_str().unwrap_or(id),
                            );
                        }
                    }
                    ui.selectable_value(&mut layout, "sensors".into(), "Sensor readouts");
                    if self.draft["face"].is_object() {
                        ui.selectable_value(&mut layout, "face".into(), "Selected Face");
                    }
                });
            self.draft["layout"] = json!(layout);
            if layout == "sensors" {
                if ui.button("Refresh available sensors").clicked() {
                    request = Some(Request {
                        operation: "metrics",
                        params: json!({"discover":true}),
                    });
                }
                egui::ScrollArea::vertical()
                    .max_height(440.0)
                    .show(ui, |ui| {
                        for (key, title) in [
                            ("cpu.freq", "CPU frequency"),
                            ("cpu.temp", "CPU temperature"),
                            ("gpu.temp", "GPU temperature"),
                        ] {
                            ui.push_id(key, |ui| {
                                sensor(ui, &mut self.draft["stats"][key], key, title, samples);
                            });
                        }
                    });
            }
            ui.horizontal(|ui| {
                if ui.button("Apply overlay to panel").clicked() {
                    request = Some(Request {
                        operation: "apply_overlay",
                        params: json!({"config":self.draft,"expected":self.original}),
                    });
                }
                if ui.button("Reload saved settings").clicked() {
                    request = Some(Request {
                        operation: "desktop.overlay",
                        params: json!({}),
                    });
                }
            });
            if self.draft != self.original {
                ui.label("Changes have not been applied.");
            }
        });
        request
    }
    #[must_use]
    pub fn draft(&self) -> Option<&Value> {
        self.draft.is_object().then_some(&self.draft)
    }
}
fn sensor(ui: &mut egui::Ui, settings: &mut Value, key: &str, title: &str, samples: &Value) {
    ui.group(|ui| {
        let mut enabled = settings["enabled"] == true;
        if ui.checkbox(&mut enabled, title).changed() {
            settings["enabled"] = json!(enabled);
        }
        ui.horizontal(|ui| {
            ui.label("Sensor source");
            let mut source = settings["source"].as_str().unwrap_or(key).to_owned();
            if ui.text_edit_singleline(&mut source).changed() {
                settings["source"] = json!(source);
            }
            egui::ComboBox::from_id_salt("available-sources")
                .selected_text("Available sensors")
                .show_ui(ui, |ui| {
                    for (channel, sample) in samples.as_object().into_iter().flatten() {
                        let expected = if key == "cpu.freq" { "MHz" } else { "°C" };
                        if sample["unit"] == expected
                            && ui.selectable_label(source == *channel, channel).clicked()
                        {
                            settings["source"] = json!(channel);
                        }
                    }
                });
            if ui.button("Automatic").clicked() {
                settings["source"] = json!(key);
            }
        });
        ui.horizontal(|ui| {
            for (field, label, low, high) in [
                ("x", "X", 0, 479),
                ("y", "Y", 0, 479),
                ("size", "Font px", 8, 96),
            ] {
                let mut value = settings[field].as_i64().unwrap_or(low);
                ui.label(label);
                if ui
                    .add(egui::DragValue::new(&mut value).range(low..=high))
                    .changed()
                {
                    settings[field] = json!(value);
                }
            }
        });
        crate::view::color_picker(ui, settings, "color", "Text color", "#FFFFFF");
        crate::view::color_picker(ui, settings, "background_color", "Background", "#0C0E16");
        let mut opacity = settings["background_opacity"].as_u64().unwrap_or(100);
        if ui
            .add(egui::Slider::new(&mut opacity, 0..=100).text("Background opacity %"))
            .changed()
        {
            settings["background_opacity"] = json!(opacity);
        }
        if key == "cpu.freq" {
            let mut unit = settings["unit"].as_str().unwrap_or("MHz").to_owned();
            ui.horizontal(|ui| {
                ui.label("Fastest core frequency");
                ui.selectable_value(&mut unit, "MHz".into(), "MHz");
                ui.selectable_value(&mut unit, "GHz".into(), "GHz");
            });
            settings["unit"] = json!(unit);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_survive_background_snapshots_until_explicit_reload_or_successful_apply() {
        let original =
            lumi_settings::overlay::normalize_config(&json!({"layout":"sensors"})).unwrap();
        let context = egui::Context::default();
        let mut view = Overlay::default();
        let draw = |view: &mut Overlay, source: &Value, revision| {
            let _ = context.run(egui::RawInput::default(), |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    assert!(
                        view.show(ui, source, &json!({}), &json!({}), revision, false)
                            .is_none()
                    );
                });
            });
        };
        draw(&mut view, &original, 0);
        view.draft["stats"]["cpu.freq"]["size"] = json!(44);
        let mut changed = original.clone();
        changed["stats"]["cpu.freq"]["size"] = json!(60);
        draw(&mut view, &changed, 0);
        assert_eq!(view.draft["stats"]["cpu.freq"]["size"], 44);
        assert_eq!(view.original, original);
        draw(&mut view, &changed, 1);
        assert_eq!(view.draft["stats"]["cpu.freq"]["size"], 60);
        assert_eq!(view.original, changed);
    }
}
