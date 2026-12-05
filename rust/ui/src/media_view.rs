//! Media controls return explicit requests; drawing never performs file/device I/O.
use serde_json::{Value, json};

#[derive(Default, PartialEq)]
enum UploadKind {
    #[default]
    Image,
    Video,
}

#[derive(Default)]
pub struct Media {
    image: bool,
    source: String,
    name: String,
    rotation: u16,
    upload_kind: UploadKind,
    no_transcode: bool,
    no_play: bool,
    confirm_delete: Option<(String, bool)>,
}
#[derive(Debug, PartialEq)]
pub struct Request {
    pub operation: &'static str,
    pub params: Value,
}
impl Media {
    /// Draw stored playback and image upload controls without doing I/O.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        library: &Value,
        capacity: &Value,
        busy: bool,
    ) -> Option<Request> {
        let mut request = None;
        ui.heading("Media");
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                let changed = ui.selectable_value(&mut self.image, false, "Videos").changed()
                    | ui.selectable_value(&mut self.image, true, "Images").changed();
                if changed || ui.button("Refresh panel library").clicked() {
                    self.confirm_delete = None;
                    request = Some(Request { operation: "library", params: json!({"mode":self.mode()}) });
                }
            });
            for store in capacity.as_array().into_iter().flatten() {
                ui.label(format!("Storage: {:.1} MiB free of {:.1} MiB", store["free_kb"].as_f64().unwrap_or(0.0) / 1024.0,
                    store["total_kb"].as_f64().unwrap_or(0.0) / 1024.0));
            }
            egui::ScrollArea::vertical().id_salt("media-files").max_height(220.0).show(ui, |ui| {
                let visible = if library["mode"] == self.mode() { &library["files"] } else { &Value::Null };
                for name in visible.as_array().into_iter().flatten().filter_map(Value::as_str) {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        if ui.button("Play").clicked() {
                            request = Some(Request { operation: "play", params: json!({"name":name,"mode":self.mode()}) });
                        }
                        if ui.button("Delete…").clicked() { self.confirm_delete = Some((name.into(), self.image)); }
                    });
                }
                if library.is_null() || library["mode"] != self.mode() { ui.label("Refresh to read the panel library."); }
            });
            if let Some((name, image)) = self.confirm_delete.clone() {
                ui.group(|ui| {
                    ui.label(format!("Delete {name} from the panel?"));
                    ui.horizontal(|ui| {
                        if ui.button("Delete file").clicked() {
                            request = Some(Request { operation: "delete", params: json!({"names":[name],"mode":if image {"image"} else {"video"}}) });
                            self.confirm_delete = None;
                        }
                        if ui.button("Cancel").clicked() { self.confirm_delete = None; }
                    });
                });
            }
            ui.separator();
            ui.heading("Upload media");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.upload_kind, UploadKind::Image, "Image");
                ui.selectable_value(&mut self.upload_kind, UploadKind::Video, "Video or GIF");
            });
            ui.label("File path");
            ui.text_edit_singleline(&mut self.source);
            ui.label("Panel filename (optional)");
            ui.text_edit_singleline(&mut self.name);
            egui::ComboBox::from_id_salt("media-rotation").selected_text(format!("{}° clockwise", self.rotation)).show_ui(ui, |ui| {
                for angle in [0, 90, 180, 270] { ui.selectable_value(&mut self.rotation, angle, format!("{angle}°")); }
            });
            if self.upload_kind == UploadKind::Video {
                ui.checkbox(&mut self.no_transcode, "Already a panel-ready MP4");
                ui.checkbox(&mut self.no_play, "Upload without playing");
            }
            let valid_path = std::path::Path::new(self.source.trim()).is_absolute();
            if !self.source.trim().is_empty() && !valid_path { ui.label("Enter the full absolute file path."); }
            if ui.add_enabled(valid_path, egui::Button::new(if self.upload_kind == UploadKind::Video { "Upload video" } else { "Upload and play image" })).clicked() {
                request = Some(Request { operation: if self.upload_kind == UploadKind::Video { "desktop.upload_video" } else { "upload" }, params: if self.upload_kind == UploadKind::Video {
                    json!({"path":self.source.trim(),"name":if self.name.trim().is_empty() { None } else { Some(self.name.trim()) },"rotate":self.rotation,"play":!self.no_play,"no_transcode":self.no_transcode})
                } else { json!({"path":self.source.trim(),"name":if self.name.trim().is_empty() { None } else { Some(self.name.trim()) },"mode":"image","rotate":self.rotation,"play":true}) } });
            }
        });
        if busy {
            ui.spinner();
            ui.label("Working…");
        }
        request
    }
    fn mode(&self) -> &'static str {
        if self.image { "image" } else { "video" }
    }
}
