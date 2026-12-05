//! Legacy analog, arc, and history widgets. Pixel rasterization remains under
//! qualification against the reference; portable Face validation stays strict.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use super::{RenderMetrics, Sample, Surface, pair_i32, parse_color, rect_i32};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

pub(super) fn external_image(
    surface: &mut Surface,
    widget: &Value,
    cache: &mut BTreeMap<String, image::RgbaImage>,
) -> Result<(), super::RenderError> {
    let path = widget["path"]
        .as_str()
        .ok_or_else(|| super::invalid("Image has no local path."))?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|error| super::invalid(error.to_string()))?;
    let metadata = file
        .metadata()
        .map_err(|error| super::invalid(error.to_string()))?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
        return Err(super::invalid(
            "Image exceeds its byte limit or is not a regular file.",
        ));
    }
    let key = format!(
        "external:{path}:{}:{}:{}:{}:{}:{}:{}:{}",
        widget["size"],
        widget["sha256"],
        metadata.mtime(),
        metadata.mtime_nsec(),
        metadata.len(),
        metadata.ino(),
        metadata.dev(),
        widget["alpha_composite"]
    );
    if !cache.contains_key(&key) {
        let mut bytes = Vec::new();
        file.take(16 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| super::invalid(error.to_string()))?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Err(super::invalid("Image exceeds its byte limit."));
        }
        if let Some(expected) = widget["sha256"].as_str().filter(|hash| !hash.is_empty())
            && format!("{:x}", Sha256::digest(&bytes)) != expected
        {
            return Err(super::invalid("Image checksum changed."));
        }
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|error| super::invalid(error.to_string()))?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        let mut image = reader
            .decode()
            .map_err(|error| super::invalid(error.to_string()))?
            .to_rgba8();
        if u64::from(image.width()) * u64::from(image.height()) > 4 * 1024 * 1024 {
            return Err(super::invalid("Image exceeds its pixel limit."));
        }
        image = resize_external(image, widget)?;
        while !cache.is_empty()
            && (cache.len() >= 4
                || cache
                    .values()
                    .map(|image| image.as_raw().len())
                    .sum::<usize>()
                    + image.as_raw().len()
                    > 16 * 1024 * 1024)
        {
            cache.pop_first();
        }
        cache.insert(key.clone(), image);
    }
    let image = cache
        .get(&key)
        .ok_or_else(|| super::invalid("Image cache invariant failed."))?;
    let (x, y) = pair_i32(
        &widget["pos"],
        (surface.width as i32 / 2, surface.height as i32 / 2),
    );
    let (x, y) = if widget["anchor"] == "nw" {
        (x, y)
    } else {
        (x - image.width() as i32 / 2, y - image.height() as i32 / 2)
    };
    for (px, py, pixel) in image.enumerate_pixels() {
        let mut color = pixel.0;
        if widget["alpha_composite"] != true {
            for channel in &mut color {
                *channel = (u16::from(*channel) * u16::from(pixel[3]) / 255) as u8;
            }
        }
        surface.blend(x + px as i32, y + py as i32, color);
    }
    Ok(())
}

fn resize_external(
    image: image::RgbaImage,
    widget: &Value,
) -> Result<image::RgbaImage, super::RenderError> {
    if widget["size"].is_null() {
        return Ok(image);
    }
    let size = widget["size"]
        .as_array()
        .filter(|items| items.len() == 2)
        .ok_or_else(|| super::invalid("Invalid image size."))?;
    let width = size[0]
        .as_u64()
        .filter(|value| (1..=4096).contains(value))
        .ok_or_else(|| super::invalid("Invalid image width."))?;
    let height = size[1]
        .as_u64()
        .filter(|value| (1..=4096).contains(value))
        .ok_or_else(|| super::invalid("Invalid image height."))?;
    if width * height > 4 * 1024 * 1024 {
        return Err(super::invalid("Image exceeds its pixel limit."));
    }
    Ok(image::imageops::resize(
        &image,
        width as u32,
        height as u32,
        image::imageops::FilterType::CatmullRom,
    ))
}

pub(crate) fn gradient_pixel(index: i32, extent: i32) -> [u8; 4] {
    if extent <= 1 {
        [183, 198, 166, 255]
    } else {
        gradient(f64::from(index) / f64::from(extent - 1))
    }
}

