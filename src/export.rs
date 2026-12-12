//! Offline stereo WAV rendering for the Hjú Engine asset pipeline.
use crate::{mixer::Mixer, sequencer::Channel};
use std::path::Path;

pub const EXPORT_SAMPLE_RATE: u32 = 48_000;

/// Render one 16-step pattern as interleaved stereo PCM16 WAV.
pub fn render_pattern_wav(
    path: &Path,
    channels: &[Channel],
    mixer: &Mixer,
    bpm: f64,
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
    let mut phases = vec![0.0_f32; channels.len()];
    let master_gain = mixer.master.gain.clamp(0.0, 2.0);
    let frame_count = samples_per_step * 16;

    for frame in 0..frame_count {
        let step = frame / samples_per_step;
        let mut left = 0.0_f32;
        let mut right = 0.0_f32;
        for (index, channel) in channels.iter().enumerate() {
            if !channel.pattern.is_on(step) {
                continue;
            }
            phases[index] += std::f32::consts::TAU * channel.frequency / EXPORT_SAMPLE_RATE as f32;
            let track = mixer.tracks.get(index);
            let gain = channel.gain * track.map_or(1.0, |t| t.gain.clamp(0.0, 2.0));
            let pan = track.map_or(0.0, |t| t.pan.clamp(-1.0, 1.0));
            let sample = phases[index].sin() * gain;
            left += sample * (1.0 - pan).sqrt();
            right += sample * (1.0 + pan).sqrt();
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
        let frames = render_pattern_wav(&path, &[channel], &Mixer::default(), 120.0).unwrap();
        let reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.spec().sample_rate, EXPORT_SAMPLE_RATE);
        assert_eq!(reader.spec().bits_per_sample, 16);
        assert_eq!(frames, 96_000);
        std::fs::remove_file(path).unwrap();
    }
}
