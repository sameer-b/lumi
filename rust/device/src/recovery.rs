//! Guarded Linux USB recovery compatible with the Python owner's lock file.

use fs2::FileExt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Reset only the supported USB panel owning the selected serial path.
///
/// Call after dropping the serial connection and checking `is_recoverable_io`.
/// Concurrent recoveries and resets within 60 seconds are skipped. The shared
/// lock uses the same filename and monotonic seconds as the Python application.
///
/// # Errors
/// Returns sysfs, filesystem, permission, or kernel reset errors.
pub fn reset_panel_usb(com_port: impl AsRef<Path>) -> io::Result<bool> {
    let Some(node) = crate::panel_usb_node(com_port)? else {
        return Ok(false);
    };
    let directory = runtime_lock_directory()?;
    fs::create_dir_all(&directory)?;
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
    let reset = with_reset_lock(
        &directory.join("usb-reset.lock"),
        Duration::from_secs(60),
        || lumi_platform::monotonic_time().map(|time| time.as_secs_f64()),
        || {
            let file = OpenOptions::new().write(true).open(&node)?;
            lumi_platform::reset_usb_device(&file)
        },
    )?;
    if reset {
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(reset)
}

fn runtime_lock_directory() -> io::Result<PathBuf> {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        return Ok(PathBuf::from(runtime).join("lumi"));
    }
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".cache/lumi"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "HOME is unavailable for recovery lock",
            )
        })
}

fn with_reset_lock(
    path: &Path,
    cooldown: Duration,
    mut clock: impl FnMut() -> io::Result<f64>,
    reset: impl FnOnce() -> io::Result<()>,
) -> io::Result<bool> {
    let mut lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    match lock.try_lock_exclusive() {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
        Err(error) => return Err(error),
    }
    let mut previous = String::new();
    (&mut lock).take(128).read_to_string(&mut previous)?;
    let now = clock()?;
    if previous.trim().parse::<f64>().is_ok_and(|previous| {
        let delta = now - previous;
        delta >= 0.0 && delta < cooldown.as_secs_f64()
    }) {
        return Ok(false);
    }
    reset()?;
    lock.seek(SeekFrom::Start(0))?;
    lock.set_len(0)?;
    write!(lock, "{}", clock()?)?;
    lock.sync_all()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_cooldown_survives_new_callers_and_failed_resets_do_not_advance_it() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumi-recovery-{unique}"));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("usb-reset.lock");
        let cooldown = Duration::from_secs(60);
        assert!(with_reset_lock(&path, cooldown, || Ok(100.0), || Ok(())).unwrap());
        assert!(
            !with_reset_lock(
                &path,
                cooldown,
                || Ok(159.0),
                || panic!("reset inside cooldown")
            )
            .unwrap()
        );
        assert!(
            with_reset_lock(
                &path,
                cooldown,
                || Ok(160.0),
                || Err(io::Error::from(io::ErrorKind::PermissionDenied))
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "100");
        assert!(with_reset_lock(&path, cooldown, || Ok(160.0), || Ok(())).unwrap());
        // The monotonic clock restarts on reboot. A previous boot's timestamp
        // must not suppress recovery indefinitely.
        assert!(with_reset_lock(&path, cooldown, || Ok(10.0), || Ok(())).unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_owner_holding_recovery_lock_suppresses_reset() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("lumi-recovery-lock-{unique}"));
        let owner = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        owner.try_lock_exclusive().unwrap();
        assert!(
            !with_reset_lock(
                &path,
                Duration::from_secs(60),
                || Ok(100.0),
                || panic!("reset while another owner holds lock")
            )
            .unwrap()
        );
        drop(owner);
        fs::remove_file(path).unwrap();
    }
}
