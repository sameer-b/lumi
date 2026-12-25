//! Exercise real portal requests only under an explicitly isolated session bus.
#[path = "../src/file_picker.rs"]
mod file_picker;
use file_picker::{Kind, Picker, Request};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os("LUMI_PICKER_PRIVATE_BUS").as_deref() != Some(std::ffi::OsStr::new("1"))
        || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none()
        || std::env::var_os("DISPLAY").is_some()
        || std::env::var_os("WAYLAND_DISPLAY").is_some()
    {
        return Err("Use a private test bus with DISPLAY/WAYLAND_DISPLAY unset; this never opens a real desktop picker.".into());
    }
    let expected = PathBuf::from(
        std::env::var_os("LUMI_PICKER_EXPECTED").ok_or("Set the public fixture path")?,
    );
    let output = PathBuf::from(std::env::args_os().nth(1).ok_or("Pass a new result file")?);
    let mut results = Vec::new();
    let mut picker = Picker::default();
    for kind in [Kind::OpenFace, Kind::SaveFace, Kind::Image, Kind::Video] {
        picker.request(
            Request {
                kind,
                initial: "face.lumiface".into(),
            },
            Arc::new(|| {}),
        )?;
        let end = Instant::now() + Duration::from_secs(10);
        let selected = loop {
            if let Some(result) = picker.poll() {
                break result?.ok_or("Private portal cancelled unexpectedly")?;
            }
            if Instant::now() >= end {
                return Err("Private portal request timed out".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        if selected != expected {
            return Err("Selected URI did not round-trip to the expected Unicode path".into());
        }
        results.push(serde_json::json!({"kind":format!("{kind:?}"),"selected":selected}));
    }
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    serde_json::to_writer_pretty(
        file,
        &serde_json::json!({"schema_version":1,"isolated_portal":true,"results":results}),
    )?;
    println!("Four real native portal requests passed; no owner or panel was opened.");
    Ok(())
}
