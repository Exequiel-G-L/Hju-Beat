//! Small, embedded one-shots used by the default drum rack.
use std::io::Cursor;

pub struct SampleAsset {
    pub samples: Box<[f32]>,
    pub sample_rate: u32,
}

fn embedded_wav(sound_id: &str) -> Option<&'static [u8]> {
    Some(match sound_id {
        "kick-sub-01" => include_bytes!("../assets/samples/hju-house-core/kick-sub-01.wav"),
        "hat-closed-01" => include_bytes!("../assets/samples/hju-house-core/hat-closed-01.wav"),
        "hat-open-01" => include_bytes!("../assets/samples/hju-house-core/hat-open-01.wav"),
        "snare-snap-01" => include_bytes!("../assets/samples/hju-house-core/snare-snap-01.wav"),
        "clap-classic-01" => include_bytes!("../assets/samples/hju-house-core/clap-classic-01.wav"),
        "tom-01" => include_bytes!("../assets/samples/hju-house-core/tom-01.wav"),
        "shaker-01" => include_bytes!("../assets/samples/hju-house-core/shaker-01.wav"),
        _ => return None,
    })
}

pub fn load_builtin(sound_id: &str) -> Result<Option<SampleAsset>, String> {
    let Some(bytes) = embedded_wav(sound_id) else {
        return Ok(None);
    };
    decode_wav(bytes).map(Some)
}

fn decode_wav(bytes: &[u8]) -> Result<SampleAsset, String> {
    let reader = hound::WavReader::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels.max(1));
    let mut interleaved = Vec::with_capacity(reader.duration() as usize);
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for sample in reader.into_samples::<f32>() {
                interleaved.push(sample.map_err(|error| error.to_string())?);
            }
        }
        hound::SampleFormat::Int => {
            let scale = (1_i64 << (spec.bits_per_sample.saturating_sub(1).min(31))) as f32;
            for sample in reader.into_samples::<i32>() {
                interleaved.push(sample.map_err(|error| error.to_string())? as f32 / scale);
            }
        }
    }

    let mut mono = Vec::with_capacity(interleaved.len() / channels);
    for frame in interleaved.chunks(channels) {
        let mixed = frame.iter().copied().sum::<f32>() / frame.len().max(1) as f32;
        mono.push(mixed.clamp(-1.0, 1.0));
    }
    if mono.is_empty() {
        return Err("WAV sample contains no frames".into());
    }
    Ok(SampleAsset {
        samples: mono.into_boxed_slice(),
        sample_rate: spec.sample_rate.max(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_cc0_drum_samples_decode_to_normalized_audio() {
        for sound_id in [
            "kick-sub-01",
            "hat-closed-01",
            "hat-open-01",
            "snare-snap-01",
            "clap-classic-01",
            "tom-01",
            "shaker-01",
        ] {
            let sample = load_builtin(sound_id).unwrap().unwrap();
            assert!(sample.samples.len() > 100, "{sound_id}");
            assert!(sample.sample_rate >= 44_100, "{sound_id}");
            assert!(sample
                .samples
                .iter()
                .all(|frame| frame.is_finite() && (-1.0..=1.0).contains(frame)));
        }
    }
}
