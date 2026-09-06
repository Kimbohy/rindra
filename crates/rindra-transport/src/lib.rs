//! One shared ring per instrument. Only the worker can sleep. Slots move
//! FREE -> REQUEST -> DONE -> FREE. Release/acquire publishes each transition.
#![deny(unsafe_code)]
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod linux;
#[cfg(target_os = "linux")]
use linux::Mapping;
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod windows;
#[cfg(target_os = "windows")]
use windows::Mapping;

use rindra_core::{Message, Output, Ticket};
use std::io;
use std::sync::atomic::{
    AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

pub const MAX_FRAMES: usize = 8192;
const EVENTS: usize = 1024;
const SLOTS: usize = 8;
const FREE: u32 = 0;
const REQUEST: u32 = 1;
const DONE: u32 = 2;
const SIZE: usize = size_of::<Region>();

#[repr(C, align(64))]
struct Slot {
    state: AtomicU32,
    instrument: AtomicU32,
    generation: AtomicU64,
    start: AtomicU64,
    frames: AtomicU32,
    count: AtomicU32,
    midi: [AtomicU64; EVENTS],
    stereo: [AtomicU64; MAX_FRAMES],
}
type Region = [Slot; SLOTS];

impl Slot {
    fn ticket(&self) -> Ticket {
        Ticket {
            instrument: self.instrument.load(Relaxed) as usize,
            generation: self.generation.load(Relaxed),
            start: self.start.load(Relaxed),
            frames: self.frames.load(Relaxed),
        }
    }
}

// Lower word: offset. Upper bytes: MIDI status, data 1, data 2, reserved.
fn encode(event: Output) -> u64 {
    let (kind, a, b) = match event.message {
        Message::NoteOn { key, velocity } => (0x90, key, velocity),
        Message::NoteOff { key, velocity } => (0x80, key, velocity),
        Message::Sustain(value) => (0xb0, 64, value),
    };
    let bytes = [kind | event.channel.wrapping_sub(1), a, b, 0];
    u64::from(event.offset) | (u64::from(u32::from_le_bytes(bytes)) << 32)
}

fn decode(word: u64, frames: u32) -> Option<Output> {
    let offset = word as u32;
    let [status, key, velocity, reserved] = ((word >> 32) as u32).to_le_bytes();
    if offset >= frames || key > 127 || velocity > 127 || reserved != 0 {
        return None;
    }
    let message = match status >> 4 {
        9 if velocity > 0 => Message::NoteOn { key, velocity },
        8 => Message::NoteOff { key, velocity },
        11 if key == 64 => Message::Sustain(velocity),
        _ => return None,
    };
    Some(Output {
        offset,
        channel: (status & 15) + 1,
        message,
    })
}

pub struct Host {
    map: Mapping,
    pending: [Option<Ticket>; SLOTS],
    head: usize,
    tail: usize,
    delay: u32,
}

#[derive(Debug, PartialEq)]
pub enum Fault {
    Full,
    Invalid,
    NonFinite,
}

impl Host {
    pub fn create(delay: u32) -> io::Result<(Self, String)> {
        if !(1..=MAX_FRAMES).contains(&(delay as usize)) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let (map, address) = Mapping::create()?;
        // Touch the host mapping before entering the device callback.
        for slot in map.region() {
            for word in slot.midi.iter().chain(&slot.stereo) {
                word.store(0, Relaxed);
            }
        }
        Ok((
            Self {
                map,
                pending: [None; SLOTS],
                head: 0,
                tail: 0,
                delay,
            },
            address,
        ))
    }

    /// Fetch just the samples due now, then dispatch the new request. A miss
    /// contributes zeros, never audio shifted forward from an earlier deadline.
    pub fn cycle(
        &mut self,
        ticket: Ticket,
        events: &[Output],
        out: &mut [[f32; 2]],
    ) -> Result<bool, Fault> {
        out.fill([0.0; 2]);
        if ticket.frames == 0
            || ticket.frames > self.delay
            || ticket.frames as usize != out.len()
            || events.len() > EVENTS
            || ticket.instrument > u32::MAX as usize
        {
            return Err(Fault::Invalid);
        }
        let end = ticket
            .start
            .checked_add(u64::from(ticket.frames))
            .ok_or(Fault::Invalid)?;
        let mut missed = false;
        for _ in 0..SLOTS {
            let Some(old) = self.pending[self.head] else {
                break;
            };
            let due = old
                .start
                .checked_add(u64::from(self.delay))
                .ok_or(Fault::Invalid)?;
            let until = due
                .checked_add(u64::from(old.frames))
                .ok_or(Fault::Invalid)?;
            let current =
                old.generation == ticket.generation && old.instrument == ticket.instrument;
            if current && due >= end {
                break;
            }
            let slot = &self.map.region()[self.head];
            if slot.state.load(Acquire) != DONE {
                missed = current && due < end;
                break;
            }
            if slot.ticket() != old {
                return Err(Fault::Invalid);
            }
            if current {
                for sample in due.max(ticket.start)..until.min(end) {
                    let pair = slot.stereo[(sample - due) as usize].load(Relaxed);
                    let frame = [
                        f32::from_bits(pair as u32),
                        f32::from_bits((pair >> 32) as u32),
                    ];
                    if !frame[0].is_finite() || !frame[1].is_finite() {
                        return Err(Fault::NonFinite);
                    }
                    out[(sample - ticket.start) as usize] = frame;
                }
                if until > end {
                    break;
                }
            }
            slot.state.store(FREE, Release);
            self.pending[self.head] = None;
            self.head = (self.head + 1) % SLOTS;
        }

        let slot = &self.map.region()[self.tail];
        if self.pending[self.tail].is_some() || slot.state.load(Acquire) != FREE {
            return Err(Fault::Full);
        }
        slot.instrument.store(ticket.instrument as u32, Relaxed);
        slot.generation.store(ticket.generation, Relaxed);
        slot.start.store(ticket.start, Relaxed);
        slot.frames.store(ticket.frames, Relaxed);
        slot.count.store(events.len() as u32, Relaxed);
        for (dest, &event) in slot.midi.iter().zip(events) {
            dest.store(encode(event), Relaxed);
        }
        self.pending[self.tail] = Some(ticket);
        self.tail = (self.tail + 1) % SLOTS;
        slot.state.store(REQUEST, Release);
        self.map.signal(&slot.state);
        Ok(missed)
    }
}

pub struct Worker {
    map: Mapping,
    index: usize,
    events: Vec<Output>,
    audio: Vec<[f32; 2]>,
}

impl Worker {
    pub fn open(address: &str) -> io::Result<Self> {
        Ok(Self {
            map: Mapping::open(address)?,
            index: 0,
            events: Vec::with_capacity(EVENTS),
            audio: vec![[0.0; 2]; MAX_FRAMES],
        })
    }

    /// Process one request. An idle wait periodically returns to the caller
    /// so it can notice when the host closes the control pipe.
    pub fn step(
        &mut self,
        mut render: impl FnMut(Ticket, &[Output], &mut [[f32; 2]]) -> io::Result<()>,
    ) -> io::Result<()> {
        let slot = &self.map.region()[self.index];
        let state = slot.state.load(Acquire);
        if state != REQUEST {
            self.map.wait(&slot.state, state);
            return Ok(());
        }
        let ticket = slot.ticket();
        let n = ticket.frames as usize;
        let count = slot.count.load(Relaxed) as usize;
        if !(1..=MAX_FRAMES).contains(&n) || count > EVENTS {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.events.clear();
        for word in &slot.midi[..count] {
            let event =
                decode(word.load(Relaxed), ticket.frames).ok_or(io::ErrorKind::InvalidData)?;
            if self
                .events
                .last()
                .is_some_and(|last| last.offset > event.offset)
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.events.push(event);
        }
        let audio = &mut self.audio[..n];
        audio.fill([0.0; 2]);
        render(ticket, &self.events, audio)?;
        for (word, [l, r]) in slot.stereo.iter().zip(audio) {
            word.store(
                u64::from(l.to_bits()) | (u64::from(r.to_bits()) << 32),
                Relaxed,
            );
        }
        slot.state.store(DONE, Release);
        self.index = (self.index + 1) % SLOTS;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket(start: u64, frames: u32) -> Ticket {
        Ticket {
            instrument: 2,
            generation: 0,
            start,
            frames,
        }
    }

    fn pair(delay: u32) -> (Host, Worker) {
        let (host, address) = Host::create(delay).unwrap();
        let worker = Worker::open(&address).unwrap();
        (host, worker)
    }

    fn render(worker: &mut Worker) {
        worker
            .step(|ticket, _, out| {
                for (i, pair) in out.iter_mut().enumerate() {
                    let sample = (ticket.start + i as u64 + 1) as f32;
                    *pair = [sample, -sample];
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn variable_callbacks_split_join_and_wrap_at_a_fixed_sample_delay() {
        let (mut host, mut worker) = pair(8);
        let mut now = 0;
        for n in [3, 5, 8, 2, 6].into_iter().cycle().take(200) {
            let mut audio = vec![[1.0; 2]; n];
            assert_eq!(
                host.cycle(ticket(now, n as u32), &[], &mut audio),
                Ok(false)
            );
            for (i, frame) in audio.iter().enumerate() {
                let sample = (now + i as u64 + 1).saturating_sub(8) as f32;
                assert_eq!(*frame, [sample, -sample]);
            }
            render(&mut worker);
            now += n as u64;
        }
    }

    #[test]
    fn missed_block_is_never_replayed_and_generation_change_discards_audio() {
        let (mut host, mut worker) = pair(2);
        let mut out = [[0.0; 2]; 2];
        host.cycle(ticket(0, 2), &[], &mut out).unwrap();
        assert_eq!(host.cycle(ticket(2, 2), &[], &mut out), Ok(true));
        assert_eq!(out, [[0.0; 2]; 2]);
        render(&mut worker);
        render(&mut worker);
        host.cycle(ticket(4, 2), &[], &mut out).unwrap();
        assert_eq!(out, [[3.0, -3.0], [4.0, -4.0]]);
        render(&mut worker);
        host.cycle(
            Ticket {
                generation: 1,
                ..ticket(6, 2)
            },
            &[],
            &mut out,
        )
        .unwrap();
        assert_eq!(out, [[0.0; 2]; 2]);
    }

    #[test]
    fn a_full_ring_never_waits_or_overwrites_a_release() {
        let (mut host, mut worker) = pair(1);
        let mut out = [[0.0; 2]];
        let events = [
            Message::NoteOn {
                key: 60,
                velocity: 77,
            },
            Message::Sustain(64),
            Message::NoteOff {
                key: 60,
                velocity: 15,
            },
        ]
        .map(|message| Output {
            offset: 0,
            channel: 16,
            message,
        });
        for i in 0..SLOTS {
            host.cycle(ticket(i as u64, 1), &events, &mut out).unwrap();
        }
        assert_eq!(
            host.cycle(ticket(SLOTS as u64, 1), &[], &mut out),
            Err(Fault::Full)
        );
        worker
            .step(|t, e, _| {
                assert_eq!(t, ticket(0, 1));
                assert_eq!(e, events);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn refuses_corrupt_headers_events_and_nonfinite_audio() {
        for bad in [0, 1, 2] {
            let (mut host, mut worker) = pair(1);
            let mut out = [[0.0; 2]];
            host.cycle(ticket(0, 1), &[], &mut out).unwrap();
            if bad == 0 {
                host.map.region()[0].count.store(u32::MAX, Relaxed);
                assert!(worker.step(|_, _, _| panic!()).is_err());
            } else {
                worker
                    .step(|_, _, samples| {
                        samples[0][1] = f32::NAN;
                        Ok(())
                    })
                    .unwrap();
                if bad == 1 {
                    host.map.region()[0].frames.store(u32::MAX, Relaxed);
                }
                assert_eq!(
                    host.cycle(ticket(1, 1), &[], &mut out),
                    Err(if bad == 1 {
                        Fault::Invalid
                    } else {
                        Fault::NonFinite
                    })
                );
            }
        }
        assert!(decode(0, 1).is_none());
    }
}
