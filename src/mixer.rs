//! Mixer routing and static gain/pan controls.
#[derive(Clone, Debug)]
pub struct EffectSlot {
    pub label: String,
    pub enabled: bool,
}
#[derive(Clone, Debug)]
pub struct MixerTrack {
    pub name: String,
    pub gain: f32,
    pub pan: f32,
    pub send: f32,
    pub effects: Vec<EffectSlot>,
}
impl MixerTrack {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            gain: 0.8,
            pan: 0.0,
            send: 0.0,
            effects: Vec::new(),
        }
    }
    pub fn add_slot(&mut self, label: impl Into<String>) {
        self.effects.push(EffectSlot {
            label: label.into(),
            enabled: true,
        });
    }
    pub fn gains(&self) -> (f32, f32) {
        let pan = self.pan.clamp(-1.0, 1.0);
        (
            self.gain.max(0.0) * (1.0 - pan).sqrt(),
            self.gain.max(0.0) * (1.0 + pan).sqrt(),
        )
    }
}
#[derive(Clone, Debug)]
pub struct Mixer {
    pub tracks: Vec<MixerTrack>,
    pub master: MixerTrack,
}
impl Default for Mixer {
    fn default() -> Self {
        Self {
            tracks: vec![MixerTrack::new("Drums"), MixerTrack::new("Synth")],
            master: MixerTrack::new("Master"),
        }
    }
}
