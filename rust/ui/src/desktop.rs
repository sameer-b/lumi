//! Native gallery/editor integration; remaining desktop parity is tracked separately.
use crate::{
    backend::Resources,
    controller::Controller,
    editor_view::Editor,
    gallery::Filter,
    view::{self, Action},
};
use egui::{Color32, TextureHandle};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Launch the native desktop using the existing single-owner control socket.
///
/// # Errors
/// Returns native-window or worker initialization errors.
pub fn run(resources: Resources) -> eframe::Result {
    crate::host::launch(Box::new(move |creation| {
        let context = creation.egui_ctx.clone();
        let controller = Controller::start(resources, Arc::new(move || context.request_repaint()))
            .map_err(std::io::Error::other)?;
        Ok(Box::new(Desktop {
            controller,
            texture: None,
            editor: None,
            dialog: None,
            saved_revision: 0,
            brightness: 50,
            dragging_brightness: false,
            media: crate::media_view::Media::default(),
            media_open: false,
            overlay: crate::overlay_view::Overlay::default(),
            overlay_open: false,
            overlay_preview: None,
            community: None,
        }))
    }))
}

struct Desktop {
    controller: Controller,
    texture: Option<TextureHandle>,
    editor: Option<Editor>,
    dialog: Option<Dialog>,
    saved_revision: u64,
    brightness: u64,
    dragging_brightness: bool,
    media: crate::media_view::Media,
    media_open: bool,
    overlay: crate::overlay_view::Overlay,
    overlay_open: bool,
    overlay_preview: Option<Value>,
    community: Option<crate::community_view::Community>,
}
enum DialogKind {
    Import,
    Export(String, Value),
    Duplicate(String, Value),
    Tags(String),
}
struct Dialog {
    kind: DialogKind,
    input: String,
    overwrite: bool,
}

impl eframe::App for Desktop {
    fn update(&mut self, context: &egui::Context, _: &mut eframe::Frame) {
        self.draw(context);
    }
}

