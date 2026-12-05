//! Leased native video preparation shared by CLI and desktop clients.
use crate::cache::{ConversionCache, Lease};
use serde_json::json;
use std::{
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

/// Sniff a pinned source descriptor and prepare GIF or AVC/MP4 in the cache.
/// Keep the lease until upload completes so concurrent pruning cannot remove it.
/// Other source codecs remain an explicit port qualification gap.
///
/// # Errors
/// Rejects invalid geometry, unsupported inputs, and incomplete conversions.
pub fn video(
    cache: &ConversionCache,
    source: &Path,
    width: u16,
    height: u16,
    rotation: u16,
) -> io::Result<Lease> {
    if !matches!(rotation, 0 | 90 | 180 | 270)
        || width < 16
        || height < 16
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
        || usize::from(width) * usize::from(height) > 480 * 1920
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported video geometry or rotation.",
        ));
    }
    cache.prepared(
        source,
        &json!({"kind":"video","width":width,"height":height,"rotation":rotation,
        "fps":24,"bitrate":2_400_000,"codec_revision":1}),
        ".mp4",
        |input, output| {
            let mut header = [0; 6];
            input.read_exact(&mut header)?;
            input.seek(SeekFrom::Start(0))?;
            if matches!(&header, b"GIF87a" | b"GIF89a") {
                crate::frames::encode_gif(BufReader::new(input), output, width, height, rotation)?;
            } else {
                crate::transcode::encode(input, output, width, height, rotation)?;
            }
            Ok(())
        },
    )
}

/// Prepare a cropped/panned image while keeping the output leased through upload.
/// # Errors
/// Rejects invalid geometry, changing sources and incomplete image conversion.
pub fn positioned_image(
    cache: &ConversionCache,
    source: &Path,
    geometry: &crate::position::Geometry,
    panel: u32,
    rotation: u16,
    expected: Option<&str>,
) -> io::Result<Lease> {
    geometry.placement(panel)?;
    if !matches!(rotation, 0 | 90 | 180 | 270) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid mounting rotation.",
        ));
    }
    cache.prepared_checked(source,&json!({"kind":"position-image","geometry":geometry.as_value(),"panel":panel,"rotation":rotation,"circle_mask":true,"codec_revision":1}),".png",expected,|source,output|{
        crate::position::encode_image(source,output,geometry,panel,true,rotation)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    #[test]
    fn gif_and_avc_cache_outputs_are_native_mp4_and_hits_skip_reencoding() {
        let root = tempfile::tempdir().unwrap();
        let cache = ConversionCache::new(root.path().join("cache"));
        for (name, bytes) in [
            (
                "animation.bin",
                include_bytes!("../fixtures/variable-delay.gif").as_slice(),
            ),
            (
                "video.bin",
                include_bytes!("../fixtures/avc-5fps.mp4").as_slice(),
            ),
        ] {
            let source = root.path().join(name);
            std::fs::write(&source, bytes).unwrap();
            let mut first = video(&cache, &source, 16, 16, 0).unwrap();
            let path = first.path().to_owned();
            let inode = path.metadata().unwrap().ino();
            let movie = crate::mp4_source::inspect(first.file());
            assert!(movie.is_ok());
            drop(first);
            let second = video(&cache, &source, 16, 16, 0).unwrap();
            assert_eq!(second.path(), path);
            assert_eq!(path.metadata().unwrap().ino(), inode);
        }
        let source = root.path().join("bad.mp4");
        std::fs::write(&source, b"not a video").unwrap();
        assert!(video(&cache, &source, 16, 16, 0).is_err());
        assert!(video(&cache, &source, 17, 16, 0).is_err());
    }
}
