//! Generate a public moving-pattern clip and an independently comparable I420 decode.

use lumi_media::video::encode_mp4;
use rusty_h264_common::YuvFrame;
use std::error::Error;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<(), Box<dyn Error>> {
    let destination = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| io::Error::other("Pass a new output.mp4 path"))?,
    );
    let started = Instant::now();
    let frames = (0..48).map(|index| {
        let mut frame = YuvFrame::black(480, 480);
        for y in 0..480 {
            for x in 0..480 {
                frame.y[y * 480 + x] =
                    16 + u8::try_from((x + y + index * 7) % 220).map_err(io::Error::other)?;
            }
        }
        frame.u.fill(96);
        frame.v.fill(160);
        Ok(frame)
    });
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&destination)?;
    let output = encode_mp4(output, frames, 480, 480)?;
    output.sync_all()?;
    let size = output.metadata()?.len();
    drop(output);
    println!(
        "Encoded 48 frames at 480x480: {size} bytes in {:.3}s",
        started.elapsed().as_secs_f64()
    );

    let mut input = mp4::Mp4Reader::read_header(File::open(&destination)?, size)?;
    let track = input
        .tracks()
        .get(&1)
        .ok_or_else(|| io::Error::other("Missing video track"))?;
    let mut annex_b = Vec::new();
    for parameter in [
        track.sequence_parameter_set()?,
        track.picture_parameter_set()?,
    ] {
        annex_b.extend_from_slice(&[0, 0, 0, 1]);
        annex_b.extend_from_slice(parameter);
    }
    for index in 1..=input.sample_count(1)? {
        let sample = input
            .read_sample(1, index)?
            .ok_or_else(|| io::Error::other("Missing encoded sample"))?;
        let mut bytes = sample.bytes.as_ref();
        while !bytes.is_empty() {
            let header: [u8; 4] = bytes
                .get(..4)
                .ok_or_else(|| io::Error::other("Truncated NAL length"))?
                .try_into()?;
            let end = 4 + usize::try_from(u32::from_be_bytes(header))?;
            annex_b.extend_from_slice(&[0, 0, 0, 1]);
            annex_b.extend_from_slice(
                bytes
                    .get(4..end)
                    .ok_or_else(|| io::Error::other("Truncated NAL"))?,
            );
            bytes = &bytes[end..];
        }
    }
    let mut raw_name = destination.into_os_string();
    raw_name.push(".rust-i420");
    let mut raw = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(PathBuf::from(raw_name))?;
    let decoded = rusty_h264_decoder::Decoder::new().decode_stream(&annex_b)?;
    if decoded.len() != 48 {
        return Err(io::Error::other("Decoded frame count changed").into());
    }
    for frame in decoded {
        raw.write_all(&frame.y)?;
        raw.write_all(&frame.u)?;
        raw.write_all(&frame.v)?;
    }
    raw.sync_all()?;
    Ok(())
}
