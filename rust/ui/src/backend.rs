//! Desktop file operations run by the background bridge, before panel requests.

use crate::bridge::{SocketTransport, Transport};
use lumi_face_core::{FaceDocument, MAX_MANIFEST_BYTES, bundle, library::FaceLibrary};
use lumi_renderer::{RenderAssets, live::LiveFace};
use lumi_settings::{desktop::DesktopStore, gallery::GalleryStore, overlay::OverlayStore};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::error::Error;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone)]
pub struct Resources {
    pub library: FaceLibrary,
    pub config_dir: PathBuf,
    pub socket: PathBuf,
    pub launch: Option<lumi_service::launcher::Launch>,
    pub cache_dir: PathBuf,
}
pub struct Backend<T = SocketTransport> {
    resources: Resources,
    owner: T,
    catalog_fetch: Box<dyn lumi_community::Fetch>,
}

impl Backend<SocketTransport> {
    #[must_use]
    pub fn new(resources: Resources) -> Self {
        let owner = SocketTransport(resources.socket.clone(), resources.launch.clone());
        Self {
            resources,
            owner,
            catalog_fetch: lumi_community::bundled::fetcher(),
        }
    }
}

impl<T: Transport> Backend<T> {
    #[must_use]
    pub fn with_owner(resources: Resources, owner: T) -> Self {
        Self {
            resources,
            owner,
            catalog_fetch: lumi_community::bundled::fetcher(),
        }
    }
    #[must_use]
    pub fn with_catalog_fetch(mut self, fetch: impl lumi_community::Fetch + 'static) -> Self {
        self.catalog_fetch = Box::new(fetch);
        self
    }

    fn overlay(&self) -> Result<OverlayStore> {
        Ok(OverlayStore::new(
            self.resources.config_dir.join("overlay.json"),
        )?)
    }
    fn gallery(&self) -> GalleryStore {
        GalleryStore::new(self.resources.config_dir.join("gallery.json"))
    }
    fn desktop(&self) -> DesktopStore {
        DesktopStore::new(self.resources.config_dir.join("gui.json"))
    }

