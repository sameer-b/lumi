//! Private removal shares activation locks and live-owner checks with install.
use super::{Installation, Runtime, lock};
use crate::invalid;
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default)]
pub enum LingerPolicy {
    #[default]
    Prompt,
    Keep,
    Disable,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct UninstallOptions {
    pub purge: bool,
    pub keep_udev: bool,
    pub linger: LingerPolicy,
}

/// OS integration is injected so destructive removal is tested in private fixtures.
#[allow(clippy::missing_errors_doc)]
pub trait UninstallRuntime: Runtime {
    /// Establish service-manager availability before attempting journal recovery.
    fn check_uninstall_service(&mut self) -> io::Result<()>;
    /// Validate unit/manual owner identity without stopping it.
    fn uninstall_owner(&mut self, target: Option<&Path>) -> io::Result<bool>;
    /// Validate service/rule ownership and finish privilege prompts before stop.
    fn prepare_uninstall(&mut self, options: &UninstallOptions) -> io::Result<Value>;
    /// Recheck identity, stop the managed unit/manual owner and wait for exit.
    fn stop_uninstall_owner(&mut self, target: Option<&Path>) -> io::Result<()>;
    /// Remove only the previously validated OS setup. App files still exist here.
    fn remove_install_setup(&mut self, plan: &Value) -> io::Result<()>;
}

fn directory_or_missing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(invalid(format!(
            "Uninstall refuses a non-directory or symlink: {}",
            path.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
fn remove(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path).map(|()| true),
        Ok(_) => fs::remove_file(path).map(|()| true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
impl<R: UninstallRuntime> Installation<R> {
    /// Remove a private installation; keep settings/Faces/media unless explicitly purged.
    ///
    /// # Errors
    /// Refuses foreign owners, unmanaged launchers, unsafe roots and concurrent
    /// activation. Privilege/setup/stop failures retain app files and user data.
    pub fn uninstall(&mut self, options: UninstallOptions) -> io::Result<Value> {
        self.runtime.preflight()?;
        self.runtime.check_uninstall_service()?;
        directory_or_missing(&self.paths.root)?;
        let _install = lock(&self.paths.root.join("install.lock"), false)?;
        let _activation = lock(&self.paths.root.join("activation.lock"), true)?;
        self.recover_locked()?;
        let current = self.active()?;
        self.pointer(&self.paths.previous())?;
        let owner = self.runtime.uninstall_owner(current.as_deref())?;
        directory_or_missing(&self.paths.versions())?;
        directory_or_missing(&self.paths.root.join("venv"))?;
        let paths = self.removal_paths(options.purge)?;
        let plan = self.runtime.prepare_uninstall(&options)?;
        if owner {
            self.runtime.stop_uninstall_owner(current.as_deref())?;
        }
        // A manual or unrelated owner appearing during preparation also blocks
        // deletion. The shared activation lock excludes cooperating launchers.
        if self.runtime.uninstall_owner(current.as_deref())? {
            return Err(invalid(
                "A panel owner is still running; application files were retained.",
            ));
        }
        self.runtime.remove_install_setup(&plan)?;
        let mut removed = Vec::new();
        for path in paths {
            if remove(&path)? {
                removed.push(path);
            }
        }
        // Lock inodes must remain stable: unlinking them lets a second installer
        // lock a replacement inode while this removal is still in progress.
        Ok(
            json!({"removed":removed,"purged":options.purge,"settings_preserved":!options.purge,"installation_locks_retained":true}),
        )
    }
    fn removal_paths(&self, purge: bool) -> io::Result<Vec<PathBuf>> {
        let mut paths = vec![
            self.paths.launcher.clone(),
            self.paths.desktop.clone(),
            self.paths.current(),
            self.paths.previous(),
        ];
        if purge {
            paths.push(self.paths.config.clone());
            for (index, entry) in fs::read_dir(&self.paths.root)?.enumerate() {
                if index >= 4096 {
                    return Err(invalid("Uninstall data directory exceeds 4,096 entries."));
                }
                let entry = entry?;
                if !matches!(
                    entry.file_name().to_str(),
                    Some("install.lock" | "activation.lock" | "current" | "previous")
                ) {
                    paths.push(entry.path());
                }
            }
        } else {
            paths.push(self.paths.versions());
            paths.push(self.paths.root.join("venv"));
        }
        Ok(paths)
    }
}
