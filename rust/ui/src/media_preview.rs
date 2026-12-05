//! One decoded media source, one pending edit, and one typed preview result.
use lumi_media::position::{Geometry, ImageSource};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Image,
    Video,
}
struct Job {
    kind: Kind,
    token: u64,
    path: PathBuf,
    geometry: Option<Geometry>,
    frame: usize,
}
pub(crate) struct Rendered {
    pub pixels: Vec<u8>,
    pub frame_count: usize,
    pub frame_delays: Arc<[std::time::Duration]>,
    pub plays: Option<u32>,
    pub geometry: Geometry,
    pub fingerprint: String,
}
pub(crate) struct Frame {
    pub token: u64,
    pub result: Result<Rendered, String>,
}
#[derive(Default)]
struct State {
    pending: Option<Job>,
    completed: Option<Frame>,
    running: bool,
    stopped: bool,
}
struct Shared {
    epoch: AtomicU64,
    closed: AtomicBool,
    state: Mutex<State>,
    wake: Condvar,
}
pub(crate) struct MediaPreview {
    shared: Arc<Shared>,
}
struct Source {
    kind: Kind,
    path: PathBuf,
    images: Vec<Arc<ImageSource>>,
    frame_delays: Arc<[std::time::Duration]>,
    plays: Option<u32>,
    dimensions: [u32; 2],
    fingerprint: String,
}
fn digest(file: &mut File) -> io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 8192];
    let mut total = 0_u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += u64::try_from(count).map_err(io::Error::other)?;
        if total > lumi_media::cache::MAX_BYTES {
            return Err(io::Error::other("Media preview input exceeds 512 MiB."));
        }
        hash.update(&buffer[..count]);
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(format!("{:x}", hash.finalize()))
}
fn load(path: PathBuf, kind: Kind, cancelled: &mut dyn FnMut() -> bool) -> io::Result<Source> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > lumi_media::cache::MAX_BYTES {
        return Err(io::Error::other(
            "Preview input must be a bounded regular file.",
        ));
    }
    let fingerprint = digest(&mut file)?;
    let (images, dimensions, frame_delays, plays) = match kind {
        Kind::Image => {
            let image = ImageSource::read(&mut file)?;
            let dimensions = image.dimensions();
            (
                vec![Arc::new(image)],
                dimensions,
                vec![std::time::Duration::from_millis(100)],
                Some(1),
            )
        }
        Kind::Video => {
            let movie = ImageSource::read_video_loop_cancellable(&mut file, cancelled)?;
            (movie.frames, movie.source, movie.frame_delays, movie.plays)
        }
    };
    if digest(&mut file)? != fingerprint {
        return Err(io::Error::other(
            "Media changed while loading its preview; retry.",
        ));
    }
    Ok(Source {
        kind,
        path,
        images,
        frame_delays: frame_delays.into(),
        plays,
        dimensions,
        fingerprint,
    })
}
fn render(
    job: Job,
    source: &mut Option<Source>,
    mut cancelled: impl FnMut() -> bool,
) -> io::Result<Rendered> {
    if job.geometry.is_none()
        || source
            .as_ref()
            .is_none_or(|source| source.path != job.path || source.kind != job.kind)
    {
        *source = None;
        *source = Some(load(job.path, job.kind, &mut cancelled)?);
    }
    let source = source
        .as_ref()
        .ok_or_else(|| io::Error::other("Media preview source is unavailable."))?;
    let dimensions = source.dimensions;
    let geometry = job.geometry.unwrap_or_else(|| Geometry {
        source: dimensions,
        scale: 480.0 / f64::from(dimensions[0].max(dimensions[1])),
        offset: [0.0, 0.0],
    });
    let image = source
        .images
        .get(job.frame.checked_rem(source.images.len()).unwrap_or(0))
        .ok_or_else(|| io::Error::other("Preview has no frames."))?;
    let pixels = image.render(&geometry, 480, 0)?;
    Ok(Rendered {
        frame_count: source.images.len(),
        frame_delays: Arc::clone(&source.frame_delays),
        plays: source.plays,
        pixels,
        geometry,
        fingerprint: source.fingerprint.clone(),
    })
}
impl MediaPreview {
    pub(crate) fn start(repaint: Arc<dyn Fn() + Send + Sync>) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            epoch: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            state: Mutex::default(),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("lumi-media-preview".into())
            .spawn(move || {
                let mut source = None;
                loop {
                    let job = {
                        let mut state = worker
                            .state
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        while state.pending.is_none() && !state.stopped {
                            state = worker
                                .wake
                                .wait(state)
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                        }
                        if state.stopped {
                            return;
                        }
                        state.running = true;
                        state.pending.take()
                    };
                    let Some(job) = job else {
                        continue;
                    };
                    let token = job.token;
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        render(job, &mut source, || {
                            worker.closed.load(Ordering::Acquire)
                                || worker.epoch.load(Ordering::Acquire) != token
                        })
                    }))
                    .unwrap_or_else(|_| {
                        Err(io::Error::other(
                            "Media preview decoder failed unexpectedly.",
                        ))
                    })
                    .map_err(|error| error.to_string());
                    let mut state = worker
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.running = false;
                    if state.stopped {
                        return;
                    }
                    if state.pending.is_none() {
                        state.completed = Some(Frame { token, result });
                    }
                    drop(state);
                    repaint();
                }
            })?;
        Ok(Self { shared })
    }
    pub(crate) fn request(
        &self,
        token: u64,
        path: PathBuf,
        geometry: Option<Geometry>,
        kind: Kind,
    ) -> Result<(), String> {
        self.request_frame(token, path, geometry, kind, 0)
    }
    pub(crate) fn request_frame(
        &self,
        token: u64,
        path: PathBuf,
        geometry: Option<Geometry>,
        kind: Kind,
        frame: usize,
    ) -> Result<(), String> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.stopped {
            return Err("Media preview is closed.".into());
        }
        self.shared.epoch.store(token, Ordering::Release);
        state.pending = Some(Job {
            kind,
            token,
            path,
            geometry,
            frame,
        });
        state.completed = None;
        self.shared.wake.notify_one();
        Ok(())
    }
    pub(crate) fn poll(&self) -> Option<Frame> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .completed
            .take()
    }
    pub(crate) fn is_busy(&self) -> bool {
        let state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.running || state.pending.is_some()
    }
}
impl Drop for MediaPreview {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.stopped = true;
        state.pending = None;
        state.completed = None;
        self.shared.wake.notify_all();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn wait(worker: &MediaPreview) -> Frame {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(frame) = worker.poll() {
                return frame;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[test]
    fn video_and_gif_framing_decode_offline_and_keep_typed_source_identity() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("media.bin");
        let worker = MediaPreview::start(Arc::new(|| {})).unwrap();
        std::fs::write(&path, include_bytes!("../../media/fixtures/avc-5fps.mp4")).unwrap();
        worker.request(1, path.clone(), None, Kind::Video).unwrap();
        let video = wait(&worker).result.unwrap();
        assert_eq!(video.geometry.source, [48, 32]);
        assert_eq!(video.pixels.len(), 480 * 480 * 4);
        assert_eq!(video.frame_count, 10);
        worker
            .request_frame(
                4,
                path.clone(),
                Some(video.geometry.clone()),
                Kind::Video,
                8,
            )
            .unwrap();
        let animated = wait(&worker).result.unwrap();
        assert_ne!(animated.pixels, video.pixels);
        assert_eq!(animated.fingerprint, video.fingerprint);
        assert_eq!(animated.geometry, video.geometry);
        assert!(!worker.is_busy());
        worker
            .request(2, path.clone(), Some(video.geometry), Kind::Image)
            .unwrap();
        assert!(wait(&worker).result.is_err());
        std::fs::write(
            &path,
            include_bytes!("../../media/fixtures/variable-delay.gif"),
        )
        .unwrap();
        worker.request(3, path, None, Kind::Video).unwrap();
        assert_eq!(wait(&worker).result.unwrap().geometry.source, [16, 16]);
    }
    #[test]
    fn previews_coalesce_edits_and_reuse_the_loaded_source_until_explicit_reload() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source.png");
        let bytes = include_bytes!("../../media/fixtures/rgba.png");
        std::fs::write(&path, bytes).unwrap();
        let worker = MediaPreview::start(Arc::new(|| {})).unwrap();
        worker.request(1, path.clone(), None, Kind::Image).unwrap();
        let first = wait(&worker).result.unwrap();
        assert_eq!(first.fingerprint, format!("{:x}", Sha256::digest(bytes)));
        assert_eq!(first.pixels.len(), 480 * 480 * 4);
        std::fs::write(&path, b"file changed after loading").unwrap();
        let mut geometry = first.geometry.clone();
        geometry.offset = [20.0, -10.0];
        worker
            .request(2, path.clone(), Some(geometry.clone()), Kind::Image)
            .unwrap();
        worker
            .request(3, path.clone(), Some(geometry.clone()), Kind::Image)
            .unwrap();
        let next = wait(&worker);
        assert_eq!(next.token, 3);
        let next = next.result.unwrap();
        assert_eq!(next.geometry, geometry);
        assert_eq!(next.fingerprint, first.fingerprint);
        assert_ne!(next.pixels, first.pixels);
        worker.request(4, path, None, Kind::Image).unwrap();
        assert!(wait(&worker).result.is_err());
        assert!(!worker.is_busy());
    }
}
