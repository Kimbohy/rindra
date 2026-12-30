//! The renderer publishes one fixed-size reading per successful block.
//! Only the control thread holds recent history and converts peaks to dBFS.
use super::{Player, options::Options, stream};
use rindra_control as api;
use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MIDI_WINDOW: Duration = Duration::from_secs(1);
const PEAK_WINDOW: Duration = Duration::from_millis(200);
const QUEUE: usize = 64;
const HISTORY: usize = 1024;
const LAYERS: usize = u16::BITS as usize;

#[derive(Clone, Copy, Default)]
struct Peak([f32; 2]);

impl Peak {
    fn include(&mut self, other: Self) {
        self.0[0] = self.0[0].max(other.0[0]);
        self.0[1] = self.0[1].max(other.0[1]);
    }

    fn measure(samples: &[[f32; 2]]) -> Self {
        let mut peak = Self::default();
        for &[left, right] in samples {
            peak.include(Self([left.abs(), right.abs()]));
        }
        peak
    }

    fn dbfs(self) -> api::Stereo {
        let [left_dbfs, right_dbfs] = self.0.map(|v| (v > 0.0).then(|| 20.0 * v.log10()));
        api::Stereo {
            left_dbfs,
            right_dbfs,
        }
    }

    fn output(self, muted: bool) -> api::Reading {
        let capped = Self(self.0.map(|v| v.min(super::OUTPUT_LIMIT)));
        api::Reading {
            muted,
            peak: capped.dbfs(),
            limited: self.0 != capped.0,
        }
    }
}

struct Reading {
    at: Instant,
    scene: Option<usize>,
    transpose: i8,
    panic: u64,
    online: u16,
    muted: u32,
    instruments: [Peak; LAYERS],
    outputs: [Peak; stream::MAX_PAIRS],
}

pub(super) struct Port {
    queue: Producer<Reading>,
    overflow: Arc<AtomicBool>,
}

impl Player {
    pub(super) fn publish_meters(&mut self, at: Instant, frames: usize) {
        let Some(port) = &mut self.meters else { return };
        if port.overflow.load(Ordering::Acquire) {
            return;
        }
        let mut block = Reading {
            at,
            scene: self.engine.scene(),
            transpose: self.engine.transpose(),
            panic: self.last_panic,
            online: 0,
            muted: 0,
            instruments: [Peak::default(); LAYERS],
            outputs: [Peak::default(); stream::MAX_PAIRS],
        };
        // The mix reads the original instrument samples without modifying
        // them. A retired worker may still have old data in that buffer.
        for (i, (peak, layer)) in block
            .instruments
            .iter_mut()
            .zip(&self.instruments)
            .enumerate()
        {
            if layer.ticket.is_some() {
                block.online |= 1 << i;
                *peak = Peak::measure(&layer.samples[..frames]);
            }
        }
        for (i, (peak, feed)) in block.outputs.iter_mut().zip(&self.feeds).enumerate() {
            *peak = Peak::measure(&feed.samples[..frames]);
            if self.engine.master_muted(feed.bus) == Some(true) {
                block.muted |= 1 << i;
            }
        }
        if port.queue.push(block).is_err() {
            port.overflow.store(true, Ordering::Release);
        }
    }
}

pub(super) struct Meters {
    queue: Consumer<Reading>,
    overflow: Arc<AtomicBool>,
    history: VecDeque<Reading>,
    rate: u32,
    inputs: Vec<usize>,
}

impl Meters {
    pub fn attach(player: &mut Player) -> Self {
        let (tx, queue) = RingBuffer::new(QUEUE);
        let overflow = Arc::new(AtomicBool::new(false));
        player.meters = Some(Port {
            queue: tx,
            overflow: overflow.clone(),
        });
        Self {
            queue,
            overflow,
            history: VecDeque::with_capacity(HISTORY),
            rate: player.rate,
            inputs: player.instruments.iter().map(|i| i.input).collect(),
        }
    }

    pub fn poll(&mut self, now: Instant) {
        for _ in 0..self.queue.slots() {
            let Ok(block) = self.queue.pop() else { break };
            if self
                .history
                .back()
                .is_some_and(|old| old.panic != block.panic || old.online != block.online)
            {
                self.history.clear();
            }
            if self.history.len() == HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(block);
        }
        // Never present an incomplete backlog as a current reading.
        if self.overflow.load(Ordering::Acquire) {
            self.history.clear();
            for _ in 0..self.queue.slots() {
                let _ = self.queue.pop();
            }
            self.overflow.store(false, Ordering::Release);
        }
        while self
            .history
            .front()
            .is_some_and(|b| now.saturating_duration_since(b.at) >= PEAK_WINDOW)
        {
            self.history.pop_front();
        }
    }

    fn instrument(&self, last: &Reading, i: usize) -> api::Signal {
        if last.online & (1 << i) == 0 {
            return api::Signal::Offline;
        }
        let mut peak = Peak::default();
        for block in &self.history {
            peak.include(block.instruments[i]);
        }
        api::Signal::Online { peak: peak.dbfs() }
    }

