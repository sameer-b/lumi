//! Desktop workflow coordinator. Files and device requests use separate workers.

use crate::{
    apply::ApplyQueue,
    backend::{Backend, Resources},
    bridge::{Bridge, Progress, SocketTransport},
    gallery::{Filter, Gallery},
    preview::Preview,
};
use lumi_face_core::FaceDocument;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Controller {
    pub gallery: Option<Gallery>,
    pub status: Value,
    pub notice: String,
    pub error: Option<String>,
    pub device_error: Option<String>,
    pub preview_error: Option<String>,
    pub progress: Option<Progress>,
    progress_lane: ProgressLane,
    pub media: Value,
    pub capacity: Value,
    pub overlay: Value,
    pub layouts: Value,
    pub overlay_revision: u64,
    pub sensor_samples: Value,
    pub community_record: Value,
    pub community_message: String,
    pub community_import_revision: u64,
    pub setup_report: Value,
    pub setup_seen: bool,
    files: Bridge,
    owner: Bridge,
    apply: ApplyQueue,
    preview: Preview,
    community_preview: Preview,
    preview_token: u64,
    preview_due: Instant,
    preview_key: Option<(String, Value)>,
    pixels: Option<Vec<u8>>,
    preview_mode: PreviewMode,
    previews_active: bool,
    select_after_reload: Option<String>,
    reload_due: bool,
    save_intent: Option<SaveIntent>,
    status_due: Instant,
    pub saved_revision: u64,
    brightness: Option<u64>,
    library_mode: Option<String>,
    discovery_until: Option<Instant>,
    discovery_due: Instant,
    community_cache: std::path::PathBuf,
    community_intent: Option<SaveIntent>,
}
#[derive(PartialEq, Eq)]
enum ProgressLane {
    Files,
    Owner,
}
#[derive(PartialEq, Eq)]
enum SaveIntent {
    Save,
    Apply,
}
enum PreviewMode {
    Gallery,
    Editor,
    Overlay,
    Community,
}

impl Controller {
    /// # Errors
    /// Returns background worker creation/submission errors.
    pub fn start(
        resources: Resources,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let files = Bridge::with_transport(Backend::new(resources.clone()), Arc::clone(&repaint))
            .map_err(|error| error.to_string())?;
        let connect = resources.launch.is_some();
        let owner = Bridge::with_transport(
            SocketTransport(resources.socket.clone(), resources.launch.clone()),
            Arc::clone(&repaint),
        )
        .map_err(|error| error.to_string())?;
        let community_preview = Preview::start(resources.library.clone(), Arc::clone(&repaint))
            .map_err(|error| error.to_string())?;
        let preview = Preview::start_live(
            resources.library,
            resources.config_dir.join("overlays"),
            resources.socket,
            repaint,
        )
        .map_err(|error| error.to_string())?;
        let mut controller = Self::with_clients(
            files,
            owner,
            preview,
            community_preview,
            resources.cache_dir.join("community/v1"),
        )?;
        if connect {
            controller.owner.submit("connect", json!({}))?;
        }
        Ok(controller)
    }
    fn with_clients(
        mut files: Bridge,
        owner: Bridge,
        preview: Preview,
        community_preview: Preview,
        community_cache: std::path::PathBuf,
    ) -> Result<Self, String> {
        files.submit("desktop.snapshot", json!({}))?;
        Ok(Self {
            gallery: None,
            status: Value::Null,
            notice: "Loading Faces…".into(),
            error: None,
            device_error: None,
            preview_error: None,
            progress: None,
            progress_lane: ProgressLane::Owner,
            media: Value::Null,
            capacity: Value::Null,
            overlay: Value::Null,
            layouts: Value::Null,
            overlay_revision: 0,
            sensor_samples: json!({}),
            community_record: Value::Null,
            community_message: String::new(),
            community_import_revision: 0,
            setup_report: Value::Null,
            setup_seen: false,
            files,
            owner,
            apply: ApplyQueue::default(),
            preview,
            community_preview,
            preview_token: 0,
            preview_due: Instant::now(),
            preview_key: None,
            pixels: None,
            preview_mode: PreviewMode::Gallery,
            previews_active: true,
            select_after_reload: None,
            reload_due: false,
            save_intent: None,
            status_due: Instant::now(),
            saved_revision: 0,
            brightness: None,
            library_mode: None,
            discovery_until: None,
            discovery_due: Instant::now(),
            community_cache,
            community_intent: None,
        })
    }

