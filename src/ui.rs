use crate::{
    engine::AudioEngine,
    mixer::Mixer,
    plugin_host,
    project::ProjectDocument,
    sequencer::{Channel, Clip, MasterClock, Note, StepPattern, TICKS_PER_BAR, TICKS_PER_STEP},
};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use egui_dock::{DockArea, DockState, SurfaceIndex, TabViewer};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

const BG: Color32 = Color32::from_rgb(20, 22, 27);
const PANEL: Color32 = Color32::from_rgb(29, 32, 39);
const PANEL_HI: Color32 = Color32::from_rgb(38, 42, 51);
const GRID: Color32 = Color32::from_rgb(44, 48, 57);
const TEXT_DIM: Color32 = Color32::from_rgb(150, 158, 172);
const ACCENT: Color32 = Color32::from_rgb(113, 202, 157);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum WorkspaceTab {
    Browser,
    Playlist,
    ChannelRack,
    PianoRoll,
    Mixer,
}

const WORKSPACE_LAYOUT_VERSION: u32 = 2;

#[derive(Deserialize, Serialize)]
struct SavedWorkspace {
    version: u32,
    dock_state: DockState<WorkspaceTab>,
}

#[derive(Clone, Copy)]
enum PianoGestureMode {
    Move,
    Resize,
}

#[derive(Clone, Copy)]
struct PianoGesture {
    note_index: usize,
    mode: PianoGestureMode,
    pointer_origin: egui::Pos2,
    start_tick: u64,
    start_pitch: u8,
    start_duration: u32,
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

#[derive(Default, Deserialize, Serialize)]
struct BrowserHistory {
    favorite_plugins: HashSet<String>,
    recent_plugins: Vec<String>,
}

fn load_browser_history() -> BrowserHistory {
    let path = std::env::current_dir()
        .unwrap_or_default()
        .join("hju-beat-browser.json");
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn default_workspace() -> DockState<WorkspaceTab> {
    let mut dock = DockState::new(vec![WorkspaceTab::Playlist]);
    for tab in [
        WorkspaceTab::Browser,
        WorkspaceTab::ChannelRack,
        WorkspaceTab::PianoRoll,
        WorkspaceTab::Mixer,
    ] {
        add_floating_tab(&mut dock, tab);
    }
    dock
}

fn floating_window_geometry(tab: WorkspaceTab) -> (egui::Pos2, Vec2) {
    match tab {
        WorkspaceTab::Browser => (egui::pos2(8.0, 116.0), Vec2::new(248.0, 620.0)),
        WorkspaceTab::ChannelRack => (egui::pos2(266.0, 92.0), Vec2::new(650.0, 278.0)),
        WorkspaceTab::PianoRoll => (egui::pos2(206.0, 352.0), Vec2::new(840.0, 450.0)),
        WorkspaceTab::Mixer => (egui::pos2(1015.0, 126.0), Vec2::new(326.0, 610.0)),
        WorkspaceTab::Playlist => (egui::pos2(250.0, 110.0), Vec2::new(850.0, 620.0)),
    }
}

fn add_floating_tab(dock: &mut DockState<WorkspaceTab>, tab: WorkspaceTab) -> SurfaceIndex {
    add_floating_tab_at(dock, tab, floating_window_geometry(tab))
}

fn add_floating_tab_at(
    dock: &mut DockState<WorkspaceTab>,
    tab: WorkspaceTab,
    (position, size): (egui::Pos2, Vec2),
) -> SurfaceIndex {
    let surface = dock.add_window(vec![tab]);
    if let Some(window) = dock.get_window_state_mut(surface) {
        window.set_position(position).set_size(size);
    }
    surface
}

fn default_panel_geometries() -> HashMap<WorkspaceTab, (egui::Pos2, Vec2)> {
    [
        WorkspaceTab::Browser,
        WorkspaceTab::ChannelRack,
        WorkspaceTab::PianoRoll,
        WorkspaceTab::Mixer,
    ]
    .into_iter()
    .map(|tab| (tab, floating_window_geometry(tab)))
    .collect()
}

fn workspace_layout_bytes(dock: &DockState<WorkspaceTab>) -> Result<Vec<u8>, serde_json::Error> {
    let mut value = serde_json::to_value(SavedWorkspace {
        version: WORKSPACE_LAYOUT_VERSION,
        dock_state: dock.clone(),
    })?;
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
    let Ok(saved) = serde_json::from_slice::<SavedWorkspace>(&bytes) else {
        return default_workspace();
    };
    if saved.version != WORKSPACE_LAYOUT_VERSION {
        return default_workspace();
    }
    let has_any_panel = [
        WorkspaceTab::Browser,
        WorkspaceTab::Playlist,
        WorkspaceTab::ChannelRack,
        WorkspaceTab::PianoRoll,
        WorkspaceTab::Mixer,
    ]
    .iter()
    .any(|tab| saved.dock_state.find_tab(tab).is_some());
    if has_any_panel {
        saved.dock_state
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
        true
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
    piano_snap_steps: u32,
    selected_note: Option<usize>,
    piano_gesture: Option<PianoGesture>,
    mouse_preview_pitch: Option<u8>,
    panel_geometries: HashMap<WorkspaceTab, (egui::Pos2, Vec2)>,
    browser_filter: String,
    browser_history: BrowserHistory,
    piano_octave: u8,
    active_keyboard_notes: HashMap<egui::Key, u8>,
    rotary_drag_origin: Option<(egui::Id, f32)>,
    show_shortcuts: bool,
}

fn pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    format!("{}{}", NAMES[(pitch % 12) as usize], pitch / 12 - 1)
}

fn piano_key_offset(key: egui::Key) -> Option<u8> {
    Some(match key {
        egui::Key::A => 0,
        egui::Key::W => 1,
        egui::Key::S => 2,
        egui::Key::E => 3,
        egui::Key::D => 4,
        egui::Key::F => 5,
        egui::Key::T => 6,
        egui::Key::G => 7,
        egui::Key::Y => 8,
        egui::Key::H => 9,
        egui::Key::U => 10,
        egui::Key::J => 11,
        egui::Key::K => 12,
        _ => return None,
    })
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
        let mut snare = Channel::snare();
        snare.pattern.steps[4] = true;
        snare.pattern.steps[12] = true;
        let mut open_hat = Channel::open_hat();
        open_hat.pattern.steps[14] = true;
        let channels = vec![
            kick,
            hat,
            snare,
            Channel::clap(),
            open_hat,
            Channel::tom(),
            Channel::shaker(),
        ];
        let patterns = vec![
            channels.iter().map(|c| c.pattern.clone()).collect(),
            vec![StepPattern::default(); channels.len()],
            vec![StepPattern::default(); channels.len()],
            vec![StepPattern::default(); channels.len()],
        ];
        let mixer = Mixer::for_channel_names(
            &channels
                .iter()
                .map(|channel| channel.name.clone())
                .collect::<Vec<_>>(),
        );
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
            mixer,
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
            browser_history: load_browser_history(),
            piano_octave: 4,
            active_keyboard_notes: HashMap::new(),
            piano_snap_steps: 1,
            selected_note: None,
            piano_gesture: None,
            mouse_preview_pitch: None,
            panel_geometries: default_panel_geometries(),
            rotary_drag_origin: None,
            show_shortcuts: false,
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
            match self.project_document().save(Path::new(&self.project_path)) {
                Ok(()) => format!("Saved · {}", self.project_path),
                Err(error) => format!("Save failed · {error}"),
            },
        );
    }

