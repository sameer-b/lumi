//! Native Rust window host, retaining the current desktop's initial dimensions.

/// Run a desktop controller on the native event loop. The controller owns its
/// IPC clients; closing this window does not shut down the panel service.
///
/// # Errors
/// Returns window, graphics initialization, or controller construction errors.
pub fn launch(create: eframe::AppCreator<'static>) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([940.0, 660.0])
            .with_min_inner_size([560.0, 560.0]),
        ..eframe::NativeOptions::default()
    };
    eframe::run_native("Lumi — LCD Panel", options, create)
}
