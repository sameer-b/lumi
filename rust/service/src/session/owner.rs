//! Service owner integrating persistence, stored media, and live Face rendering.

use super::{ConnectionState, PanelPower, PanelSessionCore};
use crate::{ProgressSender, Request, server::OperationExecutor};
use chrono::Local;
use lumi_device::{Capacity, OverlayProfile, OverlayTiming, OverlayTransfer, PanelIo, RevCPanel};
use lumi_face_core::{FaceDocument, editor::FaceEditor, library::FaceLibrary};
use lumi_protocol::EncodedOverlay;
use lumi_renderer::{
    RenderAssets,
    live::{LiveError, LiveFace},
    refresh::FrameOutcome,
};
use lumi_sensors::runtime::{HubHandle, HubRuntime};
use lumi_settings::{overlay::OverlayStore, state::StateStore};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub trait PanelBackend: PanelPower {
    /// Play a stored media path, optionally stopping the decoder first.
    ///
    /// # Errors
    /// Returns a panel transport error.
    fn play(&mut self, path: &str, image: bool, stop_first: bool) -> io::Result<bool>;
    /// Stop the decoder and confirm its acknowledgment.
    ///
    /// # Errors
    /// Returns a panel transport error.
    fn stop(&mut self) -> io::Result<bool>;
    /// Read the panel's directory listing.
    ///
    /// # Errors
    /// Returns a panel transport error.
    fn list(&mut self, path: &str) -> io::Result<(Vec<String>, Vec<String>)>;
    /// Read storage counters.
    ///
    /// # Errors
    /// Returns a panel transport error.
    fn capacity(&mut self) -> io::Result<Vec<Capacity>>;
    /// Delete a stored path; this firmware does not acknowledge deletion.
    ///
    /// # Errors
    /// Returns a panel transport error.
    fn delete(&mut self, path: &str) -> io::Result<()>;
    /// Establish/refresh the persistent overlay.
    ///
    /// # Errors
    /// Returns a panel transport error.
    fn overlay(
        &mut self,
        frame: &EncodedOverlay,
        timing: OverlayTiming,
    ) -> io::Result<OverlayTransfer>;
    /// Hide the persistent overlay using the firmware-safe nonempty mask.
    ///
    /// # Errors
    /// Returns a panel transport error.
    fn clear_overlay(&mut self) -> io::Result<()>;
    /// Show an already oriented full-panel BGRA image.
    ///
    /// # Errors
    /// Returns a transport error.
    fn bitmap(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Stream prepared media using the panel create/upload/play protocol.
    ///
    /// # Errors
    /// Returns transport or input-read errors.
    fn upload(
        &mut self,
        plan: UploadPlan<'_>,
        input: &mut dyn Read,
        progress: &mut dyn FnMut(&str, f64),
    ) -> io::Result<Option<String>>;
}

#[derive(Clone, Copy)]
pub struct UploadPlan<'a> {
    pub destination: &'a str,
    pub size: u64,
    pub play: bool,
    pub image: bool,
}

pub struct SessionResources {
    pub state: StateStore,
    pub overlay: OverlayStore,
    pub library: FaceLibrary,
    pub media_dir: PathBuf,
    pub layout_dir: PathBuf,
    pub idle_image: Option<(String, u16)>,
}

impl<T: PanelIo> PanelBackend for RevCPanel<T> {
    fn play(&mut self, path: &str, image: bool, stop_first: bool) -> io::Result<bool> {
        if image {
            self.play_image(path, stop_first)
        } else {
            self.play_video(path, stop_first)
        }
    }
    fn stop(&mut self) -> io::Result<bool> {
        self.stop_media(20)
    }
    fn list(&mut self, path: &str) -> io::Result<(Vec<String>, Vec<String>)> {
        self.list_directory(path)
    }
    fn capacity(&mut self) -> io::Result<Vec<Capacity>> {
        RevCPanel::capacity(self)
    }
    fn delete(&mut self, path: &str) -> io::Result<()> {
        self.delete_file(path)
    }
    fn overlay(
        &mut self,
        frame: &EncodedOverlay,
        timing: OverlayTiming,
    ) -> io::Result<OverlayTransfer> {
        self.push_overlay_with_timing(frame, timing)
    }
    fn clear_overlay(&mut self) -> io::Result<()> {
        RevCPanel::clear_overlay(self)
    }
    fn bitmap(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.display_full_bgra(bytes)
    }
    fn upload(
        &mut self,
        plan: UploadPlan<'_>,
        input: &mut dyn Read,
        progress: &mut dyn FnMut(&str, f64),
    ) -> io::Result<Option<String>> {
        RevCPanel::upload(
            self,
            plan.destination,
            plan.size,
            input,
            plan.play,
            plan.image,
            progress,
        )
    }
}

enum OwnerError {
    Message(String),
    Rejected(String),
    Transport(io::Error),
}
type Result<T> = std::result::Result<T, OwnerError>;

impl std::fmt::Display for OwnerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Message(message) | Self::Rejected(message) => formatter.write_str(message),
            Self::Transport(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}

impl From<io::Error> for OwnerError {
    fn from(error: io::Error) -> Self {
        Self::Transport(error)
    }
}
impl From<lumi_settings::SettingsError> for OwnerError {
    fn from(error: lumi_settings::SettingsError) -> Self {
        Self::Message(error.to_string())
    }
}
impl From<lumi_face_core::FaceError> for OwnerError {
    fn from(error: lumi_face_core::FaceError) -> Self {
        Self::Message(error.to_string())
    }
}
impl From<LiveError> for OwnerError {
    fn from(error: LiveError) -> Self {
        match error {
            LiveError::Transport(error) => Self::Transport(error),
            error => Self::Message(error.to_string()),
        }
    }
}

/// Not yet installable: upload/conversion, local images, legacy layouts and
/// diagnostics still need their remaining adapters before production cutover.
pub struct OwnerSession<P: PanelBackend, F> {
    core: PanelSessionCore<P>,
    factory: F,
    state: StateStore,
    overlay: OverlayStore,
    library: FaceLibrary,
    hub: HubRuntime,
    live: Option<LiveFace>,
    face_id: Option<String>,
    playing: Option<String>,
    next_frame: Option<Instant>,
    size: String,
    timing: OverlayTiming,
    last_profile: Option<OverlayProfile>,
    media_dir: PathBuf,
    layout_dir: PathBuf,
    idle_image: Option<(String, u16)>,
    uploads: VecDeque<UploadCache>,
}

#[derive(Clone, PartialEq, Eq)]
struct UploadKey {
    digest: [u8; 32],
    image: bool,
    rotate: u16,
    name: Option<String>,
}
#[derive(Clone)]
struct UploadCache {
    key: UploadKey,
    destination: String,
}

