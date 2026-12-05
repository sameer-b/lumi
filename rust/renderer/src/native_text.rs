//! Bounded text shaping and rasterization through safe system font wrappers.
use crate::{RenderError, invalid};
use freetype::{bitmap::PixelMode, face::LoadFlag};
use sha2::{Digest, Sha256};
mod engine;
use std::{collections::BTreeMap, sync::Arc};

const MAX_MASK_BYTES: usize = 8 * 1024 * 1024;
const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 32;
#[derive(Debug)]
pub(super) struct Mask {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    pub offset: [i32; 2],
}
pub(super) struct Font {
    fingerprint: String,
    bytes: Arc<[u8]>,
    instance: Option<lumi_face_core::font_instance::NamedInstance>,
    cache: BTreeMap<(u32, String), MaskEntry>,
    clock: u64,
    cache_bytes: usize,
}
struct MaskEntry {
    mask: Arc<Mask>,
    used: u64,
}
impl Font {
    pub fn new(bytes: &[u8], regular: bool) -> Result<Self, RenderError> {
        // The parser validates the font even when the file-default style is used.
        let instance = lumi_face_core::font_instance::named_instance(bytes, "Regular")
            .map_err(native_error)?;
        Ok(Self {
            fingerprint: format!("{:x}", Sha256::digest(bytes)),
            bytes: Arc::from(bytes),
            instance: regular.then_some(instance).flatten(),
            cache: BTreeMap::new(),
            clock: 0,
            cache_bytes: 0,
        })
    }
    pub fn raster(&mut self, text: &str, size: u32) -> Result<Arc<Mask>, RenderError> {
        if !(1..=512).contains(&size) || text.chars().count() > 4096 {
            return Err(invalid("Text or font size exceeds the rendering limit."));
        }
        self.clock = self.clock.wrapping_add(1);
        if self.clock == 0 {
            self.cache.clear();
            self.cache_bytes = 0;
        }
        let key = (size, text.to_owned());
        if let Some(entry) = self.cache.get_mut(&key) {
            entry.used = self.clock;
            return Ok(Arc::clone(&entry.mask));
        }
        let mask = Arc::new(self.decode(text, size)?);
        let cost = mask.pixels.len() + key.1.len();
        while !self.cache.is_empty()
            && (self.cache.len() >= MAX_CACHE_ENTRIES || self.cache_bytes + cost > MAX_CACHE_BYTES)
        {
            let oldest = self
                .cache
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
                .ok_or_else(|| invalid("Mask cache eviction invariant failed."))?;
            if let Some(old) = self.cache.remove(&oldest) {
                self.cache_bytes -= old.mask.pixels.len() + oldest.1.len();
            }
        }
        self.cache_bytes += cost;
        self.cache.insert(
            key,
            MaskEntry {
                mask: Arc::clone(&mask),
                used: self.clock,
            },
        );
        Ok(mask)
    }
    fn decode(&self, text: &str, size: u32) -> Result<Mask, RenderError> {
        if text.is_empty() {
            return Ok(Mask {
                width: 0,
                height: 0,
                pixels: Vec::new(),
                offset: [0, 0],
            });
        }
        engine::with_face(self, size, |face| self.decode_with_face(face, text, size))
    }
    fn decode_with_face(
        &self,
        face: &freetype::Face<Arc<[u8]>>,
        text: &str,
        size: u32,
    ) -> Result<Mask, RenderError> {
        let hb_face = harfbuzz_rs::Face::from_bytes(&self.bytes, 0);
        let mut hb_font = harfbuzz_rs::Font::new(hb_face);
        let scale = i32::try_from(size * 64).map_err(native_error)?;
        hb_font.set_scale(scale, scale);
        let variations: Vec<_> = self
            .instance
            .iter()
            .flat_map(|instance| instance.coordinates.iter())
            .map(|(tag, value)| harfbuzz_rs::Variation::new(tag, *value))
            .collect();
        hb_font.set_variations(&variations);
        let shaped = shape_with_freetype_advances(face, hb_font.to_shared(), text)?;
        let mut cursor = 0_i64;
        let (mut left, mut right, mut bottom, mut top) = (0_i64, 0_i64, 0_i64, 0_i64);
        let mut glyphs = Vec::new();
        let mut bitmap_bytes = 0_usize;
        for pos in shaped {
            face.load_glyph(pos.id, LoadFlag::RENDER)
                .map_err(native_error)?;
            let glyph = face.glyph();
            let bitmap = glyph.bitmap();
            let width = usize::try_from(bitmap.width()).map_err(native_error)?;
            let height = usize::try_from(bitmap.rows()).map_err(native_error)?;
            let pitch = usize::try_from(bitmap.pitch()).map_err(native_error)?;
            let bytes = pitch
                .checked_mul(height)
                .ok_or_else(|| invalid("Glyph allocation overflow."))?;
            bitmap_bytes = bitmap_bytes
                .checked_add(bytes)
                .ok_or_else(|| invalid("Text allocation overflow."))?;
            if pitch < width
                || bytes > bitmap.buffer().len()
                || bitmap_bytes > MAX_CACHE_BYTES
                || (width > 0
                    && height > 0
                    && bitmap.pixel_mode().map_err(native_error)? != PixelMode::Gray)
            {
                return Err(invalid(
                    "Glyph bitmap is unsupported or exceeds its allocation limit.",
                ));
            }
            let x = pixel(cursor + i64::from(pos.x_offset));
            let y = pixel(i64::from(pos.y_offset));
            cursor += i64::from(pos.advance);
            right = right.max(pixel(cursor));
            let x = x + i64::from(glyph.bitmap_left());
            let y = y + i64::from(glyph.bitmap_top());
            left = left.min(x);
            right = right.max(x + i64::from(bitmap.width()));
            top = top.max(y);
            bottom = bottom.min(y - i64::from(bitmap.rows()));
            glyphs.push(RasterGlyph {
                x,
                y,
                width,
                height,
                pitch,
                data: bitmap.buffer()[..bytes].to_vec(),
            });
        }
        let ascender = face
            .size_metrics()
            .ok_or_else(|| invalid("Font size metrics are unavailable."))?
            .ascender;
        // FreeType uses C long, which has different widths across targets.
        #[allow(clippy::unnecessary_cast)]
        let ascender = ascender as i64;
        let offset = [
            i32::try_from(left).map_err(native_error)?,
            i32::try_from(pixel(ascender) - top).map_err(native_error)?,
        ];
        compose(glyphs, [left, right, bottom, top], offset)
    }
}
struct RasterGlyph {
    x: i64,
    y: i64,
    width: usize,
    height: usize,
    pitch: usize,
    data: Vec<u8>,
}
fn compose(
    glyphs: Vec<RasterGlyph>,
    bounds: [i64; 4],
    offset: [i32; 2],
) -> Result<Mask, RenderError> {
    let [left, right, bottom, top] = bounds;
    let width = usize::try_from(right - left).map_err(native_error)?;
    let height = usize::try_from(top - bottom).map_err(native_error)?;
    let area = width
        .checked_mul(height)
        .filter(|area| *area <= MAX_MASK_BYTES)
        .ok_or_else(|| invalid("Text mask exceeds its allocation limit."))?;
    let mut pixels = vec![0_u8; area];
    for RasterGlyph {
        x,
        y,
        width: w,
        height: h,
        pitch,
        data,
    } in glyphs
    {
        let x = usize::try_from(x - left).map_err(native_error)?;
        let y = usize::try_from(top - y).map_err(native_error)?;
        if x + w > width || y + h > height {
            return Err(invalid("Glyph escapes the computed text bounds."));
        }
        for row in 0..h {
            for col in 0..w {
                let dest = (y + row) * width + x + col;
                let alpha = u32::from(data[row * pitch + col]);
                let temp = u32::from(pixels[dest]) * (255 - alpha) + 128;
                pixels[dest] =
                    u8::try_from(alpha + ((temp + (temp >> 8)) >> 8)).map_err(native_error)?;
            }
        }
    }
    Ok(Mask {
        width,
        height,
        pixels,
        offset,
    })
}

