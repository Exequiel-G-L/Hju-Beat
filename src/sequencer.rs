//! Musical data model: step patterns, piano-roll notes and the master clock.
pub const PPQ: u32 = 960;
pub const STEPS_PER_BAR: usize = 16;
pub const TICKS_PER_STEP: u64 = (PPQ / 4) as u64;
pub const TICKS_PER_BAR: u64 = PPQ as u64 * 4;
pub const MAX_PATTERN_COUNT: usize = 4096;
pub fn midi_frequency(pitch: u8) -> f32 {
    440.0 * 2.0_f32.powf((pitch as f32 - 69.0) / 12.0)
}
#[derive(Clone, Copy, Debug)]
pub struct Note {
    pub pitch: u8,
    pub velocity: u8,
    pub start_tick: u64,
    pub duration: u32,
}
#[derive(Clone, Debug)]
pub struct StepPattern {
    pub steps: Vec<bool>,
    pub steps_per_bar: usize,
}
impl Default for StepPattern {
    fn default() -> Self {
        Self {
            steps: vec![false; 16],
            steps_per_bar: 16,
        }
    }
}
impl StepPattern {
    pub fn is_on(&self, step: usize) -> bool {
        self.steps.get(step).copied().unwrap_or(false)
    }
    pub fn toggle(&mut self, step: usize) {
        if let Some(on) = self.steps.get_mut(step) {
            *on = !*on;
        }
    }
}
#[derive(Clone, Debug)]
pub struct Channel {
    pub name: String,
    pub sound_id: String,
    pub pattern: StepPattern,
    pub gain: f32,
    pub phase: f32,
    pub frequency: f32,
}
impl Channel {
    pub fn kick() -> Self {
        Self::new("Kick", "kick-sub-01", 0.65, 55.0)
    }
    pub fn hat() -> Self {
        Self::new("Closed Hat", "hat-closed-01", 0.38, 440.0)
    }
    pub fn snare() -> Self {
        Self::new("Snare", "snare-snap-01", 0.6, 180.0)
    }
    pub fn clap() -> Self {
        Self::new("Clap", "clap-classic-01", 0.55, 400.0)
    }
    pub fn open_hat() -> Self {
        Self::new("Open Hat", "hat-open-01", 0.3, 650.0)
    }
    pub fn tom() -> Self {
        Self::new("Tom", "tom-01", 0.55, 120.0)
    }
    pub fn shaker() -> Self {
        Self::new("Shaker", "shaker-01", 0.35, 1500.0)
    }
    pub fn new(
        name: impl Into<String>,
        sound_id: impl Into<String>,
        gain: f32,
        frequency: f32,
    ) -> Self {
        Self {
            name: name.into(),
            sound_id: sound_id.into(),
            pattern: StepPattern::default(),
            gain,
            phase: 0.0,
            frequency,
        }
    }
}
#[derive(Clone, Debug)]
pub struct MasterClock {
    pub bpm: f64,
    pub tick: u64,
    pub playing: bool,
    pub sample_rate: f64,
}
impl Default for MasterClock {
    fn default() -> Self {
        Self {
            bpm: 120.0,
            tick: 0,
            playing: false,
            sample_rate: 48_000.0,
        }
    }
}
impl MasterClock {
    pub fn ticks_per_sample(&self) -> f64 {
        self.bpm * PPQ as f64 / (60.0 * self.sample_rate.max(1.0))
    }
    pub fn samples_per_step(&self, steps_per_quarter: u32) -> f64 {
        self.sample_rate * 60.0 / self.bpm.max(1.0) / steps_per_quarter.max(1) as f64
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Clip {
    pub start_tick: u64,
    pub length_ticks: u64,
    pub pattern_index: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_toggle_changes_only_the_selected_cell() {
        let mut pattern = StepPattern::default();
        pattern.toggle(3);
        assert!(pattern.is_on(3));
        assert!(!pattern.is_on(2));
        pattern.toggle(3);
        assert!(!pattern.is_on(3));
    }

    #[test]
    fn clock_advances_fractional_ticks_at_120_bpm() {
        let clock = MasterClock::default();
        let advanced = clock.ticks_per_sample() * clock.sample_rate;
        assert!((advanced - 1920.0).abs() < 0.001);
        assert!((clock.samples_per_step(4) - 6000.0).abs() < 0.001);
    }

    #[test]
    fn midi_pitch_69_is_standard_a4() {
        assert!((midi_frequency(69) - 440.0).abs() < 0.001);
    }

    #[test]
    fn one_bar_has_sixteen_sixteenth_steps() {
        assert_eq!(TICKS_PER_STEP * STEPS_PER_BAR as u64, TICKS_PER_BAR);
    }
}
