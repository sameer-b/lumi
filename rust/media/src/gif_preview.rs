//! Bounded GIF preview frames, Qt-compatible delays, and Netscape loop metadata.
use crate::position::{ImageSource, VideoLoop};
use std::{
    io::{self, BufReader, Read, Seek, SeekFrom},
    sync::Arc,
    time::{Duration, Instant},
};
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(crate) fn read(
    mut input: impl Read + Seek,
    cancelled: &mut dyn FnMut() -> bool,
) -> io::Result<VideoLoop> {
    let plays = loop_count(&mut input, cancelled)?;
    input.seek(SeekFrom::Start(0))?;
    let decoder = crate::gif_decode::Frames::open(input, crate::gif_decode::Mode::Preview)?;
    let [width, height] = decoder.dimensions();
    let mut frames = Vec::new();
    let mut frame_delays = Vec::new();
    let mut bytes = 0;
    let started = Instant::now();
    for frame in decoder {
        let frame = frame?;
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if started.elapsed() > Duration::from_secs(30) || frames.len() >= 4096 {
            return Err(invalid(
                "Animation preview exceeds its frame/time bound; direct upload remains available.",
            ));
        }
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let milliseconds = u64::from(numerator) / u64::from(denominator.max(1));
        // Qt's sub-20ms preview rule differs from FFmpeg's upload timing.
        frame_delays.push(Duration::from_millis(if milliseconds < 20 {
            100
        } else {
            milliseconds
        }));
        let image = ImageSource::preview_rgba(frame.into_buffer());
        let [w, h] = image.dimensions();
        bytes += u64::from(w) * u64::from(h) * 4;
        if bytes > 96 * 1024 * 1024 {
            return Err(invalid(
                "Animation preview exceeds 96 MiB; direct upload remains available.",
            ));
        }
        frames.push(Arc::new(image));
    }

    if frames.is_empty() {
        return Err(invalid("GIF has no display frames."));
    }
    Ok(VideoLoop {
        frames,
        frame_delays,
        plays,
        source: [width, height],
    })
}
fn loop_count(
    input: &mut (impl Read + Seek),
    cancelled: &mut dyn FnMut() -> bool,
) -> io::Result<Option<u32>> {
    if input.seek(SeekFrom::End(0))? > 512 * 1024 * 1024 {
        return Err(invalid("GIF preview input exceeds 512 MiB."));
    }
    input.seek(SeekFrom::Start(0))?;
    let mut reader = BufReader::new(input);
    let mut header = [0; 13];
    reader.read_exact(&mut header)?;
    let skip_table = |reader: &mut BufReader<_>, packed: u8| -> io::Result<()> {
        if packed & 0x80 != 0 {
            let mut table = [0; 768];
            let count = 3 * (1usize << (usize::from(packed & 7) + 1));
            reader.read_exact(&mut table[..count])?;
        }
        Ok(())
    };
    skip_table(&mut reader, header[10])?;
    let mut scratch = [0; 255];
    let started = Instant::now();
    for _ in 0..8_000_000 {
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if started.elapsed() > Duration::from_secs(5) {
            return Err(invalid("GIF metadata scan exceeded five seconds."));
        }
        let mut byte = [0];
        reader.read_exact(&mut byte)?;
        let extension = match byte[0] {
            0x3b => return Ok(Some(1)), // No loop extension: one pass, unlike infinite repeat=0.
            0x21 => {
                reader.read_exact(&mut byte)?;
                byte[0] == 0xff
            }
            0x2c => {
                let mut descriptor = [0; 9];
                reader.read_exact(&mut descriptor)?;
                skip_table(&mut reader, descriptor[8])?;
                reader.read_exact(&mut byte)?;
                false
            }
            _ => return Err(invalid("Invalid GIF block marker.")),
        };
        let mut application = false;
        let mut first = true;
        loop {
            reader.read_exact(&mut byte)?;
            let count = usize::from(byte[0]);
            if count == 0 {
                break;
            }
            reader.read_exact(&mut scratch[..count])?;
            if first && extension {
                application = matches!(&scratch[..count], b"NETSCAPE2.0" | b"ANIMEXTS1.0");
            } else if application && count == 3 && scratch[0] == 1 {
                let repeat = u16::from_le_bytes([scratch[1], scratch[2]]);
                return Ok(if repeat == 0 {
                    None
                } else {
                    Some(u32::from(repeat) + 1)
                });
            }
            first = false;
        }
    }
    Err(invalid("GIF metadata has too many blocks."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gif_preview_rejects_oversized_canvases_and_truncated_inputs_without_panicking() {
        let source = include_bytes!("../fixtures/gif-disposal/disposal-3333-opaque.gif");
        let mut oversized = source.to_vec();
        oversized[6..10].copy_from_slice(&[255; 4]);
        assert!(
            read(std::io::Cursor::new(oversized), &mut || false)
                .err()
                .unwrap()
                .to_string()
                .contains("allocation bound")
        );
        for length in 0..source.len() {
            assert!(
                std::panic::catch_unwind(|| {
                    let _ = read(std::io::Cursor::new(&source[..length]), &mut || false);
                })
                .is_ok(),
                "truncated prefix {length}"
            );
        }
    }
    #[test]
    fn oversized_frame_counts_are_rejected_instead_of_silently_truncating_a_gif() {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            for _ in 0..4097 {
                encoder
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255])),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(20, 1),
                    ))
                    .unwrap();
            }
        }
        assert!(
            read(std::io::Cursor::new(bytes), &mut || false)
                .err()
                .unwrap()
                .to_string()
                .contains("frame/time bound")
        );
    }
    #[test]
    fn gif_delays_and_repeat_counts_match_captured_qt_behavior() {
        for (bytes, plays) in [
            (
                include_bytes!("../fixtures/preview-once.gif").as_slice(),
                Some(1),
            ),
            (
                include_bytes!("../fixtures/preview-infinite.gif").as_slice(),
                None,
            ),
            (
                include_bytes!("../fixtures/preview-repeat-one.gif").as_slice(),
                Some(2),
            ),
            (
                include_bytes!("../fixtures/preview-repeat-two.gif").as_slice(),
                Some(3),
            ),
        ] {
            let animation = read(std::io::Cursor::new(bytes), &mut || false).unwrap();
            assert_eq!(animation.plays, plays);
            assert_eq!(animation.frames.len(), 2);
            assert_eq!(
                animation.frame_delays,
                vec![Duration::from_millis(100), Duration::from_millis(20)]
            );
            assert_eq!(animation.source, [16, 16]);
        }
        assert!(read(std::io::Cursor::new(b"GIF89a"), &mut || false).is_err());
        assert_eq!(
            read(
                std::io::Cursor::new(include_bytes!("../fixtures/preview-once.gif")),
                &mut || true
            )
            .err()
            .unwrap()
            .kind(),
            io::ErrorKind::Interrupted
        );
    }
}
