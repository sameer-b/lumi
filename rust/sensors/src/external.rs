//! Optional external telemetry with bounded process lifetime and output.

use crate::{
    Sample,
    hub::{ProviderMetadata, SensorProvider},
};
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::{fs::PermissionsExt, net::UnixStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct NvidiaProvider {
    binary: Option<PathBuf>,
}

impl Default for NvidiaProvider {
    fn default() -> Self {
        Self {
            binary: find_program("nvidia-smi"),
        }
    }
}

impl SensorProvider for NvidiaProvider {
    fn metadata(&self) -> ProviderMetadata {
        let mut metadata = ProviderMetadata::new(|key| key.starts_with("gpu.temp"));
        metadata.external = true;
        metadata.available = self.binary.is_some();
        metadata
    }
    fn poll(&mut self) -> BTreeMap<String, Sample> {
        let Some(binary) = &self.binary else {
            return BTreeMap::new();
        };
        let mut command = Command::new(binary);
        command.args([
            "--query-gpu=uuid,temperature.gpu",
            "--format=csv,noheader,nounits",
        ]);
        run_bounded(&mut command, Duration::from_secs(3)).map_or_else(
            |_| BTreeMap::new(),
            |bytes| parse_nvidia_output(&String::from_utf8_lossy(&bytes)),
        )
    }
}

/// Parse NVIDIA's UUID/temperature CSV, keeping the first valid GPU as alias.
#[must_use]
pub fn parse_nvidia_output(text: &str) -> BTreeMap<String, Sample> {
    let mut samples = BTreeMap::new();
    for line in text.lines() {
        let Some((uuid, raw)) = line.split_once(',') else {
            continue;
        };
        let uuid = uuid.trim();
        let Ok(value) = raw.trim().parse::<f64>() else {
            continue;
        };
        if uuid.is_empty() || !value.is_finite() {
            continue;
        }
        let key = format!("gpu.temp.{uuid}");
        let sample = Sample::new(&key, value, "°C", value / 100.0, None);
        samples.entry("gpu.temp".into()).or_insert_with(|| {
            let mut alias = sample.clone();
            alias.key = "gpu.temp".into();
            alias
        });
        samples.insert(key, sample);
    }
    samples
}

/// Locate an executable on PATH without starting it.
#[must_use]
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/bin:/usr/bin".into());
    std::env::split_paths(&path).find_map(|directory| {
        let candidate = directory.join(name);
        candidate
            .metadata()
            .ok()
            .filter(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
            .map(|_| candidate)
    })
}

struct KillOnDrop(Child);
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Run a helper with bounded lifetime/output and cleanup on every error path.
///
/// # Errors
/// Returns spawn, I/O, timeout, nonzero-exit, or 1-MiB output-limit errors.
pub fn run_bounded(command: &mut Command, timeout: Duration) -> io::Result<Vec<u8>> {
    let (status, output) = run_bounded_status(command, timeout)?;
    if status.success() {
        Ok(output)
    } else {
        Err(io::Error::other("Sensor provider failed"))
    }
}

/// Run a bounded helper while preserving its exit status and final output.
///
/// # Errors
/// Returns spawn, I/O, timeout or 1-MiB output-limit errors. Nonzero exits are
/// returned to the caller, so inactive system services are distinguishable
/// from unavailable service managers without parsing localized error text.
pub fn run_bounded_status(
    command: &mut Command,
    timeout: Duration,
) -> io::Result<(std::process::ExitStatus, Vec<u8>)> {
    const MAX_BYTES: usize = 1024 * 1024;
    let (mut reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    let mut child = KillOnDrop(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(writer)))
            .stderr(Stdio::null())
            .spawn()?,
    );
    let deadline = Instant::now() + timeout;
    let mut output = Vec::new();
    let mut buffer = [0_u8; 8192];
    let mut exited: Option<std::process::ExitStatus> = None;
    loop {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Sensor provider timed out",
            ));
        }
        match reader.read(&mut buffer) {
            Ok(count) if count > 0 => {
                if output.len() + count > MAX_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Sensor output exceeded 1 MiB",
                    ));
                }
                output.extend_from_slice(&buffer[..count]);
            }
            Ok(_) => {
                if let Some(status) = child.0.try_wait()? {
                    return Ok((status, output));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if let Some(status) = exited {
                    return Ok((status, output));
                }
                exited = child.0.try_wait()?;
                if exited.is_some() {
                    // Drain again after observing exit: final bytes can arrive
                    // between a nonblocking read and the status check.
                    continue;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_rows_preserve_alias_precedence_and_ignore_unavailable_readings() {
        let samples =
            parse_nvidia_output("GPU-B, 65\nGPU-A, 50\nbroken\nGPU-C, N/A\nGPU-D, NaN\n, 25\n");
        assert_eq!(samples.len(), 3);
        assert_eq!(samples["gpu.temp"].value, 65.0);
        assert_eq!(samples["gpu.temp.GPU-A"].value, 50.0);
        assert_eq!(samples["gpu.temp"].rate, 0.65);
    }

    #[test]
    fn external_processes_capture_output_reject_failure_and_enforce_deadline() {
        let mut success = Command::new("/bin/sh");
        success.args(["-c", "printf 'GPU-A, 42\\n'"]);
        assert_eq!(
            run_bounded(&mut success, Duration::from_secs(1)).unwrap(),
            b"GPU-A, 42\n"
        );
        let mut failure = Command::new("/bin/sh");
        failure.args(["-c", "exit 1"]);
        assert!(run_bounded(&mut failure, Duration::from_secs(1)).is_err());
        let mut inactive = Command::new("/bin/sh");
        inactive.args(["-c", "printf 'inactive\\n'; exit 3"]);
        let (status, bytes) = run_bounded_status(&mut inactive, Duration::from_secs(1)).unwrap();
        assert_eq!(status.code(), Some(3));
        assert_eq!(bytes, b"inactive\n");
        let mut hangs = Command::new("/bin/sleep");
        hangs.arg("5");
        assert_eq!(
            run_bounded(&mut hangs, Duration::from_millis(50))
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
    }
}
