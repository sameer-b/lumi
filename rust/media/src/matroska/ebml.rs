//! Bounded EBML primitives; unknown sizes are restricted to Segment/Cluster.
use std::io::{self, Read, Seek, SeekFrom};
pub(super) fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
#[derive(Clone, Copy)]
pub(super) struct Element {
    pub id: u32,
    pub data: u64,
    pub end: u64,
    pub unknown: bool,
}
pub(super) struct Input<R> {
    pub source: R,
    pub length: u64,
    count: u32,
}
impl<R: Read + Seek> Input<R> {
    pub fn new(mut source: R) -> io::Result<Self> {
        let length = source.seek(SeekFrom::End(0))?;
        if !(8..=512 * 1024 * 1024).contains(&length) {
            return Err(invalid("Matroska source must fit 512 MiB."));
        }
        source.seek(SeekFrom::Start(0))?;
        Ok(Self {
            source,
            length,
            count: 0,
        })
    }
    pub fn position(&mut self) -> io::Result<u64> {
        self.source.stream_position()
    }
    pub fn seek(&mut self, position: u64) -> io::Result<()> {
        if position > self.length {
            return Err(invalid("EBML seek exceeds source."));
        }
        self.source.seek(SeekFrom::Start(position))?;
        Ok(())
    }
    pub fn vint(&mut self, keep_marker: bool, max: u32) -> io::Result<(u64, u32, bool)> {
        let mut byte = [0];
        self.source.read_exact(&mut byte)?;
        if byte[0] == 0 {
            return Err(invalid("Invalid zero EBML VINT marker."));
        }
        let width = byte[0].leading_zeros() + 1;
        if width > max {
            return Err(invalid("EBML VINT exceeds its width bound."));
        }
        let marker = 1u8 << (8 - width);
        let mut value = u64::from(if keep_marker {
            byte[0]
        } else {
            byte[0] & !marker
        });
        for _ in 1..width {
            self.source.read_exact(&mut byte)?;
            value = (value << 8) | u64::from(byte[0]);
        }
        let unknown = !keep_marker && value == ((1u64 << (7 * width)) - 1);
        Ok((value, width, unknown))
    }
    pub fn next(&mut self, parent_end: u64) -> io::Result<Option<Element>> {
        let position = self.position()?;
        if position == parent_end {
            return Ok(None);
        }
        if position > parent_end || parent_end > self.length {
            return Err(invalid("EBML element exceeds parent."));
        }
        self.count += 1;
        if self.count > 2_000_000 {
            return Err(invalid("Matroska has too many elements."));
        }
        let (id, _, _) = self.vint(true, 4)?;
        let (size, _, unknown) = self.vint(false, 8)?;
        let data = self.position()?;
        let id = u32::try_from(id).map_err(io::Error::other)?;
        if unknown && !matches!(id, 0x1853_8067 | 0x1f43_b675) {
            return Err(invalid("Unsupported unknown-size EBML element."));
        }
        let end = if unknown {
            parent_end
        } else {
            data.checked_add(size)
                .ok_or_else(|| invalid("EBML size overflow."))?
        };
        if data > parent_end || end > parent_end {
            return Err(invalid("Truncated EBML element."));
        }
        Ok(Some(Element {
            id,
            data,
            end,
            unknown,
        }))
    }
    pub fn bytes(&mut self, element: Element, limit: usize) -> io::Result<Vec<u8>> {
        let size = usize::try_from(element.end - element.data).map_err(io::Error::other)?;
        if element.unknown || size > limit {
            return Err(invalid("Matroska metadata exceeds its bound."));
        }
        self.seek(element.data)?;
        let mut data = vec![0; size];
        self.source.read_exact(&mut data)?;
        Ok(data)
    }
    pub fn unsigned(&mut self, element: Element) -> io::Result<u64> {
        Ok(self
            .bytes(element, 8)?
            .iter()
            .fold(0, |value, byte| (value << 8) | u64::from(*byte)))
    }
    pub fn string(&mut self, element: Element) -> io::Result<String> {
        let bytes = self.bytes(element, 256 * 1024)?;
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        Ok(text.trim_end_matches('\0').to_owned())
    }
    pub fn children(&mut self, element: Element) -> io::Result<Vec<Element>> {
        if element.end - element.data > 16 * 1024 * 1024 {
            return Err(invalid("Matroska metadata master exceeds 16 MiB."));
        }
        self.seek(element.data)?;
        let mut result = Vec::new();
        while let Some(child) = self.next(element.end)? {
            if result.len() >= 65536 {
                return Err(invalid("Too many metadata child elements."));
            }
            self.seek(child.end)?;
            result.push(child);
        }
        Ok(result)
    }
}
