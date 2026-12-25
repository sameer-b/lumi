//! Release tools run without an interpreter or external license generator.
#[cfg(all(test, unix))]
mod bootstrap_tests;
mod native_release;
mod release;
mod source_audit;
mod static_checks;
mod upstream;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
#[derive(Parser)]
struct Args {
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Assemble and audit native preview/source archives from an exact clean commit.
    PrepareRelease {
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[arg(long)]
        binary: PathBuf,
        #[arg(long)]
        metadata: PathBuf,
        #[arg(long)]
        tree: PathBuf,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        commit: String,
        #[arg(long)]
        checks_url: String,
        #[arg(long, default_value = "dist")]
        output: PathBuf,
    },
    /// Run native formatting and static correctness checks without Python.
    Check {
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[arg(long, default_value = "cargo")]
        cargo: PathBuf,
    },
    /// Regenerate or check the curated community Face index offline.
    Catalog {
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[arg(long)]
        check: bool,
    },
    /// Hash native preview artifacts and record exact source provenance.
    PreviewManifest {
        #[arg(long)]
        version: String,
        #[arg(long)]
        commit: String,
        #[arg(long)]
        checks_url: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(required = true)]
        artifacts: Vec<PathBuf>,
    },
    /// Reject Python source, bytecode, wheels and interpreter entry points.
    SourceAudit {
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Collect notices from the active Cargo graph and installed crate sources.
    Licenses {
        #[arg(long)]
        metadata: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        tree: PathBuf,
        #[arg(long, default_value = "lumi-app")]
        package: String,
    },
}
fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(invalid("License input must be a bounded regular file."));
    }
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(invalid("License input exceeds size limit."));
    }
    Ok(data)
}
fn selected(metadata: &Value, package: &str, tree: &str) -> io::Result<Vec<Value>> {
    let packages = metadata["packages"]
        .as_array()
        .ok_or_else(|| invalid("Missing Cargo packages."))?;
    let members: BTreeSet<_> = metadata["workspace_members"]
        .as_array()
        .ok_or_else(|| invalid("Missing workspace members."))?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut requested = BTreeSet::new();
    for line in tree.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let name = fields
            .next()
            .ok_or_else(|| invalid("Invalid Cargo tree record."))?;
        let version = fields
            .next()
            .and_then(|version| version.strip_prefix('v'))
            .ok_or_else(|| invalid("Expected cargo tree --prefix none --format '{p}'."))?;
        if !safe_component(name) || !safe_component(version) {
            return Err(invalid("Unsafe dependency name/version."));
        }
        requested.insert((name, version));
        if requested.len() > 5000 {
            return Err(invalid("Too many native dependency records."));
        }
    }
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    let mut roots = 0;
    for candidate in packages {
        let name = candidate["name"].as_str().unwrap_or("");
        let version = candidate["version"].as_str().unwrap_or("");
        if !requested.contains(&(name, version)) {
            continue;
        }
        if !seen.insert((name, version)) {
            return Err(invalid(
                "Ambiguous dependency source for one package version.",
            ));
        }
        if name == package
            && candidate["id"]
                .as_str()
                .is_some_and(|id| members.contains(id))
        {
            roots += 1;
        }
        result.push(candidate.clone());
    }
    if roots != 1 || seen != requested {
        return Err(invalid("Cargo tree and package metadata disagree."));
    }
    result.sort_by_key(|package| {
        format!(
            "{}-{}",
            package["name"].as_str().unwrap_or(""),
            package["version"].as_str().unwrap_or("")
        )
    });
    Ok(result)
}

