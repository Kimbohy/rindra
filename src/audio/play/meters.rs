//! The renderer publishes one fixed-size reading per successful block.
//! Only the control thread holds recent history and converts peaks to dBFS.
use super::{Player, options::Options, stream};
use rindra_core::Bus;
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

    fn describe(self) -> String {
        let level = |v: f32| {
            if v == 0.0 {
                "silent".into()
            } else {
                format!("{:.1} dBFS", 20.0 * v.log10())
            }
        };
        let [left, right] = self.0;
        if left == 0.0 && right == 0.0 {
            return "silent".into();
        }
        format!("L {} · R {}", level(left), level(right))
    }

    fn output(self) -> String {
        // Applying the device ceiling to the absolute peak is equivalent
        // to measuring every clamped frame before device format conversion.
        if self.0.iter().any(|&v| v > super::OUTPUT_LIMIT) {
            let capped = Self(self.0.map(|v| v.min(super::OUTPUT_LIMIT)));
            format!("{} · limited", capped.describe())
        } else {
            self.describe()
        }
    }
}

struct Reading {
    at: Instant,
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

    pub fn report(&mut self, options: &Options<'_>, now: Instant) -> String {
        self.poll(now);
        let mut lines = vec![format!(
            "Meters · last MIDI message within {} s · stereo peaks over up to {} ms",
            MIDI_WINDOW.as_secs(),
            PEAK_WINDOW.as_millis()
        )];
        for (input, port) in options.midi_controls.inputs() {
            lines.push(format!(
                "MIDI {} · {}",
                input + 1,
                port.activity(now, MIDI_WINDOW)
            ));
        }
        let outputs = &options.routing.outputs;
        if !outputs.iter().any(|o| o.bus == Bus::MAIN) {
            lines.push("Output main · unassigned".into());
        }
        let Some(last) = self
            .history
            .back()
            .filter(|b| b.panic == options.midi_controls.panic().generation())
        else {
            lines.push("No recent audio block · try meters again.".into());
            return lines.join("\n");
        };
        for (i, input) in self.inputs.iter().enumerate() {
            let level = if last.online & (1 << i) == 0 {
                "offline".into()
            } else {
                let mut peak = Peak::default();
                for block in &self.history {
                    peak.include(block.instruments[i]);
                }
                peak.describe()
            };
            lines.push(format!(
                "Instrument {} · input {} · {level}",
                i + 1,
                input + 1
            ));
        }
        for (i, output) in outputs.iter().enumerate() {
            let mask = 1 << i;
            let mut peak = last.outputs[i];
            let state = if last.muted & mask != 0 {
                // A mute ramps for one block. Show only the latest block
                // while muted so earlier audio cannot suggest a live output.
                "muted · "
            } else {
                for block in self
                    .history
                    .iter()
                    .rev()
                    .skip(1)
                    .take_while(|b| b.muted & mask == 0)
                {
                    peak.include(block.outputs[i]);
                }
                ""
            };
            lines.push(format!(
                "Output {} · {} · {state}{}",
                output.name,
                output.pair,
                peak.output()
            ));
        }
        lines.join("\n")
    }
}