impl<P, F> OwnerSession<P, F>
where
    P: PanelBackend,
    F: FnMut(u8) -> io::Result<P>,
{
    #[must_use]
    pub fn new(
        factory: F,
        resources: SessionResources,
        hub: HubRuntime,
        size: &str,
        dimensions: (u16, u16),
    ) -> Self {
        let SessionResources {
            state,
            overlay,
            library,
            media_dir,
            layout_dir,
            idle_image,
        } = resources;
        Self {
            core: PanelSessionCore::new(state.clone(), dimensions.0, dimensions.1),
            factory,
            state,
            overlay,
            library,
            hub,
            size: size.into(),
            live: None,
            face_id: None,
            playing: None,
            next_frame: None,
            timing: OverlayTiming::Conservative,
            last_profile: None,
            media_dir,
            layout_dir,
            idle_image,
            uploads: VecDeque::new(),
        }
    }

    #[must_use]
    pub fn sensor_handle(&self) -> HubHandle {
        self.hub.handle()
    }

    fn status(&mut self) -> Result<Value> {
        let mut status = self.core.status().map_err(OwnerError::Message)?;
        status["face_id"] = json!(self.face_id);
        status["playing"] = json!(self.playing);
        Ok(status)
    }

    fn deactivate(&mut self) {
        let _ = self.hub.activate(Vec::<String>::new(), None);
        self.live = None;
        self.face_id = None;
        self.next_frame = None;
    }

    fn lost(&mut self, error: &str) {
        self.deactivate();
        self.playing = None;
        self.uploads.clear();
        self.core.lost(error, Instant::now());
    }

    fn prepare_overlay(&self, config: &Value) -> Result<Option<LiveFace>> {
        if config["enabled"] == false {
            return Ok(None);
        }
        if config["layout"] != "face" {
            let compiled = lumi_renderer::layouts::resolve(config, &self.layout_dir)
                .map_err(OwnerError::Message)?;
            let assets = RenderAssets::with_system_default(BTreeMap::new())
                .map_err(|error| OwnerError::Message(error.to_string()))?;
            return Ok(Some(LiveFace::legacy(compiled, assets)?));
        }
        if self.size != "2.1\"" || self.core.dimensions != (480, 480) {
            return Err(OwnerError::Message(
                "Faces currently support the 2.1-inch round 480×480 panel only.".into(),
            ));
        }
        let definition = FaceDocument::from_value(config["face"]["definition"].clone())?;
        let options = &config["face"]["options"];
        let compiled = definition.compile(Some(options))?;
        let explicit_interval = options.get("update_interval").is_some()
            || definition.as_value()["defaults"]
                .get("update_interval")
                .is_some();
        let interval = explicit_interval.then_some(compiled.interval_seconds);
        let assets = RenderAssets::with_system_default(self.library.render_assets(&definition)?)
            .map_err(|error| OwnerError::Message(error.to_string()))?;
        Ok(Some(LiveFace::new(compiled, assets, interval)?))
    }

    fn restore_overlay(&mut self, config: &Value, prepared: Option<LiveFace>) {
        self.live = prepared;
        self.face_id = if config["enabled"] == true && config["layout"] == "face" {
            config["face"]["id"].as_str().map(str::to_owned)
        } else {
            None
        };
        self.timing = if config["transfer_mode"] != "conservative" && self.size == "2.1\"" {
            OverlayTiming::Rom89TwoInch
        } else {
            OverlayTiming::Conservative
        };
        self.next_frame = self
            .live
            .as_ref()
            .map(|_| Instant::now() + Duration::from_secs(2));
        if self.live.is_none() {
            let _ = self.hub.activate(Vec::<String>::new(), None);
        }
    }

    fn connect(&mut self) -> Result<Value> {
        if self.core.panel.is_some() || self.core.state == ConnectionState::PoweredOff {
            return self.status();
        }
        if self
            .core
            .next_connect
            .is_some_and(|deadline| Instant::now() < deadline)
        {
            return Err(OwnerError::Message(self.core.error.clone()));
        }
        let setup = (|| {
            self.uploads.clear();
            let config = self.overlay.read()?.value;
            let prepared = self.prepare_overlay(&config)?;
            self.core
                .connect(Instant::now(), &mut self.factory)
                .map_err(OwnerError::Message)?;
            let last = self.state.playback()?.value;
            let local_image = last["path"]
                .as_str()
                .filter(|path| last["kind"] == "image" && Path::new(path).is_file())
                .map(|path| {
                    (
                        path.to_owned(),
                        last["rotate"]
                            .as_u64()
                            .and_then(|value| u16::try_from(value).ok())
                            .unwrap_or(0),
                    )
                })
                .or_else(|| self.idle_image.clone());
            if let Some(path) = last["device_name"].as_str() {
                if self.panel()?.play(path, last["kind"] == "image", false)? {
                    self.playing = Some(path.into());
                }
            } else if let Some((path, rotate)) = local_image {
                let source = super::media_files::input(&path).map_err(file_error)?;
                let (width, height) = self.core.dimensions;
                let bytes = lumi_media::images::full_panel_bgra(
                    source,
                    rotate,
                    width,
                    height,
                    (width, height) == (480, 1920),
                )
                .map_err(file_error)?;
                self.panel()?.bitmap(&bytes)?;
            }
            self.restore_overlay(&config, prepared);
            self.status()
        })();
        if let Err(error) = &setup {
            let message = match error {
                OwnerError::Message(message) | OwnerError::Rejected(message) => message.clone(),
                OwnerError::Transport(error) => error.to_string(),
            };
            self.lost(&message);
        }
        setup
    }

    fn panel(&mut self) -> Result<&mut P> {
        self.core.panel_mut().map_err(OwnerError::Message)
    }

    fn ensure(&mut self) -> Result<()> {
        self.connect()?;
        self.panel()?;
        Ok(())
    }

    fn record(&mut self, kind: &str, name: &str, id: Option<&str>) {
        match self.state.record_application(kind, name, id) {
            Ok(()) => self.core.activity_error.clear(),
            Err(error) => self.core.activity_error = error.to_string().chars().take(320).collect(),
        }
    }

    fn send_live(&mut self, live: &mut LiveFace, timing: OverlayTiming) -> Result<FrameOutcome> {
        let panel = self
            .core
            .panel
            .as_mut()
            .ok_or_else(|| OwnerError::Message("Panel is not connected.".into()))?;
        let mut profile = None;
        let result = live.tick(&self.hub, Local::now().naive_local(), |frame| {
            profile = Some(panel.overlay(frame, timing)?.profile);
            Ok(())
        })?;
        if let Some(profile) = profile {
            self.last_profile = Some(profile);
        }
        Ok(result)
    }

    fn face_selection(
        &self,
        id: &str,
        options: Option<&Value>,
    ) -> Result<(Value, Value, FaceDocument, LiveFace)> {
        let definition = self.library.get(id)?;
        let old = self.overlay.read()?.value;
        let previous = old
            .get("face_options")
            .and_then(Value::as_object)
            .and_then(|options| options.get(id));
        let chosen =
            definition.normalized_options(options.filter(|value| !value.is_null()).or(previous))?;
        let requested = chosen.clone();
        let mut raw = definition.as_value().clone();
        if ["backing_enabled", "backing_color", "backing_opacity"]
            .iter()
            .any(|field| chosen.get(*field).is_some())
        {
            raw["schema_version"] = json!(definition.schema_version().max(4));
        }
        let definition = FaceDocument::from_value(raw)?;
        let bake = [
            "font_family",
            "font_style",
            "time_format",
            "update_interval",
            "backing_shape_enabled",
            "backing_padding",
            "backing_radius",
            "backing_border_color",
            "backing_border_width",
        ]
        .iter()
        .any(|field| chosen.get(*field).is_some());
        let (definition, active_options) = if bake {
            let editor = FaceEditor::new(&definition, Some(&chosen), Some(id))?;
            let definition = FaceDocument::from_value(editor.document().clone())?;
            let active = definition.normalized_options(None)?;
            (definition, active)
        } else {
            (definition, chosen)
        };
        let mut candidate = old.clone();
        candidate["enabled"] = json!(true);
        candidate["layout"] = json!("face");
        candidate["face"] =
            json!({"id":id,"definition":definition.as_value(),"options":active_options});
        let mut saved = candidate
            .get("face_options")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        saved.insert(id.into(), requested);
        candidate["face_options"] = Value::Object(saved);
        let mut live = self
            .prepare_overlay(&candidate)?
            .ok_or_else(|| OwnerError::Message("Face renderer is unavailable.".into()))?;
        live.check_budget()?;
        Ok((old, candidate, definition, live))
    }

    fn apply_face(&mut self, id: &str, options: Option<&Value>) -> Result<Value> {
        let (old, candidate, definition, mut live) = self.face_selection(id, options)?;
        if self.core.panel.is_none() {
            self.overlay.save_face_selection(&candidate, id)?;
            return self.status();
        }
        let old_timing = self.timing;
        let timing = if candidate["transfer_mode"] != "conservative" && self.size == "2.1\"" {
            OverlayTiming::Rom89TwoInch
        } else {
            OverlayTiming::Conservative
        };
        let attempt = (|| {
            if self.send_live(&mut live, timing)? != FrameOutcome::Sent {
                return Err(OwnerError::Message(
                    "Face frame could not be sent; see the service log.".into(),
                ));
            }
            self.overlay.save_face_selection(&candidate, id)?;
            Ok(())
        })();
        if let Err(error) = attempt {
            if matches!(error, OwnerError::Transport(_)) {
                return Err(error);
            }
            let message = match error {
                OwnerError::Message(message) | OwnerError::Rejected(message) => message,
                OwnerError::Transport(error) => return Err(OwnerError::Transport(error)),
            };
            let recovered = (|| {
                if old["enabled"] == true {
                    let mut previous = match self.live.take() {
                        Some(live) => live,
                        None => self.prepare_overlay(&old)?.ok_or_else(|| {
                            OwnerError::Message("Previous renderer is unavailable.".into())
                        })?,
                    };
                    previous.reset();
                    if self.send_live(&mut previous, old_timing)? != FrameOutcome::Sent {
                        return Err(OwnerError::Message(
                            "Previous overlay could not be sent.".into(),
                        ));
                    }
                    self.live = Some(previous);
                } else {
                    self.panel()?.clear_overlay()?;
                    self.deactivate();
                }
                self.overlay.save_face_selection(&old, id)?;
                self.next_frame = self.live.as_ref().map(|live| {
                    Instant::now()
                        + live
                            .interval(Local::now().naive_local())
                            .max(Duration::from_millis(100))
                });
                Ok(())
            })();
            return match recovered {
                Ok(()) => Err(OwnerError::Message(format!(
                    "Face change failed ({message}); previous overlay restored."
                ))),
                Err(OwnerError::Transport(error)) => Err(OwnerError::Transport(error)),
                Err(OwnerError::Message(recovery) | OwnerError::Rejected(recovery)) => {
                    Err(OwnerError::Message(format!(
                        "Face change failed ({message}); recovery also failed ({recovery}). Check the service log."
                    )))
                }
            };
        }
        self.timing = timing;
        self.face_id = Some(id.into());
        self.next_frame = Some(
            Instant::now()
                + live
                    .interval(Local::now().naive_local())
                    .max(Duration::from_millis(100)),
        );
        self.live = Some(live);
        self.record("face", definition.name(), Some(id));
        self.status()
    }

    fn play(&mut self, path: &str, image: bool) -> Result<Value> {
        self.ensure()?;
        if !self.panel()?.play(path, image, true)? {
            return Err(OwnerError::Rejected(
                "Panel did not confirm playback.".into(),
            ));
        }
        self.state.save_playback(&json!({"kind":if image {"image"} else {"video"},"path":path,"device_name":path,"rotate":0}))?;
        self.playing = Some(path.into());
        let config = self.overlay.read()?.value;
        let live = self.prepare_overlay(&config)?;
        self.restore_overlay(&config, live);
        self.record(
            if image { "img" } else { "video" },
            path.rsplit('/').next().unwrap_or(path),
            Some(path),
        );
        self.status()
    }

    fn library(&mut self, image: bool, requested: Option<&str>) -> Result<Value> {
        self.ensure()?;
        let directory = if image {
            "/mnt/SDCARD/img"
        } else {
            "/mnt/SDCARD/video"
        };
        let (mut directories, mut files) = self.panel()?.list(requested.unwrap_or(directory))?;
        if requested.is_none() {
            directories.clear();
            if !image {
                let uploads = self.state.uploads()?.value;
                for upload in uploads
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    if upload.starts_with("/mnt/SDCARD/video/") {
                        let base = upload.rsplit('/').next().unwrap_or(upload).to_owned();
                        if !files.contains(&base) {
                            files.push(base);
                        }
                    }
                }
            }
        }
        let capacity = capacities(self.panel()?.capacity()?);
        Ok(json!({"files":files,"directories":directories,"capacity":capacity}))
    }

    fn set_brightness(&mut self, value: Option<&Value>) -> Result<Value> {
        let level = value
            .and_then(Value::as_u64)
            .filter(|level| *level <= 100)
            .ok_or_else(|| {
                OwnerError::Message("Brightness must be an integer between 0 and 100.".into())
            })?;
        self.ensure()?;
        self.panel()?.brightness(
            u8::try_from(level).map_err(|_| OwnerError::Message("Invalid brightness.".into()))?,
        )?;
        self.state.save_brightness(&json!(level))?;
        self.status()
    }

    fn show_image(&mut self, path: &str, rotate: u16) -> Result<Value> {
        self.ensure()?;
        let _ = self.panel()?.stop()?;
        let source = super::media_files::input(path).map_err(file_error)?;
        let (width, height) = self.core.dimensions;
        let bytes = lumi_media::images::full_panel_bgra(
            source,
            rotate,
            width,
            height,
            (width, height) == (480, 1920),
        )
        .map_err(file_error)?;
        self.panel()?.bitmap(&bytes)?;
        self.state.save_playback(
            &json!({"kind":"image","path":path,"device_name":null,"rotate":rotate}),
        )?;
        self.playing = None;
        let config = self.overlay.read()?.value;
        let live = self.prepare_overlay(&config)?;
        self.restore_overlay(&config, live);
        self.record(
            "image",
            Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(path),
            Some(path),
        );
        self.status()
    }

    fn cached_upload(
        &mut self,
        key: &UploadKey,
        play: bool,
        progress: &ProgressSender,
    ) -> Result<Option<Value>> {
        let Some(index) = self.uploads.iter().position(|entry| entry.key == *key) else {
            return Ok(None);
        };
        let entry = self.uploads[index].clone();
        if play {
            match self.play(&entry.destination, key.image) {
                Ok(_) => {}
                Err(OwnerError::Rejected(_)) => {
                    self.uploads.remove(index);
                    return Ok(None);
                }
                Err(error) => return Err(error),
            }
            progress.publish(json!({"event":"progress","args":["Reusing stored media",1.0]}));
        }
        self.uploads.remove(index);
        self.uploads.push_back(entry.clone());
        Ok(Some(
            json!({"destination":entry.destination,"reused":true,"status":self.status()?}),
        ))
    }

    fn upload(&mut self, request: UploadRequest<'_>, progress: &ProgressSender) -> Result<Value> {
        let explicit = request
            .name
            .map(|name| media_path(name, request.image))
            .transpose()?;
        if explicit.as_ref().is_some_and(|path| path.len() > 236) {
            return Err(OwnerError::Message(
                "Panel upload paths must fit 236 ASCII bytes.".into(),
            ));
        }
        let mut source = super::media_files::input(request.path).map_err(file_error)?;
        self.ensure()?;
        progress.publish(json!({"event":"progress","args":["Checking media…",-1.0]}));
        let key = UploadKey {
            digest: super::media_files::digest(&mut source).map_err(file_error)?,
            image: request.image,
            rotate: request.rotate,
            name: request.name.map(str::to_owned),
        };
        if let Some(result) = self.cached_upload(&key, request.play, progress)? {
            return Ok(result);
        }
        let destination = explicit.unwrap_or_else(|| {
            format!(
                "/mnt/SDCARD/{}/lumi_{}.{}",
                if request.image { "img" } else { "video" },
                Local::now().format("%Y%m%d_%H%M%S"),
                if request.image { "jpg" } else { "mp4" }
            )
        });
        let mut prepared = if request.image {
            let image = lumi_media::images::prepare_stored(&mut source, request.rotate)
                .map_err(file_error)?;
            let mut jpeg = Vec::new();
            lumi_media::images::write_stored_jpeg(&image, &mut jpeg).map_err(file_error)?;
            Some(
                super::media_files::cache(&self.media_dir, &destination, &mut jpeg.as_slice())
                    .map_err(file_error)?,
            )
        } else {
            None
        };
        let input = prepared.as_mut().unwrap_or(&mut source);
        let size = input.metadata().map_err(file_error)?.len();
        let plan = UploadPlan {
            destination: &destination,
            size,
            play: request.play,
            image: request.image,
        };
        let uploaded = self.panel()?.upload(plan, input, &mut |stage, fraction| {
            progress.publish(json!({"event":"progress","args":[stage,fraction]}));
        })?;
        let destination = uploaded
            .ok_or_else(|| OwnerError::Rejected("Panel did not confirm the upload.".into()))?;
        // Panel effects have completed. Local preview/history failures must not
        // turn a successful upload into a second potentially expensive retry.
        if !request.image
            && let Err(error) = source.seek(SeekFrom::Start(0)).and_then(|_| {
                super::media_files::cache(&self.media_dir, &destination, &mut source).map(|_| ())
            })
        {
            self.core.activity_error = error.to_string().chars().take(320).collect();
        }
        if let Err(error) = self.state.log_upload(&destination) {
            self.core.activity_error = error.to_string().chars().take(320).collect();
        }
        self.uploads
            .retain(|entry| entry.destination != destination);
        if request.play {
            self.state.save_playback(&json!({"kind":if request.image {"image"} else {"video"},"path":request.source_path.unwrap_or(request.path),"device_name":destination,"rotate":request.rotate}))?;
            self.playing = Some(destination.clone());
            let config = self.overlay.read()?.value;
            let live = self.prepare_overlay(&config)?;
            self.restore_overlay(&config, live);
            self.record(
                if request.image { "image" } else { "video" },
                destination.rsplit('/').next().unwrap_or(&destination),
                Some(&destination),
            );
        } else {
            self.playing = None;
        }
        self.uploads.push_back(UploadCache {
            key,
            destination: destination.clone(),
        });
        while self.uploads.len() > 128 {
            self.uploads.pop_front();
        }
        Ok(json!({"destination":destination,"reused":false,"status":self.status()?}))
    }

    fn screen_on(&mut self) -> Result<Value> {
        self.core.request_screen_on();
        self.ensure()?;
        let brightness = self.state.brightness()?.value.as_u64().unwrap_or(100);
        self.panel()?
            .brightness(u8::try_from(brightness).unwrap_or(100))?;
        self.status()
    }

    fn power_off(&mut self) -> Result<Value> {
        self.ensure()?;
        self.panel()?.power_off()?;
        self.core.panel = None;
        self.core.state = ConnectionState::PoweredOff;
        self.playing = None;
        self.uploads.clear();
        self.deactivate();
        self.status()
    }

    #[allow(clippy::too_many_lines)] // Keep the bounded API parameter allowlists beside their handlers.
    fn dispatch(&mut self, request: &Request, progress: &ProgressSender) -> Result<Value> {
        let params = Params(&request.params);
        match request.operation.as_str() {
            "status" => {
                params.only(&[])?;
                self.status()
            }
            "connect" => {
                params.only(&[])?;
                self.connect()
            }
            "brightness" => {
                params.only(&["level"])?;
                self.set_brightness(request.params.get("level"))
            }
            "screen_on" => {
                params.only(&[])?;
                self.screen_on()
            }
            "screen_off" => {
                params.only(&[])?;
                self.ensure()?;
                self.panel()?.brightness(0)?;
                self.status()
            }
            "power_off" => {
                params.only(&[])?;
                self.power_off()
            }
            "stop" => {
                params.only(&[])?;
                self.ensure()?;
                if !self.panel()?.stop()? {
                    return Err(OwnerError::Message(
                        "Panel did not confirm stopping playback.".into(),
                    ));
                }
                self.playing = None;
                self.status()
            }
            "play" => {
                params.only(&["name", "mode"])?;
                let image = params.image_mode()?;
                let path = media_path(params.string("name", None)?, image)?;
                self.play(&path, image)
            }
            "capacity" => {
                params.only(&[])?;
                self.ensure()?;
                Ok(capacities(self.panel()?.capacity()?))
            }
            "library" => {
                params.only(&["mode", "path"])?;
                self.library(params.image_mode()?, params.optional_string("path")?)
            }
            "apply_face" => {
                params.only(&["face_id", "options"])?;
                progress.publish(json!({"event":"progress","args":["Applying Face…",-1.0]}));
                self.apply_face(
                    params.string("face_id", None)?,
                    request.params.get("options"),
                )
            }
            "configure_overlay" => {
                params.only(&["enabled"])?;
                let enabled = params.boolean("enabled", true)?;
                self.configure_overlay(enabled)
            }
            "apply_overlay" => {
                params.only(&["config", "expected"])?;
                progress.publish(json!({"event":"progress","args":["Applying overlay…",-1.0]}));
                let config = lumi_settings::overlay::normalize_config(&request.params["config"])?;
                let status = self.apply_overlay(&config, &request.params["expected"])?;
                Ok(json!({"status":status,"overlay":config}))
            }
            "show_image" => {
                params.only(&["path", "rotate"])?;
                self.show_image(params.string("path", None)?, params.rotation()?)
            }
            "upload" => {
                params.only(&["path", "mode", "name", "rotate", "play", "source_path"])?;
                self.upload(
                    UploadRequest {
                        path: params.string("path", None)?,
                        source_path: params.optional_string("source_path")?,
                        image: params.image_mode()?,
                        name: params.optional_string("name")?,
                        rotate: params.rotation()?,
                        play: params.boolean("play", true)?,
                    },
                    progress,
                )
            }
            "delete" => {
                params.only(&["names", "mode", "all_files", "resume"])?;
                self.delete(
                    request.params.get("names").unwrap_or(&Value::Null),
                    params.image_mode()?,
                    params.boolean("all_files", false)?,
                    params.boolean("resume", false)?,
                    progress,
                )
            }
            _ => Err(OwnerError::Message(format!(
                "Operation {} is not yet connected to the Rust owner.",
                request.operation
            ))),
        }
    }

    fn delete(
        &mut self,
        names: &Value,
        image: bool,
        all_files: bool,
        resume: bool,
        progress: &ProgressSender,
    ) -> Result<Value> {
        let names = names
            .as_array()
            .filter(|names| names.len() <= 256 && names.iter().all(Value::is_string))
            .ok_or_else(|| OwnerError::Message("Provide at most 256 file names.".into()))?;
        let mut names: Vec<String> = names
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        self.ensure()?;
        if all_files {
            names = self.library(image, None)?["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
        }
        let targets = names
            .iter()
            .map(|name| media_path(name, image))
            .collect::<Result<Vec<_>>>()?;
        let killed = self
            .playing
            .as_ref()
            .is_some_and(|playing| targets.contains(playing));
        if killed {
            let _ = self.panel()?.stop()?;
        }
        let count = u32::try_from(targets.len())
            .map_err(|_| OwnerError::Message("Too many media files.".into()))?;
        for (index, path) in targets.iter().enumerate() {
            self.panel()?.delete(path)?;
            self.state.forget_upload(path)?;
            self.uploads.retain(|entry| entry.destination != *path);
            let current = u32::try_from(index + 1)
                .map_err(|_| OwnerError::Message("Too many media files.".into()))?;
            progress.publish(json!({"event":"progress", "args":[format!("Deleting {current}/{count}…"),f64::from(current)/f64::from(count)]}));
        }
        if killed {
            self.state.clear_playback()?;
            self.playing = None;
            if resume {
                let files = self.library(image, None)?;
                for name in files["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    let path = media_path(name, image)?;
                    if !targets.contains(&path) {
                        self.play(&path, image)?;
                        break;
                    }
                }
            }
        }
        Ok(json!({"deleted":targets,"status":self.status()?}))
    }

    fn configure_overlay(&mut self, enabled: bool) -> Result<Value> {
        let old = self.overlay.read()?.value;
        let mut config = old.clone();
        config["enabled"] = json!(enabled);
        self.apply_overlay(&config, &old)
    }

    fn apply_overlay(&mut self, config: &Value, expected: &Value) -> Result<Value> {
        let old = self.overlay.read()?.value;
        let expected = lumi_settings::overlay::normalize_config(expected)?;
        if old != expected {
            return Err(OwnerError::Message(
                "Overlay settings changed in another client; reload before applying.".into(),
            ));
        }
        let config = lumi_settings::overlay::normalize_config(config)?;
        let mut prepared = self.prepare_overlay(&config)?;
        if let Some(live) = &mut prepared {
            live.check_budget()?;
        }
        if self.core.panel.is_none() {
            self.overlay.replace_if_unchanged(&old, &config)?;
            self.deactivate();
            return self.status();
        }
        let timing = if config["transfer_mode"] != "conservative" && self.size == "2.1\"" {
            OverlayTiming::Rom89TwoInch
        } else {
            OverlayTiming::Conservative
        };
        let attempt = (|| {
            if let Some(live) = &mut prepared {
                if self.send_live(live, timing)? != FrameOutcome::Sent {
                    return Err(OwnerError::Message(
                        "Overlay frame could not be sent; see the service log.".into(),
                    ));
                }
            } else {
                self.panel()?.clear_overlay()?;
            }
            self.overlay.replace_if_unchanged(&old, &config)?;
            Ok(())
        })();
        if let Err(error) = attempt {
            if matches!(error, OwnerError::Transport(_)) {
                return Err(error);
            }
            // A concurrent settings edit belongs to its writer. Restore the
            // latest persisted configuration rather than overwriting it.
            let persisted = self.overlay.read().map_or(old, |read| read.value);
            let recovery = (|| {
                let mut previous = self.prepare_overlay(&persisted)?;
                if let Some(live) = &mut previous {
                    live.reset();
                    if self.send_live(live, self.timing)? != FrameOutcome::Sent {
                        return Err(OwnerError::Message(
                            "Previous overlay could not be sent.".into(),
                        ));
                    }
                } else {
                    self.panel()?.clear_overlay()?;
                }
                self.restore_overlay(&persisted, previous);
                Ok(())
            })();
            return match recovery {
                Ok(()) => Err(OwnerError::Message(format!(
                    "Overlay change failed ({error}); saved overlay restored."
                ))),
                Err(OwnerError::Transport(error)) => Err(OwnerError::Transport(error)),
                Err(recovery) => Err(OwnerError::Message(format!(
                    "Overlay change failed ({error}); recovery failed ({recovery}). Check the service log."
                ))),
            };
        }
        self.restore_overlay(&config, prepared);
        let name = if config["enabled"] == true {
            config["face"]["definition"]["name"]
                .as_str()
                .unwrap_or("Overlay")
        } else {
            "Overlay off"
        };
        self.record("overlay", name, None);
        self.status()
    }

    fn idle(&mut self) -> Result<()> {
        if self.core.state == ConnectionState::PoweredOff {
            return Ok(());
        }
        if self.core.panel.is_none() {
            if self
                .core
                .next_connect
                .is_none_or(|deadline| Instant::now() >= deadline)
            {
                self.connect()?;
            }
            return Ok(());
        }
        if self.live.as_ref().is_some_and(|live| {
            self.next_frame
                .is_some_and(|deadline| Instant::now() >= deadline)
                || live.clock_changed(Local::now().naive_local())
        }) && let Some(mut live) = self.live.take()
        {
            let result = self.send_live(&mut live, self.timing);
            self.next_frame = Some(
                Instant::now()
                    + live
                        .interval(Local::now().naive_local())
                        .max(Duration::from_millis(100)),
            );
            self.live = Some(live);
            result?;
        }
        Ok(())
    }
}

