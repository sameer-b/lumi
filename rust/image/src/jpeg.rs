use image::{DynamicImage, GrayImage, Limits, RgbImage};
use libjpeg_turbo_rs::{ColorSpace, DecodeLimits, Decoder, PixelFormat};
use std::io::{self, Read, Seek, SeekFrom};
const MAX_INPUT: u64 = 512 * 1024 * 1024;
fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
pub(super) fn decode(
    source: &mut (impl Read + Seek),
    limits: &Limits,
) -> io::Result<Option<DynamicImage>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_inner(source, limits)
    }))
    .map_err(|_| invalid("Native JPEG decoder rejected malformed input."))?
}
fn decode_inner(
    source: &mut (impl Read + Seek),
    limits: &Limits,
) -> io::Result<Option<DynamicImage>> {
    let start = source.stream_position()?;
    let length = source
        .seek(SeekFrom::End(0))?
        .checked_sub(start)
        .filter(|length| *length <= MAX_INPUT)
        .ok_or_else(|| invalid("JPEG input exceeds its 512 MiB limit."))?;
    source.seek(SeekFrom::Start(start))?;
    let length = usize::try_from(length).map_err(io::Error::other)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(io::Error::other)?;
    bytes.resize(length, 0);
    source.read_exact(&mut bytes)?;
    let resource = DecodeLimits {
        max_width: limits.max_image_width.unwrap_or(65_535) as usize,
        max_height: limits.max_image_height.unwrap_or(65_535) as usize,
        max_pixels: MAX_INPUT,
        max_scans: 8192,
        max_memory: Some(MAX_INPUT),
    };
    let mut decoder = Decoder::new_with_limits(&bytes, resource).map_err(io::Error::other)?;
    // Keep existing support for uncommon JPEG precisions until separately qualified.
    if decoder.header().precision != 8 {
        return Ok(None);
    }
    let gray = decoder.jpeg_color_space() == ColorSpace::Grayscale;
    let (width, height) = (decoder.output_width(), decoder.output_height());
    let output_bytes = u64::try_from(width)
        .ok()
        .and_then(|width| width.checked_mul(u64::try_from(height).ok()?))
        .and_then(|pixels| pixels.checked_mul(if gray { 1 } else { 3 }))
        .ok_or_else(|| invalid("JPEG output size overflow."))?;
    if limits.max_alloc.is_some_and(|limit| output_bytes > limit) {
        return Err(invalid("JPEG output exceeds its allocation limit."));
    }
    decoder.set_output_format(if gray {
        PixelFormat::Grayscale
    } else {
        PixelFormat::Rgb
    });
    decoder.set_block_smoothing(true);
    let pixels = decoder.decode_image().map_err(io::Error::other)?;
    if pixels.precision != 8 || pixels.width != width || pixels.height != height {
        return Err(invalid("JPEG output format changed."));
    }
    let width = u32::try_from(width).map_err(io::Error::other)?;
    let height = u32::try_from(height).map_err(io::Error::other)?;
    let image = if gray {
        DynamicImage::ImageLuma8(
            GrayImage::from_raw(width, height, pixels.data)
                .ok_or_else(|| invalid("Invalid JPEG grayscale output."))?,
        )
    } else {
        DynamicImage::ImageRgb8(
            RgbImage::from_raw(width, height, pixels.data)
                .ok_or_else(|| invalid("Invalid JPEG RGB output."))?,
        )
    };
    Ok(Some(image))
}
