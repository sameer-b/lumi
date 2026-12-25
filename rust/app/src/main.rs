//! Native entry point. This development binary is not installed over Lumi.

mod frame_capture;
mod install_runtime;
mod measurement;
mod overlay;
mod soak_report;
mod text_benchmark;
mod usb_report;

use clap::{Parser, Subcommand};
use lumi_face_core::library::FaceLibrary;
use lumi_sensors::runtime::HubRuntime;
use lumi_service::session::owner::{OwnerSession, SessionResources};
use lumi_settings::{overlay::OverlayStore, state::StateStore};
use serde_json::{Value, json};
use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser, Debug)]
#[command(
    name = "lumi",
    version,
    about = "rev C USB-CDC LCD panel driver (Rust parity build)"
)]
struct Args {
    #[arg(long, default_value = "AUTO")]
    port: String,
    #[arg(long, default_value = "2.1\"", value_parser = ["2.1\"", "2.8\"", "3.5\"", "5\"", "8.8\""])]
    size: String,
    #[arg(long)]
    width: Option<u16>,
    #[arg(long)]
    height: Option<u16>,
    #[arg(long)]
    reset: bool,
    /// Override the control socket for isolated qualification.
    #[arg(long, hide = true)]
    socket: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Inspect native build identity and embedded resources without user files or hardware.
    ArtifactInfo,
    /// Capture every bundled Face/font/unit/clock variant with synthetic sensors and no hardware.
    CaptureFaceFrames {
        output: PathBuf,
    },
    /// Run a deterministic 240-tick synthetic text-cache benchmark without hardware.
    BenchmarkTextCache {
        #[arg(value_parser=["pulse-static", "pulse-changing", "telemetry-changing"])]
        case: String,
        output: PathBuf,
    },
    /// Analyze an existing filtered USB capture without opening a USB device.
    UsbReport {
        input: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Summarize a finite telemetry capture without connecting to a panel.
    SoakReport {
        input: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Launch the native desktop gallery and editor.
    Gui,
    /// Inspect the installation without opening a panel or starting a service.
    Doctor {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        desktop: bool,
        #[arg(long)]
        no_device: bool,
        #[arg(long)]
        system_only: bool,
    },
    Video {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value_t=0, value_parser=rotation)]
        rotate: u16,
        #[arg(long)]
        no_transcode: bool,
        #[arg(long)]
        no_play: bool,
    },
    Gif {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value_t=0, value_parser=rotation)]
        rotate: u16,
        #[arg(long)]
        no_play: bool,
    },
    /// Create a private settings, Face assets, and selected-video backup.
    SetupBackup {
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        media: Option<PathBuf>,
    },
    /// Verify or restore a personal setup archive or extracted legacy bundle.
    SetupRestore {
        #[arg(long, default_value = ".")]
        source: PathBuf,
        #[arg(long)]
        replace: bool,
        #[arg(long)]
        check: bool,
    },
    /// Preview or remove verified inactive private installation versions.
    Cleanup {
        #[arg(long)]
        apply: bool,
        #[arg(long, default_value_t=1, value_parser=clap::value_parser!(u8).range(0..=100))]
        keep: u8,
        #[arg(long)]
        json: bool,
    },
    /// Install a verified native release in a private versioned environment.
    Install {
        #[arg(long)]
        source: Option<PathBuf>,
        #[arg(long, conflicts_with = "daemon")]
        no_daemon: bool,
        #[arg(long)]
        daemon: bool,
        #[arg(long)]
        rollback: bool,
    },
    /// Restore the previous private version, or recover interrupted activation.
    Rollback,
    /// Remove a private installation, preserving settings, Faces and media by default.
    Uninstall {
        #[arg(long)]
        purge: bool,
        #[arg(long)]
        keep_udev: bool,
        #[arg(long, conflicts_with = "disable_linger")]
        keep_linger: bool,
        #[arg(long)]
        disable_linger: bool,
    },
    Overlay(overlay::Options),
    Benchmark {
        #[arg(long, default_value = "builtin:telemetry")]
        face: String,
        #[arg(long, default_value_t=120, value_parser=clap::value_parser!(u16).range(1..=1000))]
        frames: u16,
        #[arg(long = "static")]
        fixed: bool,
        #[arg(long)]
        json: bool,
    },
    Soak {
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 28800.0)]
        duration: f64,
        #[arg(long, default_value_t = 60.0)]
        interval: f64,
        #[arg(long, default_value = "")]
        label: String,
    },
    Info,
    Brightness {
        #[arg(value_parser = clap::value_parser!(u8).range(0..=100))]
        level: u8,
    },
    On,
    Off,
    Stop,
    Play {
        name: String,
    },
    PlayImg {
        name: String,
    },
    Ls {
        #[arg(default_value = "video")]
        path: String,
    },
    Df,
    Rm {
        names: Vec<String>,
        #[arg(long)]
        all: bool,
    },
    Image {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "0", value_parser = rotation)]
        rotate: u16,
    },
    /// Run the native persistent panel owner.
    Daemon {
        #[arg(long)]
        image: Option<PathBuf>,
        #[arg(long,default_value="0",value_parser=rotation)]
        rotate: u16,
    },
    /// Inspect or stop an existing owner without starting it.
    Service {
        #[arg(value_parser = ["status", "stop"])]
        action: String,
        #[arg(long)]
        keep_display: bool,
    },
    Fonts,
    Perf {
        #[arg(long)]
        json: bool,
    },
    Cache {
        #[arg(default_value="status",value_parser=["status","clear"])]
        action: String,
        #[arg(long)]
        json: bool,
    },
    LsLocal,
    Face {
        #[command(subcommand)]
        action: FaceAction,
    },
}

