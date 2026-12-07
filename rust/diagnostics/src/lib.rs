//! Read-only checks: never opens, wakes, resets, or starts a panel/service.
use lumi_sensors::external::{find_program, run_bounded};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warning,
    Error,
}
impl Status {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Check {
    pub name: String,
    pub status: Status,
    pub message: String,
    pub remedy: String,
}
impl Check {
    fn new(
        name: &str,
        status: Status,
        message: impl Into<String>,
        remedy: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            status,
            message: message.into(),
            remedy: remedy.into(),
        }
    }
    #[must_use]
    pub fn as_value(&self) -> Value {
        json!({"name":self.name,"status":self.status.as_str(),"message":self.message,"remedy":self.remedy})
    }
}
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)] // Independent public CLI options, not a mutable workflow state.
pub struct Options {
    pub system_only: bool,
    pub desktop: bool,
    pub include_devices: bool,
    pub desktop_available: bool,
    pub control_path: PathBuf,
    pub executable: PathBuf,
}
impl Options {
    #[must_use]
    pub fn new(control_path: impl Into<PathBuf>, desktop_available: bool) -> Self {
        Self {
            system_only: false,
            desktop: false,
            include_devices: true,
            desktop_available,
            control_path: control_path.into(),
            executable: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("/usr/bin/lumi")),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Report {
    pub checks: Vec<Check>,
}
impl Report {
    #[must_use]
    pub fn ok(&self) -> bool {
        !self
            .checks
            .iter()
            .any(|check| check.status == Status::Error)
    }
    #[must_use]
    pub fn as_value(&self) -> Value {
        json!({"schema_version":1,"ok":self.ok(),"checks":self.checks.iter().map(Check::as_value).collect::<Vec<_>>()})
    }
    #[must_use]
    pub fn text(&self) -> String {
        let mut report = String::from("Lumi diagnostics (read-only)\n");
        for check in &self.checks {
            let _ = writeln!(
                report,
                "[{}] {}: {}",
                check.status.as_str().to_uppercase(),
                check.name,
                check.message
            );
            if !check.remedy.is_empty() {
                let _ = writeln!(report, "  {}", check.remedy);
            }
        }
        report.push_str(if self.ok() {
            "No blocking issues found.\n"
        } else {
            "Resolve the errors above, then retry.\n"
        });
        report
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installation {
    User,
    System,
    Package(String),
}
impl Installation {
    #[must_use]
    pub fn device_remedy(&self) -> &'static str {
        match self {
            Self::Package(_) => {
                "Check the packaged 70-lumi.rules, active-session access and local rule overrides. For headless use, check the documented uucp policy and service group credentials."
            }
            Self::System => {
                "Check this system installation's USB rules and user/device access policy."
            }
            Self::User => "Install 99-lumi.rules and reconnect the panel.",
        }
    }
}
/// Determine package ownership without changing the installation.
#[must_use]
pub fn installation(executable: &Path) -> Installation {
    let executable = executable
        .canonicalize()
        .unwrap_or_else(|_| executable.into());
    let pacman = Path::new("/usr/bin/pacman");
    if pacman.is_file()
        && let Ok(bytes) = run_bounded(
            Command::new(pacman).arg("-Qoq").arg(&executable),
            Duration::from_secs(2),
        )
    {
        let name = String::from_utf8_lossy(&bytes).trim().to_owned();
        if package_name(&name) {
            return Installation::Package(name);
        }
    }
    if executable.starts_with("/usr") {
        Installation::System
    } else {
        Installation::User
    }
}
/// Collect native prerequisites and optional installation/device health checks.
#[must_use]
pub fn collect(options: &Options) -> Report {
    let mut checks = vec![
        Check::new(
            "platform",
            if cfg!(target_os = "linux") {
                Status::Ok
            } else {
                Status::Error
            },
            std::env::consts::OS,
            if cfg!(target_os = "linux") {
                ""
            } else {
                "Lumi currently supports Linux."
            },
        ),
        Check::new(
            "runtime",
            Status::Ok,
            "Native Rust application; no Python interpreter is required.",
            "",
        ),
        Check::new(
            "media",
            Status::Ok,
            "Native images/GIF, JPEG AVI/MOV/MP4, MPEG-4 Part 2 AVI/MOV/MP4/Matroska, AVC/HEVC Main/Main10 MP4/Matroska, AV1 Main 8/10-bit IVF/WebM/Matroska/MP4/AVI and VP8/VP9 profile-zero IVF/WebM/Matroska/AVI conversion are built in.",
            "",
        ),
    ];
    if options.system_only {
        return Report { checks };
    }
    checks.push(Check::new(
        "GUI",
        if options.desktop_available {
            Status::Ok
        } else if options.desktop {
            Status::Error
        } else {
            Status::Warning
        },
        if options.desktop_available {
            "Desktop support is available."
        } else {
            "Desktop support is not included in this build."
        },
        if options.desktop_available {
            ""
        } else {
            "Install a desktop-enabled Lumi package."
        },
    ));
    if options.desktop
        && std::env::var_os("DISPLAY").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none()
    {
        checks.push(Check::new("desktop-session",Status::Warning,"No graphical desktop session was detected.","Run lumi gui in your desktop session. Sample Face previews and tests can run without a panel."));
    }
    let font_ok = lumi_face_core::font_catalog::asset_description("inter", "default").is_some();
    checks.push(Check::new(
        "fonts",
        if font_ok { Status::Ok } else { Status::Error },
        if font_ok {
            "Bundled offline fonts are available."
        } else {
            "Bundled fonts failed validation."
        },
        if font_ok {
            ""
        } else {
            "Reinstall the verified Lumi package."
        },
    ));
    if options.include_devices {
        let context = installation(&options.executable);
        match lumi_device::enumerate_serial_devices() {
            Ok(ports) => checks.extend(device_checks(&ports, &context, |path| {
                lumi_platform::read_write_access(path).unwrap_or(false)
            })),
            Err(error) => checks.push(Check::new(
                "panel",
                Status::Warning,
                format!("Could not enumerate ports ({error})."),
                "Check USB device access and system logs.",
            )),
        }
    }
    checks.push(service_check(&options.control_path));
    Report { checks }
}
fn device_checks(
    ports: &[lumi_device::SerialDeviceInfo],
    context: &Installation,
    accessible: impl Fn(&Path) -> bool,
) -> Vec<Check> {
    let checks: Vec<_> = ports
        .iter()
        .filter(|port| lumi_device::is_known_panel(port))
        .map(|port| {
            let accessible = accessible(Path::new(&port.path));
            Check::new(
                "panel",
                if accessible {
                    Status::Ok
                } else {
                    Status::Error
                },
                format!(
                    "{}: {}",
                    port.path,
                    if accessible {
                        "serial access available"
                    } else {
                        "serial access denied"
                    }
                ),
                if accessible {
                    ""
                } else {
                    context.device_remedy()
                },
            )
        })
        .collect();
    if checks.is_empty() {
        vec![Check::new(
            "panel",
            Status::Warning,
            "No known panel found",
            "Connect a supported panel. No device is needed for previews or tests.",
        )]
    } else {
        checks
    }
}
fn service_check(path: &Path) -> Check {
    match lumi_service::client_request(
        path,
        &json!({"version":1,"operation":"ping","params":{}}),
        Duration::from_millis(500),
        |_, _| {},
    ) {
        Ok(_) => return Check::new("daemon", Status::Ok, "Panel control API is available", ""),
        Err(_) if path.exists() => {
            return Check::new(
                "daemon",
                Status::Warning,
                "Panel control API is unavailable",
                "Check the service log and restart it after upgrading.",
            );
        }
        Err(_) => {}
    }
    let Some(systemctl) = find_program("systemctl") else {
        return Check::new(
            "daemon",
            Status::Warning,
            "systemctl is unavailable",
            "Run lumi daemon manually to keep overlays active after closing the GUI.",
        );
    };
    let result = run_bounded(
        Command::new(systemctl).args(["--user", "is-active", "lumi.service"]),
        Duration::from_secs(5),
    );
    if result.is_ok_and(|bytes| String::from_utf8_lossy(&bytes).trim() == "active") {
        Check::new(
            "daemon",
            Status::Warning,
            "User service is active but its control API is unavailable",
            "After upgrading, run: systemctl --user restart lumi.service",
        )
    } else {
        Check::new(
            "daemon",
            Status::Warning,
            "User service is inactive or unavailable",
            "If installed, start it with: systemctl --user enable --now lumi.service",
        )
    }
}
fn package_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && (name.as_bytes()[0].is_ascii_lowercase() || name.as_bytes()[0].is_ascii_digit())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"@._+-".contains(&byte)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_only_diagnostics_need_no_python_helpers_device_or_owner() {
        let root = tempfile::tempdir().unwrap();
        let socket = root.path().join("missing.sock");
        let mut options = Options::new(&socket, false);
        options.system_only = true;
        let report = collect(&options);
        assert!(report.ok());
        assert!(report.checks.iter().all(|check| !matches!(
            check.name.as_str(),
            "panel" | "daemon" | "python" | "ffmpeg" | "ffprobe"
        )));
        assert!(!socket.exists());
        assert_eq!(report.as_value()["schema_version"], 1);
        assert!(report.text().contains("read-only"));
    }
    #[test]
    fn device_metadata_filtering_checks_access_without_opening_or_waking_ports() {
        let port = |path: &str, vendor_id, product_id, serial: Option<&str>| {
            lumi_device::SerialDeviceInfo {
                path: path.into(),
                vendor_id,
                product_id,
                serial_number: serial.map(str::to_owned),
                product: None,
            }
        };
        let ports = vec![
            port("/dev/awake", Some(0x0525), Some(0xA4A7), None),
            port("/dev/dormant", Some(0x1A86), Some(0xCA21), None),
            port("/dev/unrelated", Some(0x1234), Some(1), None),
            port("/dev/serial-only", None, None, Some("CT21INCH")),
        ];
        let queried = std::cell::RefCell::new(Vec::new());
        let checks = device_checks(&ports, &Installation::Package("lumi".into()), |path| {
            queried.borrow_mut().push(path.to_owned());
            path != Path::new("/dev/dormant")
        });
        assert_eq!(checks.len(), 3);
        assert_eq!(checks[0].status, Status::Ok);
        assert_eq!(checks[1].status, Status::Error);
        assert!(checks[1].remedy.contains("70-lumi.rules"));
        assert_eq!(queried.borrow().len(), 3);
        assert!(!queried.borrow().contains(&PathBuf::from("/dev/unrelated")));
        assert_eq!(
            device_checks(&[], &Installation::User, |_| panic!(
                "No access query expected"
            ))[0]
                .status,
            Status::Warning
        );
    }
    #[test]
    fn diagnostic_owner_health_only_sends_ping_and_does_not_create_configuration() {
        let root = tempfile::tempdir().unwrap();
        let socket = root.path().join("owner.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let bytes = lumi_service::read_record(&mut std::io::BufReader::new(
                stream.try_clone().unwrap(),
            ))
            .unwrap();
            let request: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(request["operation"], "ping");
            lumi_service::write_record(
                &mut stream,
                &lumi_service::success(&json!({"pid":1,"lumi_version":"test"})),
            )
            .unwrap();
        });
        let mut options = Options::new(&socket, true);
        options.include_devices = false;
        let report = collect(&options);
        server.join().unwrap();
        assert!(report.ok());
        assert_eq!(
            report
                .checks
                .iter()
                .find(|check| check.name == "daemon")
                .unwrap()
                .status,
            Status::Ok
        );
        assert!(!root.path().join("overlay.json").exists());
    }
    #[test]
    fn package_ownership_names_reject_control_characters_and_command_fragments() {
        for name in ["lumi", "lumi-git", "lumi@preview", "1lumi"] {
            assert!(package_name(name));
        }
        for name in [
            "",
            "Lumi",
            "lumi\nother",
            "lumi;false",
            "-lumi",
            "a/../../b",
            "lumi package",
        ] {
            assert!(!package_name(name), "{name:?}");
        }
    }
}