pub(crate) fn gradient(position: f64) -> [u8; 4] {
    let stops = [
        (0.0, [111, 216, 255]),
        (0.1667, [92, 143, 255]),
        (0.3333, [122, 99, 255]),
        (0.5, [213, 91, 255]),
        (0.6667, [255, 108, 180]),
        (0.8333, [255, 139, 122]),
        (1.0, [255, 180, 76]),
    ];
    let position = position.clamp(0.0, 1.0);
    let index = stops
        .windows(2)
        .position(|pair| position <= pair[1].0)
        .unwrap_or(5);
    let (start, a) = stops[index];
    let (end, b) = stops[index + 1];
    let fraction = (position - start) / (end - start);
    let mut result = [0, 0, 0, 255];
    for ch in 0..3 {
        result[ch] = (f64::from(a[ch]) + (f64::from(b[ch]) - f64::from(a[ch])) * fraction)
            .clamp(0.0, 255.0) as u8;
    }
    result
}

fn number(widget: &Value, key: &str, default: f64) -> f64 {
    widget[key]
        .as_f64()
        .filter(|value| value.is_finite())
        .unwrap_or(default)
        .clamp(-10_000.0, 10_000.0)
}
fn color(widget: &Value, key: &str, default: &str, alpha: u8) -> [u8; 4] {
    parse_color(widget[key].as_str().unwrap_or(default), alpha)
}
fn sample<'a>(widget: &Value, metrics: &'a RenderMetrics) -> Option<&'a Sample> {
    widget["data"]
        .as_str()
        .and_then(|key| metrics.samples.get(key))
        .or_else(|| {
            widget["fallback"]
                .as_str()
                .and_then(|key| metrics.samples.get(key))
        })
}
fn rate(widget: &Value, metrics: &RenderMetrics) -> f64 {
    widget["value"]
        .as_f64()
        .or_else(|| sample(widget, metrics).map(|sample| sample.rate))
        .unwrap_or(0.0)
        .clamp(0.0, 1.0)
}
fn line(surface: &mut Surface, a: (f64, f64), b: (f64, f64), width: f64, color: [u8; 4]) {
    let width = width.clamp(1.0, 480.0);
    let radius = width / 2.0;
    let left = ((a.0.min(b.0) - radius).floor() as i32).max(0);
    let right = ((a.0.max(b.0) + radius).ceil() as i32).min(surface.width as i32 - 1);
    let top = ((a.1.min(b.1) - radius).floor() as i32).max(0);
    let bottom = ((a.1.max(b.1) + radius).ceil() as i32).min(surface.height as i32 - 1);
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let length = dx * dx + dy * dy;
    for y in top..=bottom {
        for x in left..=right {
            let t = if length == 0.0 {
                0.0
            } else {
                ((f64::from(x) - a.0) * dx + (f64::from(y) - a.1) * dy) / length
            }
            .clamp(0.0, 1.0);
            let ex = f64::from(x) - (a.0 + t * dx);
            let ey = f64::from(y) - (a.1 + t * dy);
            if ex * ex + ey * ey <= radius * radius {
                surface.blend(x, y, color);
            }
        }
    }
}
fn ellipse(surface: &mut Surface, center: (f64, f64), radius: f64, color: [u8; 4]) {
    let radius = radius.clamp(0.0, 10_000.0);
    for y in ((center.1 - radius) as i32).max(0)
        ..=((center.1 + radius) as i32).min(surface.height as i32 - 1)
    {
        for x in ((center.0 - radius) as i32).max(0)
            ..=((center.0 + radius) as i32).min(surface.width as i32 - 1)
        {
            if (f64::from(x) - center.0).powi(2) + (f64::from(y) - center.1).powi(2)
                <= radius * radius
            {
                surface.blend(x, y, color);
            }
        }
    }
}
fn point(center: (f64, f64), radius: f64, angle: f64) -> (f64, f64) {
    let angle = angle.to_radians();
    (
        center.0 + radius * angle.cos(),
        center.1 + radius * angle.sin(),
    )
}

