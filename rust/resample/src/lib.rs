//! Bounded bicubic RGBA region sampling with integer coefficient rounding.
//! Only visible output columns and a bounded set of horizontal rows are kept.
use image::{RgbImage, Rgba, RgbaImage};
use std::{collections::BTreeMap, io};
#[derive(Clone, Copy)]
enum Pixels<'a> {
    Rgba(&'a RgbaImage),
    Rgb(&'a RgbImage),
}
impl Pixels<'_> {
    fn width(self) -> u32 {
        match self {
            Self::Rgba(image) => image.width(),
            Self::Rgb(image) => image.width(),
        }
    }
    fn height(self) -> u32 {
        match self {
            Self::Rgba(image) => image.height(),
            Self::Rgb(image) => image.height(),
        }
    }
    fn at(self, x: u32, y: u32) -> [u8; 4] {
        match self {
            Self::Rgba(image) => image.get_pixel(x, y).0,
            Self::Rgb(image) => {
                let [red, green, blue] = image.get_pixel(x, y).0;
                [red, green, blue, 255]
            }
        }
    }
}
const PRECISION: i64 = 1 << 22;
const HALF: i64 = 1 << 21;
struct Weights {
    start: u32,
    values: Vec<i64>,
}
fn cubic(value: f64) -> f64 {
    let x = value.abs();
    if x < 1.0 {
        ((1.5 * x - 2.5) * x) * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Centers/bounds are finite and clamped to validated u32 image geometry.
fn weights(source: u32, target: u32, index: u32) -> Weights {
    weights_extent(source, target, index, f64::from(source))
}
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp
)] // Validated geometry; exact full-box equality selects the identity filter.
fn weights_extent(source: u32, target: u32, index: u32, extent: f64) -> Weights {
    if source == target && extent == f64::from(source) {
        return Weights {
            start: index,
            values: vec![PRECISION],
        };
    }
    let ratio = extent / f64::from(target);
    let filter = ratio.max(1.0);
    let center = (f64::from(index) + 0.5) * ratio;
    let start = ((center - 2.0 * filter + 0.5).trunc() as i64).clamp(0, i64::from(source)) as u32;
    let end = ((center + 2.0 * filter + 0.5).trunc() as i64)
        .clamp(i64::from(start), i64::from(source)) as u32;
    let mut values: Vec<_> = (start..end)
        .map(|position| cubic((f64::from(position) - center + 0.5) / filter))
        .collect();
    let sum: f64 = values.iter().sum();
    if sum != 0.0 {
        for value in &mut values {
            *value /= sum;
        }
    }
    Weights {
        start,
        values: values
            .into_iter()
            .map(|value| {
                (value * f64::from(1_u32 << 22) + if value < 0.0 { -0.5 } else { 0.5 }).trunc()
                    as i64
            })
            .collect(),
    }
}
fn channel(sum: i64) -> u8 {
    u8::try_from((sum >> 22).clamp(0, 255)).unwrap_or(0)
}
fn premultiply(value: u8, alpha: u8) -> u8 {
    u8::try_from((u32::from(value) * u32::from(alpha) + 127) / 255).unwrap_or(0)
}
fn row(source: Pixels<'_>, y: u32, columns: &[Weights], transpose: bool) -> Vec<[u8; 4]> {
    columns
        .iter()
        .map(|weights| {
            let mut sums = [HALF; 4];
            for (index, weight) in weights.values.iter().enumerate() {
                let x = weights.start + u32::try_from(index).unwrap_or(0);
                let pixel = if transpose {
                    source.at(y, x)
                } else {
                    source.at(x, y)
                };
                for c in 0..4 {
                    let value = if c == 3 {
                        pixel[c]
                    } else {
                        premultiply(pixel[c], pixel[3])
                    };
                    sums[c] += i64::from(value) * weight;
                }
            }
            sums.map(channel)
        })
        .collect()
}
/// Return exactly the visible region of a conceptual resize without allocating
/// the enlarged image. Geometry must fit u32 and be wholly inside the output.
///
/// # Errors
/// Rejects empty geometry, regions outside the output and visible axes over 1920 pixels.
pub fn rgba_region(source: &RgbaImage, size: [u32; 2], region: [u32; 4]) -> io::Result<RgbaImage> {
    sample_region(Pixels::Rgba(source), size, region)
}
fn sample_region(source: Pixels<'_>, size: [u32; 2], region: [u32; 4]) -> io::Result<RgbaImage> {
    let vertical_reduction = i64::from(source.height()) - i64::from(size[1]);
    let horizontal_reduction = i64::from(source.width()) - i64::from(size[0]);
    let transpose = vertical_reduction > 0 && vertical_reduction > horizontal_reduction * 2;
    if transpose {
        let [left, top, columns, rows] = region;
        rgba_passes(
            source,
            [size[1], size[0]],
            [top, left, rows, columns],
            true,
            None,
        )
    } else {
        rgba_passes(source, size, region, false, None)
    }
}
fn rgba_passes(
    source: Pixels<'_>,
    size: [u32; 2],
    region: [u32; 4],
    transpose: bool,
    extent: Option<[f64; 2]>,
) -> io::Result<RgbaImage> {
    let (source_width, source_height) = if transpose {
        (source.height(), source.width())
    } else {
        (source.width(), source.height())
    };
    let [width, height] = size;
    let [left, top, columns, rows] = region;
    if width == 0
        || height == 0
        || source_width == 0
        || source_height == 0
        || columns > 1920
        || rows > 1920
        || left.checked_add(columns).is_none_or(|end| end > width)
        || top.checked_add(rows).is_none_or(|end| end > height)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid bounded resize region.",
        ));
    }
    if size == [source_width, source_height] && extent.is_none() {
        return if transpose {
            Ok(RgbaImage::from_fn(rows, columns, |x, y| {
                Rgba(source.at(top + x, left + y))
            }))
        } else {
            Ok(RgbaImage::from_fn(columns, rows, |x, y| {
                Rgba(source.at(left + x, top + y))
            }))
        };
    }
    let extent = extent.unwrap_or([f64::from(source_width), f64::from(source_height)]);
    let weights: Vec<_> = (left..left + columns)
        .map(|x| weights_extent(source_width, width, x, extent[0]))
        .collect();
    let capacity = (4 * 1024 * 1024 / (usize::try_from(columns.max(1)).unwrap_or(1) * 4)).max(1);
    let mut cache: BTreeMap<u32, Vec<[u8; 4]>> = BTreeMap::new();
    let mut output = if transpose {
        RgbaImage::new(rows, columns)
    } else {
        RgbaImage::new(columns, rows)
    };
    for y in 0..rows {
        let vertical = weights_extent(source_height, height, top + y, extent[1]);
        cache.retain(|row, _| *row >= vertical.start);
        let mut sums = vec![[HALF; 4]; usize::try_from(columns).unwrap_or(0)];
        for (index, weight) in vertical.values.iter().enumerate() {
            let index = vertical.start + u32::try_from(index).map_err(io::Error::other)?;
            if !cache.contains_key(&index) {
                if cache.len() >= capacity {
                    cache.pop_first();
                }
                cache.insert(index, row(source, index, &weights, transpose));
            }
            let horizontal = cache
                .get(&index)
                .ok_or_else(|| io::Error::other("Missing sampled row."))?;
            for (sum, pixel) in sums.iter_mut().zip(horizontal) {
                for c in 0..4 {
                    sum[c] += i64::from(pixel[c]) * weight;
                }
            }
        }
        for (x, sum) in sums.into_iter().enumerate() {
            let mut pixel = sum.map(channel);
            let alpha = u32::from(pixel[3]);
            for value in pixel.iter_mut().take(3) {
                *value = u8::try_from(
                    (u32::from(*value) * 255)
                        .checked_div(alpha)
                        .unwrap_or(u32::from(*value))
                        .min(255),
                )
                .unwrap_or(0);
            }
            let x = u32::try_from(x).map_err(io::Error::other)?;
            if transpose {
                output.put_pixel(y, x, Rgba(pixel));
            } else {
                output.put_pixel(x, y, Rgba(pixel));
            }
        }
    }
    Ok(output)
}

