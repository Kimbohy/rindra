//! Editable routing. Validate every edge and allocate group buffers at setup.
use super::{Bus, Channel, Fader, Mixer, SendLevel};
use crate::Engine;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum BusKind {
    /// Internal stereo sum. May feed groups and terminal mixes.
    Group,
    /// Audience mix, including Main.
    Output,
    /// Private terminal mix. Only these buses can receive the console.
    Monitor,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum MixSource {
    Instrument(usize),
    Bus(Bus),
    ConsoleReturn,
}

impl From<usize> for MixSource {
    fn from(index: usize) -> Self {
        Self::Instrument(index)
    }
}

impl From<Bus> for MixSource {
    fn from(bus: Bus) -> Self {
        Self::Bus(bus)
    }
}

/// A logical routing draft. Bus handles are local to this plan. Only explicit
/// sends are connected, so a group can replace a direct path without doubling it.
///
/// Send a piano through a group to Main. Give the player an independent
/// piano level and a private console return. Each source plays one frame.
///
/// ```
/// use rindra_core::{AudioBlock, Bus, BusKind, BusOutput, Engine, Limits, MixPlan, MixSource, Scene};
///
/// let mut engine = Engine::new(0, 1, vec![Scene { layers: vec![] }], Limits::default())?;
/// let mut plan = MixPlan::default();
/// let keys = plan.add_bus(BusKind::Group);
/// plan.send(0, keys, 1.0);
/// plan.send(keys, Bus::MAIN, 0.5);
/// plan.send(0, Bus::MONITOR, 0.25);
/// plan.send(MixSource::ConsoleReturn, Bus::MONITOR, 1.0);
/// engine.prepare_mixer(&plan, 128)?;
///
/// engine.process(2, &[])?;
/// let piano = AudioBlock {
///     ticket: engine.ticket(0).unwrap(),
///     samples: &[[0.5, -0.25], [0.0, 0.0]],
/// };
/// let console = [[0.0, 0.0], [0.25, 0.5]];
/// let mut main = [[0.0; 2]; 2];
/// let mut monitor = main;
/// engine.mix_outputs(0, [piano], 2, Some(&console), &mut [
///     BusOutput { bus: Some(Bus::MAIN), samples: &mut main },
///     BusOutput { bus: Some(Bus::MONITOR), samples: &mut monitor },
/// ])?;
/// assert_eq!(main, [[0.25, -0.125], [0.0, 0.0]]);
/// assert_eq!(monitor, [[0.125, -0.0625], console[1]]);
/// # Ok::<(), &'static str>(())
/// ```
#[derive(Clone)]
pub struct MixPlan {
    buses: Vec<BusKind>,
    sends: Vec<(MixSource, Bus, f32)>,
}

impl Default for MixPlan {
    fn default() -> Self {
        Self {
            buses: vec![BusKind::Output, BusKind::Monitor],
            sends: Vec::new(),
        }
    }
}

impl MixPlan {
    /// Create another group or terminal mix. Existing handles remain stable.
    pub fn add_bus(&mut self, kind: BusKind) -> Bus {
        let bus = Bus {
            index: self.buses.len(),
            kind,
        };
        self.buses.push(kind);
        bus
    }

    /// Add a send with linear amplitude in 0..=1. Even zero-level sends must
    /// form a safe graph since their gains can be edited during playback.
    pub fn send(&mut self, source: impl Into<MixSource>, to: Bus, gain: f32) {
        self.sends.push((source.into(), to, gain));
    }

    /// Check a portable routing draft before opening devices or loading plugins.
    /// This uses the same graph checks as preparation without reserving audio.
    pub fn validate(&self, instruments: usize) -> Result<(), &'static str> {
        self.compile(instruments).map(drop)
    }

    fn compile(&self, instruments: usize) -> Result<Mixer, &'static str> {
        let mut mixer = Mixer {
            inputs: vec![Vec::new(); instruments],
            console: Vec::new(),
            channels: self.buses.iter().copied().map(Channel::new).collect(),
            groups: Vec::new(),
            max_frames: 0,
            interval: None,
        };
        let mut pending = vec![0usize; self.buses.len()];
        for &(source, to, gain) in &self.sends {
            if self.buses.get(to.index) != Some(&to.kind) {
                return Err("unknown mixer destination");
            }
            if !(0.0..=1.0).contains(&gain) {
                return Err("invalid send gain");
            }
            // The return can enter only a terminal monitor. Neither monitors
            // nor other outputs may act as sources, even through a group.
            if source == MixSource::ConsoleReturn && to.kind != BusKind::Monitor {
                return Err("console return requires a monitor destination");
            }
            if let MixSource::Bus(from) = source {
                if from.kind != BusKind::Group {
                    return Err("only groups can send to other buses");
                }
                pending[to.index] += 1;
            }
            let sends = mixer.sends_mut(source).ok_or("unknown mixer source")?;
            if sends.iter().any(|send| send.to == to) {
                return Err("duplicate mixer send");
            }
            sends.push(SendLevel {
                to,
                fader: Fader {
                    gain,
                    previous: gain,
                    muted: false,
                },
            });
        }

        // Kahn's algorithm also checks disconnected groups, without recursing
        // on a potentially deep user graph. Visit ready groups in stable order.
        let mut count = 0;
        for (i, kind) in self.buses.iter().enumerate() {
            if *kind == BusKind::Group {
                count += 1;
                if pending[i] == 0 {
                    mixer.groups.push(Bus {
                        index: i,
                        kind: *kind,
                    });
                }
            }
        }
        let mut next = 0;
        while let Some(&bus) = mixer.groups.get(next) {
            for send in &mixer.channels[bus.index].sends {
                let i = send.to.index;
                pending[i] -= 1;
                if pending[i] == 0 && self.buses[i] == BusKind::Group {
                    mixer.groups.push(send.to);
                }
            }
            next += 1;
        }
        if mixer.groups.len() != count {
            return Err("mixer routing cycle");
        }
        Ok(mixer)
    }
}

impl Engine {
    /// Replace the default routing before playback. A failed draft leaves the
    /// previous routing and levels intact. Prepare again after topology edits.
    pub fn prepare_mixer(&mut self, plan: &MixPlan, max_frames: usize) -> Result<(), &'static str> {
        if self.sample() != 0 {
            return Err("prepare routing before playback");
        }
        if max_frames == 0 || max_frames > u32::MAX as usize {
            return Err("invalid mixer block size");
        }
        let mut mixer = plan.compile(self.workers.len())?;
        mixer.max_frames = max_frames;
        for bus in &mixer.groups {
            let samples = &mut mixer.channels[bus.index].samples;
            samples
                .try_reserve_exact(max_frames)
                .map_err(|_| "cannot reserve mixer buffers")?;
            samples.resize(max_frames, [0.0; 2]);
        }
        self.mixer = mixer;
        Ok(())
    }
}
