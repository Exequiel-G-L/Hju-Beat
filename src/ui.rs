use crate::{
    engine::AudioEngine,
    mixer::Mixer,
    plugin_host,
    project::ProjectDocument,
    sequencer::{Channel, MasterClock, Note, StepPattern},
};
use std::path::Path;
pub struct HjuBeatApp {
    channels: Vec<Channel>,
    patterns: Vec<Vec<StepPattern>>,
    mixer: Mixer,
    clock: MasterClock,
    playing: bool,
    engine: Option<AudioEngine>,
    _midi_connection: Option<crate::midi::MidiInputConnection>,
    midi_status: String,
    audio_error: Option<String>,
    plugins: Vec<plugin_host::PluginDescriptor>,
    notes: Vec<Note>,
    selected_pattern: usize,
    export_status: Option<String>,
    project_path: String,
    project_status: Option<String>,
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
        let patterns = vec![
            channels
                .iter()
                .map(|channel| channel.pattern.clone())
                .collect(),
            vec![StepPattern::default(); channels.len()],
            vec![StepPattern::default(); channels.len()],
            vec![StepPattern::default(); channels.len()],
        ];
        let (engine, midi_connection, audio_error, midi_status) =
            match AudioEngine::new(channels.clone(), MasterClock::default()) {
                Ok((engine, midi_sender)) => {
                    match crate::midi::MidiInputConnection::connect_first(midi_sender) {
                        Ok(connection) => {
                            let status = format!("Connected · {}", connection.device_name);
                            (Some(engine), Some(connection), None, status)
                        }
                        Err(error) => (
                            Some(engine),
                            None,
                            None,
                            format!("Input unavailable · {error}"),
                        ),
                    }
                }
                Err(error) => (None, None, Some(error), "Audio engine unavailable".into()),
            };
        Self {
            channels,
            patterns,
            mixer: Mixer::default(),
            clock: MasterClock::default(),
            playing: false,
            engine,
            _midi_connection: midi_connection,
            midi_status,
            audio_error,
            plugins: plugin_host::scan_system_paths(),
            notes: Vec::new(),
            selected_pattern: 0,
            export_status: None,
            project_path: "hju-beat-project.json".into(),
            project_status: None,
        }
    }
}

impl HjuBeatApp {
    fn project_document(&self) -> ProjectDocument {
        ProjectDocument {
            schema_version: crate::project::PROJECT_SCHEMA_VERSION,
            bpm: self.clock.bpm,
            channels: self.channels.clone(),
            patterns: self.patterns.clone(),
            mixer: self.mixer.clone(),
            notes: self.notes.clone(),
            selected_pattern: self.selected_pattern,
        }
    }

    fn sync_engine(&mut self) {
        self.playing = false;
        if let Some(engine) = &mut self.engine {
            engine.set_playing(false);
            engine.set_bpm(self.clock.bpm as f32);
            engine.set_master_gain(self.mixer.master.gain);
            for (index, track) in self.mixer.tracks.iter().enumerate() {
                engine.set_channel_mix(index, track.gain, track.pan);
            }
            for (channel_index, channel) in self.channels.iter().enumerate() {
                for step in 0..16 {
                    engine.set_step(channel_index, step, channel.pattern.is_on(step));
                }
            }
        }
        self.sync_piano_notes();
    }