    fn load_project(&mut self) {
        self.project_status = Some(match ProjectDocument::load(Path::new(&self.project_path)) {
            Ok(project) => {
                self.channels = project.channels;
                self.patterns = project.patterns;
                self.mixer = project.mixer;
                self.clock.bpm = project.bpm;
                self.notes = project.notes;
                self.clips = project.clips;
                self.selected_pattern = project.selected_pattern;
                self.rebuild_audio_engine();
                self.copy_selected_lane_to_channels();
                self.sync_engine();
                format!("Loaded · {}", self.project_path)
            }
            Err(error) => format!("Load failed · {error}"),
        });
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
            engine.set_pattern_count(self.patterns.len());
            for (index, track) in self.mixer.tracks.iter().enumerate() {
                engine.set_channel_mix(index, track.gain, track.pan);
            }
            for (pattern_index, pattern) in self.patterns.iter().enumerate() {
                engine.set_pattern_data(pattern_index, pattern);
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

    fn sync_piano_note(&mut self, index: usize) {
        if let Some(engine) = &mut self.engine {
            engine.set_piano_note(index, self.notes.get(index).copied());
        }
    }

    fn rebuild_audio_engine(&mut self) {
        self._midi_connection = None;
        self.engine = None;
        self.audio_error = None;
        match AudioEngine::new(
            self.channels.clone(),
            self.patterns.clone(),
            self.clock.clone(),
        ) {
            Ok((engine, midi_sender)) => {
                self.engine = Some(engine);
                match crate::midi::MidiInputConnection::connect_first(midi_sender) {
                    Ok(connection) => {
                        self.midi_status = format!("MIDI · {}", connection.device_name);
                        self._midi_connection = Some(connection);
                    }
                    Err(error) => self.midi_status = format!("MIDI · {error}"),
                }
            }
            Err(error) => {
                self.audio_error = Some(error);
                self.midi_status = "MIDI offline".into();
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

    fn remember_panel_geometries(&mut self) {
        for tab in [
            WorkspaceTab::Browser,
            WorkspaceTab::ChannelRack,
            WorkspaceTab::PianoRoll,
            WorkspaceTab::Mixer,
        ] {
            let Some((surface, _, _)) = self.dock_state.find_tab(&tab) else {
                continue;
            };
            if surface.is_main() {
                continue;
            }
            let rect = self
                .dock_state
                .get_window_state(surface)
                .map(|window| window.rect());
            if let Some(rect) = rect.filter(|rect| rect.width() > 50.0 && rect.height() > 50.0) {
                self.panel_geometries.insert(tab, (rect.min, rect.size()));
            }
        }
    }

    fn toggle_tab(&mut self, tab: WorkspaceTab) {
        self.remember_panel_geometries();
        if let Some(location) = self.dock_state.find_tab(&tab) {
            self.dock_state.remove_tab(location);
            self.focus_first_visible_tab();
        } else {
            let geometry = self
                .panel_geometries
                .get(&tab)
                .copied()
                .unwrap_or_else(|| floating_window_geometry(tab));
            add_floating_tab_at(&mut self.dock_state, tab, geometry);
            self.focus_tab(tab);
        }
    }

    fn focus_first_visible_tab(&mut self) {
        for tab in [
            WorkspaceTab::Playlist,
            WorkspaceTab::ChannelRack,
            WorkspaceTab::PianoRoll,
            WorkspaceTab::Mixer,
            WorkspaceTab::Browser,
        ] {
            if self.dock_state.find_tab(&tab).is_some() {
                self.focus_tab(tab);
                break;
            }
        }
    }

    fn add_pattern(&mut self) {
        if self.patterns.len() >= crate::sequencer::MAX_PATTERN_COUNT {
            self.project_status = Some("Pattern limit reached for this build".into());
            return;
        }
        self.patterns
            .push(vec![StepPattern::default(); self.channels.len()]);
        let pattern = self.patterns.len() - 1;
        if let Some(engine) = &mut self.engine {
            engine.set_pattern_data(pattern, &self.patterns[pattern]);
        }
        self.select_pattern(pattern);
        self.project_status = Some(format!("Created Pattern {}", pattern + 1));
    }

    fn select_pattern_offset(&mut self, offset: isize) {
        let selected = (self.selected_pattern as isize + offset)
            .clamp(0, self.patterns.len().saturating_sub(1) as isize)
            as usize;
        self.select_pattern(selected);
    }

    fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        if let Some(engine) = &mut self.engine {
            engine.set_playing(playing);
        }
    }

    fn stop_and_rewind(&mut self) {
        self.set_playing(false);
        if let Some(engine) = &mut self.engine {
            engine.preview_all_notes_off();
        }
        self.active_keyboard_notes.clear();
        self.mouse_preview_pitch = None;
    }

    fn export_wav(&mut self) {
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
                Ok(frames) => format!("Exported {frames} frames → {}", path.display()),
                Err(error) => format!("Export failed · {error}"),
            },
        );
    }

    fn process_keyboard(&mut self, ctx: &egui::Context) {
        let piano_active = self
            .dock_state
            .find_active_focused()
            .is_some_and(|(_, tab)| *tab == WorkspaceTab::PianoRoll);
        let text_input_active = ctx.wants_keyboard_input();
        let actions = ctx.input(|input| {
            let control = input.modifiers.ctrl;
            (
                input.key_pressed(egui::Key::F1),
                input.key_pressed(egui::Key::F5),
                input.key_pressed(egui::Key::F6),
                input.key_pressed(egui::Key::F7),
                input.key_pressed(egui::Key::F8),
                input.key_pressed(egui::Key::F9),
                !control && input.key_pressed(egui::Key::Space),
                !control && input.key_pressed(egui::Key::Home),
                control && input.key_pressed(egui::Key::S),
                control && input.key_pressed(egui::Key::O),
                control && input.key_pressed(egui::Key::E),
                control && input.key_pressed(egui::Key::N),
                input.key_pressed(egui::Key::PageUp),
                input.key_pressed(egui::Key::PageDown),
                input.key_pressed(egui::Key::Z),
                input.key_pressed(egui::Key::X),
                input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::Key {
                            key,
                            pressed,
                            repeat,
                            ..
                        } if !repeat => Some((*key, *pressed)),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
            )
        });

        if !text_input_active {
            if actions.0 {
                self.show_shortcuts = true;
            }
            if actions.1 {
                self.toggle_tab(WorkspaceTab::Playlist);
            }
            if actions.2 {
                self.toggle_tab(WorkspaceTab::ChannelRack);
            }
            if actions.3 {
                self.toggle_tab(WorkspaceTab::PianoRoll);
            }
            if actions.4 {
                self.toggle_tab(WorkspaceTab::Browser);
            }
            if actions.5 {
                self.toggle_tab(WorkspaceTab::Mixer);
            }
            if actions.6 {
                self.set_playing(!self.playing);
            }
            if actions.7 {
                self.stop_and_rewind();
            }
            if actions.8 {
                self.save_project();
            }
            if actions.9 {
                self.load_project();
            }
            if actions.10 {
                self.export_wav();
            }
            if actions.11 {
                self.add_pattern();
            }
            if actions.12 {
                self.select_pattern_offset(-1);
            }
            if actions.13 {
                self.select_pattern_offset(1);
            }
        }

        if !piano_active || text_input_active {
            for (_, pitch) in self.active_keyboard_notes.drain() {
                if let Some(engine) = &mut self.engine {
                    engine.preview_note_off(pitch);
                }
            }
            if let Some(pitch) = self.mouse_preview_pitch.take() {
                if let Some(engine) = &mut self.engine {
                    engine.preview_note_off(pitch);
                }
            }
            return;
        }

        if actions.14 {
            self.piano_octave = self.piano_octave.saturating_sub(1).max(1);
        }
        if actions.15 {
            self.piano_octave = self.piano_octave.saturating_add(1).min(8);
        }
        let base_pitch = (self.piano_octave as u16 + 1) * 12;
        for (key, pressed) in actions.16 {
            let Some(offset) = piano_key_offset(key) else {
                continue;
            };
            if pressed {
                if self.active_keyboard_notes.contains_key(&key) {
                    continue;
                }
                let pitch = (base_pitch + offset as u16).min(127) as u8;
                self.active_keyboard_notes.insert(key, pitch);
                if let Some(engine) = &mut self.engine {
                    engine.preview_note_on(pitch, self.note_velocity);
                }
            } else if let Some(pitch) = self.active_keyboard_notes.remove(&key) {
                if let Some(engine) = &mut self.engine {
                    engine.preview_note_off(pitch);
                }
            }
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
        self.panel_geometries = default_panel_geometries();
        self.project_status = Some("Floating workspace restored".into());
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
                if ui.small_button("＋ Pattern  ·  Ctrl+N").clicked() {
                    self.add_pattern();
                }
                ui.label(
                    RichText::new(format!("{} patterns", self.patterns.len()))
                        .small()
                        .color(ACCENT),
                );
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
                        for pattern_index in 0..self.patterns.len() {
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
        const KEY_W: f32 = 56.0;
        const STEP_W: f32 = 28.0;
        const ROW_H: f32 = 21.0;
        const HEADER_H: f32 = 30.0;
        const VELOCITY_H: f32 = 78.0;
        const LOW_PITCH: u8 = 36;
        const HIGH_PITCH: u8 = 83;
        const BAR_COUNT: usize = 4;
        const STEPS: usize = BAR_COUNT * 16;
        const SNAP_CHOICES: [(u32, &str); 4] = [(1, "1/16"), (2, "1/8"), (4, "1/4"), (8, "1/2")];

        if self
            .selected_note
            .is_some_and(|index| index >= self.notes.len())
        {
            self.selected_note = None;
        }
        let grid_width = STEP_W * STEPS as f32;
        let grid_height = HEADER_H + ROW_H * f32::from(HIGH_PITCH - LOW_PITCH + 1);

        ui.horizontal(|ui| {
            ui.heading("Piano Roll");
            ui.label(
                RichText::new(format!(
                    "PATTERN {:02} · 4 BARS · NOTE WIDTH = DURATION",
                    self.selected_pattern + 1
                ))
                .small()
                .color(TEXT_DIM),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let selected = self.selected_note;
                let velocity_changed = if let Some(index) = selected {
                    ui.add(
                        egui::Slider::new(&mut self.notes[index].velocity, 1..=127)
                            .text("Velocity"),
                    )
                    .changed()
                } else {
                    ui.add(
                        egui::Slider::new(&mut self.note_velocity, 1..=127)
                            .text("New note velocity"),
                    )
                    .changed()
                };
                if velocity_changed {
                    if let Some(index) = selected {
                        self.sync_piano_note(index);
                    }
                }

                egui::ComboBox::from_id_salt("piano-note-length")
                    .selected_text(format!("Length · {} step", self.note_length_steps))
                    .show_ui(ui, |ui| {
                        for (steps, label) in [
                            (1, "1/16"),
                            (2, "1/8"),
                            (4, "1/4"),
                            (8, "1/2"),
                            (16, "1 bar"),
                            (32, "2 bars"),
                            (64, "4 bars"),
                        ] {
                            ui.selectable_value(
                                &mut self.note_length_steps,
                                steps,
                                format!("{label} · {steps} steps"),
                            );
                        }
                    });

                egui::ComboBox::from_id_salt("piano-snap")
                    .selected_text(format!(
                        "Snap · {}",
                        SNAP_CHOICES
                            .iter()
                            .find(|(steps, _)| *steps == self.piano_snap_steps)
                            .map(|(_, label)| *label)
                            .unwrap_or("1/16")
                    ))
                    .show_ui(ui, |ui| {
                        for (steps, label) in SNAP_CHOICES {
                            ui.selectable_value(
                                &mut self.piano_snap_steps,
                                steps,
                                format!("{label} · snap"),
                            );
                        }
                    });
            });
        });
        ui.separator();
        ui.label(
            RichText::new(format!(
                "Vertical = pitch · horizontal = time · drag a note body to move it · drag its right edge to set duration · right-click to delete · keyboard A W S E D F T G Y H U J K plays while this panel is focused"
            ))
            .small()
            .color(TEXT_DIM),
        );

        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let canvas_height = grid_height + 10.0 + VELOCITY_H;
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(KEY_W + grid_width, canvas_height),
                    egui::Sense::hover(),
                );
                let painter = ui.painter_at(rect);
                let grid_left = rect.left() + KEY_W;
                let grid_top = rect.top() + HEADER_H;
                let grid_bottom = grid_top + ROW_H * f32::from(HIGH_PITCH - LOW_PITCH + 1);
                let snap = self.piano_snap_steps.max(1) as i32;
                let ticks_per_step = TICKS_PER_STEP as f64;
                let pointer_down =
                    ui.input(|input| input.pointer.button_down(egui::PointerButton::Primary));

                painter.rect_filled(rect, 3.0, Color32::from_rgb(17, 19, 24));
                painter.text(
                    egui::pos2(rect.left() + 7.0, rect.top() + HEADER_H * 0.5),
                    egui::Align2::LEFT_CENTER,
                    "PIANO",
                    egui::FontId::proportional(10.0),
                    TEXT_DIM,
                );

                for bar in 0..BAR_COUNT {
                    let bar_x = grid_left + bar as f32 * STEP_W * 16.0;
                    painter.text(
                        egui::pos2(bar_x + 5.0, rect.top() + 9.0),
                        egui::Align2::LEFT_CENTER,
                        format!("BAR {}", bar + 1),
                        egui::FontId::proportional(10.0),
                        ACCENT,
                    );
                    for beat in 0..4 {
                        let beat_x = bar_x + beat as f32 * STEP_W * 4.0;
                        painter.text(
                            egui::pos2(beat_x + 4.0, rect.top() + 22.0),
                            egui::Align2::LEFT_CENTER,
                            format!("{}", beat + 1),
                            egui::FontId::proportional(9.0),
                            TEXT_DIM,
                        );
                    }
                }

                for pitch in (LOW_PITCH..=HIGH_PITCH).rev() {
                    let row = usize::from(HIGH_PITCH - pitch);
                    let y = grid_top + row as f32 * ROW_H;
                    let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
                    let key_rect = egui::Rect::from_min_size(
                        egui::pos2(rect.left(), y),
                        Vec2::new(KEY_W, ROW_H),
                    );
                    painter.rect_filled(
                        key_rect,
                        1.0,
                        if black {
                            Color32::from_rgb(31, 34, 41)
                        } else {
                            Color32::from_rgb(176, 183, 192)
                        },
                    );
                    painter.text(
                        key_rect.left_center() + Vec2::new(7.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        pitch_name(pitch),
                        egui::FontId::proportional(10.0),
                        if black {
                            Color32::WHITE
                        } else {
                            Color32::from_rgb(25, 28, 34)
                        },
                    );
                    let key_response = ui.interact(
                        key_rect,
                        ui.make_persistent_id(("piano-preview-key", pitch)),
                        egui::Sense::click_and_drag(),
                    );
                    if pointer_down
                        && key_response.hovered()
                        && self.mouse_preview_pitch != Some(pitch)
                    {
                        if let Some(previous_pitch) = self.mouse_preview_pitch {
                            if let Some(engine) = &mut self.engine {
                                engine.preview_note_off(previous_pitch);
                            }
                        }
                        if let Some(engine) = &mut self.engine {
                            engine.preview_note_on(pitch, 96);
                        }
                        self.mouse_preview_pitch = Some(pitch);
                    }

                    let row_color = if black {
                        Color32::from_rgb(24, 27, 33)
                    } else {
                        Color32::from_rgb(31, 34, 41)
                    };
                    let row_rect = egui::Rect::from_min_size(
                        egui::pos2(grid_left, y),
                        Vec2::new(grid_width, ROW_H),
                    );
                    painter.rect_filled(row_rect, 0.0, row_color);
                    painter.line_segment(
                        [row_rect.left_bottom(), row_rect.right_bottom()],
                        Stroke::new(1.0_f32, GRID),
                    );
                }

                if !pointer_down {
                    if let Some(pitch) = self.mouse_preview_pitch.take() {
                        if let Some(engine) = &mut self.engine {
                            engine.preview_note_off(pitch);
                        }
                    }
                }

                for step in 0..=STEPS {
                    let x = grid_left + step as f32 * STEP_W;
                    let (width, color) = if step % 16 == 0 {
                        (1.5, Color32::from_rgb(88, 104, 119))
                    } else if step % 4 == 0 {
                        (1.0_f32, Color32::from_rgb(66, 75, 87))
                    } else {
                        (1.0_f32, GRID)
                    };
                    painter.line_segment(
                        [egui::pos2(x, grid_top), egui::pos2(x, grid_bottom)],
                        Stroke::new(width, color),
                    );
                }

                for pitch in (LOW_PITCH..=HIGH_PITCH).rev() {
                    let row = usize::from(HIGH_PITCH - pitch);
                    let y = grid_top + row as f32 * ROW_H;
                    for step in 0..STEPS {
                        let tick = (step as f64 * ticks_per_step) as u64;
                        let occupied = self.notes.iter().any(|note| {
                            note.pitch == pitch
                                && note.start_tick <= tick
                                && tick < note.start_tick.saturating_add(note.duration as u64)
                        });
                        if occupied {
                            continue;
                        }
                        let cell_rect = egui::Rect::from_min_size(
                            egui::pos2(grid_left + step as f32 * STEP_W, y),
                            Vec2::new(STEP_W, ROW_H),
                        );
                        let response = ui.interact(
                            cell_rect,
                            ui.make_persistent_id(("piano-empty-cell", pitch, step)),
                            egui::Sense::click(),
                        );
                        if response.clicked() && self.notes.len() < 128 {
                            let snapped_step =
                                ((step as i32 + snap / 2) / snap * snap).clamp(0, STEPS as i32 - 1);
                            let start_tick = snapped_step as u64 * TICKS_PER_STEP;
                            let already_occupied = self.notes.iter().any(|note| {
                                note.pitch == pitch
                                    && note.start_tick
                                        <= start_tick.saturating_add(TICKS_PER_STEP - 1)
                                    && start_tick
                                        < note.start_tick.saturating_add(note.duration as u64)
                            });
                            if !already_occupied {
                                let remaining_steps = STEPS as u32 - snapped_step as u32;
                                let duration_steps =
                                    self.note_length_steps.max(1).min(remaining_steps);
                                self.notes.push(Note {
                                    pitch,
                                    velocity: self.note_velocity,
                                    start_tick,
                                    duration: duration_steps * TICKS_PER_STEP as u32,
                                });
                                self.selected_note = Some(self.notes.len() - 1);
                                self.sync_piano_notes();
                            }
                        }
                    }
                }

                for index in 0..self.notes.len() {
                    let note = self.notes[index];
                    if !(LOW_PITCH..=HIGH_PITCH).contains(&note.pitch)
                        || note.start_tick >= (STEPS as u64 * TICKS_PER_STEP)
                    {
                        continue;
                    }
                    let start_step = note.start_tick as f32 / TICKS_PER_STEP as f32;
                    let duration_steps = (note.duration as f32 / TICKS_PER_STEP as f32).max(0.125);
                    let visible_steps = duration_steps.min(STEPS as f32 - start_step);
                    let x = grid_left + start_step * STEP_W + 1.0;
                    let y = grid_top + f32::from(HIGH_PITCH - note.pitch) * ROW_H + 2.0;
                    let width = (visible_steps * STEP_W - 2.0).max(5.0);
                    let note_rect =
                        egui::Rect::from_min_size(egui::pos2(x, y), Vec2::new(width, ROW_H - 4.0));
                    let selected = self.selected_note == Some(index);
                    let fill = if selected {
                        Color32::from_rgb(123, 222, 170)
                    } else {
                        Color32::from_rgb(83, 177, 132)
                    };
                    painter.rect_filled(note_rect, 3.0, fill);
                    painter.rect_stroke(
                        note_rect,
                        3.0,
                        Stroke::new(
                            if selected { 1.5_f32 } else { 1.0_f32 },
                            if selected {
                                Color32::WHITE
                            } else {
                                Color32::from_rgb(172, 241, 203)
                            },
                        ),
                    );
                    if width > 24.0 {
                        painter.text(
                            note_rect.left_center() + Vec2::new(5.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            format!("{} · v{}", pitch_name(note.pitch), note.velocity),
                            egui::FontId::proportional(9.0),
                            Color32::from_rgb(19, 32, 26),
                        );
                    }
                    let handle_width = width.min(9.0).max(5.0);
                    let handle = egui::Rect::from_min_max(
                        egui::pos2(note_rect.right() - handle_width, note_rect.top() + 2.0),
                        egui::pos2(note_rect.right() - 1.0, note_rect.bottom() - 2.0),
                    );
                    painter.rect_filled(handle, 2.0, Color32::from_rgb(43, 114, 81));

                    let response = ui.interact(
                        note_rect,
                        ui.make_persistent_id(("piano-note", index)),
                        egui::Sense::click_and_drag(),
                    );
                    if response.secondary_clicked() {
                        self.notes.remove(index);
                        self.selected_note = None;
                        self.piano_gesture = None;
                        self.sync_piano_notes();
                        break;
                    }
                    if response.clicked() {
                        self.selected_note = Some(index);
                        let steps = (note.duration as f32 / TICKS_PER_STEP as f32)
                            .round()
                            .max(1.0) as u32;
                        self.note_length_steps = steps;
                    }
                    if response.drag_started() {
                        let pointer = response
                            .interact_pointer_pos()
                            .unwrap_or(note_rect.right_center());
                        let resize_edge = pointer.x >= note_rect.right() - 10.0;
                        let drag_delta = response.drag_delta();
                        self.piano_gesture = Some(PianoGesture {
                            note_index: index,
                            mode: if resize_edge {
                                PianoGestureMode::Resize
                            } else {
                                PianoGestureMode::Move
                            },
                            pointer_origin: pointer - drag_delta,
                            start_tick: note.start_tick,
                            start_pitch: note.pitch,
                            start_duration: note.duration,
                        });
                        self.selected_note = Some(index);
                    }
                    if let Some(gesture) = self.piano_gesture {
                        if gesture.note_index == index && response.dragged() {
                            let pointer = response
                                .interact_pointer_pos()
                                .unwrap_or(gesture.pointer_origin);
                            let delta = pointer - gesture.pointer_origin;
                            let snapped_delta =
                                ((delta.x / STEP_W / snap as f32).round() as i32) * snap;
                            match gesture.mode {
                                PianoGestureMode::Move => {
                                    let duration_steps = (gesture.start_duration as f32
                                        / TICKS_PER_STEP as f32)
                                        .ceil()
                                        .max(1.0)
                                        as i32;
                                    let start_step =
                                        (gesture.start_tick as f32 / TICKS_PER_STEP as f32).round()
                                            as i32;
                                    let max_start = (STEPS as i32 - duration_steps).max(0);
                                    let next_step =
                                        (start_step + snapped_delta).clamp(0, max_start);
                                    let pitch_delta = (-delta.y / ROW_H).round() as i16;
                                    self.notes[index].start_tick =
                                        next_step as u64 * TICKS_PER_STEP;
                                    self.notes[index].pitch = (i16::from(gesture.start_pitch)
                                        + pitch_delta)
                                        .clamp(i16::from(LOW_PITCH), i16::from(HIGH_PITCH))
                                        as u8;
                                }
                                PianoGestureMode::Resize => {
                                    let start_step =
                                        (gesture.start_tick as f32 / TICKS_PER_STEP as f32).round()
                                            as i32;
                                    let original_steps = (gesture.start_duration as f32
                                        / TICKS_PER_STEP as f32)
                                        .round()
                                        .max(1.0)
                                        as i32;
                                    let max_steps = (STEPS as i32 - start_step).max(1);
                                    let minimum = snap.min(max_steps);
                                    let next_steps =
                                        (original_steps + snapped_delta).clamp(minimum, max_steps);
                                    self.notes[index].duration =
                                        next_steps as u32 * TICKS_PER_STEP as u32;
                                }
                            }
                            self.sync_piano_note(index);
                        }
                    }
                    if response.drag_stopped() {
                        self.piano_gesture = None;
                    }
                }

                let velocity_top = grid_bottom + 10.0;
                let velocity_rect = egui::Rect::from_min_size(
                    egui::pos2(grid_left, velocity_top),
                    Vec2::new(grid_width, VELOCITY_H),
                );
                painter.rect_filled(velocity_rect, 2.0, Color32::from_rgb(22, 25, 31));
                painter.text(
                    velocity_rect.left_top() + Vec2::new(6.0, 6.0),
                    egui::Align2::LEFT_TOP,
                    "VELOCITY",
                    egui::FontId::proportional(9.0),
                    TEXT_DIM,
                );
                let velocity_bottom = velocity_rect.bottom() - 5.0;
                for index in 0..self.notes.len() {
                    let note = self.notes[index];
                    if note.start_tick >= (STEPS as u64 * TICKS_PER_STEP) {
                        continue;
                    }
                    let start_step = note.start_tick as f32 / TICKS_PER_STEP as f32;
                    let x = grid_left + start_step * STEP_W + 3.0;
                    let top = velocity_rect.top() + 19.0;
                    let usable_height = (velocity_bottom - top).max(1.0);
                    let bar_height = usable_height * f32::from(note.velocity) / 127.0;
                    let bar_rect = egui::Rect::from_min_max(
                        egui::pos2(x, velocity_bottom - bar_height),
                        egui::pos2(x + STEP_W - 6.0, velocity_bottom),
                    );
                    let selected = self.selected_note == Some(index);
                    painter.rect_filled(
                        bar_rect,
                        2.0,
                        if selected {
                            Color32::from_rgb(129, 187, 242)
                        } else {
                            Color32::from_rgb(75, 121, 168)
                        },
                    );
                    let response = ui.interact(
                        bar_rect.expand2(Vec2::new(3.0, 1.0)),
                        ui.make_persistent_id(("piano-velocity", index)),
                        egui::Sense::click_and_drag(),
                    );
                    if response.clicked() {
                        self.selected_note = Some(index);
                    }
                    if pointer_down && response.hovered() {
                        self.selected_note = Some(index);
                        if let Some(pointer) = response.interact_pointer_pos() {
                            let velocity = ((velocity_bottom - pointer.y) / usable_height * 127.0)
                                .round()
                                .clamp(1.0, 127.0) as u8;
                            if self.notes[index].velocity != velocity {
                                self.notes[index].velocity = velocity;
                                self.sync_piano_note(index);
                            }
                        }
                    }
                }
            });
        ui.add_space(5.0);
        ui.label(
            RichText::new(format!(
                "{} notes · note rectangles are MIDI events: their width is how long the instrument sustains the pitch",
                self.notes.len()
            ))
            .small()
            .color(TEXT_DIM),
        );
    }
    fn draw_mixer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Mixer");
            ui.label(
                RichText::new("VERTICAL STRIPS · INSERTS → MASTER")
                    .small()
                    .color(TEXT_DIM),
            );
        });
        ui.add_space(5.0);
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal_top(|ui| {
                for index in 0..self.mixer.tracks.len() {
                    let track = &mut self.mixer.tracks[index];
                    ui.allocate_ui_with_layout(
                        Vec2::new(102.0, 320.0),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            egui::Frame::group(ui.style())
                                .fill(PANEL)
                                .stroke(Stroke::new(1.0_f32, GRID))
                                .inner_margin(egui::Margin::symmetric(5.0, 7.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(88.0);
                                    ui.label(
                                        RichText::new(format!("{:02}", index + 1))
                                            .small()
                                            .color(TEXT_DIM),
                                    );
                                    ui.label(RichText::new(short_name(&track.name, 10)).strong());
                                    let gain_db = if track.gain <= 0.0001 {
                                        "−∞ dB".to_owned()
                                    } else {
                                        format!("{:+.1} dB", 20.0 * track.gain.log10())
                                    };
                                    ui.label(RichText::new(gain_db).small().color(ACCENT));
                                    let gain = ui.add_sized(
                                        Vec2::new(22.0, 132.0),
                                        egui::Slider::new(&mut track.gain, 0.0..=1.5)
                                            .vertical()
                                            .show_value(false),
                                    );
                                    ui.label(RichText::new("GAIN").small().color(TEXT_DIM));
                                    ui.horizontal(|ui| {
                                        let (_, pan_changed) = rotary_control(
                                            ui,
                                            format!("mixer-pan-{index}"),
                                            "PAN",
                                            &mut track.pan,
                                            -1.0,
                                            1.0,
                                            &mut self.rotary_drag_origin,
                                        );
                                        let (_, send_changed) = rotary_control(
                                            ui,
                                            format!("mixer-send-{index}"),
                                            "SEND",
                                            &mut track.send,
                                            0.0,
                                            1.0,
                                            &mut self.rotary_drag_origin,
                                        );
                                        if pan_changed || send_changed {
                                            if let Some(engine) = &mut self.engine {
                                                engine
                                                    .set_channel_mix(index, track.gain, track.pan);
                                            }
                                        }
                                    });
                                    if gain.changed() {
                                        if let Some(engine) = &mut self.engine {
                                            engine.set_channel_mix(index, track.gain, track.pan);
                                        }
                                    }
                                    ui.collapsing(
                                        RichText::new(format!("FX · {}", track.effects.len()))
                                            .small(),
                                        |ui| {
                                            for slot in &mut track.effects {
                                                ui.checkbox(
                                                    &mut slot.enabled,
                                                    short_name(&slot.label, 12),
                                                );
                                            }
                                            if ui.small_button("＋ Slot").clicked() {
                                                track.add_slot("Empty slot");
                                            }
                                        },
                                    );
                                });
                        },
                    );
                }
                let master = &mut self.mixer.master;
                ui.allocate_ui_with_layout(
                    Vec2::new(102.0, 320.0),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        egui::Frame::group(ui.style())
                            .fill(Color32::from_rgb(31, 42, 39))
                            .stroke(Stroke::new(1.0_f32, ACCENT))
                            .inner_margin(egui::Margin::symmetric(5.0, 7.0))
                            .show(ui, |ui| {
                                ui.set_min_width(88.0);
                                ui.label(RichText::new("M").small().color(TEXT_DIM));
                                ui.label(RichText::new("MASTER").strong().color(ACCENT));
                                ui.label(
                                    RichText::new(format!(
                                        "{:+.1} dB",
                                        20.0 * master.gain.max(0.0001).log10()
                                    ))
                                    .small()
                                    .color(ACCENT),
                                );
                                let gain = ui.add_sized(
                                    Vec2::new(22.0, 152.0),
                                    egui::Slider::new(&mut master.gain, 0.0..=1.5)
                                        .vertical()
                                        .show_value(false),
                                );
                                ui.label(RichText::new("LEVEL").small().color(TEXT_DIM));
                                if gain.changed() {
                                    if let Some(engine) = &mut self.engine {
                                        engine.set_master_gain(master.gain);
                                    }
                                }
                            });
                    },
                );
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
        ui.add_space(5.0);
        browser_section(
            ui,
            "PROJECT",
            &["Patterns", "Playlist clips", "WAV exports"],
        );
        browser_section(
            ui,
            "SOUNDS · CC0",
            &[
                "Kick · Sub 01",
                "Closed Hat · Crisp 01",
                "Open Hat · Air 01",
                "Snare · Snap 01",
                "Clap · Classic 01",
                "Tom · Low 01",
                "Shaker · Air 01",
            ],
        );

