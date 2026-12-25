//! Journaled private-installation activation. OS operations are injected so
//! failure recovery can be qualified without replacing a working panel owner.
use crate::{atomic_write, invalid};
use fs2::FileExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, symlink},
    path::{Path, PathBuf},
};

mod uninstall;
pub use uninstall::{LingerPolicy, UninstallOptions, UninstallRuntime};

#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    pub config: PathBuf,
    pub launcher: PathBuf,
    pub unit: PathBuf,
    pub desktop: PathBuf,
}
impl Paths {
    #[must_use]
    pub fn in_home(home: &Path, data_home: Option<&Path>) -> Self {
        let data = data_home
            .filter(|path| path.is_absolute())
            .map_or_else(|| home.join(".local/share"), Path::to_owned);
        Self {
            root: home.join(".local/share/lumi"),
            config: home.join(".config/lumi"),
            launcher: home.join(".local/bin/lumi"),
            unit: home.join(".config/systemd/user/lumi.service"),
            desktop: data.join("applications/lumi.desktop"),
        }
    }
    fn current(&self) -> PathBuf {
        self.root.join("current")
    }
    fn previous(&self) -> PathBuf {
        self.root.join("previous")
    }
    fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }
    fn journal(&self) -> PathBuf {
        self.root.join("activation.json")
    }
}
/// All service/system mutations are confined to this integration boundary.
#[allow(clippy::missing_errors_doc)] // Each OS hook returns its underlying preparation, service or health failure.
pub trait Runtime {
    fn preflight(&mut self) -> io::Result<()>;
    fn stage(&mut self, candidate: &Path, source: &Path) -> io::Result<()>;
    fn verify(&mut self, candidate: &Path, new: bool) -> io::Result<Value>;
    fn prepare_system(&mut self, source: &Path, configure: bool) -> io::Result<()>;
    fn running(&mut self) -> io::Result<bool>;
    fn running_target(&mut self, target: &Path) -> io::Result<bool>;
    fn manual_owner(&mut self) -> io::Result<bool>;
    fn snapshot_setup(&mut self) -> io::Result<Value>;
    fn configure_unit(&mut self, template: &str) -> io::Result<()>;
    fn restore_setup(&mut self, snapshot: &Value) -> io::Result<()>;
    fn stop(&mut self) -> io::Result<()>;
    fn start(&mut self) -> io::Result<()>;
    fn wait_healthy(&mut self, candidate: &Path, metadata: &Value) -> io::Result<()>;
    fn enable(&mut self) -> io::Result<()>;
}
fn lock(path: &Path, wait: bool) -> io::Result<File> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Installation lock has no parent."))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)?;
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Installation lock is not a regular file."));
    }
    if wait {
        file.lock_exclusive()?;
    } else {
        file.try_lock_exclusive()
            .map_err(|_| io::Error::other("Another Lumi install or activation is in progress."))?;
    }
    Ok(file)
}
fn atomic_link(path: &Path, target: Option<&Path>) -> io::Result<()> {
    let Some(target) = target else {
        return match fs::remove_file(path) {
            Ok(()) => path
                .parent()
                .map_or(Ok(()), |parent| File::open(parent)?.sync_all()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
    };
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Installation pointer has no parent."))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)?;
    let directory = tempfile::Builder::new()
        .prefix(".lumi-link-")
        .tempdir_in(parent)?;
    let staged = directory.path().join("link");
    symlink(target, &staged)?;
    fs::rename(staged, path)?;
    File::open(parent)?.sync_all()
}
/// Escape both Desktop Entry strings and quoted Exec arguments.
/// # Errors
/// Rejects non-UTF-8, relative or control-containing launcher paths.
pub fn desktop_entry(launcher: &Path) -> io::Result<String> {
    let command = launcher
        .to_str()
        .filter(|text| {
            launcher.is_absolute() && !text.contains('=') && !text.chars().any(|ch| ch < ' ')
        })
        .ok_or_else(|| {
            invalid(
                "The desktop launcher needs an absolute path without control characters or '='.",
            )
        })?;
    let mut quoted = String::from("\"");
    for ch in command.replace('%', "%%").chars() {
        if matches!(ch, '\\' | '"' | '`' | '$') {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    quoted.push('"');
    let quoted = quoted.replace('\\', "\\\\");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Lumi\nComment=Customize your LCD panel with Faces, media, and sensors\nExec=/usr/bin/env -- {quoted} gui\nIcon=video-display\nTerminal=false\nCategories=Utility;HardwareSettings;\nKeywords=LCD;cooler;display;sensors;\nX-Lumi-Managed=true\n"
    ))
}
fn managed_desktop(text: &str) -> bool {
    text.len() <= 65536 && text.lines().any(|line| line == "X-Lumi-Managed=true")
}
pub struct Installation<R> {
    pub paths: Paths,
    pub runtime: R,
}
impl<R: Runtime> Installation<R> {
    fn managed(&self, path: &Path) -> bool {
        let Ok(path) = path.canonicalize() else {
            return false;
        };
        path == self
            .paths
            .root
            .join("venv")
            .canonicalize()
            .unwrap_or_else(|_| self.paths.root.join("venv"))
            || self
                .paths
                .versions()
                .canonicalize()
                .is_ok_and(|versions| path.parent() == Some(versions.as_path()))
    }
    fn pointer(&self, path: &Path) -> io::Result<Option<PathBuf>> {
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
            Ok(metadata) if metadata.file_type().is_symlink() => {
                let target = path.canonicalize()?;
                if !self.managed(&target) {
                    return Err(invalid("Unexpected installation target."));
                }
                Ok(Some(target))
            }
            Ok(_) => Err(invalid(
                "Expected an installation symlink; leaving this path untouched.",
            )),
        }
    }
    fn desktop_snapshot(&self) -> io::Result<Value> {
        let path = &self.paths.desktop;
        let text = match fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
            Ok(metadata) => {
                if !metadata.is_file() {
                    return Err(invalid("Refusing to replace an unmanaged desktop entry."));
                }
                let bytes = crate::read(path, 65536, false)?;
                let text =
                    String::from_utf8(bytes).map_err(|_| invalid("Desktop entry is not UTF-8."))?;
                if !managed_desktop(&text) {
                    return Err(invalid("Refusing to replace an unmanaged desktop entry."));
                }
                Some(text)
            }
        };
        Ok(json!({"path":path,"text":text}))
    }
    fn active(&self) -> io::Result<Option<PathBuf>> {
        desktop_entry(&self.paths.launcher)?;
        self.desktop_snapshot()?;
        let mut current = self.pointer(&self.paths.current())?;
        if current.is_none() && self.paths.root.join("venv/bin/lumi").is_file() {
            current = Some(self.paths.root.join("venv"));
        }
        match fs::symlink_metadata(&self.paths.launcher) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(metadata) => {
                if !metadata.file_type().is_symlink() {
                    return Err(invalid("Refusing to replace an unmanaged launcher."));
                }
                let target = self.paths.launcher.canonicalize()?;
                if target.file_name().is_none_or(|name| name != "lumi")
                    || target.parent().is_none_or(|path| {
                        path.file_name().is_none_or(|name| name != "bin")
                            || path.parent().is_none_or(|path| !self.managed(path))
                    })
                {
                    return Err(invalid(
                        "Refusing to replace a launcher outside this installation.",
                    ));
                }
            }
        }
        Ok(current)
    }
    fn snapshot(&mut self, configure: bool) -> io::Result<Value> {
        let running = self.runtime.running()?;
        if !running && self.runtime.manual_owner()? {
            return Err(invalid(
                "Stop the manually started owner with 'lumi service stop', then retry.",
            ));
        }
        let current = self.active()?;
        if running && current.is_none() {
            return Err(invalid(
                "The active service is outside this managed installation; stop it before installing.",
            ));
        }
        if running
            && let Some(target) = &current
            && !self.runtime.running_target(target)?
        {
            return Err(invalid(
                "The active service is outside this managed installation; stop it before installing.",
            ));
        }
        Ok(
            json!({"schema_version":1,"current":current,"previous":self.pointer(&self.paths.previous())?,
            "launcher":fs::read_link(&self.paths.launcher).ok(),"running":running,"start_requested":configure,
            "desktop":self.desktop_snapshot()?,"setup":if configure{self.runtime.snapshot_setup()?}else{Value::Null}}),
        )
    }
    fn restore_snapshot(&mut self, snapshot: &Value) -> io::Result<()> {
        self.ensure_recovery_owner(snapshot)?;
        let mut errors = Vec::new();
        if (snapshot["running"] == true || snapshot["start_requested"] == true)
            && let Err(error) = self.runtime.stop()
        {
            errors.push(error.to_string());
        }
        if !snapshot["setup"].is_null()
            && let Err(error) = self.runtime.restore_setup(&snapshot["setup"])
        {
            errors.push(error.to_string());
        }
        for (path, key) in [
            (self.paths.current(), "current"),
            (self.paths.previous(), "previous"),
            (self.paths.launcher.clone(), "launcher"),
        ] {
            atomic_link(&path, snapshot[key].as_str().map(Path::new))?;
        }
        if let Some(text) = snapshot["desktop"]["text"].as_str() {
            atomic_write(&self.paths.desktop, text.as_bytes())?;
        } else if !snapshot["desktop"].is_null()
            && fs::symlink_metadata(&self.paths.desktop).is_ok()
        {
            fs::remove_file(&self.paths.desktop)?;
            if let Some(parent) = self.paths.desktop.parent() {
                File::open(parent)?.sync_all()?;
            }
        }
        if snapshot["running"] == true {
            let current = snapshot["current"]
                .as_str()
                .ok_or_else(|| invalid("Recovery has no previous environment to restart."))?;
            let result = (|| {
                let metadata = self.runtime.verify(Path::new(current), false)?;
                self.runtime.start()?;
                self.runtime.wait_healthy(Path::new(current), &metadata)
            })();
            if let Err(error) = result {
                errors.push(error.to_string());
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(io::Error::other(errors.join("; ")))
        }
    }
    fn ensure_recovery_owner(&mut self, snapshot: &Value) -> io::Result<()> {
        if !self.runtime.running()? {
            if self.runtime.manual_owner()? {
                return Err(invalid(
                    "A manually started owner blocks recovery; stop it before retrying.",
                ));
            }
            return Ok(());
        }
        // An interrupted activation may still run the saved version or already
        // run the selected candidate. Neither a journal nor a pointer alone is
        // authority to stop an unrelated package/system owner.
        let current = self.paths.current().canonicalize().ok();
        for target in [
            current.as_deref(),
            snapshot["current"].as_str().map(Path::new),
            snapshot["previous"].as_str().map(Path::new),
        ]
        .into_iter()
        .flatten()
        {
            if self.managed(target) && self.runtime.running_target(target).unwrap_or(false) {
                return Ok(());
            }
        }
        Err(invalid(
            "The active service is outside this managed installation; recovery journal is retained.",
        ))
    }
    fn validate_snapshot(&self, snapshot: &Value) -> io::Result<()> {
        if snapshot["schema_version"].as_u64() != Some(1)
            || snapshot["running"].as_bool().is_none()
            || snapshot["start_requested"].as_bool().is_none()
        {
            return Err(invalid(
                "Unsupported activation journal; leave it in place for recovery.",
            ));
        }
        for key in ["current", "previous"] {
            if !snapshot.get(key).is_some_and(Value::is_null)
                && !snapshot[key]
                    .as_str()
                    .is_some_and(|path| self.managed(Path::new(path)))
            {
                return Err(invalid(
                    "Activation journal contains an unmanaged environment.",
                ));
            }
        }
        if let Some(launcher) = snapshot["launcher"].as_str() {
            let launcher = Path::new(launcher);
            let target = if launcher.is_absolute() {
                launcher.to_owned()
            } else {
                self.paths
                    .launcher
                    .parent()
                    .unwrap_or(Path::new("/"))
                    .join(launcher)
            };
            if target.file_name().is_none_or(|name| name != "lumi")
                || target.parent().is_none_or(|path| {
                    path.file_name().is_none_or(|name| name != "bin")
                        || path.parent().is_none_or(|path| !self.managed(path))
                })
            {
                return Err(invalid(
                    "Activation journal contains an unmanaged launcher.",
                ));
            }
        } else if !snapshot.get("launcher").is_some_and(Value::is_null) {
            return Err(invalid("Invalid launcher in activation journal."));
        }
        let desktop = &snapshot["desktop"];
        if !desktop.is_null()
            && (desktop["path"] != json!(self.paths.desktop)
                || desktop.as_object().is_none_or(|object| {
                    object.len() != 2
                        || !object.contains_key("text")
                        || !object.contains_key("path")
                })
                || (!desktop["text"].is_null()
                    && !desktop["text"].as_str().is_some_and(managed_desktop)))
        {
            return Err(invalid(
                "Invalid desktop entry in activation journal; retain the original data directory.",
            ));
        }
        let setup = &snapshot["setup"];
        if !setup.is_null()
            && (setup.as_object().is_none_or(|object| object.len() != 3)
                || setup["enabled"].as_bool().is_none()
                || ["link", "text"].iter().any(|key| {
                    !setup
                        .get(key)
                        .is_some_and(|value| value.is_null() || value.is_string())
                }))
        {
            return Err(invalid("Invalid service setup in activation journal."));
        }
        Ok(())
    }
    fn recover_locked(&mut self) -> io::Result<bool> {
        let path = self.paths.journal();
        if !path.exists() {
            return Ok(false);
        }
        let snapshot: Value = serde_json::from_slice(&crate::read(&path, 256 * 1024, false)?)?;
        self.validate_snapshot(&snapshot)?;
        self.restore_snapshot(&snapshot)?;
        fs::remove_file(path)?;
        File::open(&self.paths.root)?.sync_all()?;
        Ok(true)
    }
    fn activate(
        &mut self,
        target: &Path,
        metadata: &Value,
        configure: bool,
        template: Option<&str>,
    ) -> io::Result<()> {
        let snapshot = self.snapshot(configure)?;
        atomic_write(&self.paths.journal(), &serde_json::to_vec(&snapshot)?)?;
        let result = (|| {
            if snapshot["running"] == true {
                self.runtime.stop()?;
            }
            if configure {
                self.runtime.configure_unit(
                    template.ok_or_else(|| invalid("Missing service unit template."))?,
                )?;
            }
            atomic_link(&self.paths.current(), Some(target))?;
            atomic_link(
                &self.paths.launcher,
                Some(&self.paths.current().join("bin/lumi")),
            )?;
            atomic_write(
                &self.paths.desktop,
                desktop_entry(&self.paths.launcher)?.as_bytes(),
            )?;
            if snapshot["running"] == true || configure {
                self.runtime.start()?;
                self.runtime.wait_healthy(target, metadata)?;
            }
            if configure {
                self.runtime.enable()?;
            }
            atomic_link(
                &self.paths.previous(),
                snapshot["current"].as_str().map(Path::new),
            )?;
            fs::remove_file(self.paths.journal())?;
            File::open(&self.paths.root)?.sync_all()
        })();
        if let Err(error) = result {
            match self.restore_snapshot(&snapshot) {
                Ok(()) => {
                    fs::remove_file(self.paths.journal())?;
                    File::open(&self.paths.root)?.sync_all()?;
                    Err(error)
                }
                Err(recovery) => Err(io::Error::other(format!(
                    "Activation failed ({error}); automatic recovery also failed ({recovery}). Previous environments are intact; recovery details remain in {}.",
                    self.paths.journal().display()
                ))),
            }
        } else {
            Ok(())
        }
    }
    /// Stage and verify before taking the short activation lock or stopping an owner.
    /// # Errors
    /// Rejects unsafe installations and preserves the journal on failed recovery.
    pub fn install(
        &mut self,
        source: &Path,
        configure: bool,
        template: Option<&str>,
    ) -> io::Result<PathBuf> {
        self.runtime.preflight()?;
        let _install = lock(&self.paths.root.join("install.lock"), false)?;
        {
            let _activation = lock(&self.paths.root.join("activation.lock"), true)?;
            self.recover_locked()?;
            self.snapshot(configure)?;
        }
        if fs::symlink_metadata(self.paths.versions())
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(invalid("The versions directory must not be a symlink."));
        }
        fs::create_dir_all(self.paths.versions())?;
        let identifier = tempfile::NamedTempFile::new_in(self.paths.versions())?;
        let suffix = format!(
            "{:x}",
            Sha256::digest(identifier.path().as_os_str().as_encoded_bytes())
        );
        let candidate = self.paths.versions().join(format!(
            "{}-{}",
            chrono::Utc::now().format("%Y%m%dT%H%M%S"),
            &suffix[..12]
        ));
        fs::create_dir(&candidate)?;
        let result = (|| {
            self.runtime.stage(&candidate, source)?;
            let metadata = self.runtime.verify(&candidate, true)?;
            if !metadata.is_object() || metadata["version"].as_str().is_none() {
                return Err(invalid("Invalid verified installation metadata."));
            }
            let mut record = metadata.clone();
            record["schema_version"] = json!(1);
            atomic_write(
                &candidate.join("lumi-install.json"),
                &serde_json::to_vec(&record)?,
            )?;
            self.runtime.prepare_system(source, configure)?;
            let _activation = lock(&self.paths.root.join("activation.lock"), true)?;
            self.activate(&candidate, &metadata, configure, template)?;
            Ok(candidate.clone())
        })();
        if result.is_err()
            && !self.paths.journal().exists()
            && self.paths.current().canonicalize().ok().as_ref() != Some(&candidate)
        {
            let _ = fs::remove_dir_all(&candidate);
        }
        result
    }
    /// Recover an interrupted activation or switch to the verified prior version.
    /// # Errors
    /// Rejects missing/unhealthy rollback targets without switching to them.
    pub fn rollback(&mut self) -> io::Result<PathBuf> {
        let _install = lock(&self.paths.root.join("install.lock"), false)?;
        let _activation = lock(&self.paths.root.join("activation.lock"), true)?;
        if self.recover_locked()? {
            return self
                .active()?
                .ok_or_else(|| invalid("No active installation after recovery."));
        }
        let previous = self
            .pointer(&self.paths.previous())?
            .ok_or_else(|| invalid("No previous Lumi installation is available for rollback."))?;
        let metadata = self.runtime.verify(&previous, false)?;
        self.activate(&previous, &metadata, false, None)?;
        Ok(previous)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(clippy::struct_excessive_bools)] // Independent service and injected failure states in the test runtime.
    struct Fake {
        paths: Paths,
        calls: Vec<&'static str>,
        running: bool,
        manual: bool,
        foreign_owner: bool,
        failure: Option<&'static str>,
        old: Option<PathBuf>,
        health_failure: bool,
        recovery_failure: bool,
    }
    impl Fake {
        fn call(&mut self, name: &'static str) -> io::Result<()> {
            self.calls.push(name);
            if self.failure == Some(name) {
                self.failure = None;
                return Err(io::Error::other(format!("simulated {name} failure")));
            }
            Ok(())
        }
    }
    impl Runtime for Fake {
        fn preflight(&mut self) -> io::Result<()> {
            self.call("preflight")
        }
        fn stage(&mut self, candidate: &Path, _: &Path) -> io::Result<()> {
            self.call("stage")?;
            let activation = File::open(self.paths.root.join("activation.lock"))?;
            FileExt::try_lock_shared(&activation)?;
            FileExt::unlock(&activation)?;
            if let Some(old) = &self.old {
                assert_eq!(self.paths.launcher.canonicalize()?, old.join("bin/lumi"));
            }
            fs::create_dir_all(candidate.join("bin"))?;
            fs::write(candidate.join("bin/lumi"), b"native fixture")
        }
        fn verify(&mut self, candidate: &Path, _: bool) -> io::Result<Value> {
            self.call("verify")?;
            let bytes = crate::read(&candidate.join("bin/lumi"), 65536, false)?;
            Ok(
                json!({"version":"test-rust","runtime":"rust-native","control_api":true,"pid_health":true,"binary_sha256":format!("{:x}",Sha256::digest(bytes))}),
            )
        }
        fn prepare_system(&mut self, _: &Path, _: bool) -> io::Result<()> {
            self.call("prepare")
        }
        fn running(&mut self) -> io::Result<bool> {
            Ok(self.running)
        }
        fn running_target(&mut self, _: &Path) -> io::Result<bool> {
            Ok(!self.foreign_owner)
        }
        fn manual_owner(&mut self) -> io::Result<bool> {
            Ok(self.manual)
        }
        fn snapshot_setup(&mut self) -> io::Result<Value> {
            Ok(
                json!({"enabled":false,"link":null,"text":fs::read_to_string(&self.paths.unit).ok()}),
            )
        }
        fn configure_unit(&mut self, template: &str) -> io::Result<()> {
            self.call("configure")?;
            atomic_write(&self.paths.unit, template.as_bytes())
        }
        fn restore_setup(&mut self, snapshot: &Value) -> io::Result<()> {
            self.call("restore_setup")?;
            if let Some(text) = snapshot["text"].as_str() {
                atomic_write(&self.paths.unit, text.as_bytes())?;
            } else if self.paths.unit.exists() {
                fs::remove_file(&self.paths.unit)?;
            }
            Ok(())
        }
        fn stop(&mut self) -> io::Result<()> {
            self.call("stop")?;
            self.running = false;
            Ok(())
        }
        fn start(&mut self) -> io::Result<()> {
            self.call("start")?;
            self.running = true;
            Ok(())
        }
        fn wait_healthy(&mut self, candidate: &Path, _: &Value) -> io::Result<()> {
            self.call("health")?;
            if (self.health_failure && Some(candidate) != self.old.as_deref())
                || (self.recovery_failure && Some(candidate) == self.old.as_deref())
            {
                return Err(io::Error::other("simulated unhealthy owner"));
            }
            Ok(())
        }
        fn enable(&mut self) -> io::Result<()> {
            self.call("enable")
        }
    }
    impl UninstallRuntime for Fake {
        fn check_uninstall_service(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn uninstall_owner(&mut self, _: Option<&Path>) -> io::Result<bool> {
            if (self.running || self.manual) && self.foreign_owner {
                return Err(io::Error::other("foreign owner"));
            }
            Ok(self.running || self.manual)
        }
        fn prepare_uninstall(&mut self, options: &UninstallOptions) -> io::Result<Value> {
            self.call("uninstall_prepare")?;
            Ok(
                json!({"purge":options.purge,"keep_udev":options.keep_udev,"linger":format!("{:?}", options.linger)}),
            )
        }
        fn stop_uninstall_owner(&mut self, target: Option<&Path>) -> io::Result<()> {
            self.uninstall_owner(target)?;
            self.call("uninstall_stop")?;
            self.running = false;
            self.manual = false;
            Ok(())
        }
        fn remove_install_setup(&mut self, _: &Value) -> io::Result<()> {
            self.call("uninstall_setup")?;
            for name in ["install.lock", "activation.lock"] {
                let held = File::open(self.paths.root.join(name))?;
                assert!(FileExt::try_lock_exclusive(&held).is_err());
            }
            if self.paths.unit.exists() {
                fs::remove_file(&self.paths.unit)?;
            }
            Ok(())
        }
    }
    fn manager(home: &Path) -> Installation<Fake> {
        let paths = Paths::in_home(home, None);
        let runtime = Fake {
            paths: paths.clone(),
            calls: Vec::new(),
            running: false,
            manual: false,
            foreign_owner: false,
            failure: None,
            old: None,
            health_failure: false,
            recovery_failure: false,
        };
        Installation { paths, runtime }
    }
    fn initial(manager: &mut Installation<Fake>) -> PathBuf {
        let old = manager
            .install(Path::new("unused source"), false, None)
            .unwrap();
        manager.runtime.old = Some(old.clone());
        old
    }
    fn user_data(manager: &Installation<Fake>) -> Vec<PathBuf> {
        let paths = vec![
            manager.paths.config.join("overlay.json"),
            manager.paths.root.join("faces/mine.json"),
            manager.paths.root.join("media/mine.mp4"),
        ];
        for path in &paths {
            atomic_write(path, b"private user data").unwrap();
        }
        paths
    }
    #[test]
    fn uninstall_stops_owned_unit_or_manual_owner_and_preserves_personal_setup() {
        for manual in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let mut manager = manager(home.path());
            initial(&mut manager);
            let data = user_data(&manager);
            atomic_write(&manager.paths.unit, b"private unit").unwrap();
            atomic_write(
                &manager.paths.root.join("venv/bin/lumi"),
                b"legacy source reference",
            )
            .unwrap();
            manager.runtime.running = !manual;
            manager.runtime.manual = manual;
            manager.runtime.calls.clear();
            let result = manager.uninstall(UninstallOptions::default()).unwrap();
            assert_eq!(result["settings_preserved"], true);
            assert_eq!(
                manager.runtime.calls,
                [
                    "preflight",
                    "uninstall_prepare",
                    "uninstall_stop",
                    "uninstall_setup"
                ]
            );
            for path in data {
                assert_eq!(fs::read(path).unwrap(), b"private user data");
            }
            for path in [
                &manager.paths.launcher,
                &manager.paths.desktop,
                &manager.paths.unit,
                &manager.paths.current(),
                &manager.paths.previous(),
                &manager.paths.versions(),
                &manager.paths.root.join("venv"),
            ] {
                assert!(fs::symlink_metadata(path).is_err(), "{}", path.display());
            }
            assert!(!manager.runtime.running && !manager.runtime.manual);
            assert_eq!(
                manager.uninstall(UninstallOptions::default()).unwrap()["removed"],
                json!([])
            );
        }
    }
    #[test]
    fn purge_removes_personal_data_without_changing_lock_inodes_or_following_links() {
        use std::os::unix::fs::MetadataExt;
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let mut manager = manager(home.path());
        initial(&mut manager);
        let data = user_data(&manager);
        fs::write(outside.path().join("keep"), b"external data").unwrap();
        symlink(outside.path(), manager.paths.root.join("external-link")).unwrap();
        let locks: Vec<_> = ["install.lock", "activation.lock"]
            .iter()
            .map(|name| {
                (
                    manager.paths.root.join(name),
                    fs::metadata(manager.paths.root.join(name)).unwrap().ino(),
                )
            })
            .collect();
        let result = manager
            .uninstall(UninstallOptions {
                purge: true,
                ..UninstallOptions::default()
            })
            .unwrap();
        assert_eq!(result["purged"], true);
        for path in data {
            assert!(!path.exists());
        }
        assert!(!manager.paths.config.exists());
        assert_eq!(
            fs::read(outside.path().join("keep")).unwrap(),
            b"external data"
        );
        for (path, inode) in locks {
            assert_eq!(fs::metadata(path).unwrap().ino(), inode);
        }
        assert_eq!(fs::read_dir(&manager.paths.root).unwrap().count(), 2);
        manager.runtime.old = None;
        assert!(
            manager
                .install(Path::new("source"), false, None)
                .unwrap()
                .join("bin/lumi")
                .is_file()
        );
    }
    #[test]
    fn uninstall_rejects_foreign_owners_and_concurrent_installs_before_cleanup() {
        let home = tempfile::tempdir().unwrap();
        let mut manager = manager(home.path());
        let old = initial(&mut manager);
        manager.runtime.running = true;
        manager.runtime.foreign_owner = true;
        manager.runtime.calls.clear();
        assert!(manager.uninstall(UninstallOptions::default()).is_err());
        assert_eq!(manager.runtime.calls, ["preflight"]);
        assert_eq!(manager.paths.current().canonicalize().unwrap(), old);
        manager.runtime.foreign_owner = false;
        manager.runtime.calls.clear();
        let _held = lock(&manager.paths.root.join("install.lock"), false).unwrap();
        assert!(manager.uninstall(UninstallOptions::default()).is_err());
        assert_eq!(manager.runtime.calls, ["preflight"]);
        assert!(manager.runtime.running);
    }
    #[test]
    fn uninstall_failures_keep_application_and_personal_files() {
        for failure in ["uninstall_prepare", "uninstall_stop", "uninstall_setup"] {
            let home = tempfile::tempdir().unwrap();
            let mut manager = manager(home.path());
            let old = initial(&mut manager);
            let data = user_data(&manager);
            manager.runtime.running = true;
            manager.runtime.failure = Some(failure);
            assert!(
                manager
                    .uninstall(UninstallOptions {
                        purge: true,
                        ..UninstallOptions::default()
                    })
                    .is_err(),
                "{failure}"
            );
            assert_eq!(manager.paths.current().canonicalize().unwrap(), old);
            assert!(manager.paths.launcher.is_symlink());
            assert!(manager.paths.desktop.is_file());
            for path in data {
                assert_eq!(fs::read(path).unwrap(), b"private user data");
            }
            assert_eq!(manager.runtime.running, failure != "uninstall_setup");
        }
    }
    #[test]
    fn linked_version_roots_are_rejected_without_stopping_the_owner() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let mut manager = manager(home.path());
        initial(&mut manager);
        manager.runtime.running = true;
        manager.runtime.calls.clear();
        fs::rename(manager.paths.versions(), outside.path().join("versions")).unwrap();
        symlink(outside.path().join("versions"), manager.paths.versions()).unwrap();
        assert!(
            manager
                .uninstall(UninstallOptions {
                    purge: true,
                    ..UninstallOptions::default()
                })
                .is_err()
        );
        assert_eq!(manager.runtime.calls, ["preflight"]);
        assert!(manager.runtime.running);
        assert_eq!(
            fs::read_dir(outside.path().join("versions"))
                .unwrap()
                .count(),
            1
        );
    }
    #[test]
    fn stale_private_pointer_cannot_authorize_replacing_a_foreign_service() {
        let home = tempfile::tempdir().unwrap();
        let mut manager = manager(home.path());
        let old = initial(&mut manager);
        manager.runtime.running = true;
        let snapshot = manager.snapshot(true).unwrap();
        manager.runtime.foreign_owner = true;
        manager.runtime.calls.clear();
        let desktop = fs::read(&manager.paths.desktop).unwrap();
        let error = manager
            .install(Path::new("untrusted candidate"), true, Some("new unit"))
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("outside this managed installation")
        );
        assert_eq!(manager.runtime.calls, vec!["preflight"]);
        assert_eq!(manager.paths.current().canonicalize().unwrap(), old);
        assert_eq!(fs::read(&manager.paths.desktop).unwrap(), desktop);
        assert_eq!(fs::read_dir(manager.paths.versions()).unwrap().count(), 1);
        assert!(!manager.paths.journal().exists());
        assert!(manager.runtime.running);
        atomic_write(
            &manager.paths.journal(),
            &serde_json::to_vec(&snapshot).unwrap(),
        )
        .unwrap();
        let journal = fs::read(manager.paths.journal()).unwrap();
        manager.runtime.calls.clear();
        assert!(
            manager
                .rollback()
                .unwrap_err()
                .to_string()
                .contains("recovery journal is retained")
        );
        assert_eq!(manager.runtime.calls, Vec::<&str>::new());
        assert_eq!(fs::read(manager.paths.journal()).unwrap(), journal);
        assert_eq!(manager.paths.current().canonicalize().unwrap(), old);
        assert_eq!(fs::read(&manager.paths.desktop).unwrap(), desktop);
        assert!(manager.runtime.running);
    }
    #[test]
    fn installation_stages_before_switch_and_running_owners_restart_only_after_verification() {
        let home = tempfile::tempdir().unwrap();
        let mut manager = manager(home.path());
        let old = initial(&mut manager);
        assert!(manager.paths.launcher.is_symlink());
        assert!(!manager.runtime.running);
        let settings = home.path().join(".config/lumi/overlay.json");
        atomic_write(&settings, b"saved configuration").unwrap();
        manager.runtime.running = true;
        manager.runtime.calls.clear();
        let new = manager
            .install(Path::new("source"), true, Some("native unit"))
            .unwrap();
        assert_eq!(
            manager.paths.launcher.canonicalize().unwrap(),
            new.join("bin/lumi")
        );
        assert_eq!(manager.paths.previous().canonicalize().unwrap(), old);
        assert_eq!(
            manager.runtime.calls,
            vec![
                "preflight",
                "stage",
                "verify",
                "prepare",
                "stop",
                "configure",
                "start",
                "health",
                "enable"
            ]
        );
        assert_eq!(fs::read(settings).unwrap(), b"saved configuration");
        assert_eq!(manager.rollback().unwrap(), old);
        assert_eq!(manager.rollback().unwrap(), new);
    }
    #[test]
    fn preparation_errors_do_not_stop_or_switch_the_working_installation() {
        for failure in ["preflight", "stage", "verify", "prepare"] {
            let home = tempfile::tempdir().unwrap();
            let mut manager = manager(home.path());
            let old = initial(&mut manager);
            manager.runtime.running = true;
            manager.runtime.calls.clear();
            manager.runtime.failure = Some(failure);
            assert!(
                manager
                    .install(Path::new("source"), true, Some("unit"))
                    .is_err()
            );
            assert_eq!(manager.paths.current().canonicalize().unwrap(), old);
            assert!(manager.runtime.running);
            assert!(!manager.runtime.calls.contains(&"stop"));
            assert!(!manager.paths.journal().exists());
            assert_eq!(fs::read_dir(manager.paths.versions()).unwrap().count(), 1);
        }
    }
    #[test]
    fn activation_failures_restore_links_desktop_unit_and_previous_owner() {
        for failure in ["stop", "configure", "start", "health", "enable"] {
            let home = tempfile::tempdir().unwrap();
            let mut manager = manager(home.path());
            let old = initial(&mut manager);
            let desktop = fs::read(&manager.paths.desktop).unwrap();
            atomic_write(&manager.paths.unit, b"original unit").unwrap();
            manager.runtime.running = true;
            manager.runtime.calls.clear();
            if failure == "health" {
                manager.runtime.health_failure = true;
            } else {
                manager.runtime.failure = Some(failure);
            }
            assert!(
                manager
                    .install(Path::new("source"), true, Some("replacement unit"))
                    .is_err(),
                "{failure}"
            );
            assert_eq!(
                manager.paths.launcher.canonicalize().unwrap(),
                old.join("bin/lumi"),
                "{failure}"
            );
            assert!(manager.runtime.running, "{failure}");
            assert_eq!(fs::read(&manager.paths.desktop).unwrap(), desktop);
            assert_eq!(fs::read(&manager.paths.unit).unwrap(), b"original unit");
            assert!(!manager.paths.journal().exists());
        }
    }
    #[test]
    fn failed_recovery_keeps_journal_and_versions_until_explicit_rollback() {
        let home = tempfile::tempdir().unwrap();
        let mut manager = manager(home.path());
        let old = initial(&mut manager);
        manager.runtime.running = true;
        manager.runtime.health_failure = true;
        manager.runtime.recovery_failure = true;
        assert!(
            manager
                .install(Path::new("source"), true, Some("unit"))
                .unwrap_err()
                .to_string()
                .contains("automatic recovery also failed")
        );
        assert!(manager.paths.journal().exists());
        assert_eq!(fs::read_dir(manager.paths.versions()).unwrap().count(), 2);
        manager.runtime.health_failure = false;
        manager.runtime.recovery_failure = false;
        assert_eq!(manager.rollback().unwrap(), old);
        assert!(!manager.paths.journal().exists());
        assert!(manager.runtime.running);
    }
    #[test]
    fn failed_first_install_removes_new_selection_and_later_failures_preserve_both_targets() {
        for failure in ["start", "health", "enable"] {
            let home = tempfile::tempdir().unwrap();
            let mut manager = manager(home.path());
            if failure == "health" {
                manager.runtime.health_failure = true;
            } else {
                manager.runtime.failure = Some(failure);
            }
            assert!(
                manager
                    .install(Path::new("source"), true, Some("unit"))
                    .is_err()
            );
            assert!(!manager.paths.current().exists());
            assert!(fs::symlink_metadata(&manager.paths.launcher).is_err());
            assert!(!manager.paths.desktop.exists());
            assert!(!manager.paths.unit.exists());
            assert!(!manager.paths.journal().exists());
            assert!(!manager.runtime.running);
        }
        let home = tempfile::tempdir().unwrap();
        let mut manager = manager(home.path());
        let first = initial(&mut manager);
        let second = manager.install(Path::new("source"), false, None).unwrap();
        manager.runtime.old = Some(second.clone());
        manager.runtime.running = true;
        manager.runtime.health_failure = true;
        assert!(manager.install(Path::new("source"), false, None).is_err());
        assert_eq!(manager.paths.current().canonicalize().unwrap(), second);
        assert_eq!(manager.paths.previous().canonicalize().unwrap(), first);
    }

    #[test]
    fn duplicate_installation_is_rejected_before_candidate_preparation() {
        let home = tempfile::tempdir().unwrap();
        let mut manager = manager(home.path());
        initial(&mut manager);
        manager.runtime.calls.clear();
        let _lock = lock(&manager.paths.root.join("install.lock"), false).unwrap();
        assert!(manager.install(Path::new("source"), false, None).is_err());
        assert_eq!(manager.runtime.calls, vec!["preflight"]);
    }

    #[test]
    fn unsafe_installations_and_malformed_journals_are_never_selected() {
        for mode in ["manual", "launcher", "desktop", "journal", "outside-root"] {
            let home = tempfile::tempdir().unwrap();
            let mut manager = manager(home.path());
            let old = initial(&mut manager);
            match mode {
                "manual" => manager.runtime.manual = true,
                "launcher" => {
                    fs::remove_file(&manager.paths.launcher).unwrap();
                    fs::write(&manager.paths.launcher, b"unmanaged").unwrap();
                }
                "desktop" => fs::write(&manager.paths.desktop, b"unmanaged").unwrap(),
                "journal" => {
                    atomic_write(&manager.paths.journal(), b"{\"schema_version\":999}").unwrap();
                }
                "outside-root" => {
                    let mut snapshot = manager.snapshot(false).unwrap();
                    snapshot["current"] = json!("/");
                    atomic_write(
                        &manager.paths.journal(),
                        &serde_json::to_vec(&snapshot).unwrap(),
                    )
                    .unwrap();
                }
                _ => unreachable!(),
            }
            assert!(
                manager.install(Path::new("source"), false, None).is_err(),
                "{mode}"
            );
            assert_eq!(manager.paths.current().canonicalize().unwrap(), old);
            assert!(!manager.runtime.calls.contains(&"stop"));
        }
        assert!(desktop_entry(Path::new("relative")).is_err());
        assert!(desktop_entry(Path::new("/home/test=bad/lumi")).is_err());
        let entry = desktop_entry(Path::new("/home/a % $ ` \\\"/lumi")).unwrap();
        assert!(entry.contains("%%"));
        assert!(entry.contains("/usr/bin/env --"));
        let home = tempfile::tempdir().unwrap();
        let manager = manager(home.path());
        assert!(!manager.managed(Path::new("/")));
    }
}
