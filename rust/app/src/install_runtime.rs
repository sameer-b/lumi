//! Native installer integration; filesystem activation is in `lumi-setup`.
use lumi_sensors::external::{find_program, run_bounded};
use lumi_setup::install::{Paths, Runtime};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
mod uninstall;

pub struct Native {
    pub paths: Paths,
    pub executable: PathBuf,
    pub socket: PathBuf,
}
fn run(program: &str, args: &[&std::ffi::OsStr], seconds: u64) -> io::Result<Vec<u8>> {
    let executable = find_program(program).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("Missing required program: {program}"),
        )
    })?;
    run_bounded(
        Command::new(executable).args(args),
        Duration::from_secs(seconds),
    )
}
fn ctl(args: &[&str], seconds: u64) -> io::Result<Vec<u8>> {
    let mut arguments = vec![std::ffi::OsStr::new("--user")];
    arguments.extend(args.iter().map(std::ffi::OsStr::new));
    run("systemctl", &arguments, seconds)
}
fn atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Installation file has no parent."))?;
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".lumi-install-")
        .tempfile_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    File::open(parent)?.sync_all()
}
fn read_regular(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > limit {
        return Err(io::Error::other(
            "Installation input is not a bounded regular file.",
        ));
    }
    let mut data = Vec::new();
    file.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(io::Error::other("Installation input exceeds size limit."));
    }
    Ok(data)
}
fn legacy_metadata(candidate: &Path) -> io::Result<Value> {
    match read_regular(&candidate.join("lumi-install.json"), 8192) {
        Ok(bytes) => {
            let metadata: Value = serde_json::from_slice(&bytes)?;
            if metadata["schema_version"] != 1 || metadata["version"].as_str().is_none() {
                return Err(io::Error::other("Invalid legacy installation metadata."));
            }
            return Ok(metadata);
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    // Older unversioned environments predate the activation marker. Inspect
    // their bounded package metadata as text, without evaluating/importing it.
    for entry in fs::read_dir(candidate.join("lib"))?.take(33) {
        let entry = entry?;
        if !entry.file_name().to_string_lossy().starts_with("python") {
            continue;
        }
        let package = entry.path().join("site-packages/lumi");
        let init = match read_regular(&package.join("__init__.py"), 65536) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let init = String::from_utf8_lossy(&init);
        let version = init.lines().find_map(|line| {
            let (key, value) = line.trim().split_once('=')?;
            if key.trim() != "__version__" {
                return None;
            }
            let value = value.trim();
            let quote = value.chars().next()?;
            if !matches!(quote, '\'' | '"') {
                return None;
            }
            let version = value.get(1..)?.split(quote).next()?;
            (!version.is_empty()
                && version.len() <= 64
                && version.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-' | b'_')
                }))
            .then(|| version.to_owned())
        });
        let Some(version) = version else {
            return Err(io::Error::other(
                "Cannot identify the previous Lumi version without executing code.",
            ));
        };
        let service = match read_regular(&package.join("service.py"), 256 * 1024) {
            Ok(data) => Some(data),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let health = service.as_ref().is_some_and(|data| {
            String::from_utf8_lossy(data).lines().any(|line| {
                line.split_once('=').is_some_and(|(key, value)| {
                    key.trim() == "HEALTH_IDENTITY" && value.trim() == "True"
                })
            })
        });
        return Ok(
            json!({"schema_version":1,"version":version,"control_api":service.is_some(),"pid_health":health}),
        );
    }
    Err(io::Error::other(
        "Cannot identify the prior managed Lumi installation.",
    ))
}

fn healthy_reply(metadata: &Value, identity: &Value, pid: u32) -> bool {
    if metadata["runtime"] == "rust-native" {
        identity["pid"].as_u64() == Some(u64::from(pid))
            && identity["lumi_version"] == metadata["version"]
    } else {
        metadata["pid_health"] != true || identity["pid"].as_u64() == Some(u64::from(pid))
    }
}

fn digest(path: &Path) -> io::Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > 128 * 1024 * 1024 {
        return Err(io::Error::other(
            "Native release executable must be a regular file below 128 MiB; use a release build.",
        ));
    }
    let mut file = file.take(128 * 1024 * 1024 + 1);
    let mut read = 0;
    let mut hash = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        read += count;
        hash.update(&buffer[..count]);
    }
    if read > 128 * 1024 * 1024 {
        return Err(io::Error::other("Executable grew beyond its size limit."));
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn unit_text(template: &str, launcher: &Path) -> io::Result<String> {
    let command = launcher
        .to_str()
        .filter(|text| launcher.is_absolute() && !text.chars().any(|ch| ch < ' '))
        .ok_or_else(|| io::Error::other("Invalid service launcher path."))?;
    let command = command
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    if !template.lines().any(|line| line == "ExecStart=lumi daemon") {
        return Err(io::Error::other("Invalid native user service template."));
    }
    Ok(template.replace(
        "ExecStart=lumi daemon",
        &format!("ExecStart=\"{command}\" daemon"),
    ))
}
fn owns_process(proc: &Path, pid: u32, target: &Path, native: bool) -> io::Result<bool> {
    let task = proc.join(pid.to_string());
    if native {
        return Ok(task.join("exe").canonicalize()? == target.join("bin/lumi").canonicalize()?);
    }
    let file = File::open(task.join("cmdline"))?;
    let mut bytes = Vec::new();
    file.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Ok(false);
    }
    let program = Path::new(std::ffi::OsStr::from_bytes(
        bytes.split(|byte| *byte == 0).next().unwrap_or_default(),
    ));
    Ok(program
        .parent()
        .and_then(Path::parent)
        .and_then(|path| path.canonicalize().ok())
        .as_deref()
        == Some(target))
}