        let mut recent_selection = None;
        egui::CollapsingHeader::new(
            RichText::new(format!(
                "RECENTLY SELECTED · {}",
                self.browser_history.recent_plugins.len()
            ))
            .small()
            .strong()
            .color(Color32::from_rgb(186, 194, 206)),
        )
        .default_open(true)
        .show(ui, |ui| {
            if self.browser_history.recent_plugins.is_empty() {
                ui.label(
                    RichText::new("No plugins selected yet")
                        .small()
                        .color(TEXT_DIM),
                );
            }
            for path in &self.browser_history.recent_plugins {
                let name = self
                    .plugins
                    .iter()
                    .find(|plugin| plugin.path.to_string_lossy() == path.as_str())
                    .map(|plugin| plugin.name.clone())
                    .unwrap_or_else(|| file_stem(path));
                if ui.small_button(format!("› {}", name)).clicked() {
                    recent_selection = Some(path.clone());
                }
            }
        });

        let mut selected_plugin = None;
        let mut favorite_toggle = None;
        egui::CollapsingHeader::new(
            RichText::new(format!(
                "FAVORITES · {}",
                self.browser_history.favorite_plugins.len()
            ))
            .small()
            .strong()
            .color(Color32::from_rgb(186, 194, 206)),
        )
        .default_open(true)
        .show(ui, |ui| {
            for plugin in &self.plugins {
                let path = plugin.path.to_string_lossy().into_owned();
                if !self.browser_history.favorite_plugins.contains(&path) {
                    continue;
                }
                if ui.small_button(format!("★ {}", plugin.name)).clicked() {
                    selected_plugin = Some(path);
                }
            }
            if self.browser_history.favorite_plugins.is_empty() {
                ui.label(
                    RichText::new("Star a scanned plugin below")
                        .small()
                        .color(TEXT_DIM),
                );
            }
        });

