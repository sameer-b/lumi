//! Ten-bit source planes retain precision through filtering and ordered dithering.
use super::{Filter, VideoPlane, coefficients, invalid};
use image::{GrayImage, ImageBuffer, Luma};
use std::{collections::BTreeMap, io};
type Source = ImageBuffer<Luma<u16>, Vec<u16>>;
const DITHER: [[i64; 8]; 8] = [
    [36, 68, 60, 92, 34, 66, 58, 90],
    [100, 4, 124, 28, 98, 2, 122, 26],
    [52, 84, 44, 76, 50, 82, 42, 74],
    [116, 20, 108, 12, 114, 18, 106, 10],
    [32, 64, 56, 88, 38, 70, 62, 94],
    [96, 0, 120, 24, 102, 6, 126, 30],
    [48, 80, 40, 72, 54, 86, 46, 78],
    [112, 16, 104, 8, 118, 22, 110, 14],
];
fn horizontal_row(
    source: &Source,
    row: usize,
    filters: &[Filter],
    left: u32,
    columns: u32,
) -> io::Result<Vec<i64>> {
    if row >= source.height() as usize {
        return Err(invalid("Ten-bit video filter exceeds source row."));
    }
    filters
        .iter()
        .skip(left as usize)
        .take(columns as usize)
        .map(|filter| {
            let mut sum = 0_i64;
            for (tap, weight) in filter.values.iter().copied().enumerate() {
                if weight == 0 {
                    continue;
                }
                let x = filter.start + tap;
                if x >= source.width() as usize {
                    return Err(invalid("Ten-bit video filter exceeds source column."));
                }
                sum += i64::from(source.get_pixel(x as u32, row as u32)[0]) * weight;
            }
            Ok((sum >> 9).min(32767))
        })
        .collect()
}
fn validate(source: &Source, size: [u32; 2], visible: [u32; 4]) -> io::Result<()> {
    let [left, top, columns, rows] = visible;
    if source.width() == 0
        || source.height() == 0
        || source.width() > 4096
        || source.height() > 4096
        || size.contains(&0)
        || columns > 1920
        || rows > 1920
        || left.checked_add(columns).is_none_or(|end| end > size[0])
        || top.checked_add(rows).is_none_or(|end| end > size[1])
    {
        return Err(invalid("Invalid bounded ten-bit video region."));
    }
    Ok(())
}
/// Resize a clipped ten-bit plane directly to eight-bit panel pixels.
/// `v_plane` selects the V plane's reference dither phase; it is false for Y/U.
///
/// # Errors
/// Rejects invalid regions/geometry, source values above 1023, excessive filter
/// support and visible allocations above 1920×1920. Chroma phases follow `plane`.
pub fn region_10(
    source: &Source,
    size: [u32; 2],
    visible: [u32; 4],
    plane: VideoPlane,
    v_plane: bool,
) -> io::Result<GrayImage> {
    validate(source, size, visible)?;
    let [left, top, columns, rows] = visible;
    if v_plane && plane == VideoPlane::Luma {
        return Err(invalid("V dither phase requires a chroma plane."));
    }
    if columns == 0 || rows == 0 {
        return Ok(GrayImage::new(columns, rows));
    }
    if source.as_raw().iter().any(|value| *value > 1023) {
        return Err(invalid("Ten-bit video sample exceeds 1023."));
    }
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
    let offset = if v_plane && source.dimensions() != (size[0], size[1]) {
        3
    } else {
        0
    };
    for (y, filter) in vertical
        .iter()
        .enumerate()
        .skip(top as usize)
        .take(rows as usize)
    {
        cache.retain(|row, _| *row >= filter.start);
        let fast = y + if plane == VideoPlane::Luma { 2 } else { 1 } < size[1] as usize;
        let single = filter.values.len() == 1;
        let dithers: Vec<_> = (left..left + columns)
            .map(|x| DITHER[y & 7][(x as usize + offset) & 7])
            .collect();
        let mut sums: Vec<_> = dithers
            .iter()
            .map(|dither| {
                if single {
                    *dither
                } else if fast {
                    (((filter.values.len() - 1) as i64 * 8) + dither) >> 4
                } else {
                    dither << 12
                }
            })
            .collect();
        for (tap, weight) in filter.values.iter().copied().enumerate() {
            if weight == 0 {
                continue;
            }
            let row = filter.start + tap;
            if !cache.contains_key(&row) {
                if cache.len() >= capacity {
                    cache.pop_first();
                }
                cache.insert(
                    row,
                    horizontal_row(source, row, &horizontal, left, columns)?,
                );
            }
            for (sum, value) in sums.iter_mut().zip(&cache[&row]) {
                *sum += if single {
                    *value
                } else if fast {
                    (value * weight) >> 16
                } else {
                    value * weight
                };
            }
        }
        let shift = if single {
            7
        } else if fast {
            3
        } else {
            19
        };
        for (x, sum) in sums.into_iter().enumerate() {
            output.put_pixel(
                x as u32,
                y as u32 - top,
                Luma([(sum >> shift).clamp(0, 255) as u8]),
            );
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests;
