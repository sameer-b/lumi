//! Attach or start one native owner. API failures never trigger another owner.
use crate::{API_VERSION, private_directory};
use fs2::FileExt;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, OpenOptionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    pub environment: BTreeMap<OsString, OsString>,
    pub socket: PathBuf,
    pub log: PathBuf,
    pub activation: Option<PathBuf>,
    pub prefer_systemd: bool,
    pub ready_timeout: Duration,
}
impl Launch {
    /// Attach to a healthy owner, or serialize startup after installer activation.
    /// Never shuts down a running service or retries an accepted panel operation.
    ///
    /// # Errors
    /// Rejects unhealthy/incompatible endpoints, insecure runtime directories,
    /// spawn/lock failures, and owners that do not publish their API in time.
    pub fn ensure(&self) -> io::Result<Value> {
        self.ensure_with(|| self.spawn())
    }
    fn ensure_with(
        &self,
        mut spawn: impl FnMut() -> io::Result<Option<Child>>,
    ) -> io::Result<Value> {
        if self.ready_timeout.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Owner readiness timeout must be positive.",
            ));
        }
        let _activation = self.activation_guard()?;
        if let Some(identity) = probe(&self.socket)? {
            return Ok(identity);
        }
        let parent = self.socket.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Control socket has no parent.")
        })?;
        private_directory(parent)?;
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(parent.join("launch.lock"))?;
        if !lock.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Launch lock is not a regular file.",
            ));
        }
        FileExt::lock_exclusive(&lock)?;
        if let Some(identity) = probe(&self.socket)? {
            return Ok(identity);
        }
        let mut child = spawn()?;
        let deadline = Instant::now() + self.ready_timeout;
        let result = loop {
            match probe(&self.socket) {
                Ok(Some(identity)) => break Ok(identity),
                Err(error) => break Err(error),
                Ok(None) => {}
            }
            if let Some(process) = &mut child {
                match process.try_wait() {
                    Ok(Some(status)) => {
                        break Err(io::Error::other(format!(
                            "Panel service exited ({status}); check {}.",
                            self.log.display()
                        )));
                    }
                    Err(error) => break Err(error),
                    Ok(None) => {}
                }
            }
            if Instant::now() >= deadline {
                break Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "Service control socket is unavailable. After upgrading, restart lumi.service; otherwise check the user journal or {}.",
                        self.log.display()
                    ),
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        if let Some(mut child) = child {
            // A persistent owner outlives the caller. Reap its eventual exit
            // without blocking the GUI or killing a successfully started owner.
            let _ = std::thread::Builder::new()
                .name("lumi-owner-reaper".into())
                .spawn(move || {
                    let _ = child.wait();
                });
        }
        result
    }
    fn activation_guard(&self) -> io::Result<Option<File>> {
        let Some(path) = &self.activation else {
            return Ok(None);
        };
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Activation lock is not a regular file.",
            ));
        }
        FileExt::lock_shared(&file)?;
        Ok(Some(file))
    }
    fn spawn(&self) -> io::Result<Option<Child>> {
        if self.prefer_systemd && self.environment.is_empty() && self.start_current_unit() {
            return Ok(None);
        }
        let parent = self.log.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Service log has no parent.")
        })?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.log)?;
        if !log.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Service log is not a regular file.",
            ));
        }
        let mut command = Command::new(&self.program);
        command
            .args(&self.arguments)
            .envs(&self.environment)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));
        lumi_platform::spawn_detached(command).map(Some)
    }
    fn start_current_unit(&self) -> bool {
        use lumi_sensors::external::{find_program, run_bounded};
        let Some(systemctl) = find_program("systemctl") else {
            return false;
        };
        let Ok(output) = run_bounded(
            Command::new(&systemctl).args([
                "--user",
                "show",
                "lumi.service",
                "--property=ExecStart",
                "--value",
            ]),
            Duration::from_secs(2),
        ) else {
            return false;
        };
        let output = String::from_utf8_lossy(&output);
        let path = output
            .split_once("path=")
            .and_then(|(_, tail)| tail.split(';').next())
            .map(str::trim);
        let Some(path) = path else {
            return false;
        };
        let (Ok(unit), Ok(current)) = (Path::new(path).canonicalize(), self.program.canonicalize())
        else {
            return false;
        };
        if unit != current {
            return false;
        }
        run_bounded(
            Command::new(systemctl).args(["--user", "start", "--no-block", "lumi.service"]),
            Duration::from_secs(5),
        )
        .is_ok()
    }
}

