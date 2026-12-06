//! Native gallery/editor integration; remaining desktop parity is tracked separately.
use crate::{
    backend::Resources,
    controller::Controller,
    editor_view::Editor,
    gallery::Filter,
    view::{self, Action},
};
#[cfg(feature = "desktop-qualification")]
mod capture;
use crate::file_picker::{Kind as PickKind, Picker, Request as PickRequest};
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
        Ok(Box::new(Desktop::new(controller)))
    }))
}

/// Capture the real native window with isolated resources and close automatically.
/// This entry point cannot start an owner and is excluded from normal builds.
/// # Errors
/// Returns window/renderer, capture, or qualification timeout failures.
#[cfg(feature = "desktop-qualification")]
pub fn run_qualification(resources: Resources, output: std::path::PathBuf) -> Result<(), String> {
    qualify(resources, output, None)
}
/// Capture an isolated positioned-image preview without starting a panel owner.
/// # Errors
/// Returns native-window, image-preview, capture or timeout errors.
#[cfg(feature = "desktop-qualification")]
pub fn run_media_qualification(
    resources: Resources,
    output: std::path::PathBuf,
    image: std::path::PathBuf,
) -> Result<(), String> {
    qualify(
        resources,
        output,
        Some((image, crate::media_preview::Kind::Image)),
    )
}
/// Capture an isolated positioned video/GIF first-frame preview.
/// # Errors
/// Returns native-window, media-preview, capture or timeout errors.
#[cfg(feature = "desktop-qualification")]
pub fn run_video_qualification(
    resources: Resources,
    output: std::path::PathBuf,
    video: std::path::PathBuf,
) -> Result<(), String> {
    qualify(
        resources,
        output,
        Some((video, crate::media_preview::Kind::Video)),
    )
}
#[cfg(feature = "desktop-qualification")]
fn qualify(
    resources: Resources,
    output: std::path::PathBuf,
    image: Option<(std::path::PathBuf, crate::media_preview::Kind)>,
) -> Result<(), String> {
    if resources.launch.is_some() {
        return Err("Desktop qualification cannot launch a panel owner.".into());
    }
    let result = Arc::new(std::sync::Mutex::new(None));
    let outcome = Arc::clone(&result);
    crate::host::launch(Box::new(move |creation| {
        let context = creation.egui_ctx.clone();
        let controller = Controller::start(resources, Arc::new(move || context.request_repaint()))
            .map_err(std::io::Error::other)?;
        let mut desktop = Desktop::new(controller);
        if let Some((image, kind)) = image {
            desktop.page = Some(Page::Media);
            match kind {
                crate::media_preview::Kind::Image => {
                    desktop.media.load_image(image, &creation.egui_ctx)
                }
                crate::media_preview::Kind::Video => {
                    desktop.media.load_video(image, &creation.egui_ctx)
                }
            }
            .map_err(std::io::Error::other)?;
        } else {
            desktop.page = Some(Page::Faces);
        }
        desktop.capture = Some(capture::Capture::new(output, outcome));
        Ok(Box::new(desktop))
    }))
    .map_err(|error| error.to_string())?;
    result
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
        .unwrap_or_else(|| Err("Window closed before a screenshot was captured.".into()))
}

struct Desktop {
    controller: Controller,
    texture: Option<TextureHandle>,
    editor: Option<Editor>,
    dialog: Option<Dialog>,
    next_dialog: u64,
    picker: Picker,
    pick_target: Option<PickTarget>,
    saved_revision: u64,
    brightness: u64,
    dragging_brightness: bool,
    media: crate::media_view::Media,
    overlay: crate::overlay_view::Overlay,
    overlay_preview: Option<Value>,
    community: Option<crate::community_view::Community>,
    page: Option<Page>,
    setup: crate::setup_view::Setup,
    setup_attempted: bool,
    #[cfg(feature = "desktop-qualification")]
    capture: Option<capture::Capture>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Faces,
    Media,
    Overlay,
    Setup,
}
enum DialogKind {
    Import,
    Export(String, Value),
    Duplicate(String, Value),
    Tags(String),
}
enum PickTarget {
    Dialog { id: u64, expected: String },
    Media { video: bool, expected: String },
}
struct Dialog {
    id: u64,
    kind: DialogKind,
    input: String,
    overwrite: bool,
}

impl eframe::App for Desktop {
    fn update(&mut self, context: &egui::Context, _: &mut eframe::Frame) {
        self.draw(context);
        #[cfg(feature = "desktop-qualification")]
        let capture_idle = !self.controller.device_busy()
            && !self.controller.files_busy()
            && !self.picker.is_busy();
        #[cfg(feature = "desktop-qualification")]
        if let Some(capture) = &mut self.capture {
            capture.tick(
                context,
                capture_idle
                    && if self.page == Some(Page::Media) {
                        self.media.preview_ready()
                    } else {
                        self.controller.gallery.is_some() && self.texture.is_some()
                    },
            );
        }
    }
}

