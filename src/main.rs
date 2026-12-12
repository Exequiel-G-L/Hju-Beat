mod engine;
mod export;
mod midi;
mod mixer;
mod plugin_host;
mod project;
mod sample_bank;
mod sequencer;
mod ui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([1000.0, 680.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Hjú Beat",
        options,
        Box::new(|_cc| Ok(Box::new(ui::HjuBeatApp::default()))),
    )
}
