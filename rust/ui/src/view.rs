//! Headless-testable gallery controls. All device effects are returned as actions.

use crate::gallery::Gallery;
use egui::{Color32, RichText};
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum Action {
    Apply(String, Value),
    Favorite(String, bool),
    Edit(String),
    Duplicate(String),
    Import,
    Export(String),
    Refresh,
    Reset(String),
    Defaults,
    Community,
}

/// Draw gallery filtering and selected Face controls without performing I/O.
pub fn gallery(ui: &mut egui::Ui, gallery: &mut Gallery, busy: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    ui.horizontal(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(&mut gallery.filter.query)
                .hint_text("Search faces by name or description…"),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Search faces")
        });
        egui::ComboBox::from_id_salt("face-category")
            .selected_text(if gallery.filter.category.is_empty() {
                "All faces"
            } else {
                &gallery.filter.category
            })
            .show_ui(ui, |ui| {
                for (value, label) in [
                    ("all", "All faces"),
                    ("builtin", "Built-in"),
                    ("user", "My faces"),
                    ("clock", "Clocks only"),
                    ("performance", "Performance"),
                ] {
                    ui.selectable_value(&mut gallery.filter.category, value.into(), label);
                }
            });
        ui.checkbox(&mut gallery.filter.favorites_only, "Favorites");
    });
    gallery.reconcile_selection();
    let visible = gallery.visible();
    if visible.is_empty() {
        ui.label("No matching faces. Clear search or choose another filter.");
    } else {
        ui.label(format!("{} of {} faces", visible.len(), gallery.rows.len()));
    }
    ui.separator();
    ui.columns(2, |columns| {
        egui::ScrollArea::vertical()
            .id_salt("face-results")
            .max_height(420.0)
            .show(&mut columns[0], |ui| {
                for index in &visible {
                    let row = &gallery.rows[*index];
                    let favorite = gallery.organization["favorites"]
                        .as_array()
                        .is_some_and(|items| items.iter().any(|id| id == &row.id));
                    let name = row.definition.name();
                    let label = if favorite {
                        format!("★ {name}")
                    } else {
                        name.into()
                    };
                    let response = ui
                        .selectable_label(gallery.selected.as_deref() == Some(&row.id), label)
                        .on_hover_text(
                            row.definition.as_value()["description"]
                                .as_str()
                                .unwrap_or_default(),
                        );
                    if response.clicked() {
                        gallery.selected = Some(row.id.clone());
                        actions.push(Action::Apply(row.id.clone(), row.options.clone()));
                    }
                }
            });
        let ui = &mut columns[1];
        if let Some(index) = gallery
            .rows
            .iter()
            .position(|row| Some(&row.id) == gallery.selected.as_ref())
        {
            let row = &mut gallery.rows[index];
            selected_controls(ui, row, &gallery.organization, &mut actions);
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Import face…").clicked() {
            actions.push(Action::Import);
        }
        if ui.button("Refresh gallery").clicked() {
            actions.push(Action::Refresh);
        }
        if ui.button("Community faces…").clicked() {
            actions.push(Action::Community);
        }
        if ui.button("Restore default face").clicked() {
            actions.push(Action::Defaults);
        }
        if busy {
            ui.spinner();
            ui.label(RichText::new("Applying… You can keep browsing.").color(Color32::LIGHT_BLUE));
        }
    });
    actions
}

fn selected_controls(
    ui: &mut egui::Ui,
    row: &mut crate::gallery::Row,
    organization: &Value,
    actions: &mut Vec<Action>,
) {
    ui.heading(row.definition.name());
    ui.label(
        row.definition.as_value()["description"]
            .as_str()
            .unwrap_or_default(),
    );
    let mut favorite = organization["favorites"]
        .as_array()
        .is_some_and(|items| items.iter().any(|id| id == &row.id));
    if ui.checkbox(&mut favorite, "Favorite").changed() {
        actions.push(Action::Favorite(row.id.clone(), favorite));
    }
    let before = row.options.clone();
    ui.horizontal(|ui| {
        ui.label("CPU frequency");
        let mut unit = row.options["frequency_unit"]
            .as_str()
            .unwrap_or("MHz")
            .to_owned();
        egui::ComboBox::from_id_salt("frequency-unit")
            .selected_text(&unit)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut unit, "MHz".into(), "MHz");
                ui.selectable_value(&mut unit, "GHz".into(), "GHz");
            });
        if row.options["frequency_unit"] != unit {
            row.options["frequency_unit"] = Value::String(unit);
        }
    });
    ui.horizontal(|ui| {
        ui.label("Time format");
        let old = row.options["time_format"].as_str().unwrap_or("24h");
        let mut time = old.to_owned();
        egui::ComboBox::from_id_salt("time-format")
            .selected_text(if time == "12h" {
                "12 hour (AM/PM)"
            } else {
                "24 hour"
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut time, "12h".into(), "12 hour (AM/PM)");
                ui.selectable_value(&mut time, "24h".into(), "24 hour");
            });
        if time != old {
            row.options["time_format"] = Value::String(time);
        }
    });
    let mut interval = row.options["update_interval"].as_u64().unwrap_or(1);
    if ui
        .add(egui::Slider::new(&mut interval, 1..=60).text("Update delay (1 = automatic)"))
        .changed()
    {
        if interval == 1 {
            if let Some(options) = row.options.as_object_mut() {
                options.remove("update_interval");
            }
        } else {
            row.options["update_interval"] = Value::from(interval);
        }
    }
    if row.options != before {
        actions.push(Action::Apply(row.id.clone(), row.options.clone()));
    }
    if ui.button("Apply selected Face").clicked() {
        actions.push(Action::Apply(row.id.clone(), row.options.clone()));
    }
    if ui.button("Edit face…").clicked() {
        actions.push(Action::Edit(row.id.clone()));
    }
    if ui.button("Duplicate…").clicked() {
        actions.push(Action::Duplicate(row.id.clone()));
    }
    if ui.button("Export selected face…").clicked() {
        actions.push(Action::Export(row.id.clone()));
    }
    if ui.button("Reset selected styling").clicked() {
        actions.push(Action::Reset(row.id.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_face_core::library::FaceLibrary;
    use serde_json::json;
    #[test]
    fn gallery_controls_render_headlessly_without_service_or_device_io() {
        let root = tempfile::tempdir().unwrap();
        let library = FaceLibrary::new(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/lumi/face_data"),
            root.path().join("faces"),
        );
        let mut model = Gallery::load(&library, &json!({}), json!({"favorites":[],"tags":{}}));
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                assert_eq!(gallery(ui, &mut model, false), Vec::new());
            });
        });
        assert!(model.selected_row().is_some());
        assert!(!root.path().join("control.sock").exists());
    }
}