        egui::CollapsingHeader::new(
            RichText::new(format!("PLUGIN DATABASE · {}", self.plugins.len()))
                .small()
                .strong()
                .color(Color32::from_rgb(186, 194, 206)),
        )
        .default_open(false)
        .show(ui, |ui| {
            let filter = self.browser_filter.to_ascii_lowercase();
            for plugin in &self.plugins {
                let path = plugin.path.to_string_lossy().into_owned();
                if !filter.is_empty()
                    && !plugin.name.to_ascii_lowercase().contains(&filter)
                    && !path.to_ascii_lowercase().contains(&filter)
                {
                    continue;
                }
                ui.horizontal(|ui| {
                    let favorite = self.browser_history.favorite_plugins.contains(&path);
                    if ui.small_button(if favorite { "★" } else { "☆" }).clicked() {
                        favorite_toggle = Some(path.clone());
                    }
                    if ui.small_button(short_name(&plugin.name, 14)).clicked() {
                        selected_plugin = Some(path);
                    }
                });
                ui.label(
                    RichText::new(format!("{:?}", plugin.format))
                        .small()
                        .color(TEXT_DIM),
                );
            }
            if self.plugins.is_empty() {
                ui.label(
                    RichText::new("No CLAP / VST candidates found")
                        .small()
                        .color(TEXT_DIM),
                );
            }
        });