/// Resize RGB pixels with the same qualified integer bicubic coefficients.
/// Input storage is borrowed directly: no full-source RGBA copy is allocated.
///
/// # Errors
/// Rejects empty/excessive sources or output axes outside 1..=65535 or output areas above four million pixels.
pub fn rgb_image(source: RgbImage, size: [u32; 2]) -> io::Result<RgbImage> {
    if source.width() == 0
        || source.height() == 0
        || source.width() > 65535
        || source.height() > 65535
        || u64::from(source.width()) * u64::from(source.height()) > 128 * 1024 * 1024
        || size.iter().any(|v| !(1..=65535).contains(v))
        || u64::from(size[0]) * u64::from(size[1]) > 4 * 1024 * 1024
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "RGB resize exceeds its geometry limit.",
        ));
    }
    if size == [source.width(), source.height()] {
        return Ok(source);
    }
    if size[0] <= 1920 && size[1] <= 1920 {
        let result = sample_region(Pixels::Rgb(&source), size, [0, 0, size[0], size[1]])?;
        return Ok(image::DynamicImage::ImageRgba8(result).into_rgb8());
    }
    let mut output = RgbImage::new(size[0], size[1]);
    for top in (0..size[1]).step_by(1920) {
        for left in (0..size[0]).step_by(1920) {
            let tile = sample_region(
                Pixels::Rgb(&source),
                size,
                [
                    left,
                    top,
                    (size[0] - left).min(1920),
                    (size[1] - top).min(1920),
                ],
            )?;
            for (x, y, pixel) in tile.enumerate_pixels() {
                output.put_pixel(
                    left + x,
                    top + y,
                    image::Rgb([pixel[0], pixel[1], pixel[2]]),
                );
            }
        }
    }
    Ok(output)
}

