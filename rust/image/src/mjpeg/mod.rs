//! Bounded full-range JPEG component decoding for the native MJPEG pipeline.
//! This uses video-reference IDCT rounding; still-image decoding stays separate.
mod header;
mod idct;
use image::GrayImage;
use libjpeg_turbo_rs::{ColorSpace, DecodeLimits, Decoder, api::coefficient::read_coefficients};
use std::io;
/// Native JPEG component sampling, with full-range Y/Cb/Cr samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sampling {
    S420,
    S422,
    S444,
}
impl Sampling {
    #[must_use]
    pub fn divisors(self) -> [u32; 2] {
        match self {
            Self::S420 => [2, 2],
            Self::S422 => [2, 1],
            Self::S444 => [1, 1],
        }
    }
}
/// Full-range decoded planes; no RGB conversion or premature range quantization.
pub struct Frame {
    pub planes: [GrayImage; 3],
    pub sampling: Sampling,
}
fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}
/// Decode one eight-bit single-scan baseline Huffman YCbCr JPEG packet using video IDCT semantics.
///
/// # Errors
/// Rejects unsupported precision/colorspace/sampling, compressed input over
/// 16 MiB, dimensions over 4096x2160, malformed data and inconsistent planes.
pub fn decode(bytes: &[u8]) -> io::Result<Frame> {
    std::panic::catch_unwind(|| decode_inner(bytes))
        .map_err(|_| invalid("Native MJPEG decoder rejected malformed input."))?
}
fn decode_inner(bytes: &[u8]) -> io::Result<Frame> {
    if bytes.is_empty() || bytes.len() > 16 * 1024 * 1024 {
        return Err(invalid("MJPEG packet must fit 16 MiB."));
    }
    let decoder = Decoder::new_with_limits(
        bytes,
        DecodeLimits {
            max_width: 4096,
            max_height: 2160,
            max_pixels: 4096 * 2160,
            max_scans: 8192,
            max_memory: Some(128 * 1024 * 1024),
        },
    )
    .map_err(invalid)?;
    let header = decoder.header();
    if decoder.has_multiple_scans()
        || decoder.is_arithmetic()
        || header.precision != 8
        || header.is_progressive
        || header.is_lossless
        || header.components.len() != 3
        || decoder.jpeg_color_space() != ColorSpace::YCbCr
    {
        return Err(invalid(
            "Only eight-bit single-scan baseline Huffman YCbCr MJPEG is qualified.",
        ));
    }
    let slots = header::quantization_slots(bytes)?;
    if header.components.iter().any(|component| {
        !slots
            .get(usize::from(component.quant_table_index))
            .copied()
            .unwrap_or(false)
    }) {
        return Err(invalid("Missing MJPEG quantization table."));
    }
    let components = &header.components;
    let y = &components[0];
    let uv = &components[1];
    if (uv.horizontal_sampling, uv.vertical_sampling)
        != (
            components[2].horizontal_sampling,
            components[2].vertical_sampling,
        )
        || uv.horizontal_sampling == 0
        || uv.vertical_sampling == 0
        || !y.horizontal_sampling.is_multiple_of(uv.horizontal_sampling)
        || !y.vertical_sampling.is_multiple_of(uv.vertical_sampling)
    {
        return Err(invalid("Unsupported MJPEG chroma sampling."));
    }
    let sampling = match (
        y.horizontal_sampling / uv.horizontal_sampling,
        y.vertical_sampling / uv.vertical_sampling,
    ) {
        (2, 2) => Sampling::S420,
        (2, 1) => Sampling::S422,
        (1, 1) => Sampling::S444,
        _ => return Err(invalid("Unsupported MJPEG luma sampling.")),
    };
    let (width, height) = (u32::from(header.width), u32::from(header.height));
    let coefficients = read_coefficients(bytes).map_err(invalid)?;
    if u32::from(coefficients.width) != width
        || u32::from(coefficients.height) != height
        || coefficients.effective_precision() != 8
        || coefficients.components.len() != 3
    {
        return Err(invalid("MJPEG coefficient geometry changed."));
    }
    let mut planes = Vec::with_capacity(3);
    for (p, component) in coefficients.components.iter().enumerate() {
        let [sx, sy] = if p == 0 { [1, 1] } else { sampling.divisors() };
        let (w, h) = (width.div_ceil(sx), height.div_ceil(sy));
        let expected = &components[p];
        if component.h_sampling != expected.horizontal_sampling
            || component.v_sampling != expected.vertical_sampling
            || component.blocks_x
                != width.div_ceil(8 * u32::from(y.horizontal_sampling)) as usize
                    * usize::from(expected.horizontal_sampling)
            || component.blocks_y
                != height.div_ceil(8 * u32::from(y.vertical_sampling)) as usize
                    * usize::from(expected.vertical_sampling)
            || component.blocks.len() != component.blocks_x * component.blocks_y
        {
            return Err(invalid("Invalid MJPEG coefficient plane."));
        }
        let quant = coefficients
            .quant_tables
            .get(usize::from(component.quant_table_index))
            .ok_or_else(|| invalid("Missing MJPEG quantization table."))?;
        let plane = decode_plane(component, quant, w, h);
        planes.push(plane);
    }
    Ok(Frame {
        planes: planes
            .try_into()
            .map_err(|_| invalid("Invalid MJPEG plane count."))?,
        sampling,
    })
}

fn decode_plane(
    component: &libjpeg_turbo_rs::api::coefficient::ComponentCoefficients,
    quant: &[u16; 64],
    w: u32,
    h: u32,
) -> GrayImage {
    let mut plane = GrayImage::new(w, h);
    for by in 0..component.blocks_y {
        for bx in 0..component.blocks_x {
            let mut block = [0_i16; 64];
            for (k, &coefficient) in component.blocks[by * component.blocks_x + bx]
                .iter()
                .enumerate()
            {
                let position = idct::ORDER[k];
                block[position] = coefficient.wrapping_mul(quant[position].cast_signed());
            }
            block[0] = block[0].wrapping_add(1024);
            let pixels = idct::idct(block);
            for y in 0..8 {
                for x in 0..8 {
                    let (px, py) = (bx * 8 + x, by * 8 + y);
                    if px < w as usize && py < h as usize {
                        plane.as_mut()[py * w as usize + px] = pixels[y * 8 + x];
                    }
                }
            }
        }
    }
    plane
}

#[cfg(test)]
mod tests;
