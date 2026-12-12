use crate::{
    engine::AudioEngine,
    mixer::Mixer,
    plugin_host,
    sequencer::{Channel, MasterClock, Note},
};
pub struct HjuBeatApp {
    channels: Vec<Channel>,
    mixer: Mixer,
    clock: MasterClock,
    playing: bool,
    engine: Option<AudioEngine>,
    audio_error: Option<String>,
    plugins: Vec<plugin_host::PluginDescriptor>,
    notes: Vec<Note>,
    selected_pattern: usize,
}
impl Default for HjuBeatApp {
    fn default() -> Self {
        let mut kick = Channel::kick();
        kick.pattern.steps[0] = true;
        kick.pattern.steps[8] = true;
        let mut hat = Channel::hat();
        for i in (0..16).step_by(2) {
            hat.pattern.steps[i] = true;
        }
        let channels = vec![kick, hat];
        let (engine, audio_error) = match AudioEngine::new(channels.clone(), MasterClock::default())
        {
            Ok(engine) => (Some(engine), None),
            Err(error) => (None, Some(error)),
        };
        Self {
            channels,
            mixer: Mixer::default(),
            clock: MasterClock::default(),
            playing: false,
            engine,
            audio_error,
            plugins: plugin_host::scan_system_paths(),
            notes: Vec::new(),
            selected_pattern: 0,
        }
    }
}
impl eframe::App for HjuBeatApp {
    fn update(&mut self, ctx: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        use eframe::egui;
        egui::TopBottomPanel::top("transport").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button(if self.playing { "■ Stop" } else { "▶ Play" })
                    .clicked()
                {
                    self.playing = !self.playing;
                    if let Some(engine) = &mut self.engine {
                        engine.set_playing(self.playing);
                    }
                }
                let bpm = ui.add(egui::Slider::new(&mut self.clock.bpm, 40.0..=240.0).text("BPM"));
                if bpm.changed() {
                    if let Some(engine) = &mut self.engine {
                        engine.set_bpm(self.clock.bpm as f32);
                    }
                }
                egui::ComboBox::from_label("Pattern")
                    .selected_text(format!("Pattern {}", self.selected_pattern + 1))
                    .show_ui(ui, |ui| {
                        for i in 0..4 {
                            ui.selectable_value(
                                &mut self.selected_pattern,
                                i,
                                format!("Pattern {}", i + 1),
                            );
                        }
                    });
                ui.label("Hjú Beat • Audio workstation");
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(error) = &self.audio_error {
                ui.colored_label(
                    egui::Color32::YELLOW,
                    format!("Audio engine unavailable: {error}"),
                );
            }
            ui.heading("Channel Rack");
            egui::Grid::new("steps").striped(true).show(ui, |ui| {
                ui.label("Channel");
                for i in 0..16 {
                    ui.label(format!("{}", i + 1));
                }
                ui.end_row();
                for (channel_index, channel) in self.channels.iter_mut().enumerate() {
                    ui.label(&channel.name);
                    for step in 0..16 {
                        let on = channel.pattern.is_on(step);
                        if ui
                            .add_sized(
                                [24.0, 24.0],
                                egui::Button::new(if on { "●" } else { "·" }).fill(if on {
                                    egui::Color32::from_rgb(70, 170, 145)
                                } else {
                                    egui::Color32::from_gray(45)
                                }),
                            )
                            .clicked()
                        {
                            channel.pattern.toggle(step);
                            if let Some(engine) = &mut self.engine {
                                engine.set_step(channel_index, step, channel.pattern.is_on(step));
                            }
                        }
                    }
                    ui.end_row();
                }
            });
            ui.separator();
            ui.columns(2, |cols| {
                cols[0].heading("Mixer");
                for (index, track) in self.mixer.tracks.iter_mut().enumerate() {
                    cols[0].group(|ui| {
                        ui.label(format!("{} · Insert {}", track.name, index + 1));
                        let gain =
                            ui.add(egui::Slider::new(&mut track.gain, 0.0..=1.5).text("Gain"));
                        let pan = ui.add(egui::Slider::new(&mut track.pan, -1.0..=1.0).text("Pan"));
                        if gain.changed() || pan.changed() {
                            if let Some(engine) = &mut self.engine {
                                engine.set_channel_mix(index, track.gain, track.pan);
                            }
                        }
                        if ui.button("＋ Add effect slot").clicked() {
                            track.add_slot("Empty slot");
                        }
                        for slot in &track.effects {
                            ui.label(format!("▫ {}", slot.label));
                        }
                    });
                }
                cols[0].group(|ui| {
                    ui.label("Master");
                    let gain = ui.add(
                        egui::Slider::new(&mut self.mixer.master.gain, 0.0..=1.5).text("Gain"),
                    );
                    if gain.changed() {
                        if let Some(engine) = &mut self.engine {
                            engine.set_master_gain(self.mixer.master.gain);
                        }
                    }
                });
                cols[1].heading("Plugin Browser / Piano Roll");
                cols[1].label(format!("{} plugin module(s) found", self.plugins.len()));
                for plugin in self.plugins.iter().take(6) {
                    cols[1].label(format!("{:?} · {}", plugin.format, plugin.name));
                }
                cols[1].separator();
                cols[1].label("MIDI notes (pitch / velocity / ticks)");
                if cols[1].button("＋ Add C4 note").clicked() {
                    self.notes.push(Note {
                        pitch: 60,
                        velocity: 100,
                        start_tick: 0,
                        duration: 240,
                    });
                }
                for note in &self.notes {
                    cols[1].label(format!(
                        "{} · vel {} · {} + {} ticks",
                        note.pitch, note.velocity, note.start_tick, note.duration
                    ));
                }
            });
        });
    }
}
