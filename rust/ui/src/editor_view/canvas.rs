//! Draggable authored-layer anchors. Model changes occur only on release.
use super::Editor;
use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Vec2};

pub(super) struct Drag {
    index: usize,
    origin: Pos2,
    anchor: [f64; 2],
    current: [f64; 2],
}
impl Editor {
    #[allow(clippy::cast_possible_truncation)] // Validated panel coordinates fit f32 exactly at this preview scale.
    pub(super) fn canvas(&mut self, ui: &mut egui::Ui, texture: Option<&TextureHandle>) -> Rect {
        ui.horizontal(|ui| {
            ui.label("Drag square anchors to move layers. Arrow keys move by 1 px; Shift uses the snap grid.");
            ui.label("Snap px");
            ui.add(egui::DragValue::new(&mut self.snap).range(1..=40));
        });
        let (rect, response, scale) = background(ui, texture);
        let painter = ui.painter_at(rect);
        let mut moved = None;
        for index in 0..self.anchors.len() {
            let anchor = self.anchors[index].position;
            let position = self
                .drag
                .as_ref()
                .filter(|drag| drag.index == index)
                .map_or(anchor, |drag| drag.current);
            let center = rect.min + Vec2::new(position[0] as f32, position[1] as f32) * scale;
            let handle = Rect::from_center_size(center, Vec2::splat(12.0));
            let hit = ui
                .interact(handle, response.id.with(index), Sense::click_and_drag())
                .on_hover_text(format!("Layer {}: drag anchor to reposition", index + 1));
            if hit.clicked() || hit.drag_started() {
                if !ui.input(|input| input.modifiers.command || input.modifiers.ctrl) {
                    self.selected.clear();
                }
                self.selected.insert(index);
                response.request_focus();
                self.sync_properties();
            }
            if hit.drag_started() {
                let origin = ui
                    .input(|input| input.pointer.press_origin())
                    .unwrap_or(center);
                self.drag = Some(Drag {
                    index,
                    origin,
                    anchor,
                    current: anchor,
                });
            }
            if let Some(drag) = &mut self.drag
                && drag.index == index
            {
                if let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) {
                    let delta = (pointer - drag.origin) / scale;
                    drag.current = [
                        drag.anchor[0] + f64::from(delta.x),
                        drag.anchor[1] + f64::from(delta.y),
                    ];
                }
                if hit.drag_stopped() {
                    moved = Some((index, drag.current));
                }
            }
            let fill = if self.selected.contains(&index) {
                Color32::from_rgb(246, 166, 59)
            } else {
                Color32::from_rgb(40, 94, 174)
            };
            painter.rect(
                handle,
                0.0,
                fill,
                Stroke::new(1.5_f32, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
        if let Some((index, point)) = moved {
            self.drag = None;
            let result = self.model.move_anchor(index, point[0], point[1], self.snap);
            self.edit(result);
        }
        if response.has_focus() {
            self.canvas_keys(ui);
        }
        rect
    }
    fn canvas_keys(&mut self, ui: &egui::Ui) {
        let modifiers = ui.input(|input| input.modifiers);
        if modifiers.command || modifiers.ctrl {
            if ui.input(|input| input.key_pressed(egui::Key::Z)) {
                if modifiers.shift {
                    self.model.redo();
                } else {
                    self.model.undo();
                }
                self.changed = true;
                self.sync_properties();
            }
            for (key, delta) in [(egui::Key::ArrowUp, -1), (egui::Key::ArrowDown, 1)] {
                if ui.input(|input| input.key_pressed(key))
                    && let Some(index) = self.selected.first().copied()
                {
                    match self.model.reorder(index, delta) {
                        Ok(index) => {
                            self.selected = std::collections::BTreeSet::from([index]);
                            self.changed = true;
                            self.sync_properties();
                        }
                        Err(error) => self.error = Some(error.to_string()),
                    }
                }
            }
        } else if !modifiers.alt {
            for (key, x, y) in [
                (egui::Key::ArrowLeft, -1, 0),
                (egui::Key::ArrowRight, 1, 0),
                (egui::Key::ArrowUp, 0, -1),
                (egui::Key::ArrowDown, 0, 1),
            ] {
                if ui.input(|input| input.key_pressed(key)) {
                    let step = if modifiers.shift { self.snap } else { 1 };
                    let result = self.model.nudge(
                        &self.selected.iter().copied().collect::<Vec<_>>(),
                        x * step,
                        y * step,
                    );
                    self.edit(result);
                }
            }
        }
    }
}

fn background(ui: &mut egui::Ui, texture: Option<&TextureHandle>) -> (Rect, egui::Response, f32) {
    let side = ui.available_width().clamp(16.0, 340.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    if response.clicked() {
        response.request_focus();
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::from_rgb(15, 15, 22));
    if let Some(texture) = texture {
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let scale = side / 480.0;
    for value in (40_u16..480).step_by(40) {
        let point = f32::from(value) * scale;
        let stroke = Stroke::new(0.5_f32, Color32::from_gray(65));
        painter.line_segment(
            [
                rect.min + Vec2::new(point, 0.0),
                rect.min + Vec2::new(point, side),
            ],
            stroke,
        );
        painter.line_segment(
            [
                rect.min + Vec2::new(0.0, point),
                rect.min + Vec2::new(side, point),
            ],
            stroke,
        );
    }
    (rect, response, scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_face_core::library::FaceLibrary;
    use serde_json::json;
    #[test]
    #[allow(clippy::cast_possible_truncation)] // Tiny validated test geometry.
    fn pointer_drag_commits_on_release_and_undo_restores_the_original_document() {
        let directory = tempfile::tempdir().unwrap();
        let definition = FaceLibrary::embedded(directory.path())
            .get("builtin:telemetry")
            .unwrap();
        let mut editor = Editor::new("builtin:telemetry", &definition, &json!({})).unwrap();
        let before = editor.model.document().clone();
        let anchor = editor.anchors[0].position;
        let context = egui::Context::default();
        let draw = |editor: &mut Editor, events: Vec<egui::Event>| {
            let mut rect = Rect::NOTHING;
            let modifiers = events
                .iter()
                .filter_map(|event| {
                    if let egui::Event::Key { modifiers, .. } = event {
                        Some(*modifiers)
                    } else {
                        None
                    }
                })
                .next_back()
                .unwrap_or_default();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 900.0))),
                events,
                modifiers,
                ..Default::default()
            };
            let _ = context.run(input, |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    rect = editor.canvas(ui, None);
                });
            });
            rect
        };
        let rect = draw(&mut editor, Vec::new());
        let scale = rect.width() / 480.0;
        let start = rect.min + Vec2::new(anchor[0] as f32, anchor[1] as f32) * scale;
        let end = start + Vec2::new(23.0, 31.0) * scale;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(
            &mut editor,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        draw(&mut editor, vec![egui::Event::PointerMoved(end)]);
        assert_eq!(
            editor.model.document(),
            &before,
            "Dragging must not add history per frame"
        );
        draw(&mut editor, vec![button(end, false)]);
        assert!(editor.error.is_none(), "{:?}", editor.error);
        let moved = editor.anchors[0].position;
        assert_eq!(
            moved,
            [
                ((anchor[0] + 23.0) / 10.0).round_ties_even() * 10.0,
                ((anchor[1] + 31.0) / 10.0).round_ties_even() * 10.0
            ]
        );
        draw(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            }],
        );
        assert_eq!(editor.model.document(), &before);
        assert!(
            !editor.model.can_undo(),
            "A completed drag must be one undo entry"
        );
    }
}
