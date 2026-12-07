//! Qualified fixed-point plane scaling shared by native video conversion.
//! Reference: `FFmpeg` n9.1 libswscale; permission text is in ../NOTICE-FFmpeg.
#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
mod high_depth;
pub use high_depth::region_10;
use image::{GrayImage, Luma};
use std::{collections::BTreeMap, io};
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
struct Filter {
    start: usize,
    values: Vec<i64>,
}
struct RawFilters {
    positions: Vec<i64>,
    rows: Vec<Vec<i64>>,
    unit: i64,
}
fn initialize(source: i64, target: i64, position: i64) -> io::Result<RawFilters> {
    let increment = ((source << 16) + (target >> 1)) / target;
    let fone = 1_i64 << (54 - (source / target).checked_ilog2().unwrap_or(0).min(8));
    let support = if (increment - 65_536).abs() < 10 {
        1
    } else {
        (if increment <= 65_536 {
            5
        } else {
            1 + (4 * source + target - 1) / target
        })
        .min(source - 2)
        .max(1)
    };
    if support > 1024 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Cascaded video filtering requires separate qualification.",
        ));
    }
    let mut positions = Vec::with_capacity(target as usize);
    let mut raw = Vec::with_capacity(target as usize);
    let mut center = ((position * increment) >> 7) - ((position * 65_536) >> 7);
    for index in 0..target {
        if (increment - 65_536).abs() < 10 {
            positions.push(index);
            raw.push(vec![fone]);
            continue;
        }
        let first = (center - (support - 2) * 65_536) / 131_072;
        positions.push(first);
        let mut weights = Vec::with_capacity(support as usize);
        for tap in 0..support {
            let mut distance = (((first + tap) * 131_072 - center).abs()) << 13;
            if increment > 65_536 {
                distance = distance * target / source;
            }
            let distance = i128::from(distance);
            let coefficient = if distance >= 1_i128 << 31 {
                0
            } else {
                let squared = (distance * distance) >> 30;
                let cubed = (squared * distance) >> 30;
                let c = 10_066_329_i128; // truncation of the default cubic C=0.6 in 24-bit fixed point.
                let value = if distance < 1_i128 << 30 {
                    (12 * (1_i128 << 24) - 6 * c) * cubed
                        + (-18 * (1_i128 << 24) + 6 * c) * squared
                        + 6 * (1_i128 << 24) * (1_i128 << 30)
                } else {
                    (-6 * c) * cubed + (30 * c) * squared - (48 * c) * distance
                        + 24 * c * (1_i128 << 30)
                };
                i64::try_from(value / ((1_i128 << 54) / i128::from(fone)))
                    .map_err(|_| invalid("Video coefficient overflow."))?
            };
            weights.push(coefficient);
        }
        raw.push(weights);
        center += 2 * increment;
    }
    Ok(RawFilters {
        positions,
        rows: raw,
        unit: fone,
    })
}
fn trim(positions: &mut [i64], raw: &mut [Vec<i64>], unit: i64, align: usize) -> usize {
    let mut minimum = 0;
    for index in (0..positions.len()).rev() {
        let mut cut = 0_i64;
        for _ in 0..raw[index].len() {
            cut += raw[index][0].abs();
            if cut as f64 > 0.002 * unit as f64
                || (index + 1 < positions.len() && positions[index] >= positions[index + 1])
            {
                break;
            }
            raw[index].rotate_left(1);
            *raw[index].last_mut().unwrap() = 0;
            positions[index] += 1;
        }
        let mut remaining = raw[index].len();
        let mut cut = 0_i64;
        for tap in (1..raw[index].len()).rev() {
            cut += raw[index][tap].abs();
            if cut as f64 > 0.002 * unit as f64 {
                break;
            }
            remaining -= 1;
        }
        minimum = minimum.max(remaining);
    }
    if minimum == 1 && align == 2 {
        1
    } else {
        minimum.div_ceil(align) * align
    }
}
fn finish_filter(
    mut start: i64,
    mut weights: Vec<i64>,
    source: usize,
    length: usize,
    out_length: usize,
    one: i64,
) -> io::Result<Filter> {
    weights.resize(length, 0);
    weights.truncate(length);
    if start < 0 {
        for tap in 1..length {
            let left = (tap as i64 + start).max(0) as usize;
            weights[left] += weights[tap];
            weights[tap] = 0;
        }
        start = 0;
    }
    if start + length as i64 > source as i64 {
        let shift = start + (length as i64 - source as i64).min(0);
        let mut extra = 0;
        for tap in (0..length).rev() {
            if start + tap as i64 >= source as i64 {
                extra += weights[tap];
                weights[tap] = 0;
            }
        }
        for tap in (0..length).rev() {
            weights[tap] = if (tap as i64) < shift {
                0
            } else {
                weights[tap - shift as usize]
            };
        }
        start -= shift;
        weights[(source as i64 - 1 - start) as usize] += extra;
    }
    let divisor = ((weights.iter().sum::<i64>() + one / 2) / one).max(1);
    let mut error = 0;
    let mut normalized = Vec::with_capacity(out_length);
    for weight in weights.into_iter().take(out_length) {
        let value = weight + error;
        let coefficient = if value >= 0 {
            (value + divisor / 2) / divisor
        } else {
            (value - divisor / 2) / divisor
        };
        i16::try_from(coefficient)
            .map_err(|_| invalid("Video coefficient exceeds its fixed-point range."))?;
        normalized.push(coefficient);
        error = value - coefficient * divisor;
    }
    Ok(Filter {
        start: usize::try_from(start).map_err(|_| invalid("Negative video filter origin."))?,
        values: normalized,
    })
}
fn coefficients(
    source: u32,
    target: u32,
    align: usize,
    one: i64,
    position: i64,
) -> io::Result<Vec<Filter>> {
    if source == 0 || source > 4096 || target == 0 || target > 65_536 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Video filter exceeds its qualified geometry bound.",
        ));
    }
    let RawFilters {
        mut positions,
        mut rows,
        unit,
    } = initialize(i64::from(source), i64::from(target), position)?;
    let length = trim(&mut positions, &mut rows, unit, align);
    if length >= 256 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Cascaded video filtering requires separate qualification.",
        ));
    }
    let out_length = length.min((source as usize).div_ceil(align) * align);
    positions
        .into_iter()
        .zip(rows)
        .map(|(start, weights)| {
            finish_filter(start, weights, source as usize, length, out_length, one)
        })
        .collect()
}

