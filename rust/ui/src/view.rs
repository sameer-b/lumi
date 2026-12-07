//! Headless-testable gallery controls. All device effects are returned as actions.

use crate::gallery::Gallery;
use egui::{Color32, RichText};
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum Action {
    Apply(String, Value),
    Favorite(String, bool),
    Tags(String),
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
pub fn gallery(
    ui: &mut egui::Ui,
    gallery: &mut Gallery,
    busy: bool,
    files_busy: bool,
) -> Vec<Action> {
    let mut actions = Vec::new();
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!files_busy, egui::Button::new("Community faces…"))
            .clicked()
        {
            actions.push(Action::Community);
        }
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
            selected_controls(ui, row, &gallery.organization, &mut actions, files_busy);
        }
    });
    ui.separator();
    footer(ui, busy, files_busy, &mut actions);
    actions
}

fn footer(ui: &mut egui::Ui, busy: bool, files_busy: bool, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!files_busy, egui::Button::new("Import face…"))
            .clicked()
        {
            actions.push(Action::Import);
        }
        if ui.button("Refresh gallery").clicked() {
            actions.push(Action::Refresh);
        }
        if ui
            .add_enabled(!files_busy, egui::Button::new("Restore default face"))
            .clicked()
        {
            actions.push(Action::Defaults);
        }
        if busy {
            ui.spinner();
            ui.label(RichText::new("Applying… You can keep browsing.").color(Color32::LIGHT_BLUE));
        }
    });
}

fn selected_controls(
    ui: &mut egui::Ui,
    row: &mut crate::gallery::Row,
    organization: &Value,
    actions: &mut Vec<Action>,
    files_busy: bool,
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
    if ui
        .add_enabled(!files_busy, egui::Checkbox::new(&mut favorite, "Favorite"))
        .changed()
    {
        actions.push(Action::Favorite(row.id.clone(), favorite));
    }
    if ui
        .add_enabled(!files_busy, egui::Button::new("Tags…"))
        .clicked()
    {
        actions.push(Action::Tags(row.id.clone()));
    }
    let before = row.options.clone();
    appearance(ui, &mut row.options);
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
    if ui
        .add_enabled(!files_busy, egui::Button::new("Duplicate…"))
        .clicked()
    {
        actions.push(Action::Duplicate(row.id.clone()));
    }
    if ui
        .add_enabled(!files_busy, egui::Button::new("Export selected face…"))
        .clicked()
    {
        actions.push(Action::Export(row.id.clone()));
    }
    if ui
        .add_enabled(!files_busy, egui::Button::new("Reset selected styling"))
        .clicked()
    {
        actions.push(Action::Reset(row.id.clone()));
    }
}

pub(crate) fn font_choices() -> &'static Vec<(String, String)> {
    static FONTS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let catalog: Value =
            serde_json::from_str(lumi_face_core::font_catalog::CATALOG_JSON).unwrap_or(Value::Null);
        std::iter::once(("face".into(), "Face default".into()))
            .chain(
                catalog["fonts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|font| {
                        Some((
                            format!("builtin:{}", font["id"].as_str()?),
                            font["name"].as_str()?.to_owned(),
                        ))
                    }),
            )
            .collect()
    })
}
pub(crate) fn appearance(ui: &mut egui::Ui, options: &mut Value) {
    let fonts = font_choices();
    let old = options["font_family"].as_str().unwrap_or("face").to_owned();
    let mut selected = old.clone();
    let title = fonts
        .iter()
        .find(|(id, _)| id == &old)
        .map_or("Bundled Face font", |(_, name)| name.as_str());
    egui::ComboBox::from_id_salt("font-family")
        .selected_text(title)
        .show_ui(ui, |ui| {
            for (id, name) in fonts {
                ui.selectable_value(&mut selected, id.clone(), name);
            }
        });
    if selected != old {
        options["font_family"] = Value::String(selected);
        if let Some(map) = options.as_object_mut() {
            map.remove("font_style");
        }
    }
    color_picker(ui, options, "accent", "Accent", "#6FD8FF");
    let mut backing = options["backing_enabled"].as_bool().unwrap_or(false);
    if ui
        .checkbox(&mut backing, "Customize readout backgrounds")
        .changed()
    {
        options["backing_enabled"] = Value::Bool(backing);
    }
    if backing {
        color_picker(ui, options, "backing_color", "Background", "#101018");
        slider(ui, options, "backing_opacity", "Opacity (%)", 70, 100);
    }
    let mut shape = options["backing_shape_enabled"].as_bool().unwrap_or(false);
    if ui.checkbox(&mut shape, "Customize backing shape").changed() {
        options["backing_shape_enabled"] = Value::Bool(shape);
    }
    if shape {
        slider(ui, options, "backing_padding", "Padding (px)", 6, 64);
        slider(ui, options, "backing_radius", "Corner radius (px)", 12, 120);
        slider(
            ui,
            options,
            "backing_border_width",
            "Border width (px)",
            0,
            12,
        );
        color_picker(ui, options, "backing_border_color", "Border", "#FFFFFF");
    }
}
fn slider(ui: &mut egui::Ui, options: &mut Value, key: &str, label: &str, default: u64, max: u64) {
    let mut value = options[key].as_u64().unwrap_or(default);
    if ui
        .add(egui::Slider::new(&mut value, 0..=max).text(label))
        .changed()
    {
        options[key] = Value::from(value);
    }
}
pub(crate) fn color_picker(
    ui: &mut egui::Ui,
    options: &mut Value,
    key: &str,
    label: &str,
    default: &str,
) {
    let value = options[key]
        .as_str()
        .unwrap_or(default)
        .trim_start_matches('#');
    let mut color = [0; 3];
    for (index, channel) in color.iter_mut().enumerate() {
        *channel = value
            .get(index * 2..index * 2 + 2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .unwrap_or(0);
    }
    ui.horizontal(|ui| {
        ui.label(label);
        if ui.color_edit_button_srgb(&mut color).changed() {
            options[key] =
                Value::String(format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]));
        }
    });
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
                assert_eq!(gallery(ui, &mut model, false, false), Vec::new());
            });
        });
        assert!(model.selected_row().is_some());
        assert!(!root.path().join("control.sock").exists());
    }
}
