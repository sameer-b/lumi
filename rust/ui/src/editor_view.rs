//! Native editor controls backed by transactional Face mutations and undo history.
use lumi_face_core::{FaceDocument, editor::FaceEditor};
use serde_json::{Value, json};
use std::collections::BTreeSet;
mod canvas;
mod forms;
mod named;

pub struct Editor {
    pub open: bool,
    pub error: Option<String>,
    pub changed: bool,
    id: String,
    original: FaceDocument,
    model: FaceEditor,
    selected: BTreeSet<usize>,
    name: String,
    properties: String,
    group_name: String,
    anchors: Vec<lumi_face_core::editor::Anchor>,
    snap: i64,
    drag: Option<canvas::Drag>,
    layer_draft: Value,
    options_draft: Value,
    font_selector: String,
    font_query: String,
    background_opened: bool,
    named: Option<named::Named>,
}
pub struct Save {
    pub params: Value,
    pub apply: bool,
}

impl Editor {
    /// # Errors
    /// Returns invalid document or selected-option errors.
    pub fn new(id: &str, definition: &FaceDocument, options: &Value) -> Result<Self, String> {
        let model = FaceEditor::new(definition, Some(options), Some(id))
            .map_err(|error| error.to_string())?;
        let mut editor = Self {
            open: true,
            error: None,
            changed: true,
            id: id.into(),
            original: definition.clone(),
            model,
            selected: BTreeSet::from([0]),
            name: definition.name().into(),
            properties: String::new(),
            group_name: "group".into(),
            anchors: Vec::new(),
            snap: 10,
            drag: None,
            layer_draft: Value::Null,
            options_draft: Value::Null,
            font_selector: "face".into(),
            font_query: String::new(),
            background_opened: false,
            named: None,
        };
        editor.sync_properties();
        Ok(editor)
    }
    fn sync_properties(&mut self) {
        self.background_opened = false;
        match self.model.anchors() {
            Ok(anchors) => self.anchors = anchors,
            Err(error) => {
                self.anchors.clear();
                self.error = Some(error.to_string());
            }
        }
        if !self.selected.is_empty() {
            self.selected
                .retain(|index| *index < self.model.widgets().len());
            if self.selected.is_empty() && !self.model.widgets().is_empty() {
                self.selected.insert(0);
            }
        }
        self.properties = self
            .selected
            .first()
            .and_then(|index| self.model.widgets().get(*index))
            .and_then(|widget| serde_json::to_string_pretty(widget).ok())
            .unwrap_or_default();
        self.layer_draft = self
            .selected
            .first()
            .and_then(|index| self.model.widgets().get(*index))
            .cloned()
            .unwrap_or(Value::Null);
        self.options_draft = self.model.document()["defaults"].clone();
        self.font_selector = self.layer_draft["font"]
            .as_str()
            .map_or_else(|| "face".into(), |name| format!("asset:{name}"));
    }
    fn edit(&mut self, result: Result<(), lumi_face_core::FaceError>) {
        match result {
            Ok(()) => {
                self.error = None;
                self.changed = true;
                self.sync_properties();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
    /// Consume a validated preview snapshot only when edits have changed it.
    pub fn take_preview(&mut self) -> Option<FaceDocument> {
        if !self.changed {
            return None;
        }
        self.changed = false;
        FaceDocument::from_value(self.model.document().clone()).ok()
    }
    fn save(&self, copy: bool, apply: bool) -> Result<Save, String> {
        let mut document = self.model.document().clone();
        document["name"] = json!(self.name);
        FaceDocument::from_value(document.clone()).map_err(|error| error.to_string())?;
        Ok(Save {
            params: json!({"document":document,"source_id":self.id,"expected":self.original.as_value(),"copy":copy}),
            apply,
        })
    }

    pub fn show(
        &mut self,
        context: &egui::Context,
        busy: bool,
        texture: Option<&egui::TextureHandle>,
    ) -> Option<Save> {
        let mut open = self.open;
        let mut save = None;
        egui::Window::new("Face editor")
            .open(&mut open)
            .default_size([1000.0, 740.0])
            .vscroll(true)
            .show(context, |ui| {
                ui.add_enabled_ui(!busy && self.named.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        ui.add(egui::TextEdit::singleline(&mut self.name).char_limit(64));
                    });
                    self.toolbar(ui);
                    self.face_options(ui);
                    self.canvas(ui, texture);
                    ui.columns(2, |columns| {
                        egui::ScrollArea::vertical()
                            .id_salt("editor-layers")
                            .max_height(300.0)
                            .show(&mut columns[0], |ui| {
                                for index in 0..self.model.widgets().len() {
                                    let widget = &self.model.widgets()[index];
                                    let label = format!(
                                        "{}: {} {}",
                                        index + 1,
                                        widget["type"].as_str().unwrap_or_default(),
                                        widget["data"]
                                            .as_str()
                                            .or_else(|| widget["text"].as_str())
                                            .unwrap_or_default()
                                    );
                                    if ui
                                        .selectable_label(self.selected.contains(&index), label)
                                        .clicked()
                                    {
                                        if !ui.input(|input| {
                                            input.modifiers.command || input.modifiers.ctrl
                                        }) {
                                            self.selected.clear();
                                        }
                                        if !self.selected.insert(index) {
                                            self.selected.remove(&index);
                                        }
                                        self.sync_properties();
                                    }
                                }
                            });
                        let ui = &mut columns[1];
                        self.layer_form(ui);
                        ui.collapsing("Advanced layer JSON", |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.properties)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_rows(10),
                            );
                            if ui.button("Update layer from JSON").clicked() {
                                self.update_properties();
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        for (label, copy, apply) in [
                            ("Save", false, false),
                            ("Save & Apply", false, true),
                            ("Save a copy", true, false),
                            ("Save a copy & Apply", true, true),
                        ] {
                            if ui.button(label).clicked() {
                                match self.save(copy, apply) {
                                    Ok(value) => save = Some(value),
                                    Err(error) => self.error = Some(error),
                                }
                            }
                        }
                    });
                });
                if busy {
                    ui.spinner();
                    ui.label("Saving Face…");
                }
                if let Some(error) = &self.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
            });
        self.open = open;
        self.show_named(context, busy);
        save
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.model.can_undo(), egui::Button::new("Undo"))
                .clicked()
            {
                self.model.undo();
                self.changed = true;
                self.sync_properties();
            }
            if ui
                .add_enabled(self.model.can_redo(), egui::Button::new("Redo"))
                .clicked()
            {
                self.model.redo();
                self.changed = true;
                self.sync_properties();
            }
            for (label, kind) in [
                ("Add text", "text"),
                ("Add bar", "bar"),
                ("Add backing", "plate"),
            ] {
                if ui.button(label).clicked() {
                    let result = self.model.add_widget(kind);
                    if result.is_ok() {
                        self.selected = BTreeSet::from([self.model.widgets().len() - 1]);
                    }
                    self.edit(result);
                }
            }
            if ui.button("Delete layers").clicked() {
                let indices = self.selected.iter().copied().collect::<Vec<_>>();
                let result = self.model.delete_widgets(&indices);
                self.selected = BTreeSet::from([0]);
                self.edit(result);
            }
        });
        ui.horizontal(|ui| {
            for (label, delta) in [("Move up", -1), ("Move down", 1)] {
                if ui.button(label).clicked()
                    && let Some(index) = self.selected.first().copied()
                {
                    match self.model.reorder(index, delta) {
                        Ok(index) => {
                            self.selected = BTreeSet::from([index]);
                            self.changed = true;
                            self.sync_properties();
                        }
                        Err(error) => self.error = Some(error.to_string()),
                    }
                }
            }
            ui.add(egui::TextEdit::singleline(&mut self.group_name).char_limit(32));
            if ui.button("Group").clicked() {
                let indices = self.selected.iter().copied().collect::<Vec<_>>();
                match self.model.group(&indices, &self.group_name) {
                    Ok(index) => {
                        self.selected = BTreeSet::from([index]);
                        self.changed = true;
                        self.sync_properties();
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            if ui.button("Ungroup").clicked()
                && let Some(index) = self.selected.first().copied()
            {
                let result = self.model.ungroup(index);
                self.edit(result);
            }
        });
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("existing-groups")
                .selected_text("Reusable groups")
                .show_ui(ui, |ui| {
                    for name in self.model.document()["groups"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(name, _)| name)
                    {
                        ui.selectable_value(&mut self.group_name, name.clone(), name);
                    }
                });
            if ui.button("Insert group").clicked() {
                let result = self.model.insert_group(&self.group_name);
                if result.is_ok() {
                    self.selected = BTreeSet::from([self.model.widgets().len() - 1]);
                }
                self.edit(result);
            }
            for (field, label) in [("palette", "Palette…"), ("variables", "Variables…")] {
                if ui.button(label).clicked() {
                    self.named = Some(named::Named::new(field, &self.model.document()[field]));
                }
            }
        });
    }

    fn update_properties(&mut self) {
        let result = (|| {
            let index = self.selected.first().copied().ok_or("Choose a layer.")?;
            let changes: Value =
                serde_json::from_str(&self.properties).map_err(|error| error.to_string())?;
            let object = changes
                .as_object()
                .ok_or("Layer properties must be an object.")?;
            let original = self
                .model
                .widgets()
                .get(index)
                .and_then(Value::as_object)
                .ok_or("Choose a layer.")?
                .clone();
            let remove: Vec<_> = original
                .keys()
                .filter(|key| !object.contains_key(*key))
                .map(String::as_str)
                .collect();
            self.model
                .update_widget(index, &changes, &remove)
                .map_err(|error| error.to_string())
        })();
        match result {
            Ok(()) => {
                self.changed = true;
                self.error = None;
                self.sync_properties();
            }
            Err(error) => self.error = Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_face_core::library::FaceLibrary;
    #[test]
    fn invalid_layer_edits_preserve_preview_and_save_keeps_original_for_conflict_checking() {
        let root = tempfile::tempdir().unwrap();
        let definition = FaceLibrary::embedded(root.path())
            .get("builtin:telemetry")
            .unwrap();
        let mut editor = Editor::new(
            "builtin:telemetry",
            &definition,
            &json!({"frequency_unit":"MHz"}),
        )
        .unwrap();
        let original = editor.take_preview().unwrap();
        editor.properties = r#"{"type":"execute","command":"invalid"}"#.into();
        editor.update_properties();
        assert!(editor.error.is_some());
        assert_eq!(editor.model.document(), original.as_value());
        let save = editor.save(true, true).unwrap();
        assert!(save.apply);
        assert_eq!(save.params["copy"], true);
        assert_eq!(save.params["expected"], *definition.as_value());
    }
}
