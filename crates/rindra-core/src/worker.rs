use crate::{Engine, Message, Output, Source};

/// A request for exactly one interval of one instrument's audio. Workers must
/// echo the complete ticket. A generation change is an out-of-band reset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ticket {
    pub instrument: usize,
    pub generation: u64,
    pub start: u64,
    pub frames: u32,
}

#[derive(Clone, Copy)]
pub struct AudioBlock<'a> {
    pub ticket: Ticket,
    pub samples: &'a [[f32; 2]],
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct MixReport {
    pub mixed: usize,
    pub rejected: usize,
    pub missing: usize,
}

pub(crate) struct Worker {
    pub generation: u64,
    pub enabled: bool,
    pub events: Vec<Output>,
    pub pedals: [Option<Source>; 16],
    pub ticket: Option<Ticket>,
    gain: f32,
    target_gain: f32,
}

impl Worker {
    pub fn new(capacity: usize) -> Self {
        Self {
            generation: 0,
            enabled: true,
            events: Vec::with_capacity(capacity),
            pedals: [None; 16],
            ticket: None,
            gain: 1.0,
            target_gain: 1.0,
        }
    }

    pub fn invalidate(&mut self) {
        self.generation += 1;
        self.pedals.fill(None);
        self.events.clear();
        self.ticket = None;
    }

    /// A lost release could leave a note ringing forever. Invalidate the
    /// entire destination, even when there is no space left for a reset event.
    pub fn send(&mut self, offset: u32, channel: u8, message: Message, overflows: &mut u64) {
        if !self.enabled {
            return;
        }
        if self.events.len() == self.events.capacity() {
            *overflows += 1;
            self.invalidate();
            self.enabled = false;
            return;
        }
        self.events.push(Output {
            offset,
            channel,
            message,
        });
    }
}

impl Engine {
    /// This value remains observable even with a full queue and a muted worker.
    pub fn generation(&self, instrument: usize) -> Option<u64> {
        self.workers.get(instrument).map(|w| w.generation)
    }

    pub fn stop(&mut self, instrument: usize) {
        if let Some(worker) = self.workers.get_mut(instrument) {
            worker.invalidate();
            worker.enabled = false;
        }
    }

    /// Confirm a specific replacement. Prepared scene routes can rejoin on the
    /// next interval. Old presses still belong to their original generation.
    pub fn enable(&mut self, instrument: usize, generation: u64) -> bool {
        let Some(worker) = self.workers.get_mut(instrument) else {
            return false;
        };
        if worker.generation != generation || worker.enabled {
            return false;
        }
        worker.enabled = true;
        true
    }

    /// Outstanding render request, consumed by mix even if the worker is late.
    pub fn ticket(&self, instrument: usize) -> Option<Ticket> {
        self.workers.get(instrument)?.ticket
    }

    pub fn events(&self, instrument: usize) -> &[Output] {
        self.workers
            .get(instrument)
            .map_or(&[], |w| w.events.as_slice())
    }

    /// Set linear amplitude in 0..=1. A startup level applies immediately.
    /// Subsequent changes ramp over the next interval.
    pub fn set_gain(&mut self, instrument: usize, gain: f32) -> bool {
        let startup = self.sample() == 0;
        let Some(worker) = self.workers.get_mut(instrument) else {
            return false;
        };
        if !(0.0..=1.0).contains(&gain) {
            return false;
        }
        worker.target_gain = gain;
        if startup {
            worker.gain = gain;
        }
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

    /// Mix directly from prepared instrument buffers without allocating a
    /// temporary list of borrowed blocks in the audio callback.
    pub fn mix_iter<'a>(
        &mut self,
        start: u64,
        blocks: impl IntoIterator<Item = AudioBlock<'a>>,
        main: &mut [[f32; 2]],
    ) -> MixReport {
        main.fill([0.0; 2]);
        let mut report = MixReport::default();
        for block in blocks {
            let ticket = block.ticket;
            let Some(w) = self.workers.get_mut(ticket.instrument) else {
                report.rejected += 1;
                continue;
            };
            if !w.enabled
                || w.ticket != Some(ticket)
                || ticket.start != start
                || ticket.frames as usize != main.len()
                || block.samples.len() != main.len()
            {
                report.rejected += 1;
                continue;
            }
            w.ticket = None;
            report.mixed += 1;
            let delta = (w.target_gain - w.gain) / main.len() as f32;
            for (i, (out, sample)) in main.iter_mut().zip(block.samples).enumerate() {
                if !sample[0].is_finite() || !sample[1].is_finite() {
                    continue;
                }
                let gain = w.gain + delta * (i + 1) as f32;
                out[0] += sample[0] * gain;
                out[1] += sample[1] * gain;
            }
        }
        for w in &mut self.workers {
            if w.ticket
                .is_some_and(|t| t.start == start && t.frames as usize == main.len())
            {
                w.ticket = None;
                report.missing += 1;
            }
            w.gain = w.target_gain;
        }
        report
    }
}