impl<P, F> OperationExecutor for OwnerSession<P, F>
where
    P: PanelBackend + 'static,
    F: FnMut(u8) -> io::Result<P> + Send + 'static,
{
    fn execute(
        &mut self,
        request: Request,
        progress: ProgressSender,
    ) -> std::result::Result<Value, String> {
        match self.dispatch(&request, &progress) {
            Ok(value) => Ok(value),
            Err(OwnerError::Message(message) | OwnerError::Rejected(message)) => Err(message),
            Err(OwnerError::Transport(error)) => {
                self.lost(&error.to_string());
                Err(error.to_string())
            }
        }
    }
    fn tick(&mut self) -> std::result::Result<(), String> {
        match self.idle() {
            Ok(()) => Ok(()),
            Err(OwnerError::Message(message) | OwnerError::Rejected(message)) => Err(message),
            Err(OwnerError::Transport(error)) => {
                self.lost(&error.to_string());
                Err(error.to_string())
            }
        }
    }
    fn close(&mut self, power_off: bool) {
        self.deactivate();
        self.hub.close();
        let _ = self.core.close(power_off);
        self.playing = None;
        self.uploads.clear();
    }
}

fn capacities(values: Vec<Capacity>) -> Value {
    Value::Array(values.into_iter().map(|value| json!({"total_kb":value.total_kb,"used_kb":value.used_kb,"free_kb":value.free_kb})).collect())
}