#[derive(Subcommand, Debug)]
enum FaceAction {
    List,
    Defaults,
    Reset {
        id: String,
    },
    Import {
        path: PathBuf,
    },
    Duplicate {
        id: String,
        #[arg(long)]
        name: Option<String>,
    },
    Export {
        id: String,
        path: PathBuf,
        #[command(flatten)]
        options: FaceOptions,
    },
    Apply {
        id: String,
        #[command(flatten)]
        options: FaceOptions,
    },
}

#[derive(clap::Args, Debug, Default)]
struct FaceOptions {
    #[arg(long)]
    accent: Option<String>,
    #[arg(long, value_parser = ["MHz","GHz"])]
    unit: Option<String>,
    #[arg(long, value_parser = ["12h","24h"])]
    time_format: Option<String>,
    #[arg(long)]
    interval: Option<u64>,
    #[arg(long)]
    font: Option<String>,
    #[arg(long)]
    backing_color: Option<String>,
    #[arg(long)]
    backing_opacity: Option<u64>,
    #[arg(long)]
    face_backings: bool,
}

fn selected_options(id: &str, flags: &FaceOptions, reset: bool) -> Result<Value> {
    let overlay = OverlayStore::new(home()?.join(".config/lumi/overlay.json"))?
        .read()?
        .value;
    let mut options = if reset {
        json!({})
    } else {
        overlay["face_options"][id]
            .as_object()
            .cloned()
            .map_or_else(|| json!({}), Value::Object)
    };
    for (key, value) in [
        ("accent", flags.accent.as_ref()),
        ("frequency_unit", flags.unit.as_ref()),
        ("time_format", flags.time_format.as_ref()),
        ("font_family", flags.font.as_ref()),
        ("backing_color", flags.backing_color.as_ref()),
    ] {
        if let Some(value) = value {
            options[key] = json!(value);
        }
    }
    if flags.font.is_some() {
        options.as_object_mut().unwrap().remove("font_style");
    }
    if let Some(interval) = flags.interval {
        options["update_interval"] = json!(interval);
    }
    if let Some(opacity) = flags.backing_opacity {
        options["backing_opacity"] = json!(opacity);
    }
    if flags.backing_color.is_some() || flags.backing_opacity.is_some() {
        options["backing_enabled"] = json!(true);
    }
    if flags.face_backings {
        options["backing_enabled"] = json!(false);
    }
    Ok(library()?.get(id)?.normalized_options(Some(&options))?)
}

fn rotation(value: &str) -> std::result::Result<u16, String> {
    match value.parse() {
        Ok(value @ (0 | 90 | 180 | 270)) => Ok(value),
        _ => Err("Rotation must be 0, 90, 180, or 270.".into()),
    }
}

