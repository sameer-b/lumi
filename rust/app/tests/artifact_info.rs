//! Artifact inspection must work without a configured profile or external commands.
use std::{fs, process::Command};

#[test]
fn artifact_info_is_read_only_and_self_contained() {
    let profile = tempfile::tempdir().unwrap();
    let executable = std::env::var_os("LUMI_NATIVE_RELEASE").map_or_else(
        || env!("CARGO_BIN_EXE_lumi-rust").into(),
        std::path::PathBuf::from,
    );
    let output = Command::new(executable)
        .arg("artifact-info")
        .env_clear()
        .env("HOME", profile.path())
        .env("XDG_CONFIG_HOME", profile.path().join("config"))
        .env("XDG_DATA_HOME", profile.path().join("data"))
        .env("PATH", "/nonexistent")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let info: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(info["schema_version"], 1);
    assert_eq!(info["os"], "linux");
    assert_eq!(info["desktop"], cfg!(feature = "desktop"));
    assert_eq!(
        info["community_network"],
        cfg!(feature = "community-network")
    );
    let resources = info["resources"].as_object().unwrap();
    assert!(resources.contains_key("src/lumi/face_data/default-performance.json"));
    assert!(resources.contains_key("src/lumi/font_data/catalog.json"));
    assert!(resources.contains_key("community/catalog.json"));
    for record in resources.values() {
        assert!(record["bytes"].as_u64().unwrap() > 0);
        assert_eq!(record["sha256"].as_str().unwrap().len(), 64);
    }
    assert!(fs::read_dir(profile.path()).unwrap().next().is_none());
}