    fn sync_piano_notes(&mut self) {
        if let Some(engine) = &mut self.engine {
            for index in 0..128 {
                engine.set_piano_note(index, self.notes.get(index).copied());
            }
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
                let previous_pattern = self.selected_pattern;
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
                if previous_pattern != self.selected_pattern {
                    for (channel_index, channel) in self.channels.iter_mut().enumerate() {
                        channel.pattern =
                            self.patterns[self.selected_pattern][channel_index].clone();
                        if let Some(engine) = &mut self.engine {
                            for step in 0..16 {
                                engine.set_step(channel_index, step, channel.pattern.is_on(step));
                            }
                        }
                    }
                }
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
            ui.horizontal(|ui| {
                ui.label("Project file");
                ui.add(egui::TextEdit::singleline(&mut self.project_path).desired_width(250.0));
                if ui.button("Save").clicked() {
                    self.project_status = Some(
                        match self
                            .project_document()
                            .save(Path::new(&self.project_path), self.channels.len())
                        {
                            Ok(()) => format!("Saved {}", self.project_path),
                            Err(error) => format!("Save failed: {error}"),
                        },
                    );
                }
                if ui.button("Load").clicked() {
                    self.project_status = Some(
                        match ProjectDocument::load(
                            Path::new(&self.project_path),
                            self.channels.len(),
                        ) {
                            Ok(project) => {
                                self.channels = project.channels;
                                self.patterns = project.patterns;
                                self.mixer = project.mixer;
                                self.clock.bpm = project.bpm;
                                self.notes = project.notes;
                                self.selected_pattern = project.selected_pattern;
                                for (index, channel) in self.channels.iter_mut().enumerate() {
                                    channel.pattern =
                                        self.patterns[self.selected_pattern][index].clone();
                                }
                                self.sync_engine();
                                format!("Loaded {}", self.project_path)
                            }
                            Err(error) => format!("Load failed: {error}"),
                        },
                    );
                }
            });
            if let Some(status) = &self.project_status {
                ui.label(status);
            }
            ui.label(format!("MIDI Input · {}", self.midi_status));
            ui.heading("Channel Rack");
            egui::Grid::new("steps").striped(true).show(ui, |ui| {
                ui.label("Channel");
                for i in 0..16 {
                    ui.label(format!("{}", i + 1));
                }
                ui.end_row();
                for channel_index in 0..self.channels.len() {
                    ui.label(&self.channels[channel_index].name);
                    let pattern = &mut self.patterns[self.selected_pattern][channel_index];
                    for step in 0..16 {
                        let on = pattern.is_on(step);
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
                            pattern.toggle(step);
                            self.channels[channel_index].pattern = pattern.clone();
                            if let Some(engine) = &mut self.engine {
                                engine.set_step(channel_index, step, pattern.is_on(step));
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
                if cols[1].button("Export pattern to WAV").clicked() {
                    let path = std::env::current_dir()
                        .unwrap_or_default()
                        .join("hju-beat-export.wav");
                    let mut render_channels = self.channels.clone();
                    for (index, channel) in render_channels.iter_mut().enumerate() {
                        channel.pattern = self.patterns[self.selected_pattern][index].clone();
                    }
                    self.export_status = Some(
                        match crate::export::render_pattern_wav(
                            &path,
                            &render_channels,
                            &self.notes,
                            &self.mixer,
                            self.clock.bpm,
                        ) {
                            Ok(frames) => format!("Wrote {frames} frames: {}", path.display()),
                            Err(error) => format!("WAV export failed: {error}"),
                        },
                    );
                }
                if let Some(status) = &self.export_status {
                    cols[1].label(status);
                }
                if cols[1].button("＋ Add C4 note").clicked() {
                    if self.notes.len() < 128 {
                        let note = Note {
                            pitch: 60,
                            velocity: 100,
                            start_tick: 0,
                            duration: 240,
                        };
                        let index = self.notes.len();
                        self.notes.push(note);
                        if let Some(engine) = &mut self.engine {
                            engine.set_piano_note(index, Some(note));
                        }
                    }
                }
                let mut remove_note = None;
                for (index, note) in self.notes.iter().enumerate() {
                    cols[1].horizontal(|ui| {
                        ui.label(format!(
                            "{} · vel {} · {} + {} ticks",
                            note.pitch, note.velocity, note.start_tick, note.duration
                        ));
                        if ui.small_button("×").clicked() {
                            remove_note = Some(index);
                        }
                    });
                }
                if let Some(index) = remove_note {
                    self.notes.remove(index);
                    self.sync_piano_notes();
                }
            });
        });
    }
}
