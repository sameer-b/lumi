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
pub struct ProcessUsage {
    pub cpu: Duration,
    pub voluntary_switches: u64,
    pub involuntary_switches: u64,
}

/// Read process CPU time and context switches using the reference's getrusage.
///
/// # Errors
/// Returns kernel errors or invalid resource counters.
pub fn process_usage() -> io::Result<ProcessUsage> {
    syscalls::process_usage()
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

/// Check real-user read/write permission, including ACLs, without opening a device.
///
/// # Errors
/// Rejects a path containing NUL. Missing/inaccessible paths return false.
pub fn read_write_access(path: &Path) -> io::Result<bool> {
    syscalls::read_write_access(path)
}

/// Connect to a local owner with a bounded connection phase.
///
/// # Errors
/// Returns invalid-path, refused/unavailable, or connection-timeout errors.
pub fn connect_local(path: &Path, timeout: Duration) -> io::Result<std::os::unix::net::UnixStream> {
    if timeout.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Connection timeout must be positive.",
        ));
    }
    let socket = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)?;
    socket.connect_timeout(&socket2::SockAddr::unix(path)?, timeout)?;
    // AF_UNIX backlog exhaustion can report EAGAIN before a connection exists.
    // Verify the peer before exposing a blocking stream to a caller.
    socket.peer_addr()?;
    let descriptor: std::os::fd::OwnedFd = socket.into();
    Ok(std::os::unix::net::UnixStream::from(descriptor))
}

/// Spawn a child in a new session so it can outlive the GUI or terminal.
///
/// # Errors
/// Returns session-creation or process-spawn errors.
pub fn spawn_detached(command: std::process::Command) -> io::Result<std::process::Child> {
    syscalls::spawn_detached(command)
}

#[allow(unsafe_code)]
mod syscalls {
    use super::{Duration, File, FilesystemSpace, Path, ProcessUsage, io};
    use std::os::fd::AsRawFd;
    #[allow(clippy::needless_pass_by_value)] // Consume the command so a session hook cannot accumulate across reuse.
    pub(super) fn spawn_detached(
        mut command: std::process::Command,
    ) -> io::Result<std::process::Child> {
        use std::os::unix::process::CommandExt;
        // SAFETY: the child hook calls only async-signal-safe setsid(2) and
        // captures no state, locks, or allocation. errno is copied on failure.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
        command.spawn()
    }
    pub(super) fn read_write_access(path: &Path) -> io::Result<bool> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        // SAFETY: path is NUL-terminated and remains valid throughout access(2).
        // access checks permissions only; it never opens the serial device.
        Ok(unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) } == 0)
    }

    pub(super) fn process_usage() -> io::Result<ProcessUsage> {
        // SAFETY: rusage is a C struct of integer/timeval fields; zero is a
        // valid initialized representation for every field on supported Linux.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: usage is writable storage for one complete rusage, and remains
        // alive for the entire syscall. RUSAGE_SELF has no pointer arguments.
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &raw mut usage) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let time = |value: libc::timeval| -> io::Result<Duration> {
            let seconds = u64::try_from(value.tv_sec).map_err(io::Error::other)?;
            let micros = u32::try_from(value.tv_usec).map_err(io::Error::other)?;
            if micros >= 1_000_000 {
                return Err(io::Error::other("Invalid process CPU timestamp."));
            }
            Ok(Duration::new(seconds, micros * 1000))
        };
        Ok(ProcessUsage {
            cpu: time(usage.ru_utime)? + time(usage.ru_stime)?,
            voluntary_switches: u64::try_from(usage.ru_nvcsw).map_err(io::Error::other)?,
            involuntary_switches: u64::try_from(usage.ru_nivcsw).map_err(io::Error::other)?,
        })
    }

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
    #[test]
    fn permission_queries_do_not_open_or_create_device_paths() {
        assert!(read_write_access(&std::env::temp_dir()).unwrap());
        assert!(!read_write_access(Path::new("/does-not-exist/lumi-access-test")).unwrap());
        assert_eq!(
            read_write_access(Path::new("invalid\0path"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
    #[test]
    fn detached_children_have_their_own_session() {
        let mut command = std::process::Command::new("/bin/sh");
        command
            .args(["-c", "cat /proc/self/stat"])
            .stdout(std::process::Stdio::piped());
        let child = spawn_detached(command).unwrap();
        let id = child.id();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        let fields: Vec<_> = text
            .split_once(") ")
            .unwrap()
            .1
            .split_whitespace()
            .collect();
        assert_eq!(fields[2].parse::<u32>().unwrap(), id);
        assert_eq!(fields[3].parse::<u32>().unwrap(), id);
    }
    #[test]
    fn bounded_local_connections_preserve_missing_socket_and_live_peer_behavior() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("test.sock");
        assert_eq!(
            connect_local(&path, Duration::from_millis(50))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            connect_local(&path, Duration::ZERO).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let client = connect_local(&path, Duration::from_secs(1)).unwrap();
        assert_eq!(
            client.peer_addr().unwrap().as_pathname(),
            Some(path.as_path())
        );
        let _ = listener.accept().unwrap();
    }
    #[test]
    fn a_full_local_listener_backlog_cannot_block_the_client_indefinitely() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("full.sock");
        let listener =
            socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None).unwrap();
        let address = socket2::SockAddr::unix(&path).unwrap();
        listener.bind(&address).unwrap();
        listener.listen(0).unwrap();
        let mut pending = Vec::new();
        let mut full = false;
        for _ in 0..8 {
            let socket =
                socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None).unwrap();
            socket.set_nonblocking(true).unwrap();
            match socket.connect(&address) {
                Ok(()) => pending.push(socket),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    full = true;
                    break;
                }
                Err(error) => panic!("Unexpected backlog setup error: {error}"),
            }
        }
        assert!(full);
        let start = std::time::Instant::now();
        assert!(connect_local(&path, Duration::from_millis(50)).is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
