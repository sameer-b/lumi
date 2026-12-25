//! Native artifact provenance; this does not certify feature or physical parity.
use crate::invalid;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

fn numbered(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && (value == "0" || !value.starts_with('0'))
}
pub(super) fn preview(version: &str) -> bool {
    let Some((base, suffix)) = version.split_once('-') else {
        return false;
    };
    let components: Vec<_> = base.split('.').collect();
    let Some((kind, number)) = suffix.split_once('.') else {
        return false;
    };
    components.len() == 3
        && components.iter().all(|value| numbered(value))
        && matches!(kind, "alpha" | "beta" | "rc")
        && numbered(number)
}
pub fn write_manifest(
    version: &str,
    commit: &str,
    checks_url: &str,
    output: &Path,
    artifacts: &[PathBuf],
) -> io::Result<()> {
    if !preview(version)
        || commit.len() != 40
        || !commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(invalid(
            "Require a numbered SemVer preview and exact lowercase commit SHA.",
        ));
    }
    if !checks_url.starts_with("https://")
        || checks_url.len() > 4096
        || checks_url.chars().any(char::is_whitespace)
    {
        return Err(invalid("Require an HTTPS checks evidence URL."));
    }
    if artifacts.is_empty() || artifacts.len() > 32 || output.exists() {
        return Err(invalid(
            "Require 1–32 artifacts and a new output directory.",
        ));
    }
    let mut records = BTreeMap::new();
    let mut checksums = String::new();
    for path in artifacts {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 64 * 1024 * 1024 * 1024 {
            return Err(invalid(
                "Release artifacts must be nonempty bounded regular files.",
            ));
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Artifact name must be UTF-8."))?;
        if !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
            || matches!(name, "SHA256SUMS" | "PROVENANCE.json")
            || records.contains_key(name)
        {
            return Err(invalid("Artifact filenames must be unique safe basenames."));
        }
        let mut file = fs::File::open(path)?.take(metadata.len() + 1);
        let mut hash = Sha256::new();
        let mut bytes = 0_u64;
        let mut buffer = [0_u8; 8192];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            bytes += count as u64;
            hash.update(&buffer[..count]);
        }
        if bytes != metadata.len() {
            return Err(invalid("Artifact changed size during hashing."));
        }
        let digest = format!("{:x}", hash.finalize());
        let _ = writeln!(checksums, "{digest}  {name}");
        records.insert(name.to_owned(), json!({"sha256":digest,"bytes":bytes}));
    }
    let mut provenance = serde_json::to_vec_pretty(
        &json!({"schema_version":1,"version":version,"commit":commit,"checks_url":checks_url,"status":"preview","physical_validation":"Pending: https://github.com/sameer-b/lumi/issues/10","artifacts":records}),
    )?;
    provenance.push(b'\n');
    let _ = writeln!(
        checksums,
        "{:x}  PROVENANCE.json",
        Sha256::digest(&provenance)
    );
    fs::create_dir(output)?;
    let result = (|| {
        fs::write(output.join("PROVENANCE.json"), provenance)?;
        fs::write(output.join("SHA256SUMS"), checksums)
    })();
    if result.is_err() {
        // Only files created by this operation are eligible for cleanup.
        let _ = fs::remove_file(output.join("PROVENANCE.json"));
        let _ = fs::remove_file(output.join("SHA256SUMS"));
        let _ = fs::remove_dir(output);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_versions_cannot_publish_stable_or_malformed_versions() {
        for value in ["0.3.0-alpha.1", "1.0.0-beta.12", "1.2.3-rc.0"] {
            assert!(preview(value));
        }
        for value in [
            "1.0.0",
            "v1.0.0-alpha.1",
            "1.0-alpha.1",
            "1.0.0-rc.01",
            "1.0.0-rc.1+foo",
            "1.0.0-alpha.-1",
        ] {
            assert!(!preview(value));
        }
    }
    #[test]
    fn manifests_verify_bytes_and_refuse_overwrites_or_duplicate_names() {
        let root = tempfile::tempdir().unwrap();
        let artifact = root.path().join("lumi.tar.gz");
        fs::write(&artifact, b"abc").unwrap();
        let output = root.path().join("evidence");
        let run = |files: &[PathBuf]| {
            write_manifest(
                "0.3.0-alpha.1",
                &"a".repeat(40),
                "https://example.com/checks",
                &output,
                files,
            )
        };
        assert!(run(&[artifact.clone(), artifact.clone()]).is_err());
        assert!(!output.exists());
        run(std::slice::from_ref(&artifact)).unwrap();
        let checksums = fs::read_to_string(output.join("SHA256SUMS")).unwrap();
        assert!(checksums.starts_with(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  lumi.tar.gz\n"
        ));
        assert!(run(&[artifact]).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn invalid_artifacts_and_provenance_fail_before_creating_evidence() {
        let root = tempfile::tempdir().unwrap();
        let artifact = root.path().join("artifact");
        fs::write(&artifact, b"native candidate").unwrap();
        let link = root.path().join("linked-artifact");
        std::os::unix::fs::symlink(&artifact, &link).unwrap();
        let output = root.path().join("evidence");
        let commit = "a".repeat(40);
        for (version, revision, url, files) in [
            (
                "0.3.0",
                commit.as_str(),
                "https://example.com/checks",
                vec![artifact.clone()],
            ),
            (
                "0.3.0-alpha.1",
                "main",
                "https://example.com/checks",
                vec![artifact.clone()],
            ),
            (
                "0.3.0-alpha.1",
                commit.as_str(),
                "http://example.com/checks",
                vec![artifact],
            ),
            (
                "0.3.0-alpha.1",
                commit.as_str(),
                "https://example.com/checks",
                vec![link],
            ),
        ] {
            assert!(write_manifest(version, revision, url, &output, &files).is_err());
            assert!(!output.exists());
        }
    }
}