/// Preserve Pillow's RGB thumbnail reduction gap before final bicubic sampling.
///
/// # Errors
/// Rejects invalid RGB geometry and output above the thumbnail's 480-pixel bound.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // Factors and finite float box endpoints are bounded by source geometry.
pub fn rgb_thumbnail(source: RgbImage, size: [u32; 2]) -> io::Result<RgbImage> {
    if source.width() == 0
        || source.height() == 0
        || source.width() > 65535
        || source.height() > 65535
        || u64::from(source.width()) * u64::from(source.height()) > 128 * 1024 * 1024
        || size.iter().any(|v| !(1..=480).contains(v))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Thumbnail exceeds its geometry limit.",
        ));
    }
    let factors = [
        (source.width() / size[0] / 2).max(1),
        (source.height() / size[1] / 2).max(1),
    ];
    if factors == [1, 1] {
        return rgb_image(source, size);
    }
    let extent = [
        f64::from((f64::from(source.width()) / f64::from(factors[0])) as f32),
        f64::from((f64::from(source.height()) / f64::from(factors[1])) as f32),
    ];
    let reduced = reduce_rgb(&source, factors);
    let transpose = i64::from(reduced.height()) - i64::from(size[1]) > 0
        && i64::from(reduced.height()) - i64::from(size[1])
            > 2 * (i64::from(reduced.width()) - i64::from(size[0]));
    let result = if transpose {
        rgba_passes(
            Pixels::Rgb(&reduced),
            [size[1], size[0]],
            [0, 0, size[1], size[0]],
            true,
            Some([extent[1], extent[0]]),
        )?
    } else {
        rgba_passes(
            Pixels::Rgb(&reduced),
            size,
            [0, 0, size[0], size[1]],
            false,
            Some(extent),
        )?
    };
    Ok(image::DynamicImage::ImageRgba8(result).into_rgb8())
}
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)] // Reference reciprocal is positive float32; resulting channels fit u8.
fn reduce_rgb(source: &RgbImage, factors: [u32; 2]) -> RgbImage {
    let [fx, fy] = factors;
    RgbImage::from_fn(
        source.width().div_ceil(fx),
        source.height().div_ceil(fy),
        |x, y| {
            let (left, top) = (x * fx, y * fy);
            let (right, bottom) = (
                (left + fx).min(source.width()),
                (top + fy).min(source.height()),
            );
            let area = (right - left) * (bottom - top);
            let mut sums = [u64::from(area / 2); 3];
            for row in top..bottom {
                for col in left..right {
                    for (sum, value) in sums.iter_mut().zip(source.get_pixel(col, row).0) {
                        *sum += u64::from(value);
                    }
                }
            }
            let multiplier = (16_777_216.0_f32 / area as f32) as u64;
            image::Rgb(sums.map(|sum| ((sum * multiplier) >> 24) as u8))
        },
    )
}

