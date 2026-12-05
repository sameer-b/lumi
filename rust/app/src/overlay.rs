//! Legacy overlay CLI, including local inspection without a service owner.
use crate::Result;
use clap::Args;
use lumi_settings::overlay::OverlayStore;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

#[allow(clippy::struct_excessive_bools)] // Preserve the independent legacy CLI flags and their precedence.
#[derive(Args, Debug)]
pub struct Options {
    #[arg(long)]
    on: bool,
    #[arg(long)]
    off: bool,
    #[arg(long)]
    list: bool,
    #[arg(long)]
    layout: Option<String>,
    #[arg(long)]
    preset: Option<String>,
    #[arg(long, value_parser = ["auto", "conservative"])]
    transfer_mode: Option<String>,
    #[arg(long)]
    metrics: bool,
    #[arg(long)]
    sample: Option<String>,
    #[arg(long)]
    show: bool,
    #[arg(long)]
    bg: Option<PathBuf>,
}

pub fn run(
    args: &Options,
    directory: &Path,
    mut request: impl FnMut(&str, Value) -> Result<Value>,
) -> Result<ExitCode> {
    let store = OverlayStore::new(directory.join("overlay.json"))?;
    if args.list {
        let config = store.read()?.value;
        let catalog = lumi_renderer::layouts::catalog(&directory.join("overlays"));
        for (id, spec) in catalog.specs.iter().chain(std::iter::once((
            &"sensors".to_owned(),
            &json!({"label":"Configurable sensors"}),
        ))) {
            println!(
                "{id:<12} {}{}",
                spec["label"].as_str().unwrap_or(id),
                if config["layout"] == *id { " *" } else { "" }
            );
        }
    } else if args.metrics || args.sample.is_some() {
        let mut hub = lumi_sensors::hub::default_hub();
        hub.discover(0.0);
        hub.poll_due(0.0);
        let samples = hub.discover(0.0);
        if let Some(key) = &args.sample {
            let Some(sample) = samples.get(key) else {
                println!("unknown metric: {key:?} (try: lumi overlay --metrics)");
                return Ok(ExitCode::from(2));
            };
            print_sample(key, sample);
        } else {
            for (key, sample) in samples {
                print_sample(&key, &sample);
            }
        }
    } else if args.show {
        println!("{}", serde_json::to_string_pretty(&store.read()?.value)?);
    } else {
        if let Some(mode) = &args.transfer_mode {
            store.set_transfer_mode(mode)?;
        }
        if let Some(layout) = args.layout.as_ref().or(args.preset.as_ref()) {
            if matches!(layout.as_str(), "face" | "sensors")
                || lumi_renderer::layouts::catalog(&directory.join("overlays"))
                    .specs
                    .contains_key(layout)
            {
                store.set_layout(layout)?;
            } else {
                eprintln!("overlay: unknown layout {layout:?}; ignoring.");
            }
        }
        if let Some(path) = &args.bg {
            request("show_image", json!({"path":std::fs::canonicalize(path)?}))?;
        }
        let status = request("configure_overlay", json!({"enabled":!args.off}))?;
        println!(
            "{}",
            if args.off {
                "Overlay disabled."
            } else {
                "Overlay enabled in the background service."
            }
        );
        if status["state"] != "ready" {
            println!("Settings saved; they will apply when the panel is available.");
        }
    }
    Ok(ExitCode::SUCCESS)
}
fn print_sample(key: &str, sample: &lumi_sensors::Sample) {
    println!(
        "{key}: {}",
        sample
            .text
            .clone()
            .unwrap_or_else(|| format!("{}{}", sample.value, sample.unit))
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        options: Options,
    }
    #[test]
    fn inspection_never_contacts_owner_and_changes_preserve_unrelated_settings() {
        let root = tempfile::tempdir().unwrap();
        let store = OverlayStore::new(root.path().join("overlay.json")).unwrap();
        let original = store.read().unwrap().value;
        for flags in [
            vec!["test", "--show"],
            vec!["test", "--list"],
            vec!["test", "--sample", "missing.no.such.metric"],
        ] {
            let options = Cli::parse_from(flags).options;
            let code = run(&options, root.path(), |_, _| {
                panic!("inspection contacted owner")
            })
            .unwrap();
            assert_eq!(
                code,
                if options.sample.is_some() {
                    ExitCode::from(2)
                } else {
                    ExitCode::SUCCESS
                }
            );
        }
        assert_eq!(store.read().unwrap().value, original);
        let options = Cli::parse_from([
            "test",
            "--preset",
            "clock",
            "--transfer-mode",
            "conservative",
            "--off",
        ])
        .options;
        let mut calls = Vec::new();
        let code = run(&options, root.path(), |operation, params| {
            calls.push((operation.to_owned(), params));
            Ok(json!({"state":"disconnected"}))
        })
        .unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(
            calls,
            vec![("configure_overlay".into(), json!({"enabled":false}))]
        );
        let result = store.read().unwrap().value;
        assert_eq!(result["layout"], "clock");
        assert_eq!(result["transfer_mode"], "conservative");
        assert_eq!(result["stats"], original["stats"]);
        assert_eq!(result["face_options"], original["face_options"]);
    }
}
