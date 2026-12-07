//! Real-window qualification; normal builds never enable or invoke capture.
use image::ImageEncoder;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
type Outcome = Arc<Mutex<Option<Result<(), String>>>>;
pub(super) struct Capture {
    output: PathBuf,
    result: Outcome,
    started: Instant,
    requested: bool,
    ready_frames: u8,
    finished: bool,
}
impl Capture {
    pub(super) fn new(output: PathBuf, result: Outcome) -> Self {
        Self {
            output,
            result,
            started: Instant::now(),
            requested: false,
            ready_frames: 0,
            finished: false,
        }
    }
    pub(super) fn tick(&mut self, context: &egui::Context, ready: bool) {
        if self.finished {
            return;
        }
        self.ready_frames = if ready {
            self.ready_frames.saturating_add(1)
        } else {
            0
        };
        let settled = self.ready_frames >= 3;
        let screenshot = context.input(|input| {
            input.events.iter().find_map(|event| {
                if let egui::Event::Screenshot { image, .. } = event {
                    Some(Arc::clone(image))
                } else {
                    None
                }
            })
        });
        if screenshot.is_some() && !settled {
            // GPU readback arrives asynchronously. If work restarted after the
            // request, discard that image and retry after several idle paints.
            self.requested = false;
        }
        if let Some(image) = screenshot.filter(|_| settled) {
            let result = (|| -> Result<(), String> {
                let [width, height] = image.size;
                if width == 0 || height == 0 || width > 4096 || height > 4096 {
                    return Err("Native screenshot exceeds geometry limits.".into());
                }
                let bytes: Vec<_> = image
                    .pixels
                    .iter()
                    .flat_map(egui::Color32::to_array)
                    .collect();
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&self.output)
                    .map_err(|error| error.to_string())?;
                image::codecs::png::PngEncoder::new(file)
                    .write_image(
                        &bytes,
                        u32::try_from(width).map_err(|error| error.to_string())?,
                        u32::try_from(height).map_err(|error| error.to_string())?,
                        image::ExtendedColorType::Rgba8,
                    )
                    .map_err(|error| error.to_string())
            })();
            self.finish(context, result);
            return;
        }
        if self.started.elapsed() > Duration::from_secs(30) {
            self.finish(context, Err("Native desktop screenshot timed out.".into()));
            return;
        }
        if !self.requested && settled && self.started.elapsed() > Duration::from_secs(2) {
            context.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.requested = true;
        }
        context.request_repaint_after(Duration::from_millis(100));
    }
    fn finish(&mut self, context: &egui::Context, result: Result<(), String>) {
        *self
            .result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
        self.finished = true;
        context.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
