//! Bounded discovery of named OpenType variation instances.
use crate::FaceError;
use ttf_parser::{Face, Tag};

#[derive(Debug, Clone, PartialEq)]
pub struct NamedInstance {
    /// `FreeType`'s one-based named-instance index (zero is the file default).
    pub index: u16,
    pub coordinates: Vec<([u8; 4], f32)>,
}
fn invalid() -> FaceError {
    FaceError::Invalid("Invalid or unsupported font variation instances.".into())
}
fn word(data: &[u8], offset: usize) -> Result<u16, FaceError> {
    Ok(u16::from_be_bytes(
        data.get(offset..offset + 2)
            .ok_or_else(invalid)?
            .try_into()
            .map_err(|_| invalid())?,
    ))
}
/// Find a named instance without changing the font or loading a native library.
/// Static fonts return `None`, matching the stable renderer's style fallback.
///
/// # Errors
/// Rejects corrupt fonts, malformed variation tables and excessive table counts.
pub fn named_instance(bytes: &[u8], name: &str) -> Result<Option<NamedInstance>, FaceError> {
    if bytes.len() > 16 * 1024 * 1024 || name.len() > 128 {
        return Err(invalid());
    }
    let face = Face::parse(bytes, 0).map_err(|_| invalid())?;
    let tag = Tag::from_bytes(b"fvar");
    let raw = face.raw_face();
    let Some(table) = raw.table(tag) else {
        return if raw
            .table_records
            .into_iter()
            .any(|record| record.tag == tag)
        {
            Err(invalid())
        } else {
            Ok(None)
        };
    };
    parse(&face, table, name)
}
fn parse(face: &Face<'_>, table: &[u8], name: &str) -> Result<Option<NamedInstance>, FaceError> {
    if word(table, 0)? != 1 || word(table, 2)? != 0 || word(table, 6)? != 2 {
        return Err(invalid());
    }
    let start = usize::from(word(table, 4)?);
    let axis_count = usize::from(word(table, 8)?);
    let axis_size = usize::from(word(table, 10)?);
    let instance_count = usize::from(word(table, 12)?);
    let instance_size = usize::from(word(table, 14)?);
    if start < 16
        || !(1..=64).contains(&axis_count)
        || axis_size != 20
        || instance_count > 256
        || ![4 + axis_count * 4, 6 + axis_count * 4].contains(&instance_size)
        || usize::from(face.variation_axes().len()) != axis_count
    {
        return Err(invalid());
    }
    let instances = start + axis_count * axis_size;
    if instances + instance_count * instance_size > table.len() {
        return Err(invalid());
    }
    let mut selected = None;
    for index in 0..instance_count {
        let record =
            &table[instances + index * instance_size..instances + (index + 1) * instance_size];
        let name_id = word(record, 0)?;
        if word(record, 2)? != 0 {
            return Err(invalid());
        }
        let mut coordinates = Vec::with_capacity(axis_count);
        for (i, axis) in face.variation_axes().into_iter().enumerate() {
            let offset = 4 + i * 4;
            let raw = i32::from_be_bytes(
                record[offset..offset + 4]
                    .try_into()
                    .map_err(|_| invalid())?,
            );
            #[allow(clippy::cast_precision_loss)]
            let value = raw as f32 / 65536.0;
            if !(axis.min_value..=axis.max_value).contains(&value) {
                return Err(invalid());
            }
            coordinates.push((axis.tag.to_bytes(), value));
        }
        if selected.is_none()
            && face
                .names()
                .into_iter()
                .any(|entry| entry.name_id == name_id && entry.to_string().as_deref() == Some(name))
        {
            selected = Some(NamedInstance {
                index: u16::try_from(index + 1).map_err(|_| invalid())?,
                coordinates,
            });
        }
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn static_unknown_and_invalid_fonts_are_distinguished() {
        let static_font = crate::font_catalog::bytes("atkinsonhyperlegible").unwrap();
        assert_eq!(named_instance(static_font, "Regular").unwrap(), None);
        let variable = crate::font_catalog::bytes("inter").unwrap();
        assert_eq!(named_instance(variable, "Missing").unwrap(), None);
        assert_eq!(
            named_instance(variable, "Regular").unwrap().unwrap().index,
            4
        );
        assert!(named_instance(b"invalid", "Regular").is_err());
    }
    #[test]
    fn truncated_and_excessive_variation_records_fail_without_panics() {
        let bytes = crate::font_catalog::bytes("inter").unwrap();
        let face = Face::parse(bytes, 0).unwrap();
        let table = face.raw_face().table(Tag::from_bytes(b"fvar")).unwrap();
        for end in 0..table.len() {
            assert!(
                parse(&face, &table[..end], "Regular").is_err(),
                "accepted prefix {end}"
            );
        }
        for (offset, value) in [
            (0, 2_u16),
            (4, 0),
            (8, 65535),
            (10, 0),
            (12, 65535),
            (14, 65535),
        ] {
            let mut changed = table.to_vec();
            changed[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
            assert!(parse(&face, &changed, "Regular").is_err());
        }
    }
}