fn pixel(value: i64) -> i64 {
    (value + 32) >> 6
}

fn native_error(error: impl std::fmt::Display) -> RenderError {
    invalid(error.to_string())
}

struct FontAdvances(BTreeMap<u32, i32>);
impl harfbuzz_rs::FontFuncs for FontAdvances {
    fn get_glyph_h_advance(&self, font: &harfbuzz_rs::Font<'_>, glyph: u32) -> i32 {
        self.0.get(&glyph).copied().unwrap_or_else(|| {
            font.parent()
                .map_or(0, |parent| parent.get_glyph_h_advance(glyph))
        })
    }
}
fn shape_with_freetype_advances(
    face: &freetype::Face<Arc<[u8]>>,
    font: harfbuzz_rs::Shared<harfbuzz_rs::Font<'_>>,
    text: &str,
) -> Result<Vec<PositionedGlyph>, RenderError> {
    let initial = shape_runs(&font, text)?;
    let mut advances = BTreeMap::new();
    let mut changed = false;
    for glyph in &initial {
        if advances.contains_key(&glyph.id) {
            continue;
        }
        face.load_glyph(glyph.id, LoadFlag::NO_HINTING)
            .map_err(native_error)?;
        // FreeType's unhinted 26.6 advance retains variable-font rounding
        // that differs from scaling hmtx or its 16.16 linear value directly.
        let advance =
            i32::try_from(face.glyph().advance().x.unsigned_abs()).map_err(native_error)?;
        changed |= advance != font.get_glyph_h_advance(glyph.id);
        advances.insert(glyph.id, advance);
    }
    if !changed {
        return Ok(initial);
    }
    let mut child = harfbuzz_rs::Font::create_sub_font(font);
    child.set_font_funcs(FontAdvances(advances));
    shape_runs(&child, text)
}