impl Desktop {
    fn new(controller: Controller) -> Self {
        Self {
            controller,
            texture: None,
            editor: None,
            dialog: None,
            next_dialog: 0,
            picker: Picker::default(),
            pick_target: None,
            saved_revision: 0,
            brightness: 50,
            dragging_brightness: false,
            media: crate::media_view::Media::default(),
            overlay: crate::overlay_view::Overlay::default(),
            overlay_preview: None,
            community: None,
            page: None,
            setup: crate::setup_view::Setup::default(),
            setup_attempted: false,
            #[cfg(feature = "desktop-qualification")]
            capture: None,
        }
    }

    fn result(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.controller.error = Some(error);
        }
    }

    fn draw(&mut self, context: &egui::Context) {
        let minimized = context.input(|input| input.viewport().minimized.unwrap_or(false));
        self.controller.set_previews_active(!minimized);
        self.controller.poll();
        self.poll_picker(context);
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
                if self.page == Some(Page::Media) && !modal {
                    let enabled = !self.controller.files_busy() && !self.controller.device_busy();
                    let overlay = if self.controller.overlay["enabled"] == true {
                        self.texture.as_ref()
                    } else {
                        None
                    };
                    ui.add_enabled_ui(enabled, |ui| self.media.preview(ui, overlay));
                } else if let Some(texture) = &self.texture {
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
        self.schedule_live_preview();
        self.show_dialog(context);
        self.show_community(context);
        self.show_editor(context);
        self.remember_setup();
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

    fn remember_setup(&mut self) {
        if self.page == Some(Page::Faces)
            && self.controller.gallery.is_some()
            && !self.controller.setup_seen
            && !self.setup_attempted
            && !self.controller.files_busy()
        {
            let result = self
                .controller
                .file_operation("desktop.finish_setup", json!({}));
            self.setup_attempted = result.is_ok();
            self.result(result);
        }
    }

    fn content(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        let applying = self.controller.applying();
        let files_busy = self.controller.files_busy();
        if self.page.is_none() && self.controller.gallery.is_some() {
            self.page = Some(if self.controller.setup_seen {
                Page::Faces
            } else {
                Page::Setup
            });
        }
        ui.horizontal(|ui| {
            for (page, label) in [
                (Page::Faces, "Faces"),
                (Page::Media, "Media"),
                (Page::Overlay, "Overlay"),
                (Page::Setup, "Setup"),
            ] {
                if ui
                    .selectable_label(self.page == Some(page), label)
                    .clicked()
                {
                    self.page = Some(page);
                    if page == Page::Faces {
                        self.setup_attempted = false;
                    }
                }
            }
        });
        if self.page == Some(Page::Setup) {
            for action in self.setup.show(
                ui,
                &self.controller.setup_report,
                &self.controller.status,
                files_busy,
                self.controller.device_busy(),
            ) {
                match action {
                    crate::setup_view::Action::Refresh => {
                        let result = self
                            .controller
                            .file_operation("desktop.diagnostics", json!({}));
                        self.result(result);
                    }
                    crate::setup_view::Action::Reconnect => {
                        let result = self.controller.device_operation("connect", json!({}));
                        self.result(result);
                    }
                    crate::setup_view::Action::Faces => {
                        self.page = Some(Page::Faces);
                        self.setup_attempted = false;
                    }
                }
            }
        } else if self.page == Some(Page::Overlay) {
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
        } else if self.page == Some(Page::Media) {
            self.media_content(ui);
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

    fn media_content(&mut self, ui: &mut egui::Ui) {
        if let Some(request) = self.media.show(
            ui,
            &self.controller.media,
            &self.controller.capacity,
            &self.controller.overlay,
            self.controller.device_busy() || self.controller.files_busy() || self.picker.is_busy(),
        ) {
            let result = if request.operation == "picker.media" {
                let video = request.params["video"].as_bool().unwrap_or(false);
                let expected = request.params["source"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                self.start_picker(
                    if video {
                        PickKind::Video
                    } else {
                        PickKind::Image
                    },
                    expected.clone(),
                    PickTarget::Media { video, expected },
                    ui.ctx(),
                )
            } else if request.operation.starts_with("desktop.") {
                self.controller
                    .file_operation(request.operation, request.params)
            } else {
                self.controller
                    .device_operation(request.operation, request.params)
            };
            self.result(result);
        }
    }

    fn schedule_live_preview(&mut self) {
        if self.editor.is_some() || self.community.is_some() {
            self.overlay_preview = None;
        } else {
            let live = if self.page == Some(Page::Overlay) {
                self.overlay.draft().cloned()
            } else if self.page == Some(Page::Media) && self.controller.overlay["enabled"] == true {
                Some(self.controller.overlay.clone())
            } else {
                None
            };
            if let Some(config) = live {
                if self.overlay_preview.as_ref() != Some(&config)
                    || self.controller.preview_refresh_due()
                {
                    if self.overlay_preview.as_ref() != Some(&config) {
                        self.texture = None;
                    }
                    let result = self.controller.overlay_preview(&config);
                    if result.is_ok() {
                        self.overlay_preview = Some(config);
                    }
                    self.result(result);
                }
            } else if self.overlay_preview.take().is_some() {
                self.controller.close_editor_preview();
            }
        }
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
                    self.open_dialog(DialogKind::Duplicate(id, row.1), format!("{} copy", row.0));
                }
            }
            Action::Import => {
                self.open_dialog(DialogKind::Import, String::new());
            }
            Action::Export(id) => {
                if let Some(row) = self.row(&id) {
                    let name = format!("{}.lumiface", id.split(':').nth(1).unwrap_or("face"));
                    self.open_dialog(DialogKind::Export(id, row.1), name);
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
                self.open_dialog(DialogKind::Tags(id), input);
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

    fn open_dialog(&mut self, kind: DialogKind, input: String) {
        let Some(id) = self.next_dialog.checked_add(1) else {
            self.controller.error = Some("Dialog identifiers exhausted.".into());
            return;
        };
        self.next_dialog = id;
        self.dialog = Some(Dialog {
            id,
            kind,
            input,
            overwrite: false,
        });
    }
    fn start_picker(
        &mut self,
        kind: PickKind,
        initial: String,
        target: PickTarget,
        context: &egui::Context,
    ) -> Result<(), String> {
        let context = context.clone();
        self.picker.request(
            PickRequest { kind, initial },
            Arc::new(move || context.request_repaint()),
        )?;
        self.pick_target = Some(target);
        Ok(())
    }
    fn poll_picker(&mut self, context: &egui::Context) {
        let Some(result) = self.picker.poll() else {
            return;
        };
        let target = self.pick_target.take();
        match result {
            Ok(Some(path)) => {
                let result = self.accept_picker(target, path, context);
                self.result(result);
            }
            Ok(None) => {}
            Err(error) => self.controller.error = Some(error),
        }
    }
    fn accept_picker(
        &mut self,
        target: Option<PickTarget>,
        path: std::path::PathBuf,
        context: &egui::Context,
    ) -> Result<(), String> {
        match target {
            Some(PickTarget::Dialog { id, expected }) => {
                if let Some(dialog) = &mut self.dialog
                    && dialog.id == id
                    && dialog.input == expected
                {
                    dialog.input = path
                        .into_os_string()
                        .into_string()
                        .map_err(|_| "Choose a file with a UTF-8 filename.")?;
                }
            }
            Some(PickTarget::Media { video, expected }) if self.page == Some(Page::Media) => {
                self.media
                    .accept_selection(path, video, &expected, context)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn show_dialog(&mut self, context: &egui::Context) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let mut open = true;
        let mut submit = false;
        let mut browse = false;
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
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut dialog.input);
                    if matches!(dialog.kind, DialogKind::Import | DialogKind::Export(..)) {
                        browse = ui
                            .add_enabled(!self.picker.is_busy(), egui::Button::new("Browse…"))
                            .clicked();
                    }
                });
                if matches!(dialog.kind, DialogKind::Export(..)) {
                    ui.checkbox(&mut dialog.overwrite, "Overwrite existing file");
                }
                submit = ui
                    .add_enabled(
                        !self.controller.files_busy() && !self.picker.is_busy(),
                        egui::Button::new("Confirm"),
                    )
                    .clicked();
            });
        if !open {
            self.dialog = None;
        } else if browse {
            let kind = if matches!(dialog.kind, DialogKind::Export(..)) {
                PickKind::SaveFace
            } else {
                PickKind::OpenFace
            };
            let initial = dialog.input.clone();
            let target = PickTarget::Dialog {
                id: dialog.id,
                expected: initial.clone(),
            };
            let result = self.start_picker(kind, initial, target, context);
            self.result(result);
        } else if submit {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_face_core::library::FaceLibrary;
    #[test]
    fn picker_results_do_not_import_export_or_overwrite_closed_or_edited_dialogs() {
        let root = tempfile::tempdir().unwrap();
        let resources = Resources {
            library: FaceLibrary::embedded(root.path().join("faces")),
            config_dir: root.path().into(),
            cache_dir: root.path().join("cache"),
            socket: root.path().join("unused.sock"),
            launch: None,
        };
        let mut desktop = Desktop::new(Controller::start(resources, Arc::new(|| {})).unwrap());
        let context = egui::Context::default();
        desktop.open_dialog(DialogKind::Import, String::new());
        let first = desktop.dialog.as_ref().unwrap().id;
        let chosen = root.path().join("picked.lumiface");
        desktop
            .accept_picker(
                Some(PickTarget::Dialog {
                    id: first,
                    expected: String::new(),
                }),
                chosen.clone(),
                &context,
            )
            .unwrap();
        assert_eq!(
            desktop.dialog.as_ref().unwrap().input,
            chosen.to_str().unwrap()
        );
        assert!(!chosen.exists());
        assert!(!root.path().join("application.json").exists());
        assert!(!root.path().join("unused.sock").exists());
        desktop.open_dialog(DialogKind::Tags("user:example".into()), "new draft".into());
        desktop
            .accept_picker(
                Some(PickTarget::Dialog {
                    id: first,
                    expected: String::new(),
                }),
                chosen.clone(),
                &context,
            )
            .unwrap();
        assert_eq!(desktop.dialog.as_ref().unwrap().input, "new draft");
        desktop.open_dialog(
            DialogKind::Export("builtin:telemetry".into(), json!({})),
            "draft.lumiface".into(),
        );
        let current = desktop.dialog.as_ref().unwrap().id;
        desktop.dialog.as_mut().unwrap().input = "manually edited.lumiface".into();
        desktop
            .accept_picker(
                Some(PickTarget::Dialog {
                    id: current,
                    expected: "draft.lumiface".into(),
                }),
                chosen.clone(),
                &context,
            )
            .unwrap();
        assert_eq!(
            desktop.dialog.as_ref().unwrap().input,
            "manually edited.lumiface"
        );
        assert!(!desktop.dialog.as_ref().unwrap().overwrite);
        desktop.dialog = None;
        desktop
            .accept_picker(
                Some(PickTarget::Dialog {
                    id: current,
                    expected: "manually edited.lumiface".into(),
                }),
                chosen,
                &context,
            )
            .unwrap();
        assert!(desktop.dialog.is_none());
    }

    #[test]
    fn native_desktop_and_editor_draw_offline_without_starting_or_opening_a_panel() {
        let root = tempfile::tempdir().unwrap();
        let resources = Resources {
            library: FaceLibrary::embedded(root.path().join("faces")),
            config_dir: root.path().into(),
            cache_dir: root.path().join("cache"),
            socket: root.path().join("nonexistent.sock"),
            launch: None,
        };
        let controller = Controller::start(resources, Arc::new(|| {})).unwrap();
        let mut desktop = Desktop::new(controller);
        desktop.controller.setup_report = json!({"schema_version":1,"ok":true,"checks":[]});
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
        desktop.page = Some(Page::Media);
        let _ = context.run(egui::RawInput::default(), |context| desktop.draw(context));
        desktop.editor = None;
        desktop.page = Some(Page::Overlay);
        let _ = context.run(egui::RawInput::default(), |context| desktop.draw(context));
        assert!(desktop.overlay.draft().is_some());
        assert!(!root.path().join("application.json").exists());
        assert!(!root.path().join("nonexistent.sock").exists());
    }

    #[test]
    fn first_run_opens_setup_and_visiting_faces_persists_the_preference_without_applying() {
        let root = tempfile::tempdir().unwrap();
        let resources = Resources {
            library: FaceLibrary::embedded(root.path().join("faces")),
            config_dir: root.path().into(),
            cache_dir: root.path().join("cache"),
            socket: root.path().join("missing.sock"),
            launch: None,
        };
        let mut desktop =
            Desktop::new(Controller::start(resources.clone(), Arc::new(|| {})).unwrap());
        desktop.controller.setup_report = json!({"schema_version":1,"ok":true,"checks":[]});
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while desktop.controller.gallery.is_none() {
            desktop.controller.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |context| desktop.draw(context));
        assert!(desktop.page == Some(Page::Setup));
        desktop.page = Some(Page::Faces);
        while !desktop.controller.setup_seen || desktop.controller.files_busy() {
            let _ = context.run(egui::RawInput::default(), |context| desktop.draw(context));
            assert!(
                std::time::Instant::now() < deadline,
                "{:?}",
                desktop.controller.error
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            lumi_settings::desktop::DesktopStore::new(root.path().join("gui.json"))
                .setup_seen()
                .unwrap()
        );
        assert!(!root.path().join("application.json").exists());
        assert!(!resources.socket.exists());
        drop(desktop);
        let mut reopened = Desktop::new(Controller::start(resources, Arc::new(|| {})).unwrap());
        while reopened.controller.gallery.is_none() {
            reopened.controller.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = context.run(egui::RawInput::default(), |context| reopened.draw(context));
        assert!(reopened.page == Some(Page::Faces));
        assert!(reopened.controller.setup_report.is_null());
    }
}
