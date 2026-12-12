//! CPAL output. The callback owns its render state and performs no locks or heap allocation.
use crate::sequencer::{Channel, MasterClock};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    SampleFormat, Stream,
};
use ringbuf::{traits::*, HeapProd, HeapRb};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
pub struct AudioEngine {
    stream: Option<Stream>,
    pub playing: Arc<AtomicBool>,
    pub commands: HeapProd<EngineCommand>,
}
#[derive(Clone, Copy, Debug)]
pub enum EngineCommand {
    Play(bool),
    SetBpm(f32),
    SetStep {
        channel: usize,
        step: usize,
        enabled: bool,
    },
}
impl AudioEngine {
    pub fn new(mut channels: Vec<Channel>, mut clock: MasterClock) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or("No default audio output device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        clock.sample_rate = config.sample_rate().0 as f64;
        let channel_count = config.channels() as usize;
        let playing = Arc::new(AtomicBool::new(false));
        let state_playing = Arc::clone(&playing);
        let (producer, mut consumer) = HeapRb::<EngineCommand>::new(64).split();
        let mut tick_fraction = 0.0_f64;
        let callback = move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| {
            while let Some(command) = consumer.try_pop() {
                match command {
                    EngineCommand::Play(v) => state_playing.store(v, Ordering::Relaxed),
                    EngineCommand::SetBpm(v) => clock.bpm = (v as f64).clamp(30.0, 300.0),
                    EngineCommand::SetStep {
                        channel,
                        step,
                        enabled,
                    } => {
                        if let Some(channel) = channels.get_mut(channel) {
                            if let Some(cell) = channel.pattern.steps.get_mut(step) {
                                *cell = enabled;
                            }
                        }
                    }
                }
            }
            for frame in data.chunks_mut(channel_count.max(1)) {
                let mut sample = 0.0_f32;
                if state_playing.load(Ordering::Relaxed) {
                    let step =
                        ((tick_fraction as u64 / (crate::sequencer::PPQ as u64 / 4)) % 16) as usize;
                    for ch in &mut channels {
                        if ch.pattern.is_on(step) {
                            ch.phase +=
                                std::f32::consts::TAU * ch.frequency / clock.sample_rate as f32;
                            sample += ch.phase.sin() * ch.gain;
                        }
                    }
                    tick_fraction += clock.ticks_per_sample();
                    clock.tick = tick_fraction as u64;
                }
                let out = sample.clamp(-1.0, 1.0);
                for dst in frame.iter_mut() {
                    *dst = out;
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
        Ok(Self {
            stream: Some(stream),
            playing,
            commands: producer,
        })
    }
    pub fn set_playing(&mut self, value: bool) {
        let _ = self.commands.try_push(EngineCommand::Play(value));
    }
    pub fn set_bpm(&mut self, bpm: f32) {
        let _ = self.commands.try_push(EngineCommand::SetBpm(bpm));
    }
    pub fn set_step(&mut self, channel: usize, step: usize, enabled: bool) {
        let _ = self.commands.try_push(EngineCommand::SetStep {
            channel,
            step,
            enabled,
        });
    }
}
impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stream.take();
    }
}
