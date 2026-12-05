//! Capture the native gallery into a new isolated directory, without a service.
use lumi_face_core::library::FaceLibrary;
use lumi_ui::backend::Resources;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("Pass a new empty qualification directory")?,
    );
    let marker = root.join("qualification-session.pid");
    if std::env::var_os("LUMI_GRAPHICS_RETRY").is_some() {
        if std::fs::read_to_string(&marker)? != std::process::id().to_string() {
            return Err("Graphics retry does not own the qualification directory".into());
        }
    } else {
        std::fs::create_dir(&root)?;
        std::fs::write(&marker, std::process::id().to_string())?;
    }
    let resources = Resources {
        library: FaceLibrary::embedded(root.join("faces")),
        config_dir: root.join("config"),
        cache_dir: root.join("cache"),
        socket: root.join("runtime/control.sock"),
        launch: None,
    };
    if let Some(image) = std::env::args_os().nth(2) {
        if std::env::args_os()
            .nth(3)
            .is_some_and(|flag| flag == "--video")
        {
            lumi_ui::desktop::run_video_qualification(
                resources,
                root.join("video.png"),
                image.into(),
            )?;
        } else {
            lumi_ui::desktop::run_media_qualification(
                resources,
                root.join("media.png"),
                image.into(),
            )?;
        }
    } else {
        lumi_ui::desktop::run_qualification(resources, root.join("gallery.png"))?;
    }
    println!("Captured native window in {}", root.display());
    Ok(())
}
