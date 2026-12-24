use super::{Native, ctl, legacy_metadata, owns_process, read_regular, run};
use lumi_sensors::external::{find_program, run_bounded_status};
use lumi_setup::install::{LingerPolicy, Paths, UninstallOptions, UninstallRuntime};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, IsTerminal, Write},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const RULE: &str = "/etc/udev/rules.d/99-lumi.rules";
fn invalid(message: &str) -> io::Error {
    io::Error::other(message)
}
fn service_running() -> io::Result<bool> {
    let program = find_program("systemctl")
        .ok_or_else(|| invalid("Uninstall requires systemctl to establish service ownership."))?;
    let (status, _) = run_bounded_status(
        Command::new(program).args(["--user", "is-active", "-q", "lumi.service"]),
        Duration::from_secs(5),
    )?;
    match status.code() {
        Some(0 | 3) => {
            // is-active also returns 3 while activating/deactivating. A live
            // MainPID still needs ownership proof and an orderly stop.
            let pid = Native::main_pid()?;
            if status.success() && pid == 0 {
                return Err(invalid(
                    "The active service has no verifiable process identity; application files were retained.",
                ));
            }
            Ok(pid != 0)
        }
        Some(4) => Ok(false),
        _ => Err(invalid(
            "Could not establish user service state; application files were retained.",
        )),
    }
}
fn managed_unit(paths: &Paths, text: &str) -> io::Result<()> {
    let commands: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("ExecStart="))
        .collect();
    for launcher in [
        &paths.launcher,
        &paths.root.join("current/bin/lumi"),
        &paths.root.join("venv/bin/lumi"),
    ] {
        let expected = super::unit_text("ExecStart=lumi daemon", launcher)?;
        if commands == [expected.as_str()] {
            return Ok(());
        }
    }
    Err(invalid(
        "The user lumi.service is not owned by this private installation; it was retained.",
    ))
}
fn unit_snapshot(paths: &Paths) -> io::Result<Option<String>> {
    match read_regular(&paths.unit, 65536) {
        Ok(bytes) => {
            let text =
                String::from_utf8(bytes).map_err(|_| invalid("The service unit is not UTF-8."))?;
            managed_unit(paths, &text)?;
            Ok(Some(text))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
fn managed_rule(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let rules: Vec<_> = include_str!("../../../../99-lumi.rules")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let actual: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    !actual.is_empty() && actual.iter().all(|line| rules.contains(line))
}
fn rule_snapshot(keep: bool) -> io::Result<Option<String>> {
    if keep {
        return Ok(None);
    }
    match read_regular(Path::new(RULE), 65536) {
        Ok(bytes) if managed_rule(&bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| invalid("Invalid source-install udev rule.")),
        Ok(_) => Err(invalid(
            "The source-install udev rule has custom or unknown rules; use --keep-udev to retain it.",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
fn linger_choice(options: UninstallOptions) -> io::Result<Option<String>> {
    if matches!(options.linger, LingerPolicy::Keep) {
        return Ok(None);
    }
    let user = run("id", &["-un".as_ref()], 5)?;
    let user = String::from_utf8(user)
        .map_err(|_| invalid("Invalid current user name."))?
        .trim()
        .to_owned();
    if user.is_empty() || user.chars().any(char::is_control) {
        return Err(invalid("Invalid current user name."));
    }
    let linger = run(
        "loginctl",
        &[
            "show-user".as_ref(),
            user.as_ref(),
            "--property=Linger".as_ref(),
            "--value".as_ref(),
        ],
        5,
    );
    match linger {
        Ok(value) if value.as_slice() == b"yes\n" => {}
        Err(error) if matches!(options.linger, LingerPolicy::Disable) => return Err(error),
        _ => return Ok(None),
    }
    if matches!(options.linger, LingerPolicy::Disable) {
        return Ok(Some(user));
    }
    if io::stdin().is_terminal() {
        eprint!("Disable user linger (was enabled for boot autostart)? [y/N] ");
        io::stderr().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if matches!(answer.trim(), "y" | "Y") {
            return Ok(Some(user));
        }
    }
    Ok(None)
}
fn owns_pid(target: Option<&Path>, pid: u64) -> io::Result<()> {
    let target = target
        .ok_or_else(|| invalid("The active owner is outside this private installation."))?
        .canonicalize()?;
    let pid = u32::try_from(pid)
        .ok()
        .filter(|pid| *pid > 0)
        .ok_or_else(|| invalid("The active owner's process identity is unavailable."))?;
    let metadata = legacy_metadata(&target)?;
    if !owns_process(
        Path::new("/proc"),
        pid,
        &target,
        metadata["runtime"] == "rust-native",
    )? {
        return Err(invalid(
            "The active owner is outside this private installation; no uninstall was performed.",
        ));
    }
    Ok(())
}
fn closing_connection(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::UnexpectedEof
            | io::ErrorKind::TimedOut
            | io::ErrorKind::WouldBlock
    )
}
impl UninstallRuntime for Native {
    fn check_uninstall_service(&mut self) -> io::Result<()> {
        service_running().map(|_| ())
    }
    fn uninstall_owner(&mut self, target: Option<&Path>) -> io::Result<bool> {
        if service_running()? {
            owns_pid(target, u64::from(Self::main_pid()?))?;
            return Ok(true);
        }
        if let Some(identity) = self.identity()? {
            owns_pid(
                target,
                identity["pid"].as_u64().ok_or_else(|| {
                    invalid("Cannot establish manual owner identity; stop it before uninstalling.")
                })?,
            )?;
            return Ok(true);
        }
        Ok(false)
    }
    fn prepare_uninstall(&mut self, options: &UninstallOptions) -> io::Result<Value> {
        let unit = unit_snapshot(&self.paths)?;
        let rule = rule_snapshot(options.keep_udev)?;
        let linger_user = linger_choice(*options)?;
        if rule.is_some() || linger_user.is_some() {
            run("sudo", &["-v".as_ref()], 60).map_err(|error| {
                invalid(&format!(
                    "System cleanup authorization failed; application files were retained: {error}"
                ))
            })?;
        }
        Ok(json!({"unit":unit,"rule":rule,"linger_user":linger_user}))
    }
    fn stop_uninstall_owner(&mut self, target: Option<&Path>) -> io::Result<()> {
        if !self.uninstall_owner(target)? {
            return Ok(());
        }
        let mut shutdown_error = None;
        if service_running()? {
            // Uninstallation uses normal shutdown/power-off semantics.
            ctl(&["stop", "lumi.service"], 310)?;
        } else {
            shutdown_error = lumi_service::client_request(
                &self.socket,
                &json!({"version":1,"operation":"shutdown","params":{"power_off":true}}),
                Duration::from_secs(600),
                |_, _| {},
            )
            .err();
        }
        let deadline =
            Instant::now() + Duration::from_secs(if shutdown_error.is_some() { 2 } else { 300 });
        loop {
            match self.uninstall_owner(target) {
                Ok(false) => return Ok(()),
                Ok(true) => {}
                // A socket accepted just before shutdown can be reset while
                // the owner exits. Never resend shutdown; confirm disappearance.
                Err(error) if closing_connection(&error) => {}
                Err(error) => return Err(error),
            }
            if Instant::now() >= deadline {
                if let Some(error) = shutdown_error {
                    return Err(invalid(&format!(
                        "Owner shutdown was not confirmed; application files were retained: {error}"
                    )));
                }
                return Err(invalid(
                    "Owner is still stopping; application files were retained.",
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    fn remove_install_setup(&mut self, plan: &Value) -> io::Result<()> {
        if json!(unit_snapshot(&self.paths)?) != plan["unit"] {
            return Err(invalid(
                "The user service changed during uninstall; application files were retained.",
            ));
        }
        if let Some(expected) = plan["rule"].as_str() {
            if read_regular(Path::new(RULE), 65536)? != expected.as_bytes() {
                return Err(invalid(
                    "The udev rule changed during uninstall; application files were retained.",
                ));
            }
            run(
                "sudo",
                &["rm".as_ref(), "-f".as_ref(), "--".as_ref(), RULE.as_ref()],
                60,
            )?;
            run(
                "sudo",
                &[
                    "udevadm".as_ref(),
                    "control".as_ref(),
                    "--reload-rules".as_ref(),
                ],
                30,
            )?;
        }
        if let Some(user) = plan["linger_user"].as_str() {
            run(
                "sudo",
                &[
                    "loginctl".as_ref(),
                    "disable-linger".as_ref(),
                    user.as_ref(),
                ],
                60,
            )?;
        }
        if plan["unit"].is_string() {
            ctl(&["disable", "lumi.service"], 15)?;
            fs::remove_file(&self.paths.unit)?;
        }
        // Also finish a retry where the previous attempt removed the unit but
        // could not reload the manager. Files remain until this succeeds.
        ctl(&["daemon-reload"], 15)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_units_and_known_legacy_rules_are_identified_without_touching_os_state() {
        let paths = Paths::in_home(Path::new("/home/name with % $ spaces"), None);
        for launcher in [
            &paths.launcher,
            &paths.root.join("venv/bin/lumi"),
            &paths.root.join("current/bin/lumi"),
        ] {
            managed_unit(
                &paths,
                &super::super::unit_text(include_str!("../../../../lumi.service"), launcher)
                    .unwrap(),
            )
            .unwrap();
        }
        assert!(managed_unit(&paths, "[Service]\nExecStart=/usr/bin/lumi daemon\n").is_err());
        assert!(managed_unit(&paths, "ExecStart=\nExecStart=/usr/bin/other\n").is_err());
        assert!(managed_rule(include_bytes!("../../../../99-lumi.rules")));
        let legacy = include_str!("../../../../99-lumi.rules")
            .lines()
            .find(|line| line.starts_with("SUBSYSTEM==\"tty\""))
            .unwrap();
        assert!(managed_rule(legacy.as_bytes()));
        assert!(!managed_rule(b"# only a comment\n"));
        assert!(!managed_rule(
            format!("{legacy}\nSUBSYSTEM==\"usb\", MODE=\"0666\"\n").as_bytes()
        ));
    }
}
