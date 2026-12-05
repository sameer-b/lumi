//! Process-level qualification without a serial device or production paths.
use serde_json::{Value, json};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn isolated_native_daemon_serves_status_metrics_and_graceful_shutdown() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("runtime/control.sock");
    let mut process = Process(
        Command::new(env!("CARGO_BIN_EXE_lumi-rust"))
            .env("HOME", directory.path())
            .env("XDG_RUNTIME_DIR", directory.path())
            .args(["--port", "/does-not-exist/lumi-test-panel", "--socket"])
            .arg(&socket)
            .arg("daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket.exists() && Instant::now() < deadline {
        assert!(
            process.0.try_wait().unwrap().is_none(),
            "native owner exited before binding"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let request = |operation: &str, params: Value| {
        lumi_service::client_request(
            &socket,
            &json!({"version":1,"operation":operation,"params":params}),
            Duration::from_secs(3),
            |_, _| {},
        )
        .unwrap()
    };
    let identity = request("ping", json!({}));
    assert!(
        identity["lumi_version"]
            .as_str()
            .is_some_and(|version| version.ends_with("-rust"))
    );
    let status = request("status", json!({}));
    assert_eq!(status["width"], 480);
    assert_eq!(status["height"], 480);
    assert_ne!(status["state"], "ready");
    let metrics = request("metrics", json!({"keys":["clock.time"]}));
    assert_eq!(metrics["available"], true);
    assert!(metrics["samples"]["clock.time"].is_object());
    let performance = request("performance", json!({}));
    assert_eq!(performance["schema_version"], 1);
    assert_eq!(performance["process"]["pid"], process.0.id());
    assert!(
        performance["stages"]["operation.status"]["count"]
            .as_u64()
            .unwrap()
            > 0
    );
    let output = Command::new(env!("CARGO_BIN_EXE_lumi-rust"))
        .env("HOME", directory.path())
        .arg("--socket")
        .arg(&socket)
        .args(["perf", "--json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["process"]["pid"], process.0.id());
    request("shutdown", json!({"power_off":false}));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = process.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < deadline, "owner did not stop");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!socket.exists());
}

#[test]
fn font_listing_and_face_catalog_work_offline_from_an_empty_home() {
    let directory = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_lumi-rust"))
            .env("HOME", directory.path())
            .env("XDG_RUNTIME_DIR", directory.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let fonts = run(&["fonts"]);
    assert!(fonts.starts_with("Face default: face\n"));
    assert!(fonts.contains("builtin:inter"));
    let faces = run(&["face", "list"]);
    assert!(faces.contains("builtin:telemetry"));
    let cache: Value = serde_json::from_str(&run(&["cache", "--json"])).unwrap();
    assert_eq!(cache["entries"], 0);
    assert_eq!(cache["max_bytes"], 512 * 1024 * 1024);
    assert!(!directory.path().join(".cache/lumi/conversions/v1").exists());
    assert!(run(&["ls-local"]).contains("(0 files)"));
    let cache: Value = serde_json::from_str(&run(&["cache", "clear", "--json"])).unwrap();
    assert_eq!(cache["bytes"], 0);
    assert!(!directory.path().join("lumi/control.sock").exists());
}

#[test]
fn native_doctor_is_read_only_and_does_not_require_a_running_owner() {
    let root = tempfile::tempdir().unwrap();
    let socket = root.path().join("missing.sock");
    let output = Command::new(env!("CARGO_BIN_EXE_lumi-rust"))
        .env("HOME", root.path())
        .env("XDG_RUNTIME_DIR", root.path())
        .arg("--socket")
        .arg(&socket)
        .args(["doctor", "--json", "--no-device"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["ok"], true);
    assert!(
        !report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check["name"] == "panel")
    );
    assert!(!socket.exists());
    assert!(!root.path().join(".config").exists());
}

#[test]
fn clients_start_one_native_owner_but_inspection_does_not_start_it() {
    let root = tempfile::tempdir().unwrap();
    let socket = root.path().join("runtime/control.sock");
    let invoke = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_lumi-rust"))
            .env("HOME", root.path())
            .env("XDG_RUNTIME_DIR", root.path())
            .args(["--port", "/does-not-exist/lumi-test-panel", "--socket"])
            .arg(&socket)
            .args(arguments)
            .output()
            .unwrap()
    };
    let invalid = Command::new(env!("CARGO_BIN_EXE_lumi-rust"))
        .env("HOME", root.path())
        .env("XDG_RUNTIME_DIR", root.path())
        .args(["--port", "/does-not-exist/lumi-test-panel", "info"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert!(
        String::from_utf8_lossy(&invalid.stderr)
            .contains("Device options configure the owner service")
    );
    let status = invoke(&["service", "status"]);
    assert!(!status.status.success());
    assert!(String::from_utf8_lossy(&status.stdout).contains("not running"));
    assert!(invoke(&["service", "stop"]).status.success());
    assert!(!invoke(&["perf", "--json"]).status.success());
    assert!(!socket.exists());
    let _ = invoke(&["info"]); // The deliberately missing panel may reject connect.
    let identity = lumi_service::launcher::probe(&socket).unwrap().unwrap();
    let _ = invoke(&["info"]);
    assert_eq!(
        lumi_service::launcher::probe(&socket).unwrap().unwrap()["pid"],
        identity["pid"]
    );
    let stop = invoke(&["service", "stop", "--keep-display"]);
    assert!(
        stop.status.success(),
        "{}",
        String::from_utf8_lossy(&stop.stderr)
    );
    assert!(String::from_utf8_lossy(&stop.stdout).contains("Service stopped."));
    assert!(!socket.exists());
}

#[test]
fn native_personal_backup_and_restore_work_without_python_or_a_service() {
    let root = tempfile::tempdir().unwrap();
    let original = root.path().join("original");
    let media = original.join(".local/share/lumi/media/current.mp4");
    std::fs::create_dir_all(media.parent().unwrap()).unwrap();
    std::fs::write(&media, b"private fixture video").unwrap();
    let config = original.join(".config/lumi");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("state.json"),
        serde_json::to_vec(
            &json!({"kind":"video","path":media,"device_name":"/mnt/SDCARD/video/current.mp4"}),
        )
        .unwrap(),
    )
    .unwrap();
    let archive = root.path().join("private.tar.gz");
    let socket = root.path().join("runtime/control.sock");
    let invoke = |home: &std::path::Path,
                  command: &str,
                  option: &str,
                  value: &std::path::Path,
                  check: bool| {
        let mut process = Command::new(env!("CARGO_BIN_EXE_lumi-rust"));
        process
            .env("HOME", home)
            .env("PATH", "/does-not-exist/lumi-test-tools")
            .arg("--socket")
            .arg(&socket)
            .arg(command)
            .arg(option)
            .arg(value);
        if check {
            process.arg("--check");
        }
        let output = process.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    invoke(&original, "setup-backup", "--output", &archive, false);
    let restored = root.path().join("restored");
    invoke(&restored, "setup-restore", "--source", &archive, true);
    assert!(!restored.exists());
    invoke(&restored, "setup-restore", "--source", &archive, false);
    let state: Value =
        serde_json::from_slice(&std::fs::read(restored.join(".config/lumi/state.json")).unwrap())
            .unwrap();
    assert_eq!(
        state["path"],
        json!(restored.join(".local/share/lumi/media/current.mp4"))
    );
    assert_eq!(
        std::fs::read(restored.join(".local/share/lumi/media/current.mp4")).unwrap(),
        b"private fixture video"
    );
    assert!(!socket.exists());
}