pub(super) fn analog(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    let (x, y) = pair_i32(
        &widget["center"],
        (surface.width as i32 / 2, surface.height as i32 / 2),
    );
    let center = (f64::from(x), f64::from(y));
    let radius = number(widget, "radius", f64::from(surface.width) / 2.0 - 20.0).max(0.0);
    if !widget["face"].is_null() && widget["face"] != false {
        let face = &widget["face"];
        let fill = if face.is_object() {
            color(
                face,
                "color",
                "#0C0E16",
                number(face, "alpha", 120.0).clamp(0.0, 255.0) as u8,
            )
        } else {
            parse_color(face.as_str().unwrap_or("#0C0E16"), 120)
        };
        ellipse(surface, center, radius, fill);
    }
    for index in 0..12 {
        let major = index % 3 == 0;
        let angle = -90.0 + f64::from(index) * 30.0;
        line(
            surface,
            point(center, radius - if major { 10.0 } else { 6.0 }, angle),
            point(center, radius, angle),
            if major { 2.0 } else { 1.0 },
            color(widget, "tick", "#8A8A96", 220),
        );
    }
    let width = number(widget, "hand_width", 4.0).max(1.0);
    for (key, length, width, ink) in [
        (
            "clock.hour",
            0.55,
            width,
            color(widget, "hand", "#F0F4FA", 255),
        ),
        (
            "clock.minute",
            0.78,
            (width - 1.0).max(2.0),
            color(widget, "hand", "#F0F4FA", 255),
        ),
        (
            "clock.second",
            0.85,
            2.0,
            color(widget, "second", "#FF6CB4", 255),
        ),
    ] {
        if key == "clock.second" && widget["show_second"] == false {
            continue;
        }
        if let Some(sample) = metrics
            .samples
            .get(key)
            .filter(|sample| sample.rate.is_finite())
        {
            line(
                surface,
                center,
                point(center, radius * length, -90.0 + sample.rate * 360.0),
                width,
                ink,
            );
        }
    }
    ellipse(surface, center, 3.0, color(widget, "hand", "#F0F4FA", 255));
}

pub(super) fn arc(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    let (x, y) = pair_i32(
        &widget["center"],
        (surface.width as i32 / 2, surface.height as i32 / 2),
    );
    let center = (f64::from(x), f64::from(y));
    let radius = number(widget, "radius", f64::from(surface.width) / 3.0).max(0.0);
    let width = number(widget, "width", 8.0).clamp(1.0, 480.0);
    let mut stroke = |start: f64, span: f64, gradient_fill: bool, ink: [u8; 4]| {
        if span <= 0.0 {
            return;
        }
        let count = (span as usize).clamp(8, 3600);
        for index in 0..count {
            line(
                surface,
                point(center, radius, start + span * index as f64 / count as f64),
                point(
                    center,
                    radius,
                    start + span * (index + 1) as f64 / count as f64,
                ),
                width,
                if gradient_fill {
                    gradient(index as f64 / (count - 1) as f64)
                } else {
                    ink
                },
            );
        }
    };
    if let Some(background) = widget["bg"].as_str() {
        stroke(0.0, 360.0, false, parse_color(background, 255));
    }
    stroke(
        number(widget, "start", -90.0),
        number(widget, "sweep", 360.0) * rate(widget, metrics),
        widget["fg"].is_null() || widget["fg"] == "gradient",
        color(widget, "fg", "#D55BFF", 255),
    );
}

