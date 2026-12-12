use crate::{
    engine::AudioEngine,
    mixer::Mixer,
    plugin_host,
    project::ProjectDocument,
    sequencer::{Channel, Clip, MasterClock, Note, StepPattern, TICKS_PER_BAR, TICKS_PER_STEP},
};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use serde::{Deserialize, Serialize};
use std::path::Path;

const BG: Color32 = Color32::from_rgb(20, 22, 27);
const PANEL: Color32 = Color32::from_rgb(29, 32, 39);
const PANEL_HI: Color32 = Color32::from_rgb(38, 42, 51);
const GRID: Color32 = Color32::from_rgb(44, 48, 57);
const TEXT_DIM: Color32 = Color32::from_rgb(150, 158, 172);
const ACCENT: Color32 = Color32::from_rgb(113, 202, 157);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum WorkspaceTab {
    Browser,
    Playlist,
    ChannelRack,
    PianoRoll,
    Mixer,
}

impl WorkspaceTab {
    fn title(self) -> &'static str {
        match self {
            Self::Browser => "Browser",
            Self::Playlist => "Playlist",
            Self::ChannelRack => "Channel Rack",
            Self::PianoRoll => "Piano Roll",
            Self::Mixer => "Mixer",
        }
    }
}

fn default_workspace() -> DockState<WorkspaceTab> {
    let mut dock = DockState::new(vec![WorkspaceTab::Playlist]);
    let tree = dock.main_surface_mut();
    let [playlist, _browser] =
        tree.split_left(NodeIndex::root(), 0.82, vec![WorkspaceTab::Browser]);
    let [playlist, _piano] = tree.split_below(playlist, 0.56, vec![WorkspaceTab::PianoRoll]);
    let [_playlist, rack] = tree.split_right(playlist, 0.70, vec![WorkspaceTab::ChannelRack]);
    let _ = tree.split_below(rack, 0.58, vec![WorkspaceTab::Mixer]);
    dock
}

fn workspace_layout_bytes(dock: &DockState<WorkspaceTab>) -> Result<Vec<u8>, serde_json::Error> {
    let mut value = serde_json::to_value(dock)?;
    normalize_layout_geometry(&mut value, false);
    serde_json::to_vec_pretty(&value)
}

fn normalize_layout_geometry(value: &mut serde_json::Value, inside_geometry: bool) {
    match value {
        serde_json::Value::Object(fields) => {
            for (name, value) in fields {
                let is_geometry = inside_geometry || name == "rect" || name == "viewport";
                normalize_layout_geometry(value, is_geometry);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                normalize_layout_geometry(value, inside_geometry);
            }
        }
        serde_json::Value::Null if inside_geometry => {
            *value = serde_json::Value::from(0.0);
        }
        _ => {}
    }
}

fn load_workspace() -> DockState<WorkspaceTab> {
    let path = std::env::current_dir()
        .unwrap_or_default()
        .join("hju-beat-layout.json");
    let Ok(bytes) = std::fs::read(path) else {
        return default_workspace();
    };
    let Ok(dock) = serde_json::from_slice::<DockState<WorkspaceTab>>(&bytes) else {
        return default_workspace();
    };
    let has_all_panels = [
        WorkspaceTab::Browser,
        WorkspaceTab::Playlist,
        WorkspaceTab::ChannelRack,
        WorkspaceTab::PianoRoll,
        WorkspaceTab::Mixer,
    ]
    .iter()
    .all(|tab| dock.find_tab(tab).is_some());
    if has_all_panels {
        dock
    } else {
        default_workspace()
    }
}

struct WorkspaceViewer<'a> {
    app: &'a mut HjuBeatApp,
}

