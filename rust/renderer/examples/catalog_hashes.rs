//! Deterministic offline render hashes with a pinned embedded default font.
use lumi_face_core::{font_catalog, library::FaceLibrary};
use lumi_renderer::{FaceRenderer, RenderAssets, RenderMetrics, Sample};
use sha2::{Digest, Sha256};
use std::error::Error;
use std::io;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let builtin = PathBuf::from(args.next().ok_or_else(|| {
        io::Error::other("Pass built-in Face directory and scratch asset directory")
    })?);
    let scratch = PathBuf::from(
        args.next()
            .ok_or_else(|| io::Error::other("Pass a scratch asset directory"))?,
    );
    let library = FaceLibrary::new(builtin, &scratch);
    let mut metrics = RenderMetrics::default();
    for (key, value, unit, rate) in [
        ("cpu.freq", 4250.0, "MHz", 0.0),
        ("cpu.temp", 55.0, "°C", 0.55),
        ("gpu.temp", 60.0, "°C", 0.6),
        ("cpu.load", 42.0, "%", 0.42),
        ("mem.load", 36.0, "%", 0.36),
        ("mem.used", 12.5, "GB", 0.36),
    ] {
        metrics.samples.insert(
            key.into(),
            Sample {
                value: Some(value),
                unit: unit.into(),
                rate,
                ..Sample::default()
            },
        );
    }
    for (key, text) in [("clock.time", "14:35"), ("clock.date", "Nov 29")] {
        metrics.samples.insert(
            key.into(),
            Sample {
                text: Some(text.into()),
                ..Sample::default()
            },
        );
    }
    let catalog = library.catalog();
    if !catalog.errors.is_empty() {
        return Err(io::Error::other(catalog.errors.join("; ")).into());
    }
    let mut renderer = FaceRenderer::default();
    for (id, document) in catalog.faces {
        let assets = RenderAssets {
            assets: library.render_assets(&document)?,
            default_font: font_catalog::bytes("inter")
                .ok_or("Embedded Inter missing")?
                .to_vec(),
        };
        let pixels = renderer.render(&document.compile(None)?, &metrics, &assets, 480, 480)?;
        println!("{id} {:x}", Sha256::digest(pixels));
    }
    Ok(())
}