    pub fn poll(&mut self) {
        if let Some(progress) = self.owner.take_progress() {
            self.progress = Some(progress);
            self.progress_lane = ProgressLane::Owner;
        }
        if let Some(progress) = self.files.take_progress() {
            self.progress = Some(progress);
            self.progress_lane = ProgressLane::Files;
        }
        if let Some(completed) = self.files.poll() {
            if self.progress_lane == ProgressLane::Files {
                self.progress = None;
            }
            match completed.result {
                Ok(value) => {
                    self.error = None;
                    self.file_completed(&completed.operation, value);
                }
                Err(error) => {
                    if completed.operation == "desktop.diagnostics" {
                        self.setup_report = json!({"schema_version":1,"ok":false,"checks":[{"name":"diagnostics","status":"error","message":error,"remedy":"Run lumi doctor --desktop in a terminal for details, then refresh."}]});
                    }
                    self.error = Some(error);
                    self.save_intent = None;
                    self.community_intent = None;
                }
            }
        }
        if let Some(completed) = self.owner.poll() {
            if completed.operation == "apply_face" {
                if let Some(applied) = self.apply.complete(completed)
                    && !applied.superseded
                {
                    match applied.result {
                        Ok(status) => {
                            self.notice = if status["state"] == "ready" {
                                "Face sent to panel."
                            } else {
                                "Face saved; the service will restore it when a panel connects."
                            }
                            .into();
                            self.status = status;
                            self.error = None;
                            self.device_error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            } else {
                match completed.result {
                    Ok(value) => {
                        self.owner_completed(&completed.operation, value);
                        self.device_error = None;
                    }
                    Err(error) => self.device_error = Some(error),
                }
            }
            if self.progress_lane == ProgressLane::Owner {
                self.progress = None;
            }
        }
        if self.reload_due && !self.files.is_busy() {
            match self.files.submit("desktop.snapshot", json!({})) {
                Ok(_) => self.reload_due = false,
                Err(error) => self.error = Some(error),
            }
        }
        self.pump_owner();
        if self.previews_active && matches!(self.preview_mode, PreviewMode::Gallery) {
            self.refresh_preview();
        }
        for frame in [self.preview.poll(), self.community_preview.poll()]
            .into_iter()
            .flatten()
        {
            if frame.token != self.preview_token {
                continue;
            }
            match frame.result {
                Ok(pixels) => {
                    self.pixels = Some(pixels);
                    self.preview_error = None;
                }
                Err(error) => self.preview_error = Some(error),
            }
        }
    }

    fn pump_owner(&mut self) {
        if let Err(error) = self.apply.pump(&mut self.owner) {
            self.error = Some(error);
        }
        if !self.owner.is_busy()
            && !self.apply.pending()
            && let Some(level) = self.brightness
        {
            match self.owner.submit("brightness", json!({"level":level})) {
                Ok(_) => self.brightness = None,
                Err(error) => self.error = Some(error),
            }
        }
        if !self.owner.is_busy()
            && !self.apply.pending()
            && self.discovery_until.is_some_and(|end| Instant::now() < end)
            && Instant::now() >= self.discovery_due
        {
            if let Err(error) = self.owner.submit("metrics", json!({"discover":true})) {
                self.device_error = Some(error);
            }
            self.discovery_due = Instant::now() + Duration::from_secs(2);
        }
        if !self.owner.is_busy()
            && !self.apply.pending()
            && self.brightness.is_none()
            && Instant::now() >= self.status_due
        {
            if let Err(error) = self.owner.submit("status", json!({})) {
                self.device_error = Some(error);
            }
            self.status_due = Instant::now() + Duration::from_secs(2);
        }
    }

    fn owner_completed(&mut self, operation: &str, value: Value) {
        match operation {
            "connect" => {
                self.notice = if value["state"] == "ready" {
                    "Panel connected."
                } else {
                    "Lumi is running; waiting for the panel."
                }
                .into();
                self.status = value;
            }
            "metrics" => {
                self.sensor_samples = value["samples"].clone();
                self.notice = format!(
                    "Sensors refreshed: {} available channels.",
                    self.sensor_samples
                        .as_object()
                        .map_or(0, serde_json::Map::len)
                );
            }
            "apply_overlay" => {
                self.status = value["status"].clone();
                self.overlay = value["overlay"].clone();
                self.overlay_revision = self.overlay_revision.saturating_add(1);
                self.notice = if self.status["state"] == "ready" {
                    "Overlay sent to panel."
                } else {
                    "Overlay saved; it will resume when the panel connects."
                }
                .into();
            }
            "library" => {
                self.capacity = value["capacity"].clone();
                self.media = value;
                self.media["mode"] =
                    json!(self.library_mode.take().unwrap_or_else(|| "video".into()));
                self.notice = "Panel library refreshed.".into();
            }
            "capacity" => self.capacity = value,
            "upload" | "delete" => {
                if value["status"].is_object() {
                    self.status = value["status"].clone();
                }
                self.media = Value::Null;
                self.notice = if operation == "upload" {
                    format!(
                        "Media stored: {}",
                        value["destination"].as_str().unwrap_or("")
                    )
                } else {
                    "Selected media deleted. Refresh the library to see remaining files.".into()
                };
            }
            _ => self.status = value,
        }
        if operation != "status" {
            self.status_due = Instant::now();
        }
    }

    fn file_completed(&mut self, operation: &str, value: Value) {
        match operation {
            "desktop.upload_video"
            | "desktop.apply_positioned_image"
            | "desktop.apply_positioned_video" => {
                self.owner_completed("upload", value);
            }
            "desktop.diagnostics" => self.setup_report = value,
            "desktop.community_refresh" => {
                self.community_record = value["record"].clone();
                self.community_message = value["message"].as_str().unwrap_or("").into();
            }
            "desktop.snapshot" => match Gallery::from_snapshot(&value) {
                Ok(mut gallery) => {
                    if let Some(old) = &self.gallery {
                        gallery.filter = Filter {
                            query: old.filter.query.clone(),
                            category: old.filter.category.clone(),
                            favorites_only: old.filter.favorites_only,
                            tag: old.filter.tag.clone(),
                        };
                        gallery.selected.clone_from(&old.selected);
                    }
                    if let Some(id) = self.select_after_reload.take() {
                        gallery.filter = Filter::default();
                        gallery.selected = Some(id);
                    }
                    gallery.reconcile_selection();
                    self.gallery = Some(gallery);
                    self.setup_seen = value["setup_seen"] == true;
                    self.overlay = value["overlay"].clone();
                    self.layouts = value["layouts"].clone();
                    self.preview_key = None;
                    if self.notice == "Loading Faces…" {
                        self.notice = "Faces loaded.".into();
                    }
                }
                Err(error) => self.error = Some(error),
            },
            "desktop.favorite" | "desktop.tags" => {
                if let Some(gallery) = &mut self.gallery {
                    gallery.organization = value;
                    gallery.reconcile_selection();
                }
            }
            "desktop.import"
            | "desktop.duplicate"
            | "desktop.save"
            | "desktop.community_import" => {
                self.select_after_reload = value["id"].as_str().map(str::to_owned);
                self.reload_due = true;
                if operation == "desktop.community_import" {
                    self.community_import_revision =
                        self.community_import_revision.saturating_add(1);
                    self.notice = "Community Face imported.".into();
                    if self.community_intent.take() == Some(SaveIntent::Apply)
                        && let Some(id) = value["id"].as_str()
                        && let Err(error) = self.apply.select(id, value["options"].clone())
                    {
                        self.error = Some(error);
                    }
                }
                if operation == "desktop.save" {
                    self.saved_revision = self.saved_revision.saturating_add(1);
                    self.notice = "Face saved.".into();
                    if let Some(warning) = value["warning"].as_str() {
                        self.notice = format!(
                            "Face saved. Previous styling preferences could not be cleared: {warning}"
                        );
                    }
                    if self.save_intent.take() == Some(SaveIntent::Apply)
                        && let Some(id) = value["id"].as_str()
                        && let Err(error) = self.apply.select(id, value["options"].clone())
                    {
                        self.error = Some(error);
                    }
                }
            }
            "desktop.overlay" => {
                self.overlay = value["overlay"].clone();
                self.layouts = value["layouts"].clone();
                self.overlay_revision = self.overlay_revision.saturating_add(1);
            }
            "desktop.finish_setup" => self.setup_seen = true,
            "desktop.export" => self.notice = "Face exported.".into(),
            _ => {}
        }
    }

    /// # Errors
    /// Rejects another local operation while one is pending; accepted operations
    /// belong to the worker even if this controller is dropped.
    pub fn file_operation(&mut self, operation: &str, params: Value) -> Result<(), String> {
        self.files.submit(operation, params)?;
        self.error = None;
        Ok(())
    }

    /// # Errors
    /// Returns invalid selection/options or an exhausted application generation.
    pub fn apply_face(&mut self, id: &str, options: &Value) -> Result<(), String> {
        let row = self
            .gallery
            .as_mut()
            .and_then(|gallery| gallery.rows.iter_mut().find(|row| row.id == id))
            .ok_or("Choose an available Face.")?;
        let options = row
            .definition
            .normalized_options(Some(options))
            .map_err(|error| error.to_string())?;
        row.options = options.clone();
        self.apply.select(id, options)?;
        self.notice = format!("Applying {}… You can keep browsing.", row.definition.name());
        self.error = None;
        Ok(())
    }

    /// # Errors
    /// Returns submission errors without losing the editor draft.
    pub fn save_editor(&mut self, mut params: Value, apply: bool) -> Result<(), String> {
        params["apply"] = json!(false);
        self.file_operation("desktop.save", params)?;
        self.save_intent = Some(if apply {
            SaveIntent::Apply
        } else {
            SaveIntent::Save
        });
        self.notice = "Saving Face…".into();
        Ok(())
    }

    /// # Errors
    /// Returns invalid request or worker submission errors.
    pub fn device_operation(&mut self, operation: &str, params: Value) -> Result<(), String> {
        if self.apply.pending() {
            return Err("A Face application is in progress.".into());
        }
        let mode = if operation == "library" {
            Some(params["mode"].as_str().unwrap_or("video").to_owned())
        } else {
            None
        };
        self.owner.submit(operation, params)?;
        if operation == "metrics" {
            self.discovery_until = Some(Instant::now() + Duration::from_secs(4));
            self.discovery_due = Instant::now() + Duration::from_secs(2);
        }
        if let Some(mode) = mode {
            self.library_mode = Some(mode);
            self.media = Value::Null;
        }
        Ok(())
    }

    pub fn reload(&mut self) {
        self.reload_due = true;
    }
    #[must_use]
    pub fn files_busy(&self) -> bool {
        self.files.is_busy()
    }
    #[must_use]
    pub fn applying(&self) -> bool {
        self.apply.pending()
    }
    #[must_use]
    pub fn saving_editor(&self) -> bool {
        self.save_intent.is_some()
    }
    /// # Errors
    /// Rejects out-of-range brightness without queuing a device write.
    pub fn set_brightness(&mut self, level: u64) -> Result<(), String> {
        if level > 100 {
            return Err("Brightness must be between 0 and 100.".into());
        }
        self.brightness = Some(level);
        Ok(())
    }
    #[must_use]
    pub fn device_busy(&self) -> bool {
        self.owner.is_busy() || self.apply.pending() || self.brightness.is_some()
    }
    pub fn take_pixels(&mut self) -> Option<Vec<u8>> {
        self.pixels.take()
    }

    fn refresh_preview(&mut self) {
        let Some(row) = self.gallery.as_ref().and_then(Gallery::selected_row) else {
            return;
        };
        let key = (row.id.clone(), row.options.clone());
        if self.preview_key.as_ref() != Some(&key) {
            let face = row.definition.clone();
            let options = row.options.clone();
            if let Err(error) = self.request_preview(face, options) {
                self.preview_error = Some(error);
            } else {
                self.preview_key = Some(key);
            }
        }
    }
    fn request_preview(&mut self, face: FaceDocument, options: Value) -> Result<(), String> {
        self.preview_token = self
            .preview_token
            .checked_add(1)
            .ok_or("Preview identifiers exhausted.")?;
        self.preview.request(self.preview_token, face, options)?;
        self.preview_due = Instant::now() + Duration::from_secs(2);
        Ok(())
    }
    /// # Errors
    /// Returns preview generation or worker submission errors.
    pub fn editor_preview(&mut self, face: FaceDocument) -> Result<(), String> {
        self.request_preview(face, json!({}))?;
        self.preview_mode = PreviewMode::Editor;
        Ok(())
    }
    /// # Errors
    /// Rejects exhausted preview generations or a closed worker.
    pub fn overlay_preview(&mut self, config: &Value) -> Result<(), String> {
        self.preview_token = self
            .preview_token
            .checked_add(1)
            .ok_or("Preview generation exhausted.")?;
        self.preview
            .request_overlay(self.preview_token, config.clone())?;
        self.preview_due = Instant::now() + Duration::from_secs(2);
        self.preview_mode = PreviewMode::Overlay;
        Ok(())
    }
    #[must_use]
    pub fn preview_refresh_due(&self) -> bool {
        self.previews_active && Instant::now() >= self.preview_due && !self.preview.is_busy()
    }
    pub fn set_previews_active(&mut self, active: bool) {
        self.previews_active = active;
    }
    pub fn close_editor_preview(&mut self) {
        self.preview_mode = PreviewMode::Gallery;
        self.preview_key = None;
        self.preview_token = self.preview_token.saturating_add(1);
        self.pixels = None;
    }
    /// # Errors
    /// Returns an invalid catalog selection or closed-preview-worker error.
    pub fn community_preview(&mut self, id: &str) -> Result<(), String> {
        let record = lumi_community::Record::from_value(&self.community_record)
            .map_err(|error| error.to_string())?;
        let entry = record.entry(id).ok_or("Choose a Face in this catalog.")?;
        self.preview_token = self
            .preview_token
            .checked_add(1)
            .ok_or("Preview generation exhausted.")?;
        self.community_preview.request_community(
            self.preview_token,
            record,
            entry,
            self.community_cache.clone(),
        )?;
        self.pixels = None;
        self.preview_mode = PreviewMode::Community;
        self.preview_error = None;
        Ok(())
    }
    #[must_use]
    pub fn community_busy(&self) -> bool {
        self.community_preview.is_busy()
    }
    #[must_use]
    pub fn community_importing(&self) -> bool {
        self.community_intent.is_some()
    }
    /// # Errors
    /// Rejects another pending file operation; applying waits for successful import.
    pub fn community_import(&mut self, id: &str, apply: bool) -> Result<(), String> {
        self.file_operation(
            "desktop.community_import",
            json!({"record":self.community_record,"id":id}),
        )?;
        self.community_intent = Some(if apply {
            SaveIntent::Apply
        } else {
            SaveIntent::Save
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::Transport;
    use lumi_face_core::library::FaceLibrary;
    use std::sync::Mutex;
    type Observed = Arc<Mutex<(Vec<String>, Value)>>;

    struct Owner {
        library: FaceLibrary,
        state: Observed,
    }
    impl Transport for Owner {
        fn request(
            &mut self,
            operation: &str,
            params: Value,
            _: &mut dyn FnMut(&str, &[Value]),
        ) -> Result<Value, String> {
            let mut state = self.state.lock().unwrap();
            state.0.push(operation.into());
            if operation == "apply_face" {
                let id = params["face_id"].as_str().ok_or("Missing Face ID")?;
                let document = self.library.get(id).map_err(|error| error.to_string())?;
                state.1 = json!({"state":"ready","face_id":id,"last_applied":{"name":document.name(),"applied_at":"2026-12-04T12:00:00Z"}});
            } else if operation == "brightness" {
                state.1["brightness"] = params["level"].clone();
            }
            Ok(state.1.clone())
        }
    }
    fn controller(resources: &Resources) -> (Controller, Observed) {
        let state = Arc::new(Mutex::new((Vec::new(), json!({"state":"disconnected"}))));
        let owner = || Owner {
            library: resources.library.clone(),
            state: Arc::clone(&state),
        };
        let files = Bridge::with_transport(
            Backend::with_owner(resources.clone(), owner())
                .with_catalog_fetch(lumi_community::bundled::Bundled),
            Arc::new(|| {}),
        )
        .unwrap();
        let bridge = Bridge::with_transport(owner(), Arc::new(|| {})).unwrap();
        let preview = Preview::start(resources.library.clone(), Arc::new(|| {})).unwrap();
        let community_preview = Preview::start(resources.library.clone(), Arc::new(|| {})).unwrap();
        (
            Controller::with_clients(
                files,
                bridge,
                preview,
                community_preview,
                resources.cache_dir.join("community/v1"),
            )
            .unwrap(),
            state,
        )
    }
    fn wait(model: &mut Controller, condition: impl Fn(&Controller) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            model.poll();
            if condition(model) {
                return;
            }
            assert!(Instant::now() < deadline, "error={:?}", model.error);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn resources(path: &std::path::Path) -> Resources {
        Resources {
            library: FaceLibrary::embedded(path.join("faces")),
            config_dir: path.into(),
            cache_dir: path.join("cache"),
            socket: path.join("unused.sock"),
            launch: None,
        }
    }

    #[test]
    fn unrelated_completions_preserve_the_other_workers_progress() {
        let root = tempfile::tempdir().unwrap();
        let (mut model, _) = controller(&resources(root.path()));
        model.status_due = Instant::now() + Duration::from_secs(60);
        model.progress = Some(Progress {
            id: 1,
            message: "Owner transfer".into(),
            fraction: 0.5,
        });
        model.progress_lane = ProgressLane::Owner;
        wait(&mut model, |model| model.gallery.is_some());
        assert_eq!(model.progress.as_ref().unwrap().message, "Owner transfer");
        model.progress = Some(Progress {
            id: 1,
            message: "File conversion".into(),
            fraction: 0.5,
        });
        model.progress_lane = ProgressLane::Files;
        model.owner.submit("status", json!({})).unwrap();
        wait(&mut model, |model| !model.owner.is_busy());
        assert_eq!(model.progress.as_ref().unwrap().message, "File conversion");
    }

    #[test]
    fn brightness_changes_keep_latest_value_without_duplicate_writes() {
        let root = tempfile::tempdir().unwrap();
        let (mut model, state) = controller(&resources(root.path()));
        model.set_brightness(80).unwrap();
        model.set_brightness(55).unwrap();
        model.set_brightness(90).unwrap();
        wait(&mut model, |model| {
            model.status["brightness"] == 90 && !model.device_busy()
        });
        assert!(model.set_brightness(101).is_err());
        assert_eq!(
            state
                .lock()
                .unwrap()
                .0
                .iter()
                .filter(|operation| *operation == "brightness")
                .count(),
            1
        );
    }

    #[test]
    fn minimized_previews_stay_idle_and_resume_without_applying_a_face() {
        let root = tempfile::tempdir().unwrap();
        let (mut model, state) = controller(&resources(root.path()));
        model.set_previews_active(false);
        wait(&mut model, |model| {
            model.gallery.is_some() && !model.files_busy()
        });
        assert_eq!(model.preview_token, 0);
        assert!(model.take_pixels().is_none());
        model.set_previews_active(true);
        wait(&mut model, |model| model.pixels.is_some());
        assert!(model.preview_token > 0);
        assert!(
            !state
                .lock()
                .unwrap()
                .0
                .iter()
                .any(|operation| operation == "apply_face")
        );
    }

    #[test]
    fn community_browsing_does_not_install_or_apply_and_import_apply_publishes_first() {
        let root = tempfile::tempdir().unwrap();
        let resources = resources(root.path());
        let (mut model, state) = controller(&resources);
        wait(&mut model, |model| {
            model.gallery.is_some() && !model.files_busy()
        });
        model
            .file_operation("desktop.community_refresh", json!({}))
            .unwrap();
        wait(&mut model, |model| {
            model.community_record.is_object() && !model.files_busy()
        });
        assert!(model.community_message.contains("bundled"));
        model.community_preview("focus-clock").unwrap();
        wait(&mut model, |model| {
            model.pixels.is_some() && !model.community_busy()
        });
        assert!(!resources.config_dir.join("faces").exists());
        model.community_import("focus-clock", false).unwrap();
        wait(&mut model, |model| {
            model.community_import_revision == 1 && !model.files_busy()
        });
        assert!(resources.library.get("user:focus-clock").is_ok());
        assert!(
            !state
                .lock()
                .unwrap()
                .0
                .iter()
                .any(|operation| operation == "apply_face")
        );
        model.community_import("warm-telemetry", true).unwrap();
        wait(&mut model, |model| {
            model.status["face_id"] == "user:warm-telemetry"
                && !model.applying()
                && !model.files_busy()
        });
        assert_eq!(model.community_import_revision, 2);
        assert_eq!(
            state
                .lock()
                .unwrap()
                .0
                .iter()
                .filter(|operation| *operation == "apply_face")
                .count(),
            1
        );
        model.community_import("missing", true).unwrap();
        wait(&mut model, |model| {
            model.error.is_some() && !model.files_busy()
        });
        assert!(!model.community_importing());
        assert_eq!(model.status["face_id"], "user:warm-telemetry");
        assert_eq!(model.community_import_revision, 2);
    }

    #[test]
    fn media_responses_preserve_device_status_and_tag_the_requested_library() {
        let root = tempfile::tempdir().unwrap();
        let (mut model, _) = controller(&resources(root.path()));
        model.status = json!({"state":"ready","brightness":75});
        model.library_mode = Some("image".into());
        model.owner_completed(
            "library",
            json!({"files":["picture.jpg"],"capacity":[{"free_kb":2048}]}),
        );
        assert_eq!(model.status["brightness"], 75);
        assert_eq!(model.media["mode"], "image");
        assert_eq!(model.capacity[0]["free_kb"], 2048);
        model.owner_completed("upload", json!({"destination":"/mnt/SDCARD/img/picture.jpg","status":{"state":"ready","brightness":75,"playing":"picture.jpg"}}));
        assert_eq!(model.status["playing"], "picture.jpg");
        assert!(model.media.is_null());
        assert!(model.notice.contains("picture.jpg"));
        model.owner_completed("delete", json!({"deleted":["picture.jpg"],"status":{"state":"ready","brightness":75,"playing":null}}));
        assert_eq!(model.status["brightness"], 75);
        assert!(model.status["playing"].is_null());
        model.owner_completed(
            "metrics",
            json!({"available":true,"samples":{"cpu.freq":{"value":4200,"unit":"MHz"}}}),
        );
        assert_eq!(model.status["brightness"], 75);
        assert_eq!(model.sensor_samples["cpu.freq"]["value"], 4200);
        let scheduled = Instant::now() + Duration::from_secs(2);
        model.status_due = scheduled;
        model.owner_completed("status", json!({"state":"ready"}));
        assert_eq!(
            model.status_due, scheduled,
            "Idle status polling must retain its interval"
        );
    }

    #[test]
    fn initial_loading_and_refresh_keep_selection_filters_without_applying_a_face() {
        let root = tempfile::tempdir().unwrap();
        let (mut model, state) = controller(&resources(root.path()));
        wait(&mut model, |model| {
            model.gallery.is_some() && !model.files_busy()
        });
        let gallery = model.gallery.as_mut().unwrap();
        gallery.filter.query = "telemetry".into();
        gallery.filter.category = "performance".into();
        gallery.reconcile_selection();
        let selected = gallery.selected.clone();
        model.reload();
        wait(&mut model, |model| !model.reload_due && !model.files_busy());
        let gallery = model.gallery.as_ref().unwrap();
        assert_eq!(gallery.selected, selected);
        assert_eq!(gallery.filter.query, "telemetry");
        assert!(
            !state
                .lock()
                .unwrap()
                .0
                .iter()
                .any(|operation| operation == "apply_face")
        );
    }

    #[test]
    fn save_apply_publishes_before_request_and_stale_overwrite_retains_saved_revision() {
        let root = tempfile::tempdir().unwrap();
        let resources = resources(root.path());
        let (mut model, state) = controller(&resources);
        wait(&mut model, |model| {
            model.gallery.is_some() && !model.files_busy()
        });
        let source = resources.library.get("builtin:telemetry").unwrap();
        let mut draft = source.as_value().clone();
        draft["name"] = json!("Saved from UI");
        model
            .save_editor(
                json!({"source_id":"builtin:telemetry","document":draft}),
                true,
            )
            .unwrap();
        wait(&mut model, |model| {
            model.status["face_id"] == "user:telemetry-edit"
                && !model.files_busy()
                && !model.applying()
        });
        assert_eq!(model.saved_revision, 1);
        assert_eq!(model.status["last_applied"]["name"], "Saved from UI");
        let original = resources.library.get("user:telemetry-edit").unwrap();
        let mut changed = original.as_value().clone();
        changed["name"] = json!("External edit");
        resources
            .library
            .replace_user(
                "user:telemetry-edit",
                &original,
                &FaceDocument::from_value(changed).unwrap(),
            )
            .unwrap();
        model.save_editor(json!({"source_id":"user:telemetry-edit","expected":original.as_value(),"document":original.as_value()}),true).unwrap();
        wait(&mut model, |model| {
            model.error.is_some() && !model.files_busy()
        });
        assert_eq!(model.saved_revision, 1);
        assert!(!model.saving_editor());
        assert!(model.error.as_deref().unwrap().contains("changed since"));
        assert_eq!(
            state
                .lock()
                .unwrap()
                .0
                .iter()
                .filter(|operation| *operation == "apply_face")
                .count(),
            1
        );
    }
}