fn main() -> std::process::ExitCode {
    match run(Args::parse()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("lumi: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("HOME is required to locate Lumi settings.").into())
}

fn library() -> Result<FaceLibrary> {
    let user = home()?.join(".config/lumi/faces");
    Ok(std::env::var_os("LUMI_RESOURCE_DIR").map_or_else(
        || FaceLibrary::embedded(&user),
        |resources| FaceLibrary::new(PathBuf::from(resources).join("face_data"), &user),
    ))
}

fn launch(args: &Args) -> Result<lumi_service::launcher::Launch> {
    let executable = std::env::current_exe()?;
    let program = std::env::args_os()
        .next()
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.canonicalize().ok().as_ref() == Some(&executable))
        .unwrap_or(executable);
    let socket = args
        .socket
        .clone()
        .unwrap_or_else(lumi_service::default_control_path);
    let mut arguments = vec![
        "--port".into(),
        args.port.clone().into(),
        "--size".into(),
        args.size.clone().into(),
        "--socket".into(),
        socket.clone().into_os_string(),
    ];
    for (flag, value) in [("--width", args.width), ("--height", args.height)] {
        if let Some(value) = value {
            arguments.extend([flag.into(), value.to_string().into()]);
        }
    }
    if args.reset {
        arguments.push("--reset".into());
    }
    arguments.push("daemon".into());
    Ok(lumi_service::launcher::Launch {
        program,
        arguments,
        environment: std::collections::BTreeMap::default(),
        socket,
        log: home()?.join(".cache/lumi/service.log"),
        activation: Some(home()?.join(".local/share/lumi/activation.lock")),
        prefer_systemd: args.socket.is_none()
            && args.port == "AUTO"
            && args.size == "2.1\""
            && args.width.is_none()
            && args.height.is_none()
            && !args.reset,
        ready_timeout: Duration::from_secs(5),
    })
}

#[allow(clippy::needless_pass_by_value)] // Callers build temporary parameter objects.
fn request(args: &Args, operation: &str, params: Value) -> Result<Value> {
    if !matches!(operation, "status" | "ping" | "performance" | "shutdown") {
        if args.socket.is_none()
            && (args.port != "AUTO"
                || args.size != "2.1\""
                || args.width.is_some()
                || args.height.is_some()
                || args.reset)
        {
            return Err("Device options configure the owner service: use them with lumi daemon. Client commands attach to that service without opening another device.".into());
        }
        launch(args)?.ensure()?;
    }
    Ok(lumi_service::client_request(
        args.socket
            .clone()
            .unwrap_or_else(lumi_service::default_control_path),
        &json!({"version":lumi_service::API_VERSION,"operation":operation,"params":params}),
        Duration::from_secs(600),
        |event, values| {
            if event == "progress"
                && let Some(message) = values.first().and_then(Value::as_str)
            {
                eprintln!("{message}");
            }
        },
    )?)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

#[allow(clippy::too_many_lines, clippy::needless_pass_by_value)] // Own parsed arguments for this process; keep reference CLI mapping together.
fn run(args: Args) -> Result<std::process::ExitCode> {
    match &args.command {
        Command::BenchmarkTextCache { case, output } => {
            let report = text_benchmark::write(case, output)?;
            println!(
                "{} {} {} {}",
                case,
                report["process"]["cpu_s"],
                report["stages"]["overlay.render"]["mean_ms"],
                report["frames"]
            );
        }
        Command::CaptureFaceFrames { output } => {
            println!("{} exact frame/mask cases", frame_capture::capture(output)?);
        }
        Command::ArtifactInfo => {
            let mut resources = lumi_face_core::resources::manifest()?;
            resources
                .as_object_mut()
                .ok_or("Invalid native resources")?
                .extend(
                    lumi_community::bundled::resource_manifest()?
                        .as_object()
                        .ok_or("Invalid community resources")?
                        .clone(),
                );
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &json!({"schema_version":1,"version":env!("CARGO_PKG_VERSION"),"source_commit":option_env!("LUMI_BUILD_COMMIT"),"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"desktop":cfg!(feature="desktop"),"community_network":cfg!(feature="community-network"),"debug_assertions":cfg!(debug_assertions),"resources":resources})
                )?
            );
        }
        Command::UsbReport { input, output } => {
            let report = usb_report::read_report(input)?;
            let encoded = serde_json::to_string_pretty(&report)?;
            if let Some(output) = output {
                soak_report::write_report(output, encoded.as_bytes())?;
            } else {
                println!("{encoded}");
            }
        }
        Command::SoakReport { input, output } => {
            let report = soak_report::read_report(input)?;
            let encoded = serde_json::to_string_pretty(&report)?;
            if let Some(output) = output {
                soak_report::write_report(output, encoded.as_bytes())?;
            } else {
                println!("{encoded}");
            }
        }
        Command::Doctor {
            json,
            desktop,
            no_device,
            system_only,
        } => {
            let mut options = lumi_diagnostics::Options::new(
                args.socket
                    .clone()
                    .unwrap_or_else(lumi_service::default_control_path),
                cfg!(feature = "desktop"),
            );
            options.desktop = *desktop;
            options.include_devices = !no_device;
            options.system_only = *system_only;
            let report = lumi_diagnostics::collect(&options);
            if *json {
                println!("{}", serde_json::to_string_pretty(&report.as_value())?);
            } else {
                print!("{}", report.text());
            }
            if !report.ok() {
                return Ok(std::process::ExitCode::FAILURE);
            }
        }
        Command::Gui => {
            #[cfg(feature = "desktop")]
            lumi_ui::desktop::run(lumi_ui::backend::Resources {
                library: library()?,
                config_dir: home()?.join(".config/lumi"),
                cache_dir: home()?.join(".cache/lumi"),
                launch: Some(launch(&args)?),
                socket: args
                    .socket
                    .clone()
                    .unwrap_or_else(lumi_service::default_control_path),
            })
            .map_err(|error| io::Error::other(error.to_string()))?;
            #[cfg(not(feature="desktop"))]
            return Err("This build excludes the desktop; rebuild with the desktop feature to use lumi gui.".into());
        }
        Command::Daemon { image, rotate } => daemon(&args, image.as_ref(), *rotate)?,
        Command::Perf { json } => {
            let result=request(&args,"performance",json!({})).map_err(|error|format!("No owner performance report is available. Start Lumi normally to collect measurements: {error}"))?;
            performance_report(&result, *json)?;
        }
        Command::Cache { action, json } => {
            let cache =
                lumi_media::cache::ConversionCache::new(home()?.join(".cache/lumi/conversions/v1"));
            if action == "clear" {
                cache.clear()?;
            }
            let info = cache.info()?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&info)?);
            } else {
                println!(
                    "Conversion cache: {} entries, {:.2} MiB of {:.0} MiB at {}",
                    info["entries"],
                    info["bytes"].as_f64().unwrap_or(0.0) / 1_048_576.0,
                    info["max_bytes"].as_f64().unwrap_or(0.0) / 1_048_576.0,
                    text(&info, "directory")
                );
            }
        }
        Command::LsLocal => {
            let directory = home()?.join(".local/share/lumi/media");
            std::fs::create_dir_all(&directory)?;
            let mut paths = std::fs::read_dir(&directory)?
                .filter_map(std::result::Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "mp4"))
                .collect::<Vec<_>>();
            paths.sort();
            println!("{}  ({} files)", directory.display(), paths.len());
            for path in paths {
                println!(
                    "  {}  ({} B)",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    path.metadata()?.len()
                );
            }
        }
        Command::Fonts => {
            let catalog: Value = serde_json::from_str(lumi_face_core::font_catalog::CATALOG_JSON)?;
            println!("Face default: face");
            for font in catalog["fonts"]
                .as_array()
                .ok_or("Invalid embedded font catalog")?
            {
                println!(
                    "builtin:{:<23} {:<10} {}",
                    text(font, "id"),
                    text(font, "category"),
                    text(font, "name")
                );
            }
        }
        Command::Face { action } => face(&args, action)?,
        Command::SetupBackup { output, media } => {
            let home = home()?;
            let output = output.clone().unwrap_or_else(|| {
                home.join("Documents").join(format!(
                    "lumi-personal-setup-{}.tar.gz",
                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                ))
            });
            let result = lumi_setup::backup(&output, &home, media.as_deref())?;
            println!(
                "Created private backup: {} ({} files, {} bytes).",
                text(&result, "archive"),
                result["files"],
                result["payload_bytes"]
            );
            println!("SHA256: {}", text(&result, "sha256"));
            println!(
                "Copy the archive and checksum to external storage before reinstalling the OS."
            );
        }
        Command::SetupRestore {
            source,
            replace,
            check,
        } => {
            let result = lumi_setup::restore(
                source,
                &home()?,
                *replace,
                *check,
                &args
                    .socket
                    .clone()
                    .unwrap_or_else(lumi_service::default_control_path),
            )?;
            println!(
                "{} {} files ({} bytes).",
                if *check { "Verified" } else { "Restored" },
                result["files"],
                result["bytes"]
            );
            if let Some(backup) = result["backup"].as_str() {
                println!("Previous files: {backup}");
            }
            if !check {
                println!("Start Lumi: systemctl --user enable --now lumi.service");
            }
        }
        Command::Cleanup { apply, keep, json } => {
            let result = lumi_setup::cleanup::cleanup(&home()?, *apply, *keep)?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                for row in result["versions"].as_array().into_iter().flatten() {
                    let action = if row["removed"] == true {
                        "removed"
                    } else if text(row, "reason").is_empty() {
                        "eligible"
                    } else {
                        text(row, "reason")
                    };
                    println!(
                        "{}: {action} ({:.1} MiB)",
                        text(row, "name"),
                        row["bytes"].as_f64().unwrap_or(0.0) / 1_048_576.0
                    );
                }
                if *apply {
                    println!(
                        "Removed {:.2} GiB.",
                        result["removed_bytes"].as_f64().unwrap_or(0.0) / 1_073_741_824.0
                    );
                } else {
                    println!("Preview only. Use --apply to remove eligible versions.");
                }
            }
        }
        Command::Install {
            source,
            no_daemon: _,
            daemon,
            rollback,
        } => {
            let mut installation = native_installation(&args)?;
            let target = if *rollback {
                lumi_setup::install::Runtime::preflight(&mut installation.runtime)?;
                installation.rollback()?
            } else {
                let source = source
                    .clone()
                    .unwrap_or(std::env::current_exe()?)
                    .canonicalize()?;
                installation.install(
                    &source,
                    *daemon,
                    Some(include_str!("../../../lumi.service")),
                )?
            };
            println!(
                "Installed Lumi at {}. Open Lumi from the app menu or run lumi gui. Use lumi rollback to restore the previous version.",
                target.display()
            );
        }
        Command::Rollback => {
            let mut installation = native_installation(&args)?;
            lumi_setup::install::Runtime::preflight(&mut installation.runtime)?;
            println!("Restored Lumi from {}", installation.rollback()?.display());
        }
        Command::Uninstall {
            purge,
            keep_udev,
            keep_linger,
            disable_linger,
        } => {
            let mut installation = native_installation(&args)?;
            println!("Checking private installation and stopping its owner before removal…");
            installation.uninstall(lumi_setup::install::UninstallOptions {
                purge: *purge,
                keep_udev: *keep_udev,
                linger: if *disable_linger {
                    lumi_setup::install::LingerPolicy::Disable
                } else if *keep_linger {
                    lumi_setup::install::LingerPolicy::Keep
                } else {
                    lumi_setup::install::LingerPolicy::Prompt
                },
            })?;
            if *purge {
                println!("Lumi uninstalled. Settings, Faces and saved media were purged.");
            } else {
                println!(
                    "Lumi uninstalled. Settings, Faces and saved media were kept for reinstallation."
                );
            }
        }
        Command::Overlay(options) => {
            return overlay::run(
                options,
                &home()?.join(".config/lumi"),
                |operation, params| request(&args, operation, params),
            );
        }
        Command::Benchmark {
            face,
            frames,
            fixed,
            json,
        } => {
            performance_report(
                &measurement::benchmark(&library()?, face, *frames, !fixed)?,
                *json,
            )?;
        }
        Command::Soak {
            output,
            duration,
            interval,
            label,
        } => {
            let result = measurement::soak(
                output,
                *duration,
                *interval,
                label,
                &args
                    .socket
                    .clone()
                    .unwrap_or_else(lumi_service::default_control_path),
            )?;
            println!(
                "Soak evidence saved to {}: {} samples, {} errors.",
                output.display(),
                result["samples"],
                result["errors"]
            );
            if result["completed"] != true {
                return Ok(std::process::ExitCode::from(2));
            }
        }
        Command::Info => {
            let status = request(&args, "connect", json!({}))?;
            println!(
                "{}\nState      : {}\nDisplay ID : {}\nSize       : {}x{}",
                text(&status, "info"),
                text(&status, "state"),
                text(&status, "display_id"),
                status["width"],
                status["height"]
            );
            if !text(&status, "error").is_empty() {
                println!("Last error : {}", text(&status, "error"));
            }
        }
        Command::Brightness { level } => {
            request(&args, "brightness", json!({"level":level}))?;
            println!("Brightness set to {level}");
        }
        Command::On => {
            request(&args, "screen_on", json!({}))?;
            println!("Screen on");
        }
        Command::Off => {
            request(&args, "screen_off", json!({}))?;
            println!("Screen off (backlight; the service keeps the connection)");
        }
        Command::Stop => {
            request(&args, "stop", json!({}))?;
            println!("Playback stopped");
        }
        Command::Play { name } | Command::PlayImg { name } => {
            let image = matches!(args.command, Command::PlayImg { .. });
            request(
                &args,
                "play",
                json!({"name":name,"mode":if image {"image"} else {"video"}}),
            )?;
            println!(
                "{} requested: {name}",
                if image { "Image" } else { "Playback" }
            );
        }
        Command::Ls { path } => {
            let params = match path.as_str() {
                "video" => json!({"mode":"video"}),
                "images" | "img" => json!({"mode":"image"}),
                _ => json!({"path":path}),
            };
            let result = request(&args, "library", params)?;
            for (field, prefix, suffix) in [("directories", "d", "/"), ("files", "f", "")] {
                if let Some(names) = result[field].as_array() {
                    for name in names {
                        println!("  {prefix}  {}{suffix}", name.as_str().unwrap_or(""));
                    }
                }
            }
        }
        Command::Df => {
            let stores = request(&args, "capacity", json!({}))?;
            let stores = stores.as_array().ok_or("Invalid capacity response")?;
            if stores.is_empty() {
                println!("No capacity info returned.");
            }
            for (index, store) in stores.iter().enumerate() {
                println!(
                    "Store {}: {:.1} / {:.1} MB used  ({:.1} MB free)",
                    index + 1,
                    store["used_kb"].as_f64().unwrap_or(0.0) / 1024.0,
                    store["total_kb"].as_f64().unwrap_or(0.0) / 1024.0,
                    store["free_kb"].as_f64().unwrap_or(0.0) / 1024.0
                );
            }
        }
        Command::Rm { names, all } => {
            let result = request(&args, "delete", json!({"names":names,"all_files":all}))?;
            if let Some(deleted) = result["deleted"].as_array() {
                for name in deleted {
                    println!("Delete sent: {}", name.as_str().unwrap_or(""));
                }
            }
        }
        Command::Video {
            path,
            name,
            rotate,
            no_transcode,
            no_play,
        } => {
            upload_video(
                &args,
                path,
                name.as_deref(),
                *rotate,
                !no_transcode,
                !no_play,
            )?;
        }
        Command::Gif {
            path,
            name,
            rotate,
            no_play,
        } => {
            upload_video(&args, path, name.as_deref(), *rotate, true, !no_play)?;
        }
        Command::Image { path, name, rotate } => {
            let path = std::fs::canonicalize(path)?;
            let result = request(
                &args,
                "upload",
                json!({"path":path,"mode":"image","name":name,"rotate":rotate,"play":true}),
            )?;
            println!("Stored -> {}", text(&result, "destination"));
        }
        Command::Service {
            action,
            keep_display,
        } => {
            let socket = args
                .socket
                .clone()
                .unwrap_or_else(lumi_service::default_control_path);
            if lumi_service::launcher::probe(&socket)?.is_none() {
                println!("Panel service is not running.");
                return Ok(if action == "status" {
                    std::process::ExitCode::FAILURE
                } else {
                    std::process::ExitCode::SUCCESS
                });
            }
            if action == "status" {
                let status = request(&args, "status", json!({}))?;
                println!(
                    "{}\nState: {}",
                    text(&status, "info"),
                    text(&status, "state")
                );
                if !text(&status, "error").is_empty() {
                    println!("Last error: {}", text(&status, "error"));
                }
            } else {
                if *keep_display {
                    let identity = request(&args, "ping", json!({}))?;
                    if !identity["capabilities"].as_array().is_some_and(|items| {
                        items.iter().any(|item| item == "shutdown_keep_display")
                    }) {
                        return Err(
                            "This owner cannot preserve the display on shutdown; upgrade it first."
                                .into(),
                        );
                    }
                }
                request(&args, "shutdown", json!({"power_off": !keep_display}))?;
                println!("Finishing any active transfer and stopping the service…");
                let deadline = std::time::Instant::now() + Duration::from_secs(300);
                while socket.exists() {
                    if std::time::Instant::now() >= deadline {
                        return Err(
                            "Service is still stopping; an active transfer may still be finishing."
                                .into(),
                        );
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                println!("Service stopped.");
            }
        }
    }
    Ok(std::process::ExitCode::SUCCESS)
}