fn license_name(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    [
        "license",
        "licence",
        "copying",
        "copyright",
        "notice",
        "authors",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
        || name.contains("license")
        || matches!(name.as_str(), "ofl.txt" | "ufl.txt")
}
fn collect(directory: &Path, depth: u8, files: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    if depth > 2 {
        return Err(invalid("License directory nesting exceeds limit."));
    }
    for (index, entry) in fs::read_dir(directory)?.enumerate() {
        if index > 4096 {
            return Err(invalid("Too many crate source entries."));
        }
        let path = entry?.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_file()
            && (license_name(&path)
                || directory.file_name().is_some_and(|name| name == "fonts")
                    && path.extension().is_some_and(|ext| ext == "txt"))
        {
            files.insert(path);
        } else if metadata.is_dir()
            && path.file_name().is_some_and(|name| {
                matches!(
                    name.to_string_lossy().to_ascii_lowercase().as_str(),
                    "licenses" | "fonts"
                )
            })
        {
            collect(&path, depth + 1, files)?;
        }
    }
    Ok(())
}
fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
        && !matches!(value, "." | "..")
}
fn supplemental(package: &Value, directory: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let manifest: Value = serde_json::from_str(include_str!("../notices/manifest.json"))?;
    let key = format!(
        "{}@{}",
        package["name"].as_str().unwrap_or(""),
        package["version"].as_str().unwrap_or("")
    );
    let record = &manifest["packages"][&key];
    if record.is_null() {
        return Ok(Vec::new());
    }
    let vcs: Value =
        serde_json::from_slice(&read(&directory.join(".cargo_vcs_info.json"), 65536)?)?;
    let repository = package["repository"]
        .as_str()
        .and_then(|repository| repository.strip_prefix("https://github.com/"))
        .map(|repository| repository.split('/').take(2).collect::<Vec<_>>().join("/"));
    if vcs["git"]["sha1"] != record["vcs_sha1"]
        || package["license"] != record["license"]
        || repository.as_deref() != record["repository"].as_str()
    {
        return Err(invalid(
            "Pinned upstream notices do not match the dependency identity.",
        ));
    }
    let mut result = Vec::new();
    for key in record["files"]
        .as_array()
        .ok_or_else(|| invalid("Invalid pinned notice manifest."))?
    {
        let key = key
            .as_str()
            .ok_or_else(|| invalid("Invalid pinned notice filename."))?;
        let bytes = upstream::FILES
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, bytes)| *bytes)
            .ok_or_else(|| invalid("Pinned upstream notice is missing."))?;
        if manifest["sources"][key]["sha256"] != format!("{:x}", Sha256::digest(bytes)) {
            return Err(invalid("Pinned upstream notice checksum failed."));
        }
        result.push((format!("upstream/{key}"), bytes.to_vec()));
    }
    Ok(result)
}

