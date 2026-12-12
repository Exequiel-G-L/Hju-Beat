mod engine;
mod export;
mod midi;
mod mixer;
mod plugin_host;
mod project;
mod sequencer;
mod ui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "Hjú Beat",
        options,
        Box::new(|_cc| Ok(Box::new(ui::HjuBeatApp::default()))),
    )
}
