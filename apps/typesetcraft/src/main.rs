#![forbid(unsafe_code)]

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("ai.storyteller.typesetcraft")
            .with_title("TypesetCraft")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native("TypesetCraft", options, Box::new(|cc| Ok(Box::new(typesetcraft_ui_egui::TypesetCraftApp::new(cc)))))
}
