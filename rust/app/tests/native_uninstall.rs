//! Real private files and process/IPC lifecycle; systemd is an isolated stub.
use lumi_setup::install::{Paths, desktop_entry};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

fn executable() -> PathBuf {
    std::env::var_os("LUMI_NATIVE_RELEASE").map_or_else(
        || PathBuf::from(env!("CARGO_BIN_EXE_lumi-rust")),
        PathBuf::from,
    )
}

struct Profile {
    root: tempfile::TempDir,
    home: PathBuf,
    paths: Paths,
    socket: PathBuf,
    commands: PathBuf,
    bin: PathBuf,
}
impl Profile {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home with spaces");
        let paths = Paths::in_home(&home, Some(&home.join("custom-data")));
        let target = paths.root.join("versions/20261224T000000-000000000001");
        fs::create_dir_all(target.join("bin")).unwrap();
        fs::write(target.join("bin/lumi"), b"private fixture").unwrap();
        fs::write(
            target.join("lumi-install.json"),
            json!({"schema_version":1,"version":"fixture-rust","runtime":"rust-native"})
                .to_string(),
        )
        .unwrap();
        symlink(&target, paths.root.join("current")).unwrap();
        fs::create_dir_all(paths.launcher.parent().unwrap()).unwrap();
        symlink(paths.root.join("current/bin/lumi"), &paths.launcher).unwrap();
        fs::create_dir_all(paths.desktop.parent().unwrap()).unwrap();
        fs::write(&paths.desktop, desktop_entry(&paths.launcher).unwrap()).unwrap();
        fs::create_dir_all(paths.unit.parent().unwrap()).unwrap();
        fs::write(
            &paths.unit,
            format!(
                "[Service]\nExecStart=\"{}\" daemon\n",
                paths.launcher.display()
            ),
        )
        .unwrap();
        fs::create_dir_all(&paths.config).unwrap();
        fs::write(paths.config.join("keep.json"), b"personal settings").unwrap();
        fs::create_dir_all(paths.root.join("media")).unwrap();
        fs::write(paths.root.join("media/keep.mp4"), b"personal media").unwrap();
        let bin = root.path().join("commands");
        fs::create_dir(&bin).unwrap();
        let script = bin.join("systemctl");
        fs::write(&script, "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$LUMI_QUALIFICATION_COMMANDS\"\ncase \"$*\" in\n'--user is-active -q lumi.service') exit \"${LUMI_QUALIFICATION_SERVICE_EXIT:-3}\" ;;\n'--user show --property=MainPID --value lumi.service') printf '%s\\n' \"${LUMI_QUALIFICATION_MAIN_PID:-0}\" ;;\n'--user disable lumi.service'|'--user daemon-reload') exit 0 ;;\n*) exit 95 ;;\nesac\n").unwrap();
        fs::set_permissions(script, fs::Permissions::from_mode(0o700)).unwrap();
        let sudo = bin.join("sudo");
        fs::write(&sudo, "#!/bin/sh\nprintf 'stubbed sudo %s\\n' \"$*\" >> \"$LUMI_QUALIFICATION_COMMANDS\"\ncase \"$*\" in\n'install '*|'udevadm '*|-v) exit 0 ;;\n*) exit 95 ;;\nesac\n").unwrap();
        fs::set_permissions(sudo, fs::Permissions::from_mode(0o700)).unwrap();
        symlink("/usr/bin/dirname", bin.join("dirname")).unwrap();
        let socket = root.path().join("runtime/control.sock");
        let commands = root.path().join("calls");
        Self {
            root,
            home,
            paths,
            socket,
            commands,
            bin,
        }
    }
    fn command(&self) -> Command {
        let mut command = Command::new(executable());
        command
            .env("HOME", &self.home)
            .env("XDG_DATA_HOME", self.home.join("custom-data"))
            .env("XDG_RUNTIME_DIR", self.root.path())
            .env("PATH", &self.bin)
            .env("LUMI_QUALIFICATION_COMMANDS", &self.commands)
            .arg("--socket")
            .arg(&self.socket)
            .stdin(Stdio::null());
        command
    }
    fn uninstall(&self, purge: bool) -> Output {
        let mut command = self.command();
        command.args(["uninstall", "--keep-udev", "--keep-linger"]);
        if purge {
            command.arg("--purge");
        }
        command.output().unwrap()
    }
    fn assert_removed(&self, purge: bool) {
        for path in [
            &self.paths.launcher,
            &self.paths.desktop,
            &self.paths.unit,
            &self.paths.root.join("current"),
            &self.paths.root.join("versions"),
        ] {
            assert!(fs::symlink_metadata(path).is_err(), "{}", path.display());
        }
        assert_eq!(self.paths.config.join("keep.json").exists(), !purge);
        assert_eq!(self.paths.root.join("media/keep.mp4").exists(), !purge);
        assert!(self.paths.root.join("install.lock").is_file());
        assert!(self.paths.root.join("activation.lock").is_file());
    }
}
#[test]
fn real_cli_removes_private_files_and_preserves_or_purges_only_selected_user_data() {
    for purge in [false, true] {
        let profile = Profile::new();
        let result = profile.uninstall(purge);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        profile.assert_removed(purge);
        let commands = fs::read_to_string(&profile.commands).unwrap();
        assert!(commands.contains("--user disable lumi.service\n--user daemon-reload\n"));
        assert!(!commands.contains("--user stop"));
        if !purge {
            assert_eq!(
                fs::read(profile.paths.config.join("keep.json")).unwrap(),
                b"personal settings"
            );
        }
    }
}
#[test]
#[ignore = "requires LUMI_NATIVE_RELEASE pointing to a qualified release executable below 128 MiB"]
fn release_install_upgrade_rollback_and_uninstall_keep_the_personal_setup() {
    let source = std::env::var_os("LUMI_NATIVE_RELEASE").expect("set LUMI_NATIVE_RELEASE");
    let profile = Profile::new();
    // Personal setup may survive an OS/app reinstall; no previous code or
    // launcher is present for this first native installation.
    for path in [
        profile.paths.launcher.clone(),
        profile.paths.desktop.clone(),
        profile.paths.unit.clone(),
        profile.paths.root.join("current"),
    ] {
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir_all(profile.paths.root.join("versions")).unwrap();
    let run = |arguments: &[&str]| {
        let result = profile.command().args(arguments).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    let install = || {
        let result = profile
            .command()
            .args(["install", "--no-daemon", "--source"])
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        profile.paths.root.join("current").canonicalize().unwrap()
    };
    let first = install();
    assert!(!profile.paths.root.join("previous").exists());
    let second = install();
    assert_ne!(first, second);
    assert_eq!(
        profile.paths.root.join("previous").canonicalize().unwrap(),
        first
    );
    run(&["rollback"]);
    assert_eq!(
        profile.paths.root.join("current").canonicalize().unwrap(),
        first
    );
    assert_eq!(
        profile.paths.root.join("previous").canonicalize().unwrap(),
        second
    );
    run(&["uninstall", "--keep-udev", "--keep-linger"]);
    profile.assert_removed(false);
    assert_eq!(
        fs::read(profile.paths.config.join("keep.json")).unwrap(),
        b"personal settings"
    );
    assert_eq!(
        fs::read(profile.paths.root.join("media/keep.mp4")).unwrap(),
        b"personal media"
    );
}
#[test]
fn unavailable_service_manager_and_unmanaged_unit_abort_before_removal() {
    for mode in ["unavailable", "foreign-unit", "stopping-foreign-owner"] {
        let profile = Profile::new();
        let mut command = profile.command();
        if mode == "unavailable" {
            command.env("LUMI_QUALIFICATION_SERVICE_EXIT", "1");
        } else if mode == "foreign-unit" {
            fs::write(
                &profile.paths.unit,
                "[Service]\nExecStart=/usr/bin/lumi daemon\n",
            )
            .unwrap();
        } else {
            command.env(
                "LUMI_QUALIFICATION_MAIN_PID",
                std::process::id().to_string(),
            );
        }
        let result = command
            .args(["uninstall", "--keep-udev", "--keep-linger"])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(profile.paths.launcher.exists());
        assert!(profile.paths.desktop.exists());
        assert!(profile.paths.root.join("current/bin/lumi").exists());
        assert_eq!(
            fs::read(profile.paths.root.join("media/keep.mp4")).unwrap(),
            b"personal media"
        );
        let commands = fs::read_to_string(&profile.commands).unwrap();
        assert!(!commands.contains("--user disable"));
        assert!(!commands.contains("--user stop"));
    }
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn native_binary(profile: &Profile) -> PathBuf {
    let binary = profile.paths.root.join("current/bin/lumi");
    fs::remove_file(&binary).unwrap();
    if fs::hard_link(executable(), &binary).is_err() {
        fs::copy(executable(), &binary).unwrap();
    }
    binary
}
#[test]
fn source_wrapper_can_uninstall_using_the_native_installation_without_cargo_or_python() {
    let profile = Profile::new();
    native_binary(&profile);
    let result = Command::new("/bin/bash")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../uninstall.sh"))
        .args(["--keep-udev", "--keep-linger"])
        .env("HOME", &profile.home)
        .env("XDG_DATA_HOME", profile.home.join("custom-data"))
        .env("XDG_RUNTIME_DIR", profile.root.path())
        .env("PATH", &profile.bin)
        .env("LUMI_QUALIFICATION_COMMANDS", &profile.commands)
        .env_remove("LUMI_NATIVE_RELEASE")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    profile.assert_removed(false);
}
#[test]
fn manually_started_native_owner_is_identified_and_stopped_before_removal() {
    let profile = Profile::new();
    let binary = native_binary(&profile);
    let mut command = Command::new(&binary);
    command
        .env("HOME", &profile.home)
        .env("XDG_DATA_HOME", profile.home.join("custom-data"))
        .env("XDG_RUNTIME_DIR", profile.root.path())
        .env("PATH", &profile.bin)
        .args([
            "--port",
            "/does-not-exist/lumi-uninstall-test-panel",
            "--socket",
        ])
        .arg(&profile.socket)
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut process = Process(command.spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !profile.socket.exists() {
        assert!(
            process.0.try_wait().unwrap().is_none(),
            "private owner exited before binding"
        );
        assert!(Instant::now() < deadline, "private owner did not bind");
        std::thread::sleep(Duration::from_millis(10));
    }
    let result = profile.uninstall(false);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    profile.assert_removed(false);
    assert!(process.0.wait().unwrap().success());
    assert!(!profile.socket.exists());
    assert!(
        !fs::read_to_string(&profile.commands)
            .unwrap()
            .contains("--user stop")
    );
}