    fn apply_positioned_media(
        &mut self,
        params: &Value,
        progress: &mut dyn FnMut(&str, &[Value]),
        video: bool,
    ) -> Result<Value> {
        only(params, &["path", "geometry", "rotate", "expected_source"])?;
        let source = Path::new(string(params, "path")?).canonicalize()?;
        let geometry = lumi_media::position::Geometry::from_value(&params["geometry"])?;
        let rotation = params
            .get("rotate")
            .map_or(Some(0), Value::as_u64)
            .filter(|rotation| matches!(rotation, 0 | 90 | 180 | 270))
            .ok_or("Invalid mounting rotation.")?;
        progress(
            "progress",
            &[
                json!(if video {
                    "Preparing positioned video…"
                } else {
                    "Rendering positioned image…"
                }),
                json!(-1.0),
            ],
        );
        let cache = lumi_media::cache::ConversionCache::new(
            self.resources.cache_dir.join("conversions/v1"),
        );
        let expected = match params.get("expected_source") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_str()
                    .ok_or("Invalid preview source fingerprint.")?,
            ),
        };
        let output = if video {
            lumi_media::prepare::positioned_video(
                &cache,
                &source,
                &geometry,
                480,
                u16::try_from(rotation)?,
                expected,
            )?
        } else {
            lumi_media::prepare::positioned_image(
                &cache,
                &source,
                &geometry,
                480,
                u16::try_from(rotation)?,
                expected,
            )?
        };
        Ok(self.owner.request("upload",json!({"path":output.path(),"mode":if video {"video"} else {"image"},"rotate":0,"play":true}),progress)?)
    }

    fn upload_video(
        &mut self,
        params: &Value,
        progress: &mut dyn FnMut(&str, &[Value]),
    ) -> Result<Value> {
        only(params, &["path", "name", "rotate", "play", "no_transcode"])?;
        let source = Path::new(string(params, "path")?).canonicalize()?;
        let rotation = params
            .get("rotate")
            .map_or(Some(0), Value::as_u64)
            .filter(|angle| matches!(angle, 0 | 90 | 180 | 270))
            .ok_or("Invalid video rotation.")?;
        let rotation = u16::try_from(rotation)?;
        let transcode = !boolean(params, "no_transcode", false)?;
        let play = boolean(params, "play", true)?;
        let name = match params.get("name") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_str().ok_or("Panel filename must be text.")?),
        };
        let lease = if transcode {
            let status = self.owner.request("connect", json!({}), progress)?;
            let dimension = |key: &str| -> Result<u16> {
                status[key]
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .ok_or_else(|| format!("Invalid owner {key}.").into())
            };
            progress("progress", &[json!("Preparing video…"), json!(-1.0)]);
            Some(lumi_media::prepare::video(
                &lumi_media::cache::ConversionCache::new(
                    self.resources.cache_dir.join("conversions/v1"),
                ),
                &source,
                dimension("width")?,
                dimension("height")?,
                rotation,
            )?)
        } else {
            None
        };
        let path = lease
            .as_ref()
            .map_or(source.as_path(), lumi_media::cache::Lease::path);
        Ok(self.owner.request(
            "upload",
            json!({"path":path,"mode":"video","name":name,
            "rotate":if transcode {0} else {rotation},"play":play}),
            progress,
        )?)
    }

    fn snapshot(&self) -> Result<Value> {
        let catalog = self.resources.library.catalog();
        let layouts = lumi_renderer::layouts::catalog(&self.resources.config_dir.join("overlays"));
        let faces: BTreeMap<_, _> = catalog
            .faces
            .into_iter()
            .map(|(id, face)| (id, face.as_value().clone()))
            .collect();
        Ok(
            json!({"faces":faces,"errors":catalog.errors,"overlay":self.overlay()?.read()?.value,
            "organization":self.gallery().read()?.value,"setup_seen":self.desktop().setup_seen()?,"layouts":layouts.specs,"layout_errors":layouts.warnings}),
        )
    }

    fn check_budget(&self, face: &FaceDocument, blobs: &BTreeMap<String, Vec<u8>>) -> Result<()> {
        let assets =
            RenderAssets::with_system_default(self.resources.library.inspect_assets(face, blobs)?)?;
        LiveFace::new(face.compile(None)?, assets, None)?.check_budget()?;
        Ok(())
    }

    fn save(&mut self, params: &Value, progress: &mut dyn FnMut(&str, &[Value])) -> Result<Value> {
        only(
            params,
            &["document", "source_id", "expected", "copy", "apply"],
        )?;
        progress("progress", &[json!("Saving Face…"), json!(-1.0)]);
        let face = FaceDocument::from_value(params["document"].clone())?;
        let copy = boolean(params, "copy", false)?;
        let apply = boolean(params, "apply", false)?;
        let source = params
            .get("source_id")
            .filter(|value| !value.is_null())
            .map(|value| value.as_str().ok_or("source_id must be text."))
            .transpose()?;
        self.check_budget(&face, &BTreeMap::new())?;
        let id = if !copy && source.is_some_and(|id| id.starts_with("user:")) {
            self.resources.library.replace_user(
                source.unwrap_or_default(),
                &FaceDocument::from_value(params["expected"].clone())?,
                &face,
            )?
        } else {
            self.resources.library.save_edited_copy(&face)?
        };
        let warning = self
            .overlay()
            .and_then(|store| Ok(store.forget_face_options(&id)?))
            .err()
            .map(|error| error.to_string());
        let options = face.normalized_options(None)?;
        // A failed apply must not turn a successful save into an apparent save
        // failure: retrying a copy would otherwise silently create duplicates.
        let applied = if apply {
            Some(self.owner.request(
                "apply_face",
                json!({"face_id":id,"options":options}),
                progress,
            ))
        } else {
            None
        };
        let (status, apply_error) = match applied {
            Some(Ok(status)) => (Some(status), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        Ok(
            json!({"id":id,"saved":true,"options":options,"warning":warning,"status":status,"apply_error":apply_error}),
        )
    }

    fn import(&self, params: &Value) -> Result<Value> {
        only(params, &["path"])?;
        let path = Path::new(string(params, "path")?);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err("Select a regular Face file.".into());
        }
        let mut bytes = Vec::new();
        file.take(bundle::MAX_BUNDLE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > bundle::MAX_BUNDLE_BYTES {
            return Err("Bundles must fit 32 MiB.".into());
        }
        let (face, blobs) = if path.extension().is_some_and(|ext| ext == "lumiface")
            || bytes.starts_with(b"PK\x03\x04")
        {
            let bundled = bundle::read_bundle_bytes(bytes)?;
            (bundled.face, bundled.assets)
        } else {
            if bytes.len() > MAX_MANIFEST_BYTES {
                return Err("Face manifest exceeds 256 KiB.".into());
            }
            (
                FaceDocument::parse(std::str::from_utf8(&bytes)?)?.with_options(None)?,
                BTreeMap::new(),
            )
        };
        self.check_budget(&face, &blobs)?;
        Ok(json!({"id":self.resources.library.import_document(&face,&blobs)?}))
    }

    fn community(
        &mut self,
        operation: &str,
        params: &Value,
        progress: &mut dyn FnMut(&str, &[Value]),
    ) -> Result<Value> {
        match operation {
            "desktop.community_refresh" => {
                only(params, &[])?;
                progress(
                    "progress",
                    &[json!("Loading a pinned community catalog…"), json!(-1.0)],
                );
                let (record, message) =
                    lumi_community::Catalog::new(self.resources.cache_dir.join("community/v1"))
                        .refresh_or_bundled(self.catalog_fetch.as_mut())?;
                Ok(json!({"record":record.as_value(),"message":message}))
            }
            "desktop.community_import" => {
                only(params, &["record", "id"])?;
                let record = lumi_community::Record::from_value(&params["record"])?;
                let entry = record
                    .entry(string(params, "id")?)
                    .ok_or("Choose a Face in this catalog.")?;
                progress(
                    "progress",
                    &[
                        json!("Verifying and importing community Face…"),
                        json!(-1.0),
                    ],
                );
                let catalog =
                    lumi_community::Catalog::new(self.resources.cache_dir.join("community/v1"));
                let id = catalog.install(
                    self.catalog_fetch.as_mut(),
                    &record,
                    &entry,
                    &self.resources.library,
                )?;
                Ok(
                    json!({"id":id,"options":self.resources.library.get(&id)?.normalized_options(None)?}),
                )
            }
            _ => Err("Unknown community operation.".into()),
        }
    }

    fn local(
        &mut self,
        operation: &str,
        params: &Value,
        progress: &mut dyn FnMut(&str, &[Value]),
    ) -> Result<Value> {
        if operation.starts_with("desktop.community_") {
            return self.community(operation, params, progress);
        }
        match operation {
            "desktop.diagnostics" => {
                only(params, &[])?;
                progress("progress", &[json!("Checking setup…"), json!(-1.0)]);
                let mut options = lumi_diagnostics::Options::new(
                    self.resources.socket.clone(),
                    cfg!(feature = "desktop"),
                );
                options.desktop = true;
                Ok(lumi_diagnostics::collect(&options).as_value())
            }
            "desktop.apply_positioned_image" => {
                self.apply_positioned_media(params, progress, false)
            }
            "desktop.apply_positioned_video" => self.apply_positioned_media(params, progress, true),
            "desktop.upload_video" => self.upload_video(params, progress),
            "desktop.overlay" => {
                only(params, &[])?;
                let layouts =
                    lumi_renderer::layouts::catalog(&self.resources.config_dir.join("overlays"));
                Ok(
                    json!({"overlay":self.overlay()?.read()?.value,"layouts":layouts.specs,"layout_errors":layouts.warnings}),
                )
            }
            "desktop.snapshot" => {
                only(params, &[])?;
                self.snapshot()
            }
            "desktop.favorite" => {
                only(params, &["id", "enabled"])?;
                Ok(self
                    .gallery()
                    .set_favorite(string(params, "id")?, boolean(params, "enabled", true)?)?)
            }
            "desktop.tags" => {
                only(params, &["id", "tags"])?;
                Ok(self
                    .gallery()
                    .set_tags(string(params, "id")?, &params["tags"])?)
            }
            "desktop.duplicate" => {
                only(params, &["id", "name", "options"])?;
                let id = string(params, "id")?;
                let name = params
                    .get("name")
                    .filter(|value| !value.is_null())
                    .map(|value| value.as_str().ok_or("name must be text."))
                    .transpose()?;
                let face = self
                    .resources
                    .library
                    .get(id)?
                    .with_options(params.get("options"))?;
                self.check_budget(&face, &BTreeMap::new())?;
                Ok(
                    json!({"id":self.resources.library.duplicate_with_options(id,name,params.get("options"))?}),
                )
            }
            "desktop.import" => self.import(params),
            "desktop.export" => {
                only(params, &["id", "path", "options", "overwrite"])?;
                let path = Path::new(string(params, "path")?);
                let id = string(params, "id")?;
                if !boolean(params, "overwrite", false)? && path.symlink_metadata().is_ok() {
                    return Err(
                        "Destination already exists. Confirm overwrite or choose another file."
                            .into(),
                    );
                }
                if path.extension().is_some_and(|ext| ext == "lumiface") {
                    self.resources.library.export_bundle_with_options(
                        id,
                        path,
                        params.get("options"),
                    )?;
                } else {
                    self.resources.library.export_json_with_options(
                        id,
                        path,
                        params.get("options"),
                    )?;
                }
                Ok(json!({"path":path}))
            }
            "desktop.save" => self.save(params, progress),
            "desktop.finish_setup" => {
                only(params, &[])?;
                self.desktop().finish_setup()?;
                Ok(json!({"setup_seen":true}))
            }
            _ => Err("Unknown desktop operation.".into()),
        }
    }
}

impl<T: Transport> Transport for Backend<T> {
    fn request(
        &mut self,
        operation: &str,
        params: Value,
        progress: &mut dyn FnMut(&str, &[Value]),
    ) -> std::result::Result<Value, String> {
        if operation.starts_with("desktop.") {
            self.local(operation, &params, progress)
                .map_err(|error| error.to_string())
        } else {
            self.owner.request(operation, params, progress)
        }
    }
}
fn string<'a>(params: &'a Value, key: &str) -> Result<&'a str> {
    params[key]
        .as_str()
        .ok_or_else(|| format!("{key} must be text.").into())
}
fn boolean(params: &Value, key: &str, fallback: bool) -> Result<bool> {
    params.get(key).map_or(Ok(fallback), |value| {
        value
            .as_bool()
            .ok_or_else(|| format!("{key} must be a boolean.").into())
    })
}
fn only(params: &Value, fields: &[&str]) -> Result<()> {
    let object = params.as_object().ok_or("Parameters must be an object.")?;
    if object.keys().any(|key| !fields.contains(&key.as_str())) {
        return Err("Unknown desktop operation parameter.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    struct Owner {
        calls: Arc<Mutex<Vec<Value>>>,
        reject: bool,
    }
    impl Transport for Owner {
        fn request(
            &mut self,
            operation: &str,
            params: Value,
            _: &mut dyn FnMut(&str, &[Value]),
        ) -> std::result::Result<Value, String> {
            self.calls
                .lock()
                .unwrap()
                .push(json!({"operation":operation,"params":params}));
            if self.reject {
                Err("Panel is unavailable.".into())
            } else {
                Ok(json!({"state":"ready"}))
            }
        }
    }
    fn backend(root: &Path, reject: bool) -> (Backend<Owner>, Arc<Mutex<Vec<Value>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let resources = Resources {
            library: FaceLibrary::embedded(root.join("faces")),
            config_dir: root.into(),
            cache_dir: root.join("cache"),
            socket: root.join("unused.sock"),
            launch: None,
        };
        (
            Backend::with_owner(
                resources,
                Owner {
                    calls: Arc::clone(&calls),
                    reject,
                },
            ),
            calls,
        )
    }
    fn call(
        backend: &mut Backend<Owner>,
        operation: &str,
        params: Value,
    ) -> std::result::Result<Value, String> {
        backend.request(operation, params, &mut |_, _| {})
    }

    #[test]
    fn positioned_image_is_prepared_before_upload_and_changed_preview_sources_are_rejected() {
        use sha2::{Digest, Sha256};
        struct ImageOwner {
            calls: Arc<Mutex<Vec<Value>>>,
        }
        impl Transport for ImageOwner {
            fn request(
                &mut self,
                operation: &str,
                params: Value,
                _: &mut dyn FnMut(&str, &[Value]),
            ) -> std::result::Result<Value, String> {
                assert_eq!(operation, "upload");
                assert_eq!(params["mode"], "image");
                assert_eq!(params["rotate"], 0);
                assert_eq!(params["play"], true);
                let bytes = std::fs::read(params["path"].as_str().unwrap()).unwrap();
                assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
                assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 480);
                assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 480);
                self.calls.lock().unwrap().push(params);
                Ok(json!({"destination":"/mnt/SDCARD/img/test.jpg","status":{"state":"ready"}}))
            }
        }
        let root = tempfile::tempdir().unwrap();
        let (existing, _) = backend(root.path(), false);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut backend = Backend::with_owner(
            existing.resources,
            ImageOwner {
                calls: Arc::clone(&calls),
            },
        );
        let path = root.path().join("source.png");
        let bytes = include_bytes!("../../media/fixtures/rgba.png");
        std::fs::write(&path, bytes).unwrap();
        let params = json!({"path":path,"geometry":{"src_w":2,"src_h":3,"scale":160,"offset":[0,0]},"rotate":90,"expected_source":format!("{:x}",Sha256::digest(bytes))});
        backend
            .request(
                "desktop.apply_positioned_image",
                params.clone(),
                &mut |_, _| {},
            )
            .unwrap();
        assert_eq!(calls.lock().unwrap().len(), 1);
        std::fs::write(&path, b"changed after preview").unwrap();
        assert!(
            backend
                .request("desktop.apply_positioned_image", params, &mut |_, _| {})
                .unwrap_err()
                .contains("changed since preview")
        );
        assert_eq!(calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn positioned_video_is_fully_prepared_before_one_upload_and_stale_sources_never_upload() {
        use sha2::{Digest, Sha256};
        struct VideoOwner {
            calls: usize,
        }
        impl Transport for VideoOwner {
            fn request(
                &mut self,
                operation: &str,
                params: Value,
                _: &mut dyn FnMut(&str, &[Value]),
            ) -> std::result::Result<Value, String> {
                assert_eq!(operation, "upload");
                assert_eq!(params["mode"], "video");
                assert_eq!(params["rotate"], 0);
                assert_eq!(params["play"], true);
                let mut file = std::fs::File::open(params["path"].as_str().unwrap()).unwrap();
                let movie = lumi_media::mp4_source::inspect(&mut file).unwrap();
                assert_eq!((movie.width, movie.height), (480, 480));
                self.calls += 1;
                Ok(
                    json!({"destination":"/mnt/SDCARD/video/positioned.mp4","status":{"state":"ready"}}),
                )
            }
        }
        let root = tempfile::tempdir().unwrap();
        let (existing, _) = backend(root.path(), false);
        let mut backend = Backend::with_owner(existing.resources, VideoOwner { calls: 0 });
        let path = root.path().join("source.gif");
        let bytes = include_bytes!("../../media/fixtures/variable-delay.gif");
        std::fs::write(&path, bytes).unwrap();
        let params = json!({"path":path,"geometry":{"src_w":16,"src_h":16,"scale":1,"offset":[3,-5]},"rotate":90,"expected_source":format!("{:x}",Sha256::digest(bytes))});
        backend
            .request(
                "desktop.apply_positioned_video",
                params.clone(),
                &mut |_, _| {},
            )
            .unwrap();
        assert_eq!(backend.owner.calls, 1);
        std::fs::write(&path, b"changed after preview").unwrap();
        assert!(
            backend
                .request("desktop.apply_positioned_video", params, &mut |_, _| {})
                .unwrap_err()
                .contains("changed since preview")
        );
        assert_eq!(backend.owner.calls, 1);
    }

    #[test]
    fn video_preparation_finishes_before_upload_and_failures_never_upload() {
        struct VideoOwner {
            calls: Arc<Mutex<Vec<String>>>,
        }
        impl Transport for VideoOwner {
            fn request(
                &mut self,
                operation: &str,
                params: Value,
                _: &mut dyn FnMut(&str, &[Value]),
            ) -> std::result::Result<Value, String> {
                self.calls.lock().unwrap().push(operation.into());
                match operation {
                    "connect" => Ok(json!({"width":16,"height":16,"state":"ready"})),
                    "upload" => {
                        assert_eq!(params["mode"], "video");
                        assert_eq!(params["rotate"], 0);
                        assert_eq!(params["play"], false);
                        assert_eq!(params["name"], "custom.mp4");
                        let path = Path::new(params["path"].as_str().unwrap());
                        let mut file = std::fs::File::open(path).unwrap();
                        let movie = lumi_media::mp4_source::inspect(&mut file).unwrap();
                        assert_eq!(movie.width, 16);
                        assert_eq!(movie.height, 16);
                        Ok(
                            json!({"destination":"/mnt/SDCARD/video/custom.mp4","status":{"state":"ready"}}),
                        )
                    }
                    _ => panic!("Unexpected panel request: {operation}"),
                }
            }
        }
        let root = tempfile::tempdir().unwrap();
        let (existing, _) = backend(root.path(), false);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut backend = Backend::with_owner(
            existing.resources,
            VideoOwner {
                calls: Arc::clone(&calls),
            },
        );
        let source = root.path().join("animation.gif");
        std::fs::write(
            &source,
            include_bytes!("../../media/fixtures/variable-delay.gif"),
        )
        .unwrap();
        let params = json!({"path":source,"name":"custom.mp4","rotate":90,"play":false});
        let mut progress = Vec::new();
        backend
            .request("desktop.upload_video", params, &mut |_, args| {
                progress.push(args[0].clone());
            })
            .unwrap();
        assert!(progress.iter().any(|message| message == "Preparing video…"));
        assert_eq!(*calls.lock().unwrap(), vec!["connect", "upload"]);
        assert_eq!(
            std::fs::read(&source).unwrap(),
            include_bytes!("../../media/fixtures/variable-delay.gif")
        );
        std::fs::write(&source, b"broken video").unwrap();
        assert!(
            backend
                .request(
                    "desktop.upload_video",
                    json!({"path":source}),
                    &mut |_, _| {}
                )
                .is_err()
        );
        assert_eq!(*calls.lock().unwrap(), vec!["connect", "upload", "connect"]);
    }

    #[test]
    fn editor_save_and_overwrite_remain_successful_when_subsequent_apply_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (mut backend, calls) = backend(dir.path(), true);
        let source = backend.resources.library.get("builtin:telemetry").unwrap();
        let mut draft = source.as_value().clone();
        draft["name"] = json!("My telemetry");
        let saved = call(
            &mut backend,
            "desktop.save",
            json!({"document":draft,"source_id":"builtin:telemetry","apply":true}),
        )
        .unwrap();
        assert_eq!(saved["saved"], true);
        assert_eq!(saved["apply_error"], "Panel is unavailable.");
        let id = saved["id"].as_str().unwrap();
        assert_eq!(id, "user:telemetry-edit");
        let original = backend.resources.library.get(id).unwrap();
        let mut config = backend.overlay().unwrap().read().unwrap().value;
        config["face_options"][id] = json!({"frequency_unit":"GHz"});
        backend.overlay().unwrap().write(&config).unwrap();
        let mut edited = original.as_value().clone();
        edited["name"] = json!("Overwritten");
        let result = call(
            &mut backend,
            "desktop.save",
            json!({"document":edited,"source_id":id,"expected":original.as_value()}),
        )
        .unwrap();
        assert_eq!(result["id"], id);
        assert_eq!(
            backend.resources.library.get(id).unwrap().name(),
            "Overwritten"
        );
        assert!(
            backend.overlay().unwrap().read().unwrap().value["face_options"]
                .get(id)
                .is_none()
        );
        assert_eq!(backend.resources.library.catalog().faces.len(), 18);
        assert!(call(&mut backend,"desktop.save",json!({"document":edited,"source_id":id,"expected":original.as_value(),"apply":true})).is_err());
        assert_eq!(calls.lock().unwrap().len(), 1);
        assert!(!dir.path().join("application.json").exists());
    }

    #[test]
    fn bundle_budget_failure_does_not_publish_face_or_font_assets() {
        let dir = tempfile::tempdir().unwrap();
        let (mut backend, calls) = backend(dir.path(), false);
        let mut value = backend
            .resources
            .library
            .get("builtin:telemetry")
            .unwrap()
            .as_value()
            .clone();
        value["id"] = json!("complex");
        value["layout"]["widgets"] = json!([
            {"type":"plate","rect":[0,0,1,480],"radius":0,"alpha":255,"color":"#FFFFFF"},
            {"type":"plate","rect":[2,0,1,480],"radius":0,"alpha":255,"color":"#FFFFFF"},
        ]);
        let face = FaceDocument::from_value(value)
            .unwrap()
            .with_options(Some(&json!({"font_family":"builtin:inter"})))
            .unwrap();
        let blobs = backend
            .resources
            .library
            .inspect_assets(&face, &BTreeMap::new())
            .unwrap();
        let path = dir.path().join("rejected.lumiface");
        bundle::write_bundle(&path, &face, &blobs, None).unwrap();
        let error = call(&mut backend, "desktop.import", json!({"path":path})).unwrap_err();
        assert!(error.contains("350"), "{error}");
        assert!(!dir.path().join("faces").exists());
        assert!(!dir.path().join("face-assets").exists());
        assert_eq!(calls.lock().unwrap().len(), 0);
    }

    #[test]
    fn bundle_sniffing_and_snapshot_keep_offline_gallery_and_import_idempotence() {
        let dir = tempfile::tempdir().unwrap();
        let (mut backend, calls) = backend(dir.path(), false);
        let face = backend
            .resources
            .library
            .get("builtin:telemetry")
            .unwrap()
            .with_options(Some(
                &json!({"font_family":"builtin:inter","frequency_unit":"GHz"}),
            ))
            .unwrap();
        let blobs = backend
            .resources
            .library
            .inspect_assets(&face, &BTreeMap::new())
            .unwrap();
        let path = dir.path().join("face.data");
        bundle::write_bundle(&path, &face, &blobs, None).unwrap();
        for _ in 0..2 {
            assert_eq!(
                call(&mut backend, "desktop.import", json!({"path":path})).unwrap()["id"],
                "user:telemetry"
            );
        }
        call(
            &mut backend,
            "desktop.favorite",
            json!({"id":"user:telemetry","enabled":true}),
        )
        .unwrap();
        call(
            &mut backend,
            "desktop.tags",
            json!({"id":"user:telemetry","tags":[" RGB "]}),
        )
        .unwrap();
        let snapshot = call(&mut backend, "desktop.snapshot", json!({})).unwrap();
        assert_eq!(snapshot["faces"].as_object().unwrap().len(), 18);
        assert_eq!(
            snapshot["organization"]["tags"]["user:telemetry"],
            json!(["rgb"])
        );
        assert_eq!(snapshot["setup_seen"], false);
        call(&mut backend, "desktop.finish_setup", json!({})).unwrap();
        assert_eq!(
            call(&mut backend, "desktop.snapshot", json!({})).unwrap()["setup_seen"],
            true
        );
        assert_eq!(calls.lock().unwrap().len(), 0);
    }
}
