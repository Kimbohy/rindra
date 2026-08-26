//! Small sine instrument for testing routing without an external plugin.
use rindra_core::{Message, Output};

const VOICES: usize = 32;
const TABLE_BITS: u32 = 11;
const TABLE_SIZE: usize = 1 << TABLE_BITS;

struct Voice {
    channel: usize,
    key: u8,
    held: bool,
    releasing: bool,
    phase: u32,
    level: f32,
    velocity: f32,
}

pub(super) struct Synth {
    wave: Vec<f32>,
    steps: [u32; 128],
    attack: f32,
    release: f32,
    voices: Vec<Voice>,
    sustain: [bool; 16],
    stolen: [[u16; 128]; 16],
}

impl Synth {
    pub fn new(rate: u32) -> Self {
        let wave = (0..TABLE_SIZE)
            .map(|i| (std::f32::consts::TAU * i as f32 / TABLE_SIZE as f32).sin())
            .collect();
        let steps = std::array::from_fn(|key| {
            let hz = 440.0 * 2.0_f64.powf((key as f64 - 69.0) / 12.0);
            if hz >= f64::from(rate) / 2.0 {
                return 0;
            }
            (hz * 4294967296.0 / f64::from(rate)).round() as u32
        });
        Self {
            wave,
            steps,
            attack: 1.0 / (rate as f32 * 0.004),
            release: 1.0 / (rate as f32 * 0.035),
            voices: Vec::with_capacity(VOICES),
            sustain: [false; 16],
            stolen: [[0; 128]; 16],
        }
    }

    pub fn reset(&mut self) {
        self.voices.clear();
        self.sustain.fill(false);
        self.stolen.fill([0; 128]);
    }

    fn apply(&mut self, event: Output) {
        let channel = usize::from(event.channel - 1);
        match event.message {
            Message::NoteOn { key, velocity } => {
                if self.voices.len() == VOICES {
                    // Steal released notes first. If every key is held, keep
                    // the oldest attack's place in the release order.
                    let index = self.voices.iter().position(|v| !v.held).unwrap_or(0);
                    let old = self.voices.remove(index);
                    if old.held {
                        self.stolen[old.channel][old.key as usize] += 1;
                    }
                }
                self.voices.push(Voice {
                    channel,
                    key,
                    held: true,
                    releasing: false,
                    phase: 0,
                    level: 0.0,
                    velocity: f32::from(velocity) / 127.0,
                });
            }
            Message::NoteOff { key, .. } => {
                let skipped = &mut self.stolen[channel][key as usize];
                if *skipped > 0 {
                    *skipped -= 1;
                } else if let Some(voice) = self
                    .voices
                    .iter_mut()
                    .find(|v| v.channel == channel && v.key == key && v.held)
                {
                    voice.held = false;
                    voice.releasing = !self.sustain[channel];
                }
            }
            Message::Sustain(value) => {
                self.sustain[channel] = value >= 64;
                if value < 64 {
                    for voice in &mut self.voices {
                        if voice.channel == channel && !voice.held {
                            voice.releasing = true;
                        }
                    }
                }
            }
        }
    }

    fn segment(&mut self, frames: &mut [[f32; 2]]) {
        for voice in &mut self.voices {
            let step = self.steps[voice.key as usize];
            for frame in &mut *frames {
                if voice.releasing {
                    voice.level = (voice.level - self.release).max(0.0);
                    if voice.level == 0.0 {
                        break;
                    }
                } else {
                    voice.level = (voice.level + self.attack).min(1.0);
                }
                let phase = (voice.phase >> (32 - TABLE_BITS)) as usize;
                let sample = self.wave[phase] * voice.level * voice.velocity * 0.025;
                frame[0] += sample;
                frame[1] += sample;
                voice.phase = voice.phase.wrapping_add(step);
            }
        }
        self.voices.retain(|v| !v.releasing || v.level > 0.0);
    }

    pub fn render(&mut self, events: &[Output], frames: &mut [[f32; 2]]) {
        frames.fill([0.0; 2]);
        let mut start = 0;
        for &event in events {
            let offset = event.offset as usize;
            self.segment(&mut frames[start..offset]);
            self.apply(event);
            start = offset;
        }
        self.segment(&mut frames[start..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(message: Message) -> Output {
        Output {
            offset: 0,
            channel: 1,
            message,
        }
    }

    #[test]
    fn a4_has_correct_pitch_and_tracks_velocity() {
        let render = |velocity| {
            let mut synth = Synth::new(48000);
            let mut data = vec![[0.0; 2]; 4800];
            synth.render(&[event(Message::NoteOn { key: 69, velocity })], &mut data);
            data
        };
        let soft = render(50);
        let loud = render(100);
        let attacks = loud
            .windows(2)
            .filter(|w| w[0][0] <= 0.0 && w[1][0] > 0.0)
            .count();
        assert_eq!(attacks, 44);
        assert!(
            loud.iter()
                .zip(soft)
                .all(|(a, b)| a[0] == a[1] && a[0] == 2.0 * b[0])
        );
    }

    #[test]
    fn stealing_a_held_key_preserves_the_next_matching_attack() {
        let mut synth = Synth::new(48000);
        for key in 0..VOICES {
            synth.apply(event(Message::NoteOn {
                key: key as u8,
                velocity: 99,
            }));
        }
        synth.apply(event(Message::NoteOn {
            key: 0,
            velocity: 55,
        }));
        let off = event(Message::NoteOff {
            key: 0,
            velocity: 0,
        });
        synth.apply(off);
        assert!(synth.voices.last().unwrap().held);
        synth.apply(off);
        assert!(!synth.voices.last().unwrap().held);
    }
}