fn notices(metadata: &Value, package: &str, tree: &str) -> io::Result<BTreeMap<String, Vec<u8>>> {
    let packages = selected(metadata, package, tree)?;
    let workspace = Path::new(
        metadata["workspace_root"]
            .as_str()
            .ok_or_else(|| invalid("Missing workspace root."))?,
    );
    let mut output = BTreeMap::new();
    let mut records = Vec::new();
    let mut missing = Vec::new();
    for package in packages {
        let name = package["name"]
            .as_str()
            .ok_or_else(|| invalid("Missing dependency name."))?;
        let version = package["version"]
            .as_str()
            .ok_or_else(|| invalid("Missing dependency version."))?;
        if !safe_component(name) || !safe_component(version) {
            return Err(invalid("Unsafe dependency name/version."));
        }
        let manifest = Path::new(
            package["manifest_path"]
                .as_str()
                .ok_or_else(|| invalid("Missing dependency source path."))?,
        );
        let directory = manifest
            .parent()
            .ok_or_else(|| invalid("Dependency manifest has no directory."))?;
        let mut files = BTreeSet::new();
        collect(directory, 0, &mut files)?;
        if let Some(explicit) = package["license_file"].as_str() {
            let path = directory.join(explicit).canonicalize()?;
            if !path.starts_with(directory.canonicalize()?) {
                return Err(invalid("License file leaves the crate source directory."));
            }
            files.insert(path);
        }
        let supplementary = supplemental(&package, directory)?;
        // Workspace crates can contain additional compatibility notices. Those
        // supplement, rather than replace, Lumi's own workspace license.
        if package["source"].is_null() {
            files.insert(workspace.join("LICENSE"));
        }
        if files.is_empty() && supplementary.is_empty() {
            missing.push(format!("{name} {version}"));
            continue;
        }
        let mut text = format!(
            "{name} {version}\nSPDX license expression: {}\nRepository: {}\n\n",
            package["license"].as_str().unwrap_or("see notice text"),
            package["repository"].as_str().unwrap_or("not specified")
        );
        let mut labels = Vec::new();
        let mut texts = supplementary;
        for path in files {
            let label = path
                .strip_prefix(directory)
                .unwrap_or_else(|_| Path::new("LICENSE"))
                .to_string_lossy()
                .into_owned();
            texts.push((label, read(&path, 1024 * 1024)?));
        }
        for (label, bytes) in texts {
            labels.push(label.clone());
            let content =
                std::str::from_utf8(&bytes).map_err(|_| invalid("License notice is not UTF-8."))?;
            let _ = write!(text, "----- {label} -----\n{content}\n\n");
            if text.len() > 8 * 1024 * 1024 {
                return Err(invalid("Combined crate notices exceed size limit."));
            }
        }
        let filename = format!("{name}-{version}.txt");
        output.insert(filename.clone(), text.into_bytes());
        records.push(json!({"name":name,"version":version,"license":package["license"],"repository":package["repository"],"notice":filename,"source_notices":labels}));
    }
    if !missing.is_empty() {
        return Err(invalid(format!(
            "Dependency source archives lack license notices: {}",
            missing.join(", ")
        )));
    }
    output.insert(
        "manifest.json".into(),
        serde_json::to_vec_pretty(
            &json!({"schema_version":1,"package":package,"packages":records}),
        )?,
    );
    Ok(output)
}
fn main() -> std::process::ExitCode {
    let result = (|| -> io::Result<()> {
        match Args::parse().command {
            Command::PrepareRelease {
                root,
                binary,
                metadata,
                tree,
                tag,
                commit,
                checks_url,
                output,
            } => {
                native_release::prepare(&native_release::Request {
                    root,
                    binary,
                    metadata,
                    tree,
                    tag,
                    commit,
                    checks_url,
                    output,
                })?;
            }
            Command::Check { root, cargo } => static_checks::run(&root, &cargo)?,
            Command::Catalog { root, check } => {
                let target = root.join("community/catalog.json");
                if check {
                    let encoded = lumi_community::maintenance::build_index(&root)?;
                    if read(&target, lumi_community::MAX_INDEX as u64)? != encoded {
                        return Err(invalid("Catalog index is stale; run lumi-build catalog."));
                    }
                    println!("Curated catalog matches native bundle and rendering checks.");
                } else {
                    lumi_community::maintenance::update_index(&root)?;
                    println!("Regenerated the curated community catalog.");
                }
            }
            Command::PreviewManifest {
                version,
                commit,
                checks_url,
                output,
                artifacts,
            } => {
                release::write_manifest(&version, &commit, &checks_url, &output, &artifacts)?;
                println!(
                    "Wrote preview checksums and provenance to {}.",
                    output.display()
                );
            }
            Command::SourceAudit { root } => {
                let findings = source_audit::audit(&root)?;
                if !findings.is_empty() {
                    for finding in &findings {
                        eprintln!("{}", finding.display());
                    }
                    return Err(invalid(format!(
                        "{} Python artifacts remain in the source tree.",
                        findings.len()
                    )));
                }
                println!("Source tree contains no Python artifacts or interpreter entry points.");
            }
            Command::Licenses {
                metadata,
                output,
                package,
                tree,
            } => {
                let metadata: Value = serde_json::from_slice(&read(&metadata, 32 * 1024 * 1024)?)?;
                let tree = String::from_utf8(read(&tree, 8 * 1024 * 1024)?)
                    .map_err(|_| invalid("Cargo tree is not UTF-8."))?;
                let notices = notices(&metadata, &package, &tree)?;
                if output.exists() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "Choose a new license output directory.",
                    ));
                }
                fs::create_dir_all(&output)?;
                for (name, data) in &notices {
                    fs::write(output.join(name), data)?;
                }
                println!("Collected {} dependency notice files.", notices.len() - 1);
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lumi-build: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    fn fixture(root: &Path) -> Value {
        fs::write(root.join("LICENSE"), b"workspace license").unwrap();
        for directory in ["app", "dependency", "optional"] {
            fs::create_dir(root.join(directory)).unwrap();
        }
        fs::write(
            root.join("dependency/LICENSE-MIT"),
            b"dependency copyright and license",
        )
        .unwrap();
        fs::create_dir(root.join("dependency/fonts")).unwrap();
        fs::write(root.join("dependency/fonts/OFL.txt"), b"font license").unwrap();
        json!({"workspace_root":root,"workspace_members":["app-id"],"packages":[
            {"id":"app-id","name":"lumi-app","version":"0.1.0","license":"GPL-3.0-or-later","manifest_path":root.join("app/Cargo.toml"),"source":null},
            {"id":"dep-id","name":"dependency","version":"1.0.0","license":"MIT","manifest_path":root.join("dependency/Cargo.toml"),"source":"registry"},
            {"id":"optional-id","name":"optional","version":"1.0.0","license":"MIT","manifest_path":root.join("optional/Cargo.toml"),"source":"registry"}
        ]})
    }
    #[test]
    fn notices_follow_the_actual_feature_tree_and_retain_embedded_font_licenses() {
        let root = tempfile::tempdir().unwrap();
        let metadata = fixture(root.path());
        let output = notices(
            &metadata,
            "lumi-app",
            "lumi-app v0.1.0 (/workspace)\ndependency v1.0.0\ndependency v1.0.0 (*)\n",
        )
        .unwrap();
        assert_eq!(output.len(), 3);
        assert!(output.contains_key("lumi-app-0.1.0.txt"));
        assert!(!output.contains_key("optional-1.0.0.txt"));
        let text = String::from_utf8_lossy(&output["dependency-1.0.0.txt"]);
        assert!(text.contains("dependency copyright and license"));
        assert!(text.contains("font license"));
        assert!(!text.contains(&root.path().display().to_string()));
        let manifest: Value = serde_json::from_slice(&output["manifest.json"]).unwrap();
        assert_eq!(manifest["packages"].as_array().unwrap().len(), 2);
    }
    #[test]
    fn workspace_compatibility_notice_cannot_hide_the_application_license() {
        let root = tempfile::tempdir().unwrap();
        let metadata = fixture(root.path());
        fs::write(
            root.path().join("app/NOTICE-upstream"),
            b"upstream drawing permission",
        )
        .unwrap();
        let output = notices(&metadata, "lumi-app", "lumi-app v0.1.0 (/workspace)\n").unwrap();
        let text = String::from_utf8_lossy(&output["lumi-app-0.1.0.txt"]);
        assert!(text.contains("upstream drawing permission"));
        assert!(text.contains("workspace license"));
    }
    #[test]
    fn unknown_sources_missing_notices_and_unsafe_license_paths_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        let metadata = fixture(root.path());
        for tree in [
            "lumi-app v0.1.0\noptional v1.0.0\n",
            "lumi-app v0.1.0\nmissing v9\n",
            "../../bad v1\n",
        ] {
            assert!(notices(&metadata, "lumi-app", tree).is_err());
        }
        let mut unsafe_metadata = metadata.clone();
        unsafe_metadata["packages"][1]["license_file"] = json!("../LICENSE");
        assert!(
            notices(
                &unsafe_metadata,
                "lumi-app",
                "lumi-app v0.1.0\ndependency v1.0.0\n"
            )
            .is_err()
        );
        fs::remove_file(root.path().join("dependency/LICENSE-MIT")).unwrap();
        fs::remove_file(root.path().join("dependency/fonts/OFL.txt")).unwrap();
        symlink(
            root.path().join("LICENSE"),
            root.path().join("dependency/LICENSE-MIT"),
        )
        .unwrap();
        assert!(
            notices(
                &metadata,
                "lumi-app",
                "lumi-app v0.1.0\ndependency v1.0.0\n"
            )
            .is_err()
        );
    }
    #[test]
    fn pinned_upstream_files_match_their_recorded_checksums_and_crate_commits() {
        let manifest: Value =
            serde_json::from_str(include_str!("../notices/manifest.json")).unwrap();
        assert_eq!(
            manifest["sources"].as_object().unwrap().len(),
            upstream::FILES.len()
        );
        for (key, bytes) in upstream::FILES {
            assert_eq!(
                manifest["sources"][key]["sha256"],
                format!("{:x}", Sha256::digest(bytes))
            );
            assert!(
                manifest["sources"][key]["url"]
                    .as_str()
                    .unwrap()
                    .starts_with("https://raw.githubusercontent.com/")
            );
        }
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join(".cargo_vcs_info.json"),
            br#"{"git":{"sha1":"wrong commit"}}"#,
        )
        .unwrap();
        assert!(supplemental(&json!({"name":"accesskit","version":"0.21.1","license":"MIT OR Apache-2.0","repository":"https://github.com/AccessKit/accesskit"}),root.path()).is_err());
    }
}
