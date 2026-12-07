//! GIF RGB/chroma filtering and alpha composition before positioned upload.
use crate::frames::Source420;
use image::RgbaImage;
use std::{collections::BTreeMap, io};

/// Plain uploads discard alpha while retaining the decoder's transparent RGB,
/// then use the same qualified chroma filter with an opaque source.
pub(crate) fn opaque_frame(image: image::RgbImage) -> io::Result<rusty_h264_common::YuvFrame> {
    if !image.width().is_multiple_of(2) || !image.height().is_multiple_of(2) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Encoder frames must be even.",
        ));
    }
    let rgba = image::DynamicImage::ImageRgb8(image).into_rgba8();
    let planes = for_overlay(&rgba)?;
    Ok(rusty_h264_common::YuvFrame {
        width: usize::try_from(planes.width).map_err(io::Error::other)?,
        height: usize::try_from(planes.height).map_err(io::Error::other)?,
        y: planes.y,
        u: planes.u,
        v: planes.v,
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Byte channels are explicitly clamped; dimensions are bounded below.
pub(crate) fn for_overlay(image: &RgbaImage) -> io::Result<Source420> {
    let (width, height) = image.dimensions();
    if width == 0
        || height == 0
        || width > 65535
        || height > 65535
        || u64::from(width) * u64::from(height) > 4096 * 2160
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "GIF source requires nonzero bounded dimensions.",
        ));
    }
    let chroma_width = width.div_ceil(2);
    let chroma_height = height.div_ceil(2);
    let mut frame = Source420 {
        width,
        height,
        y: vec![16; (width * height) as usize],
        u: vec![128; (chroma_width * chroma_height) as usize],
        v: vec![128; (chroma_width * chroma_height) as usize],
    };
    for (index, pixel) in image.pixels().enumerate() {
        let [red, green, blue, alpha] = pixel.0.map(u32::from);
        let luma = ((16829 * red + 33039 * green + 6416 * blue + 32768) >> 16) + 16;
        frame.y[index] = ((luma * alpha + 16 * (255 - alpha) + 127) / 255).min(255) as u8;
    }
    let columns = (!width.is_multiple_of(2)).then(|| {
        (0..chroma_width)
            .map(|x| crate::resample::gif_chroma_weights(width, x))
            .collect::<Vec<_>>()
    });
    let mut rows: BTreeMap<u32, Vec<[f64; 2]>> = BTreeMap::new();
    for y in 0..chroma_height {
        let weights = crate::resample::gif_chroma_weights(height, y);
        let first = weights.first().map_or(0, |(row, _)| *row);
        rows.retain(|row, _| *row >= first);
        for &(row, _) in &weights {
            rows.entry(row)
                .or_insert_with(|| chroma_row(image, row, columns.as_deref()));
        }
        for x in 0..chroma_width {
            let mut alpha = 0;
            for dy in 0..2 {
                for dx in 0..2 {
                    alpha += u32::from(
                        image
                            .get_pixel((x * 2 + dx).min(width - 1), (y * 2 + dy).min(height - 1))
                            .0[3],
                    );
                }
            }
            alpha /= 4;
            let mut chroma = [0.0; 2];
            for &(row, weight) in &weights {
                let pixel = rows[&row][x as usize];
                for c in 0..2 {
                    chroma[c] += pixel[c] * weight;
                }
            }
            let output = chroma.map(|value| {
                let value = value.round().clamp(0.0, 255.0) as u32;
                ((value * alpha + 128 * (255 - alpha) + 127) / 255) as u8
            });
            let index = (y * chroma_width + x) as usize;
            frame.u[index] = output[0];
            frame.v[index] = output[1];
        }
    }
    Ok(frame)
}

fn chroma_row(image: &RgbaImage, y: u32, columns: Option<&[Vec<(u32, f64)>]>) -> Vec<[f64; 2]> {
    (0..image.width().div_ceil(2))
        .map(|x| {
            let mut rgb = [0.0; 3];
            if let Some(columns) = columns {
                for &(column, weight) in &columns[x as usize] {
                    let pixel = image.get_pixel(column, y).0;
                    for c in 0..3 {
                        rgb[c] += f64::from(if pixel[3] == 0 { 255 } else { pixel[c] }) * weight;
                    }
                }
            } else {
                for dx in 0..2 {
                    let pixel = image.get_pixel(x * 2 + dx, y).0;
                    for c in 0..3 {
                        rgb[c] += f64::from(if pixel[3] == 0 { 255 } else { pixel[c] }) / 2.0;
                    }
                }
            }
            let [r, g, b] = rgb;
            [
                (-9714.0 * r - 19071.0 * g + 28784.0 * b) / 65536.0 + 128.0,
                (28784.0 * r - 24103.0 * g - 4681.0 * b) / 65536.0 + 128.0,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_palette_colors_cannot_leak_into_black_canvas_and_sources_remain_bounded() {
        for rgb in [[255, 0, 0], [0, 255, 0], [255; 3]] {
            let image = RgbaImage::from_pixel(16, 12, image::Rgba([rgb[0], rgb[1], rgb[2], 0]));
            let frame = for_overlay(&image).unwrap();
            assert!(frame.y.iter().all(|value| *value == 16));
            assert!(frame.u.iter().chain(&frame.v).all(|value| *value == 128));
        }
        assert!(for_overlay(&RgbaImage::new(0, 2)).is_err());
        assert!(for_overlay(&RgbaImage::new(65536, 1)).is_err());
        let odd = for_overlay(&RgbaImage::new(3, 3)).unwrap();
        assert_eq!((odd.y.len(), odd.u.len(), odd.v.len()), (9, 4, 4));
    }
}
