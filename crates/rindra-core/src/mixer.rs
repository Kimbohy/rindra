//! Mix validated worker audio before any destination's fader is applied.
mod plan;

use crate::worker::consume_blocks;
use crate::{AudioBlock, Engine, MixReport};
pub use plan::{BusKind, MixPlan, MixSource};

/// Logical stereo bus. A bus has no hardware assignment in the core.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Bus {
    index: usize,
    // A stale audience binding must never select a private mix in a new plan.
    kind: BusKind,
}

impl Bus {
    pub const MAIN: Self = Self {
        index: 0,
        kind: BusKind::Output,
    };
    pub const MONITOR: Self = Self {
        index: 1,
        kind: BusKind::Monitor,
    };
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
            // Skip a corrupt stereo frame or a contribution that would
            // overflow a sum. Keep the other instruments' samples intact.
            let sum = [out[0] + left * gain, out[1] + right * gain];
            if sum[0].is_finite() && sum[1].is_finite() {
                *out = sum;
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

/// One caller-owned stereo pair. Unassigned pairs are always cleared.
pub struct BusOutput<'a> {
    pub bus: Option<Bus>,
    pub samples: &'a mut [[f32; 2]],
}

#[derive(Clone)]
struct SendLevel {
    to: Bus,
    fader: Fader,
}

struct Channel {
    kind: BusKind,
    master: Fader,
    sends: Vec<SendLevel>,
    // Only groups own scratch space. Terminal mixes write directly to the
    // caller's buffers, and can be left unassigned without affecting routing.
    samples: Vec<[f32; 2]>,
    slot: Option<usize>,
}

impl Channel {
    fn new(kind: BusKind) -> Self {
        Self {
            kind,
            master: Fader::UNITY,
            sends: Vec::new(),
            samples: Vec::new(),
            slot: None,
        }
    }

    fn buffer<'a>(
        &'a mut self,
        outputs: &'a mut [BusOutput<'_>],
        frames: usize,
    ) -> Option<&'a mut [[f32; 2]]> {
        if self.kind == BusKind::Group {
            Some(&mut self.samples[..frames])
        } else {
            Some(outputs[self.slot?].samples)
        }
    }
}

pub(crate) struct Mixer {
    inputs: Vec<Vec<SendLevel>>,
    console: Vec<SendLevel>,
    channels: Vec<Channel>,
    groups: Vec<Bus>,
    pub max_frames: usize,
    pub interval: Option<(u64, usize)>,
}

impl Mixer {
    pub fn new(instruments: usize) -> Self {
        let stereo = [Bus::MAIN, Bus::MONITOR].map(|to| SendLevel {
            to,
            fader: Fader::UNITY,
        });
        Self {
            inputs: vec![stereo.to_vec(); instruments],
            console: Vec::new(),
            channels: vec![
                Channel::new(BusKind::Output),
                Channel::new(BusKind::Monitor),
            ],
            groups: Vec::new(),
            max_frames: u32::MAX as usize,
            interval: None,
        }
    }

    fn channel_mut(&mut self, bus: Bus) -> Option<&mut Channel> {
        self.channels
            .get_mut(bus.index)
            .filter(|c| c.kind == bus.kind)
    }

    fn sends_mut(&mut self, source: MixSource) -> Option<&mut Vec<SendLevel>> {
        match source {
            MixSource::Instrument(i) => self.inputs.get_mut(i),
            MixSource::Bus(bus) => Some(&mut self.channel_mut(bus)?.sends),
            MixSource::ConsoleReturn => Some(&mut self.console),
        }
    }

    fn send_mut(&mut self, source: MixSource, to: Bus) -> Option<&mut Fader> {
        self.sends_mut(source)?
            .iter_mut()
            .find(|s| s.to == to)
            .map(|s| &mut s.fader)
    }

    fn finish(&mut self) {
        // Missing workers and unassigned sends follow the same audio clock.
        for send in self.inputs.iter_mut().flatten().chain(&mut self.console) {
            send.fader.finish();
        }
        for channel in &mut self.channels {
            channel.master.finish();
            for send in &mut channel.sends {
                send.fader.finish();
            }
        }
    }
}

