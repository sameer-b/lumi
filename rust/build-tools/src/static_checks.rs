use std::{io, path::Path, process::Command};

pub fn run(root: &Path, cargo: &Path) -> io::Result<()> {
    let root = root.canonicalize()?;
    if !root.join("Cargo.toml").is_file() {
        return Err(crate::invalid(
            "Static checks require the native workspace root.",
        ));
    }
    for arguments in [
        vec!["fmt", "--all", "--", "--check"],
        vec![
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
    ] {
        let status = Command::new(cargo)
            .current_dir(&root)
            .args(&arguments)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!(
                "Native {} check failed ({status}).",
                arguments[0]
            )));
        }
    }
    println!("Native formatting and strict workspace static checks passed.");
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};
    #[test]
    fn checks_run_without_shell_interpolation_and_stop_on_first_failure() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("Cargo.toml"), "workspace fixture").unwrap();
        let cargo = root.path().join("cargo fixture");
        fs::write(
            &cargo,
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> calls\nif [ -f fail ]; then exit 7; fi\n",
        )
        .unwrap();
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o700)).unwrap();
        run(root.path(), &cargo).unwrap();
        assert_eq!(
            fs::read_to_string(root.path().join("calls")).unwrap(),
            "fmt --all -- --check\nclippy --workspace --all-targets --all-features --locked -- -D warnings\n"
        );
        fs::remove_file(root.path().join("calls")).unwrap();
        fs::write(root.path().join("fail"), "").unwrap();
        assert!(
            run(root.path(), &cargo)
                .unwrap_err()
                .to_string()
                .contains("fmt")
        );
        assert_eq!(
            fs::read_to_string(root.path().join("calls")).unwrap(),
            "fmt --all -- --check\n"
        );
    }
}
