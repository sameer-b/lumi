//! Bounded bicubic RGBA region sampling with integer coefficient rounding.
//! Only visible output columns and a bounded set of horizontal rows are kept.
use image::{Rgba, RgbaImage};
use std::{collections::BTreeMap, io};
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
    if source == target {
        return Weights {
            start: index,
            values: vec![PRECISION],
        };
    }
    let ratio = f64::from(source) / f64::from(target);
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
fn row(source: &RgbaImage, y: u32, columns: &[Weights]) -> Vec<[u8; 4]> {
    columns
        .iter()
        .map(|weights| {
            let mut sums = [HALF; 4];
            for (index, weight) in weights.values.iter().enumerate() {
                let pixel = source
                    .get_pixel(weights.start + u32::try_from(index).unwrap_or(0), y)
                    .0;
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
pub(crate) fn rgba_region(
    source: &RgbaImage,
    size: [u32; 2],
    region: [u32; 4],
) -> io::Result<RgbaImage> {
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
            "Invalid bounded resize region.",
        ));
    }
    if size == [source.width(), source.height()] {
        return Ok(image::imageops::crop_imm(source, left, top, columns, rows).to_image());
    }
    let weights: Vec<_> = (left..left + columns)
        .map(|x| weights(source.width(), width, x))
        .collect();
    let capacity = (4 * 1024 * 1024 / (usize::try_from(columns.max(1)).unwrap_or(1) * 4)).max(1);
    let mut cache: BTreeMap<u32, Vec<[u8; 4]>> = BTreeMap::new();
    let mut output = RgbaImage::new(columns, rows);
    for y in 0..rows {
        let vertical = self::weights(source.height(), height, top + y);
        cache.retain(|row, _| *row >= vertical.start);
        let mut sums = vec![[HALF; 4]; usize::try_from(columns).unwrap_or(0)];
        for (index, weight) in vertical.values.iter().enumerate() {
            let index = vertical.start + u32::try_from(index).map_err(io::Error::other)?;
            if !cache.contains_key(&index) {
                if cache.len() >= capacity {
                    cache.pop_first();
                }
                cache.insert(index, row(source, index, &weights));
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
            output.put_pixel(u32::try_from(x).map_err(io::Error::other)?, y, Rgba(pixel));
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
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
