//! Native handles stay on their creating thread; only owned pixels leave it.
use super::{Font, Mask, RenderError, invalid, native_error};
use freetype::{Face, Library};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};
const MAX_FACES: usize = 8;
const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}
struct Entry {
    face: Face<Arc<[u8]>>,
    bytes: usize,
    used: u64,
}
struct Engine {
    // Drop faces before the library, including during cache eviction/thread exit.
    faces: BTreeMap<(String, u16), Entry>,
    library: Library,
    bytes: usize,
    clock: u64,
}
impl Engine {
    fn new() -> Result<Self, RenderError> {
        Ok(Self {
            faces: BTreeMap::new(),
            library: Library::init().map_err(native_error)?,
            bytes: 0,
            clock: 0,
        })
    }
    fn face(&mut self, font: &Font, size: u32) -> Result<&Face<Arc<[u8]>>, RenderError> {
        self.clock = self.clock.wrapping_add(1);
        if self.clock == 0 {
            self.faces.clear();
            self.bytes = 0;
        }
        let instance = font.instance.as_ref().map_or(0, |instance| instance.index);
        let key = (font.fingerprint.clone(), instance);
        if !self.faces.contains_key(&key) {
            while !self.faces.is_empty()
                && (self.faces.len() >= MAX_FACES
                    || self.bytes + font.bytes.len() > MAX_SOURCE_BYTES)
            {
                let oldest = self
                    .faces
                    .iter()
                    .min_by_key(|(_, entry)| entry.used)
                    .map(|(key, _)| key.clone())
                    .ok_or_else(|| invalid("Font engine eviction invariant failed."))?;
                if let Some(entry) = self.faces.remove(&oldest) {
                    self.bytes -= entry.bytes;
                }
            }
            let face = self
                .library
                .new_memory_face2(
                    Arc::clone(&font.bytes),
                    isize::try_from(instance).map_err(native_error)? << 16,
                )
                .map_err(native_error)?;
            self.bytes += font.bytes.len();
            self.faces.insert(
                key.clone(),
                Entry {
                    face,
                    bytes: font.bytes.len(),
                    used: self.clock,
                },
            );
        }
        let entry = self
            .faces
            .get_mut(&key)
            .ok_or_else(|| invalid("Font engine cache invariant failed."))?;
        entry.used = self.clock;
        entry.face.set_pixel_sizes(0, size).map_err(native_error)?;
        Ok(&entry.face)
    }
}
pub(super) fn with_face(
    font: &Font,
    size: u32,
    render: impl FnOnce(&Face<Arc<[u8]>>) -> Result<Mask, RenderError>,
) -> Result<Mask, RenderError> {
    ENGINE.with(|slot| {
        let mut slot = slot
            .try_borrow_mut()
            .map_err(|_| invalid("Native font rendering cannot be reentered."))?;
        if slot.is_none() {
            *slot = Some(Engine::new()?);
        }
        let engine = slot
            .as_mut()
            .ok_or_else(|| invalid("Font engine initialization invariant failed."))?;
        render(engine.face(font, size)?)
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_cache_is_bounded_and_counter_wrap_cannot_keep_stale_age_ordering() {
        let catalog: serde_json::Value =
            serde_json::from_str(lumi_face_core::font_catalog::CATALOG_JSON).unwrap();
        for entry in catalog["fonts"].as_array().unwrap() {
            let font = Font::new(
                lumi_face_core::font_catalog::bytes(entry["id"].as_str().unwrap()).unwrap(),
                true,
            )
            .unwrap();
            for size in [12, 32, 64] {
                with_face(&font, size, |_| {
                    Ok(Mask {
                        width: 0,
                        height: 0,
                        pixels: Vec::new(),
                        offset: [0, 0],
                    })
                })
                .unwrap();
                ENGINE.with(|engine| {
                    let engine = engine.borrow();
                    let engine = engine.as_ref().unwrap();
                    assert!(engine.faces.len() <= MAX_FACES && engine.bytes <= MAX_SOURCE_BYTES);
                });
            }
        }
        ENGINE.with(|slot| slot.borrow_mut().as_mut().unwrap().clock = u64::MAX);
        let font = Font::new(lumi_face_core::font_catalog::bytes("inter").unwrap(), true).unwrap();
        let actual = font.decode("12:34 PM", 32).unwrap();
        ENGINE.with(|slot| {
            let slot = slot.borrow();
            let engine = slot.as_ref().unwrap();
            assert_eq!(engine.faces.len(), 1);
            assert_eq!(engine.clock, 0);
        });
        assert!(actual.width > 0);
    }
}