struct PositionedGlyph {
    id: u32,
    advance: i32,
    x_offset: i32,
    y_offset: i32,
}
fn shape_runs(
    font: &harfbuzz_rs::Font<'_>,
    text: &str,
) -> Result<Vec<PositionedGlyph>, RenderError> {
    use unicode_script::{Script, UnicodeScript};
    let bidi = unicode_bidi::BidiInfo::new(text, None);
    let mut scripts: Vec<_> = text.char_indices().map(|(i, c)| (i, c.script())).collect();
    let mut previous = Script::Unknown;
    for (_, script) in &mut scripts {
        if matches!(*script, Script::Common | Script::Inherited) {
            *script = previous;
        } else {
            previous = *script;
        }
    }
    let mut next = Script::Unknown;
    for (_, script) in scripts.iter_mut().rev() {
        if *script == Script::Unknown {
            *script = next;
        } else {
            next = *script;
        }
    }
    let mut glyphs = Vec::new();
    for paragraph in &bidi.paragraphs {
        let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
        for run in runs {
            let rtl = levels[run.start].is_rtl();
            let mut pieces: Vec<(std::ops::Range<usize>, Script)> = Vec::new();
            let first = scripts.partition_point(|(offset, _)| *offset < run.start);
            for (offset, script) in scripts[first..]
                .iter()
                .take_while(|(offset, _)| *offset < run.end)
            {
                if let Some((range, previous)) = pieces.last_mut()
                    && previous == script
                {
                    range.end = *offset + text[*offset..].chars().next().unwrap().len_utf8();
                    continue;
                }
                pieces.push((
                    *offset..*offset + text[*offset..].chars().next().unwrap().len_utf8(),
                    *script,
                ));
            }
            if rtl {
                pieces.reverse();
            }
            for (range, script) in pieces {
                let direction = if rtl {
                    harfbuzz_rs::Direction::Rtl
                } else {
                    harfbuzz_rs::Direction::Ltr
                };
                let buffer = harfbuzz_rs::UnicodeBuffer::new()
                    .add_str(&text[range])
                    .set_direction(direction)
                    .set_script(harfbuzz_rs::Tag(script.as_iso15924_tag()));
                let shaped = harfbuzz_rs::shape(font, buffer, &[]);
                // Empty native buffers must be checked before this wrapper's
                // accessors construct slices from potentially null pointers.
                if shaped.is_empty() {
                    continue;
                }
                if glyphs.len() + shaped.len() > 8192 {
                    return Err(invalid("Shaped text exceeds the glyph limit."));
                }
                glyphs.extend(
                    shaped
                        .get_glyph_infos()
                        .iter()
                        .zip(shaped.get_glyph_positions())
                        .map(|(info, pos)| PositionedGlyph {
                            id: info.codepoint,
                            advance: pos.x_advance,
                            x_offset: pos.x_offset,
                            y_offset: pos.y_offset,
                        }),
                );
            }
        }
    }
    Ok(glyphs)
}

