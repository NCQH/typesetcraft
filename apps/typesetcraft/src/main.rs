#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    // The window and taskbar icon, drawn from assets/brand/TypesetCraft-AppIcon.svg.
    let mut viewport = egui::ViewportBuilder::default();
    if let Some(icon) = typesetcraft_ui_egui::window_icon(256) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport: viewport
            .with_app_id("ai.storyteller.typesetcraft")
            .with_title("TypesetCraft")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native("TypesetCraft", options, Box::new(|cc| Ok(Box::new(typesetcraft_ui_egui::TypesetCraftApp::new(cc)))))
}