fn route(
    sends: &[SendLevel],
    samples: &[[f32; 2]],
    channels: &mut [Channel],
    outputs: &mut [BusOutput<'_>],
) {
    for send in sends {
        if let Some(out) = channels[send.to.index].buffer(outputs, samples.len()) {
            send.fader.add(samples, out);
        }
    }
}

impl Engine {
    /// Set the Main send for an instrument, in linear amplitude from 0 to 1.
    pub fn set_gain(&mut self, instrument: usize, gain: f32) -> bool {
        self.set_send_gain(instrument, Bus::MAIN, gain)
    }

    /// Edit an existing send. Instrument sends precede the Main fader.
    /// Startup changes are immediate, later edits ramp for one block.
    pub fn set_send_gain(&mut self, source: impl Into<MixSource>, bus: Bus, gain: f32) -> bool {
        let startup = self.sample() == 0;
        self.mixer
            .send_mut(source.into(), bus)
            .is_some_and(|send| send.set_gain(gain, startup))
    }

    /// Mute leaves the send's level editable and the instrument running.
    pub fn set_send_mute(&mut self, source: impl Into<MixSource>, bus: Bus, muted: bool) -> bool {
        let startup = self.sample() == 0;
        let Some(send) = self.mixer.send_mut(source.into(), bus) else {
            return false;
        };
        send.set_mute(muted, startup);
        true
    }

    pub fn set_master_gain(&mut self, bus: Bus, gain: f32) -> bool {
        let startup = self.sample() == 0;
        self.mixer
            .channel_mut(bus)
            .is_some_and(|c| c.master.set_gain(gain, startup))
    }

    /// The current mute target, including during the one-block gain ramp.
    pub fn master_muted(&self, bus: Bus) -> Option<bool> {
        self.mixer
            .channels
            .get(bus.index)
            .filter(|channel| channel.kind == bus.kind)
            .map(|channel| channel.master.muted)
    }

    pub fn set_master_mute(&mut self, bus: Bus, muted: bool) -> bool {
        let startup = self.sample() == 0;
        let Some(channel) = self.mixer.channel_mut(bus) else {
            return false;
        };
        channel.master.set_mute(muted, startup);
        true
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
        let frames = main.len();
        let mut outputs = [BusOutput {
            bus: Some(Bus::MAIN),
            samples: main,
        }];
        let mut blocks = blocks.into_iter();
        self.mix_outputs(start, &mut blocks, frames, None, &mut outputs)
            .unwrap_or_else(|_| MixReport {
                rejected: blocks.count(),
                ..MixReport::default()
            })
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
        self.mix_outputs(
            start,
            blocks,
            main.len(),
            None,
            &mut [
                BusOutput {
                    bus: Some(Bus::MAIN),
                    samples: main,
                },
                BusOutput {
                    bus: Some(Bus::MONITOR),
                    samples: monitor,
                },
            ],
        )
    }

    /// Render a prepared graph. Supply the console separately, never as worker
    /// audio. Invalid bindings silence every pair without consuming any tickets.
    pub fn mix_outputs<'a>(
        &mut self,
        start: u64,
        blocks: impl IntoIterator<Item = AudioBlock<'a>>,
        frames: usize,
        console: Option<&[[f32; 2]]>,
        outputs: &mut [BusOutput<'_>],
    ) -> Result<MixReport, &'static str> {
        for out in &mut *outputs {
            out.samples.fill([0.0; 2]);
        }
        if frames == 0
            || frames > self.mixer.max_frames
            || console.is_some_and(|s| s.len() != frames)
            || outputs.iter().any(|out| out.samples.len() != frames)
        {
            return Err("invalid mixer buffer size");
        }
        for channel in &mut self.mixer.channels {
            channel.slot = None;
        }
        for (slot, output) in outputs.iter().enumerate() {
            let Some(bus) = output.bus else { continue };
            let channel = self.mixer.channel_mut(bus).ok_or("unknown output bus")?;
            if channel.kind == BusKind::Group || channel.slot.is_some() {
                return Err("expected distinct terminal mixes");
            }
            channel.slot = Some(slot);
        }
        // A retry of an already consumed interval must not replay the private
        // input or advance a fader on a different interval's clock.
        if self.mixer.interval != Some((start, frames)) {
            return Ok(MixReport {
                rejected: blocks.into_iter().count(),
                ..MixReport::default()
            });
        }
        self.mixer.interval = None;
        Ok(self.render_mix(start, blocks, frames, console, outputs))
    }

    fn render_mix<'a>(
        &mut self,
        start: u64,
        blocks: impl IntoIterator<Item = AudioBlock<'a>>,
        frames: usize,
        console: Option<&[[f32; 2]]>,
        outputs: &mut [BusOutput<'_>],
    ) -> MixReport {
        let mixer = &mut self.mixer;
        let channels = &mut mixer.channels;
        for bus in &mixer.groups {
            channels[bus.index].samples[..frames].fill([0.0; 2]);
        }
        let report = consume_blocks(
            &mut self.workers,
            start,
            frames,
            blocks,
            |instrument, samples| {
                route(&mixer.inputs[instrument], samples, channels, outputs);
            },
        );
        for bus in &mixer.groups {
            let i = bus.index;
            let group = &mut channels[i];
            group.master.apply(&mut group.samples[..frames]);
            for index in 0..group.sends.len() {
                let to = channels[i].sends[index].to.index;
                // The prepared order excludes self-edges and invalid indices.
                let [source, destination] = channels.get_disjoint_mut([i, to]).unwrap();
                if let Some(out) = destination.buffer(outputs, frames) {
                    source.sends[index]
                        .fader
                        .add(&source.samples[..frames], out);
                }
            }
        }
        if let Some(samples) = console {
            route(&mixer.console, samples, channels, outputs);
        }
        for output in outputs {
            if let Some(bus) = output.bus {
                channels[bus.index].master.apply(output.samples);
            }
        }
        mixer.finish();
        report
    }
}
