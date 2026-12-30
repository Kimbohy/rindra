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
}

impl Worker {
    pub fn new(capacity: usize) -> Self {
        Self {
            generation: 0,
            enabled: true,
            events: Vec::with_capacity(capacity),
            pedals: [None; 16],
            ticket: None,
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
    /// Scene readiness is independent of the last interval's ticket.
    pub fn is_enabled(&self, instrument: usize) -> bool {
        self.workers.get(instrument).is_some_and(|w| w.enabled)
    }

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
}

/// Accept at most one complete result per worker and retire missing tickets.
/// Count worker results once, regardless of the number of destinations.
pub(crate) fn consume_blocks<'a>(
    workers: &mut [Worker],
    start: u64,
    frames: usize,
    blocks: impl IntoIterator<Item = AudioBlock<'a>>,
    mut accept: impl FnMut(usize, &[[f32; 2]]),
) -> MixReport {
    let mut report = MixReport::default();
    for block in blocks {
        let ticket = block.ticket;
        let Some(w) = workers.get_mut(ticket.instrument) else {
            report.rejected += 1;
            continue;
        };
        if !w.enabled
            || w.ticket != Some(ticket)
            || ticket.start != start
            || ticket.frames as usize != frames
            || block.samples.len() != frames
        {
            report.rejected += 1;
            continue;
        }
        w.ticket = None;
        report.mixed += 1;
        accept(ticket.instrument, block.samples);
    }
    for w in workers {
        if w.ticket
            .is_some_and(|t| t.start == start && t.frames as usize == frames)
        {
            w.ticket = None;
            report.missing += 1;
        }
    }
    report
}