impl Desktop {
    fn result(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.controller.error = Some(error);
        }
    }

    fn draw(&mut self, context: &egui::Context) {
        let minimized = context.input(|input| input.viewport().minimized.unwrap_or(false));
        self.controller.set_previews_active(!minimized);
        self.controller.poll();
        if minimized {
            context.request_repaint_after(Duration::from_secs(2));
            return;
        }
        if self.community.as_ref().is_some_and(|community| {
            community.import_revision != self.controller.community_import_revision
        }) && !self.controller.files_busy()
        {
            self.community = None;
            self.controller.close_editor_preview();
            self.texture = None;
        }
        if let Some(pixels) = self.controller.take_pixels() {
            let image = egui::ColorImage::from_rgba_unmultiplied([480, 480], &pixels);
            if let Some(texture) = &mut self.texture {
                texture.set(image, egui::TextureOptions::LINEAR);
            } else {
                self.texture =
                    Some(context.load_texture("face-preview", image, egui::TextureOptions::LINEAR));
            }
        }
        if self.saved_revision != self.controller.saved_revision {
            self.saved_revision = self.controller.saved_revision;
            self.editor = None;
            self.controller.close_editor_preview();
        }
        let modal = self.editor.is_some() || self.community.is_some();
        egui::TopBottomPanel::top("device-controls").show(context, |ui| {
            ui.add_enabled_ui(!modal, |ui| self.device_controls(ui));
        });
        egui::TopBottomPanel::bottom("application-feedback").show(context, |ui| self.feedback(ui));
        egui::SidePanel::right("preview")
            .default_width(280.0)
            .show(context, |ui| {
                ui.heading("Preview");
                if let Some(texture) = &self.texture {
                    ui.add(
                        egui::Image::new((texture.id(), egui::vec2(256.0, 256.0)))
                            .corner_radius(128),
                    );
                } else {
                    ui.spinner();
                }
                if let Some(error) = &self.controller.preview_error {
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
            });
        let actions = egui::CentralPanel::default()
            .show(context, |ui| {
                ui.add_enabled_ui(!modal, |ui| self.content(ui)).inner
            })
            .inner;
        for action in actions {
            self.action(action);
        }
        if self.editor.is_none() && self.overlay_open {
            if let Some(draft) = self.overlay.draft()
                && (self.overlay_preview.as_ref() != Some(draft)
                    || self.controller.preview_refresh_due())
            {
                let draft = draft.clone();
                let result = self.controller.overlay_preview(&draft);
                if result.is_ok() {
                    self.overlay_preview = Some(draft);
                }
                self.result(result);
            }
        } else if self.overlay_preview.take().is_some() && self.editor.is_none() {
            self.controller.close_editor_preview();
        }
        self.show_dialog(context);
        self.show_community(context);
        self.show_editor(context);
        context.request_repaint_after(
            if self.controller.applying() || self.controller.files_busy() {
                Duration::from_millis(100)
            } else {
                Duration::from_secs(2)
            },
        );
    }

    fn show_editor(&mut self, context: &egui::Context) {
        if let Some(editor) = &mut self.editor {
            let save = editor.show(
                context,
                self.controller.saving_editor(),
                self.texture.as_ref(),
            );
            let preview = editor.take_preview();
            let open = editor.open;
            if let Some(save) = save {
                let result = self.controller.save_editor(save.params, save.apply);
                self.result(result);
            }
            if let Some(face) = preview {
                let result = self.controller.editor_preview(face);
                self.result(result);
            }
            if !open {
                self.editor = None;
                self.controller.close_editor_preview();
            }
        }
    }

    fn content(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        let applying = self.controller.applying();
        let files_busy = self.controller.files_busy();
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!self.media_open && !self.overlay_open, "Faces")
                .clicked()
            {
                self.media_open = false;
                self.overlay_open = false;
            }
            if ui.selectable_label(self.media_open, "Media").clicked() {
                self.media_open = true;
                self.overlay_open = false;
            }
            if ui.selectable_label(self.overlay_open, "Overlay").clicked() {
                self.media_open = false;
                self.overlay_open = true;
            }
        });
        if self.overlay_open {
            if let Some(request) = self.overlay.show(
                ui,
                &self.controller.overlay,
                &self.controller.layouts,
                &self.controller.sensor_samples,
                self.controller.overlay_revision,
                self.controller.device_busy() || self.controller.files_busy(),
            ) {
                let result = if request.operation.starts_with("desktop.") {
                    self.controller
                        .file_operation(request.operation, request.params)
                } else {
                    self.controller
                        .device_operation(request.operation, request.params)
                };
                self.result(result);
            }
        } else if self.media_open {
            if let Some(request) = self.media.show(
                ui,
                &self.controller.media,
                &self.controller.capacity,
                self.controller.device_busy(),
            ) {
                let result = self
                    .controller
                    .device_operation(request.operation, request.params);
                self.result(result);
            }
        } else if let Some(gallery) = &mut self.controller.gallery {
            actions = view::gallery(ui, gallery, applying, files_busy);
        } else {
            ui.spinner();
            ui.label("Loading Faces…");
            if ui.button("Retry").clicked() {
                self.controller.reload();
            }
        }
        actions
    }

    fn device_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Lumi");
            ui.label(
                self.controller.status["info"]
                    .as_str()
                    .unwrap_or("Disconnected"),
            );
            for (label, operation) in [
                ("Connect", "connect"),
                ("Screen on", "screen_on"),
                ("Screen off", "screen_off"),
                ("Stop playback", "stop"),
            ] {
                if ui
                    .add_enabled(!self.controller.applying(), egui::Button::new(label))
                    .clicked()
                {
                    let result = self.controller.device_operation(operation, json!({}));
                    self.result(result);
                }
            }
        });
        ui.horizontal(|ui| {
            if !self.dragging_brightness
                && !self.controller.device_busy()
                && let Some(level) = self.controller.status["brightness"].as_u64()
            {
                self.brightness = level;
            }
            let response =
                ui.add(egui::Slider::new(&mut self.brightness, 0..=100).text("Brightness"));
            if response.drag_stopped() || response.changed() && !response.dragged() {
                let result = self.controller.set_brightness(self.brightness);
                self.result(result);
            }
            self.dragging_brightness = response.dragged();
            if !self.controller.setup_seen && ui.button("Finish setup").clicked() {
                let result = self
                    .controller
                    .file_operation("desktop.finish_setup", json!({}));
                self.result(result);
            }
        });
    }

    #[allow(clippy::cast_possible_truncation)] // Progress is clamped to 0..=1 before rendering.
    fn feedback(&self, ui: &mut egui::Ui) {
        ui.label(&self.controller.notice);
        if let Some(progress) = &self.controller.progress {
            ui.label(&progress.message);
            if progress.fraction >= 0.0 {
                ui.add(egui::ProgressBar::new(
                    progress.fraction.clamp(0.0, 1.0) as f32
                ));
            }
        }
        let last = &self.controller.status["last_applied"];
        if let Some(name) = last["name"].as_str() {
            ui.label(format!(
                "Last applied: {name} · {}",
                last["applied_at"].as_str().unwrap_or("history unavailable")
            ));
        } else {
            ui.label("Last applied: not recorded yet");
        }
        for error in [&self.controller.error, &self.controller.device_error]
            .into_iter()
            .flatten()
        {
            ui.colored_label(Color32::LIGHT_RED, error);
        }
    }

    fn action(&mut self, action: Action) {
        match action {
            Action::Apply(id, options) => {
                let result = self.controller.apply_face(&id, &options);
                self.result(result);
            }
            Action::Favorite(id, enabled) => {
                let result = self
                    .controller
                    .file_operation("desktop.favorite", json!({"id":id,"enabled":enabled}));
                self.result(result);
            }
            Action::Refresh => self.controller.reload(),
            Action::Edit(id) => {
                if let Some(row) = self
                    .controller
                    .gallery
                    .as_ref()
                    .and_then(|gallery| gallery.rows.iter().find(|row| row.id == id))
                {
                    match Editor::new(&id, &row.definition, &row.options) {
                        Ok(editor) => self.editor = Some(editor),
                        Err(error) => self.controller.error = Some(error),
                    }
                }
            }
            Action::Duplicate(id) => {
                if let Some(row) = self.row(&id) {
                    self.dialog = Some(Dialog {
                        kind: DialogKind::Duplicate(id, row.1),
                        input: format!("{} copy", row.0),
                        overwrite: false,
                    });
                }
            }
            Action::Import => {
                self.dialog = Some(Dialog {
                    kind: DialogKind::Import,
                    input: String::new(),
                    overwrite: false,
                });
            }
            Action::Export(id) => {
                if let Some(row) = self.row(&id) {
                    self.dialog = Some(Dialog {
                        kind: DialogKind::Export(id.clone(), row.1),
                        input: format!("{}.lumiface", id.split(':').nth(1).unwrap_or("face")),
                        overwrite: false,
                    });
                }
            }
            Action::Reset(id) => self.reset(&id, false),
            Action::Defaults => self.reset("builtin:default-performance", true),
            Action::Community => {
                self.community = Some(crate::community_view::Community::new(
                    self.controller.community_import_revision,
                ));
                self.texture = None;
                let result = self
                    .controller
                    .file_operation("desktop.community_refresh", json!({}));
                self.result(result);
            }
            Action::Tags(id) => {
                let input = self
                    .controller
                    .gallery
                    .as_ref()
                    .and_then(|gallery| gallery.organization["tags"][&id].as_array())
                    .map(|tags| {
                        tags.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                self.dialog = Some(Dialog {
                    kind: DialogKind::Tags(id),
                    input,
                    overwrite: false,
                });
            }
        }
    }
    fn row(&self, id: &str) -> Option<(String, Value)> {
        self.controller
            .gallery
            .as_ref()?
            .rows
            .iter()
            .find(|row| row.id == id)
            .map(|row| (row.definition.name().into(), row.options.clone()))
    }

    fn show_community(&mut self, context: &egui::Context) {
        let Some(community) = &mut self.community else {
            return;
        };
        let message = self
            .controller
            .error
            .as_deref()
            .or(self.controller.preview_error.as_deref())
            .unwrap_or(&self.controller.community_message);
        let actions = community.show(
            context,
            &self.controller.community_record,
            message,
            self.texture.as_ref(),
            self.controller.files_busy()
                || self.controller.applying()
                || self.controller.community_busy(),
            self.controller.community_importing(),
        );
        let open = community.open;
        for action in actions {
            let result = match action {
                crate::community_view::Action::Refresh => self
                    .controller
                    .file_operation("desktop.community_refresh", json!({})),
                crate::community_view::Action::Preview(id) => {
                    self.texture = None;
                    self.controller.community_preview(&id)
                }
                crate::community_view::Action::Import(id, apply) => {
                    self.controller.community_import(&id, apply)
                }
            };
            self.result(result);
        }
        if !open {
            self.community = None;
            self.texture = None;
            self.controller.close_editor_preview();
        }
    }
    fn reset(&mut self, id: &str, select: bool) {
        let result = (|| {
            let gallery = self
                .controller
                .gallery
                .as_mut()
                .ok_or("Faces are still loading.")?;
            let row = gallery
                .rows
                .iter()
                .find(|row| row.id == id)
                .ok_or("Face is unavailable.")?;
            let options = row
                .definition
                .normalized_options(None)
                .map_err(|error| error.to_string())?;
            if select {
                gallery.filter = Filter::default();
                gallery.selected = Some(id.into());
            }
            self.controller.apply_face(id, &options)
        })();
        self.result(result);
    }

    fn show_dialog(&mut self, context: &egui::Context) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let mut open = true;
        let mut submit = false;
        let (title, label) = match dialog.kind {
            DialogKind::Import => ("Import Face", "Face file path"),
            DialogKind::Export(..) => ("Export Face", "Destination file path"),
            DialogKind::Duplicate(..) => ("Duplicate Face", "Name"),
            DialogKind::Tags(..) => ("Face tags", "Comma-separated tags"),
        };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .show(context, |ui| {
                ui.label(label);
                ui.text_edit_singleline(&mut dialog.input);
                if matches!(dialog.kind, DialogKind::Export(..)) {
                    ui.checkbox(&mut dialog.overwrite, "Overwrite existing file");
                }
                submit = ui
                    .add_enabled(!self.controller.files_busy(), egui::Button::new("Confirm"))
                    .clicked();
            });
        if submit {
            let dialog = self.dialog.take().expect("open dialog");
            let (operation, params) = match dialog.kind {
                DialogKind::Import => ("desktop.import", json!({"path":dialog.input})),
                DialogKind::Export(id, options) => (
                    "desktop.export",
                    json!({"id":id,"path":dialog.input,"options":options,"overwrite":dialog.overwrite}),
                ),
                DialogKind::Duplicate(id, options) => (
                    "desktop.duplicate",
                    json!({"id":id,"name":dialog.input,"options":options}),
                ),
                DialogKind::Tags(id) => (
                    "desktop.tags",
                    json!({"id":id,"tags":dialog.input.split(',').collect::<Vec<_>>()}),
                ),
            };
            let result = self.controller.file_operation(operation, params);
            self.result(result);
        } else if !open {
            self.dialog = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_face_core::library::FaceLibrary;
    #[test]
    fn native_desktop_and_editor_draw_offline_without_starting_or_opening_a_panel() {
        let root = tempfile::tempdir().unwrap();
        let resources = Resources {
            library: FaceLibrary::embedded(root.path().join("faces")),
            config_dir: root.path().into(),
            cache_dir: root.path().join("cache"),
            socket: root.path().join("nonexistent.sock"),
        };
        let controller = Controller::start(resources, Arc::new(|| {})).unwrap();
        let mut desktop = Desktop {
            controller,
            texture: None,
            editor: None,
            dialog: None,
            saved_revision: 0,
            brightness: 50,
            dragging_brightness: false,
            media: crate::media_view::Media::default(),
            media_open: false,
            overlay: crate::overlay_view::Overlay::default(),
            overlay_open: false,
            overlay_preview: None,
            community: None,
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while desktop.controller.gallery.is_none() {
            desktop.controller.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        desktop.action(Action::Edit("builtin:telemetry".into()));
        let context = egui::Context::default();
        for _ in 0..2 {
            let _ = context.run(egui::RawInput::default(), |context| desktop.draw(context));
        }
        assert!(desktop.editor.is_some());
        desktop.media_open = true;
        let _ = context.run(egui::RawInput::default(), |context| desktop.draw(context));
        desktop.editor = None;
        desktop.media_open = false;
        desktop.overlay_open = true;
        let _ = context.run(egui::RawInput::default(), |context| desktop.draw(context));
        assert!(desktop.overlay.draft().is_some());
        assert!(!root.path().join("application.json").exists());
        assert!(!root.path().join("nonexistent.sock").exists());
    }
}
