//! Image preview interaction; file decoding and sampling belong to its worker.
use crate::media_preview::{Kind, MediaPreview};
use lumi_media::position::Geometry;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};
struct Loaded {
    kind: Kind,
    path: PathBuf,
    geometry: Geometry,
    fingerprint: String,
}
#[derive(Default)]
pub(super) struct Framing {
    worker: Option<MediaPreview>,
    token: u64,
    pending_path: Option<(PathBuf, Kind)>,
    loaded: Option<Loaded>,
    texture: Option<egui::TextureHandle>,
    error: Option<String>,
    drag_origin: Option<[f64; 2]>,
}
impl Framing {
    pub(super) fn load(
        &mut self,
        path: PathBuf,
        kind: Kind,
        context: &egui::Context,
    ) -> Result<(), String> {
        if self.worker.is_none() {
            let context = context.clone();
            self.worker = Some(
                MediaPreview::start(Arc::new(move || context.request_repaint()))
                    .map_err(|error| error.to_string())?,
            );
        }
        self.token = self
            .token
            .checked_add(1)
            .ok_or("Media preview identifiers exhausted.")?;
        self.worker
            .as_ref()
            .ok_or("Media preview is unavailable.")?
            .request(self.token, path.clone(), None, kind)?;
        self.pending_path = Some((path, kind));
        self.loaded = None;
        self.texture = None;
        self.error = None;
        self.drag_origin = None;
        Ok(())
    }
    fn request(&mut self) -> Result<(), String> {
        let loaded = self.loaded.as_ref().ok_or("Load media first.")?;
        self.token = self
            .token
            .checked_add(1)
            .ok_or("Media preview identifiers exhausted.")?;
        self.worker
            .as_ref()
            .ok_or("Media preview is unavailable.")?
            .request(
                self.token,
                loaded.path.clone(),
                Some(loaded.geometry.clone()),
                loaded.kind,
            )
    }
    fn poll(&mut self, context: &egui::Context) {
        let Some(frame) = self.worker.as_ref().and_then(MediaPreview::poll) else {
            return;
        };
        if frame.token != self.token {
            return;
        }
        match frame.result {
            Ok(rendered) => {
                if let Some((path, kind)) = self.pending_path.take() {
                    self.loaded = Some(Loaded {
                        kind,
                        path,
                        geometry: rendered.geometry,
                        fingerprint: rendered.fingerprint,
                    });
                } else if self
                    .loaded
                    .as_ref()
                    .is_none_or(|loaded| loaded.fingerprint != rendered.fingerprint)
                {
                    self.error = Some("Preview source changed; reload it before applying.".into());
                    return;
                }
                let image = egui::ColorImage::from_rgba_unmultiplied([480, 480], &rendered.pixels);
                if let Some(texture) = &mut self.texture {
                    texture.set(image, egui::TextureOptions::LINEAR);
                } else {
                    self.texture = Some(context.load_texture(
                        "positioned-media",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
    pub(super) fn parameters(&self, rotation: u16, kind: Kind) -> Option<Value> {
        if self.worker.as_ref().is_some_and(MediaPreview::is_busy) || self.error.is_some() {
            return None;
        }
        let loaded = self.loaded.as_ref()?;
        if loaded.kind != kind {
            return None;
        }
        Some(
            json!({"path":loaded.path,"geometry":loaded.geometry.as_value(),"rotate":rotation,"expected_source":loaded.fingerprint}),
        )
    }
    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> egui::Rect {
        self.poll(ui.ctx());
        if let Some(loaded) = &self.loaded {
            ui.label(
                loaded
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
            );
        } else {
            ui.label("Load media to position it before applying.");
        }
        let side = ui.available_width().clamp(120.0, 300.0);
        let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::drag());
        let painter = ui.painter();
        painter.circle_filled(
            rect.center(),
            side / 2.0,
            egui::Color32::from_rgb(122, 99, 255),
        );
        let screen = rect.shrink(5.0);
        painter.circle_filled(screen.center(), screen.width() / 2.0, egui::Color32::BLACK);
        if let Some(texture) = &self.texture {
            painter.image(
                texture.id(),
                screen,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        let changed = self.interact(ui, screen, &response);
        if changed && let Err(error) = self.request() {
            self.error = Some(error);
        }
        if self.worker.as_ref().is_some_and(MediaPreview::is_busy) {
            ui.spinner();
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        screen
    }
    #[allow(clippy::float_cmp)] // Exact authored-coordinate identity determines whether to enqueue another preview.
    fn interact(
        &mut self,
        ui: &mut egui::Ui,
        screen: egui::Rect,
        response: &egui::Response,
    ) -> bool {
        let mut changed = false;
        if let Some(loaded) = &mut self.loaded {
            let ratio = 480.0 / f64::from(screen.width());
            if response.drag_started() {
                self.drag_origin = Some(loaded.geometry.offset);
            }
            if response.dragged()
                && let Some(origin) = self.drag_origin
            {
                let delta = response.drag_delta();
                let next = [
                    (origin[0] + f64::from(delta.x) * ratio).clamp(-1e9, 1e9),
                    (origin[1] + f64::from(delta.y) * ratio).clamp(-1e9, 1e9),
                ];
                changed = loaded.geometry.offset != next;
                loaded.geometry.offset = next;
            }
            if response.drag_stopped() {
                self.drag_origin = None;
            }
            if response.hovered() {
                let steps = ui.input(|input| {
                    input
                        .events
                        .iter()
                        .filter_map(|event| {
                            if let egui::Event::MouseWheel { unit, delta, .. } = event {
                                Some(if *unit == egui::MouseWheelUnit::Point {
                                    f64::from(delta.y) / 120.0
                                } else {
                                    f64::from(delta.y)
                                })
                            } else {
                                None
                            }
                        })
                        .sum::<f64>()
                });
                if steps != 0.0 {
                    let cursor =
                        ui.input(|input| input.pointer.hover_pos().unwrap_or(screen.center()));
                    let cursor = [
                        f64::from(cursor.x - screen.center().x) * ratio,
                        f64::from(cursor.y - screen.center().y) * ratio,
                    ];
                    let previous = loaded.geometry.scale;
                    let next = (previous * 1.15_f64.powf(steps)).clamp(
                        0.05 * ratio,
                        100_000_000.0
                            / f64::from(loaded.geometry.source[0].max(loaded.geometry.source[1])),
                    );
                    for (index, coordinate) in cursor.into_iter().enumerate() {
                        loaded.geometry.offset[index] = (coordinate
                            - (coordinate - loaded.geometry.offset[index]) * (next / previous))
                            .clamp(-1e9, 1e9);
                    }
                    loaded.geometry.scale = next;
                    changed |= next != previous;
                    ui.input_mut(|input| {
                        input.raw_scroll_delta = egui::Vec2::ZERO;
                        input.smooth_scroll_delta = egui::Vec2::ZERO;
                    });
                }
            }
            ui.label("Drag to pan · Scroll to zoom");
            if ui.button("Fit and center").clicked() {
                loaded.geometry.scale =
                    480.0 / f64::from(loaded.geometry.source[0].max(loaded.geometry.source[1]));
                loaded.geometry.offset = [0.0, 0.0];
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draw(
        context: &egui::Context,
        framing: &mut Framing,
        events: Vec<egui::Event>,
    ) -> egui::Rect {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 500.0),
            )),
            events,
            ..Default::default()
        };
        let mut screen = egui::Rect::NOTHING;
        let _ = context.run(input, |context| {
            egui::CentralPanel::default().show(context, |ui| {
                screen = framing.show(ui);
            });
        });
        screen
    }
    fn ready(context: &egui::Context, framing: &mut Framing) -> egui::Rect {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let screen = draw(context, framing, Vec::new());
            if framing.parameters(0, Kind::Image).is_some() {
                return screen;
            }
            assert!(std::time::Instant::now() < deadline, "{:?}", framing.error);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[test]
    fn pointer_pan_and_cursor_centered_zoom_export_the_visible_geometry_without_applying() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source.png");
        std::fs::write(&path, include_bytes!("../../../media/fixtures/rgba.png")).unwrap();
        let context = egui::Context::default();
        let mut framing = Framing::default();
        framing.load(path.clone(), Kind::Image, &context).unwrap();
        let screen = ready(&context, &mut framing);
        let center = screen.center();
        let end = center + egui::vec2(24.0, 12.0);
        let modifiers = egui::Modifiers::default();
        draw(
            &context,
            &mut framing,
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                },
            ],
        );
        draw(&context, &mut framing, vec![egui::Event::PointerMoved(end)]);
        draw(
            &context,
            &mut framing,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            }],
        );
        ready(&context, &mut framing);
        let before = framing.loaded.as_ref().unwrap().geometry.clone();
        let ratio = 480.0 / f64::from(screen.width());
        assert!((before.offset[0] - 24.0 * ratio).abs() < 1e-5);
        assert!((before.offset[1] - 12.0 * ratio).abs() < 1e-5);
        let cursor = center + egui::vec2(40.0, 20.0);
        draw(
            &context,
            &mut framing,
            vec![
                egui::Event::PointerMoved(cursor),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, 1.0),
                    modifiers,
                },
            ],
        );
        ready(&context, &mut framing);
        let after = &framing.loaded.as_ref().unwrap().geometry;
        assert!((after.scale / before.scale - 1.15).abs() < 1e-9);
        for (index, pixel) in [40.0, 20.0].into_iter().enumerate() {
            let old = (pixel * ratio - before.offset[index]) / before.scale;
            let new = (pixel * ratio - after.offset[index]) / after.scale;
            assert!((old - new).abs() < 1e-9);
        }
        assert!(framing.parameters(90, Kind::Video).is_none());
        let params = framing.parameters(90, Kind::Image).unwrap();
        assert_eq!(params["path"], json!(path));
        assert_eq!(params["rotate"], 90);
        assert_eq!(params["expected_source"].as_str().unwrap().len(), 64);
        assert!(!root.path().join("control.sock").exists());
    }
}
