//! Convert an AVC MP4 using only the native path; never opens a panel.
use std::{
    error::Error,
    fs::{File, OpenOptions},
    io,
    path::PathBuf,
};
fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let input =
        PathBuf::from(args.next().ok_or_else(|| {
            io::Error::other("Pass INPUT.mp4 OUTPUT.mp4 [WIDTH HEIGHT ROTATION]")
        })?);
    let output = PathBuf::from(
        args.next()
            .ok_or_else(|| io::Error::other("Pass a new output path"))?,
    );
    let mut number = |default: u16| -> Result<u16, Box<dyn Error>> {
        args.next().map_or(Ok(default), |value| {
            Ok(value.to_str().ok_or("Expected a number")?.parse()?)
        })
    };
    let width = number(480)?;
    let height = number(480)?;
    let rotate = number(0)?;
    let destination = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&output)?;
    let start = std::time::Instant::now();
    match lumi_media::transcode::encode(File::open(input)?, destination, width, height, rotate) {
        Ok(file) => {
            file.sync_all()?;
            println!(
                "Prepared {} bytes in {:.3}s",
                file.metadata()?.len(),
                start.elapsed().as_secs_f64()
            );
        }
        Err(error) => {
            std::fs::remove_file(output)?;
            return Err(error.into());
        }
    }
    Ok(())
}