fn native_installation(
    args: &Args,
) -> Result<lumi_setup::install::Installation<install_runtime::Native>> {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let paths = lumi_setup::install::Paths::in_home(&home()?, data.as_deref());
    let runtime = install_runtime::Native {
        paths: paths.clone(),
        executable: std::env::current_exe()?,
        socket: args
            .socket
            .clone()
            .unwrap_or_else(lumi_service::default_control_path),
    };
    Ok(lumi_setup::install::Installation { paths, runtime })
}

fn upload_video(
    args: &Args,
    source: &std::path::Path,
    name: Option<&str>,
    rotation: u16,
    transcode: bool,
    play: bool,
) -> Result<()> {
    let source = source.canonicalize()?;
    let prepared = if transcode {
        let owner = request(args, "connect", json!({}))?;
        let dimension = |key: &str| -> Result<u16> {
            owner[key]
                .as_u64()
                .and_then(|value| u16::try_from(value).ok())
                .ok_or_else(|| format!("Invalid owner {key}.").into())
        };
        eprintln!("Preparing video…");
        Some(lumi_media::prepare::video(
            &lumi_media::cache::ConversionCache::new(home()?.join(".cache/lumi/conversions/v1")),
            &source,
            dimension("width")?,
            dimension("height")?,
            rotation,
        )?)
    } else {
        None
    };
    let path = prepared
        .as_ref()
        .map_or(source.as_path(), lumi_media::cache::Lease::path);
    let result = request(
        args,
        "upload",
        json!({"path":path,"mode":"video","name":name,
        "rotate":if transcode {0} else {rotation},"play":play}),
    )?;
    println!("Stored -> {}", text(&result, "destination"));
    Ok(())
}