/// Resize a complete RGBA image with the qualified premultiplied bicubic sampler.
/// The output is assembled from bounded tiles, including across tile seams.
///
/// # Errors
/// Rejects empty images, axes above 4096, or input/output areas over four million pixels.
pub fn rgba_image(source: RgbaImage, size: [u32; 2]) -> io::Result<RgbaImage> {
    let [width, height] = size;
    if [width, height, source.width(), source.height()]
        .iter()
        .any(|axis| *axis == 0 || *axis > 4096)
        || u64::from(width) * u64::from(height) > 4 * 1024 * 1024
        || u64::from(source.width()) * u64::from(source.height()) > 4 * 1024 * 1024
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Image resize exceeds its geometry limit.",
        ));
    }
    if size == [source.width(), source.height()] {
        return Ok(source);
    }
    if width <= 1920 && height <= 1920 {
        return rgba_region(&source, size, [0, 0, width, height]);
    }
    let mut output = RgbaImage::new(width, height);
    for top in (0..height).step_by(1920) {
        for left in (0..width).step_by(1920) {
            let tile = rgba_region(
                &source,
                size,
                [
                    left,
                    top,
                    (width - left).min(1920),
                    (height - top).min(1920),
                ],
            )?;
            image::imageops::replace(&mut output, &tile, i64::from(left), i64::from(top));
        }
    }
    Ok(output)
}

// Video uses the reference scaler's B=0, C=0.6 cubic and replicated
// boundary samples; RGBA intentionally retains its independently qualified filter.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // Sample positions are bounded by u32 geometry and its finite filter support, exactly representable in f64.
fn video_weights(source: u32, target: u32, index: u32, chroma_left: bool) -> Weights {
    if source == target {
        return weights(source, target, index);
    }
    let ratio = f64::from(source) / f64::from(target);
    let filter = ratio.max(1.0);
    let center = (f64::from(index) + 0.5) * ratio - 0.5
        + if chroma_left {
            (1.0 - ratio) / 4.0
        } else {
            0.0
        };
    let start = (center - 2.0 * filter).ceil() as i64;
    let end = (center + 2.0 * filter).floor() as i64;
    let first = start.clamp(0, i64::from(source) - 1) as u32;
    let last = end.clamp(0, i64::from(source) - 1) as u32;
    let mut values = vec![0.0; (last - first + 1) as usize];
    for sample in start..=end {
        let x = ((sample as f64 - center) / filter).abs();
        let value = if x < 1.0 {
            (1.4 * x - 2.4) * x * x + 1.0
        } else if x < 2.0 {
            ((-0.6 * x + 3.0) * x - 4.8) * x + 2.4
        } else {
            0.0
        };
        values[(sample.clamp(0, i64::from(source) - 1) as u32 - first) as usize] += value;
    }
    let sum: f64 = values.iter().sum();
    Weights {
        start: first,
        values: values
            .into_iter()
            .map(|v| (v / sum * f64::from(1_u32 << 22)).round() as i64)
            .collect(),
    }
}

