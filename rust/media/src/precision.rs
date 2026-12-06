//! Keep decoded sample precision until the final panel-plane resize.
use image::{GrayImage, ImageBuffer, Luma, imageops};
use lumi_resample::VideoPlane;
use rusty_h264_common::YuvFrame;
use std::io;
pub(crate) enum Pixels {
    Eight(YuvFrame),
    Ten(TenFrame),
}
pub(crate) struct TenFrame {
    pub width: usize,
    pub height: usize,
    pub y: Vec<u16>,
    pub u: Vec<u16>,
    pub v: Vec<u16>,
}
impl Pixels {
    pub(crate) fn into_eight(self) -> io::Result<YuvFrame> {
        match self {
            Self::Eight(frame) => Ok(frame),
            Self::Ten(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Ten-bit frames require the precision-preserving preparation path.",
            )),
        }
    }
    pub(crate) fn dimensions(&self) -> io::Result<[u32; 2]> {
        let (width, height) = match self {
            Self::Eight(frame) => (frame.width, frame.height),
            Self::Ten(frame) => (frame.width, frame.height),
        };
        Ok([
            u32::try_from(width).map_err(io::Error::other)?,
            u32::try_from(height).map_err(io::Error::other)?,
        ])
    }
    pub(crate) fn rotate(self, angle: u16) -> io::Result<Self> {
        match self {
            Self::Eight(frame) => crate::transcode::rotate(frame, angle).map(Self::Eight),
            Self::Ten(frame) => frame.rotate(angle).map(Self::Ten),
        }
    }
    pub(crate) fn resize_eight(self, size: [u32; 2], chroma: VideoPlane) -> io::Result<YuvFrame> {
        match self {
            Self::Eight(frame) => crate::transcode::resize(frame, size[0], size[1], chroma),
            Self::Ten(frame) => frame.resize(size, chroma),
        }
    }
}
impl TenFrame {
    fn rotate(self, angle: u16) -> io::Result<Self> {
        if angle == 0 {
            return Ok(self);
        }
        let width = u32::try_from(self.width).map_err(io::Error::other)?;
        let height = u32::try_from(self.height).map_err(io::Error::other)?;
        let plane = |bytes, divisor| -> io::Result<Vec<u16>> {
            let image = ImageBuffer::<Luma<u16>, Vec<u16>>::from_raw(
                width / divisor,
                height / divisor,
                bytes,
            )
            .ok_or_else(|| io::Error::other("Invalid ten-bit rotation plane."))?;
            Ok(match angle {
                90 => imageops::rotate90(&image),
                180 => imageops::rotate180(&image),
                270 => imageops::rotate270(&image),
                _ => return Err(io::Error::other("Invalid ten-bit rotation.")),
            }
            .into_raw())
        };
        let (width, height) = if matches!(angle, 90 | 270) {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        Ok(Self {
            width,
            height,
            y: plane(self.y, 1)?,
            u: plane(self.u, 2)?,
            v: plane(self.v, 2)?,
        })
    }
    fn resize(self, size: [u32; 2], chroma: VideoPlane) -> io::Result<YuvFrame> {
        let source = [
            u32::try_from(self.width).map_err(io::Error::other)?,
            u32::try_from(self.height).map_err(io::Error::other)?,
        ];
        let plane = |bytes, divisor, phase, v_plane| -> io::Result<Vec<u8>> {
            let image = ImageBuffer::<Luma<u16>, Vec<u16>>::from_raw(
                source[0] / divisor,
                source[1] / divisor,
                bytes,
            )
            .ok_or_else(|| io::Error::other("Invalid ten-bit source plane."))?;
            convert(&image, size.map(|value| value / divisor), phase, v_plane)
                .map(GrayImage::into_raw)
        };
        Ok(YuvFrame {
            width: size[0] as usize,
            height: size[1] as usize,
            y: plane(self.y, 1, VideoPlane::Luma, false)?,
            u: plane(self.u, 2, chroma, false)?,
            v: plane(self.v, 2, chroma, true)?,
        })
    }
}
fn convert(
    source: &ImageBuffer<Luma<u16>, Vec<u16>>,
    size: [u32; 2],
    phase: VideoPlane,
    v_plane: bool,
) -> io::Result<GrayImage> {
    if size.contains(&0)
        || size[0] > 4096
        || size[1] > 4096
        || u64::from(size[0]) * u64::from(size[1]) > 4096 * 2160
    {
        return Err(io::Error::other("Unsupported ten-bit conversion geometry."));
    }
    let mut output = GrayImage::new(size[0], size[1]);
    for top in (0..size[1]).step_by(1920) {
        for left in (0..size[0]).step_by(1920) {
            let tile = lumi_resample::video_plane_10_region(
                source,
                size,
                [
                    left,
                    top,
                    (size[0] - left).min(1920),
                    (size[1] - top).min(1920),
                ],
                phase,
                v_plane,
            )?;
            imageops::replace(&mut output, &tile, i64::from(left), i64::from(top));
        }
    }
    Ok(output)
}
impl TenFrame {
    pub(crate) fn positioned(
        self,
        geometry: &crate::position::Geometry,
        panel: u16,
        chroma: VideoPlane,
    ) -> io::Result<YuvFrame> {
        let placement = geometry.placement(u32::from(panel))?;
        let origin = placement.origin.map(|value| value & !1);
        let width = u32::try_from(self.width).map_err(io::Error::other)?;
        let height = u32::try_from(self.height).map_err(io::Error::other)?;
        let plane = |data, divisor, background, phase, v_plane| -> io::Result<Vec<u8>> {
            let source = ImageBuffer::<Luma<u16>, Vec<u16>>::from_raw(
                width / divisor,
                height / divisor,
                data,
            )
            .ok_or_else(|| io::Error::other("Invalid positioned ten-bit plane."))?;
            let size = placement.size.map(|value| value.div_ceil(divisor));
            let panel_side = u32::from(panel) / divisor;
            let [px, py] = origin.map(|value| value / i64::from(divisor));
            let left = px.max(0);
            let top = py.max(0);
            let right = (px + i64::from(size[0])).min(i64::from(panel_side));
            let bottom = (py + i64::from(size[1])).min(i64::from(panel_side));
            let mut canvas = GrayImage::from_pixel(panel_side, panel_side, Luma([background]));
            if right > left && bottom > top {
                let convert = |value| u32::try_from(value).map_err(io::Error::other);
                let visible = [
                    convert(left - px)?,
                    convert(top - py)?,
                    convert(right - left)?,
                    convert(bottom - top)?,
                ];
                let sampled =
                    lumi_resample::video_plane_10_region(&source, size, visible, phase, v_plane)?;
                imageops::replace(&mut canvas, &sampled, left, top);
            }
            Ok(canvas.into_raw())
        };
        Ok(YuvFrame {
            width: usize::from(panel),
            height: usize::from(panel),
            y: plane(self.y, 1, 16, VideoPlane::Luma, false)?,
            u: plane(self.u, 2, 128, chroma, false)?,
            v: plane(self.v, 2, 128, chroma, true)?,
        })
    }
}

#[cfg(test)]
mod tests;