impl Native {
    fn identity(&self) -> io::Result<Option<Value>> {
        lumi_service::launcher::probe(&self.socket)
    }
    fn main_pid() -> io::Result<u32> {
        let bytes = ctl(
            &["show", "--property=MainPID", "--value", "lumi.service"],
            2,
        )?;
        String::from_utf8_lossy(&bytes)
            .trim()
            .parse()
            .map_err(|_| io::Error::other("Invalid service MainPID."))
    }
    fn handoff(&self) {
        let result = (|| -> io::Result<()> {
            let pid = Self::main_pid()?;
            if pid == 0 {
                return Ok(());
            }
            let Some(identity) = self.identity()? else {
                return Ok(());
            };
            if identity["pid"].as_u64() != Some(u64::from(pid))
                || !identity["capabilities"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item == "shutdown_keep_display"))
            {
                return Ok(());
            }
            let _ = lumi_service::client_request(
                &self.socket,
                &json!({"version":1,"operation":"shutdown","params":{"power_off":false}}),
                Duration::from_secs(2),
                |_, _| {},
            )
            .map_err(io::Error::other)?;
            Ok(())
        })();
        let _ = result; // A mutation is never retried; systemd stop remains authoritative.
    }
}
impl Runtime for Native {
    fn preflight(&mut self) -> io::Result<()> {
        match lumi_diagnostics::installation(&self.executable) {
            lumi_diagnostics::Installation::User => {}
            lumi_diagnostics::Installation::Package(package) => {
                return Err(io::Error::other(format!(
                    "Lumi is managed by pacman ({package}); use the package manager for installation, rollback and uninstallation."
                )));
            }
            lumi_diagnostics::Installation::System => {
                return Err(io::Error::other(
                    "Use this system installation's package tools; private installation, rollback and uninstallation are unavailable.",
                ));
            }
        }
        Ok(())
    }
    fn stage(&mut self, candidate: &Path, source: &Path) -> io::Result<()> {
        let checksum = digest(source)?;
        let mut input = File::open(source)?;
        let mut magic = [0; 4];
        input.read_exact(&mut magic)?;
        if magic != *b"\x7fELF" {
            return Err(io::Error::other(
                "Installation requires a native ELF release executable.",
            ));
        }
        fs::create_dir_all(candidate.join("bin"))?;
        let target = candidate.join("bin/lumi");
        fs::copy(source, &target)?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755))?;
        File::open(&target)?.sync_all()?;
        File::open(candidate.join("bin"))?.sync_all()?;
        if digest(&target)? != checksum || digest(source)? != checksum {
            return Err(io::Error::other("Source executable changed while staging."));
        }
        Ok(())
    }
    fn verify(&mut self, candidate: &Path, new: bool) -> io::Result<Value> {
        let binary = candidate.join("bin/lumi");
        // Existing legacy environments can be recovered without executing Python
        // in the installer. The service manager owns any old-version restart.
        if candidate.join("pyvenv.cfg").is_file() {
            if new {
                return Err(io::Error::other(
                    "New installations must contain a native Rust executable.",
                ));
            }
            if !binary.is_file() {
                return Err(io::Error::other("The prior Lumi entry point is missing."));
            }
            return legacy_metadata(candidate);
        }
        let checksum = digest(&binary)?;
        if !new {
            let metadata: Value =
                serde_json::from_slice(&read_regular(&candidate.join("lumi-install.json"), 8192)?)?;
            if metadata["runtime"] != "rust-native" || metadata["binary_sha256"] != checksum {
                return Err(io::Error::other(
                    "Installed native executable checksum does not match.",
                ));
            }
        }
        let bytes = run_bounded(
            Command::new(&binary).arg("--version"),
            Duration::from_secs(15),
        )?;
        let version = String::from_utf8_lossy(&bytes)
            .split_whitespace()
            .last()
            .filter(|version| !version.is_empty() && version.len() <= 64)
            .ok_or_else(|| io::Error::other("Invalid native version output."))?
            .to_owned();
        if new {
            run_bounded(
                Command::new(&binary).args(["doctor", "--desktop", "--no-device", "--system-only"]),
                Duration::from_secs(15),
            )?;
        }
        Ok(
            json!({"version":format!("{version}-rust"),"runtime":"rust-native","control_api":true,"pid_health":true,"binary_sha256":checksum}),
        )
    }
    fn prepare_system(&mut self, _: &Path, configure: bool) -> io::Result<()> {
        let rule = include_bytes!("../../../99-lumi.rules");
        let target = Path::new("/etc/udev/rules.d/99-lumi.rules");
        if fs::read(target).ok().as_deref() != Some(rule) {
            let mut staged = tempfile::NamedTempFile::new()?;
            staged.write_all(rule)?;
            staged.as_file().sync_all()?;
            run(
                "sudo",
                &[
                    "install".as_ref(),
                    "-m".as_ref(),
                    "0644".as_ref(),
                    staged.path().as_os_str(),
                    target.as_os_str(),
                ],
                60,
            )?;
            run(
                "sudo",
                &[
                    "udevadm".as_ref(),
                    "control".as_ref(),
                    "--reload-rules".as_ref(),
                ],
                30,
            )?;
            run("sudo", &["udevadm".as_ref(), "trigger".as_ref()], 30)?;
        }
        if configure {
            let user = run("id", &["-un".as_ref()], 5)?;
            let user = String::from_utf8_lossy(&user).trim().to_owned();
            let linger = run(
                "loginctl",
                &[
                    "show-user".as_ref(),
                    user.as_ref(),
                    "--property=Linger".as_ref(),
                    "--value".as_ref(),
                ],
                5,
            )?;
            if linger.as_slice() != b"yes\n" {
                run(
                    "sudo",
                    &["loginctl".as_ref(), "enable-linger".as_ref(), user.as_ref()],
                    60,
                )?;
            }
        }
        Ok(())
    }
    fn running(&mut self) -> io::Result<bool> {
        Ok(ctl(&["is-active", "-q", "lumi.service"], 5).is_ok())
    }
    fn running_target(&mut self, target: &Path) -> io::Result<bool> {
        let target = target.canonicalize()?;
        let pid = Self::main_pid()?;
        if pid == 0 {
            return Ok(false);
        }
        let metadata = legacy_metadata(&target)?;
        owns_process(
            Path::new("/proc"),
            pid,
            &target,
            metadata["runtime"] == "rust-native",
        )
    }
    fn manual_owner(&mut self) -> io::Result<bool> {
        self.identity().map(|identity| identity.is_some())
    }
    fn snapshot_setup(&mut self) -> io::Result<Value> {
        let path = &self.paths.unit;
        let (link, text) = match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() => (Some(fs::read_link(path)?), None),
            Ok(metadata) if metadata.is_file() && metadata.len() <= 65536 => {
                (None, Some(fs::read_to_string(path)?))
            }
            Ok(_) => {
                return Err(io::Error::other(
                    "Refusing a nonregular or oversized service unit.",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (None, None),
            Err(error) => return Err(error),
        };
        Ok(
            json!({"enabled":ctl(&["is-enabled","-q","lumi.service"],5).is_ok(),"link":link,"text":text}),
        )
    }
    fn configure_unit(&mut self, template: &str) -> io::Result<()> {
        atomic(
            &self.paths.unit,
            unit_text(template, &self.paths.launcher)?.as_bytes(),
        )?;
        ctl(&["daemon-reload"], 15)?;
        Ok(())
    }
    fn restore_setup(&mut self, snapshot: &Value) -> io::Result<()> {
        if snapshot["enabled"] == false && fs::symlink_metadata(&self.paths.unit).is_ok() {
            ctl(&["disable", "lumi.service"], 15)?;
        }
        if let Some(link) = snapshot["link"].as_str() {
            let parent = self
                .paths
                .unit
                .parent()
                .ok_or_else(|| io::Error::other("Unit has no parent."))?;
            fs::create_dir_all(parent)?;
            let staged = tempfile::tempdir_in(parent)?;
            let path = staged.path().join("unit");
            symlink(link, &path)?;
            fs::rename(path, &self.paths.unit)?;
        } else if let Some(text) = snapshot["text"].as_str() {
            atomic(&self.paths.unit, text.as_bytes())?;
        } else if fs::symlink_metadata(&self.paths.unit).is_ok() {
            fs::remove_file(&self.paths.unit)?;
        }
        ctl(&["daemon-reload"], 15)?;
        if snapshot["enabled"] == true {
            ctl(&["enable", "lumi.service"], 15)?;
        }
        Ok(())
    }
    fn stop(&mut self) -> io::Result<()> {
        self.handoff();
        ctl(&["stop", "lumi.service"], 310)?;
        if self.identity()?.is_some() {
            return Err(io::Error::other(
                "Another panel owner is still running; stop it before activation.",
            ));
        }
        Ok(())
    }
    fn start(&mut self) -> io::Result<()> {
        ctl(&["start", "lumi.service"], 15)?;
        Ok(())
    }
    fn wait_healthy(&mut self, candidate: &Path, metadata: &Value) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(15);
        let target = candidate.canonicalize()?;
        while Instant::now() < deadline {
            let healthy = (|| -> io::Result<bool> {
                let pid = Self::main_pid()?;
                if pid == 0 {
                    return Ok(false);
                }
                if !owns_process(
                    Path::new("/proc"),
                    pid,
                    &target,
                    metadata["runtime"] == "rust-native",
                )? || !self.running()?
                {
                    return Ok(false);
                }
                if metadata["control_api"] != true {
                    return Ok(true);
                }
                let identity = lumi_service::client_request(
                    &self.socket,
                    &json!({"version":1,"operation":"ping","params":{}}),
                    Duration::from_secs(2),
                    |_, _| {},
                )
                .map_err(io::Error::other)?;
                Ok(healthy_reply(metadata, &identity, pid))
            })();
            if matches!(healthy, Ok(true)) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(io::Error::other(
            "The selected version's service did not become healthy within 15 seconds.",
        ))
    }
    fn enable(&mut self) -> io::Result<()> {
        ctl(&["enable", "lumi.service"], 15)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn systemd_paths_are_escaped_and_health_tracks_executable_instead_of_stable_launcher_argv() {
        let launcher = Path::new("/home/a % $ \\\"/.local/bin/lumi");
        let text = unit_text("[Service]\nExecStart=lumi daemon\n", launcher).unwrap();
        assert!(text.contains("%%"));
        assert!(text.contains("$$"));
        assert!(!text.contains("ExecStart=lumi daemon"));
        assert!(unit_text("unknown template", launcher).is_err());
        assert!(unit_text("ExecStart=lumi daemon", Path::new("/home/bad\n/lumi")).is_err());
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("version");
        fs::create_dir_all(target.join("bin")).unwrap();
        fs::write(target.join("bin/lumi"), b"native fixture").unwrap();
        let proc = root.path().join("proc");
        let task = proc.join("42");
        fs::create_dir_all(&task).unwrap();
        fs::write(
            task.join("cmdline"),
            b"/home/user/.local/bin/lumi\0daemon\0",
        )
        .unwrap();
        symlink(target.join("bin/lumi"), task.join("exe")).unwrap();
        assert!(owns_process(&proc, 42, &target, true).unwrap());
        assert!(!owns_process(&proc, 42, &target, false).unwrap());
        let other = root.path().join("other");
        fs::write(&other, b"other").unwrap();
        fs::remove_file(task.join("exe")).unwrap();
        symlink(other, task.join("exe")).unwrap();
        assert!(!owns_process(&proc, 42, &target, true).unwrap());
        fs::write(
            task.join("cmdline"),
            format!("{}\0daemon\0", target.join("bin/python").display()),
        )
        .unwrap();
        assert!(owns_process(&proc, 42, &target, false).unwrap());
    }
    #[test]
    fn legacy_metadata_is_inspected_as_text_and_health_preserves_old_api_capabilities() {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("lib/python3.13/site-packages/lumi");
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("__init__.py"),
            b"__version__ = \"0.2.0rc20\"\n",
        )
        .unwrap();
        let metadata = legacy_metadata(root.path()).unwrap();
        assert_eq!(metadata["version"], "0.2.0rc20");
        assert_eq!(metadata["control_api"], false);
        fs::write(
            package.join("service.py"),
            b"API_VERSION = 1\nHEALTH_IDENTITY = True\n",
        )
        .unwrap();
        let metadata = legacy_metadata(root.path()).unwrap();
        assert_eq!(metadata["control_api"], true);
        assert_eq!(metadata["pid_health"], true);
        assert!(healthy_reply(&metadata, &json!({"pid":42}), 42));
        assert!(!healthy_reply(&metadata, &json!({"pid":99}), 42));
        assert!(healthy_reply(&json!({"control_api":true}), &json!({}), 42));
        let native = json!({"runtime":"rust-native","version":"1-rust"});
        assert!(healthy_reply(
            &native,
            &json!({"pid":42,"lumi_version":"1-rust"}),
            42
        ));
        assert!(!healthy_reply(
            &native,
            &json!({"pid":42,"lumi_version":"2-rust"}),
            42
        ));
        fs::write(root.path().join("lumi-install.json"), b"{bad metadata").unwrap();
        assert!(legacy_metadata(root.path()).is_err());
    }

    #[test]
    fn stage_rejects_scripts_and_follows_no_source_symlinks() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::in_home(root.path(), None);
        let mut native = Native {
            paths,
            executable: root.path().join("unused"),
            socket: root.path().join("unused.sock"),
        };
        let script = root.path().join("script");
        fs::write(&script, b"#!/usr/bin/env python\n").unwrap();
        let candidate = root.path().join("candidate");
        assert!(native.stage(&candidate, &script).is_err());
        assert!(!candidate.exists());
        let link = root.path().join("link");
        symlink(script, &link).unwrap();
        assert!(native.stage(&candidate, &link).is_err());
    }
    #[test]
    #[ignore = "Run with LUMI_NATIVE_RELEASE pointing to an optimized native executable; never starts a service"]
    fn staged_release_verifies_offline_without_a_python_runtime() {
        let source = PathBuf::from(
            std::env::var_os("LUMI_NATIVE_RELEASE").expect("Pass an optimized native release path"),
        );
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::in_home(root.path(), None);
        let mut native = Native {
            paths,
            executable: source.clone(),
            socket: root.path().join("missing.sock"),
        };
        let candidate = root.path().join("candidate");
        native.stage(&candidate, &source).unwrap();
        let metadata = native.verify(&candidate, true).unwrap();
        assert_eq!(metadata["runtime"], "rust-native");
        assert!(metadata["version"].as_str().unwrap().ends_with("-rust"));
        let mut record = metadata.clone();
        record["schema_version"] = json!(1);
        fs::write(
            candidate.join("lumi-install.json"),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        assert_eq!(
            native.verify(&candidate, false).unwrap()["binary_sha256"],
            metadata["binary_sha256"]
        );
        fs::write(candidate.join("bin/lumi"), b"modified").unwrap();
        assert!(native.verify(&candidate, false).is_err());
        assert!(!native.socket.exists());
    }
}
