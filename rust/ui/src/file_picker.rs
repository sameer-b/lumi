//! One native file chooser at a time; opening it never blocks the render thread.
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
};
#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    OpenFace,
    SaveFace,
    Image,
    Video,
}
pub(crate) struct Request {
    pub kind: Kind,
    pub initial: String,
}
type Result = std::result::Result<Option<PathBuf>, String>;
#[derive(Default)]
pub(crate) struct Picker {
    completed: Option<mpsc::Receiver<Result>>,
}
impl Picker {
    pub fn is_busy(&self) -> bool {
        self.completed.is_some()
    }
    pub fn request(
        &mut self,
        request: Request,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> std::result::Result<(), String> {
        self.request_with(request, repaint, |request| native(&request))
    }
    pub(super) fn request_with(
        &mut self,
        request: Request,
        repaint: Arc<dyn Fn() + Send + Sync>,
        choose: impl FnOnce(Request) -> Result + Send + 'static,
    ) -> std::result::Result<(), String> {
        if self.is_busy() {
            return Err("A file picker is already open.".into());
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("lumi-file-picker".into())
            .spawn(move || {
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| choose(request)))
                        .unwrap_or_else(|_| {
                            Err("The file picker failed; you can enter the path directly.".into())
                        });
                let _ = sender.send(result);
                repaint();
            })
            .map_err(|error| error.to_string())?;
        self.completed = Some(receiver);
        Ok(())
    }
    pub fn poll(&mut self) -> Option<Result> {
        match self.completed.as_ref()?.try_recv() {
            Ok(result) => {
                self.completed = None;
                Some(result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.completed = None;
                Some(Err(
                    "The file picker closed unexpectedly; enter a path or try again.".into(),
                ))
            }
        }
    }
}
#[cfg(feature = "desktop")]
fn native(request: &Request) -> Result {
    if request.initial.contains('\0') {
        return Err("A file path cannot contain a NUL character.".into());
    }
    let (title, label, extensions, save) = match request.kind {
        Kind::OpenFace => ("Import Face", "Lumi Faces", vec!["lumiface", "json"], false),
        Kind::SaveFace => ("Export Face", "Lumi Face", vec!["lumiface"], true),
        Kind::Image => (
            "Choose image",
            "Images",
            vec!["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"],
            false,
        ),
        Kind::Video => (
            "Choose video or GIF",
            "Video and GIF",
            vec!["mp4", "mov", "mkv", "webm", "avi", "gif", "m4v", "ivf"],
            false,
        ),
    };
    let mut dialog = rfd::FileDialog::new()
        .set_title(title)
        .add_filter(label, &extensions)
        .add_filter("All files", &["*"]);
    let initial = std::path::Path::new(&request.initial);
    if initial.is_absolute()
        && let Some(parent) = initial.parent()
    {
        dialog = dialog.set_directory(parent);
    }
    if save && let Some(name) = initial.file_name().and_then(|name| name.to_str()) {
        dialog = dialog.set_file_name(name);
    }
    Ok(if save {
        dialog.save_file()
    } else {
        dialog.pick_file()
    })
}
#[cfg(not(feature = "desktop"))]
fn native(request: &Request) -> Result {
    let _ = (request.kind, &request.initial);
    Err("File pickers require the desktop build.".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn wait(picker: &mut Picker) -> Result {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if let Some(result) = picker.poll() {
                return result;
            }
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    #[cfg(not(feature = "desktop"))]
    #[test]
    fn headless_build_reports_missing_picker_without_panicking() {
        let mut picker = Picker::default();
        picker
            .request(
                Request {
                    kind: Kind::SaveFace,
                    initial: String::new(),
                },
                Arc::new(|| {}),
            )
            .unwrap();
        assert!(wait(&mut picker).unwrap_err().contains("desktop build"));
    }
    #[cfg(feature = "desktop")]
    #[test]
    fn invalid_paths_fail_before_opening_an_os_dialog() {
        assert!(
            native(&Request {
                kind: Kind::OpenFace,
                initial: "bad\0path".into()
            })
            .unwrap_err()
            .contains("NUL")
        );
    }
    #[test]
    fn slow_selection_is_nonblocking_and_duplicate_dialogs_are_never_started() {
        let (started, seen) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut picker = Picker::default();
        picker
            .request_with(
                Request {
                    kind: Kind::Image,
                    initial: "old.png".into(),
                },
                Arc::new(|| {}),
                move |_| {
                    started.send(()).unwrap();
                    gate.recv().unwrap();
                    Ok(Some(PathBuf::from("/tmp/public.png")))
                },
            )
            .unwrap();
        seen.recv_timeout(std::time::Duration::from_secs(1))
            .unwrap();
        assert!(picker.is_busy());
        assert!(picker.poll().is_none());
        assert!(
            picker
                .request_with(
                    Request {
                        kind: Kind::Video,
                        initial: String::new()
                    },
                    Arc::new(|| {}),
                    |_| panic!("duplicate chooser was started")
                )
                .is_err()
        );
        release.send(()).unwrap();
        assert_eq!(
            wait(&mut picker).unwrap(),
            Some(PathBuf::from("/tmp/public.png"))
        );
        assert!(!picker.is_busy());
        picker
            .request_with(
                Request {
                    kind: Kind::OpenFace,
                    initial: String::new(),
                },
                Arc::new(|| {}),
                |_| Ok(None),
            )
            .unwrap();
        assert_eq!(wait(&mut picker).unwrap(), None);
    }
}