#[cfg(test)]
fn scale(source: &GrayImage, size: [u32; 2], plane: VideoPlane) -> io::Result<GrayImage> {
    region(source, size, [0, 0, size[0], size[1]], plane)
}
/// Plane phase and final-row rounding used by the stable video scaler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoPlane {
    Luma,
    ChromaLeft,
    ChromaCenter,
}
/// Sample a visible region of a conceptual fixed-point video-plane resize.
///
/// # Errors
/// Rejects invalid regions, axes outside qualified limits, excessive filter
/// support requiring a cascade, and visible allocations above 1920×1920.
pub fn region(
    source: &GrayImage,
    size: [u32; 2],
    visible: [u32; 4],
    plane: VideoPlane,
) -> io::Result<GrayImage> {
    sample(source, size, visible, plane, false)
}
/// Convert full-range JPEG samples into a limited-range positioned plane.
///
/// # Errors
/// Rejects the same geometry/filter/resource limits as [`region`].
pub fn jpeg_region(
    source: &GrayImage,
    size: [u32; 2],
    visible: [u32; 4],
    plane: VideoPlane,
) -> io::Result<GrayImage> {
    sample(source, size, visible, plane, true)
}
fn sample(
    source: &GrayImage,
    size: [u32; 2],
    visible: [u32; 4],
    plane: VideoPlane,
    jpeg_range: bool,
) -> io::Result<GrayImage> {
    let [left, top, columns, rows] = visible;
    if source.width() == 0
        || source.height() == 0
        || size.contains(&0)
        || columns > 1920
        || rows > 1920
        || left.checked_add(columns).is_none_or(|end| end > size[0])
        || top.checked_add(rows).is_none_or(|end| end > size[1])
    {
        return Err(invalid("Invalid bounded video plane region."));
    }
    if columns == 0 || rows == 0 {
        return Ok(GrayImage::new(columns, rows));
    }
    let chroma = plane != VideoPlane::Luma;
    let horizontal = coefficients(
        source.width(),
        size[0],
        4,
        1 << 14,
        if plane == VideoPlane::ChromaLeft {
            64
        } else {
            128
        },
    )?;
    let vertical = coefficients(source.height(), size[1], 2, 1 << 12, 128)?;
    let mut output = GrayImage::new(columns, rows);
    let mut cache = BTreeMap::<usize, Vec<i64>>::new();
    let capacity = (4 * 1024 * 1024 / (columns as usize * 8)).max(1);
    for (y, filter) in vertical
        .iter()
        .enumerate()
        .skip(top as usize)
        .take(rows as usize)
    {
        cache.retain(|row, _| *row >= filter.start);
        // The reference rounds each product on its default x86 path, then
        // switches to scalar accumulation for the final luma/chroma rows.
        let fast = y + if chroma { 1 } else { 2 } < size[1] as usize;
        let mut sums = vec![
            if fast {
                (((filter.values.len() - 1) as i64 * 8) + 64) >> 4
            } else {
                64_i64 << 12
            };
            columns as usize
        ];
        for (tap, weight) in filter.values.iter().copied().enumerate() {
            if weight == 0 {
                continue;
            }
            let row = filter.start + tap;
            if row >= source.height() as usize {
                return Err(invalid("Video filter extends past its source row."));
            }
            if !cache.contains_key(&row) {
                if cache.len() >= capacity {
                    cache.pop_first();
                }
                let range = jpeg_range.then_some(if chroma {
                    (14_393, 33_537_152)
                } else {
                    (14_071, 33_561_472)
                });
                let values = horizontal_row(
                    source,
                    row,
                    &horizontal[left as usize..(left + columns) as usize],
                    range,
                )?;
                cache.insert(row, values);
            }
            for (sum, value) in sums.iter_mut().zip(&cache[&row]) {
                *sum += if fast {
                    (value * weight) >> 16
                } else {
                    value * weight
                };
            }
        }
        for (x, sum) in sums.into_iter().enumerate() {
            output.put_pixel(
                x as u32,
                y as u32 - top,
                Luma([(sum >> if fast { 3 } else { 19 }).clamp(0, 255) as u8]),
            );
        }
    }
    Ok(output)
}
fn horizontal_row(
    source: &GrayImage,
    row: usize,
    filters: &[Filter],
    range: Option<(i64, i64)>,
) -> io::Result<Vec<i64>> {
    filters
        .iter()
        .map(|filter| {
            let mut sum = 0_i64;
            for (tap, weight) in filter.values.iter().copied().enumerate() {
                if weight == 0 {
                    continue;
                }
                let x = filter.start + tap;
                if x >= source.width() as usize {
                    return Err(invalid("Video filter extends past its source column."));
                }
                sum += i64::from(source.get_pixel(x as u32, row as u32)[0]) * weight;
            }
            let value = (sum >> 7).min(32_767);
            // Convert horizontal intermediates before vertical filtering.
            Ok(range.map_or(value, |(coefficient, offset)| {
                (value * coefficient + offset) >> 14
            }))
        })
        .collect()
}
/// Resize a complete video plane with bounded temporary tiles.
///
/// # Errors
/// Rejects invalid or unqualified geometry and outputs above four million pixels.
pub fn image(source: &GrayImage, size: [u32; 2], plane: VideoPlane) -> io::Result<GrayImage> {
    if size.contains(&0) || u64::from(size[0]) * u64::from(size[1]) > 4 * 1024 * 1024 {
        return Err(invalid("Invalid bounded video plane size."));
    }
    let mut output = GrayImage::new(size[0], size[1]);
    for top in (0..size[1]).step_by(1920) {
        for left in (0..size[0]).step_by(1920) {
            let tile = region(
                source,
                size,
                [
                    left,
                    top,
                    (size[0] - left).min(1920),
                    (size[1] - top).min(1920),
                ],
                plane,
            )?;
            image::imageops::replace(&mut output, &tile, i64::from(left), i64::from(top));
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    fn check_regions(source: &GrayImage, size: [u32; 2], plane: VideoPlane, expected: &[u8]) {
        let [width, height] = size;
        for visible in [
            [0, 0, width.min(3), height.min(5)],
            [
                width - width.min(5),
                height - height.min(3),
                width.min(5),
                height.min(3),
            ],
            [
                width / 3,
                height / 4,
                (width - width / 3).min(7),
                (height - height / 4).min(11),
            ],
            [width - 1, height - 1, 1, 1],
            [0, 0, 0, height],
        ] {
            let [left, top, columns, rows] = visible;
            let actual = region(source, size, visible, plane).unwrap();
            let mut cropped = Vec::new();
            for row in top..top + rows {
                let start = (row * width + left) as usize;
                cropped.extend_from_slice(&expected[start..start + columns as usize]);
            }
            assert_eq!(actual.dimensions(), (columns, rows));
            assert_eq!(
                actual.into_raw(),
                cropped,
                "{size:?} region {visible:?} {plane:?}"
            );
        }
    }
    #[test]
    fn malformed_plane_regions_and_unqualified_cascades_are_rejected_before_output_allocation() {
        let source = GrayImage::from_pixel(2, 2, Luma([80]));
        for visible in [
            [u32::MAX, 0, 1, 1],
            [0, u32::MAX, 1, 1],
            [0, 0, 1921, 1],
            [0, 0, 1, 1921],
        ] {
            assert!(region(&source, [32, 24], visible, VideoPlane::Luma).is_err());
        }
        assert!(
            region(
                &GrayImage::new(0, 1),
                [1, 1],
                [0, 0, 1, 1],
                VideoPlane::Luma
            )
            .is_err()
        );
        assert_eq!(
            region(&source, [65_537, 2], [0, 0, 1, 1], VideoPlane::Luma)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Unsupported
        );
        assert!(coefficients(4096, 16, 4, 1 << 14, 128).is_err());
    }
    fn yuv_planes(width: u32, height: u32, pattern: u64) -> Vec<GrayImage> {
        (0..3)
            .map(|p| {
                GrayImage::from_fn(
                    if p == 0 { width } else { width / 2 },
                    if p == 0 { height } else { height / 2 },
                    |x, y| {
                        Luma([u8::try_from(if pattern == 0 {
                            (x * 73 + y * 29 + p * 41 + (x * y % 17) * 13) % 256
                        } else if (x + y + p) % 2 == 0 {
                            0
                        } else {
                            255
                        })
                        .unwrap()])
                    },
                )
            })
            .collect()
    }
    #[test]
    fn yuv420_scaling_matches_independent_reference_pixels() {
        let sources: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/swscale-yuv420.json")).unwrap();
        let mut failures = 0;
        let mut maximum = 0;
        for source in sources {
            let [width, height] = std::array::from_fn(|i| {
                u32::try_from(source["size"][i].as_u64().unwrap()).unwrap()
            });
            let pattern = source["pattern"].as_u64().unwrap();
            let planes = yuv_planes(width, height, pattern);
            let chroma = if source["chroma_left"] == true {
                VideoPlane::ChromaLeft
            } else {
                VideoPlane::ChromaCenter
            };
            let mut source_hash = Sha256::new();
            for plane in &planes {
                source_hash.update(plane.as_raw());
            }
            assert_eq!(
                format!("{:x}", source_hash.finalize()),
                source["source_sha256"].as_str().unwrap()
            );
            for case in source["cases"].as_array().unwrap() {
                let size = std::array::from_fn(|i| {
                    u32::try_from(case["size"][i].as_u64().unwrap()).unwrap()
                });
                let mut actual = Vec::new();
                for (index, plane) in planes.iter().enumerate() {
                    actual.extend(
                        scale(
                            plane,
                            if index == 0 {
                                size
                            } else {
                                size.map(|v| v / 2)
                            },
                            if index == 0 { VideoPlane::Luma } else { chroma },
                        )
                        .unwrap()
                        .into_raw(),
                    );
                }
                let expected: Vec<u8> = case["pixels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
                    .collect();
                let mut at = 0;
                for (index, source_plane) in planes.iter().enumerate() {
                    let plane_size = if index == 0 {
                        size
                    } else {
                        size.map(|v| v / 2)
                    };
                    let length = (plane_size[0] * plane_size[1]) as usize;
                    check_regions(
                        source_plane,
                        plane_size,
                        if index == 0 { VideoPlane::Luma } else { chroma },
                        &expected[at..at + length],
                    );
                    at += length;
                }
                if actual != expected {
                    failures += 1;
                    let difference = actual
                        .iter()
                        .zip(&expected)
                        .position(|(a, b)| a != b)
                        .unwrap();
                    maximum = maximum.max(
                        actual
                            .iter()
                            .zip(&expected)
                            .map(|(a, b)| a.abs_diff(*b))
                            .max()
                            .unwrap(),
                    );
                    if failures <= 10 {
                        eprintln!(
                            "{width}x{height} pattern {pattern} -> {size:?}, first difference {difference}: native {} reference {}",
                            actual[difference], expected[difference]
                        );
                    }
                }
            }
        }
        assert_eq!(
            failures, 0,
            "{failures} cases differ, maximum channel difference {maximum}"
        );
    }
    #[test]
    fn gray_scaling_matches_independent_reference_pixels() {
        let sources: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/swscale-gray.json")).unwrap();
        let mut failures = 0;
        let mut maximum = 0;
        for source in sources {
            let [width, height] = std::array::from_fn(|i| {
                u32::try_from(source["size"][i].as_u64().unwrap()).unwrap()
            });
            let pattern = source["pattern"].as_u64().unwrap();
            let image = GrayImage::from_fn(width, height, |x, y| {
                Luma([u8::try_from(match pattern {
                    0 => (x * 73 + y * 29 + (x * y % 17) * 13) % 256,
                    1 => {
                        if (x + y) % 2 == 0 {
                            0
                        } else {
                            255
                        }
                    }
                    _ => (x * 3 + y * 7) % 256,
                })
                .unwrap()])
            });
            assert_eq!(
                format!("{:x}", Sha256::digest(image.as_raw())),
                source["source_sha256"].as_str().unwrap()
            );
            for case in source["cases"].as_array().unwrap() {
                let size = std::array::from_fn(|i| {
                    u32::try_from(case["size"][i].as_u64().unwrap()).unwrap()
                });
                let actual = scale(&image, size, VideoPlane::Luma).unwrap().into_raw();
                let expected: Vec<u8> = case["pixels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
                    .collect();
                check_regions(&image, size, VideoPlane::Luma, &expected);
                if actual != expected {
                    failures += 1;
                    let difference = actual
                        .iter()
                        .zip(&expected)
                        .position(|(a, b)| a != b)
                        .unwrap();
                    maximum = maximum.max(
                        actual
                            .iter()
                            .zip(&expected)
                            .map(|(a, b)| a.abs_diff(*b))
                            .max()
                            .unwrap(),
                    );
                    if failures <= 10 {
                        eprintln!(
                            "{width}x{height} pattern {pattern} -> {size:?}, first difference {difference}: native {} reference {}",
                            actual[difference], expected[difference]
                        );
                    }
                }
            }
        }
        assert_eq!(
            failures, 0,
            "{failures} cases differ, maximum channel difference {maximum}"
        );
    }
}
