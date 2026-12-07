//! A bounded, read-only source audit. Build products and Git internals are excluded.
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub fn audit(root: &Path) -> io::Result<Vec<PathBuf>> {
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Source root must be a directory.",
        ));
    }
    let mut pending = vec![root.to_path_buf()];
    let mut findings = Vec::new();
    let mut count = 0_u32;
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            count += 1;
            if count > 250_000 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Source audit exceeds 250,000 entries.",
                ));
            }
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                // Never inspect paths outside the requested tree through a link.
                findings.push(path.strip_prefix(root).unwrap_or(&path).to_path_buf());
            } else if kind.is_dir() {
                if !matches!(
                    entry.file_name().to_str(),
                    Some(".git" | "target" | "dist" | "build")
                ) {
                    pending.push(path);
                }
            } else if kind.is_file() {
                let extension = path
                    .extension()
                    .and_then(|value| value.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let mut prefix = Vec::new();
                fs::File::open(&path)?.take(512).read_to_end(&mut prefix)?;
                let first = prefix
                    .split(|byte| *byte == b'\n')
                    .next()
                    .unwrap_or_default();
                let interpreter = first.starts_with(b"#!")
                    && String::from_utf8_lossy(first)
                        .to_ascii_lowercase()
                        .contains("python");
                if matches!(
                    extension.as_str(),
                    "py" | "pyc" | "pyo" | "pyw" | "whl" | "pyz"
                ) || interpreter
                {
                    findings.push(path.strip_prefix(root).unwrap_or(&path).to_path_buf());
                }
            }
        }
    }
    findings.sort();
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_extensionless_interpreters_and_bytecode_without_reading_build_products() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("target")).unwrap();
        fs::write(root.path().join("target/generated.py"), "ignored").unwrap();
        fs::write(
            root.path().join("native.rs"),
            "// Python migration compatibility",
        )
        .unwrap();
        fs::write(root.path().join("launcher"), "#!/usr/bin/env python3\n").unwrap();
        fs::write(root.path().join("leftover.PYC"), [0, 1, 2]).unwrap();
        assert_eq!(
            audit(root.path()).unwrap(),
            vec![PathBuf::from("launcher"), PathBuf::from("leftover.PYC")]
        );
    }
    #[cfg(unix)]
    #[test]
    fn rejects_links_instead_of_following_them() {
        let root = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/", root.path().join("escape")).unwrap();
        assert_eq!(audit(root.path()).unwrap(), vec![PathBuf::from("escape")]);
    }
}
