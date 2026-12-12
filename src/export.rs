//! Offline stereo WAV rendering for the Hjú Engine asset pipeline.
use crate::{
    mixer::Mixer,
    sample_bank::{self, SampleAsset},
    sequencer::{midi_frequency, Channel, Clip, Note, StepPattern, PPQ, TICKS_PER_BAR},
};
use std::path::Path;

pub const EXPORT_SAMPLE_RATE: u32 = 48_000;
const SAMPLE_VOICE_COUNT: usize = 8;

#[derive(Clone, Copy)]
struct OfflineSampleVoice {
    active: bool,
    position: f64,
}
impl OfflineSampleVoice {
    const SILENT: Self = Self {
        active: false,
        position: 0.0,
    };
}

/// Render one 16-step pattern as interleaved stereo PCM16 WAV.
pub fn render_pattern_wav(
    path: &Path,
    channels: &[Channel],
    notes: &[Note],
    mixer: &Mixer,
    bpm: f64,
) -> Result<u64, String> {
    let patterns = vec![channels
        .iter()
        .map(|channel| channel.pattern.clone())
        .collect()];
    render_song_wav(path, channels, &patterns, &[], notes, mixer, bpm, 0)
}

/// Render the playlist as stereo PCM16, looping the piano-roll notes once per bar.
pub fn render_song_wav(
    path: &Path,
    channels: &[Channel],
    patterns: &[Vec<StepPattern>],
    clips: &[Clip],
    notes: &[Note],
    mixer: &Mixer,
    bpm: f64,
    fallback_pattern: usize,
) -> Result<u64, String> {
    let bpm = bpm.clamp(30.0, 300.0);
    let samples_per_step = (EXPORT_SAMPLE_RATE as f64 * 60.0 / bpm / 4.0)
        .round()
        .max(1.0) as usize;
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: EXPORT_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    let mut phases = vec![0.0_f32; notes.len()];
    let channel_samples = channels
        .iter()
        .map(|channel| sample_bank::load_builtin(&channel.sound_id))
        .collect::<Result<Vec<Option<SampleAsset>>, _>>()?;
    let mut sample_voices = vec![[OfflineSampleVoice::SILENT; SAMPLE_VOICE_COUNT]; channels.len()];
    let mut sample_voice_cursor = vec![0_usize; channels.len()];
    let mut last_absolute_step = u64::MAX;
    let master_gain = mixer.master.gain.clamp(0.0, 2.0);
    let samples_per_bar = samples_per_step * 16;
    let bars = clips
        .iter()
        .map(|clip| (clip.start_tick / TICKS_PER_BAR + clip.length_ticks / TICKS_PER_BAR) as usize)
        .max()
        .unwrap_or(1)
        .clamp(1, 64);
    let frame_count = samples_per_bar * bars;
    let ticks_per_sample = bpm * PPQ as f64 / (60.0 * EXPORT_SAMPLE_RATE as f64);
    let attack_ticks = (bpm * PPQ as f64 * 0.005 / 60.0).max(1.0);
    let release_ticks = (bpm * PPQ as f64 * 0.025 / 60.0).max(1.0);

    for frame in 0..frame_count {
        let bar = frame / samples_per_bar;
        let local_frame = frame % samples_per_bar;
        let step = local_frame / samples_per_step;
        let pattern_index = clips
            .iter()
            .find(|clip| {
                let start = (clip.start_tick / TICKS_PER_BAR) as usize;
                bar >= start && bar < start + (clip.length_ticks / TICKS_PER_BAR) as usize
            })
            .map(|clip| clip.pattern_index)
            .unwrap_or(fallback_pattern);
        let absolute_step = (bar * 16 + step) as u64;
        if absolute_step != last_absolute_step {
            for (index, voices) in sample_voices.iter_mut().enumerate() {
                let enabled = patterns
                    .get(pattern_index)
                    .and_then(|pattern| pattern.get(index))
                    .is_some_and(|lane| lane.is_on(step));
                if enabled {
                    let voice_index = sample_voice_cursor[index];
                    voices[voice_index] = OfflineSampleVoice {
                        active: true,
                        position: 0.0,
                    };
                    sample_voice_cursor[index] = (voice_index + 1) % SAMPLE_VOICE_COUNT;
                }
            }
            last_absolute_step = absolute_step;
        }
        let mut left = 0.0_f32;
        let mut right = 0.0_f32;
        for (index, channel) in channels.iter().enumerate() {
            let Some(Some(sample_asset)) = channel_samples.get(index) else {
                continue;
            };
            let track = mixer.tracks.get(index);
            let gain = channel.gain * track.map_or(1.0, |t| t.gain.clamp(0.0, 2.0));
            let pan = track.map_or(0.0, |t| t.pan.clamp(-1.0, 1.0));
            for voice in &mut sample_voices[index] {
                if !voice.active {
                    continue;
                }
                let sample_index = voice.position as usize;
                if sample_index >= sample_asset.samples.len() {
                    voice.active = false;
                    continue;
                }
                let fraction = (voice.position - sample_index as f64) as f32;
                let first = sample_asset.samples[sample_index];
                let second = sample_asset
                    .samples
                    .get(sample_index + 1)
                    .copied()
                    .unwrap_or(0.0);
                let sample = (first + (second - first) * fraction) * gain;
                left += sample * (1.0 - pan).sqrt();
                right += sample * (1.0 + pan).sqrt();
                voice.position += sample_asset.sample_rate as f64 / EXPORT_SAMPLE_RATE as f64;
            }
        }
        let tick = local_frame as f64 * ticks_per_sample;
        for (index, note) in notes.iter().enumerate() {
            let start = note.start_tick as f64;
            let end = start + note.duration as f64;
            if tick < start || tick >= end {
                continue;
            }
            let envelope =
                ((tick - start) / attack_ticks).min(1.0) * ((end - tick) / release_ticks).min(1.0);
            phases[index] +=
                std::f32::consts::TAU * midi_frequency(note.pitch) / EXPORT_SAMPLE_RATE as f32;
            let sample =
                phases[index].sin() * note.velocity as f32 / 127.0 * 0.25 * envelope as f32;
            left += sample * std::f32::consts::FRAC_1_SQRT_2;
            right += sample * std::f32::consts::FRAC_1_SQRT_2;
        }
        let left = (left * master_gain).clamp(-1.0, 1.0);
        let right = (right * master_gain).clamp(-1.0, 1.0);
        writer
            .write_sample((left * i16::MAX as f32) as i16)
            .map_err(|e| e.to_string())?;
        writer
            .write_sample((right * i16::MAX as f32) as i16)
            .map_err(|e| e.to_string())?;
    }
    writer.finalize().map_err(|e| e.to_string())?;
    Ok(frame_count as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_stereo_48khz_pcm16_pattern() {
        let mut channel = Channel::kick();
        channel.pattern.steps[0] = true;
        let path = std::env::temp_dir().join(format!("hju-beat-{}.wav", std::process::id()));
        let frames = render_pattern_wav(&path, &[channel], &[], &Mixer::default(), 120.0).unwrap();
        let reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.spec().sample_rate, EXPORT_SAMPLE_RATE);
        assert_eq!(reader.spec().bits_per_sample, 16);
        assert_eq!(frames, 96_000);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn includes_scheduled_piano_notes_in_the_export() {
        let note = Note {
            pitch: 69,
            velocity: 127,
            start_tick: 0,
            duration: 120,
        };
        let path =
            std::env::temp_dir().join(format!("hju-piano-export-{}.wav", std::process::id()));
        render_pattern_wav(&path, &[], &[note], &Mixer::default(), 120.0).unwrap();
        let reader = hound::WavReader::open(&path).unwrap();
        assert!(reader
            .into_samples::<i16>()
            .any(|sample| sample.unwrap() != 0));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn renders_playlist_length_and_pattern_selection() {
        let mut first = vec![StepPattern::default()];
        let mut second = vec![StepPattern::default()];
        first[0].steps[0] = true;
        second[0].steps[8] = true;
        let clips = [
            Clip {
                start_tick: 0,
                length_ticks: TICKS_PER_BAR,
                pattern_index: 0,
            },
            Clip {
                start_tick: TICKS_PER_BAR,
                length_ticks: TICKS_PER_BAR,
                pattern_index: 1,
            },
        ];
        let path = std::env::temp_dir().join(format!("hju-song-export-{}.wav", std::process::id()));
        let frames = render_song_wav(
            &path,
            &[Channel::kick()],
            &[first, second],
            &clips,
            &[],
            &Mixer::default(),
            120.0,
            0,
        )
        .unwrap();
        assert_eq!(frames, 192_000);
        let reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.duration(), frames as u32);
        std::fs::remove_file(path).unwrap();
    }
}
