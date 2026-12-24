use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

#[test]
fn native_bootstrap_preserves_daemon_choices_and_paths_with_spaces() {
    let root = tempfile::tempdir().unwrap();
    let binary = root.path().join("native release");
    fs::write(&binary, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../install.sh");
    for (arguments, expected) in [
        (vec![], "install\n--daemon\n"),
        (vec!["--no-daemon"], "install\n--no-daemon\n"),
        (vec!["--rollback"], "install\n--rollback\n"),
        (
            vec!["--daemon", "--source", "/a path/lumi"],
            "install\n--daemon\n--source\n/a path/lumi\n",
        ),
    ] {
        let result = Command::new("bash")
            .arg(&script)
            .args(arguments)
            .env("LUMI_NATIVE_RELEASE", &binary)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8(result.stdout).unwrap(), expected);
    }
    let result = Command::new("bash")
        .arg(&script)
        .env("LUMI_NATIVE_RELEASE", "relative/path")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("absolute path"));
}

#[test]
fn uninstall_bootstrap_forwards_purge_and_privilege_choices_to_explicit_release() {
    let root = tempfile::tempdir().unwrap();
    let binary = root.path().join("native release");
    fs::write(&binary, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../uninstall.sh");
    for (arguments, expected) in [
        (vec![], "uninstall\n"),
        (vec!["--purge"], "uninstall\n--purge\n"),
        (
            vec!["--keep-udev", "--keep-linger"],
            "uninstall\n--keep-udev\n--keep-linger\n",
        ),
    ] {
        let result = Command::new("bash")
            .arg(&script)
            .args(arguments)
            .env("LUMI_NATIVE_RELEASE", &binary)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap(), expected);
    }
}

#[test]
fn release_bundle_bootstraps_use_the_adjacent_executable_without_source_builds() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("bin")).unwrap();
    let binary = root.path().join("bin/lumi");
    fs::write(&binary, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    for (name, expected) in [
        ("install.sh", "install\n--daemon\n"),
        ("uninstall.sh", "uninstall\n"),
    ] {
        let script = root.path().join(name);
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(name),
            &script,
        )
        .unwrap();
        let result = Command::new("bash")
            .arg(script)
            .env_remove("LUMI_NATIVE_RELEASE")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8(result.stdout).unwrap(), expected);
    }
}
