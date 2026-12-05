//! Private setup archives compatible with the stable application's manifest.
//! Restore validates everything before writes and never starts a panel owner.
pub mod cleanup;
pub mod install;

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use fs2::FileExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const MAX_FILES: usize = 4096;
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
const ROOT: &str = "lumi-personal-setup";
const PREFIXES: [&str; 3] = [
    ".config/lumi/",
    ".local/share/lumi/face-assets/",
    ".local/share/lumi/media/",
];
type Payloads = BTreeMap<String, Vec<u8>>;
fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
fn relative(value: &str) -> io::Result<&Path> {
    if !PREFIXES.iter().any(|prefix| value.starts_with(prefix))
        || value.split('/').any(|part| matches!(part, "" | "." | ".."))
        || value.contains('\\')
    {
        return Err(invalid(
            "Personal backup contains an unsafe or unsupported path.",
        ));
    }
    Ok(Path::new(value))
}
fn no_links(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let mut current = root.to_owned();
    for component in root.ancestors() {
        if fs::symlink_metadata(component).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(invalid("Restore refuses a symlinked directory."));
        }
    }
    for part in relative.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return Err(invalid("Unsafe path component."));
        }
        current.push(part);
        if fs::symlink_metadata(&current).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(invalid(format!(
                "Restore refuses a symlink: {}",
                current.display()
            )));
        }
    }
    Ok(current)
}
fn read(path: &Path, limit: u64, follow: bool) -> io::Result<Vec<u8>> {
    let mut flags = libc::O_NONBLOCK;
    if !follow {
        flags |= libc::O_NOFOLLOW;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > limit {
        return Err(invalid("Setup input must be a bounded regular file."));
    }
    let mut data = Vec::new();
    file.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(invalid("Setup input exceeds its size limit."));
    }
    Ok(data)
}
fn insert(files: &mut Payloads, path: String, data: Vec<u8>) -> io::Result<()> {
    relative(&path)?;
    if data.len() as u64 > MAX_FILE
        || files.len() >= MAX_FILES
        || files.values().map(|data| data.len() as u64).sum::<u64>() + data.len() as u64 > MAX_TOTAL
    {
        return Err(invalid("Personal setup exceeds file-count or size limits."));
    }
    if files.insert(path, data).is_some() {
        return Err(invalid("Personal setup contains duplicate files."));
    }
    Ok(())
}
fn selected_media(home: &Path, explicit: Option<&Path>) -> io::Result<String> {
    let directory = home.join(".local/share/lumi/media").canonicalize()?;
    let candidate = if let Some(path) = explicit {
        path.to_owned()
    } else {
        let state: Value = serde_json::from_slice(&read(
            &home.join(".config/lumi/state.json"),
            1024 * 1024,
            true,
        )?)?;
        if state["kind"] != "video" {
            return Err(invalid(
                "The saved Lumi selection is not a video; select local media explicitly.",
            ));
        }
        let path = PathBuf::from(state["path"].as_str().unwrap_or(""));
        if path.is_file() {
            path
        } else {
            let name = state["device_name"]
                .as_str()
                .or(state["path"].as_str())
                .and_then(|path| Path::new(path).file_name())
                .ok_or_else(|| invalid("No saved video selection exists."))?;
            directory.join(name)
        }
    };
    let candidate = candidate.canonicalize()?;
    let local = candidate
        .strip_prefix(&directory)
        .map_err(|_| invalid("Selected video must be inside ~/.local/share/lumi/media."))?;
    let path = format!(
        ".local/share/lumi/media/{}",
        local
            .to_str()
            .ok_or_else(|| invalid("Media path is not UTF-8."))?
    );
    relative(&path)?;
    Ok(path)
}
fn collect(
    home: &Path,
    directory: &Path,
    files: &mut Payloads,
    depth: usize,
    visited: &mut usize,
) -> io::Result<()> {
    if depth > 32 {
        return Err(invalid("Setup directory nesting exceeds limit."));
    }
    let metadata = match fs::symlink_metadata(directory) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if metadata.file_type().is_symlink() {
        return Err(invalid("Cannot back up a symlinked Lumi directory."));
    }
    let mut paths = fs::read_dir(directory)?
        .take(MAX_FILES * 3 + 1)
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    *visited += paths.len();
    if *visited > MAX_FILES * 3 {
        return Err(invalid("Too many setup directory entries."));
    }
    paths.sort();
    for path in paths {
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(".lock"))
        {
            continue;
        }
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            collect(home, &path, files, depth + 1, visited)?;
        } else {
            if path.is_dir() {
                return Err(invalid("Cannot back up a symlinked directory."));
            }
            let name = path
                .strip_prefix(home)
                .map_err(|_| invalid("Setup path left home."))?
                .to_str()
                .ok_or_else(|| invalid("Setup path is not UTF-8."))?
                .to_owned();
            insert(files, name, read(&path, MAX_FILE, true)?)?;
        }
    }
    Ok(())
}
fn archive_entry<W: Write>(
    archive: &mut tar::Builder<W>,
    name: &str,
    data: &[u8],
) -> io::Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o600);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_cksum();
    archive.append_data(&mut header, format!("{ROOT}/{name}"), data)
}
/// Create a private, checksummed archive without replacing existing evidence.
/// # Errors
/// Rejects unsafe/oversized inputs, unavailable selected media, and existing outputs.
pub fn backup(destination: &Path, home: &Path, media: Option<&Path>) -> io::Result<Value> {
    let home = home.canonicalize()?;
    let selected = selected_media(&home, media)?;
    let mut files = Payloads::new();
    let mut visited = 0;
    for directory in [".config/lumi", ".local/share/lumi/face-assets"] {
        collect(&home, &home.join(directory), &mut files, 0, &mut visited)?;
    }
    insert(
        &mut files,
        selected.clone(),
        read(&no_links(&home, relative(&selected)?)?, MAX_FILE, false)?,
    )?;
    let destination = if destination.to_string_lossy().ends_with(".tar.gz") {
        destination.to_owned()
    } else {
        destination.with_extension("tar.gz")
    };
    let checksum = PathBuf::from(format!("{}.sha256", destination.display()));
    for path in [&destination, &checksum] {
        if fs::symlink_metadata(path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Backup or checksum already exists; choose a new path.",
            ));
        }
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".lumi-backup-")
        .tempfile_in(parent)?;
    let entries: Vec<_> = files.iter().map(|(name,data)|json!({"path":name,"bytes":data.len(),"sha256":format!("{:x}",Sha256::digest(data))})).collect();
    let manifest = json!({"schema_version":1,"created_at":chrono::Utc::now().to_rfc3339(),"files":entries,"playback_media":selected});
    {
        let gzip = GzEncoder::new(staged.as_file_mut(), Compression::default());
        let mut archive = tar::Builder::new(gzip);
        archive_entry(
            &mut archive,
            "manifest.json",
            &serde_json::to_vec_pretty(&manifest)?,
        )?;
        archive_entry(&mut archive, "LICENSE", include_bytes!("../../../LICENSE"))?;
        archive_entry(&mut archive,"README.txt",b"PRIVATE LUMI SETUP\nKeep this archive and checksum outside the OS disk. Install native Lumi, stop its service, then run lumi setup-restore --source BACKUP.tar.gz --check followed by the same command without --check. Use --replace to back up differing existing settings. The selected video path is relocated to the current account. Start Lumi after restoring.\n")?;
        for (name, data) in &files {
            archive_entry(&mut archive, &format!("files/{name}"), data)?;
        }
        archive.into_inner()?.finish()?;
    }
    staged.as_file().sync_all()?;
    let bytes = staged.as_file().metadata()?.len();
    staged.as_file_mut().seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024].into_boxed_slice();
    loop {
        let count = staged.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    let digest = format!("{:x}", hash.finalize());
    let mut sidecar = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&checksum)?;
    if let Err(error) = staged.persist_noclobber(&destination) {
        drop(sidecar);
        let _ = fs::remove_file(&checksum);
        return Err(error.error);
    }
    writeln!(
        sidecar,
        "{digest}  {}",
        destination
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    )?;
    sidecar.sync_all()?;
    File::open(parent)?.sync_all()?;
    Ok(
        json!({"archive":destination,"sha256":digest,"bytes":bytes,"files":files.len(),"payload_bytes":files.values().map(Vec::len).sum::<usize>(),"playback_media":selected}),
    )
}
fn load(source: &Path) -> io::Result<(Value, Payloads)> {
    if source.is_dir() {
        let manifest: Value = serde_json::from_slice(&read(
            &no_links(source, Path::new("manifest.json"))?,
            1024 * 1024,
            false,
        )?)?;
        let entries = manifest["files"]
            .as_array()
            .filter(|entries| !entries.is_empty() && entries.len() <= MAX_FILES)
            .ok_or_else(|| invalid("Unsupported personal setup backup."))?;
        let mut files = Payloads::new();
        for entry in entries {
            let name = entry["path"]
                .as_str()
                .ok_or_else(|| invalid("Missing setup path."))?;
            let path = no_links(&source.join("files"), relative(name)?)?;
            insert(&mut files, name.into(), read(&path, MAX_FILE, false)?)?;
        }
        Ok((manifest, files))
    } else {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(source)?;
        if !file.metadata()?.is_file() || file.metadata()?.len() > MAX_TOTAL + 16 * 1024 * 1024 {
            return Err(invalid("Invalid setup archive."));
        }
        let decoded = GzDecoder::new(file).take(MAX_TOTAL + 16 * 1024 * 1024 + 1);
        let mut archive = tar::Archive::new(decoded);
        let mut manifest = None;
        let mut files = Payloads::new();
        for (index, entry) in archive.entries()?.enumerate() {
            if index > MAX_FILES * 3 + 16 {
                return Err(invalid("Too many setup archive entries."));
            }
            let mut entry = entry?;
            let path = entry.path()?.into_owned();
            let name = path
                .to_str()
                .ok_or_else(|| invalid("Archive path is not UTF-8."))?;
            if name.split('/').any(|part| matches!(part, "." | "..")) || name.starts_with('/') {
                return Err(invalid("Unsafe archive path."));
            }
            if entry.header().entry_type().is_dir() {
                continue;
            }
            if !entry.header().entry_type().is_file() {
                return Err(invalid(
                    "Setup archives cannot contain links or special files.",
                ));
            }
            let local = name
                .strip_prefix(&format!("{ROOT}/"))
                .ok_or_else(|| invalid("Unexpected archive root."))?;
            let limit = if local.starts_with("files/") {
                MAX_FILE
            } else {
                1024 * 1024
            };
            if entry.size() > limit {
                return Err(invalid("Archive entry exceeds its size limit."));
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            if local == "manifest.json" {
                if manifest.is_some() {
                    return Err(invalid("Duplicate setup manifest."));
                }
                manifest = Some(serde_json::from_slice(&data)?);
            } else if let Some(relative) = local.strip_prefix("files/") {
                insert(&mut files, relative.into(), data)?;
            } else if !matches!(local, "LICENSE" | "README.txt" | "restore.py") {
                return Err(invalid("Unexpected archive metadata."));
            }
        }
        Ok((
            manifest.ok_or_else(|| invalid("Missing setup manifest."))?,
            files,
        ))
    }
}
fn verified(source: &Path, home: &Path) -> io::Result<(Payloads, u64)> {
    let (manifest, mut files) = load(source)?;
    if manifest["schema_version"].as_u64() != Some(1) {
        return Err(invalid("Unsupported personal setup schema."));
    }
    let entries = manifest["files"]
        .as_array()
        .filter(|entries| !entries.is_empty() && entries.len() <= MAX_FILES)
        .ok_or_else(|| invalid("Unsupported personal setup backup."))?;
    if entries.len() != files.len() {
        return Err(invalid("Setup manifest and payload counts differ."));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0;
    for entry in entries {
        let name = entry["path"]
            .as_str()
            .ok_or_else(|| invalid("Missing setup path."))?;
        relative(name)?;
        if !seen.insert(name) {
            return Err(invalid("Duplicate setup manifest path."));
        }
        let data = files
            .get(name)
            .ok_or_else(|| invalid("Missing setup payload."))?;
        let size = entry["bytes"]
            .as_u64()
            .ok_or_else(|| invalid("Invalid setup file size."))?;
        if size > MAX_FILE
            || size != data.len() as u64
            || entry["sha256"].as_str() != Some(&format!("{:x}", Sha256::digest(data)))
        {
            return Err(invalid(format!("Setup checksum or size failed: {name}")));
        }
        total += size;
        if total > MAX_TOTAL {
            return Err(invalid("Personal setup exceeds the restore size limit."));
        }
    }
    if let Some(media) = manifest
        .get("playback_media")
        .filter(|value| !value.is_null())
    {
        let name = media
            .as_str()
            .ok_or_else(|| invalid("Invalid backup playback media."))?;
        relative(name)?;
        if !name.starts_with(PREFIXES[2]) || !files.contains_key(name) {
            return Err(invalid("Backup playback media is missing."));
        }
        let data = files
            .get_mut(".config/lumi/state.json")
            .ok_or_else(|| invalid("Backup playback settings are missing."))?;
        let mut state: Value = serde_json::from_slice(data)?;
        let object = state
            .as_object_mut()
            .ok_or_else(|| invalid("Invalid playback settings."))?;
        object.insert("path".into(), json!(home.join(name)));
        *data = serde_json::to_vec_pretty(&state)?;
        data.push(b'\n');
    }
    Ok((files, total))
}
fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Destination has no parent."))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".lumi-restore-")
        .tempfile_in(parent)?;
    staged.write_all(data)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    File::open(parent)?.sync_all()
}
/// Validate and restore an old extracted bundle or a native `.tar.gz` archive.
/// `check` performs no writes. Replacement first preserves all differing files.
/// # Errors
/// Rejects invalid payloads, unsafe targets, conflicts without replacement,
/// active owner sockets, and filesystem failures.
pub fn restore(
    source: &Path,
    home: &Path,
    replace: bool,
    check: bool,
    socket: &Path,
) -> io::Result<Value> {
    restore_with(source, home, replace, check, socket, || {})
}
fn restore_with(
    source: &Path,
    home: &Path,
    replace: bool,
    check: bool,
    socket: &Path,
    before_lock: impl FnOnce(),
) -> io::Result<Value> {
    let (files, total) = verified(source, home)?;
    let mut conflicts = Vec::new();
    let mut existing = BTreeMap::new();
    for (name, data) in &files {
        let path = no_links(home, relative(name)?)?;
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                if !metadata.is_file() {
                    return Err(invalid("Restore destination is not a regular file."));
                }
                let prior = read(&path, MAX_FILE, false)?;
                if prior != *data {
                    conflicts.push(name.clone());
                }
                existing.insert(name.clone(), Some(prior));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                existing.insert(name.clone(), None);
            }
            Err(error) => return Err(error),
        }
    }
    if !conflicts.is_empty() && !replace {
        return Err(invalid(
            "Existing settings differ. Stop Lumi and use --replace to back them up before replacing them.",
        ));
    }
    let mut result = json!({"files":files.len(),"bytes":total,"checked":check,"backup":null});
    if check {
        return Ok(result);
    }
    let activation = no_links(home, Path::new(".local/share/lumi/activation.lock"))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(activation.parent().unwrap_or(home))?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(activation)?;
    if !lock.metadata()?.is_file() {
        return Err(invalid("Activation lock is not a regular file."));
    }
    before_lock();
    lock.lock_exclusive()?;
    if fs::symlink_metadata(socket).is_ok() {
        return Err(invalid(
            "Stop Lumi before restoring: systemctl --user stop lumi.service",
        ));
    }
    for (name, prior) in &existing {
        let path = no_links(home, relative(name)?)?;
        let current = match read(&path, MAX_FILE, false) {
            Ok(data) => Some(data),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if current != *prior {
            return Err(invalid(
                "Settings changed while waiting to restore; retry after closing Lumi.",
            ));
        }
    }
    if !conflicts.is_empty() {
        let directory = home.join(".local/state/lumi/setup-backups");
        no_links(home, Path::new(".local/state/lumi/setup-backups"))?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)?;
        let backup = tempfile::Builder::new()
            .prefix(&chrono::Utc::now().format("%Y%m%dT%H%M%S-").to_string())
            .tempdir_in(directory)?;
        for name in &conflicts {
            atomic_write(
                &no_links(backup.path(), relative(name)?)?,
                &read(&no_links(home, relative(name)?)?, MAX_FILE, false)?,
            )?;
        }
        result["backup"] = json!(backup.keep());
    }
    for (name, data) in &files {
        atomic_write(&no_links(home, relative(name)?)?, data)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    fn fixture(root: &Path) -> PathBuf {
        let source = root.join("source");
        fs::create_dir_all(source.join("files/.config/lumi")).unwrap();
        fs::create_dir_all(source.join("files/.local/share/lumi/media")).unwrap();
        let contents=[(".config/lumi/state.json",serde_json::to_vec(&json!({"kind":"video","path":"/old/home/video.mp4","device_name":"/mnt/SDCARD/video/clip.mp4"})).unwrap()),(".config/lumi/brightness",b"100\n".to_vec()),(".local/share/lumi/media/clip.mp4",b"test video".to_vec())];
        let entries:Vec<_>=contents.iter().map(|(name,data)| { fs::write(source.join("files").join(name),data).unwrap(); json!({"path":name,"bytes":data.len(),"sha256":format!("{:x}",Sha256::digest(data))}) }).collect();
        fs::write(source.join("manifest.json"),serde_json::to_vec(&json!({"schema_version":1,"files":entries,"playback_media":".local/share/lumi/media/clip.mp4"})).unwrap()).unwrap();
        source
    }
    #[test]
    fn extracted_reference_backup_relocates_playback_and_preserves_conflicts() {
        let root = tempfile::tempdir().unwrap();
        let source = fixture(root.path());
        let home = root.path().join("new-home");
        let socket = root.path().join("missing.sock");
        assert_eq!(
            restore(&source, &home, false, true, &socket).unwrap()["checked"],
            true
        );
        assert!(!home.exists());
        restore(&source, &home, false, false, &socket).unwrap();
        let state: Value =
            serde_json::from_slice(&fs::read(home.join(".config/lumi/state.json")).unwrap())
                .unwrap();
        assert_eq!(
            state["path"],
            json!(home.join(".local/share/lumi/media/clip.mp4"))
        );
        assert_eq!(state["device_name"], "/mnt/SDCARD/video/clip.mp4");
        let brightness = home.join(".config/lumi/brightness");
        fs::write(&brightness, b"33\n").unwrap();
        assert!(restore(&source, &home, false, false, &socket).is_err());
        assert_eq!(fs::read(&brightness).unwrap(), b"33\n");
        let result = restore(&source, &home, true, false, &socket).unwrap();
        let previous =
            Path::new(result["backup"].as_str().unwrap()).join(".config/lumi/brightness");
        assert_eq!(fs::read(previous).unwrap(), b"33\n");
        assert_eq!(fs::read(&brightness).unwrap(), b"100\n");
        assert_eq!(
            brightness.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    #[test]
    fn all_payloads_and_destinations_are_validated_before_configuration_writes() {
        for failure in [
            "checksum",
            "traversal",
            "duplicate",
            "source-link",
            "target-link",
            "running",
            "future-schema",
            "bad-size",
        ] {
            let root = tempfile::tempdir().unwrap();
            let source = fixture(root.path());
            let home = root.path().join("new-home");
            let socket = root.path().join("control.sock");
            let manifest = source.join("manifest.json");
            let mut value: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
            match failure {
                "checksum" => value["files"][0]["sha256"] = json!("0".repeat(64)),
                "traversal" => value["files"][0]["path"] = json!(".config/lumi/../../outside"),
                "duplicate" => {
                    let entry = value["files"][0].clone();
                    value["files"].as_array_mut().unwrap().push(entry);
                }
                "source-link" => {
                    let file = source.join("files/.config/lumi/brightness");
                    fs::remove_file(&file).unwrap();
                    symlink(root.path().join("outside"), file).unwrap();
                }
                "target-link" => {
                    fs::create_dir_all(&home).unwrap();
                    symlink(root.path().join("outside"), home.join(".config")).unwrap();
                }
                "running" => fs::write(&socket, b"").unwrap(),
                "future-schema" => value["schema_version"] = json!(2),
                "bad-size" => value["files"][0]["bytes"] = json!(-1),
                _ => unreachable!(),
            }
            fs::write(manifest, serde_json::to_vec(&value).unwrap()).unwrap();
            assert!(
                restore(&source, &home, false, false, &socket).is_err(),
                "{failure}"
            );
            assert!(!home.join(".config/lumi/state.json").exists(), "{failure}");
        }
    }
    #[test]
    fn changes_while_waiting_for_activation_are_never_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let source = fixture(root.path());
        let home = root.path().join("home");
        let socket = root.path().join("missing.sock");
        restore(&source, &home, false, false, &socket).unwrap();
        let brightness = home.join(".config/lumi/brightness");
        fs::write(&brightness, b"33\n").unwrap();
        let lock = File::open(home.join(".local/share/lumi/activation.lock")).unwrap();
        lock.lock_exclusive().unwrap();
        let (ready, waiting) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            restore_with(&source, &home, true, false, &socket, || {
                ready.send(()).unwrap();
            })
        });
        waiting
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        fs::write(&brightness, b"66\n").unwrap();
        FileExt::unlock(&lock).unwrap();
        assert!(
            worker
                .join()
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("Settings changed")
        );
        assert_eq!(fs::read(brightness).unwrap(), b"66\n");
    }

    #[test]
    fn archive_links_and_duplicate_manifests_are_rejected_without_extracting() {
        for link in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("unsafe.tar.gz");
            let mut archive = tar::Builder::new(GzEncoder::new(
                File::create(&path).unwrap(),
                Compression::default(),
            ));
            archive_entry(&mut archive, "manifest.json", b"{}").unwrap();
            if link {
                let mut header = tar::Header::new_gnu();
                header.set_size(0);
                header.set_mode(0o600);
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_link_name("/tmp/outside").unwrap();
                header.set_cksum();
                archive
                    .append_data(
                        &mut header,
                        format!("{ROOT}/files/.config/lumi/unsafe"),
                        io::empty(),
                    )
                    .unwrap();
            } else {
                archive_entry(&mut archive, "manifest.json", b"{}").unwrap();
            }
            archive.into_inner().unwrap().finish().unwrap();
            let home = root.path().join("new-home");
            assert!(restore(&path, &home, false, false, &root.path().join("missing")).is_err());
            assert!(!home.exists());
        }
    }

    #[test]
    fn native_archive_round_trip_keeps_settings_assets_video_and_checksums() {
        let root = tempfile::tempdir().unwrap();
        let source = fixture(root.path());
        let home = root.path().join("home");
        restore(&source, &home, false, false, &root.path().join("missing")).unwrap();
        fs::write(home.join(".config/lumi/overlay.json.lock"), b"").unwrap();
        let assets = home.join(".local/share/lumi/face-assets");
        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("face.bin"), b"face").unwrap();
        let output = root.path().join("private.tar.gz");
        let result = backup(&output, &home, None).unwrap();
        assert_eq!(result["files"], 4);
        let bytes = fs::read(&output).unwrap();
        assert_eq!(result["sha256"], format!("{:x}", Sha256::digest(&bytes)));
        assert_eq!(
            output.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(PathBuf::from(format!("{}.sha256", output.display())).exists());
        assert!(backup(&output, &home, None).is_err());
        assert_eq!(fs::read(&output).unwrap(), bytes);
        let target = root.path().join("relocated");
        restore(&output, &target, false, true, &root.path().join("missing")).unwrap();
        assert!(!target.exists());
        restore(&output, &target, false, false, &root.path().join("missing")).unwrap();
        assert_eq!(
            fs::read(target.join(".local/share/lumi/media/clip.mp4")).unwrap(),
            b"test video"
        );
        assert_eq!(
            fs::read(target.join(".local/share/lumi/face-assets/face.bin")).unwrap(),
            b"face"
        );
        assert!(!target.join(".config/lumi/overlay.json.lock").exists());
    }
    #[test]
    fn backup_follows_setting_file_links_but_rejects_directory_links_and_external_media() {
        let root = tempfile::tempdir().unwrap();
        let source = fixture(root.path());
        let home = root.path().join("home");
        restore(&source, &home, false, false, &root.path().join("missing")).unwrap();
        let external = root.path().join("overlay.json");
        fs::write(&external, b"{\"layout\":\"clock\"}").unwrap();
        symlink(&external, home.join(".config/lumi/overlay.json")).unwrap();
        assert!(backup(&root.path().join("valid.tar.gz"), &home, None).is_ok());
        assert!(backup(&root.path().join("bad.tar.gz"), &home, Some(&external)).is_err());
        symlink(root.path(), home.join(".config/lumi/linked-directory")).unwrap();
        assert!(backup(&root.path().join("bad.tar.gz"), &home, None).is_err());
    }
}
