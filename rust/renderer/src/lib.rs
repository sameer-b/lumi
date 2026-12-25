//! Rust renderer using the stable application's system font engines.
//!
//! Surfaces use straight RGBA and source-over composition, matching Lumi's
//! transparent widget layers before conversion to the panel overlay mask.
//!
//! Integer casts operate on validated widget ranges and panel dimensions
//! capped at 480 pixels; glyph conversions are bounded by the 8–96 size range.
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use native_text::Font;

pub mod clock_schedule;
mod drawing;
#[cfg(test)]
mod image_reference;
pub mod layouts;
pub mod legacy;
pub mod live;
mod native_text;
pub mod refresh;
mod rounded;
pub mod samples;
#[cfg(test)]
mod text_reference;
use image::{ImageReader, Limits};
use lumi_face_core::compile::CompiledFace;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub enum RenderError {
    Invalid(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}
impl std::error::Error for RenderError {}

#[derive(Debug, Clone, Default)]
pub struct RenderMetrics {
    pub samples: BTreeMap<String, Sample>,
}

impl From<&BTreeMap<String, lumi_sensors::Sample>> for RenderMetrics {
    fn from(samples: &BTreeMap<String, lumi_sensors::Sample>) -> Self {
        Self {
            samples: samples
                .iter()
                .map(|(key, sample)| {
                    (
                        key.clone(),
                        Sample {
                            text: sample.text.clone(),
                            history: sample.history.iter().copied().collect(),
                            value: sample.value.is_finite().then_some(sample.value),
                            unit: sample.unit.clone(),
                            rate: sample.rate,
                        },
                    )
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Sample {
    pub text: Option<String>,
    pub value: Option<f64>,
    pub unit: String,
    pub rate: f64,
    pub history: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct RenderAssets {
    /// Bundled Face font/image blobs indexed by their asset IDs.
    pub assets: BTreeMap<String, Vec<u8>>,
    /// Runtime default font bytes used when a Face keeps its `face` font choice.
    pub default_font: Vec<u8>,
}

impl RenderAssets {
    /// Build the render asset set with Lumi's current system-font preference order.
    ///
    /// # Errors
    /// Returns an error only if the fallback bundled font cannot be loaded.
    pub fn with_system_default(assets: BTreeMap<String, Vec<u8>>) -> Result<Self, RenderError> {
        Ok(Self {
            assets,
            default_font: system_default_font()?,
        })
    }
}

/// Load the same preferred fallback font files used by Lumi's current Python renderer.
/// Falls back to bundled Inter if the system has none of the preferred fonts.
///
/// # Errors
/// Returns an error if the bundled fallback font is unavailable or invalid.
pub fn system_default_font() -> Result<Vec<u8>, RenderError> {
    let mut directories = vec![
        PathBuf::from("/usr/share/fonts/TTF"),
        PathBuf::from("/usr/share/fonts/truetype/dejavu"),
        PathBuf::from("/usr/share/fonts/dejavu"),
        PathBuf::from("/usr/share/fonts/truetype/liberation"),
        PathBuf::from("/usr/share/fonts/liberation"),
        PathBuf::from("/usr/share/fonts"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        directories.push(PathBuf::from(&home).join(".local/share/fonts"));
        directories.push(PathBuf::from(home).join(".fonts"));
    }
    for name in [
        "FantasqueSansMNerdFontMono-Bold.ttf",
        "DejaVuSansMono-Bold.ttf",
        "DejaVuSans-Bold.ttf",
    ] {
        for directory in &directories {
            let path = directory.join(name);
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
                continue;
            }
            let Ok(bytes) = fs::read(path) else { continue };
            if Font::new(bytes.as_slice(), false).is_ok() {
                return Ok(bytes);
            }
        }
    }
    Ok(lumi_face_core::font_catalog::bytes("inter")
        .ok_or_else(|| invalid("Bundled fallback font is missing."))?
        .to_vec())
}

/// Reusable renderer with small bounded font and resized-image caches.
#[derive(Default)]
pub struct FaceRenderer {
    text_cache: TextCache,
    fonts: BTreeMap<String, Font>,
    images: BTreeMap<String, image::RgbaImage>,
}

impl FaceRenderer {
    /// Read bounded cache occupancy and cumulative text-tile reuse counters.
    #[must_use]
    pub fn cache_info(&self) -> Value {
        serde_json::json!({"entries":self.text_cache.tiles.len(),"bytes":self.text_cache.bytes,
            "max_entries":128,"max_bytes":16 * 1024 * 1024,
            "hits":self.text_cache.hits,"misses":self.text_cache.misses,"evictions":self.text_cache.evictions,
            "font_entries":self.fonts.len(),"image_entries":self.images.len()})
    }

    /// Render one Face while retaining validated font and image decodes between frames.
    ///
    /// # Errors
    /// Returns an error for missing/corrupt fonts or images and unsupported render data.
    pub fn render(
        &mut self,
        face: &CompiledFace,
        metrics: &RenderMetrics,
        assets: &RenderAssets,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, RenderError> {
        if !(32..=480).contains(&width) || !(32..=480).contains(&height) {
            return Err(invalid(
                "Render dimensions must be between 32 and 480 pixels.",
            ));
        }
        let mut surface = Surface::new(width, height)?;
        for widget in &face.widgets {
            let result = match widget["type"].as_str().unwrap_or_default() {
                "text" => render_text(
                    &mut surface,
                    widget,
                    metrics,
                    assets,
                    &mut self.fonts,
                    &mut self.text_cache,
                ),
                "plate" => {
                    render_plate(&mut surface, widget);
                    Ok(())
                }
                "bar" => {
                    render_bar(&mut surface, widget, metrics);
                    Ok(())
                }
                "analog" => {
                    legacy::analog(&mut surface, widget, metrics);
                    Ok(())
                }
                "arc" => {
                    legacy::arc(&mut surface, widget, metrics);
                    Ok(())
                }
                "spark" => {
                    legacy::spark(&mut surface, widget, metrics);
                    Ok(())
                }
                "image" => render_image(&mut surface, widget, assets, &mut self.images),
                _ => Err(invalid("Compiled Face contains an unsupported widget.")),
            };
            if let Err(error) = result
                && face.strict
            {
                return Err(error);
            }
        }
        Ok(surface.into_straight_rgba())
    }
}

/// Render one compiled Face to a transparent, straight-alpha RGBA panel buffer.
///
/// # Errors
/// Returns an error for missing/corrupt fonts or images and unsupported render data.
pub fn render(
    face: &CompiledFace,
    metrics: &RenderMetrics,
    assets: &RenderAssets,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, RenderError> {
    FaceRenderer::default().render(face, metrics, assets, width, height)
}

/// Render a Face and encode its color and visibility buffers for the panel protocol.
///
/// # Errors
/// Returns an error if rendering fails or the pixel buffer exceeds protocol limits.
pub fn render_overlay(
    face: &CompiledFace,
    metrics: &RenderMetrics,
    assets: &RenderAssets,
    width: u32,
    height: u32,
) -> Result<lumi_protocol::EncodedOverlay, RenderError> {
    let rgba = render(face, metrics, assets, width, height)?;
    lumi_protocol::encode_overlay(&rgba, width, height, 65_000)
        .map_err(|error| invalid(error.to_string()))
}

struct Surface {
    width: u32,
    height: u32,
    pixels: Vec<u8>, // straight RGBA, preserving translucent source colors
}

impl Surface {
    fn new(width: u32, height: u32) -> Result<Self, RenderError> {
        let length = usize::try_from(u64::from(width) * u64::from(height) * 4)
            .map_err(|_| invalid("Panel allocation exceeds the renderer's limit."))?;
        Ok(Self {
            width,
            height,
            pixels: vec![0; length],
        })
    }

    fn blend(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || color[3] == 0 {
            return;
        }
        let offset = (y as usize * self.width as usize + x as usize) * 4;
        composite_pixel(&mut self.pixels[offset..offset + 4], color);
    }

    fn fill_round_rect(
        &mut self,
        rect: [i32; 4],
        radius: i32,
        color: [u8; 4],
        border: Option<([u8; 4], i32)>,
    ) {
        let [x, y, width, height] = rect;
        if width <= 0 || height <= 0 {
            return;
        }
        let border_width = border.map_or(0, |(_, thickness)| thickness.max(0));
        if let Some((outline, thickness)) = border
            && (2..=480).contains(&thickness)
            && width <= 8192
            && height <= 8192
        {
            let Ok(mut tile) = Surface::new(self.width, self.height) else {
                return;
            };
            drawing::rounded_rectangle(&mut tile, rect, radius, color, outline, thickness);
            for (destination, source) in self
                .pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(tile.pixels.as_chunks::<4>().0)
            {
                composite_pixel(destination, *source);
            }
            return;
        }

        if width == 1 && height == 1 && border_width == 1 {
            if let Some((paint, _)) = border {
                self.blend(x, y, paint);
            }
            return;
        }
        let outer = rounded::RoundedRect::new(width, height, radius);
        let inner = rounded::RoundedRect::new(
            width - border_width * 2,
            height - border_width * 2,
            (radius - border_width).max(0),
        );
        for py in y.max(0)..y.saturating_add(height).min(self.height as i32) {
            let Some((left, right)) = outer.span(py - y) else {
                continue;
            };
            let inner_span = inner.span(py - y - border_width).map(|(left, right)| {
                (
                    x.saturating_add(border_width).saturating_add(left),
                    x.saturating_add(border_width).saturating_add(right),
                )
            });
            for px in
                x.saturating_add(left).max(0)..=x.saturating_add(right).min(self.width as i32 - 1)
            {
                let paint = match border {
                    Some((border_color, _))
                        if border_width > 0
                            && (if border_width == 1 {
                                outer.border_one(px - x, py - y)
                            } else {
                                None
                            })
                            .unwrap_or_else(|| {
                                !inner_span.is_some_and(|(left, right)| px >= left && px <= right)
                            }) =>
                    {
                        border_color
                    }
                    _ => color,
                };
                self.blend(px, py, paint);
            }
        }
    }

    fn into_straight_rgba(self) -> Vec<u8> {
        self.pixels
    }
}

// Match the stable renderer's seven-bit fixed-point source-over rounding.
// Retaining straight colors avoids irrecoverable 8-bit premultiplication loss.
fn composite_pixel(destination: &mut [u8], source: [u8; 4]) {
    if source[3] == 0 {
        return;
    }
    if source[3] == 255 {
        destination.copy_from_slice(&source);
        return;
    }
    let alpha = u32::from(source[3]);
    let output_alpha = alpha * 255 + u32::from(destination[3]) * (255 - alpha);
    let source_weight = alpha * 255 * 255 * 128 / output_alpha;
    let destination_weight = 255 * 128 - source_weight;
    for channel in 0..3 {
        let value = u32::from(source[channel]) * source_weight
            + u32::from(destination[channel]) * destination_weight
            + (128 << 7);
        destination[channel] = (((value >> 8) + value) >> 15) as u8;
    }
    let value = output_alpha + 128;
    destination[3] = (((value >> 8) + value) >> 8) as u8;
}

#[derive(Default)]
struct TextCache {
    hits: u64,
    misses: u64,
    evictions: u64,
    scratch: Option<TextScratch>,
    clock: u64,
    tiles: BTreeMap<String, TextTile>,
    bytes: usize,
}
struct TextTile {
    used: u64,
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}
struct TextScratch {
    surface: Surface,
    dirty: [usize; 4],
}
impl TextCache {
    fn paint_tile(
        &mut self,
        width: u32,
        height: u32,
        paint: impl FnOnce(&mut Surface) -> Result<[i32; 4], RenderError>,
    ) -> Result<TextTile, RenderError> {
        if self.scratch.as_ref().is_none_or(|scratch| {
            scratch.surface.width != width || scratch.surface.height != height
        }) {
            self.scratch = Some(TextScratch {
                surface: Surface::new(width, height)?,
                dirty: [0; 4],
            });
        }
        let scratch = self
            .scratch
            .as_mut()
            .ok_or_else(|| invalid("Text scratch initialization invariant failed."))?;
        let [left, top, right, bottom] = scratch.dirty;
        for row in top..bottom {
            let start = (row * width as usize + left) * 4;
            scratch.surface.pixels[start..start + (right - left) * 4].fill(0);
        }
        let bounds = match paint(&mut scratch.surface) {
            Ok(bounds) => bounds,
            Err(error) => {
                scratch.surface.pixels.fill(0);
                scratch.dirty = [0; 4];
                return Err(error);
            }
        };
        let [left, top, right, bottom] = bounds;
        let left = left.clamp(0, width as i32) as usize;
        let top = top.clamp(0, height as i32) as usize;
        let right = right.clamp(left as i32, width as i32) as usize;
        let bottom = bottom.clamp(top as i32, height as i32) as usize;
        scratch.dirty = [left, top, right, bottom];
        let (tile_width, tile_height) = (right - left, bottom - top);
        let mut pixels = Vec::with_capacity(tile_width * tile_height * 4);
        for row in top..bottom {
            let start = (row * width as usize + left) * 4;
            pixels.extend_from_slice(&scratch.surface.pixels[start..start + tile_width * 4]);
        }
        Ok(TextTile {
            used: self.clock,
            left,
            top,
            width: tile_width,
            height: tile_height,
            pixels,
        })
    }
}

fn render_text(
    surface: &mut Surface,
    widget: &Value,
    metrics: &RenderMetrics,
    assets: &RenderAssets,
    cache: &mut BTreeMap<String, Font>,
    text_cache: &mut TextCache,
) -> Result<(), RenderError> {
    let text = text_for(widget, metrics);
    if text.chars().count() > 4096 {
        return Err(invalid("Overlay text exceeds 4096 characters."));
    }
    let (font_key, font_data) = font_bytes(widget, assets)?;
    text_cache.clock = text_cache.clock.wrapping_add(1);
    if text_cache.clock == 0 {
        text_cache.tiles.clear();
        text_cache.bytes = 0;
    }
    let identity = serde_json::to_vec(&serde_json::json!([
        widget,
        text,
        font_key,
        surface.width,
        surface.height
    ]))
    .map_err(|error| invalid(error.to_string()))?;
    let key = format!("{:x}", Sha256::digest(identity));
    if text_cache.tiles.contains_key(&key) {
        text_cache.hits = text_cache.hits.saturating_add(1);
    } else {
        text_cache.misses = text_cache.misses.saturating_add(1);
        let tile = text_cache.paint_tile(surface.width, surface.height, |layer| {
            render_text_layer(layer, widget, &text, cache, &font_key, font_data)
        })?;
        let cost = tile.pixels.len();
        while !text_cache.tiles.is_empty()
            && (text_cache.tiles.len() >= 128 || text_cache.bytes + cost > 16 * 1024 * 1024)
        {
            let oldest = text_cache
                .tiles
                .iter()
                .min_by_key(|(_, tile)| tile.used)
                .map(|(key, _)| key.clone())
                .ok_or_else(|| invalid("Text cache eviction invariant failed."))?;
            if let Some(tile) = text_cache.tiles.remove(&oldest) {
                text_cache.evictions = text_cache.evictions.saturating_add(1);
                text_cache.bytes -= tile.pixels.len();
            }
        }
        text_cache.bytes += cost;
        text_cache.tiles.insert(key.clone(), tile);
    }

    let tile = text_cache
        .tiles
        .get_mut(&key)
        .ok_or_else(|| invalid("Text tile cache invariant failed."))?;
    tile.used = text_cache.clock;
    for row in 0..tile.height {
        for col in 0..tile.width {
            let source = (row * tile.width + col) * 4;
            let destination = ((tile.top + row) * surface.width as usize + tile.left + col) * 4;
            composite_pixel(
                &mut surface.pixels[destination..destination + 4],
                tile.pixels[source..source + 4]
                    .try_into()
                    .map_err(|_| invalid("Text tile invariant failed."))?,
            );
        }
    }
    Ok(())
}
fn render_text_layer(
    surface: &mut Surface,
    widget: &Value,
    text: &str,
    cache: &mut BTreeMap<String, Font>,
    key: &str,
    font_data: &[u8],
) -> Result<[i32; 4], RenderError> {
    let mut size = widget["size"]
        .as_f64()
        .unwrap_or(f64::from(surface.width * 12 / 100))
        .clamp(8.0, 480.0) as f32;
    if !cache.contains_key(key) {
        let font = Font::new(font_data, widget["font_asset"]["style"] == "Regular")?;
        if cache.len() >= 8 {
            cache.pop_first();
        }
        cache.insert(key.to_owned(), font);
    }
    let font = cache
        .get_mut(key)
        .ok_or_else(|| invalid("Font cache invariant failed."))?;
    let text_color = parse_color(widget["color"].as_str().unwrap_or("#F0F4FA"), 255);
    if widget["clock_format"] == "12h" {
        size = fit_clock(font, text, size)?;
    }
    let metrics = text_metrics(font, text, size)?;
    let (anchor_x, anchor_y) = pair_i32(
        &widget["pos"],
        (surface.width as i32 / 2, surface.height as i32 / 2),
    );
    let anchor = widget["anchor"].as_str().unwrap_or("center");
    let (ink_x, ink_y) = anchor_origin(anchor_x, anchor_y, metrics.width, metrics.height, anchor);
    let default_plate = serde_json::Map::new();
    let plate = widget["plate"]
        .as_object()
        .or_else(|| (widget["plate"].as_bool() == Some(true)).then_some(&default_plate));
    let mut bounds = [surface.width as i32, surface.height as i32, 0, 0];
    if let Some(plate) = plate {
        let padding = plate
            .get("pad")
            .map_or((metrics.height * 0.42).max(6.0) as i32, |value| {
                coordinate(value, 6)
            });
        let radius = plate
            .get("radius")
            .map_or((metrics.height / 2.0).max(10.0) as i32, |value| {
                coordinate(value, 10)
            });
        let border_width = plate
            .get("border_width")
            .map_or(0, |value| coordinate(value, 0));
        let background = parse_color(
            plate
                .get("color")
                .and_then(Value::as_str)
                .unwrap_or("#0C0E16"),
            plate
                .get("alpha")
                .and_then(Value::as_u64)
                .unwrap_or(195)
                .min(255) as u8,
        );
        let border = (border_width > 0).then(|| {
            (
                parse_color(
                    plate
                        .get("border_color")
                        .and_then(Value::as_str)
                        .unwrap_or("#FFFFFF"),
                    255,
                ),
                border_width,
            )
        });
        let extra = if border.is_some() { border_width } else { 0 };
        let rectangle = rounded_bounds(
            [
                ink_x - (padding + extra) as f32,
                ink_y - (padding + extra) as f32,
                ink_x + metrics.width + (padding + extra) as f32,
                ink_y + metrics.height + (padding + extra) as f32,
            ],
            radius,
        );
        bounds = [
            bounds[0].min(rectangle[0]),
            bounds[1].min(rectangle[1]),
            bounds[2].max(rectangle[0].saturating_add(rectangle[2])),
            bounds[3].max(rectangle[1].saturating_add(rectangle[3])),
        ];
        // The reference's thick rectangle edges may extend beyond a thin
        // shape's nominal box. Retain/clear those pixels in the cached tile.
        if border_width > 1 {
            bounds = [
                bounds[0].saturating_sub(border_width),
                bounds[1].saturating_sub(border_width),
                bounds[2].saturating_add(border_width),
                bounds[3].saturating_add(border_width),
            ];
        }
        surface.fill_round_rect(rectangle, radius, background, border);
    }
    let text_bounds = draw_text(surface, font, text, size, ink_x, ink_y, text_color)?;
    Ok([
        bounds[0].min(text_bounds[0]),
        bounds[1].min(text_bounds[1]),
        bounds[2].max(text_bounds[2]),
        bounds[3].max(text_bounds[3]),
    ])
}

fn rounded_bounds(bounds: [f32; 4], radius: i32) -> [i32; 4] {
    let [left, top, right, bottom] = bounds;
    let rounded = bounds.map(f32::round_ties_even);
    let mut diameter = (right - left)
        .min(bottom - top)
        .min(radius.max(0).saturating_mul(2) as f32);
    let full_x = diameter >= rounded[2] - rounded[0] - 1.0;
    if full_x {
        diameter = rounded[2] - rounded[0];
    }
    let full_y = diameter >= rounded[3] - rounded[1] - 1.0;
    if full_y {
        diameter = rounded[3] - rounded[1];
    }
    // Pillow delegates rectangles and fully joined ellipses using the original
    // fractional coordinates; only separate rounded corners use rounded bounds.
    let [left, top, right, bottom] = if diameter == 0.0 || (full_x && full_y) {
        bounds.map(|v| v as i32)
    } else {
        rounded.map(|v| v as i32)
    };
    [left, top, right - left + 1, bottom - top + 1]
}

fn fit_clock(font: &mut Font, text: &str, mut size: f32) -> Result<f32, RenderError> {
    let reference = font.raster("23:59", size as u32)?;
    let mut left = reference.width;
    let mut right = 0;
    for (i, alpha) in reference.pixels.iter().enumerate() {
        if *alpha > 0 {
            left = left.min(i % reference.width);
            right = right.max(i % reference.width + 1);
        }
    }
    let width_limit = if right > left {
        (right - left) as f32
    } else {
        reference.width as f32
    };
    let text_width = text_metrics(font, text, size)?.width;
    if text_width > width_limit {
        size = (size * width_limit / text_width).floor().max(8.0);
        loop {
            if text_metrics(font, text, size)?.width <= width_limit || size <= 8.0 {
                break;
            }
            size -= 1.0;
        }
    }
    Ok(size)
}

struct TextMetrics {
    width: f32,
    height: f32,
}
fn text_metrics(font: &mut Font, text: &str, size: f32) -> Result<TextMetrics, RenderError> {
    let mask = font.raster(text, size as u32)?;
    Ok(TextMetrics {
        width: mask.width as f32,
        height: mask.height as f32,
    })
}
fn draw_text(
    surface: &mut Surface,
    font: &mut Font,
    text: &str,
    size: f32,
    ink_x: f32,
    ink_y: f32,
    color: [u8; 4],
) -> Result<[i32; 4], RenderError> {
    let mask = font.raster(text, size as u32)?;
    let ink_x = (ink_x - mask.offset[0] as f32) as i32 + mask.offset[0];
    let ink_y = (ink_y - mask.offset[1] as f32) as i32 + mask.offset[1];
    for row in 0..mask.height {
        for column in 0..mask.width {
            let alpha = mask.pixels[row * mask.width + column];
            let (x, y) = (ink_x + column as i32, ink_y + row as i32);
            if x < 0 || y < 0 || x >= surface.width as i32 || y >= surface.height as i32 {
                continue;
            }
            let offset = (y as usize * surface.width as usize + x as usize) * 4;
            native_text::paint_pixel(&mut surface.pixels[offset..offset + 4], color, alpha);
        }
    }
    Ok([
        ink_x,
        ink_y,
        ink_x.saturating_add(mask.width as i32),
        ink_y.saturating_add(mask.height as i32),
    ])
}

fn anchor_origin(x: i32, y: i32, width: f32, height: f32, anchor: &str) -> (f32, f32) {
    let (dx, dy) = match anchor {
        "n" => (width / 2.0, 0.0),
        "s" => (width / 2.0, height),
        "e" => (width, height / 2.0),
        "w" => (0.0, height / 2.0),
        "nw" => (0.0, 0.0),
        "ne" => (width, 0.0),
        "sw" => (0.0, height),
        "se" => (width, height),
        _ => (width / 2.0, height / 2.0),
    };
    (x as f32 - dx, y as f32 - dy)
}

fn font_bytes<'a>(
    widget: &Value,
    assets: &'a RenderAssets,
) -> Result<(String, &'a [u8]), RenderError> {
    let descriptor = widget.get("font_asset");
    if let Some(id) = descriptor
        .and_then(|value| value.get("builtin"))
        .and_then(Value::as_str)
    {
        let bytes = lumi_face_core::font_catalog::bytes(id)
            .ok_or_else(|| invalid("Selected bundled font is missing."))?;
        return Ok((
            font_cache_key(&format!("builtin:{id}"), bytes, descriptor),
            bytes,
        ));
    }
    if let Some(name) = descriptor
        .and_then(|value| value.get("asset"))
        .and_then(Value::as_str)
    {
        let bytes = assets
            .assets
            .get(name)
            .ok_or_else(|| invalid("A bundled font is missing from the render asset set."))?;
        return Ok((
            font_cache_key(&format!("asset:{name}"), bytes, descriptor),
            bytes,
        ));
    }
    Ok((
        font_cache_key("default", &assets.default_font, None),
        &assets.default_font,
    ))
}

fn font_cache_key(name: &str, bytes: &[u8], descriptor: Option<&Value>) -> String {
    let style = descriptor
        .and_then(|value| value.get("style"))
        .and_then(Value::as_str)
        .unwrap_or("file-default");
    format!(
        "{name}:{}:{style}",
        format_args!("{:x}", Sha256::digest(bytes))
    )
}

fn text_for(widget: &Value, metrics: &RenderMetrics) -> String {
    if let Some(text) = widget.get("text").and_then(Value::as_str) {
        return text.to_owned();
    }
    let Some(role) = widget.get("data").and_then(Value::as_str) else {
        return widget["placeholder"].as_str().unwrap_or("--").to_owned();
    };
    let sample = metrics.samples.get(role).or_else(|| {
        widget
            .get("fallback")
            .and_then(Value::as_str)
            .and_then(|fallback| metrics.samples.get(fallback))
    });
    let Some(sample) = sample else {
        return widget["placeholder"].as_str().unwrap_or("--").to_owned();
    };
    if let Some(mut text) = sample.text.clone() {
        if role == "clock.time"
            && widget["clock_format"] == "12h"
            && let Some((hour, minute)) = text
                .split_once(':')
                .and_then(|(h, m)| Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?)))
            && hour < 24
            && minute < 60
        {
            let display_hour = match hour % 12 {
                0 => 12,
                value => value,
            };
            text = format!(
                "{display_hour}:{minute:02} {}",
                if hour < 12 { "AM" } else { "PM" }
            );
        }
        return text;
    }
    let Some(mut value) = sample.value else {
        return widget["placeholder"].as_str().unwrap_or("--").to_owned();
    };
    let mut unit = sample.unit.clone();
    let target = widget.get("unit").and_then(Value::as_str).unwrap_or("");
    if matches!(target, "MHz" | "GHz") && matches!(unit.as_str(), "MHz" | "GHz") && target != unit {
        value = if target == "GHz" {
            value / 1000.0
        } else {
            value * 1000.0
        };
        target.clone_into(&mut unit);
    }
    format_value(
        widget
            .get("format")
            .and_then(Value::as_str)
            .unwrap_or("{value:.0f}{unit}"),
        value,
        &unit,
        sample.rate,
    )
}

fn format_value(pattern: &str, value: f64, unit: &str, rate: f64) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut output = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '{' && chars.get(index + 1) == Some(&'{') {
            output.push('{');
            index += 2;
            continue;
        }
        if chars[index] == '}' && chars.get(index + 1) == Some(&'}') {
            output.push('}');
            index += 2;
            continue;
        }
        if chars[index] == '{' {
            let Some(relative_end) = chars[index + 1..].iter().position(|ch| *ch == '}') else {
                output.push_str(&chars[index..].iter().collect::<String>());
                break;
            };
            let end = index + 1 + relative_end;
            let field: String = chars[index + 1..end].iter().collect();
            let (name, spec) = field.split_once(':').unwrap_or((&field, ""));
            let rendered = match name {
                "unit" => unit.to_owned(),
                "rate" => format_number(rate, spec),
                "value" => format_number(value, spec),
                _ => String::new(),
            };
            output.push_str(&rendered);
            index = end + 1;
        } else {
            output.push(chars[index]);
            index += 1;
        }
    }
    output
}

fn format_number(value: f64, spec: &str) -> String {
    let precision = match spec {
        ".0f" => 0,
        ".1f" => 1,
        ".2f" => 2,
        ".3f" => 3,
        _ => return value.to_string(),
    };
    format!("{value:.precision$}")
}

fn render_plate(surface: &mut Surface, widget: &Value) {
    let rect = rect_i32(
        &widget["rect"],
        [0, 0, surface.width as i32, surface.height as i32],
    );
    let radius = widget.get("radius").and_then(Value::as_i64).unwrap_or(0) as i32;
    let color = parse_color(
        widget["color"].as_str().unwrap_or("#0C0E16"),
        widget
            .get("alpha")
            .and_then(Value::as_u64)
            .unwrap_or(195)
            .min(255) as u8,
    );
    let [x, y, width, height] = rect;
    surface.fill_round_rect(
        [x, y, width.saturating_add(1), height.saturating_add(1)],
        radius,
        color,
        None,
    );
}

fn render_bar(surface: &mut Surface, widget: &Value, metrics: &RenderMetrics) {
    let [x, y, width, height] = rect_i32(&widget["rect"], [0, 0, 0, 0]);
    if width <= 0 || height <= 0 {
        return;
    }
    let rate = widget
        .get("value")
        .and_then(Value::as_f64)
        .or_else(|| {
            widget
                .get("data")
                .and_then(Value::as_str)
                .and_then(|role| metrics.samples.get(role))
                .or_else(|| {
                    widget
                        .get("fallback")
                        .and_then(Value::as_str)
                        .and_then(|role| metrics.samples.get(role))
                })
                .map(|sample| sample.rate)
        })
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let radius = widget
        .get("radius")
        .and_then(Value::as_i64)
        .unwrap_or_else(|| i64::from((width.min(height) / 2).max(2))) as i32;
    if let Some(background) = widget.get("bg").and_then(Value::as_str) {
        surface.fill_round_rect(
            [x, y, width.saturating_add(1), height.saturating_add(1)],
            radius,
            parse_color(background, 255),
            None,
        );
    }
    if rate <= 0.0 {
        return;
    }
    let fill_width = ((width as f64 * rate) as i32).max(1);
    let vertical = widget["vertical"].as_bool().unwrap_or(false);
    let fill_height = ((height as f64 * rate) as i32).max(1);
    let foreground = parse_color(
        widget
            .get("fg")
            .and_then(Value::as_str)
            .unwrap_or("#D55BFF"),
        255,
    );
    let outer = rounded::RoundedRect::new(width, height, radius);
    let top = if vertical {
        y + height - fill_height
    } else {
        y
    };
    let right = if vertical { x + width } else { x + fill_width };
    for py in top.max(0)..y.saturating_add(height).min(surface.height as i32) {
        let Some((left, edge)) = outer.span(py - y) else {
            continue;
        };
        let end = right
            .min(surface.width as i32)
            .min(x.saturating_add(edge).saturating_add(1));
        for px in x.saturating_add(left).max(0)..end {
            let color = if widget["fg"] == "gradient" {
                legacy::gradient_pixel(
                    if vertical { py - y } else { px - x },
                    if vertical { height } else { width },
                )
            } else {
                foreground
            };
            surface.blend(px, py, color);
        }
    }
}

fn render_image(
    surface: &mut Surface,
    widget: &Value,
    assets: &RenderAssets,
    cache: &mut BTreeMap<String, image::RgbaImage>,
) -> Result<(), RenderError> {
    if widget.get("asset").is_none() {
        let result = legacy::external_image(surface, widget, cache);
        return if widget["required"] == true {
            result
        } else {
            Ok(())
        };
    }
    let name = widget
        .get("asset")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("Image widget has no asset reference."))?;
    let bytes = assets
        .assets
        .get(name)
        .ok_or_else(|| invalid("Image asset is missing from the render asset set."))?;
    let natural = image_dimensions(bytes)?;
    let [width, height] = image_size(widget, natural)?;
    let (x, y) = image_origin(widget, [width, height], [surface.width, surface.height]);
    let left = (-x).clamp(0, width as i32) as u32;
    let top = (-y).clamp(0, height as i32) as u32;
    let right = (surface.width as i32 - x).clamp(left as i32, width as i32) as u32;
    let bottom = (surface.height as i32 - y).clamp(top as i32, height as i32) as u32;
    let region = [left, top, right - left, bottom - top];
    let cache_key = format!(
        "asset:{:x}:{width}x{height}:{region:?}",
        Sha256::digest(bytes)
    );
    if !cache.contains_key(&cache_key) {
        let mut limits = Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(64 * 1024 * 1024);
        let image = lumi_image::decode_for_render(Cursor::new(bytes), limits)
            .map_err(|error| invalid(error.to_string()))?
            .into_rgba8();
        if u64::from(image.width()) * u64::from(image.height()) > 4 * 1024 * 1024 {
            return Err(invalid("Image dimensions exceed four million pixels."));
        }
        let sampled = if [width, height] == [image.width(), image.height()]
            && region == [0, 0, width, height]
        {
            image
        } else {
            lumi_resample::rgba_region(&image, [width, height], region)
                .map_err(|error| invalid(error.to_string()))?
        };
        while !cache.is_empty()
            && (cache.len() >= 4
                || cache
                    .values()
                    .map(|image| image.as_raw().len())
                    .sum::<usize>()
                    + sampled.as_raw().len()
                    > 16 * 1024 * 1024)
        {
            cache.pop_first();
        }
        cache.insert(cache_key.clone(), sampled);
    }
    let sampled = cache
        .get(&cache_key)
        .ok_or_else(|| invalid("Image cache invariant failed."))?;
    for (ix, iy, pixel) in sampled.enumerate_pixels() {
        surface.blend(
            x + left as i32 + ix as i32,
            y + top as i32 + iy as i32,
            pixel.0,
        );
    }
    Ok(())
}

fn image_dimensions(bytes: &[u8]) -> Result<(u32, u32), RenderError> {
    let size = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| invalid(error.to_string()))?
        .into_dimensions()
        .map_err(|error| invalid(error.to_string()))?;
    if size.0 == 0
        || size.1 == 0
        || size.0 > 4096
        || size.1 > 4096
        || u64::from(size.0) * u64::from(size.1) > 4 * 1024 * 1024
    {
        return Err(invalid("Image dimensions exceed the renderer limit."));
    }
    Ok(size)
}

fn image_origin(widget: &Value, size: [u32; 2], panel: [u32; 2]) -> (i32, i32) {
    let pos = widget["pos"].as_array().filter(|values| values.len() >= 2);
    let axis = |index: usize| {
        pos.and_then(|values| values[index].as_f64())
            .unwrap_or(f64::from(panel[index] / 2))
            .clamp(-16_384.0, 16_384.0)
    };
    let (x, y) = (axis(0), axis(1));
    if widget["anchor"] == "nw" {
        (x as i32, y as i32)
    } else {
        (
            (x - f64::from(size[0] / 2)) as i32,
            (y - f64::from(size[1] / 2)) as i32,
        )
    }
}

fn image_size(widget: &Value, natural: (u32, u32)) -> Result<[u32; 2], RenderError> {
    let value = &widget["size"];
    let absent = match value {
        Value::Null | Value::Bool(false) => true,
        Value::Number(value) => value.as_f64() == Some(0.0),
        Value::Array(value) => value.is_empty(),
        Value::String(value) => value.is_empty(),
        Value::Object(value) => value.is_empty(),
        Value::Bool(true) => false,
    };
    let size = if absent {
        [natural.0, natural.1]
    } else {
        let values = value
            .as_array()
            .filter(|values| values.len() == 2)
            .ok_or_else(|| invalid("Invalid image size."))?;
        let axis = |value: &Value| {
            value
                .as_f64()
                .filter(|value| value.is_finite() && (1.0..4097.0).contains(value))
                .map(|value| value as u32)
                .filter(|value| *value <= 4096)
                .ok_or_else(|| invalid("Invalid image dimension."))
        };
        [axis(&values[0])?, axis(&values[1])?]
    };
    if size.iter().any(|axis| *axis == 0 || *axis > 4096)
        || u64::from(size[0]) * u64::from(size[1]) > 4 * 1024 * 1024
    {
        return Err(invalid("Image exceeds its pixel limit."));
    }
    Ok(size)
}

fn rect_i32(value: &Value, default: [i32; 4]) -> [i32; 4] {
    value
        .as_array()
        .filter(|values| values.len() == 4)
        .map_or(default, |values| {
            [
                coordinate(&values[0], default[0]),
                coordinate(&values[1], default[1]),
                coordinate(&values[2], default[2]),
                coordinate(&values[3], default[3]),
            ]
        })
}

fn pair_i32(value: &Value, default: (i32, i32)) -> (i32, i32) {
    value
        .as_array()
        .filter(|values| values.len() >= 2)
        .map_or(default, |values| {
            (
                coordinate(&values[0], default.0),
                coordinate(&values[1], default.1),
            )
        })
}
fn coordinate(value: &Value, default: i32) -> i32 {
    value
        .as_f64()
        .unwrap_or(f64::from(default))
        .clamp(-16_384.0, 16_384.0) as i32
}

fn parse_color(value: &str, alpha: u8) -> [u8; 4] {
    let color = value.strip_prefix('#').unwrap_or(value);
    if !color.is_ascii() {
        return [240, 244, 250, alpha];
    }
    if color.len() == 3 {
        let mut result = [0, 0, 0, alpha];
        for (index, ch) in color.as_bytes().iter().enumerate() {
            let Some(value) = char::from(*ch).to_digit(16) else {
                return [240, 244, 250, alpha];
            };
            result[index] = (value * 17) as u8;
        }
        return result;
    }
    if color.len() != 6 {
        return [240, 244, 250, alpha];
    }
    let channel = |offset| u8::from_str_radix(&color[offset..offset + 2], 16).unwrap_or(255);
    [channel(0), channel(2), channel(4), alpha]
}
fn invalid(message: impl Into<String>) -> RenderError {
    RenderError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_face_core::FaceDocument;

    fn default_assets() -> RenderAssets {
        let bytes = lumi_face_core::font_catalog::bytes("inter").unwrap();
        RenderAssets {
            assets: BTreeMap::new(),
            default_font: bytes.to_vec(),
        }
    }

    #[test]
    fn shared_text_scratch_clears_partial_errors_and_resets_dimensions() {
        let mut cache = TextCache::default();
        cache
            .paint_tile(64, 64, |surface| {
                surface.blend(12, 12, [255, 0, 0, 255]);
                Ok([12, 12, 13, 13])
            })
            .unwrap();
        assert!(
            cache
                .paint_tile(64, 64, |surface| {
                    surface.blend(1, 1, [255, 0, 0, 255]);
                    Err(invalid("injected partial paint failure"))
                })
                .is_err()
        );
        let blank = cache.paint_tile(64, 64, |_| Ok([0, 0, 64, 64])).unwrap();
        assert!(blank.pixels.iter().all(|byte| *byte == 0));
        let resized = cache
            .paint_tile(32, 32, |surface| {
                surface.blend(0, 0, [1, 2, 3, 255]);
                Ok([0, 0, 32, 32])
            })
            .unwrap();
        assert_eq!(&resized.pixels[..4], &[1, 2, 3, 255]);
        assert!(resized.pixels[4..].iter().all(|byte| *byte == 0));
    }
    #[test]
    fn text_cache_counter_wrap_preserves_captured_pixels_and_drops_stale_age_records() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/text-widget-cases.json")).unwrap();
        let assets = RenderAssets {
            assets: BTreeMap::new(),
            default_font: lumi_face_core::font_catalog::bytes("inter")
                .unwrap()
                .to_vec(),
        };
        let mut renderer = FaceRenderer::default();
        for index in [0, 1, 0] {
            if index == 0 && !renderer.text_cache.tiles.is_empty() {
                renderer.text_cache.clock = u64::MAX;
            }
            let case = &cases[index];
            let face = CompiledFace {
                id: "wrap".into(),
                label: "Wrap".into(),
                strict: true,
                interval_seconds: 1.0,
                widgets: case["widgets"].as_array().unwrap().clone(),
            };
            let pixels = renderer
                .render(&face, &RenderMetrics::default(), &assets, 64, 64)
                .unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(pixels)),
                case["sha256"].as_str().unwrap()
            );
        }
        assert_eq!(renderer.text_cache.clock, 0);
        assert_eq!(renderer.text_cache.tiles.len(), 1);
    }
    #[test]
    fn text_widgets_match_1370_stable_clipping_backing_and_cache_invalidation_captures() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/text-widget-cases.json")).unwrap();
        assert_eq!(cases.len(), 650);
        let mut cases = cases;
        let wider: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/text-widget-wide-borders.json"))
                .unwrap();
        assert_eq!(wider.len(), 720);
        cases.extend(wider);
        let mut renderer = FaceRenderer::default();
        for case in cases.iter().chain(cases.iter().rev()) {
            let assets = RenderAssets {
                assets: case.get("assets").and_then(Value::as_object).map_or_else(
                    BTreeMap::new,
                    |assets| {
                        assets
                            .iter()
                            .map(|(id, font)| {
                                (
                                    id.clone(),
                                    lumi_face_core::font_catalog::bytes(font.as_str().unwrap())
                                        .unwrap()
                                        .to_vec(),
                                )
                            })
                            .collect()
                    },
                ),
                default_font: lumi_face_core::font_catalog::bytes("inter")
                    .unwrap()
                    .to_vec(),
            };
            let face = CompiledFace {
                id: "capture".into(),
                label: "Capture".into(),
                strict: true,
                interval_seconds: 1.0,
                widgets: case["widgets"].as_array().unwrap().clone(),
            };
            let pixels = renderer
                .render(&face, &RenderMetrics::default(), &assets, 64, 64)
                .unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(pixels)),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
            assert!(
                renderer.text_cache.tiles.len() <= 128
                    && renderer.text_cache.bytes <= 16 * 1024 * 1024
            );
        }
    }
    #[test]
    fn plate_inclusive_extents_and_clipping_match_independent_reference() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/plate-extents.json")).unwrap();
        for case in cases {
            let mut surface = Surface::new(32, 32).unwrap();
            render_plate(
                &mut surface,
                &serde_json::json!({"rect":case["rect"],"radius":case["radius"],"color":"#0C0E16","alpha":195}),
            );
            assert_eq!(
                format!("{:x}", Sha256::digest(surface.into_straight_rgba())),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn source_over_matches_independently_captured_pillow_color_and_alpha_pairs() {
        let cases = include_bytes!("../fixtures/alpha-composite.rgba");
        assert_eq!(cases.len() % 12, 0);
        for (index, case) in cases.as_chunks::<12>().0.iter().enumerate() {
            let mut destination = case[..4].to_vec();
            composite_pixel(&mut destination, case[4..8].try_into().unwrap());
            assert_eq!(destination, case[8..12], "reference pair {index}");
        }
    }

    #[test]
    fn renders_gigahertz_clock_and_per_widget_plates() {
        let document = FaceDocument::parse(include_str!(
            "../../../src/lumi/face_data/default-performance.json"
        ))
        .unwrap();
        let compiled = document.compile(None).unwrap();
        let metrics = RenderMetrics {
            samples: BTreeMap::from([
                (
                    "clock.time".into(),
                    Sample {
                        text: Some("14:35".into()),
                        ..Sample::default()
                    },
                ),
                (
                    "cpu.freq".into(),
                    Sample {
                        value: Some(4250.0),
                        unit: "MHz".into(),
                        ..Sample::default()
                    },
                ),
                (
                    "cpu.temp".into(),
                    Sample {
                        value: Some(55.0),
                        unit: "°C".into(),
                        ..Sample::default()
                    },
                ),
                (
                    "gpu.temp".into(),
                    Sample {
                        value: Some(60.0),
                        unit: "°C".into(),
                        ..Sample::default()
                    },
                ),
                (
                    "cpu.load".into(),
                    Sample {
                        value: Some(42.0),
                        unit: "%".into(),
                        ..Sample::default()
                    },
                ),
                (
                    "mem.load".into(),
                    Sample {
                        value: Some(36.0),
                        unit: "%".into(),
                        ..Sample::default()
                    },
                ),
            ]),
        };
        let rendered = render(&compiled, &metrics, &default_assets(), 480, 480).unwrap();
        assert_eq!(rendered.len(), 480 * 480 * 4);
        assert!(rendered.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        assert_eq!(
            &rendered[(240 * 480 + 240) * 4..(240 * 480 + 240) * 4 + 4],
            &[0, 0, 0, 0]
        );
        let encoded = render_overlay(&compiled, &metrics, &default_assets(), 480, 480).unwrap();
        assert_eq!(encoded.bgra.len(), 480 * 480 * 4);
        assert_ne!(encoded.mask.len(), 0);
        assert_eq!(encoded.mask.len() % 5, 0);
    }

    #[test]
    fn converts_frequency_units_and_am_pm_text() {
        let document = FaceDocument::parse(include_str!(
            "../../../src/lumi/face_data/default-performance.json"
        ))
        .unwrap();
        let compiled = document
            .compile(Some(
                &serde_json::json!({"time_format":"12h", "frequency_unit":"GHz"}),
            ))
            .unwrap();
        let time = text_for(
            &compiled.widgets[0],
            &RenderMetrics {
                samples: BTreeMap::from([(
                    "clock.time".into(),
                    Sample {
                        text: Some("23:08".into()),
                        ..Sample::default()
                    },
                )]),
            },
        );
        assert_eq!(time, "11:08 PM");
        let midnight = text_for(
            &compiled.widgets[0],
            &RenderMetrics {
                samples: BTreeMap::from([(
                    "clock.time".into(),
                    Sample {
                        text: Some("00:05".into()),
                        ..Sample::default()
                    },
                )]),
            },
        );
        assert_eq!(midnight, "12:05 AM");
        let frequency = text_for(
            &compiled.widgets[1],
            &RenderMetrics {
                samples: BTreeMap::from([(
                    "cpu.freq".into(),
                    Sample {
                        value: Some(4250.0),
                        unit: "MHz".into(),
                        ..Sample::default()
                    },
                )]),
            },
        );
        assert!(frequency.contains("4.2GHz") || frequency.contains("4.3GHz"));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn renders_every_bundled_face() {
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/lumi/face_data");
        let mut paths: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .collect();
        paths.sort();
        let metrics = RenderMetrics {
            samples: BTreeMap::from([
                (
                    "clock.time".into(),
                    Sample {
                        text: Some("14:35".into()),
                        ..Sample::default()
                    },
                ),
                (
                    "clock.date".into(),
                    Sample {
                        text: Some("Nov 29".into()),
                        ..Sample::default()
                    },
                ),
                (
                    "cpu.freq".into(),
                    Sample {
                        value: Some(4250.0),
                        unit: "MHz".into(),
                        ..Sample::default()
                    },
                ),
                (
                    "cpu.temp".into(),
                    Sample {
                        value: Some(55.0),
                        unit: "°C".into(),
                        rate: 0.55,
                        ..Sample::default()
                    },
                ),
                (
                    "gpu.temp".into(),
                    Sample {
                        value: Some(60.0),
                        unit: "°C".into(),
                        rate: 0.6,
                        ..Sample::default()
                    },
                ),
                (
                    "cpu.load".into(),
                    Sample {
                        value: Some(42.0),
                        unit: "%".into(),
                        rate: 0.42,
                        ..Sample::default()
                    },
                ),
                (
                    "mem.load".into(),
                    Sample {
                        value: Some(36.0),
                        unit: "%".into(),
                        rate: 0.36,
                        ..Sample::default()
                    },
                ),
                (
                    "mem.used".into(),
                    Sample {
                        value: Some(12.5),
                        unit: "GB".into(),
                        rate: 0.36,
                        ..Sample::default()
                    },
                ),
            ]),
        };
        let mut renderer = FaceRenderer::default();
        let default_font = lumi_face_core::font_catalog::bytes("inter")
            .unwrap()
            .to_vec();
        let baseline: BTreeMap<_, _> = include_str!("../fixtures/catalog-sha256.txt")
            .lines()
            .map(|line| line.split_once(' ').unwrap())
            .collect();
        let mut rendered_count = 0;
        for path in paths {
            let input = std::fs::read_to_string(&path).unwrap();
            let document = lumi_face_core::FaceDocument::parse(&input).unwrap();
            let compiled = document.compile(None).unwrap();
            let mut face_assets = BTreeMap::new();
            if let Some(manifest) = document.as_value().get("assets").and_then(Value::as_object) {
                for (name, asset) in manifest {
                    if asset["kind"] == "image" {
                        let digest = asset["sha256"].as_str().unwrap();
                        let bytes =
                            std::fs::read(root.join(format!("artwork/{digest}.png"))).unwrap();
                        face_assets.insert(name.clone(), bytes);
                    }
                }
            }
            let pixels = renderer
                .render(
                    &compiled,
                    &metrics,
                    &RenderAssets {
                        assets: face_assets,
                        default_font: default_font.clone(),
                    },
                    480,
                    480,
                )
                .unwrap();
            assert_eq!(pixels.len(), 480 * 480 * 4, "{}", document.id());
            assert_eq!(
                format!("{:x}", Sha256::digest(&pixels)),
                baseline[format!("builtin:{}", document.id()).as_str()],
                "{} differs from the captured stable reference",
                document.id()
            );
            assert!(
                pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0),
                "{} rendered empty",
                document.id()
            );
            rendered_count += 1;
        }
        assert_eq!(rendered_count, 17);
    }
}
