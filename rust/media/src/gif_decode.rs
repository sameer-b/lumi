//! Streaming palette composition with explicit preview/upload background policy.
use image::{Rgba, RgbaImage};
use std::{
    io::{self, Read},
    time::{Duration, Instant},
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Preview,
    Upload,
}
pub(crate) struct Frames<R: Read> {
    decoder: gif::Decoder<std::io::Take<R>>,
    canvas: RgbaImage,
    palette: Vec<u8>,
    background: Option<usize>,
    mode: Mode,
    count: u64,
    deadline: Instant,
    done: bool,
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
impl<R: Read> Frames<R> {
    pub(crate) fn open(input: R, mode: Mode) -> io::Result<Self> {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        options.set_memory_limit(gif::MemoryLimit::Bytes(
            std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap(),
        ));
        let decoder = options
            .read_info(input.take(512 * 1024 * 1024 + 1))
            .map_err(io::Error::other)?;
        let width = u32::from(decoder.width());
        let height = u32::from(decoder.height());
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) * 4 > 128 * 1024 * 1024
        {
            return Err(invalid("GIF canvas exceeds its allocation bound."));
        }
        let palette = decoder.global_palette().unwrap_or_default().to_vec();
        let background = decoder.bg_color();
        Ok(Self {
            decoder,
            canvas: RgbaImage::new(width, height),
            palette,
            background,
            mode,
            count: 0,
            deadline: Instant::now()
                + Duration::from_secs(if mode == Mode::Preview { 30 } else { 600 }),
            done: false,
        })
    }
    pub(crate) fn dimensions(&self) -> [u32; 2] {
        [self.canvas.width(), self.canvas.height()]
    }
    fn frame(&mut self) -> io::Result<Option<image::Frame>> {
        let Some(frame) = self.decoder.read_next_frame().map_err(io::Error::other)? else {
            return Ok(None);
        };
        if Instant::now() > self.deadline
            || self.count
                >= if self.mode == Mode::Preview {
                    4096
                } else {
                    1_000_000
                }
        {
            return Err(invalid("GIF exceeds its frame/time bound."));
        }
        if frame.width == 0 || frame.height == 0 {
            return Err(invalid("GIF frame cannot be empty."));
        }
        let (width, height) = self.canvas.dimensions();
        let table = frame.palette.as_deref().unwrap_or(&self.palette);
        let background = if frame.transparent.is_some() {
            if self.mode == Mode::Preview {
                Rgba([0, 0, 0, 0])
            } else {
                Rgba([255, 255, 255, 0])
            }
        } else {
            let color = self
                .background
                .and_then(|index| table.get(index * 3..index * 3 + 3));
            Rgba(color.map_or([0, 0, 0, 255], |rgb| [rgb[0], rgb[1], rgb[2], 255]))
        };
        if self.count == 0 {
            // Qt's full first opaque frame saves an opaque black prior canvas;
            // FFmpeg restores the declared background instead. Keep policies explicit.
            let initial = if self.mode == Mode::Preview
                && frame.transparent.is_none()
                && frame.left == 0
                && frame.top == 0
                && u32::from(frame.width) == width
                && u32::from(frame.height) == height
            {
                Rgba([0, 0, 0, 255])
            } else {
                background
            };
            self.canvas.pixels_mut().for_each(|pixel| *pixel = initial);
        }
        let previous =
            (frame.dispose == gif::DisposalMethod::Previous).then(|| self.canvas.clone());
        let frame_width = usize::from(frame.width);
        for (index, pixel) in frame.buffer.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] != 0 {
                let x = u32::from(frame.left)
                    + u32::try_from(index % frame_width).map_err(io::Error::other)?;
                let y = u32::from(frame.top)
                    + u32::try_from(index / frame_width).map_err(io::Error::other)?;
                if x < width && y < height {
                    self.canvas.put_pixel(x, y, Rgba(*pixel));
                }
            }
        }
        let output = image::Frame::from_parts(
            self.canvas.clone(),
            0,
            0,
            image::Delay::from_numer_denom_ms(u32::from(frame.delay) * 10, 1),
        );
        match frame.dispose {
            gif::DisposalMethod::Previous => {
                self.canvas = previous.expect("previous canvas was retained");
            }
            gif::DisposalMethod::Background => {
                for y in u32::from(frame.top)
                    ..(u32::from(frame.top) + u32::from(frame.height)).min(height)
                {
                    for x in u32::from(frame.left)
                        ..(u32::from(frame.left) + u32::from(frame.width)).min(width)
                    {
                        self.canvas.put_pixel(x, y, background);
                    }
                }
            }
            _ => {}
        }
        self.count += 1;
        Ok(Some(output))
    }
}
impl<R: Read> Iterator for Frames<R> {
    type Item = io::Result<image::Frame>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.frame() {
            Ok(Some(frame)) => Some(Ok(frame)),
            Ok(None) => {
                self.done = true;
                None
            }
            Err(error) => {
                self.done = true;
                Some(Err(error))
            }
        }
    }
}
