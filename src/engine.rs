//! CPAL output. The callback owns its render state and performs no locks or heap allocation.
use crate::sequencer::{midi_frequency, Channel, MasterClock};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    SampleFormat, Stream,
};
use ringbuf::{traits::*, HeapProd, HeapRb};
pub struct AudioEngine {
    stream: Option<Stream>,
    pub commands: HeapProd<EngineCommand>,
}
const PIANO_NOTE_CAPACITY: usize = 128;
pub const LIVE_MIDI_VOICE_COUNT: usize = 128;
#[derive(Clone, Copy, Debug)]
pub struct MidiInputEvent {
    pub status: u8,
    pub pitch: u8,
    pub velocity: u8,
}
pub type MidiEventProducer = HeapProd<MidiInputEvent>;

#[derive(Clone, Copy)]
struct LiveVoice {
    active: bool,
    frequency: f32,
    velocity: f32,
    phase: f32,
    released: bool,
    release_gain: f32,
}
impl LiveVoice {
    const SILENT: Self = Self {
        active: false,
        frequency: 440.0,
        velocity: 0.0,
        phase: 0.0,
        released: false,
        release_gain: 1.0,
    };
}
fn envelope_tick_lengths(bpm: f64) -> (f64, f64) {
    (
        (bpm * crate::sequencer::PPQ as f64 * 0.005 / 60.0).max(1.0),
        (bpm * crate::sequencer::PPQ as f64 * 0.025 / 60.0).max(1.0),
    )
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    frequency: f32,
    velocity: f32,
    phase: f32,
    start_tick: u64,
    duration: u32,
}
impl Voice {
    const SILENT: Self = Self {
        active: false,
        frequency: 440.0,
        velocity: 0.0,
        phase: 0.0,
        start_tick: 0,
        duration: 0,
    };
}
#[derive(Clone, Copy, Debug)]
pub enum EngineCommand {
    Play(bool),
    SetBpm(f32),
    SetChannelMix {
        channel: usize,
        gain: f32,
        pan: f32,
    },
    SetMasterGain(f32),
    SetPianoNote {
        index: usize,
        note: Option<crate::sequencer::Note>,
    },
    SetStep {
        pattern: usize,
        channel: usize,
        step: usize,
        enabled: bool,
    },
    SetArrangementBar {
        bar: usize,
        pattern: Option<usize>,
    },
    SetDefaultPattern(usize),
}
impl AudioEngine {
    pub fn new(
        mut channels: Vec<Channel>,
        mut patterns: Vec<Vec<crate::sequencer::StepPattern>>,
        mut clock: MasterClock,
    ) -> Result<(Self, MidiEventProducer), String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or("No default audio output device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        clock.sample_rate = config.sample_rate().0 as f64;
        let channel_count = config.channels() as usize;
        let (producer, mut consumer) = HeapRb::<EngineCommand>::new(512).split();
        let (midi_producer, mut midi_consumer) = HeapRb::<MidiInputEvent>::new(256).split();
        let mut track_gains = vec![0.8_f32; channels.len()];
        let mut track_pans = vec![0.0_f32; channels.len()];
        let mut master_gain = 1.0_f32;
        let mut playing = false;
        let mut tick_fraction = 0.0_f64;
        let (mut attack_ticks, mut release_ticks) = envelope_tick_lengths(clock.bpm);
        let mut piano_notes = [None; PIANO_NOTE_CAPACITY];
        let mut note_triggered = [false; PIANO_NOTE_CAPACITY];
        let mut voices = [Voice::SILENT; PIANO_NOTE_CAPACITY];
        let mut live_voices = [LiveVoice::SILENT; LIVE_MIDI_VOICE_COUNT];
        let mut arrangement = [None; 64];
        let mut default_pattern = 0_usize;
        let mut last_note_scan_tick = u64::MAX;
        let mut last_note_loop = u64::MAX;
        let callback = move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| {
            while let Some(command) = consumer.try_pop() {
                match command {
                    EngineCommand::Play(v) => {
                        playing = v;
                        if !v {
                            tick_fraction = 0.0;
                            clock.tick = 0;
                            note_triggered.fill(false);
                            voices.fill(Voice::SILENT);
                            live_voices.fill(LiveVoice::SILENT);
                            last_note_scan_tick = u64::MAX;
                            last_note_loop = u64::MAX;
                        }
                    }
                    EngineCommand::SetBpm(v) => {
                        clock.bpm = (v as f64).clamp(30.0, 300.0);
                        (attack_ticks, release_ticks) = envelope_tick_lengths(clock.bpm);
                    }
                    EngineCommand::SetChannelMix { channel, gain, pan } => {
                        if let (Some(track_gain), Some(track_pan)) =
                            (track_gains.get_mut(channel), track_pans.get_mut(channel))
                        {
                            *track_gain = gain.clamp(0.0, 2.0);
                            *track_pan = pan.clamp(-1.0, 1.0);
                        }
                    }
                    EngineCommand::SetMasterGain(gain) => master_gain = gain.clamp(0.0, 2.0),
                    EngineCommand::SetPianoNote { index, note } => {
                        if index < PIANO_NOTE_CAPACITY {
                            piano_notes[index] = note;
                            note_triggered[index] = false;
                            voices[index] = Voice::SILENT;
                        }
                    }
                    EngineCommand::SetDefaultPattern(pattern) => {
                        if pattern < patterns.len() {
                            default_pattern = pattern;
                        }
                    }
                    EngineCommand::SetArrangementBar { bar, pattern } => {
                        if bar < arrangement.len() {
                            arrangement[bar] = pattern.filter(|p| *p < patterns.len());
                        }
                    }
                    EngineCommand::SetStep {
                        pattern,
                        channel,
                        step,
                        enabled,
                    } => {
                        if let Some(lanes) = patterns.get_mut(pattern) {
                            if let Some(lane) = lanes.get_mut(channel) {
                                if let Some(cell) = lane.steps.get_mut(step) {
                                    *cell = enabled;
                                }
                            }
                        }
                    }
                }
            }
            for frame in data.chunks_mut(channel_count.max(1)) {
                let (mut left, mut right) = (0.0_f32, 0.0_f32);
                while let Some(event) = midi_consumer.try_pop() {
                    let kind = event.status & 0xf0;
                    let pitch = event.pitch as usize;
                    if pitch < LIVE_MIDI_VOICE_COUNT {
                        if kind == 0x90 && event.velocity > 0 {
                            live_voices[pitch] = LiveVoice {
                                active: true,
                                frequency: midi_frequency(event.pitch),
                                velocity: event.velocity as f32 / 127.0,
                                phase: 0.0,
                                released: false,
                                release_gain: 1.0,
                            };
                        } else if kind == 0x80 || (kind == 0x90 && event.velocity == 0) {
                            live_voices[pitch].released = true;
                        }
                    }
                }
                if playing {
                    let current_tick = tick_fraction as u64;
                    let loop_index = current_tick / crate::sequencer::TICKS_PER_BAR;
                    let bar_tick = current_tick % crate::sequencer::TICKS_PER_BAR;
                    if loop_index != last_note_loop {
                        note_triggered.fill(false);
                        last_note_loop = loop_index;
                        last_note_scan_tick = u64::MAX;
                    }
                    if current_tick != last_note_scan_tick {
                        for index in 0..PIANO_NOTE_CAPACITY {
                            if !note_triggered[index] {
                                if let Some(note) = piano_notes[index] {
                                    if note.start_tick < crate::sequencer::TICKS_PER_BAR
                                        && note.start_tick <= bar_tick
                                    {
                                        voices[index] = Voice {
                                            active: true,
                                            frequency: midi_frequency(note.pitch),
                                            velocity: note.velocity as f32 / 127.0,
                                            phase: 0.0,
                                            start_tick: loop_index
                                                * crate::sequencer::TICKS_PER_BAR
                                                + note.start_tick,
                                            duration: note.duration,
                                        };
                                        note_triggered[index] = true;
                                    }
                                }
                            }
                        }
                        last_note_scan_tick = current_tick;
                    }
                    let current_tick = tick_fraction as u64;
                    let step = (current_tick % crate::sequencer::TICKS_PER_BAR
                        / crate::sequencer::TICKS_PER_STEP) as usize;
                    let bar = ((current_tick / crate::sequencer::TICKS_PER_BAR) % 64) as usize;
                    let pattern_index = arrangement[bar].unwrap_or(default_pattern);
                    for (index, ch) in channels.iter_mut().enumerate() {
                        let step_on = patterns
                            .get(pattern_index)
                            .and_then(|lanes| lanes.get(index))
                            .is_some_and(|pattern| pattern.is_on(step));
                        if step_on {
                            ch.phase +=
                                std::f32::consts::TAU * ch.frequency / clock.sample_rate as f32;
                            let sample = ch.phase.sin() * ch.gain * track_gains[index];
                            let pan = track_pans[index];
                            left += sample * (1.0 - pan).sqrt();
                            right += sample * (1.0 + pan).sqrt();
                        }
                    }
                    let ticks_per_sample = clock.ticks_per_sample();
                    for voice in &mut voices {
                        if !voice.active {
                            continue;
                        }
                        let end_tick = voice.start_tick.saturating_add(voice.duration as u64);
                        if current_tick >= end_tick {
                            voice.active = false;
                            continue;
                        }
                        let elapsed = current_tick.saturating_sub(voice.start_tick) as f64;
                        let remaining = end_tick.saturating_sub(current_tick) as f64;
                        let envelope = (elapsed / attack_ticks).min(1.0)
                            * (remaining / release_ticks).min(1.0);
                        voice.phase +=
                            std::f32::consts::TAU * voice.frequency / clock.sample_rate as f32;
                        let sample = voice.phase.sin() * voice.velocity * 0.25 * envelope as f32;
                        left += sample * std::f32::consts::FRAC_1_SQRT_2;
                        right += sample * std::f32::consts::FRAC_1_SQRT_2;
                    }
                    tick_fraction += ticks_per_sample;
                    clock.tick = tick_fraction as u64;
                }
                for voice in &mut live_voices {
                    if !voice.active {
                        continue;
                    }
                    if voice.released {
                        voice.release_gain *= 0.9992;
                        if voice.release_gain < 0.001 {
                            voice.active = false;
                            continue;
                        }
                    }
                    voice.phase +=
                        std::f32::consts::TAU * voice.frequency / clock.sample_rate as f32;
                    let sample = voice.phase.sin() * voice.velocity * voice.release_gain * 0.25;
                    left += sample * std::f32::consts::FRAC_1_SQRT_2;
                    right += sample * std::f32::consts::FRAC_1_SQRT_2;
                }
                for (index, dst) in frame.iter_mut().enumerate() {
                    *dst = if index == 0 {
                        (left * master_gain).clamp(-1.0, 1.0)
                    } else if index == 1 {
                        (right * master_gain).clamp(-1.0, 1.0)
                    } else {
                        ((left + right) * 0.5 * master_gain).clamp(-1.0, 1.0)
                    };
                }
            }
        };
        let stream = match config.sample_format() {
            SampleFormat::F32 => device
                .build_output_stream(
                    &config.into(),
                    callback,
                    |e| eprintln!("audio stream: {e}"),
                    None,
                )
                .map_err(|e| e.to_string())?,
            _ => return Err("This initial backend requires an f32 output device".into()),
        };
        stream.play().map_err(|e| e.to_string())?;
        Ok((
            Self {
                stream: Some(stream),
                commands: producer,
            },
            midi_producer,
        ))
    }
    pub fn set_playing(&mut self, value: bool) {
        let _ = self.commands.try_push(EngineCommand::Play(value));
    }
    pub fn set_bpm(&mut self, bpm: f32) {
        let _ = self.commands.try_push(EngineCommand::SetBpm(bpm));
    }
    pub fn set_step(&mut self, pattern: usize, channel: usize, step: usize, enabled: bool) {
        let _ = self.commands.try_push(EngineCommand::SetStep {
            pattern,
            channel,
            step,
            enabled,
        });
    }
    pub fn set_arrangement_bar(&mut self, bar: usize, pattern: Option<usize>) {
        let _ = self
            .commands
            .try_push(EngineCommand::SetArrangementBar { bar, pattern });
    }
    pub fn set_default_pattern(&mut self, pattern: usize) {
        let _ = self
            .commands
            .try_push(EngineCommand::SetDefaultPattern(pattern));
    }
    pub fn set_channel_mix(&mut self, channel: usize, gain: f32, pan: f32) {
        let _ = self
            .commands
            .try_push(EngineCommand::SetChannelMix { channel, gain, pan });
    }
    pub fn set_master_gain(&mut self, gain: f32) {
        let _ = self.commands.try_push(EngineCommand::SetMasterGain(gain));
    }
    pub fn set_piano_note(&mut self, index: usize, note: Option<crate::sequencer::Note>) {
        let _ = self
            .commands
            .try_push(EngineCommand::SetPianoNote { index, note });
    }
}
impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stream.take();
    }
}