fn media_path(name: &str, image: bool) -> Result<String> {
    if name.is_empty() || name.chars().count() > 4096 {
        return Err(OwnerError::Message(
            "A nonempty file name is required (maximum 4096 characters).".into(),
        ));
    }
    if !name.is_ascii() {
        return Err(OwnerError::Message(
            "Panel file names must use ASCII characters.".into(),
        ));
    }
    Ok(if name.starts_with('/') {
        name.into()
    } else {
        format!("/mnt/SDCARD/{}/{name}", if image { "img" } else { "video" })
    })
}

#[allow(clippy::needless_pass_by_value)] // map_err callbacks own their error argument.
fn file_error(error: io::Error) -> OwnerError {
    OwnerError::Message(error.to_string())
}

#[derive(Clone, Copy)]
struct UploadRequest<'a> {
    path: &'a str,
    source_path: Option<&'a str>,
    image: bool,
    name: Option<&'a str>,
    rotate: u16,
    play: bool,
}

struct Params<'a>(&'a Map<String, Value>);
impl<'a> Params<'a> {
    fn only(&self, allowed: &[&str]) -> Result<()> {
        if let Some(key) = self.0.keys().find(|key| !allowed.contains(&key.as_str())) {
            return Err(OwnerError::Message(format!("Unexpected parameter: {key}")));
        }
        Ok(())
    }
    fn string(&self, key: &str, fallback: Option<&'a str>) -> Result<&'a str> {
        self.0
            .get(key)
            .map_or(fallback, Value::as_str)
            .ok_or_else(|| OwnerError::Message(format!("{key} must be a string.")))
    }
    fn optional_string(&self, key: &str) -> Result<Option<&'a str>> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(value)) => Ok(Some(value)),
            _ => Err(OwnerError::Message(format!("{key} must be a string."))),
        }
    }
    fn boolean(&self, key: &str, fallback: bool) -> Result<bool> {
        self.0
            .get(key)
            .map_or(Some(fallback), Value::as_bool)
            .ok_or_else(|| OwnerError::Message(format!("{key} must be a boolean.")))
    }
    fn image_mode(&self) -> Result<bool> {
        match self.string("mode", Some("video"))? {
            "video" => Ok(false),
            "image" => Ok(true),
            _ => Err(OwnerError::Message(
                "Library must be video or image.".into(),
            )),
        }
    }
    fn rotation(&self) -> Result<u16> {
        let value = self.0.get("rotate").map_or(Some(0), Value::as_u64);
        match value {
            Some(0) => Ok(0),
            Some(90) => Ok(90),
            Some(180) => Ok(180),
            Some(270) => Ok(270),
            _ => Err(OwnerError::Message(
                "Rotation must be 0, 90, 180, or 270.".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct FakeState {
        events: Vec<String>,
        overlays: usize,
        fail_overlay: bool,
        fail_play: bool,
        fail_upload: bool,
        sabotage_lock: Option<PathBuf>,
    }
    struct FakePanel(Arc<Mutex<FakeState>>);
    impl PanelPower for FakePanel {
        fn brightness(&mut self, level: u8) -> io::Result<()> {
            self.0
                .lock()
                .unwrap()
                .events
                .push(format!("brightness:{level}"));
            Ok(())
        }
        fn power_off(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().events.push("power_off".into());
            Ok(())
        }
        fn dimensions(&self) -> (u16, u16) {
            (480, 480)
        }
        fn info(&self) -> String {
            "Fake connected panel".into()
        }
    }
    impl PanelBackend for FakePanel {
        fn play(&mut self, path: &str, image: bool, stop_first: bool) -> io::Result<bool> {
            let mut state = self.0.lock().unwrap();
            state
                .events
                .push(format!("play:{path}:{image}:{stop_first}"));
            let confirmed = !state.fail_play;
            state.fail_play = false;
            Ok(confirmed)
        }
        fn stop(&mut self) -> io::Result<bool> {
            self.0.lock().unwrap().events.push("stop".into());
            Ok(true)
        }
        fn list(&mut self, path: &str) -> io::Result<(Vec<String>, Vec<String>)> {
            self.0.lock().unwrap().events.push(format!("list:{path}"));
            Ok((vec!["folder".into()], vec!["visible.mp4".into()]))
        }
        fn capacity(&mut self) -> io::Result<Vec<Capacity>> {
            Ok(vec![Capacity {
                total_kb: 100,
                used_kb: 40,
                free_kb: 60,
            }])
        }
        fn delete(&mut self, path: &str) -> io::Result<()> {
            self.0.lock().unwrap().events.push(format!("delete:{path}"));
            Ok(())
        }
        fn overlay(
            &mut self,
            frame: &EncodedOverlay,
            _: OverlayTiming,
        ) -> io::Result<OverlayTransfer> {
            assert_eq!(frame.bgra.len(), 480 * 480 * 4);
            let mut state = self.0.lock().unwrap();
            state.overlays += 1;
            if state.fail_overlay {
                state.fail_overlay = false;
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            }
            if let Some(path) = &state.sabotage_lock {
                if state.overlays == 1 {
                    fs::remove_file(path)?;
                    fs::create_dir(path)?;
                } else if state.overlays == 2 {
                    fs::remove_dir(path)?;
                }
            }
            Ok(OverlayTransfer {
                profile: OverlayProfile::Responsive,
                color_reply: "seq_png_init_sucess".into(),
                mask_reply: "mask_success".into(),
            })
        }
        fn clear_overlay(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().events.push("clear_overlay".into());
            Ok(())
        }
        fn bitmap(&mut self, bytes: &[u8]) -> io::Result<()> {
            assert_eq!(bytes.len(), 480 * 480 * 4);
            self.0.lock().unwrap().events.push("bitmap".into());
            Ok(())
        }
        fn upload(
            &mut self,
            plan: UploadPlan<'_>,
            input: &mut dyn Read,
            progress: &mut dyn FnMut(&str, f64),
        ) -> io::Result<Option<String>> {
            let mut bytes = Vec::new();
            input.read_to_end(&mut bytes)?;
            assert_eq!(u64::try_from(bytes.len()).unwrap(), plan.size);
            self.0.lock().unwrap().events.push(format!(
                "upload:{}:{}:{}",
                plan.destination, plan.image, plan.play
            ));
            let failed = {
                let mut state = self.0.lock().unwrap();
                let failed = state.fail_upload;
                state.fail_upload = false;
                failed
            };
            if failed {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            }
            progress("Uploading…", 1.0);
            Ok(Some(plan.destination.into()))
        }
    }
    type Factory = Box<dyn FnMut(u8) -> io::Result<FakePanel> + Send>;
    type TestOwner = OwnerSession<FakePanel, Factory>;

    fn owner() -> (TestOwner, PathBuf, Arc<Mutex<FakeState>>) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumi-owner-{unique}"));
        let state = Arc::new(Mutex::new(FakeState::default()));
        let factory_state = Arc::clone(&state);
        let factory: Factory = Box::new(move |brightness| {
            factory_state
                .lock()
                .unwrap()
                .events
                .push(format!("connect:{brightness}"));
            Ok(FakePanel(Arc::clone(&factory_state)))
        });
        let library = FaceLibrary::new(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/lumi/face_data"),
            root.join("faces"),
        )
        .with_asset_dir(root.join("assets"));
        let overlay = OverlayStore::new(root.join("overlay.json")).unwrap();
        let hub = HubRuntime::start(vec![Box::new(lumi_sensors::hub::ClockProvider)]).unwrap();
        (
            OwnerSession::new(
                factory,
                SessionResources {
                    state: StateStore::new(&root),
                    overlay,
                    library,
                    media_dir: root.join("media"),
                    layout_dir: root.join("overlays"),
                    idle_image: None,
                },
                hub,
                "2.1\"",
                (480, 480),
            ),
            root,
            state,
        )
    }

    fn call(
        owner: &mut TestOwner,
        operation: &str,
        params: Value,
    ) -> std::result::Result<Value, String> {
        let (progress, _reader) = ProgressSender::channel();
        let Value::Object(params) = params else {
            panic!("test parameters must be an object");
        };
        owner.execute(
            Request {
                operation: operation.into(),
                params,
            },
            progress,
        )
    }

    #[test]
    fn idle_bitmap_is_fallback_only_and_does_not_replace_saved_playback() {
        let (mut owner, root, state) = owner();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("idle.png");
        fs::write(&source, include_bytes!("../../../media/fixtures/rgba.png")).unwrap();
        owner.idle_image = Some((source.to_string_lossy().into_owned(), 90));
        let status = call(&mut owner, "connect", json!({})).unwrap();
        assert_eq!(status["last_applied"], Value::Null);
        assert_eq!(owner.state.playback().unwrap().value, Value::Null);
        assert_eq!(
            state
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|event| *event == "bitmap")
                .count(),
            1
        );
        owner.lost("test reconnect");
        owner.core.next_connect = None;
        owner.state.save_playback(&json!({"kind":"video","path":"clip.mp4","device_name":"/mnt/SDCARD/video/clip.mp4","rotate":0})).unwrap();
        call(&mut owner, "connect", json!({})).unwrap();
        assert_eq!(
            state
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|event| *event == "bitmap")
                .count(),
            1
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_selections_restore_and_refresh_without_recording_new_application() {
        for layout in ["clock", "sysstats", "analog", "sensors"] {
            let (mut owner, root, state) = owner();
            owner
                .overlay
                .write(&json!({"layout":layout,"enabled":true}))
                .unwrap();
            let status = call(&mut owner, "connect", json!({})).unwrap();
            assert_eq!(status["state"], "ready", "{layout}");
            assert_eq!(status["face_id"], Value::Null);
            assert_eq!(status["last_applied"], Value::Null);
            owner.next_frame = Some(Instant::now());
            owner.tick().unwrap();
            assert_eq!(state.lock().unwrap().overlays, 1, "{layout}");
            owner.close(false);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn disconnected_selection_restores_then_applies_with_timestamp_and_live_frames() {
        let (mut owner, root, state) = owner();
        assert_eq!(
            call(&mut owner, "status", json!({})).unwrap()["state"],
            "disconnected"
        );
        let saved = call(
            &mut owner,
            "apply_face",
            json!({"face_id":"builtin:minimal-focus"}),
        )
        .unwrap();
        assert_eq!(saved["state"], "disconnected");
        assert_eq!(state.lock().unwrap().overlays, 0);
        let connected = call(&mut owner, "connect", json!({})).unwrap();
        assert_eq!(connected["face_id"], "builtin:minimal-focus");
        owner.next_frame = Some(Instant::now());
        owner.tick().unwrap();
        assert_eq!(state.lock().unwrap().overlays, 1);
        let applied = call(
            &mut owner,
            "apply_face",
            json!({"face_id":"builtin:minimal-focus"}),
        )
        .unwrap();
        assert_eq!(applied["last_applied"]["kind"], "face");
        assert_eq!(applied["last_applied"]["id"], "builtin:minimal-focus");
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn overlay_apply_rejects_stale_drafts_and_commits_only_after_a_successful_send() {
        let (mut owner, root, state) = owner();
        call(&mut owner, "connect", json!({})).unwrap();
        let old = owner.overlay.read().unwrap().value;
        let mut candidate = old.clone();
        candidate["layout"] = json!("sensors");
        let mut outdated = old.clone();
        outdated["enabled"] = json!(false);
        assert!(
            call(
                &mut owner,
                "apply_overlay",
                json!({"config":candidate,"expected":outdated})
            )
            .unwrap_err()
            .contains("changed")
        );
        assert_eq!(state.lock().unwrap().overlays, 0);
        let applied = call(
            &mut owner,
            "apply_overlay",
            json!({"config":candidate,"expected":old}),
        )
        .unwrap();
        assert_eq!(applied["status"]["last_applied"]["kind"], "overlay");
        assert_eq!(owner.overlay.read().unwrap().value["layout"], "sensors");
        let saved = owner.overlay.read().unwrap().value;
        state.lock().unwrap().fail_overlay = true;
        candidate["layout"] = json!("clock");
        assert!(
            call(
                &mut owner,
                "apply_overlay",
                json!({"config":candidate,"expected":saved})
            )
            .is_err()
        );
        assert_eq!(owner.overlay.read().unwrap().value["layout"], "sensors");
        assert_eq!(
            call(&mut owner, "status", json!({})).unwrap()["state"],
            "recovering"
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn overlay_persistence_failure_restores_saved_visual_without_losing_selection() {
        let (mut owner, root, state) = owner();
        call(&mut owner, "connect", json!({})).unwrap();
        let old = owner.overlay.read().unwrap().value;
        let mut candidate = old.clone();
        candidate["layout"] = json!("sensors");
        state.lock().unwrap().sabotage_lock = Some(root.join("overlay.json.lock"));
        let error = call(
            &mut owner,
            "apply_overlay",
            json!({"config":candidate,"expected":old}),
        )
        .unwrap_err();
        assert!(error.contains("saved overlay restored"), "{error}");
        assert_eq!(state.lock().unwrap().overlays, 2);
        assert_eq!(
            owner.overlay.read().unwrap().value["face"]["id"],
            "builtin:default-performance"
        );
        assert_eq!(
            owner.face_id.as_deref(),
            Some("builtin:default-performance")
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn serial_failure_drops_owner_without_sending_restore_into_broken_stream() {
        let (mut owner, root, state) = owner();
        call(&mut owner, "connect", json!({})).unwrap();
        state.lock().unwrap().fail_overlay = true;
        assert!(
            call(
                &mut owner,
                "apply_face",
                json!({"face_id":"builtin:minimal-focus"})
            )
            .is_err()
        );
        assert_eq!(state.lock().unwrap().overlays, 1);
        let status = call(&mut owner, "status", json!({})).unwrap();
        assert_eq!(status["state"], "recovering");
        assert!(owner.live.is_none());
        assert_eq!(
            owner.overlay.read().unwrap().value["face"]["id"],
            "builtin:default-performance"
        );
        owner.tick().unwrap();
        assert_eq!(state.lock().unwrap().overlays, 1);
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn persistence_failure_restores_previous_visual_and_saved_selection() {
        let (mut owner, root, state) = owner();
        call(&mut owner, "connect", json!({})).unwrap();
        state.lock().unwrap().sabotage_lock = Some(root.join("overlay.json.lock"));
        let error = call(
            &mut owner,
            "apply_face",
            json!({"face_id":"builtin:minimal-focus"}),
        )
        .unwrap_err();
        assert!(error.contains("previous overlay restored"), "{error}");
        assert_eq!(state.lock().unwrap().overlays, 2);
        assert_eq!(
            owner.face_id.as_deref(),
            Some("builtin:default-performance")
        );
        assert_eq!(
            owner.overlay.read().unwrap().value["face"]["id"],
            "builtin:default-performance"
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn library_merges_hidden_video_uploads_and_image_paths_use_firmware_img_directory() {
        let (mut owner, root, state) = owner();
        owner
            .state
            .log_upload("/mnt/SDCARD/video/hidden.mp4")
            .unwrap();
        let library = call(&mut owner, "library", json!({})).unwrap();
        assert_eq!(library["files"], json!(["visible.mp4", "hidden.mp4"]));
        assert_eq!(library["directories"], json!([]));
        let played = call(
            &mut owner,
            "play",
            json!({"name":"photo.jpg","mode":"image"}),
        )
        .unwrap();
        assert_eq!(played["playing"], "/mnt/SDCARD/img/photo.jpg");
        assert!(
            state
                .lock()
                .unwrap()
                .events
                .iter()
                .any(|event| event == "play:/mnt/SDCARD/img/photo.jpg:true:true")
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_parameters_are_rejected_before_opening_panel() {
        let (mut owner, root, state) = owner();
        assert!(call(&mut owner, "brightness", json!({"level":true})).is_err());
        assert!(call(&mut owner, "connect", json!({"unexpected":1})).is_err());
        assert!(call(&mut owner, "play", json!({"name":"file", "mode":"invalid"})).is_err());
        assert_eq!(state.lock().unwrap().events, Vec::<String>::new());
        owner.close(false);
        if root.exists() {
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn deleting_playing_media_stops_first_updates_history_and_resumes_remaining_file() {
        let (mut owner, root, state) = owner();
        owner
            .state
            .log_upload("/mnt/SDCARD/video/visible.mp4")
            .unwrap();
        owner
            .state
            .log_upload("/mnt/SDCARD/video/hidden.mp4")
            .unwrap();
        call(&mut owner, "play", json!({"name":"visible.mp4"})).unwrap();
        let deleted = call(
            &mut owner,
            "delete",
            json!({"names":["visible.mp4"],"resume":true}),
        )
        .unwrap();
        assert_eq!(deleted["deleted"], json!(["/mnt/SDCARD/video/visible.mp4"]));
        assert_eq!(deleted["status"]["playing"], "/mnt/SDCARD/video/hidden.mp4");
        assert_eq!(
            owner.state.uploads().unwrap().value,
            json!(["/mnt/SDCARD/video/hidden.mp4"])
        );
        let events = state.lock().unwrap().events.clone();
        let stop = events.iter().position(|event| event == "stop").unwrap();
        let deletion = events
            .iter()
            .position(|event| event == "delete:/mnt/SDCARD/video/visible.mp4")
            .unwrap();
        assert!(stop < deletion);
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn image_upload_prepares_jpeg_then_reuses_stored_media_without_second_stream() {
        let (mut owner, root, state) = owner();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("input.png");
        fs::write(&source, include_bytes!("../../../media/fixtures/rgba.png")).unwrap();
        let request = json!({"path":source,"mode":"image","name":"photo.jpg","rotate":90});
        let uploaded = call(&mut owner, "upload", request.clone()).unwrap();
        assert_eq!(uploaded["destination"], "/mnt/SDCARD/img/photo.jpg");
        assert_eq!(uploaded["reused"], false);
        let cached = call(&mut owner, "upload", request).unwrap();
        assert_eq!(cached["reused"], true);
        let preview =
            super::super::media_files::input(root.join("media/photo.jpg").to_str().unwrap())
                .unwrap();
        let pixels = lumi_media::images::prepare_stored(preview, 0).unwrap();
        assert_eq!(pixels.dimensions(), (3, 2));
        assert_eq!(
            state
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|event| event.starts_with("upload:"))
                .count(),
            1
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn video_cache_no_play_keeps_current_decoder_and_overwrite_invalidates_old_key() {
        let (mut owner, root, state) = owner();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("input.mp4");
        fs::write(&source, b"prepared video input").unwrap();
        let request = json!({"path":source,"name":"clip.mp4"});
        call(&mut owner, "upload", request.clone()).unwrap();
        call(&mut owner, "play", json!({"name":"other.mp4"})).unwrap();
        let mut no_play = request.clone();
        no_play["play"] = json!(false);
        let cached = call(&mut owner, "upload", no_play).unwrap();
        assert_eq!(cached["reused"], true);
        assert_eq!(cached["status"]["playing"], "/mnt/SDCARD/video/other.mp4");
        fs::write(&source, b"changed prepared video input").unwrap();
        let replaced = call(&mut owner, "upload", request).unwrap();
        assert_eq!(replaced["reused"], false);
        assert_eq!(owner.uploads.len(), 1);
        assert_eq!(
            fs::read(root.join("media/clip.mp4")).unwrap(),
            b"changed prepared video input"
        );
        assert_eq!(
            state
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|event| event.starts_with("upload:"))
                .count(),
            2
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cached_playback_rejection_reuploads_without_losing_connection() {
        let (mut owner, root, state) = owner();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("input.mp4");
        fs::write(&source, b"prepared video").unwrap();
        let request = json!({"path":source,"name":"clip.mp4"});
        call(&mut owner, "upload", request.clone()).unwrap();
        state.lock().unwrap().fail_play = true;
        let retried = call(&mut owner, "upload", request).unwrap();
        assert_eq!(retried["reused"], false);
        assert_eq!(retried["status"]["state"], "ready");
        assert_eq!(
            state
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|event| event.starts_with("upload:"))
                .count(),
            2
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn local_bitmap_selection_is_restored_after_reconnect_without_new_application_time() {
        let (mut owner, root, state) = owner();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("input.png");
        fs::write(&source, include_bytes!("../../../media/fixtures/rgba.png")).unwrap();
        let shown = call(&mut owner, "show_image", json!({"path":source,"rotate":90})).unwrap();
        assert_eq!(shown["last_applied"]["kind"], "image");
        owner.lost("simulated disconnect");
        owner.core.next_connect = None;
        let restored = call(&mut owner, "connect", json!({})).unwrap();
        assert_eq!(restored["last_applied"], shown["last_applied"]);
        assert_eq!(
            state
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|event| *event == "bitmap")
                .count(),
            2
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_upload_drops_connection_and_preserves_last_good_local_copy() {
        let (mut owner, root, state) = owner();
        fs::create_dir_all(&root).unwrap();
        let source = root.join("input.mp4");
        fs::write(&source, b"original prepared video").unwrap();
        let request = json!({"path":source,"name":"clip.mp4"});
        call(&mut owner, "upload", request.clone()).unwrap();
        fs::write(&source, b"changed prepared video").unwrap();
        state.lock().unwrap().fail_upload = true;
        assert!(call(&mut owner, "upload", request).is_err());
        assert_eq!(
            call(&mut owner, "status", json!({})).unwrap()["state"],
            "recovering"
        );
        assert_eq!(
            fs::read(root.join("media/clip.mp4")).unwrap(),
            b"original prepared video"
        );
        assert_eq!(owner.uploads.len(), 0);
        assert_eq!(
            state
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|event| event.starts_with("upload:"))
                .count(),
            2
        );
        owner.close(false);
        fs::remove_dir_all(root).unwrap();
    }
}