impl TabViewer for WorkspaceViewer<'_> {
    type Tab = WorkspaceTab;

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match tab {
            WorkspaceTab::Browser => self.app.draw_browser(ui),
            WorkspaceTab::Playlist => self.app.draw_playlist(ui),
            WorkspaceTab::ChannelRack => self.app.draw_channel_rack(ui),
            WorkspaceTab::PianoRoll => self.app.draw_piano_roll(ui),
            WorkspaceTab::Mixer => self.app.draw_mixer(ui),
        }
    }

    fn closeable(&mut self, _tab: &mut Self::Tab) -> bool {
        false
    }

    fn allowed_in_windows(&self, _tab: &mut Self::Tab) -> bool {
        false
    }
}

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
    clips: Vec<Clip>,
    selected_pattern: usize,
    dock_state: DockState<WorkspaceTab>,
    logo_texture: Option<egui::TextureHandle>,
    export_status: Option<String>,
    project_path: String,
    project_status: Option<String>,
    note_velocity: u8,
    note_length_steps: u32,
    browser_filter: String,
}

fn pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    format!("{}{}", NAMES[(pitch % 12) as usize], pitch / 12 - 1)
}

fn set_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(15, 17, 21);
    visuals.faint_bg_color = PANEL;
    visuals.selection.bg_fill = Color32::from_rgb(42, 91, 73);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.inactive.bg_fill = PANEL_HI;
    visuals.widgets.inactive.weak_bg_fill = PANEL_HI;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(55, 62, 72);
    visuals.widgets.active.bg_fill = Color32::from_rgb(52, 111, 87);
    visuals.widgets.noninteractive.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(210, 215, 224));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(213, 218, 227));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(7.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.visuals.window_rounding = egui::Rounding::same(6.0);
    style.visuals.widgets.inactive.rounding = egui::Rounding::same(4.0);
    style.visuals.widgets.hovered.rounding = egui::Rounding::same(4.0);
    style.visuals.widgets.active.rounding = egui::Rounding::same(4.0);
    ctx.set_style(style);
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
            channels.iter().map(|c| c.pattern.clone()).collect(),
            vec![StepPattern::default(); channels.len()],
            vec![StepPattern::default(); channels.len()],
            vec![StepPattern::default(); channels.len()],
        ];
        let (engine, midi_connection, audio_error, midi_status) =
            match AudioEngine::new(channels.clone(), patterns.clone(), MasterClock::default()) {
                Ok((engine, midi_sender)) => {
                    match crate::midi::MidiInputConnection::connect_first(midi_sender) {
                        Ok(connection) => {
                            let status = format!("MIDI · {}", connection.device_name);
                            (Some(engine), Some(connection), None, status)
                        }
                        Err(error) => (Some(engine), None, None, format!("MIDI · {error}")),
                    }
                }
                Err(error) => (None, None, Some(error), "Audio offline".into()),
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
            clips: Vec::new(),
            selected_pattern: 0,
            dock_state: load_workspace(),
            logo_texture: None,
            export_status: None,
            project_path: "hju-beat-project.json".into(),
            project_status: None,
            note_velocity: 100,
            note_length_steps: 1,
            browser_filter: String::new(),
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
            clips: self.clips.clone(),
            selected_pattern: self.selected_pattern,
        }
    }

    fn save_project(&mut self) {
        self.project_status = Some(
            match self
                .project_document()
                .save(Path::new(&self.project_path), self.channels.len())
            {
                Ok(()) => format!("Saved · {}", self.project_path),
                Err(error) => format!("Save failed · {error}"),
            },
        );
    }

    fn load_project(&mut self) {
        self.project_status = Some(
            match ProjectDocument::load(Path::new(&self.project_path), self.channels.len()) {
                Ok(project) => {
                    self.channels = project.channels;
                    self.patterns = project.patterns;
                    self.mixer = project.mixer;
                    self.clock.bpm = project.bpm;
                    self.notes = project.notes;
                    self.clips = project.clips;
                    self.selected_pattern = project.selected_pattern;
                    self.copy_selected_lane_to_channels();
                    self.sync_engine();
                    format!("Loaded · {}", self.project_path)
                }
                Err(error) => format!("Load failed · {error}"),
            },
        );
    }

    fn copy_selected_lane_to_channels(&mut self) {
        for (index, channel) in self.channels.iter_mut().enumerate() {
            if let Some(lane) = self.patterns[self.selected_pattern].get(index) {
                channel.pattern = lane.clone();
            }
        }
    }

    fn select_pattern(&mut self, pattern: usize) {
        if pattern < self.patterns.len() && pattern != self.selected_pattern {
            self.selected_pattern = pattern;
            self.copy_selected_lane_to_channels();
            if let Some(engine) = &mut self.engine {
                engine.set_default_pattern(pattern);
            }
        }
    }

    fn sync_engine(&mut self) {
        self.playing = false;
        if let Some(engine) = &mut self.engine {
            engine.set_playing(false);
            engine.set_bpm(self.clock.bpm as f32);
            engine.set_master_gain(self.mixer.master.gain);
            engine.set_default_pattern(self.selected_pattern);
            for (index, track) in self.mixer.tracks.iter().enumerate() {
                engine.set_channel_mix(index, track.gain, track.pan);
            }
            for (pattern_index, pattern) in self.patterns.iter().enumerate() {
                for (channel_index, lane) in pattern.iter().enumerate() {
                    for step in 0..16 {
                        engine.set_step(pattern_index, channel_index, step, lane.is_on(step));
                    }
                }
            }
            for bar in 0..64 {
                engine.set_arrangement_bar(bar, None);
            }
            for clip in &self.clips {
                engine.set_arrangement_bar(
                    (clip.start_tick / TICKS_PER_BAR) as usize,
                    Some(clip.pattern_index),
                );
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

    fn focus_tab(&mut self, tab: WorkspaceTab) {
        if let Some(location) = self.dock_state.find_tab(&tab) {
            self.dock_state.set_active_tab(location);
            self.dock_state
                .set_focused_node_and_surface((location.0, location.1));
        }
    }

    fn save_workspace_layout(&mut self) {
        let result = workspace_layout_bytes(&self.dock_state)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                let path = std::env::current_dir()
                    .unwrap_or_default()
                    .join("hju-beat-layout.json");
                std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
                Ok(())
            });
        self.project_status = Some(match result {
            Ok(()) => "Workspace layout saved".into(),
            Err(error) => format!("Layout save failed · {error}"),
        });
    }

    fn reset_workspace_layout(&mut self) {
        self.dock_state = default_workspace();
        self.project_status = Some("Default dock layout restored".into());
    }

    fn draw_channel_rack(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Channel Rack");
            ui.label(RichText::new("STEP SEQUENCER").small().color(TEXT_DIM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("PATTERN {:02}", self.selected_pattern + 1))
                        .color(ACCENT)
                        .strong(),
                );
            });
        });
        section_card(ui, |ui| {
            egui::Grid::new("rack-grid")
                .spacing([6.0, 9.0])
                .striped(false)
                .show(ui, |ui| {
                    ui.label(RichText::new("CHANNEL").small().color(TEXT_DIM));
                    ui.label(RichText::new("MIX").small().color(TEXT_DIM));
                    for step in 0..16 {
                        ui.label(
                            RichText::new(if step % 4 == 0 {
                                format!("{}", step / 4 + 1)
                            } else {
                                "·".to_owned()
                            })
                            .small()
                            .color(TEXT_DIM),
                        );
                    }
                    ui.end_row();
                    for channel_index in 0..self.channels.len() {
                        ui.label(RichText::new(&self.channels[channel_index].name).strong());
                        ui.label(RichText::new("●  0.0 dB").small().color(ACCENT));
                        for step in 0..16 {
                            let on =
                                self.patterns[self.selected_pattern][channel_index].is_on(step);
                            let beat = step % 4 == 0;
                            let fill = if on {
                                if beat {
                                    ACCENT
                                } else {
                                    Color32::from_rgb(70, 160, 122)
                                }
                            } else if beat {
                                Color32::from_rgb(54, 59, 69)
                            } else {
                                PANEL_HI
                            };
                            let text = if on { "●" } else { "" };
                            if ui
                                .add_sized(
                                    [34.0, 32.0],
                                    egui::Button::new(
                                        RichText::new(text).color(Color32::from_rgb(20, 28, 25)),
                                    )
                                    .fill(fill),
                                )
                                .clicked()
                            {
                                let lane = &mut self.patterns[self.selected_pattern][channel_index];
                                lane.toggle(step);
                                let enabled = lane.is_on(step);
                                self.channels[channel_index].pattern = lane.clone();
                                if let Some(engine) = &mut self.engine {
                                    engine.set_step(
                                        self.selected_pattern,
                                        channel_index,
                                        step,
                                        enabled,
                                    );
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Add channel").color(TEXT_DIM));
            let _ = ui.button("＋ Sampler");
            let _ = ui.button("＋ Instrument");
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new("Pattern data is edited here, then placed as clips in the Playlist.")
                .small()
                .color(TEXT_DIM),
        );
    }

    fn draw_playlist(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Playlist");
            ui.label(RichText::new("SONG ARRANGEMENT").small().color(TEXT_DIM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("Draw mode").small().color(ACCENT));
            });
        });
        ui.add_space(6.0);
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let available = ui.available_width().max(680.0);
                let name_width = 126.0;
                let bar_width = ((available - name_width - 24.0) / 16.0).max(34.0);
                egui::Grid::new("playlist-arrangement")
                    .spacing([2.0, 3.0])
                    .show(ui, |ui| {
                        ui.add_sized(
                            [name_width, 30.0],
                            egui::Label::new(RichText::new("TRACK / BAR").small().color(TEXT_DIM)),
                        );
                        for bar in 0..16 {
                            ui.add_sized(
                                [bar_width, 30.0],
                                egui::Label::new(
                                    RichText::new(format!("{:02}", bar + 1))
                                        .small()
                                        .color(TEXT_DIM),
                                ),
                            );
                        }
                        ui.end_row();
                        for pattern_index in 0..4 {
                            let selected = self.selected_pattern == pattern_index;
                            let title = format!("Pattern {}", pattern_index + 1);
                            if ui
                                .add_sized(
                                    [name_width, 32.0],
                                    egui::Button::new(RichText::new(title).color(if selected {
                                        ACCENT
                                    } else {
                                        Color32::WHITE
                                    }))
                                    .fill(if selected {
                                        Color32::from_rgb(38, 64, 54)
                                    } else {
                                        PANEL
                                    }),
                                )
                                .clicked()
                            {
                                self.select_pattern(pattern_index);
                            }
                            for bar in 0..16 {
                                let tick = bar as u64 * TICKS_PER_BAR;
                                let occupied =
                                    self.clips.iter().position(|clip| clip.start_tick == tick);
                                let active = occupied.is_some_and(|index| {
                                    self.clips[index].pattern_index == pattern_index
                                });
                                let label = if active {
                                    format!("P{}", pattern_index + 1)
                                } else {
                                    String::new()
                                };
                                let fill = if active {
                                    Color32::from_rgb(53, 120, 91)
                                } else if bar % 4 == 0 {
                                    PANEL_HI
                                } else {
                                    PANEL
                                };
                                let button =
                                    egui::Button::new(RichText::new(label).small().strong())
                                        .fill(fill)
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if active { ACCENT } else { GRID },
                                        ));
                                if ui
                                    .add_sized([bar_width, 32.0], button)
                                    .on_hover_text(format!(
                                        "Bar {} · place Pattern {}",
                                        bar + 1,
                                        pattern_index + 1
                                    ))
                                    .clicked()
                                {
                                    if let Some(index) = occupied {
                                        if self.clips[index].pattern_index == pattern_index {
                                            self.clips.remove(index);
                                        } else {
                                            self.clips[index].pattern_index = pattern_index;
                                        }
                                    } else {
                                        self.clips.push(Clip {
                                            start_tick: tick,
                                            length_ticks: TICKS_PER_BAR,
                                            pattern_index,
                                        });
                                    }
                                    if let Some(engine) = &mut self.engine {
                                        let assigned = self
                                            .clips
                                            .iter()
                                            .find(|clip| clip.start_tick == tick)
                                            .map(|clip| clip.pattern_index);
                                        engine.set_arrangement_bar(bar, assigned);
                                    }
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(12.0);
        ui.label(RichText::new("Click a pattern row to select it. Click a bar cell to add, replace, or remove its clip.").small().color(TEXT_DIM));
    }

    fn draw_piano_roll(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Piano Roll");
            ui.label(
                RichText::new(format!(
                    "PATTERN {:02} · 1 BAR · 1/16 GRID",
                    self.selected_pattern + 1
                ))
                .small()
                .color(TEXT_DIM),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::Slider::new(&mut self.note_velocity, 1..=127)
                        .text("Velocity")
                        .show_value(true),
                );
                egui::ComboBox::from_id_salt("note-length")
                    .selected_text(format!("{} step", self.note_length_steps))
                    .show_ui(ui, |ui| {
                        for (steps, label) in [
                            (1, "1/16"),
                            (2, "1/8"),
                            (4, "1/4"),
                            (8, "1/2"),
                            (16, "1 bar"),
                        ] {
                            ui.selectable_value(&mut self.note_length_steps, steps, label);
                        }
                    });
            });
        });
        ui.separator();
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("piano-roll-full")
                    .spacing([1.0, 1.0])
                    .striped(false)
                    .show(ui, |ui| {
                        ui.add_sized(
                            [52.0, 28.0],
                            egui::Label::new(RichText::new("KEY").small().color(TEXT_DIM)),
                        );
                        for step in 0..16 {
                            ui.add_sized(
                                [48.0, 28.0],
                                egui::Label::new(
                                    RichText::new(if step % 4 == 0 {
                                        format!("BEAT {}", step / 4 + 1)
                                    } else {
                                        "·".into()
                                    })
                                    .small()
                                    .color(TEXT_DIM),
                                ),
                            );
                        }
                        ui.end_row();
                        for pitch in (48..=83).rev() {
                            let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
                            let key_fill = if black {
                                Color32::from_rgb(24, 26, 31)
                            } else {
                                Color32::from_rgb(183, 190, 199)
                            };
                            ui.add_sized(
                                [52.0, 22.0],
                                egui::Button::new(RichText::new(pitch_name(pitch)).small().color(
                                    if black {
                                        Color32::WHITE
                                    } else {
                                        Color32::from_rgb(30, 32, 37)
                                    },
                                ))
                                .fill(key_fill),
                            );
                            for step in 0..16 {
                                let tick = step as u64 * TICKS_PER_STEP;
                                let note_index = self.notes.iter().position(|note| {
                                    note.pitch == pitch && note.start_tick == tick
                                });
                                let active = note_index.is_some();
                                let fill = if active {
                                    ACCENT
                                } else if black {
                                    Color32::from_rgb(27, 30, 36)
                                } else {
                                    Color32::from_rgb(37, 40, 47)
                                };
                                let stroke = if step % 4 == 0 {
                                    Color32::from_rgb(78, 84, 96)
                                } else {
                                    GRID
                                };
                                let label = if active { "━━━━" } else { "" };
                                if ui
                                    .add_sized(
                                        [48.0, 22.0],
                                        egui::Button::new(
                                            RichText::new(label)
                                                .color(Color32::from_rgb(26, 38, 31)),
                                        )
                                        .fill(fill)
                                        .stroke(Stroke::new(1.0_f32, stroke)),
                                    )
                                    .clicked()
                                {
                                    if let Some(index) = note_index {
                                        self.notes.remove(index);
                                    } else if self.notes.len() < 128 {
                                        self.notes.push(Note {
                                            pitch,
                                            velocity: self.note_velocity,
                                            start_tick: tick,
                                            duration: TICKS_PER_STEP as u32
                                                * self.note_length_steps,
                                        });
                                    }
                                    self.sync_piano_notes();
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "{} notes · click a key cell to add/remove · note length follows the toolbar",
                self.notes.len()
            ))
            .small()
            .color(TEXT_DIM),
        );
    }

    fn draw_mixer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Mixer");
            ui.label(RichText::new("INSERTS → MASTER").small().color(TEXT_DIM));
        });
        ui.add_space(12.0);
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal_top(|ui| {
                for index in 0..self.mixer.tracks.len() {
                    let track = &mut self.mixer.tracks[index];
                    section_card(ui, |ui| {
                        ui.set_min_width(138.0);
                        ui.label(
                            RichText::new(format!("{:02} · {}", index + 1, track.name)).strong(),
                        );
                        ui.add_space(10.0);
                        ui.label(RichText::new("FX SLOTS").small().color(TEXT_DIM));
                        if track.effects.is_empty() {
                            ui.label(RichText::new("No effects").small().color(TEXT_DIM));
                        }
                        for slot in &mut track.effects {
                            ui.checkbox(&mut slot.enabled, &slot.label);
                        }
                        if ui.button("＋ Add slot").clicked() {
                            track.add_slot("Empty slot");
                        }
                        ui.add_space(8.0);
                        let gain = ui.add(
                            egui::Slider::new(&mut track.gain, 0.0..=1.5)
                                .vertical()
                                .text("GAIN"),
                        );
                        let pan = ui.add(egui::Slider::new(&mut track.pan, -1.0..=1.0).text("PAN"));
                        if gain.changed() || pan.changed() {
                            if let Some(engine) = &mut self.engine {
                                engine.set_channel_mix(index, track.gain, track.pan);
                            }
                        }
                        ui.label(
                            RichText::new(format!(
                                "{:.2} · {}",
                                track.gain,
                                if track.pan < -0.1 {
                                    "L"
                                } else if track.pan > 0.1 {
                                    "R"
                                } else {
                                    "C"
                                }
                            ))
                            .small()
                            .color(ACCENT),
                        );
                    });
                }
                let master = &mut self.mixer.master;
                section_card(ui, |ui| {
                    ui.set_min_width(150.0);
                    ui.label(RichText::new("MASTER").strong().color(ACCENT));
                    ui.add_space(10.0);
                    ui.label(RichText::new("OUTPUT").small().color(TEXT_DIM));
                    ui.add_space(58.0);
                    let gain = ui.add(
                        egui::Slider::new(&mut master.gain, 0.0..=1.5)
                            .vertical()
                            .text("LEVEL"),
                    );
                    if gain.changed() {
                        if let Some(engine) = &mut self.engine {
                            engine.set_master_gain(master.gain);
                        }
                    }
                    ui.label(RichText::new(format!("{:.2}", master.gain)).color(ACCENT));
                });
            });
        });
    }

    fn draw_browser(&mut self, ui: &mut egui::Ui) {
        if let Some(texture) = &self.logo_texture {
            ui.vertical_centered(|ui| {
                ui.add(egui::Image::new((texture.id(), Vec2::new(78.0, 120.0))));
            });
        }
        ui.separator();
        ui.label(RichText::new("BROWSER").small().strong().color(TEXT_DIM));
        ui.add(
            egui::TextEdit::singleline(&mut self.browser_filter)
                .hint_text("Search sounds, plugins…")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        browser_section(
            ui,
            "PROJECT",
            &["Current project", "Patterns", "Render exports"],
        );
        browser_section(
            ui,
            "CHANNELS",
            &["Kick · test oscillator", "Hat · test oscillator"],
        );
        browser_section(
            ui,
            "PLUGIN DATABASE",
            &["Instruments", "Effects", "CLAP / VST3"],
        );
        ui.label(
            RichText::new(format!("{} candidate(s) scanned", self.plugins.len()))
                .small()
                .color(TEXT_DIM),
        );
        ui.add_space(8.0);
        if ui.button("↗ Open Plugin folder").clicked() {
            self.project_status = Some("Plugin loading is not enabled yet; the host currently scans plugin candidates only.".into());
        }
    }
}