        if let Some(path) = favorite_toggle {
            if !self.browser_history.favorite_plugins.remove(&path) {
                self.browser_history.favorite_plugins.insert(path);
            }
        }
        if let Some(path) = selected_plugin.or(recent_selection) {
            self.browser_history
                .recent_plugins
                .retain(|recent| recent != &path);
            self.browser_history.recent_plugins.insert(0, path.clone());
            self.browser_history.recent_plugins.truncate(12);
            self.project_status = Some(format!(
                "Selected {} · plugin processing is the next host stage",
                file_stem(&path)
            ));
        }
    }
}

fn file_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .to_owned()
}

fn short_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        name.to_owned()
    } else {
        format!(
            "{}…",
            name.chars()
                .take(max_chars.saturating_sub(1))
                .collect::<String>()
        )
    }
}

fn rotary_control(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    label: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    drag_origin: &mut Option<(egui::Id, f32)>,
) -> (egui::Response, bool) {
    let id = ui.make_persistent_id(id_salt);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(40.0, 50.0), egui::Sense::drag());
    let before = *value;
    if response.drag_started() {
        *drag_origin = Some((id, *value));
    }
    if let Some((active_id, origin)) = *drag_origin {
        if active_id == id && response.dragged() {
            *value = (origin - response.drag_delta().y * (max - min) / 110.0).clamp(min, max);
        }
        if active_id == id && response.drag_stopped() {
            *drag_origin = None;
        }
    }
    if response.hovered() {
        let scroll = ui.input(|input| input.raw_scroll_delta.y);
        if scroll != 0.0 {
            *value = (*value + scroll * (max - min) / 500.0).clamp(min, max);
        }
    }

    let painter = ui.painter();
    let center = egui::pos2(rect.center().x, rect.top() + 15.0);
    painter.circle_filled(center, 11.0, Color32::from_rgb(39, 43, 52));
    painter.circle_stroke(
        center,
        11.0,
        Stroke::new(1.0_f32, Color32::from_rgb(103, 113, 128)),
    );
    let normalized = ((*value - min) / (max - min).max(f32::EPSILON)).clamp(0.0, 1.0);
    let angle = -std::f32::consts::FRAC_PI_2 * 1.5 + normalized * std::f32::consts::PI * 1.5;
    let pointer = center + Vec2::new(angle.cos(), angle.sin()) * 8.0;
    painter.line_segment([center, pointer], Stroke::new(2.0_f32, ACCENT));
    painter.text(
        egui::pos2(rect.center().x, rect.top() + 32.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(8.0),
        TEXT_DIM,
    );
    let value_text = if label == "PAN" {
        if value.abs() < 0.03 {
            "C".to_owned()
        } else {
            format!(
                "{}{}",
                if *value < 0.0 { "L" } else { "R" },
                (value.abs() * 100.0).round()
            )
        }
    } else {
        format!("{:.0}%", *value * 100.0)
    };
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 4.0),
        egui::Align2::CENTER_BOTTOM,
        value_text,
        egui::FontId::proportional(8.0),
        Color32::from_rgb(201, 208, 218),
    );
    response.clone().on_hover_text(format!(
        "{label}: {:.2} · drag or use the mouse wheel",
        *value
    ));
    (response, before != *value)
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
        self.remember_panel_geometries();
        self.process_keyboard(ctx);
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
                        (WorkspaceTab::Browser, "F8"),
                        (WorkspaceTab::Mixer, "F9"),
                    ] {
                        let is_open = self.dock_state.find_tab(&tab).is_some();
                        let text = format!("{}  {}", tab.title(), shortcut);
                        let fill = if is_open {
                            Color32::from_rgb(39, 56, 49)
                        } else {
                            PANEL
                        };
                        if ui.add(egui::Button::new(text).fill(fill)).clicked() {
                            self.toggle_tab(tab);
                        }
                    }
                    ui.separator();
                    if ui.button("⏮").on_hover_text("Stop and rewind").clicked() {
                        self.stop_and_rewind();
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
                        self.set_playing(!self.playing);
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
                            self.export_wav();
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
                        if ui.small_button("? Shortcuts").clicked() {
                            self.show_shortcuts = true;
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
                        RichText::new("Move and overlap floating panels · drag tabs to dock")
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

        if self.show_shortcuts {
            egui::Window::new("Keyboard shortcuts")
                .open(&mut self.show_shortcuts)
                .resizable(false)
                .show(ctx, |ui| {
                    for (shortcut, action) in [
                        ("Space", "Play / pause"),
                        ("Home", "Stop and rewind"),
                        ("Ctrl+S", "Save project"),
                        ("Ctrl+O", "Load project"),
                        ("Ctrl+E", "Export WAV"),
                        ("Ctrl+N", "Create pattern"),
                        ("Page Up / Page Down", "Select previous / next pattern"),
                        ("F5", "Show or close Playlist"),
                        ("F6", "Show or close Channel Rack"),
                        ("F7", "Show or close Piano Roll"),
                        ("F8", "Show or close Browser"),
                        ("F9", "Show or close Mixer"),
                        (
                            "Piano Roll",
                            "Drag note body to move; right edge changes duration",
                        ),
                        ("Right-click note", "Delete the note"),
                        ("Snap", "Align note starts and lengths to the selected grid"),
                        (
                            "Floating panels",
                            "Drag panels to move, overlap or dock them",
                        ),
                        (
                            "A W S E D F T G Y H U J K",
                            "Play notes when Piano Roll is focused",
                        ),
                        ("Z / X", "Lower / raise the piano keyboard octave"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(shortcut).strong().color(ACCENT));
                            ui.label(action);
                        });
                    }
                });
        }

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
                    .show_close_buttons(true)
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
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.browser_history) {
            let path = std::env::current_dir()
                .unwrap_or_default()
                .join("hju-beat-browser.json");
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
        let restored: SavedWorkspace = serde_json::from_slice(&serialized).unwrap();
        assert_eq!(restored.version, WORKSPACE_LAYOUT_VERSION);
        let restored = restored.dock_state;
        assert!(tabs.iter().all(|tab| restored.find_tab(tab).is_some()));
        assert_eq!(restored.main_surface().num_tabs(), 1);
        assert_eq!(restored.surfaces_count(), 5);
    }
}
