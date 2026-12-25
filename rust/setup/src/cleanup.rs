//! Explicit cleanup of verified inactive versions with fail-closed process checks.
use crate::invalid;
use fs2::FileExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

fn version_name(name: &str) -> bool {
    name.is_ascii()
        && name.len() == 28
        && name.as_bytes().get(8) == Some(&b'T')
        && name.as_bytes().get(15) == Some(&b'-')
        && name[..8]
            .bytes()
            .chain(name[9..15].bytes())
            .all(|byte| byte.is_ascii_digit())
        && name[16..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
fn record(value: &Path, versions: &Path, protected: &mut BTreeSet<String>) {
    for path in [Some(value.to_owned()), value.canonicalize().ok()]
        .into_iter()
        .flatten()
    {
        if let Ok(relative) = path.strip_prefix(versions)
            && let Some(name) = relative.components().next()
        {
            protected.insert(name.as_os_str().to_string_lossy().into_owned());
        }
    }
}
/// Inspect command lines, working directories, selected environments and mappings.
/// # Errors
/// Fails closed when a potentially relevant live process cannot be inspected.
pub fn process_references(versions: &Path, proc: &Path) -> io::Result<BTreeSet<String>> {
    let versions = versions.canonicalize()?;
    let uid = fs::metadata("/proc/self")?.uid();
    let mut protected = BTreeSet::new();
    for task in fs::read_dir(proc)? {
        let task = task?;
        if !task
            .file_name()
            .to_string_lossy()
            .bytes()
            .all(|byte| byte.is_ascii_digit())
        {
            continue;
        }
        let path = task.path();
        let mut own = None;
        let mut potential = false;
        let mut command_known = false;
        let result = (|| -> io::Result<()> {
            own = Some(fs::metadata(&path)?.uid() == uid);
            let raw = crate::read(&path.join("cmdline"), 1024 * 1024, true)?;
            command_known = true;
            let arguments: Vec<_> = raw.split(|byte| *byte == 0).collect();
            potential = arguments.iter().take(2).any(|argument| {
                let name = Path::new(std::str::from_utf8(argument).unwrap_or(""))
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                name.starts_with("python") || name.starts_with("lumi")
            });
            for argument in &arguments {
                let value = Path::new(std::ffi::OsStr::from_bytes(argument));
                if value.is_absolute() {
                    record(value, &versions, &mut protected);
                }
            }
            if own != Some(true) || raw.is_empty() {
                return Ok(());
            }
            record(&fs::read_link(path.join("cwd"))?, &versions, &mut protected);
            for entry in
                crate::read(&path.join("environ"), 1024 * 1024, true)?.split(|byte| *byte == 0)
            {
                let mut parts = entry.splitn(2, |byte| *byte == b'=');
                let key = parts.next().unwrap_or_default();
                if matches!(key, b"PATH" | b"VIRTUAL_ENV" | b"PYTHONPATH") {
                    for item in parts.next().unwrap_or_default().split(|byte| *byte == b':') {
                        let value = Path::new(std::ffi::OsStr::from_bytes(item));
                        if value.is_absolute() {
                            record(value, &versions, &mut protected);
                        }
                    }
                }
            }
            let maps = crate::read(&path.join("maps"), 32 * 1024 * 1024, true)?;
            for (index, mut line) in maps.split(|byte| *byte == b'\n').enumerate() {
                if index > 100_000 {
                    return Err(invalid("A process map exceeds the inspection limit."));
                }
                for _ in 0..5 {
                    line = line.trim_ascii_start();
                    line = line
                        .iter()
                        .position(u8::is_ascii_whitespace)
                        .map_or(&[], |end| &line[end..]);
                }
                let line = line.trim_ascii_start();
                let line = line.strip_suffix(b" (deleted)").unwrap_or(line);
                let value = Path::new(std::ffi::OsStr::from_bytes(line));
                if value.is_absolute() {
                    record(value, &versions, &mut protected);
                }
            }
            Ok(())
        })();
        if let Err(error) = result
            && path.exists()
            && (error.kind() == io::ErrorKind::InvalidData
                || (own != Some(false) && (!command_known || potential)))
        {
            return Err(io::Error::other(format!(
                "Process {} could not be fully inspected; no cleanup performed: {error}",
                task.file_name().to_string_lossy()
            )));
        }
    }
    Ok(protected)
}
fn verified(path: &Path, uid: u32) -> io::Result<bool> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if !name.is_ascii() || !version_name(&name) {
        return Ok(false);
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.uid() != uid {
        return Ok(false);
    }
    let metadata = path.join("lumi-install.json");
    let Ok(info) = crate::read(&metadata, 8192, false) else {
        return Ok(false);
    };
    if fs::symlink_metadata(&metadata)?.uid() != uid {
        return Ok(false);
    }
    let info: Value = match serde_json::from_slice(&info) {
        Ok(value) => value,
        Err(_) => return Ok(false),
    };
    if info["schema_version"].as_u64() != Some(1) || info["version"].as_str().is_none() {
        return Ok(false);
    }
    if info["runtime"] == "rust-native" {
        let binary = path.join("bin/lumi");
        let Ok(metadata) = fs::symlink_metadata(binary) else {
            return Ok(false);
        };
        if !metadata.is_file() || metadata.uid() != uid || metadata.len() > 128 * 1024 * 1024 {
            return Ok(false);
        }
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path.join("bin/lumi"))?
            .take(128 * 1024 * 1024 + 1);
        let mut hash = Sha256::new();
        let mut buffer = [0; 8192];
        let mut read = 0;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            read += count;
            hash.update(&buffer[..count]);
        }
        Ok(read <= 128 * 1024 * 1024
            && info["binary_sha256"].as_str() == Some(&format!("{:x}", hash.finalize())))
    } else {
        // Recognize old managed environments without running their interpreter.
        let config = path.join("pyvenv.cfg");
        let Ok(config) = fs::symlink_metadata(config) else {
            return Ok(false);
        };
        Ok(config.is_file()
            && config.uid() == uid
            && config.len() <= 4096
            && path.join("bin/python").exists())
    }
}
fn bytes(path: &Path, depth: usize, entries: &mut usize) -> io::Result<u64> {
    if depth > 64 {
        return Err(invalid("Installation directory nesting exceeds limit."));
    }
    let mut total = 0_u64;
    for entry in fs::read_dir(path)? {
        *entries += 1;
        if *entries > 1_000_000 {
            return Err(invalid("Installation has too many directory entries."));
        }
        let path = entry?.path();
        let metadata = fs::symlink_metadata(&path)?;
        total = total
            .checked_add(metadata.len())
            .ok_or_else(|| invalid("Installation size overflows."))?;
        if metadata.is_dir() {
            total = total
                .checked_add(bytes(&path, depth + 1, entries)?)
                .ok_or_else(|| invalid("Installation size overflows."))?;
        }
    }
    Ok(total)
}
fn pointer(root: &Path, name: &str, versions: &Path) -> io::Result<Option<PathBuf>> {
    let path = root.join(name);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.file_type().is_symlink() {
        return Err(invalid("Expected a managed installation symlink."));
    }
    let target = path.canonicalize()?;
    if target.parent() != Some(versions) && target != root.join("venv") {
        return Err(invalid("Unexpected installation pointer target."));
    }
    Ok(Some(target))
}
fn lock(path: &Path, wait: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Installation lock is not a regular file."));
    }
    if wait {
        file.lock_exclusive()?;
    } else {
        file.try_lock_exclusive()?;
    }
    Ok(file)
}
/// Preserve current, rollback, live and N additional verified environments.
/// All inspection completes before mutation; process references are rechecked
/// before and after quarantine. Unknown entries are always retained.
/// # Errors
/// Rejects uncertain ownership, journals, unsafe pointers and changing targets.
pub fn cleanup(home: &Path, apply: bool, keep: u8) -> io::Result<Value> {
    let canonical_home;
    let home = if home.exists() {
        canonical_home = home.canonicalize()?;
        canonical_home.as_path()
    } else {
        home
    };
    let root = home.join(".local/share/lumi");
    let launcher = home.join(".local/bin/lumi");
    let active = match fs::symlink_metadata(&launcher) {
        Ok(metadata) => {
            if !metadata.file_type().is_symlink() {
                return Err(invalid("Refusing an unmanaged Lumi launcher."));
            }
            let target = launcher.canonicalize()?;
            let environment = target
                .parent()
                .filter(|path| path.file_name().is_some_and(|name| name == "bin"))
                .and_then(Path::parent)
                .ok_or_else(|| invalid("Unexpected Lumi launcher target."))?;
            let versions = root.join("versions");
            if target.file_name().is_none_or(|name| name != "lumi")
                || (environment.parent() != Some(versions.as_path())
                    && environment != root.join("venv"))
            {
                return Err(invalid(
                    "Refusing a launcher outside this Lumi installation.",
                ));
            }
            Some(environment.to_owned())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    cleanup_with(&root, apply, keep, |versions| {
        let mut references = process_references(versions, Path::new("/proc"))?;
        if let Some(active) = &active
            && active.parent() == Some(versions)
        {
            references.insert(
                active
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        Ok(references)
    })
}

#[allow(clippy::too_many_lines)] // Keep preflight and quarantine/recheck ordering visible as one transaction.
fn cleanup_with(
    root: &Path,
    apply: bool,
    mut keep: u8,
    mut references: impl FnMut(&Path) -> io::Result<BTreeSet<String>>,
) -> io::Result<Value> {
    if keep > 100 {
        return Err(invalid("Keep must be between 0 and 100."));
    }
    if !root.exists() {
        return Ok(json!({"apply":apply,"versions":[],"removed_bytes":0}));
    }
    let root = root.canonicalize()?;
    let _install = lock(&root.join("install.lock"), false)?;
    let _activation = lock(&root.join("activation.lock"), true)?;
    if fs::symlink_metadata(root.join("activation.json")).is_ok() {
        return Err(invalid(
            "An activation needs recovery; cleanup leaves it untouched.",
        ));
    }
    let versions = root.join("versions");
    if fs::symlink_metadata(&versions).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(invalid("The versions directory must not be a symlink."));
    }
    let mut protected = BTreeSet::new();
    for name in ["current", "previous"] {
        if let Some(target) = pointer(&root, name, &versions)?
            && target.parent() == Some(versions.as_path())
        {
            protected.insert(
                target
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    if !versions.exists() {
        return Ok(json!({"apply":apply,"versions":[],"removed_bytes":0}));
    }
    protected.extend(references(&versions)?);
    let uid = fs::metadata("/proc/self")?.uid();
    let mut paths = fs::read_dir(&versions)?
        .take(10001)
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    if paths.len() > 10000 {
        return Err(invalid("Too many installed version entries."));
    }
    paths.sort();
    paths.reverse();
    let mut rows = Vec::new();
    let mut candidates = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let known = verified(&path, uid)?;
        let reason = if protected.contains(&name) {
            "current, rollback or running process"
        } else if !known {
            "unrecognized; preserved"
        } else if keep > 0 {
            keep -= 1;
            "extra retained version"
        } else {
            ""
        };
        if reason.is_empty() {
            candidates.push((rows.len(), path.clone()));
        }
        rows.push(json!({"name":name,"reason":reason,"bytes":if known {bytes(&path,0,&mut 0)?} else {0},"removed":false}));
    }
    let mut removed = 0;
    if apply {
        for (index, path) in candidates {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if references(&versions)?.contains(&name) {
                rows[index]["reason"] = json!("running process found on recheck");
                continue;
            }
            if !verified(&path, uid)? {
                return Err(invalid(
                    "A cleanup target changed; remaining versions were preserved.",
                ));
            }
            let before = fs::symlink_metadata(&path)?;
            let quarantine = tempfile::Builder::new()
                .prefix(".cleanup-")
                .tempdir_in(&versions)?
                .keep();
            let moved = quarantine.join("environment");
            fs::rename(&path, &moved)?;
            let result = (|| -> io::Result<bool> {
                let live = references(&versions)?;
                if live.contains(&name)
                    || live.contains(
                        &quarantine
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    )
                {
                    return Ok(false);
                }
                let after = fs::symlink_metadata(&moved)?;
                if !after.is_dir() || before.ino() != after.ino() || before.dev() != after.dev() {
                    return Err(invalid("Cleanup target identity changed."));
                }
                fs::remove_dir_all(&moved)?;
                Ok(true)
            })();
            match result {
                Ok(true) => {
                    rows[index]["removed"] = json!(true);
                    removed += rows[index]["bytes"].as_u64().unwrap_or(0);
                }
                other => {
                    if moved.exists() {
                        fs::rename(&moved, &path)?;
                    }
                    match other {
                        Ok(false) => {
                            rows[index]["reason"] =
                                json!("running process found during quarantine");
                        }
                        Err(error) => return Err(error),
                        Ok(true) => unreachable!(),
                    }
                }
            }
            fs::remove_dir(&quarantine)?;
        }
    }
    Ok(json!({"apply":apply,"versions":rows,"removed_bytes":removed}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    fn version(root: &Path, index: u8) -> PathBuf {
        let path = root
            .join("versions")
            .join(format!("20261204T1200{index:02}-0123456789ab"));
        fs::create_dir_all(path.join("bin")).unwrap();
        fs::write(path.join("bin/lumi"), b"native fixture").unwrap();
        fs::write(path.join("lumi-install.json"),serde_json::to_vec(&json!({"schema_version":1,"version":"test-rust","runtime":"rust-native","binary_sha256":format!("{:x}",Sha256::digest(b"native fixture"))})).unwrap()).unwrap();
        path
    }
    #[test]
    fn dry_run_and_apply_preserve_current_rollback_running_extra_and_unknown_versions() {
        let root = tempfile::tempdir().unwrap();
        let paths: Vec<_> = (0..6).map(|index| version(root.path(), index)).collect();
        symlink(&paths[0], root.path().join("current")).unwrap();
        symlink(&paths[1], root.path().join("previous")).unwrap();
        let unknown = root.path().join("versions/unknown");
        fs::create_dir(&unknown).unwrap();
        let running = paths[2].file_name().unwrap().to_string_lossy().into_owned();
        let report = cleanup_with(root.path(), false, 1, |_| {
            Ok(BTreeSet::from([running.clone()]))
        })
        .unwrap();
        assert_eq!(report["removed_bytes"], 0);
        assert!(paths.iter().all(|path| path.exists()));
        let report = cleanup_with(root.path(), true, 1, |_| {
            Ok(BTreeSet::from([running.clone()]))
        })
        .unwrap();
        for path in [&paths[0], &paths[1], &paths[2], &paths[5], &unknown] {
            assert!(path.exists());
        }
        assert!(!paths[3].exists());
        assert!(!paths[4].exists());
        assert!(report["removed_bytes"].as_u64().unwrap() > 0);
    }
    #[test]
    fn uncertain_references_and_late_running_processes_preserve_candidates() {
        for mode in ["preflight", "recheck", "quarantine", "quarantine-error"] {
            let root = tempfile::tempdir().unwrap();
            let path = version(root.path(), 0);
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let mut calls = 0;
            let result = cleanup_with(root.path(), true, 0, |versions| {
                calls += 1;
                match (mode, calls) {
                    ("preflight", 1) | ("quarantine-error", 3) => {
                        Err(io::Error::other("inspection failed"))
                    }
                    ("recheck", 2) => Ok(BTreeSet::from([name.clone()])),
                    ("quarantine", 3) => Ok(fs::read_dir(versions)?
                        .filter_map(Result::ok)
                        .filter(|entry| {
                            entry.file_name().to_string_lossy().starts_with(".cleanup-")
                        })
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect()),
                    _ => Ok(BTreeSet::new()),
                }
            });
            if mode.ends_with("error") || mode == "preflight" {
                assert!(result.is_err());
            } else {
                assert!(result.is_ok());
            }
            assert!(path.join("bin/lumi").exists(), "{mode}");
        }
    }
    #[test]
    fn unmanaged_pointers_journals_symlinked_versions_and_unknown_metadata_are_preserved() {
        for mode in [
            "journal",
            "versions-link",
            "unmanaged-pointer",
            "plain-pointer",
            "bad-metadata",
        ] {
            let root = tempfile::tempdir().unwrap();
            let path = version(root.path(), 0);
            match mode {
                "journal" => fs::write(root.path().join("activation.json"), b"{}").unwrap(),
                "versions-link" => {
                    let moved = root.path().join("saved");
                    fs::rename(root.path().join("versions"), &moved).unwrap();
                    symlink(moved, root.path().join("versions")).unwrap();
                }
                "unmanaged-pointer" => symlink(root.path(), root.path().join("current")).unwrap(),
                "plain-pointer" => fs::write(root.path().join("current"), b"unmanaged").unwrap(),
                "bad-metadata" => fs::write(path.join("lumi-install.json"), b"broken").unwrap(),
                _ => unreachable!(),
            }
            let result = cleanup_with(root.path(), true, 0, |_| Ok(BTreeSet::new()));
            if mode == "bad-metadata" {
                assert!(result.is_ok());
                assert!(path.exists());
            } else {
                assert!(result.is_err());
            }
        }
        assert!(!version_name("20261204T120000-ABCDEFGHIJKL"));
        assert!(!version_name("éééééééééééééé"));
    }
    #[test]
    fn legacy_environments_and_modified_native_versions_are_handled_without_running_code() {
        let root = tempfile::tempdir().unwrap();
        let legacy = version(root.path(), 0);
        let modified = version(root.path(), 1);
        fs::write(
            legacy.join("lumi-install.json"),
            br#"{"schema_version":1,"version":"legacy"}"#,
        )
        .unwrap();
        fs::write(legacy.join("pyvenv.cfg"), b"home=/usr/bin\n").unwrap();
        let interpreter = root.path().join("external-interpreter");
        fs::write(&interpreter, b"never execute or delete").unwrap();
        symlink(&interpreter, legacy.join("bin/python")).unwrap();
        fs::write(modified.join("bin/lumi"), b"modified user contents").unwrap();
        let external = root.path().join("versions/20261204T999999-0123456789ab");
        symlink(root.path(), &external).unwrap();
        cleanup_with(root.path(), true, 0, |_| Ok(BTreeSet::new())).unwrap();
        assert!(!legacy.exists());
        assert!(modified.exists());
        assert!(external.is_symlink());
        assert_eq!(fs::read(interpreter).unwrap(), b"never execute or delete");
    }
    #[test]
    fn public_cleanup_rejects_unmanaged_launchers_before_touching_versions() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join(".local/share/lumi");
        let version = version(&root, 0);
        let launcher = home.path().join(".local/bin/lumi");
        fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        fs::write(&launcher, b"unmanaged launcher").unwrap();
        assert!(cleanup(home.path(), true, 0).is_err());
        assert!(version.exists());
        assert!(!root.join("install.lock").exists());
    }

    #[test]
    fn process_scans_protect_lexical_arguments_environment_cwd_and_mapped_native_code() {
        let root = tempfile::tempdir().unwrap();
        let versions = root.path().join("versions");
        fs::create_dir(&versions).unwrap();
        for name in ["argument", "environment", "working", "mapping"] {
            fs::create_dir(versions.join(name)).unwrap();
        }
        let proc = root.path().join("proc");
        let task = proc.join("123");
        fs::create_dir_all(&task).unwrap();
        fs::write(
            task.join("cmdline"),
            format!(
                "/usr/bin/lumi\0{}\0",
                versions.join("argument/bin/lumi").display()
            ),
        )
        .unwrap();
        fs::write(
            task.join("environ"),
            format!(
                "PATH=/usr/bin:{}\0",
                versions.join("environment/bin").display()
            ),
        )
        .unwrap();
        symlink(versions.join("working"), task.join("cwd")).unwrap();
        fs::write(
            task.join("maps"),
            format!(
                "123-456 r-xp 0000 08:01 1 {} (deleted)\n",
                versions.join("mapping/bin/lumi").display()
            ),
        )
        .unwrap();
        assert_eq!(
            process_references(&versions, &proc).unwrap(),
            BTreeSet::from(["argument", "environment", "working", "mapping"].map(str::to_owned))
        );
        fs::remove_file(task.join("maps")).unwrap();
        assert!(process_references(&versions, &proc).is_err());
    }
}