/// Check the existing API without starting, waking, or resetting anything.
/// Only a missing/refused socket is considered absent. Other errors fail closed.
///
/// # Errors
/// Returns connection, deadline, invalid framing/API/identity, or non-socket errors.
pub fn probe(path: &Path) -> io::Result<Option<Value>> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut stream = match lumi_platform::connect_local(path, Duration::from_secs(2)) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            if let Ok(metadata) = fs::symlink_metadata(path)
                && !metadata.file_type().is_socket()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Refusing to replace a non-socket control path.",
                ));
            }
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    stream.set_write_timeout(Some(remaining(deadline)?))?;
    stream.write_all(
        &crate::encode(&json!({"version":API_VERSION,"operation":"ping","params":{}}))
            .map_err(invalid)?,
    )?;
    let mut reader = BufReader::new(Deadline { stream, deadline });
    let value: Value =
        serde_json::from_slice(&crate::read_record(&mut reader)?).map_err(invalid)?;
    if value["version"].as_u64() != Some(API_VERSION)
        || value["ok"] != true
        || value.get("event").is_some()
    {
        return Err(invalid(
            "Service API mismatch or failed health check; update and restart the service.",
        ));
    }
    let identity = &value["result"];
    if identity["lumi_version"].as_str().is_none_or(str::is_empty)
        || identity["pid"].as_u64().is_none_or(|pid| pid == 0)
    {
        return Err(invalid("Service returned an invalid health identity."));
    }
    Ok(Some(identity.clone()))
}
struct Deadline {
    stream: UnixStream,
    deadline: Instant,
}
impl Read for Deadline {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.stream
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        self.stream.read(bytes)
    }
}
fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Service health check timed out."))
}
fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    fn config(root: &Path) -> Launch {
        Launch {
            program: "/bin/false".into(),
            arguments: Vec::new(),
            environment: BTreeMap::new(),
            socket: root.join("run/control.sock"),
            log: root.join("cache/service.log"),
            activation: None,
            prefer_systemd: false,
            ready_timeout: Duration::from_secs(2),
        }
    }
    fn answer(
        listener: std::os::unix::net::UnixListener,
        responses: Vec<Value>,
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            for response in responses {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let bytes =
                    crate::read_record(&mut BufReader::new(stream.try_clone().unwrap())).unwrap();
                let request: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(request["operation"], "ping");
                stream
                    .write_all(&serde_json::to_vec(&response).unwrap())
                    .unwrap();
                stream.write_all(b"\n").unwrap();
            }
        })
    }
    fn identity() -> Value {
        json!({"lumi_version":"test-rust","pid":123})
    }
    #[test]
    fn healthy_or_incompatible_existing_endpoints_never_spawn_another_owner() {
        for response in [
            crate::success(&identity()),
            json!({"version":99,"ok":true,"result":identity()}),
            crate::success(&json!({"pid":123})),
            crate::progress("unexpected", &json!([])),
        ] {
            let root = tempfile::tempdir().unwrap();
            let config = config(root.path());
            let owner = crate::ControlSocket::bind(&config.socket).unwrap();
            let valid = response == crate::success(&identity());
            let server = answer(owner.listener.try_clone().unwrap(), vec![response]);
            let result =
                config.ensure_with(|| panic!("An existing endpoint must not start another owner"));
            assert_eq!(result.is_ok(), valid);
            assert!(!config.log.exists());
            assert!(!config.socket.parent().unwrap().join("launch.lock").exists());
            server.join().unwrap();
        }
    }
    #[test]
    fn concurrent_missing_clients_serialize_startup_and_share_the_same_owner() {
        let root = tempfile::tempdir().unwrap();
        let config = config(root.path());
        let starts = Arc::new(AtomicUsize::new(0));
        let owner = Arc::new(Mutex::new(None));
        let server = Arc::new(Mutex::new(None));
        let mut clients = Vec::new();
        for _ in 0..2 {
            let (config, starts, owner, server) = (
                config.clone(),
                Arc::clone(&starts),
                Arc::clone(&owner),
                Arc::clone(&server),
            );
            clients.push(std::thread::spawn(move || {
                config
                    .ensure_with(|| {
                        assert_eq!(starts.fetch_add(1, Ordering::SeqCst), 0);
                        let endpoint = crate::ControlSocket::bind(&config.socket)?;
                        *server.lock().unwrap() = Some(answer(
                            endpoint.listener.try_clone()?,
                            vec![crate::success(&identity()), crate::success(&identity())],
                        ));
                        *owner.lock().unwrap() = Some(endpoint);
                        Ok(None)
                    })
                    .unwrap()
            }));
        }
        for client in clients {
            assert_eq!(client.join().unwrap()["pid"], 123);
        }
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        server.lock().unwrap().take().unwrap().join().unwrap();
    }
    #[test]
    fn activation_lock_blocks_even_a_healthy_attach_until_the_install_switch_finishes() {
        let root = tempfile::tempdir().unwrap();
        let mut config = config(root.path());
        let activation = root.path().join("activation.lock");
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&activation)
            .unwrap();
        FileExt::lock_exclusive(&lock).unwrap();
        config.activation = Some(activation);
        let owner = crate::ControlSocket::bind(&config.socket).unwrap();
        let server = answer(
            owner.listener.try_clone().unwrap(),
            vec![crate::success(&identity())],
        );
        let (entered, waiting) = std::sync::mpsc::channel();
        let (done, finished) = std::sync::mpsc::channel();
        let client = std::thread::spawn(move || {
            entered.send(()).unwrap();
            let result = config.ensure_with(|| panic!("Existing owner must be reused"));
            done.send(()).unwrap();
            result
        });
        waiting.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(finished.recv_timeout(Duration::from_millis(50)).is_err());
        FileExt::unlock(&lock).unwrap();
        assert_eq!(client.join().unwrap().unwrap()["pid"], 123);
        server.join().unwrap();
    }
    #[test]
    fn non_socket_paths_and_symlink_logs_fail_without_overwriting_files() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(config.socket.parent().unwrap()).unwrap();
        fs::write(&config.socket, b"keep control file").unwrap();
        assert!(
            config
                .ensure_with(|| panic!("A regular control path must never launch an owner"))
                .is_err()
        );
        assert_eq!(fs::read(&config.socket).unwrap(), b"keep control file");
        fs::remove_file(&config.socket).unwrap();
        fs::set_permissions(
            config.socket.parent().unwrap(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        fs::create_dir_all(config.log.parent().unwrap()).unwrap();
        let victim = root.path().join("victim");
        fs::write(&victim, b"keep log target").unwrap();
        symlink(&victim, &config.log).unwrap();
        assert!(config.ensure().is_err());
        assert_eq!(fs::read(victim).unwrap(), b"keep log target");
    }
    #[test]
    fn an_owner_that_exits_before_readiness_is_reported_without_restarting_it() {
        let root = tempfile::tempdir().unwrap();
        let config = config(root.path());
        let error = config.ensure().unwrap_err();
        assert!(error.to_string().contains("exited"), "{error}");
        assert!(config.log.is_file());
    }
    #[test]
    fn slowly_dripped_health_records_cannot_extend_the_total_probe_deadline() {
        let root = tempfile::tempdir().unwrap();
        let config = config(root.path());
        let owner = crate::ControlSocket::bind(&config.socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = owner.listener.accept().unwrap();
            let _ = crate::read_record(&mut BufReader::new(stream.try_clone().unwrap())).unwrap();
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(100));
                if stream.write_all(b" ").is_err() {
                    break;
                }
            }
        });
        let error = probe(&config.socket).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ),
            "{error}"
        );
        server.join().unwrap();
    }
}