/// Normalized source-row weights for GIF RGB chroma downsampling.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // Source dimensions are bounded and filter support is at most nine rows.
#[must_use]
pub fn gif_chroma_weights(height: u32, index: u32) -> Vec<(u32, f64)> {
    let target = height.div_ceil(2);
    if height == target {
        return vec![(index, 1.0)];
    }
    let ratio = f64::from(height) / f64::from(target);
    let center = (f64::from(index) + 0.5) * ratio - 0.5;
    // The reference scaler shortens support for tiny inputs; a 3-row source
    // uses one row, not an extrapolated full bicubic kernel.
    let count = (1 + (4.0 * ratio).ceil() as u32)
        .min(height.saturating_sub(2))
        .max(1);
    let start = (center - (f64::from(count) - 2.0) / 2.0).trunc() as i64;
    let mut rows = BTreeMap::<u32, f64>::new();
    for source in start..start + i64::from(count) {
        let distance = ((source as f64 - center) / ratio).abs();
        let value = if distance < 1.0 {
            (1.4 * distance - 2.4) * distance * distance + 1.0
        } else if distance < 2.0 {
            ((-0.6 * distance + 3.0) * distance - 4.8) * distance + 2.4
        } else {
            0.0
        };
        let row = source.clamp(0, i64::from(height) - 1) as u32;
        *rows.entry(row).or_default() += value;
    }
    let sum: f64 = rows.values().sum();
    rows.into_iter()
        .map(|(row, value)| (row, value / sum))
        .collect()
}

