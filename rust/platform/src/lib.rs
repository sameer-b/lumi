//! Small safe interfaces to Linux operations absent from the Rust standard library.

use std::fs::File;
use std::io;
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

#[allow(unsafe_code)]
mod syscalls {
    use super::{Duration, File, io};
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
}