    fn output(&self, last: &Reading, i: usize) -> api::Reading {
        let mask = 1 << i;
        let mut peak = last.outputs[i];
        let muted = last.muted & mask != 0;
        // A mute ramps for one block. Earlier audio must not suggest a
        // live output while muted or revive old peaks after an unmute.
        if !muted {
            for block in self
                .history
                .iter()
                .rev()
                .skip(1)
                .take_while(|b| b.muted & mask == 0)
            {
                peak.include(block.outputs[i]);
            }
        }
        peak.output(muted)
    }

    pub fn status(&mut self, options: &Options<'_>, now: Instant) -> api::Status {
        self.poll(now);
        let last = self
            .history
            .back()
            .filter(|b| b.panic == options.midi_controls.panic().generation());
        let instruments = self
            .inputs
            .iter()
            .enumerate()
            .map(|(i, &input)| {
                let spec = options.layers.get(i);
                let pedal = spec.map_or(Some(input), |s| s.sustain.input(input));
                api::Instrument {
                    instrument: i + 1,
                    input: input + 1,
                    kind: if spec.is_some() {
                        api::Kind::Vst3
                    } else {
                        api::Kind::Sine
                    },
                    keys: spec.map_or([0, 127], |s| s.keys),
                    velocity: spec.map_or([1, 127], |s| s.velocity),
                    transpose: match spec.map(|s| s.transpose) {
                        Some(rindra_core::Transpose::Custom(n)) => api::Transpose::Fixed(n),
                        Some(rindra_core::Transpose::Off) => api::Transpose::Off,
                        Some(rindra_core::Transpose::Global) | None => api::Transpose::Global,
                    },
                    pedal_input: pedal.map(|n| n + 1),
                    signal: last.map_or(api::Signal::Unavailable, |b| self.instrument(b, i)),
                }
            })
            .collect();
        api::Status {
            version: api::VERSION,
            sample_rate_hz: self.rate,
            scenes: options
                .routing
                .scene_masks
                .iter()
                .map(|mask| {
                    (0..self.inputs.len())
                        .filter(|i| mask & (1 << i) != 0)
                        .map(|i| i + 1)
                        .collect()
                })
                .collect(),
            mix: options.mix.status(),
            midi: options
                .midi_controls
                .inputs()
                .map(|(i, port)| api::Input {
                    input: i + 1,
                    activity: port.activity(now, MIDI_WINDOW),
                })
                .collect(),
            instruments,
            outputs: options
                .routing
                .outputs
                .iter()
                .enumerate()
                .map(|(i, o)| api::Output {
                    bus: o.name.clone(),
                    pair: o.pair.first() / 2 + 1,
                    reading: last.map(|b| self.output(b, i)),
                })
                .collect(),
            audio: last.map(|b| api::Audio {
                age_ms: now.saturating_duration_since(b.at).as_millis() as u64,
                active_scene: b.scene.map(|i| i + 1),
                transpose_semitones: b.transpose,
            }),
        }
    }

    pub fn report(&mut self, options: &Options<'_>, now: Instant) -> String {
        let status = self.status(options, now);
        let mut lines = vec![format!(
            "Meters · last MIDI message within {} s · stereo peaks over up to {} ms",
            MIDI_WINDOW.as_secs(),
            PEAK_WINDOW.as_millis()
        )];
        for input in status.midi {
            lines.push(format!(
                "MIDI {} · {}",
                input.input,
                describe_midi(input.activity)
            ));
        }
        if !status.outputs.iter().any(|o| o.bus == "main") {
            lines.push("Output main · unassigned".into());
        }
        if status.audio.is_none() {
            lines.push("No recent audio block · try meters again.".into());
            return lines.join("\n");
        }
        for layer in status.instruments {
            let level = match layer.signal {
                api::Signal::Online { peak } => describe_peak(peak),
                api::Signal::Offline => "offline".into(),
                api::Signal::Unavailable => "unavailable".into(),
            };
            lines.push(format!(
                "Instrument {} · input {} · {level}",
                layer.instrument, layer.input
            ));
        }
        for (output, route) in status.outputs.into_iter().zip(&options.routing.outputs) {
            if let Some(reading) = output.reading {
                let state = if reading.muted { "muted · " } else { "" };
                let limit = if reading.limited { " · limited" } else { "" };
                lines.push(format!(
                    "Output {} · {} · {state}{}{limit}",
                    output.bus,
                    route.pair,
                    describe_peak(reading.peak)
                ));
            }
        }
        lines.join("\n")
    }
}

fn describe_peak(peak: api::Stereo) -> String {
    if peak.left_dbfs.is_none() && peak.right_dbfs.is_none() {
        return "silent".into();
    }
    let level = |db: Option<f32>| db.map_or_else(|| "silent".into(), |db| format!("{db:.1} dBFS"));
    format!("L {} · R {}", level(peak.left_dbfs), level(peak.right_dbfs))
}

fn describe_midi(activity: api::Activity) -> String {
    use api::Activity::*;
    match activity {
        Idle => "idle".into(),
        Disconnected => "disconnected".into(),
        NoteOff { channel, key } => format!("Ch {channel} · note off {key}"),
        NoteOn {
            channel,
            key,
            velocity,
        } => format!("Ch {channel} · note on {key} · velocity {velocity}"),
        Sustain { channel, value } => {
            let state = if value >= 64 { "down" } else { "up" };
            format!("Ch {channel} · sustain {state} · value {value}")
        }
        ControlChange { channel, cc, value } => format!("Ch {channel} · CC {cc} · value {value}"),
    }
}