fn browser_section(ui: &mut egui::Ui, title: &str, entries: &[&str]) {
    egui::CollapsingHeader::new(
        RichText::new(title)
            .small()
            .strong()
            .color(Color32::from_rgb(186, 194, 206)),
    )
    .default_open(true)
    .show(ui, |ui| {
        for entry in entries {
            ui.horizontal(|ui| {
                ui.label(RichText::new("›").color(ACCENT));
                ui.label(RichText::new(*entry).small().color(TEXT_DIM));
            });
        }
    });
}

fn section_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, GRID))
        .inner_margin(egui::Margin::same(12.0))
        .rounding(egui::Rounding::same(6.0))
        .show(ui, add_contents);
}

impl eframe::App for HjuBeatApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        set_theme(ctx);
        if self.logo_texture.is_none() {
            const LOGO_BYTES: &[u8] = include_bytes!("../assets/brand/hju-beat-mark.jpg");
            if let Ok(decoded) = image::load_from_memory(LOGO_BYTES) {
                let rgba = decoded.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let pixels = rgba.into_raw();
                self.logo_texture = Some(ctx.load_texture(
                    "hju-beat-brand",
                    egui::ColorImage::from_rgba_unmultiplied(size, &pixels),
                    egui::TextureOptions::LINEAR,
                ));
            }
        }

        if ctx.input(|input| input.key_pressed(egui::Key::F5)) {
            self.focus_tab(WorkspaceTab::Playlist);
        }
        if ctx.input(|input| input.key_pressed(egui::Key::F6)) {
            self.focus_tab(WorkspaceTab::ChannelRack);
        }
        if ctx.input(|input| input.key_pressed(egui::Key::F7)) {
            self.focus_tab(WorkspaceTab::PianoRoll);
        }
        if ctx.input(|input| input.key_pressed(egui::Key::F9)) {
            self.focus_tab(WorkspaceTab::Mixer);
        }

        let focused_panel = self
            .dock_state
            .find_active_focused()
            .map(|(_, tab)| tab.title().to_owned())
            .unwrap_or_else(|| "Workspace".to_owned());

        egui::TopBottomPanel::top("brand-toolbar")
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(24, 27, 33))
                    .inner_margin(egui::Margin::symmetric(12.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(texture) = &self.logo_texture {
                        ui.add(egui::Image::new((texture.id(), Vec2::new(24.0, 38.0))));
                    } else {
                        ui.label(RichText::new("HJÚ").strong().color(ACCENT));
                    }
                    ui.label(RichText::new("BEAT").small().strong().color(Color32::WHITE));
                    ui.separator();
                    for (tab, shortcut) in [
                        (WorkspaceTab::Playlist, "F5"),
                        (WorkspaceTab::ChannelRack, "F6"),
                        (WorkspaceTab::PianoRoll, "F7"),
                        (WorkspaceTab::Mixer, "F9"),
                        (WorkspaceTab::Browser, ""),
                    ] {
                        let text = if shortcut.is_empty() {
                            tab.title().to_owned()
                        } else {
                            format!("{}  {}", tab.title(), shortcut)
                        };
                        if ui.small_button(text).clicked() {
                            self.focus_tab(tab);
                        }
                    }
                    ui.separator();
                    if ui.button("⏮").on_hover_text("Stop and rewind").clicked() {
                        self.playing = false;
                        if let Some(engine) = &mut self.engine {
                            engine.set_playing(false);
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(if self.playing { "Ⅱ" } else { "▶" })
                                    .strong()
                                    .color(ACCENT),
                            )
                            .min_size(Vec2::new(38.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.playing = !self.playing;
                        if let Some(engine) = &mut self.engine {
                            engine.set_playing(self.playing);
                        }
                    }
                    ui.label(RichText::new("BPM").small().color(TEXT_DIM));
                    let bpm = ui.add(
                        egui::DragValue::new(&mut self.clock.bpm)
                            .range(40.0..=240.0)
                            .speed(0.1)
                            .fixed_decimals(1),
                    );
                    if bpm.changed() {
                        if let Some(engine) = &mut self.engine {
                            engine.set_bpm(self.clock.bpm as f32);
                        }
                    }
                    let previous_pattern = self.selected_pattern;
                    egui::ComboBox::from_id_salt("selected-pattern")
                        .selected_text(format!("Pattern {}", self.selected_pattern + 1))
                        .show_ui(ui, |ui| {
                            for pattern in 0..self.patterns.len() {
                                ui.selectable_value(
                                    &mut self.selected_pattern,
                                    pattern,
                                    format!("Pattern {}", pattern + 1),
                                );
                            }
                        });
                    if previous_pattern != self.selected_pattern {
                        self.copy_selected_lane_to_channels();
                        if let Some(engine) = &mut self.engine {
                            engine.set_default_pattern(self.selected_pattern);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Export WAV").clicked() {
                            let path = std::env::current_dir()
                                .unwrap_or_default()
                                .join("hju-beat-export.wav");
                            self.export_status = Some(
                                match crate::export::render_song_wav(
                                    &path,
                                    &self.channels,
                                    &self.patterns,
                                    &self.clips,
                                    &self.notes,
                                    &self.mixer,
                                    self.clock.bpm,
                                    self.selected_pattern,
                                ) {
                                    Ok(frames) => {
                                        format!("Exported {frames} frames → {}", path.display())
                                    }
                                    Err(error) => format!("Export failed · {error}"),
                                },
                            );
                        }
                        if ui.button("Save layout").clicked() {
                            self.save_workspace_layout();
                        }
                        if ui.button("Reset layout").clicked() {
                            self.reset_workspace_layout();
                        }
                        if ui.button("Save").clicked() {
                            self.save_project();
                        }
                        if ui.button("Load").clicked() {
                            self.load_project();
                        }
                    });
                });
            });

        egui::TopBottomPanel::top("project-bar")
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(26, 29, 35))
                    .inner_margin(egui::Margin::symmetric(14.0, 4.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("PROJECT").small().strong().color(TEXT_DIM));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.project_path)
                            .desired_width(270.0)
                            .font(egui::TextStyle::Small),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("FOCUS · {focused_panel}"))
                            .small()
                            .color(ACCENT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(status) = &self.export_status {
                            ui.label(RichText::new(status).small().color(ACCENT));
                        }
                        if let Some(status) = &self.project_status {
                            ui.label(RichText::new(status).small().color(ACCENT));
                        }
                        if let Some(error) = &self.audio_error {
                            ui.label(
                                RichText::new(format!("AUDIO OFFLINE · {error}"))
                                    .small()
                                    .color(Color32::YELLOW),
                            );
                        }
                        ui.label(RichText::new(&self.midi_status).small().color(TEXT_DIM));
                    });
                });
            });

        egui::TopBottomPanel::bottom("statusbar")
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(24, 27, 33))
                    .inner_margin(egui::Margin::symmetric(12.0, 4.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("HJÚ SYSTEM · AUDIO WORKSTATION")
                            .small()
                            .color(TEXT_DIM),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("Pattern {}", self.selected_pattern + 1))
                            .small()
                            .color(ACCENT),
                    );
                    ui.label(
                        RichText::new("Drag panel tabs to dock, stack or resize")
                            .small()
                            .color(TEXT_DIM),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} notes · {} clips · 48 kHz",
                                self.notes.len(),
                                self.clips.len()
                            ))
                            .small()
                            .color(TEXT_DIM),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(5.0)),
            )
            .show(ctx, |ui| {
                let mut dock_state =
                    std::mem::replace(&mut self.dock_state, DockState::new(Vec::new()));
                let mut viewer = WorkspaceViewer { app: self };
                DockArea::new(&mut dock_state)
                    .id(egui::Id::new("hju-main-dock"))
                    .show_add_buttons(false)
                    .show_close_buttons(false)
                    .tab_context_menus(false)
                    .style(egui_dock::Style::from_egui(ui.style().as_ref()))
                    .show_inside(ui, &mut viewer);
                self.dock_state = dock_state;
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Ok(bytes) = workspace_layout_bytes(&self.dock_state) {
            let path = std::env::current_dir()
                .unwrap_or_default()
                .join("hju-beat-layout.json");
            let _ = std::fs::write(path, bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dock_layout_contains_all_panels_and_round_trips() {
        let dock = default_workspace();
        let tabs = [
            WorkspaceTab::Browser,
            WorkspaceTab::Playlist,
            WorkspaceTab::ChannelRack,
            WorkspaceTab::PianoRoll,
            WorkspaceTab::Mixer,
        ];
        assert!(tabs.iter().all(|tab| dock.find_tab(tab).is_some()));
        let serialized = workspace_layout_bytes(&dock).unwrap();
        let restored: DockState<WorkspaceTab> = serde_json::from_slice(&serialized).unwrap();
        assert!(tabs.iter().all(|tab| restored.find_tab(tab).is_some()));
        assert_eq!(restored.main_surface().num_tabs(), 5);
    }
}
