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
        super::image_dimensions(&bytes)?;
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
            .into_rgba8();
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
    let (x, y) = super::image_origin(
        widget,
        [image.width(), image.height()],
        [surface.width, surface.height],
    );
    for (px, py, pixel) in image.enumerate_pixels() {
        let mut color = pixel.0;
        if widget["alpha_composite"] != true {
            for channel in &mut color {
                *channel = ((u32::from(*channel) * u32::from(pixel[3]) + 127) / 255) as u8;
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
    let size = super::image_size(widget, image.dimensions())?;
    lumi_resample::rgba_image(image, size).map_err(|error| super::invalid(error.to_string()))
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
    super::drawing::lines(surface, &[a, b], width.clamp(1.0, 480.0) as i32, color);
}
fn ellipse(surface: &mut Surface, center: (f64, f64), radius: f64, color: [u8; 4]) {
    super::drawing::ellipse(
        surface,
        [
            center.0 - radius,
            center.1 - radius,
            center.0 + radius,
            center.1 + radius,
        ],
        None,
        color,
    );
}
// Primitives overwrite a transparent widget layer; only the finished widget
// uses source-over. Blending every individual tick or stroke changes overlaps.
fn layer(
    surface: &mut Surface,
    widget: &Value,
    metrics: &RenderMetrics,
    paint: fn(&mut Surface, &Value, &RenderMetrics),
) {
    let Ok(mut tile) = Surface::new(surface.width, surface.height) else {
        return;
    };
    paint(&mut tile, widget, metrics);
    for (destination, source) in surface
        .pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(tile.pixels.as_chunks::<4>().0)
    {
        super::composite_pixel(destination, *source);
    }
}
pub(super) fn analog(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    layer(surface, widget, metrics, analog_layer);
}
pub(super) fn arc(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    layer(surface, widget, metrics, arc_layer);
}
pub(super) fn spark(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    layer(surface, widget, metrics, spark_layer);
}
fn point(center: (f64, f64), radius: f64, angle: f64) -> (f64, f64) {
    let angle = angle.to_radians();
    (
        center.0 + radius * angle.cos(),
        center.1 + radius * angle.sin(),
    )
}

fn analog_layer(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    let (x, y) = pair_i32(
        &widget["center"],
        (surface.width as i32 / 2, surface.height as i32 / 2),
    );
    let center = (f64::from(x), f64::from(y));
    let radius = f64::from(number(widget, "radius", f64::from(surface.width / 2) - 20.0) as i32);
    if match &widget["face"] {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|v| v != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    } {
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
    let width = f64::from(number(widget, "hand_width", 4.0) as i32);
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

fn arc_layer(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    let (x, y) = pair_i32(
        &widget["center"],
        (surface.width as i32 / 2, surface.height as i32 / 2),
    );
    let center = (f64::from(x), f64::from(y));
    let radius = f64::from(number(widget, "radius", f64::from(surface.width / 3)) as i32);
    let width = number(widget, "width", 8.0).clamp(1.0, 480.0) as i32;
    let mut stroke = |start: f64, span: f64, ink: [u8; 4]| {
        if span <= 0.0 {
            return;
        }
        let count = (span as usize).clamp(8, 2047);
        let points: Vec<_> = (0..=count)
            .map(|i| point(center, radius, start + span * i as f64 / count as f64))
            .collect();
        super::drawing::curved_lines(surface, &points, width, ink);
    };
    if let Some(bg) = widget["bg"].as_str() {
        stroke(0.0, 360.0, parse_color(bg, 255));
    }
    let start = number(widget, "start", -90.0);
    let span = number(widget, "sweep", 360.0) * rate(widget, metrics);
    if widget["fg"].is_null() || widget["fg"] == "gradient" {
        let count = (span.abs() as usize).clamp(8, 2047);
        for i in 0..count {
            stroke(
                start + span * i as f64 / count as f64,
                span / count as f64,
                gradient_pixel(i as i32, count as i32),
            );
        }
    } else {
        stroke(start, span, color(widget, "fg", "#D55BFF", 255));
    }
}

fn spark_layer(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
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
        let mut polygon: Vec<_> = points.iter().map(|(x, y)| (*x as i32, *y as i32)).collect();
        polygon.extend([(x + w, y + h), (x, y + h)]);
        super::drawing::polygon(surface, &polygon, parse_color(fill, 90));
    }
    let ink = color(widget, "fg", "#D55BFF", 255);
    let width = number(widget, "width", 2.0).clamp(0.0, 480.0) as i32;
    super::drawing::curved_lines(surface, &points, width, ink);
    ellipse(surface, *points.last().unwrap(), f64::from(width), ink);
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
    fn complete_widgets_match_768_independent_reference_layers() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/legacy-widget-cases.json")).unwrap();
        for (index, case) in cases.iter().enumerate() {
            let mut metrics = RenderMetrics::default();
            for (i, key) in ["clock.hour", "clock.minute", "clock.second"]
                .iter()
                .enumerate()
            {
                metrics.samples.insert(
                    (*key).into(),
                    Sample {
                        rate: case["rates"][i].as_f64().unwrap(),
                        ..Sample::default()
                    },
                );
            }
            metrics.samples.insert(
                "test".into(),
                Sample {
                    history: case["history"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_f64().unwrap())
                        .collect(),
                    ..Sample::default()
                },
            );
            let face = CompiledFace {
                id: "capture".into(),
                label: "Capture".into(),
                strict: true,
                interval_seconds: 1.0,
                widgets: vec![
                    json!({"type":"plate","rect":[0,0,64,64],"radius":0,"color":"#1E2832","alpha":case["background_alpha"]}),
                    case["widget"].clone(),
                ],
            };
            let assets = RenderAssets {
                assets: BTreeMap::new(),
                default_font: Vec::new(),
            };
            let pixels = FaceRenderer::default()
                .render(&face, &metrics, &assets, 64, 64)
                .unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(pixels)),
                case["sha256"].as_str().unwrap(),
                "case {index}: {}",
                case["widget"]
            );
        }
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
        // The reference's width-two butt join leaves the exact peak to the fill.
        assert_eq!(pixel(&surface, 24, 8), [0, 0, 255, 90]);
        assert_eq!(pixel(&surface, 24, 9), [0, 255, 0, 255]);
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
