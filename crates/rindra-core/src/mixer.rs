//! Mix validated worker audio before any destination's fader is applied.
use crate::worker::consume_blocks;
use crate::{AudioBlock, Engine, MixReport};

/// Logical stereo bus. A bus has no hardware assignment in the core.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Bus(usize);

impl Bus {
    pub const MAIN: Self = Self(0);
    pub const MONITOR: Self = Self(1);
}

#[derive(Clone, Copy)]
struct Fader {
    gain: f32,
    muted: bool,
    previous: f32,
}

impl Fader {
    const UNITY: Self = Self {
        gain: 1.0,
        muted: false,
        previous: 1.0,
    };

    fn target(&self) -> f32 {
        if self.muted { 0.0 } else { self.gain }
    }

    fn set_gain(&mut self, gain: f32, startup: bool) -> bool {
        if !(0.0..=1.0).contains(&gain) {
            return false;
        }
        self.gain = gain;
        if startup {
            self.finish();
        }
        true
    }

    fn set_mute(&mut self, muted: bool, startup: bool) {
        self.muted = muted;
        if startup {
            self.finish();
        }
    }

    fn finish(&mut self) {
        self.previous = self.target();
    }

    fn ramp(&self, frames: usize) -> impl Iterator<Item = f32> {
        let target = self.target();
        let delta = (target - self.previous) / frames as f32;
        // Land exactly on the target, including silence after a mute.
        (1..frames)
            .map(move |i| self.previous + delta * i as f32)
            .chain(std::iter::once(target))
    }

    fn add(&self, samples: &[[f32; 2]], output: &mut [[f32; 2]]) {
        if self.previous == 0.0 && self.target() == 0.0 {
            return;
        }
        let gains = self.ramp(output.len());
        for ((out, &[left, right]), gain) in output.iter_mut().zip(samples).zip(gains) {
            if left.is_finite() && right.is_finite() {
                out[0] += left * gain;
                out[1] += right * gain;
            }
        }
    }

    fn apply(&self, output: &mut [[f32; 2]]) {
        if self.previous == 1.0 && self.target() == 1.0 {
            return;
        }
        let gains = self.ramp(output.len());
        for (sample, gain) in output.iter_mut().zip(gains) {
            sample[0] *= gain;
            sample[1] *= gain;
        }
    }
}

pub(crate) struct Mixer {
    sends: Vec<[Fader; 2]>,
    masters: [Fader; 2],
}

impl Mixer {
    pub fn new(instruments: usize) -> Self {
        Self {
            sends: vec![[Fader::UNITY; 2]; instruments],
            masters: [Fader::UNITY; 2],
        }
    }
}

impl Engine {
    /// Set the Main send for an instrument, in linear amplitude from 0 to 1.
    pub fn set_gain(&mut self, instrument: usize, gain: f32) -> bool {
        self.set_send_gain(instrument, Bus::MAIN, gain)
    }

    /// Set a pre-fader send independently of every other bus. All levels start
    /// at unity. Startup changes are immediate, later edits ramp for one block.
    pub fn set_send_gain(&mut self, instrument: usize, bus: Bus, gain: f32) -> bool {
        let startup = self.sample() == 0;
        self.mixer
            .sends
            .get_mut(instrument)
            .is_some_and(|sends| sends[bus.0].set_gain(gain, startup))
    }

    /// Mute leaves the send's level editable and the instrument running.
    pub fn set_send_mute(&mut self, instrument: usize, bus: Bus, muted: bool) -> bool {
        let startup = self.sample() == 0;
        let Some(sends) = self.mixer.sends.get_mut(instrument) else {
            return false;
        };
        sends[bus.0].set_mute(muted, startup);
        true
    }

    pub fn set_master_gain(&mut self, bus: Bus, gain: f32) -> bool {
        let startup = self.sample() == 0;
        self.mixer.masters[bus.0].set_gain(gain, startup)
    }

    pub fn set_master_mute(&mut self, bus: Bus, muted: bool) {
        let startup = self.sample() == 0;
        self.mixer.masters[bus.0].set_mute(muted, startup);
    }

    /// Mix the last requested interval before calling process again. Missing,
    /// stale and duplicate results contribute silence.
    pub fn mix(
        &mut self,
        start: u64,
        blocks: &[AudioBlock<'_>],
        main: &mut [[f32; 2]],
    ) -> MixReport {
        self.mix_iter(start, blocks.iter().copied(), main)
    }

    /// The stereo player needs only Main. No monitor audio is folded into it.
    pub fn mix_iter<'a>(
        &mut self,
        start: u64,
        blocks: impl IntoIterator<Item = AudioBlock<'a>>,
        main: &mut [[f32; 2]],
    ) -> MixReport {
        self.render_mix(start, blocks, &mut [main])
    }

    /// Consume each ticket once for both mixes. Supply blocks in stable rack
    /// order and separate, equally sized buffers. A bad output configuration
    /// clears the buffers and leaves the interval available for retry.
    pub fn mix_with_monitor<'a>(
        &mut self,
        start: u64,
        blocks: impl IntoIterator<Item = AudioBlock<'a>>,
        main: &mut [[f32; 2]],
        monitor: &mut [[f32; 2]],
    ) -> Result<MixReport, &'static str> {
        if main.len() != monitor.len() || main.is_empty() {
            main.fill([0.0; 2]);
            monitor.fill([0.0; 2]);
            return Err("expected equal nonempty Main and Monitor buffers");
        }
        Ok(self.render_mix(start, blocks, &mut [main, monitor]))
    }

    fn render_mix<'a>(
        &mut self,
        start: u64,
        blocks: impl IntoIterator<Item = AudioBlock<'a>>,
        outputs: &mut [&mut [[f32; 2]]],
    ) -> MixReport {
        let frames = outputs[0].len();
        for out in &mut *outputs {
            out.fill([0.0; 2]);
        }
        let report = consume_blocks(
            &mut self.workers,
            start,
            frames,
            blocks,
            |instrument, samples| {
                for (send, out) in self.mixer.sends[instrument].iter().zip(&mut *outputs) {
                    send.add(samples, out);
                }
            },
        );
        for (master, out) in self.mixer.masters.iter().zip(outputs) {
            master.apply(out);
        }
        // Missing workers and unassigned sends follow the same audio clock.
        for send in self.mixer.sends.iter_mut().flatten() {
            send.finish();
        }
        for master in &mut self.mixer.masters {
            master.finish();
        }
        report
    }
}
