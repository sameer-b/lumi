//! Native release assembly. Publication still requires the separate parity/CI gates.
use crate::{invalid, read, release};
use flate2::{Compression, GzBuilder};
use lumi_sensors::external::run_bounded;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, BufRead, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Component, Path, PathBuf},
    process::Command,
    time::Duration,
};

const MAX_FILES: usize = 10_000;
const MAX_FILE: u64 = 128 * 1024 * 1024;
const MAX_SOURCE: u64 = 512 * 1024 * 1024;
type Files = BTreeMap<String, (Vec<u8>, u32)>;
pub struct Request {
    pub root: PathBuf,
    pub binary: PathBuf,
    pub metadata: PathBuf,
    pub tree: PathBuf,
    pub tag: String,
    pub commit: String,
    pub checks_url: String,
    pub output: PathBuf,
}
fn text<'a>(value: &'a Value, key: &str) -> io::Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| invalid(format!("Missing native release field: {key}")))
}
fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}
fn run(root: &Path, program: &str, args: &[&str]) -> io::Result<Vec<u8>> {
    run_bounded(
        Command::new(program).current_dir(root).args(args),
        Duration::from_secs(60),
    )
}
fn git(root: &Path, args: &[&str]) -> io::Result<Vec<u8>> {
    run(root, "git", args)
}
struct Blob {
    id: String,
    size: u64,
    mode: u32,
}
fn source_tree(root: &Path, commit: &str) -> io::Result<BTreeMap<String, Blob>> {
    let records = git(root, &["ls-tree", "-rlz", commit])?;
    let mut total = 0_u64;
    let mut result = BTreeMap::new();
    for record in records
        .split(|byte| *byte == 0)
        .filter(|row| !row.is_empty())
    {
        let line =
            std::str::from_utf8(record).map_err(|_| invalid("Source filenames must be UTF-8."))?;
        let (fields, path) = line
            .split_once('\t')
            .ok_or_else(|| invalid("Invalid source tree record."))?;
        let fields: Vec<_> = fields.split_whitespace().collect();
        if fields.len() != 4
            || !matches!(fields[0], "100644" | "100755")
            || fields[1] != "blob"
            || !safe_path(path)
            || fields[2].len() != 40
            || !fields[2].bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(invalid(
                "Native source requires safe regular files without links or submodules.",
            ));
        }
        let size = fields[3]
            .parse::<u64>()
            .map_err(|_| invalid("Invalid source file size."))?;
        total = total
            .checked_add(size)
            .ok_or_else(|| invalid("Source size overflow."))?;
        if result.len() >= MAX_FILES || size > MAX_FILE || total > MAX_SOURCE {
            return Err(invalid("Native source exceeds bounded archive limits."));
        }
        result.insert(
            path.to_owned(),
            Blob {
                id: fields[2].into(),
                size,
                mode: if fields[0] == "100755" { 0o755 } else { 0o644 },
            },
        );
    }
    Ok(result)
}
struct Process(std::process::Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn committed_files(root: &Path, commit: &str, stage: &Path) -> io::Result<Files> {
    let tree = source_tree(root, commit)?;
    let input = stage.join("blob-requests");
    let output = stage.join("blob-output");
    let mut requests = File::create(&input)?;
    for blob in tree.values() {
        writeln!(requests, "{}", blob.id)?;
    }
    drop(requests);
    // cat-file reads raw committed blobs. export-ignore/subst attributes and
    // local checkout filters cannot omit or rewrite corresponding source.
    let mut process = Process(
        Command::new("git")
            .current_dir(root)
            .args(["cat-file", "--batch"])
            .stdin(File::open(input)?)
            .stdout(File::create(&output)?)
            .stderr(std::process::Stdio::null())
            .spawn()?,
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = process.0.try_wait()? {
            if !status.success() {
                return Err(invalid("Git source export failed."));
            }
            break;
        }
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Git source export timed out.",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if fs::metadata(&output)?.len() > MAX_SOURCE + 2 * 1024 * 1024 {
        return Err(invalid("Git source export exceeds its byte limit."));
    }
    let mut stream = io::BufReader::new(File::open(output)?);
    let mut result = Files::new();
    for (path, blob) in tree {
        let mut header = String::new();
        stream.by_ref().take(256).read_line(&mut header)?;
        if header != format!("{} blob {}\n", blob.id, blob.size) {
            return Err(invalid(
                "Git source object does not match the committed tree.",
            ));
        }
        let mut bytes = vec![
            0;
            usize::try_from(blob.size)
                .map_err(|_| invalid("Source object size is unsupported."))?
        ];
        stream.read_exact(&mut bytes)?;
        let mut end = [0];
        stream.read_exact(&mut end)?;
        if end != *b"\n" {
            return Err(invalid("Invalid source object framing."));
        }
        result.insert(path, (bytes, blob.mode));
    }
    let mut trailing = [0];
    if stream.read(&mut trailing)? != 0 {
        return Err(invalid("Unexpected source export data."));
    }
    Ok(result)
}
fn python(path: &str, bytes: &[u8]) -> bool {
    let name = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let extension = Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "py" | "pyc" | "pyo" | "pyw" | "pyz" | "whl"
    ) || matches!(
        name.as_str(),
        "pyproject.toml" | "manifest.in" | "setup.cfg" | "pipfile" | "requirements.txt"
    ) || path.split('/').any(|part| {
        matches!(part, "__pycache__" | "site-packages" | ".venv" | "venv")
            || part.ends_with(".egg-info")
    }) || (bytes.starts_with(b"#!")
        && String::from_utf8_lossy(
            bytes
                .split(|byte| *byte == b'\n')
                .next()
                .unwrap_or_default(),
        )
        .to_ascii_lowercase()
        .contains("python"))
}
fn source_audit(files: &Files, version: &str) -> io::Result<()> {
    for (path, (bytes, _)) in files {
        if python(path, bytes) {
            return Err(invalid(format!(
                "Python source/runtime/build artifact prevents native release: {path}"
            )));
        }
    }
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "LICENSE",
        "install.sh",
        "uninstall.sh",
        "lumi.service",
        "99-lumi.rules",
        "rust/app/Cargo.toml",
        "rust/app/src/main.rs",
        "docs/RELEASING.md",
        "packaging/arch/NATIVE-INSTALL.md",
        "src/lumi/font_data/catalog.json",
        "src/lumi/face_data/default-performance.json",
        "src/lumi/face_data/minimal-clock.json",
        "community/catalog.json",
    ] {
        if !files.contains_key(path) {
            return Err(invalid(format!(
                "Native source lacks required file: {path}"
            )));
        }
    }
    if !files.contains_key(&format!("docs/releases/{version}.md")) {
        return Err(invalid("Add release notes for the exact preview version."));
    }
    Ok(())
}
fn resource_path(path: &str) -> bool {
    path.starts_with("src/lumi/face_data/")
        || path.starts_with("src/lumi/font_data/")
        || path == "community/catalog.json"
        || (path.starts_with("community/faces/") && path.ends_with(".lumiface"))
}
fn validate_info(info: &Value, files: &Files, version: &str, commit: &str) -> io::Result<()> {
    if info["schema_version"] != 1
        || info["version"] != version
        || info["source_commit"] != commit
        || info["os"] != "linux"
        || info["desktop"] != true
        || info["community_network"] != true
        || info["debug_assertions"] != false
        || !matches!(info["arch"].as_str(), Some("x86_64" | "aarch64"))
    {
        return Err(invalid(
            "Native executable must match the preview version/source stamp and include the optimized Linux desktop/community build.",
        ));
    }
    let resources = info["resources"]
        .as_object()
        .ok_or_else(|| invalid("Native executable has no embedded resource inventory."))?;
    let expected: BTreeSet<_> = files.keys().filter(|path| resource_path(path)).collect();
    if expected.is_empty() || resources.keys().collect::<BTreeSet<_>>() != expected {
        return Err(invalid(
            "Embedded resource inventory does not cover the exact shipped source resources.",
        ));
    }
    for (path, record) in resources {
        let bytes = &files[path].0;
        if record["bytes"].as_u64() != Some(bytes.len() as u64)
            || record["sha256"] != format!("{:x}", Sha256::digest(bytes))
        {
            return Err(invalid(format!(
                "Embedded resource differs from exact source: {path}"
            )));
        }
    }
    Ok(())
}
fn write_archive(path: &Path, prefix: &str, files: &Files) -> io::Result<()> {
    let encoder = GzBuilder::new()
        .mtime(0)
        .write(File::create(path)?, Compression::default());
    let mut archive = tar::Builder::new(encoder);
    for (name, (bytes, mode)) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(*mode);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        archive.append_data(&mut header, format!("{prefix}/{name}"), bytes.as_slice())?;
    }
    archive.into_inner()?.finish()?.sync_all()
}
fn validate_elf(bytes: &[u8], arch: &str) -> io::Result<()> {
    let machine = match arch {
        "x86_64" => 62,
        "aarch64" => 183,
        _ => return Err(invalid("Unsupported native executable architecture.")),
    };
    if bytes.len() < 64
        || !bytes.starts_with(b"\x7fELF\x02\x01\x01")
        || !matches!(u16::from_le_bytes([bytes[16], bytes[17]]), 2 | 3)
        || u16::from_le_bytes([bytes[18], bytes[19]]) != machine
    {
        return Err(invalid(
            "ELF executable architecture does not match its build inventory.",
        ));
    }
    Ok(())
}
fn binary_info(binary: &Path) -> io::Result<Value> {
    let home = tempfile::tempdir()?;
    let bytes = run_bounded(
        Command::new(binary)
            .arg("artifact-info")
            .env_clear()
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path().join("config"))
            .env("XDG_DATA_HOME", home.path().join("data"))
            .env("PATH", "/nonexistent"),
        Duration::from_secs(30),
    )?;
    let value = serde_json::from_slice(&bytes)?;
    if fs::read_dir(home.path())?.next().is_some() {
        return Err(invalid(
            "Artifact inspection modified its empty user profile.",
        ));
    }
    Ok(value)
}
fn audit_graph(
    request: &Request,
    root: &Path,
    version: &str,
) -> io::Result<BTreeMap<String, Vec<u8>>> {
    let metadata: Value = serde_json::from_slice(&read(&request.metadata, 32 * 1024 * 1024)?)?;
    if Path::new(text(&metadata, "workspace_root")?).canonicalize()? != root {
        return Err(invalid("Cargo metadata belongs to another checkout."));
    }
    let actual: Value = serde_json::from_slice(&run(
        root,
        "cargo",
        &[
            "metadata",
            "--locked",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        ],
    )?)?;
    if Path::new(text(&actual, "workspace_root")?).canonicalize()? != root {
        return Err(invalid(
            "Release root must be the actual Cargo workspace root.",
        ));
    }
    let app = actual["packages"]
        .as_array()
        .and_then(|packages| {
            packages
                .iter()
                .find(|package| package["name"] == "lumi-app")
        })
        .ok_or_else(|| invalid("Source workspace has no lumi-app."))?;
    if app["version"] != version {
        return Err(invalid(
            "Tag and native Cargo application versions must match.",
        ));
    }
    let tree = String::from_utf8(read(&request.tree, 1024 * 1024)?)
        .map_err(|_| invalid("Invalid Cargo dependency tree."))?;
    if run(
        root,
        "cargo",
        &[
            "tree",
            "--locked",
            "--offline",
            "-p",
            "lumi-app",
            "--edges",
            "normal,build",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ],
    )? != tree.as_bytes()
    {
        return Err(invalid(
            "Dependency notices must match the actual native build graph.",
        ));
    }
    crate::notices(&metadata, "lumi-app", &tree)
}
fn assemble_bundle(
    files: &Files,
    binary_bytes: Vec<u8>,
    info: &Value,
    notices: BTreeMap<String, Vec<u8>>,
    version: &str,
) -> io::Result<Files> {
    let mut bundle = Files::new();
    bundle.insert("bin/lumi".into(), (binary_bytes, 0o755));
    for path in [
        "LICENSE",
        "install.sh",
        "uninstall.sh",
        "lumi.service",
        "99-lumi.rules",
    ] {
        bundle.insert(path.into(), files[path].clone());
    }
    bundle.insert(
        "NATIVE-INSTALL.md".into(),
        files["packaging/arch/NATIVE-INSTALL.md"].clone(),
    );
    bundle.insert(
        "RELEASE-NOTES.md".into(),
        files[&format!("docs/releases/{version}.md")].clone(),
    );
    bundle.insert(
        "BUILD-INFO.json".into(),
        (serde_json::to_vec_pretty(&info)?, 0o644),
    );
    for (name, bytes) in notices {
        bundle.insert(format!("licenses/dependencies/{name}"), (bytes, 0o644));
    }
    let catalog: Value = serde_json::from_slice(&files["src/lumi/font_data/catalog.json"].0)?;
    for font in catalog["fonts"]
        .as_array()
        .filter(|fonts| !fonts.is_empty())
        .ok_or_else(|| invalid("Source font catalog has no families."))?
    {
        let name = text(font, "license_file")?;
        if !safe_path(name) || name.contains('/') {
            return Err(invalid("Font notices must have safe basenames."));
        }
        let notice = files
            .get(&format!("src/lumi/font_data/{name}"))
            .ok_or_else(|| invalid("Source font notice is missing."))?;
        bundle.insert(format!("licenses/fonts/{name}"), notice.clone());
    }
    Ok(bundle)
}
pub fn prepare(request: &Request) -> io::Result<()> {
    let version = request
        .tag
        .strip_prefix('v')
        .filter(|value| release::preview(value))
        .ok_or_else(|| {
            invalid("Native publication accepts numbered SemVer alpha/beta/rc tags only.")
        })?;
    if request.commit.len() != 40
        || !request
            .commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(invalid("Release requires an exact lowercase commit SHA."));
    }
    let root = request.root.canonicalize()?;
    if git(&root, &["rev-parse", "HEAD"])? != format!("{}\n", request.commit).as_bytes()
        || !git(
            &root,
            &["status", "--porcelain", "--untracked-files=normal"],
        )?
        .is_empty()
    {
        return Err(invalid(
            "Build native releases from the exact clean committed checkout.",
        ));
    }
    let source = tempfile::tempdir()?;
    let files = committed_files(&root, &request.commit, source.path())?;
    source_audit(&files, version)?;
    let notices = audit_graph(request, &root, version)?;
    let binary_bytes = read(&request.binary, MAX_FILE)?;
    if binary_bytes.len() < 64 || !binary_bytes.starts_with(b"\x7fELF\x02\x01") {
        return Err(invalid(
            "Select a native 64-bit little-endian ELF release executable.",
        ));
    }
    let binary = source.path().join("lumi");
    fs::write(&binary, &binary_bytes)?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    let info = binary_info(&binary)?;
    validate_info(&info, &files, version, &request.commit)?;
    validate_elf(&binary_bytes, text(&info, "arch")?)?;
    if request.output.exists() {
        return Err(invalid("Choose a new release output directory."));
    }
    let parent = request
        .output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = tempfile::Builder::new()
        .prefix(".lumi-release-")
        .tempdir_in(parent)?;
    let bundle = assemble_bundle(&files, binary_bytes, &info, notices, version)?;
    let platform = format!("{}-linux", text(&info, "arch")?);
    let binary_name = format!("lumi-{version}-{platform}");
    let source_name = format!("lumi-{version}-source");
    let binary_tar = stage.path().join(format!("{binary_name}.tar.gz"));
    let source_tar = stage.path().join(format!("{source_name}.tar.gz"));
    write_archive(&binary_tar, &binary_name, &bundle)?;
    write_archive(&source_tar, &source_name, &files)?;
    let evidence = stage.path().join("evidence");
    release::write_manifest(
        version,
        &request.commit,
        &request.checks_url,
        &evidence,
        &[binary_tar, source_tar],
    )?;
    for name in ["PROVENANCE.json", "SHA256SUMS"] {
        fs::rename(evidence.join(name), stage.path().join(name))?;
    }
    fs::remove_dir(evidence)?;
    // Refuse concurrent/repeated publication without replacing existing files.
    fs::create_dir(&request.output)?;
    let result = (|| {
        for entry in fs::read_dir(stage.path())? {
            let entry = entry?;
            fs::rename(entry.path(), request.output.join(entry.file_name()))?;
        }
        File::open(&request.output)?.sync_all()
    })();
    if result.is_err() {
        return Err(invalid(format!(
            "Release output was not fully committed; inspect {} before retrying.",
            request.output.display()
        )));
    }
    println!(
        "Prepared native binary/source previews, checksums and provenance at {}.",
        request.output.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::symlink;

    fn commit(root: &Path) -> String {
        git(root, &["add", "."]).unwrap();
        git(
            root,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ],
        )
        .unwrap();
        String::from_utf8(git(root, &["rev-parse", "HEAD"]).unwrap())
            .unwrap()
            .trim()
            .into()
    }

    #[test]
    fn source_export_retains_raw_ignored_and_substituted_blobs() {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "-q"]).unwrap();
        fs::write(
            root.path().join(".gitattributes"),
            "hidden export-ignore\nmarker export-subst\n",
        )
        .unwrap();
        fs::write(root.path().join("hidden"), b"required corresponding source").unwrap();
        fs::write(root.path().join("marker"), b"$Format:%H$").unwrap();
        let sha = commit(root.path());
        fs::write(root.path().join("untracked"), b"must not ship").unwrap();
        let stage = tempfile::tempdir().unwrap();
        let files = committed_files(root.path(), &sha, stage.path()).unwrap();
        assert_eq!(files["hidden"].0, b"required corresponding source");
        assert_eq!(files["marker"].0, b"$Format:%H$");
        assert!(!files.contains_key("untracked"));
        symlink("hidden", root.path().join("link")).unwrap();
        let sha = commit(root.path());
        assert!(source_tree(root.path(), &sha).is_err());
    }

    #[test]
    fn rejects_python_even_in_generated_style_paths() {
        for (path, bytes) in [
            ("build/legacy.py", &b"pass"[..]),
            ("dist/PYPROJECT.TOML", &b""[..]),
            ("bin/utility", &b"#!/usr/bin/env python3\n"[..]),
            ("vendor/site-packages/data", &b""[..]),
        ] {
            let files = BTreeMap::from([(path.into(), (bytes.to_vec(), 0o644))]);
            assert!(
                source_audit(&files, "0.3.0-alpha.1")
                    .unwrap_err()
                    .to_string()
                    .contains("Python")
            );
        }
        for path in ["../escape", "/absolute", "a/../b", "a\\b", "a\nb", ""] {
            assert!(!safe_path(path));
        }
        assert!(safe_path("source with spaces/file.rs"));
    }

    #[test]
    fn inventory_requires_exact_resources_and_optimized_features() {
        let path = "src/lumi/face_data/example.json";
        let bytes = b"fixture";
        let files = BTreeMap::from([(path.into(), (bytes.to_vec(), 0o644))]);
        let commit = "1".repeat(40);
        let info = json!({"schema_version":1,"version":"0.3.0-alpha.1", "source_commit":commit,
            "os":"linux","arch":"x86_64","desktop":true,"community_network":true,
            "debug_assertions":false,"resources":{path:{"bytes":bytes.len(),"sha256":format!("{:x}",Sha256::digest(bytes))}}});
        validate_info(&info, &files, "0.3.0-alpha.1", &commit).unwrap();
        for (key, value) in [
            ("desktop", json!(false)),
            ("community_network", json!(false)),
            ("debug_assertions", json!(true)),
            ("version", json!("wrong")),
            ("source_commit", json!("wrong")),
            ("resources", json!({})),
        ] {
            let mut changed = info.clone();
            changed[key] = value;
            assert!(
                validate_info(&changed, &files, "0.3.0-alpha.1", &commit).is_err(),
                "{key}"
            );
        }
        let mut changed = info;
        changed["resources"][path]["sha256"] = json!("wrong");
        assert!(validate_info(&changed, &files, "0.3.0-alpha.1", &commit).is_err());
    }

    #[test]
    fn elf_machine_must_match_inventory() {
        let mut bytes = vec![0; 64];
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        bytes[16] = 3;
        bytes[18] = 62;
        validate_elf(&bytes, "x86_64").unwrap();
        assert!(validate_elf(&bytes, "aarch64").is_err());
        bytes[16] = 1;
        assert!(validate_elf(&bytes, "x86_64").is_err());
        assert!(validate_elf(&[], "x86_64").is_err());
    }

    #[test]
    fn archives_preserve_bytes_modes_and_deterministic_headers() {
        let root = tempfile::tempdir().unwrap();
        let files = BTreeMap::from([
            ("bin/lumi".into(), (b"native executable".to_vec(), 0o755)),
            (
                "source with spaces/data".into(),
                (b"exact resource".to_vec(), 0o644),
            ),
        ]);
        let first = root.path().join("first.gz");
        let second = root.path().join("second.gz");
        write_archive(&first, "lumi-preview", &files).unwrap();
        write_archive(&second, "lumi-preview", &files).unwrap();
        assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());
        let mut archive =
            tar::Archive::new(flate2::read::GzDecoder::new(File::open(first).unwrap()));
        let mut count = 0;
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let name = entry
                .path()
                .unwrap()
                .strip_prefix("lumi-preview")
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            let (bytes, mode) = &files[&name];
            assert_eq!(entry.header().mode().unwrap(), *mode);
            assert_eq!(entry.header().mtime().unwrap(), 0);
            assert_eq!(entry.header().uid().unwrap(), 0);
            assert_eq!(entry.header().gid().unwrap(), 0);
            let mut actual = Vec::new();
            entry.read_to_end(&mut actual).unwrap();
            assert_eq!(&actual, bytes);
            count += 1;
        }
        assert_eq!(count, files.len());
    }
    fn fixture_files() -> Files {
        let mut files = Files::new();
        for path in [
            "LICENSE",
            "install.sh",
            "uninstall.sh",
            "lumi.service",
            "99-lumi.rules",
            "docs/RELEASING.md",
            "packaging/arch/NATIVE-INSTALL.md",
            "docs/releases/0.3.0-alpha.1.md",
        ] {
            files.insert(path.into(), (b"packaging fixture only".to_vec(), 0o644));
        }
        files.insert(
            "Cargo.toml".into(),
            (
                b"[workspace]\nmembers=[\"rust/app\"]\nresolver=\"2\"\n".to_vec(),
                0o644,
            ),
        );
        files.insert("rust/app/Cargo.toml".into(), (b"[package]\nname=\"lumi-app\"\nversion=\"0.3.0-alpha.1\"\nedition=\"2021\"\nlicense=\"MIT\"\n".to_vec(), 0o644));
        for path in [
            "src/lumi/face_data/default-performance.json",
            "src/lumi/face_data/minimal-clock.json",
            "community/catalog.json",
        ] {
            files.insert(path.into(), (b"{}".to_vec(), 0o644));
        }
        files.insert(
            "src/lumi/font_data/catalog.json".into(),
            (
                br#"{"fonts":[{"license_file":"Fixture-OFL.txt"}]}"#.to_vec(),
                0o644,
            ),
        );
        files.insert(
            "src/lumi/font_data/Fixture-OFL.txt".into(),
            (b"fixture font notice".to_vec(), 0o644),
        );
        let resources: serde_json::Map<String, Value> = files
            .iter()
            .filter(|(path, _)| resource_path(path))
            .map(|(path, (bytes, _))| {
                (
                    path.clone(),
                    json!({"bytes":bytes.len(),"sha256":format!("{:x}",Sha256::digest(bytes))}),
                )
            })
            .collect();
        let info = json!({"source_commit":"COMMIT","schema_version":1,"version":"0.3.0-alpha.1","os":"linux",
            "arch":std::env::consts::ARCH,"desktop":true,"community_network":true,"debug_assertions":false,"resources":resources});
        // The stub qualifies packaging behavior only, not Lumi product parity.
        let main = format!("fn main() {{ println!(\"{{}}\", r#\"{info}\"#); }}");
        files.insert("rust/app/src/main.rs".into(), (main.into_bytes(), 0o644));
        files
    }

    #[test]
    fn complete_assembler_checks_source_and_refuses_overwrite() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("source");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q"]).unwrap();
        let files = fixture_files();
        for (path, (bytes, _)) in &files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        run(&root, "cargo", &["generate-lockfile", "--offline"]).unwrap();
        let sha = commit(&root);
        let metadata = sandbox.path().join("metadata.json");
        fs::write(
            &metadata,
            run(
                &root,
                "cargo",
                &["metadata", "--locked", "--offline", "--format-version", "1"],
            )
            .unwrap(),
        )
        .unwrap();
        let tree = sandbox.path().join("tree.txt");
        fs::write(
            &tree,
            run(
                &root,
                "cargo",
                &[
                    "tree",
                    "--locked",
                    "--offline",
                    "-p",
                    "lumi-app",
                    "--edges",
                    "normal,build",
                    "--prefix",
                    "none",
                    "--format",
                    "{p}",
                ],
            )
            .unwrap(),
        )
        .unwrap();
        let compiled = sandbox.path().join("main.rs");
        fs::write(
            &compiled,
            String::from_utf8(files["rust/app/src/main.rs"].0.clone())
                .unwrap()
                .replace("COMMIT", &sha),
        )
        .unwrap();
        let binary = sandbox.path().join("lumi");
        run(
            sandbox.path(),
            "rustc",
            &[
                compiled.to_str().unwrap(),
                "-O",
                "-o",
                binary.to_str().unwrap(),
            ],
        )
        .unwrap();
        let request = Request {
            root,
            binary,
            metadata,
            tree,
            tag: "v0.3.0-alpha.1".into(),
            commit: sha,
            checks_url: "https://example.invalid/fixture-only".into(),
            output: sandbox.path().join("release"),
        };
        prepare(&request).unwrap();
        let checksums = fs::read(request.output.join("SHA256SUMS")).unwrap();
        assert!(prepare(&request).is_err());
        assert_eq!(
            fs::read(request.output.join("SHA256SUMS")).unwrap(),
            checksums
        );
        let source = request.output.join("lumi-0.3.0-alpha.1-source.tar.gz");
        let mut archive =
            tar::Archive::new(flate2::read::GzDecoder::new(File::open(source).unwrap()));
        assert_eq!(archive.entries().unwrap().count(), files.len() + 1); // generated lockfile
        let binary = request.output.join(format!(
            "lumi-0.3.0-alpha.1-{}-linux.tar.gz",
            std::env::consts::ARCH
        ));
        let mut archive =
            tar::Archive::new(flate2::read::GzDecoder::new(File::open(binary).unwrap()));
        assert!(archive.entries().unwrap().any(|entry| {
            entry
                .unwrap()
                .path()
                .unwrap()
                .ends_with("licenses/fonts/Fixture-OFL.txt")
        }));
    }
}
