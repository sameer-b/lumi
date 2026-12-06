//! Native Rust window host, retaining the current desktop's initial dimensions.

/// Run the desktop controller on the native event loop. If OpenGL initialization
/// fails, retry once in a fresh process with Mesa software rendering. The marker
/// prevents loops; other failures retain their original errors. The UI/service
/// remain separate owners, including across a graphics restart.
///
/// # Errors
/// Returns native-window, graphics initialization, or controller errors.
pub fn launch(create: eframe::AppCreator<'static>) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([940.0, 660.0])
            .with_min_inner_size([560.0, 560.0]),
        ..eframe::NativeOptions::default()
    };
    let result = eframe::run_native("Lumi — LCD Panel", options, create);
    if let Err(error) = &result
        && matches!(
            error,
            eframe::Error::Glutin(_)
                | eframe::Error::NoGlutinConfigs(_, _)
                | eframe::Error::OpenGL(_)
        )
        && std::env::var_os("LUMI_GRAPHICS_RETRY").is_none()
    {
        use std::os::unix::process::CommandExt;
        let executable =
            std::env::current_exe().map_err(|error| eframe::Error::AppCreation(Box::new(error)))?;
        eprintln!("Graphics startup failed; retrying with software rendering…");
        let failure = std::process::Command::new(executable)
            .args(std::env::args_os().skip(1))
            .env("LUMI_GRAPHICS_RETRY", "software")
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .env("__GLX_VENDOR_LIBRARY_NAME", "mesa")
            .exec();
        return Err(eframe::Error::AppCreation(Box::new(std::io::Error::other(
            format!("Graphics startup failed ({error}); software restart failed: {failure}"),
        ))));
    }
    result
}
