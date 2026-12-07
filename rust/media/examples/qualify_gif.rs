//! Generate an animation with short, zero, and variable delays for comparison.
use std::error::Error;
use std::fs::OpenOptions;
use std::io::{self, BufReader};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| io::Error::other("Pass an existing empty output directory"))?,
    );
    let source_path = directory.join("timing.gif");
    let source = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&source_path)?;
    let mut encoder = image::codecs::gif::GifEncoder::new(source);
    encoder.set_repeat(image::codecs::gif::Repeat::Infinite)?;
    for (index, delay) in [0, 10, 20, 30, 50, 70, 100, 250, 1250]
        .into_iter()
        .enumerate()
    {
        let value = u8::try_from(index * 25)?;
        encoder.encode_frame(image::Frame::from_parts(
            image::RgbaImage::from_pixel(16, 16, image::Rgba([value, value, value, 255])),
            0,
            0,
            image::Delay::from_numer_denom_ms(delay, 1),
        ))?;
    }
    drop(encoder);
    let source = BufReader::new(std::fs::File::open(source_path)?);
    let output = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(directory.join("timing.native.mp4"))?;
    lumi_media::frames::encode_gif(source, output, 16, 16, 0)?.sync_all()?;
    Ok(())
}