fn performance_report(result: &Value, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(result)?);
        return Ok(());
    }
    if result["benchmark"].is_object() {
        let sample = &result["benchmark"];
        println!("Synthetic Face benchmark (no hardware I/O)");
        println!(
            "Face: {}; {} ticks; {} sample readings",
            text(sample, "face_id"),
            sample["frames"],
            if sample["changing"] == true {
                "changing"
            } else {
                "static"
            }
        );
    } else {
        println!("Lumi owner performance (since service start)");
    }
    let process = &result["process"];
    println!(
        "Elapsed: {:.3}s; CPU: {:.3}s ({:.2}% of one core on average)",
        result["elapsed_s"].as_f64().unwrap_or(0.0),
        process["cpu_s"].as_f64().unwrap_or(0.0),
        process["cpu_percent"].as_f64().unwrap_or(0.0)
    );
    for (key, label, missing) in [
        ("rss_bytes", "RSS", "RSS: unavailable"),
        (
            "peak_rss_bytes",
            "Peak RSS (process image)",
            "Peak RSS: unavailable",
        ),
    ] {
        if let Some(bytes) = process[key].as_f64() {
            println!("{label}: {:.2} MiB", bytes / 1_048_576.0);
        } else {
            println!("{missing}");
        }
    }
    println!(
        "{:<39} {:>7} {:>10} {:>10} {:>9}",
        "Stage", "Calls", "Mean ms", "Max ms", "Failures"
    );
    if let Some(stages) = result["stages"].as_object() {
        for (name, stage) in stages {
            println!(
                "{name:<39} {:>7} {:>10.3} {:>10.3} {:>9}",
                stage["count"].as_u64().unwrap_or(0),
                stage["mean_ms"].as_f64().unwrap_or(0.0),
                stage["max_ms"].as_f64().unwrap_or(0.0),
                stage["failures"].as_u64().unwrap_or(0)
            );
        }
    }
    if let Some(counters) = result["counters"].as_object() {
        for (name, value) in counters {
            println!("{name}: {value}");
        }
    }
    Ok(())
}

