//! Media controls return explicit requests; drawing never performs file/device I/O.
mod framing;

use crate::media_preview::Kind;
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
    framing: framing::Framing,
}
#[derive(Debug, PartialEq)]
pub struct Request {
    pub operation: &'static str,
    pub params: Value,
}
impl Media {
    pub(crate) fn load_image(
        &mut self,
        path: std::path::PathBuf,
        context: &egui::Context,
    ) -> Result<(), String> {
        self.source = path.to_str().ok_or("Image path must be UTF-8.")?.into();
        self.upload_kind = UploadKind::Image;
        self.framing.load(path, Kind::Image, context)
    }
    pub(crate) fn load_video(
        &mut self,
        path: std::path::PathBuf,
        context: &egui::Context,
    ) -> Result<(), String> {
        self.source = path.to_str().ok_or("Video path must be UTF-8.")?.into();
        self.upload_kind = UploadKind::Video;
        self.no_transcode = false;
        self.framing.load(path, Kind::Video, context)
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn accept_selection(
        &mut self,
        path: std::path::PathBuf,
        video: bool,
        expected: &str,
        context: &egui::Context,
    ) -> Result<bool, String> {
        if self.source != expected || (self.upload_kind == UploadKind::Video) != video {
            return Ok(false);
        }
        if video {
            self.load_video(path, context)?;
        } else {
            self.load_image(path, context)?;
        }
        Ok(true)
    }
    #[cfg(feature = "desktop-qualification")]
    pub(crate) fn preview_ready(&self) -> bool {
        self.framing
            .parameters(
                0,
                if self.upload_kind == UploadKind::Video {
                    Kind::Video
                } else {
                    Kind::Image
                },
            )
            .is_some()
    }

    /// Draw a media preview; decoding/sampling runs in its bounded worker.
    pub fn preview(&mut self, ui: &mut egui::Ui, overlay: Option<&egui::TextureHandle>) {
        let rect = self.framing.show(ui);
        if let Some(texture) = overlay {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            // Preview radius is bounded to 145 logical pixels.
            let radius = (rect.width() / 2.0).round() as u8;
            egui::Image::new((texture.id(), rect.size()))
                .corner_radius(radius)
                .paint_at(ui, rect);
        }
    }

    /// Draw stored playback and image upload controls without doing I/O.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        library: &Value,
        capacity: &Value,
        overlay: &Value,
        busy: bool,
    ) -> Option<Request> {
        let mut request = None;
        ui.heading("Media");
        egui::ScrollArea::vertical().id_salt("media-controls").show(ui,|ui| {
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
            let mut overlay_enabled=overlay["enabled"]==true;
            if ui.checkbox(&mut overlay_enabled,"Show live overlay").changed() {
                let mut config=overlay.clone();config["enabled"]=json!(overlay_enabled);
                request=Some(Request{operation:"apply_overlay",params:json!({"config":config,"expected":overlay})});
            }
            ui.heading("Upload media");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.upload_kind, UploadKind::Image, "Image");
                ui.selectable_value(&mut self.upload_kind, UploadKind::Video, "Video or GIF");
            });
            ui.label("File path");
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut self.source);
                if ui.button("Browse…").clicked() {
                    request=Some(Request { operation:"picker.media",params:json!({"video":self.upload_kind==UploadKind::Video,"source":self.source}) });
                }
            });
            ui.label("Direct upload filename (optional)");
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
            if self.upload_kind==UploadKind::Image {
                if ui.add_enabled(valid_path,egui::Button::new("Load image preview")).clicked() && let Err(error)=self.load_image(std::path::PathBuf::from(self.source.trim()),ui.ctx()){ui.colored_label(egui::Color32::LIGHT_RED,error);}
                let positioned=self.framing.parameters(self.rotation, Kind::Image);
                if ui.add_enabled(positioned.is_some(),egui::Button::new("Apply positioned image")).clicked()&&let Some(params)=positioned {
                    request=Some(Request{operation:"desktop.apply_positioned_image",params});
                }
            }
            if self.upload_kind == UploadKind::Video && !self.no_transcode {
                if ui.add_enabled(valid_path, egui::Button::new("Load video/GIF preview")).clicked()
                    && let Err(error) = self.load_video(std::path::PathBuf::from(self.source.trim()), ui.ctx()) {
                    ui.colored_label(egui::Color32::LIGHT_RED,error);
                }
                let positioned = self.framing.parameters(self.rotation, Kind::Video);
                if ui.add_enabled(positioned.is_some(),egui::Button::new("Apply positioned video/GIF")).clicked()
                    && let Some(params) = positioned {
                    request = Some(Request { operation:"desktop.apply_positioned_video",params });
                }
            }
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
        });
        request
    }
    fn mode(&self) -> &'static str {
        if self.image { "image" } else { "video" }
    }
}

#[cfg(all(test, feature = "desktop"))]
mod tests {
    use super::*;
    #[test]
    fn file_selection_cannot_replace_media_edited_or_switched_while_a_picker_was_open() {
        let context = egui::Context::default();
        let mut media = Media {
            source: "current draft.png".into(),
            ..Media::default()
        };
        assert!(
            !media
                .accept_selection(
                    "/does-not-exist/file.png".into(),
                    false,
                    "old draft.png",
                    &context
                )
                .unwrap()
        );
        assert!(
            !media
                .accept_selection(
                    "/does-not-exist/file.mp4".into(),
                    true,
                    "current draft.png",
                    &context
                )
                .unwrap()
        );
        assert_eq!(media.source, "current draft.png");
        assert!(media.upload_kind == UploadKind::Image);
        let root = tempfile::tempdir().unwrap();
        let image = root.path().join("public.png");
        std::fs::write(&image, include_bytes!("../../media/fixtures/rgba.png")).unwrap();
        assert!(
            media
                .accept_selection(image.clone(), false, "current draft.png", &context)
                .unwrap()
        );
        assert_eq!(media.source, image.to_str().unwrap());
    }
}
