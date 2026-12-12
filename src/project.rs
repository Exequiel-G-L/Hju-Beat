//! Versioned, portable JSON project-file format.
use crate::{
    mixer::{EffectSlot, Mixer, MixerTrack},
    sequencer::{Channel, Clip, Note, StepPattern, MAX_PATTERN_COUNT, TICKS_PER_BAR},
};
use serde_json::{json, Value};
use std::{fs, path::Path};

pub const PROJECT_SCHEMA_VERSION: u32 = 1;
pub const STEPS_PER_PATTERN: usize = 16;

#[derive(Clone, Debug)]
pub struct ProjectDocument {
    pub schema_version: u32,
    pub bpm: f64,
    pub channels: Vec<Channel>,
    pub patterns: Vec<Vec<StepPattern>>,
    pub mixer: Mixer,
    pub notes: Vec<Note>,
    pub clips: Vec<Clip>,
    pub selected_pattern: usize,
}

impl ProjectDocument {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != PROJECT_SCHEMA_VERSION {
            return Err(format!(
                "Unsupported project version {}",
                self.schema_version
            ));
        }
        if !self.bpm.is_finite() || !(30.0..=300.0).contains(&self.bpm) {
            return Err("Project BPM must be between 30 and 300".into());
        }
        if self.channels.is_empty() {
            return Err("A project must contain at least one channel".into());
        }
        if self.patterns.is_empty()
            || self.patterns.len() > MAX_PATTERN_COUNT
            || self.selected_pattern >= self.patterns.len()
        {
            return Err(format!(
                "Project must contain 1 to {MAX_PATTERN_COUNT} patterns and a valid selection"
            ));
        }
        if self.mixer.tracks.len() != self.channels.len() {
            return Err("Mixer insert count must match the channel count".into());
        }
        for pattern in &self.patterns {
            if pattern.len() != self.channels.len() {
                return Err("Each pattern must contain one step lane per channel".into());
            }
            for lane in pattern {
                if lane.steps.len() != STEPS_PER_PATTERN || lane.steps_per_bar != STEPS_PER_PATTERN
                {
                    return Err(format!(
                        "Each step lane must contain {STEPS_PER_PATTERN} steps"
                    ));
                }
            }
        }
        for channel in &self.channels {
            if !channel.gain.is_finite()
                || !(0.0..=2.0).contains(&channel.gain)
                || !channel.frequency.is_finite()
                || channel.frequency <= 0.0
            {
                return Err("Channel gain or frequency is outside its valid range".into());
            }
        }
        for note in &self.notes {
            if note.pitch > 127 || note.velocity > 127 || note.duration == 0 {
                return Err("MIDI notes require pitch/velocity 0-127 and positive duration".into());
            }
        }
        if self.notes.len() > 128 {
            return Err("Projects may contain at most 128 piano-roll notes".into());
        }
        if self.clips.len() > 64 {
            return Err("Projects may contain at most 64 playlist bars".into());
        }
        let mut occupied_bars = [false; 64];
        for clip in &self.clips {
            if clip.pattern_index >= self.patterns.len()
                || clip.start_tick % TICKS_PER_BAR != 0
                || clip.length_ticks != TICKS_PER_BAR
            {
                return Err(
                    "Playlist clips must fill one bar and reference a valid pattern".into(),
                );
            }
            let bar = (clip.start_tick / TICKS_PER_BAR) as usize;
            if bar >= occupied_bars.len() || occupied_bars[bar] {
                return Err("Playlist bars must be unique and within the 64-bar range".into());
            }
            occupied_bars[bar] = true;
        }
        for track in self
            .mixer
            .tracks
            .iter()
            .chain(std::iter::once(&self.mixer.master))
        {
            if !track.gain.is_finite()
                || !(0.0..=2.0).contains(&track.gain)
                || !track.pan.is_finite()
                || !(-1.0..=1.0).contains(&track.pan)
                || !track.send.is_finite()
                || !(0.0..=1.0).contains(&track.send)
            {
                return Err("Mixer gain or pan is outside its valid range".into());
            }
        }
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let json = serde_json::to_vec_pretty(&self.to_json()).map_err(|e| e.to_string())?;
        fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let project = Self::from_json(&value)?;
        project.validate()?;
        Ok(project)
    }

    fn to_json(&self) -> Value {
        let channels: Vec<_> = self.channels.iter().map(channel_to_json).collect();
        let patterns: Vec<Vec<_>> = self
            .patterns
            .iter()
            .map(|bar| bar.iter().map(pattern_to_json).collect())
            .collect();
        let tracks: Vec<_> = self.mixer.tracks.iter().map(track_to_json).collect();
        let notes: Vec<_> = self.notes.iter().map(|n| json!({
            "pitch": n.pitch, "velocity": n.velocity, "start_tick": n.start_tick, "duration": n.duration
        })).collect();
        let clips: Vec<_> = self.clips.iter().map(|c| json!({
            "start_tick": c.start_tick, "length_ticks": c.length_ticks, "pattern_index": c.pattern_index
        })).collect();
        json!({
            "schema_version": self.schema_version,
            "bpm": self.bpm,
            "channels": channels,
            "patterns": patterns,
            "mixer": { "tracks": tracks, "master": track_to_json(&self.mixer.master) },
            "notes": notes,
            "clips": clips,
            "selected_pattern": self.selected_pattern
        })
    }

    fn from_json(value: &Value) -> Result<Self, String> {
        let channels = array(field(value, "channels")?, "channels")?
            .iter()
            .map(parse_channel)
            .collect::<Result<_, _>>()?;
        let patterns = array(field(value, "patterns")?, "patterns")?
            .iter()
            .map(|pattern| {
                array(pattern, "pattern")?
                    .iter()
                    .map(parse_pattern)
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mixer_value = field(value, "mixer")?;
        let tracks = array(field(mixer_value, "tracks")?, "mixer.tracks")?
            .iter()
            .map(parse_track)
            .collect::<Result<_, _>>()?;
        let master = parse_track(field(mixer_value, "master")?)?;
        let notes = array(field(value, "notes")?, "notes")?
            .iter()
            .map(|note| {
                Ok(Note {
                    pitch: u8_value(field(note, "pitch")?, "note.pitch")?,
                    velocity: u8_value(field(note, "velocity")?, "note.velocity")?,
                    start_tick: u64_value(field(note, "start_tick")?, "note.start_tick")?,
                    duration: u32_value(field(note, "duration")?, "note.duration")?,
                })
            })
            .collect::<Result<_, String>>()?;
        let clips = array(field(value, "clips")?, "clips")?
            .iter()
            .map(|clip| {
                Ok(Clip {
                    start_tick: u64_value(field(clip, "start_tick")?, "clip.start_tick")?,
                    length_ticks: u64_value(field(clip, "length_ticks")?, "clip.length_ticks")?,
                    pattern_index: usize_value(
                        field(clip, "pattern_index")?,
                        "clip.pattern_index",
                    )?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            schema_version: u32_value(field(value, "schema_version")?, "schema_version")?,
            bpm: number(field(value, "bpm")?, "bpm")?,
            channels,
            patterns,
            mixer: Mixer { tracks, master },
            notes,
            clips,
            selected_pattern: usize_value(field(value, "selected_pattern")?, "selected_pattern")?,
        })
    }
}

fn pattern_to_json(pattern: &StepPattern) -> Value {
    json!({ "steps": pattern.steps, "steps_per_bar": pattern.steps_per_bar })
}
fn channel_to_json(channel: &Channel) -> Value {
    json!({
        "name": channel.name, "pattern": pattern_to_json(&channel.pattern),
        "sound_id": channel.sound_id, "gain": channel.gain, "frequency": channel.frequency
    })
}
fn track_to_json(track: &MixerTrack) -> Value {
    let effects: Vec<_> = track
        .effects
        .iter()
        .map(|e| json!({ "label": e.label, "enabled": e.enabled }))
        .collect();
    json!({ "name": track.name, "gain": track.gain, "pan": track.pan, "send": track.send, "effects": effects })
}
fn parse_pattern(value: &Value) -> Result<StepPattern, String> {
    let steps = array(field(value, "steps")?, "steps")?
        .iter()
        .map(|v| {
            v.as_bool()
                .ok_or("steps entries must be booleans".to_owned())
        })
        .collect::<Result<_, _>>()?;
    Ok(StepPattern {
        steps,
        steps_per_bar: usize_value(field(value, "steps_per_bar")?, "steps_per_bar")?,
    })
}
fn parse_channel(value: &Value) -> Result<Channel, String> {
    let name = field(value, "name")?
        .as_str()
        .ok_or("channel name must be a string")?
        .to_owned();
    let default_sound = match name.to_ascii_lowercase().as_str() {
        "kick" => "kick-sub-01",
        "hat" | "closed hat" => "hat-closed-01",
        "snare" => "snare-snap-01",
        "clap" => "clap-classic-01",
        "open hat" => "hat-open-01",
        "tom" => "tom-01",
        "shaker" => "shaker-01",
        _ => "",
    };
    Ok(Channel {
        name,
        sound_id: value
            .get("sound_id")
            .and_then(Value::as_str)
            .unwrap_or(default_sound)
            .to_owned(),
        pattern: parse_pattern(field(value, "pattern")?)?,
        gain: f32_value(field(value, "gain")?, "channel.gain")?,
        phase: 0.0,
        frequency: f32_value(field(value, "frequency")?, "channel.frequency")?,
    })
}
fn parse_track(value: &Value) -> Result<MixerTrack, String> {
    let effects = array(field(value, "effects")?, "effects")?
        .iter()
        .map(|effect| {
            Ok(EffectSlot {
                label: field(effect, "label")?
                    .as_str()
                    .ok_or("effect label must be a string")?
                    .to_owned(),
                enabled: field(effect, "enabled")?
                    .as_bool()
                    .ok_or("effect enabled must be a boolean")?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(MixerTrack {
        name: field(value, "name")?
            .as_str()
            .ok_or("track name must be a string")?
            .to_owned(),
        gain: f32_value(field(value, "gain")?, "track.gain")?,
        pan: f32_value(field(value, "pan")?, "track.pan")?,
        send: f32_value(field(value, "send")?, "track.send")?,
        effects,
    })
}
fn field<'a>(value: &'a Value, key: &str) -> Result<&'a Value, String> {
    value
        .get(key)
        .ok_or_else(|| format!("Missing project field: {key}"))
}
fn array<'a>(value: &'a Value, label: &str) -> Result<&'a Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{label} must be an array"))
}
fn number(value: &Value, label: &str) -> Result<f64, String> {
    value
        .as_f64()
        .ok_or_else(|| format!("{label} must be a number"))
}
fn usize_value(value: &Value, label: &str) -> Result<usize, String> {
    usize::try_from(u64_value(value, label)?).map_err(|_| format!("{label} is too large"))
}
fn u8_value(value: &Value, label: &str) -> Result<u8, String> {
    u8::try_from(u64_value(value, label)?).map_err(|_| format!("{label} must be in 0-255"))
}
fn u32_value(value: &Value, label: &str) -> Result<u32, String> {
    u32::try_from(u64_value(value, label)?).map_err(|_| format!("{label} is too large"))
}
fn u64_value(value: &Value, label: &str) -> Result<u64, String> {
    value
        .as_u64()
        .ok_or_else(|| format!("{label} must be a nonnegative integer"))
}
fn f32_value(value: &Value, label: &str) -> Result<f32, String> {
    let value = number(value, label)?;
    if value.is_finite() && value.abs() <= f32::MAX as f64 {
        Ok(value as f32)
    } else {
        Err(format!("{label} is out of range"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequencer::MasterClock;

    fn sample_project() -> ProjectDocument {
        let channels = vec![Channel::kick(), Channel::hat()];
        let patterns = vec![vec![StepPattern::default(); channels.len()]; 4];
        ProjectDocument {
            schema_version: PROJECT_SCHEMA_VERSION,
            bpm: MasterClock::default().bpm,
            channels,
            patterns,
            mixer: Mixer::default(),
            notes: vec![Note {
                pitch: 60,
                velocity: 96,
                start_tick: 120,
                duration: 240,
            }],
            clips: vec![],
            selected_pattern: 2,
        }
    }

    #[test]
    fn project_file_round_trips_patterns_mixer_and_notes() {
        let path = std::env::temp_dir().join(format!("hju-project-{}.json", std::process::id()));
        let original = sample_project();
        original.save(&path).unwrap();
        let loaded = ProjectDocument::load(&path).unwrap();
        assert_eq!(loaded.schema_version, PROJECT_SCHEMA_VERSION);
        assert_eq!(loaded.bpm, original.bpm);
        assert_eq!(loaded.selected_pattern, 2);
        assert_eq!(loaded.notes[0].pitch, 60);
        assert_eq!(loaded.mixer.tracks[0].name, "Kick");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn validation_rejects_unsupported_versions_and_channel_mismatch() {
        let mut project = sample_project();
        project.schema_version += 1;
        assert!(project.validate().is_err());
        project.schema_version = PROJECT_SCHEMA_VERSION;
        project.mixer.tracks.pop();
        assert!(project.validate().is_err());
    }

    #[test]
    fn project_round_trips_more_than_four_patterns() {
        let path =
            std::env::temp_dir().join(format!("hju-project-many-{}.json", std::process::id()));
        let mut original = sample_project();
        let channel_count = original.channels.len();
        original
            .patterns
            .resize_with(12, || vec![StepPattern::default(); channel_count]);
        original.selected_pattern = 8;
        original.clips.push(Clip {
            start_tick: 0,
            length_ticks: TICKS_PER_BAR,
            pattern_index: 8,
        });
        original.save(&path).unwrap();
        let loaded = ProjectDocument::load(&path).unwrap();
        assert_eq!(loaded.patterns.len(), 12);
        assert_eq!(loaded.selected_pattern, 8);
        assert_eq!(loaded.clips[0].pattern_index, 8);
        std::fs::remove_file(path).unwrap();
    }
}
