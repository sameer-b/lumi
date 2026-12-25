//! Bounded source fingerprinting and atomic local media copies.

use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

pub(super) fn input(path: &str) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > crate::MAX_UPLOAD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Upload input must be a nonempty regular file of at most 512 MiB.",
        ));
    }
    Ok(file)
}

pub(super) fn digest(source: &mut File) -> io::Result<[u8; 32]> {
    source.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0_u64;
    loop {
        let read = source.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        size += u64::try_from(read).map_err(io::Error::other)?;
        if size > crate::MAX_UPLOAD_BYTES {
            return Err(io::Error::other("Upload input grew beyond 512 MiB."));
        }
        hash.update(&buffer[..read]);
    }
    source.seek(SeekFrom::Start(0))?;
    Ok(hash.finalize().into())
}

pub(super) fn cache(
    directory: &Path,
    destination: &str,
    source: &mut dyn Read,
) -> io::Result<File> {
    let base = Path::new(destination).file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Media destination requires a file name.",
        )
    })?;
    fs::create_dir_all(directory)?;
    let (temporary, mut file) = loop {
        let temporary = directory.join(format!(
            ".lumi-upload-{}-{}.tmp",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        let copied = io::copy(&mut source.take(crate::MAX_UPLOAD_BYTES + 1), &mut file)?;
        if copied == 0 || copied > crate::MAX_UPLOAD_BYTES {
            return Err(io::Error::other(
                "Prepared media must be nonempty and fit 512 MiB.",
            ));
        }
        file.sync_all()?;
        fs::rename(&temporary, directory.join(base))?;
        File::open(directory)?.sync_all()?;
        file.seek(SeekFrom::Start(0))?;
        Ok(file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_cache_copy_keeps_previous_file_and_removes_temporary() {
        struct FailedInput;
        impl Read for FailedInput {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("simulated disk read failure"))
            }
        }
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("lumi-media-copy-{unique}"));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("clip.mp4"), b"previous video").unwrap();
        assert!(cache(&directory, "/mnt/SDCARD/video/clip.mp4", &mut FailedInput).is_err());
        assert_eq!(
            fs::read(directory.join("clip.mp4")).unwrap(),
            b"previous video"
        );
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }
}