fn face(args: &Args, action: &FaceAction) -> Result<()> {
    let library = library()?;
    match action {
        FaceAction::List => {
            let catalog = library.catalog();
            for (id, face) in catalog.faces {
                println!("{id:<30} {}", text(face.as_value(), "name"));
            }
            for error in catalog.errors {
                eprintln!("{error}");
            }
        }
        FaceAction::Import { path } => {
            let id = if path.extension().is_some_and(|ext| ext == "lumiface") {
                library.import_bundle(path)?
            } else {
                library.import_json(path)?
            };
            println!("{id}");
        }
        FaceAction::Duplicate { id, name } => {
            let options = selected_options(id, &FaceOptions::default(), false)?;
            println!(
                "{}",
                library.duplicate_with_options(id, name.as_deref(), Some(&options))?
            );
        }
        FaceAction::Export { id, path, options } => {
            let options = selected_options(id, options, false)?;
            if path.extension().is_some_and(|ext| ext == "lumiface") {
                library.export_bundle_with_options(id, path, Some(&options))?;
            } else {
                library.export_json_with_options(id, path, Some(&options))?;
            }
            println!("Face exported: {}", path.display());
        }
        FaceAction::Apply { .. } | FaceAction::Reset { .. } | FaceAction::Defaults => {
            let (id, flags, reset) = match action {
                FaceAction::Apply { id, options } => (id.as_str(), options, false),
                FaceAction::Reset { id } => (id.as_str(), &FaceOptions::default(), true),
                _ => ("builtin:default-performance", &FaceOptions::default(), true),
            };
            let options = selected_options(id, flags, reset)?;
            let result = request(args, "apply_face", json!({"face_id":id,"options":options}))?;
            println!(
                "{}",
                if result["state"] == "ready" {
                    "Face sent to panel."
                } else {
                    "Face saved; the service will restore it when a panel connects."
                }
            );
        }
    }
    Ok(())
}