pub(super) fn spark(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    let Some(sample) = sample(widget, metrics) else {
        return;
    };
    let history: Vec<_> = sample
        .history
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .take(512)
        .collect();
    if history.len() < 2 {
        return;
    }
    let [x, y, w, h] = rect_i32(&widget["rect"], [0, 0, surface.width as i32, 40]);
    let low = widget["min"]
        .as_f64()
        .unwrap_or_else(|| history.iter().copied().fold(f64::INFINITY, f64::min));
    let mut high = widget["max"]
        .as_f64()
        .unwrap_or_else(|| history.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    if high <= low {
        high = low + 1.0;
    }
    let points: Vec<_> = history
        .iter()
        .enumerate()
        .map(|(index, value)| {
            (
                f64::from(x) + f64::from(w) * index as f64 / (history.len() - 1) as f64,
                f64::from(y + h) - (value.clamp(low, high) - low) / (high - low) * f64::from(h),
            )
        })
        .collect();
    if let Some(fill) = widget["fill"].as_str() {
        // Fill each bounded column down to the baseline, then draw the line.
        let ink = parse_color(fill, 90);
        for (index, pair) in points.windows(2).enumerate() {
            let left = (pair[0].0.ceil() as i32).max(0);
            let right = ((pair[1].0.floor() as i32) - i32::from(index + 2 < points.len()))
                .min(surface.width as i32 - 1);
            for px in left..=right {
                let fraction =
                    (f64::from(px) - pair[0].0) / (pair[1].0 - pair[0].0).max(f64::EPSILON);
                let py = pair[0].1 + (pair[1].1 - pair[0].1) * fraction;
                for py in (py as i32).max(0)..=(y + h).min(surface.height as i32 - 1) {
                    surface.blend(px, py, ink);
                }
            }
        }
    }
    let ink = color(widget, "fg", "#D55BFF", 255);
    let width = number(widget, "width", 2.0).clamp(1.0, 480.0);
    for pair in points.windows(2) {
        line(surface, pair[0], pair[1], width, ink);
    }
    ellipse(surface, *points.last().unwrap(), width, ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompiledFace, FaceRenderer, RenderAssets};
    use serde_json::json;

    fn pixel(surface: &Surface, x: usize, y: usize) -> &[u8] {
        &surface.pixels
            [(y * surface.width as usize + x) * 4..(y * surface.width as usize + x) * 4 + 4]
    }

    #[test]
    fn brand_gradient_pixels_match_captured_reference_ramps() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/brand-gradients.json")).unwrap();
        for case in cases {
            let extent = case["extent"].as_i64().unwrap() as i32;
            for (index, expected) in case["pixels"].as_array().unwrap().iter().enumerate() {
                let actual = gradient_pixel(index as i32, extent);
                for channel in 0..3 {
                    assert_eq!(
                        u64::from(actual[channel]),
                        expected[channel].as_u64().unwrap(),
                        "extent {extent} pixel {index}"
                    );
                }
            }
        }
    }

    #[test]
    fn analog_hands_follow_clock_rates_and_second_visibility() {
        let mut metrics = RenderMetrics::default();
        for (key, rate) in [
            ("clock.hour", 0.0),
            ("clock.minute", 0.25),
            ("clock.second", 0.5),
        ] {
            metrics.samples.insert(
                key.into(),
                Sample {
                    rate,
                    ..Sample::default()
                },
            );
        }
        let mut surface = Surface::new(64, 64).unwrap();
        let mut widget = json!({"center":[32,32],"radius":25,"show_second":false});
        analog(&mut surface, &widget, &metrics);
        assert!(pixel(&surface, 32, 20)[0] > 230);
        assert!(pixel(&surface, 50, 32)[0] > 230);
        assert_ne!(pixel(&surface, 32, 50)[0], 255);
        widget["show_second"] = json!(true);
        let mut surface = Surface::new(64, 64).unwrap();
        analog(&mut surface, &widget, &metrics);
        assert_eq!(pixel(&surface, 32, 50)[0], 255);
    }

    #[test]
    fn arc_and_spark_use_progress_and_history_with_optional_tracks() {
        let mut surface = Surface::new(64, 64).unwrap();
        arc(
            &mut surface,
            &json!({"center":[32,32],"radius":20,"width":2,"value":0.25,"fg":"#FF0000"}),
            &RenderMetrics::default(),
        );
        assert_eq!(pixel(&surface, 32, 12), [255, 0, 0, 255]);
        assert_eq!(pixel(&surface, 12, 32)[3], 0);
        let mut metrics = RenderMetrics::default();
        metrics.samples.insert(
            "test".into(),
            Sample {
                history: vec![0.0, 1.0, 0.0],
                ..Sample::default()
            },
        );
        let mut surface = Surface::new(64, 64).unwrap();
        spark(
            &mut surface,
            &json!({"data":"test","rect":[8,8,32,16],"fg":"#00FF00","fill":"#0000FF"}),
            &metrics,
        );
        assert_eq!(pixel(&surface, 24, 8), [0, 255, 0, 255]);
        assert_eq!(pixel(&surface, 24, 20)[3], 90);
    }

    #[test]
    fn local_images_keep_native_size_alpha_modes_and_checksum_guards() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tile.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 100, 50, 128]))
            .save(&path)
            .unwrap();
        let mut widget = json!({"type":"image","path":path,"pos":[0,0],"anchor":"nw","alpha_composite":true,"required":true});
        let mut cache = BTreeMap::new();
        let mut surface = Surface::new(32, 32).unwrap();
        external_image(&mut surface, &widget, &mut cache).unwrap();
        assert_eq!(pixel(&surface, 0, 0)[3], 128);
        assert_eq!(pixel(&surface, 2, 0)[3], 0);
        widget["alpha_composite"] = json!(false);
        let mut surface = Surface::new(32, 32).unwrap();
        external_image(&mut surface, &widget, &mut cache).unwrap();
        assert_eq!(pixel(&surface, 0, 0)[3], 64);
        widget["sha256"] = json!("wrong");
        assert!(external_image(&mut surface, &widget, &mut cache).is_err());
        widget["required"] = json!(false);
        let face = CompiledFace {
            id: "test".into(),
            label: "test".into(),
            strict: true,
            interval_seconds: 1.0,
            widgets: vec![widget],
        };
        let assets = RenderAssets {
            assets: BTreeMap::new(),
            default_font: Vec::new(),
        };
        assert!(
            FaceRenderer::default()
                .render(&face, &RenderMetrics::default(), &assets, 32, 32)
                .is_ok()
        );
    }
}