pub(super) fn paint_pixel(destination: &mut [u8], color: [u8; 4], coverage: u8) {
    if coverage == 0 {
        return;
    }
    if destination[3] == 0 {
        destination[..3].copy_from_slice(&color[..3]);
        let value = u32::from(color[3]) * u32::from(coverage) + 128;
        destination[3] = ((value + (value >> 8)) >> 8) as u8;
        return;
    }
    for (channel, source) in color.iter().enumerate() {
        let value = u32::from(destination[channel]) * (255 - u32::from(coverage))
            + u32::from(*source) * u32::from(coverage)
            + 128;
        destination[channel] = ((value + (value >> 8)) >> 8) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_can_move_threads_without_moving_native_handles_or_losing_owned_pixels() {
        let mut font =
            Font::new(lumi_face_core::font_catalog::bytes("inter").unwrap(), true).unwrap();
        let original = font.raster("12:34 PM", 32).unwrap();
        font.cache.clear();
        font.cache_bytes = 0;
        let moved = std::thread::spawn(move || font.raster("12:34 PM", 32))
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(moved.pixels, original.pixels);
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/text-reference/cases.json")).unwrap();
        let expected = cases
            .iter()
            .find(|case| {
                case["font"] == "inter"
                    && case["style"] == "Regular"
                    && case["size"] == 32
                    && case["text"] == "12:34 PM"
            })
            .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&moved.pixels)),
            expected["sha256"].as_str().unwrap()
        );
    }
    #[test]
    fn mask_paint_matches_5000_independent_pillow_bitmap_pixels() {
        let data = include_bytes!("../fixtures/text-mask-paint.rgba");
        assert_eq!(data.len(), 5000 * 13);
        let (records, remainder) = data.as_chunks::<13>();
        assert_eq!(remainder, &[] as &[u8]);
        for record in records {
            let mut destination: [u8; 4] = record[..4].try_into().unwrap();
            paint_pixel(
                &mut destination,
                record[4..8].try_into().unwrap(),
                record[8],
            );
            assert_eq!(destination, record[9..13], "{record:?}");
        }
    }
    #[test]
    fn invalid_inputs_reject_and_cached_masks_remain_bounded_and_owned() {
        fn assert_send<T: Send>() {}
        assert_send::<Font>();
        assert!(Font::new(b"invalid", true).is_err());
        let mut font =
            Font::new(lumi_face_core::font_catalog::bytes("inter").unwrap(), true).unwrap();
        assert!(font.raster("clock", 0).is_err());
        assert!(font.raster("clock", 513).is_err());
        assert!(font.raster(&"x".repeat(4097), 32).is_err());
        assert!(font.raster(&"W".repeat(4096), 512).is_err());
        let retained = font.raster("12:34 PM", 32).unwrap();
        assert!(Arc::ptr_eq(
            &retained,
            &font.raster("12:34 PM", 32).unwrap()
        ));
        let pixels = retained.pixels.clone();
        for value in 0..100 {
            font.raster(&format!("clock {value}"), 32).unwrap();
        }
        assert!(font.cache.len() <= MAX_CACHE_ENTRIES && font.cache_bytes <= MAX_CACHE_BYTES);
        assert_eq!(retained.pixels, pixels);
        font.raster("12:34 PM", 32).unwrap();
        font.clock = u64::MAX;
        assert_eq!(font.raster("12:34 PM", 32).unwrap().pixels, pixels);
        assert_eq!(font.raster("", 32).unwrap().pixels.len(), 0);
    }
}
