//! Small safe interfaces to Linux operations absent from the Rust standard library.

use std::fs::File;
use std::io;
use std::path::Path;
use std::time::Duration;

/// Issue the same Linux `USBDEVFS_RESET` request used by the Python driver.
/// The caller must first select the panel's USB node and acquire the recovery lock.
///
/// # Errors
/// Returns the kernel error if the descriptor is not a USB node or reset fails.
pub fn reset_usb_device(file: &File) -> io::Result<()> {
    syscalls::reset_usb_device(file)
}

/// Read `CLOCK_MONOTONIC`, sharing the Python recovery lock's time base.
///
/// # Errors
/// Returns a kernel error or invalid timestamp error.
pub fn monotonic_time() -> io::Result<Duration> {
    syscalls::monotonic_time()
}

#[derive(Clone, Copy, Debug)]
pub struct FilesystemSpace {
    pub blocks: u64,
    pub free_blocks: u64,
    pub available_blocks: u64,
    pub fragment_size: u64,
}

/// Read filesystem block counters using the same `statvfs` call as psutil.
///
/// # Errors
/// Returns invalid-path or kernel filesystem errors.
pub fn filesystem_space(path: &Path) -> io::Result<FilesystemSpace> {
    syscalls::filesystem_space(path)
}

#[allow(unsafe_code)]
mod syscalls {
    use super::{Duration, File, FilesystemSpace, Path, io};
    use std::os::fd::AsRawFd;

    pub(super) fn reset_usb_device(file: &File) -> io::Result<()> {
        const USBDEVFS_RESET: libc::c_ulong = 0x5514;
        // SAFETY: file owns a valid fd for the duration of the call. This ioctl
        // has no pointer argument and cannot access Rust memory. The kernel
        // validates the descriptor's type and returns ENOTTY for non-USB nodes.
        let result = unsafe { libc::ioctl(file.as_raw_fd(), USBDEVFS_RESET, 0) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn monotonic_time() -> io::Result<Duration> {
        let mut value = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: value is initialized, writable timespec storage valid for
        // the call. clock_gettime writes no more than one timespec.
        if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut value) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let seconds = u64::try_from(value.tv_sec).map_err(io::Error::other)?;
        let nanos = u32::try_from(value.tv_nsec).map_err(io::Error::other)?;
        if nanos >= 1_000_000_000 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid monotonic nanoseconds",
            ));
        }
        Ok(Duration::new(seconds, nanos))
    }

    #[allow(clippy::useless_conversion)] // statvfs integer widths vary across Linux ABIs.
    pub(super) fn filesystem_space(path: &Path) -> io::Result<FilesystemSpace> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        // SAFETY: statvfs is a C struct containing integer fields; all-zero is
        // a valid initialized value, including fields unused by some libc ABIs.
        let mut result: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: path is NUL-terminated and valid for this call; result points
        // to writable storage large enough for the complete C statvfs struct.
        if unsafe { libc::statvfs(path.as_ptr(), &raw mut result) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(FilesystemSpace {
            blocks: u64::from(result.f_blocks),
            free_blocks: u64::from(result.f_bfree),
            available_blocks: u64::from(result.f_bavail),
            fragment_size: u64::from(result.f_frsize),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_clock_is_nondecreasing() {
        let first = monotonic_time().unwrap();
        let second = monotonic_time().unwrap();
        assert!(second >= first);
    }

    #[test]
    fn reset_rejects_non_usb_descriptor_without_touching_hardware() {
        let file = File::open("/dev/null").unwrap();
        let error = reset_usb_device(&file).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ENOTTY));
    }

    #[test]
    fn filesystem_counters_are_read_without_mutation() {
        let space = filesystem_space(Path::new("/")).unwrap();
        assert!(space.blocks >= space.free_blocks);
        assert!(space.free_blocks >= space.available_blocks);
        assert!(space.fragment_size > 0);
        assert!(filesystem_space(Path::new("/\0invalid")).is_err());
    }
}
