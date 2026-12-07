//! Share image limits and JPEG pixel behavior across media and Face rendering.
mod jpeg;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbImage};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
/// Decode with the caller's existing output/dimension limits.
/// Eight-bit JPEGs use the reference-compatible native decoder; other image
/// formats and JPEG precisions retain the image crate path.
///
/// # Errors
/// Returns bounded decode, malformed-input, allocation or I/O failures.
pub fn decode<R: Read + Seek>(source: R, limits: Limits) -> io::Result<DynamicImage> {
    let mut reader = ImageReader::new(BufReader::new(source)).with_guessed_format()?;
    if reader.format() == Some(ImageFormat::Jpeg) {
        let mut source = reader.into_inner();
        let start = source.stream_position()?;
        if let Some(image) = jpeg::decode(&mut source, &limits)? {
            return Ok(image);
        }
        source.seek(SeekFrom::Start(start))?;
        reader = ImageReader::with_format(source, ImageFormat::Jpeg);
    }
    reader.limits(limits);
    reader.decode().map_err(io::Error::other)
}
/// Encode standard 4:2:0 JPEG with reference integer DCT and marker defaults.
///
/// # Errors
/// Returns invalid geometry/quality, codec, or output errors.
pub fn write_jpeg(image: &RgbImage, mut output: impl Write, quality: u8) -> io::Result<()> {
    if image.width() == 0
        || image.height() == 0
        || image.width() > 65_500
        || image.height() > 65_500
        || quality > 100
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid JPEG encoding geometry or quality.",
        ));
    }
    let bytes = std::panic::catch_unwind(|| {
        libjpeg_turbo_rs::compress(
            image.as_raw(),
            image.width() as usize,
            image.height() as usize,
            libjpeg_turbo_rs::PixelFormat::Rgb,
            quality,
            libjpeg_turbo_rs::Subsampling::S420,
        )
    })
    .map_err(|_| io::Error::other("Native JPEG encoder rejected its input."))?
    .map_err(io::Error::other)?;
    output.write_all(&bytes)
}
#[cfg(test)]
mod tests;