/// Bicubic sampling of one YUV plane, with the same bounded visible-row cache.
///
/// # Errors
/// Rejects empty geometry, regions outside the output and visible axes over 1920 pixels.
pub fn gray_region(
    source: &image::GrayImage,
    size: [u32; 2],
    region: [u32; 4],
    chroma_left: bool,
) -> io::Result<image::GrayImage> {
    let [width, height] = size;
    let [left, top, columns, rows] = region;
    if width == 0
        || height == 0
        || source.width() == 0
        || source.height() == 0
        || columns > 1920
        || rows > 1920
        || left.checked_add(columns).is_none_or(|end| end > width)
        || top.checked_add(rows).is_none_or(|end| end > height)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid bounded plane region.",
        ));
    }
    if size == [source.width(), source.height()] {
        return Ok(image::imageops::crop_imm(source, left, top, columns, rows).to_image());
    }
    let horizontal: Vec<_> = (left..left + columns)
        .map(|x| video_weights(source.width(), width, x, chroma_left))
        .collect();
    let capacity = (4 * 1024 * 1024 / usize::try_from(columns.max(1)).unwrap_or(1)).max(1);
    let mut cache: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut output = image::GrayImage::new(columns, rows);
    for y in 0..rows {
        let vertical = video_weights(source.height(), height, top + y, false);
        cache.retain(|row, _| *row >= vertical.start);
        let mut sums = vec![HALF; usize::try_from(columns).map_err(io::Error::other)?];
        for (index, weight) in vertical.values.iter().enumerate() {
            let index = vertical.start + u32::try_from(index).map_err(io::Error::other)?;
            if !cache.contains_key(&index) {
                if cache.len() >= capacity {
                    cache.pop_first();
                }
                let row = horizontal
                    .iter()
                    .map(|weights| {
                        let sum =
                            weights
                                .values
                                .iter()
                                .enumerate()
                                .fold(HALF, |sum, (x, weight)| {
                                    sum + i64::from(
                                        source
                                            .get_pixel(
                                                weights.start + u32::try_from(x).unwrap_or(0),
                                                index,
                                            )
                                            .0[0],
                                    ) * weight
                                });
                        channel(sum)
                    })
                    .collect();
                cache.insert(index, row);
            }
            let row = cache
                .get(&index)
                .ok_or_else(|| io::Error::other("Missing sampled plane row."))?;
            for (sum, pixel) in sums.iter_mut().zip(row) {
                *sum += i64::from(*pixel) * weight;
            }
        }
        for (x, sum) in sums.into_iter().enumerate() {
            output.put_pixel(
                u32::try_from(x).map_err(io::Error::other)?,
                y,
                image::Luma([channel(sum)]),
            );
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rgb_reductions_match_768_independent_integer_and_remainder_captures() {
        use sha2::{Digest, Sha256};
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/rgb-reductions.json")).unwrap();
        for case in cases {
            let [width, height] =
                std::array::from_fn(|i| u32::try_from(case["size"][i].as_u64().unwrap()).unwrap());
            let factors = std::array::from_fn(|i| {
                u32::try_from(case["factors"][i].as_u64().unwrap()).unwrap()
            });
            let source = image::RgbImage::from_fn(width, height, |x, y| {
                image::Rgb([
                    u8::try_from((x * 29 + y * 7) % 256).unwrap(),
                    u8::try_from((x * 3 + y * 31) % 256).unwrap(),
                    u8::try_from((x * 17 + y * 11) % 256).unwrap(),
                ])
            });
            let reduced = super::reduce_rgb(&source, factors);
            assert_eq!(
                format!("{:x}", Sha256::digest(reduced.as_raw())),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn rgb_resize_rejects_empty_and_excessive_geometry_before_sampling() {
        let source = image::RgbImage::new(2, 2);
        for size in [[0, 1], [1, 0], [65536, 1], [4096, 4096]] {
            assert!(super::rgb_image(source.clone(), size).is_err());
        }
        assert!(super::rgb_image(image::RgbImage::new(0, 1), [1, 1]).is_err());
    }

    use super::*;
    use serde_json::Value;
    #[test]
    fn complete_rgba_resizes_match_396_independent_pillow_captures() {
        use sha2::{Digest, Sha256};
        let fixture: Value =
            serde_json::from_str(include_str!("../fixtures/rgba-resize.json")).unwrap();
        let mut count = 0;
        for item in fixture["sources"].as_array().unwrap() {
            let width = u32::try_from(item["size"][0].as_u64().unwrap()).unwrap();
            let height = u32::try_from(item["size"][1].as_u64().unwrap()).unwrap();
            let bytes: Vec<u8> = item["rgba"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
                .collect();
            assert_eq!(
                format!("{:x}", Sha256::digest(&bytes)),
                item["sha256"].as_str().unwrap()
            );
            let source = RgbaImage::from_raw(width, height, bytes).unwrap();
            for case in item["cases"].as_array().unwrap() {
                let size = [
                    u32::try_from(case["size"][0].as_u64().unwrap()).unwrap(),
                    u32::try_from(case["size"][1].as_u64().unwrap()).unwrap(),
                ];
                let output = rgba_image(source.clone(), size).unwrap();
                assert_eq!(
                    format!("{:x}", Sha256::digest(output.as_raw())),
                    case["sha256"].as_str().unwrap(),
                    "source {width}x{height} {} target {size:?}",
                    item["kind"]
                );
                count += 1;
            }
        }
        assert_eq!(count, 396);
    }
    #[test]
    fn complete_resize_rejects_invalid_geometry_before_allocating_outputs() {
        for size in [[0, 1], [1, 0], [4097, 1], [4096, 4096], [2049, 2049]] {
            assert!(rgba_image(RgbaImage::new(1, 1), size).is_err());
        }
        assert!(rgba_image(RgbaImage::new(0, 0), [1, 1]).is_err());
    }
    #[test]
    fn bicubic_regions_match_reference_with_arbitrary_alpha_and_degenerate_axes() {
        let fixture: Value =
            serde_json::from_str(include_str!("../fixtures/bicubic-regions.json")).unwrap();
        let array = |value: &Value| {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|v| u32::try_from(v.as_u64().unwrap()).unwrap())
                .collect::<Vec<_>>()
        };
        for item in fixture["sources"].as_array().unwrap() {
            let size = array(&item["source_size"]);
            let bytes = item["source_rgba"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
                .collect();
            let source = RgbaImage::from_raw(size[0], size[1], bytes).unwrap();
            for case in item["cases"].as_array().unwrap() {
                let size: [u32; 2] = array(&case["output_size"]).try_into().unwrap();
                let region: [u32; 4] = array(&case["region"]).try_into().unwrap();
                let output = rgba_region(&source, size, region).unwrap();
                let expected: Vec<u8> = case["rgba"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
                    .collect();
                if let Some((index, (actual, expected))) = output
                    .as_raw()
                    .iter()
                    .zip(&expected)
                    .enumerate()
                    .find(|(_, (a, b))| a != b)
                {
                    panic!(
                        "source {:?} target {size:?} region {region:?}, byte {index}: got {actual}, expected {expected}",
                        source.dimensions()
                    );
                }
            }
        }
    }
}

mod swscale;
pub use swscale::{
    VideoPlane, image as video_plane_image, jpeg_region as jpeg_video_plane_region,
    region as video_plane_region, region_10 as video_plane_10_region,
};