fn daemon(args: &Args, idle_image: Option<&PathBuf>, idle_rotate: u16) -> Result<()> {
    let defaults = match args.size.as_str() {
        "3.5\"" => (320, 480),
        "5\"" => (480, 800),
        "8.8\"" => (480, 1920),
        _ => (480, 480),
    };
    let (width, height) = match (args.width, args.height) {
        (Some(width), Some(height)) => (width, height),
        _ => defaults,
    };
    if width == 0 || height == 0 || usize::from(width) * usize::from(height) > 480 * 1920 {
        return Err("Invalid panel dimensions.".into());
    }
    let root = home()?.join(".config/lumi");
    let port = args.port.clone();
    let reset = args.reset;
    let factory = move |level| {
        lumi_device::connect_configured(
            (port != "AUTO").then_some(port.as_str()),
            width,
            height,
            level,
            reset,
        )
        .map_err(io::Error::other)
    };
    let owner = OwnerSession::new(
        factory,
        SessionResources {
            state: StateStore::new(&root),
            overlay: OverlayStore::new(root.join("overlay.json"))?,
            library: library()?,
            media_dir: home()?.join(".local/share/lumi/media"),
            layout_dir: root.join("overlays"),
            idle_image: idle_image
                .map(|path| {
                    path.to_str()
                        .map(|path| (path.to_owned(), idle_rotate))
                        .ok_or("Idle image path must be valid UTF-8.")
                })
                .transpose()?,
        },
        HubRuntime::from_hub(lumi_sensors::hub::default_hub())?,
        &args.size,
        (width, height),
    );
    let sensors = owner.sensor_handle();
    let recorder = lumi_service::performance::Recorder::new()?;
    let owner = recorder.wrap(owner);
    let stop = Arc::new(AtomicBool::new(false));
    let term = signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&stop))?;
    let interrupt = signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&stop))?;
    let result = lumi_service::server::run_with_stop(
        args.socket
            .clone()
            .unwrap_or_else(lumi_service::default_control_path),
        concat!(env!("CARGO_PKG_VERSION"), "-rust"),
        owner,
        move |params| {
            lumi_service::wire_metrics_from_handle(Some(&sensors), &Value::Object(params.clone()))
                .map_err(|error| error.to_string())
        },
        move || recorder.snapshot(),
        &stop,
    );
    signal_hook::low_level::unregister(term);
    signal_hook::low_level::unregister(interrupt);
    result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_ranges_and_preserves_core_command_spellings() {
        assert!(
            Args::try_parse_from([
                "lumi",
                "uninstall",
                "--purge",
                "--keep-udev",
                "--keep-linger"
            ])
            .is_ok()
        );
        assert!(
            Args::try_parse_from(["lumi", "uninstall", "--keep-linger", "--disable-linger"])
                .is_err()
        );
        assert!(Args::try_parse_from(["lumi", "benchmark", "--static", "--frames", "1"]).is_ok());
        assert!(Args::try_parse_from(["lumi", "benchmark", "--frames", "1001"]).is_err());
        assert!(
            Args::try_parse_from([
                "lumi",
                "video",
                "test.mp4",
                "--no-transcode",
                "--no-play",
                "--rotate",
                "90"
            ])
            .is_ok()
        );
        assert!(Args::try_parse_from(["lumi", "gif", "test.gif", "--rotate", "45"]).is_err());
        assert!(
            Args::try_parse_from([
                "lumi",
                "overlay",
                "--preset",
                "clock",
                "--transfer-mode",
                "conservative",
                "--off"
            ])
            .is_ok()
        );
        assert!(Args::try_parse_from(["lumi", "install", "--no-daemon"]).is_ok());
        assert!(Args::try_parse_from(["lumi", "install", "--no-daemon", "--daemon"]).is_err());
        assert!(Args::try_parse_from(["lumi", "rollback"]).is_ok());
        assert!(Args::try_parse_from(["lumi", "cleanup", "--keep", "101"]).is_err());
        assert!(Args::try_parse_from(["lumi", "brightness", "101"]).is_err());
        assert!(Args::try_parse_from(["lumi", "image", "file.png", "--rotate", "45"]).is_err());
        for command in [
            ["lumi", "play-img", "photo.jpg"],
            ["lumi", "service", "status"],
            ["lumi", "face", "list"],
        ] {
            assert!(Args::try_parse_from(command).is_ok());
        }
    }
}
