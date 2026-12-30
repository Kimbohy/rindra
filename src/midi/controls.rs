//! Bounded CC capture for absolute faders and momentary buttons. Only the control thread changes subscriptions.
use super::{CAPACITY, Writer, activity::Activity};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    pub input: usize,
    pub channel: u8,
    pub cc: u8,
}

impl Source {
    pub fn parse(input: usize, channel: &str, cc: &str) -> Result<Self, &'static str> {
        Ok(Self {
            input,
            channel: channel
                .parse()
                .map_err(|_| "Choose a MIDI channel from 1 to 16.")?,
            cc: cc
                .parse()
                .map_err(|_| "Choose a CC from 0 to 119, excluding sustain (64).")?,
        })
    }

    pub fn validate(self) -> Result<(), &'static str> {
        if self.input >= super::MAX_INPUTS
            || !(1..=16).contains(&self.channel)
            || self.cc >= 120
            || self.cc == 64
        {
            return Err(
                "Choose a listed input, channel 1–16 and CC 0–119, excluding sustain (64).",
            );
        }
        Ok(())
    }
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "input {} · Ch {} · CC {}",
            self.input + 1,
            self.channel,
            self.cc
        )
    }
}

// All input callbacks compete for the same first CC. The upper word is a
// generation (odd while learning). The lower word holds one-based input,
// channel, CC and latest position. Zero input means no candidate yet.
// The top bit of the input byte selects press-only capture in the same
// atomic operation that arms Learn (there are at most eight inputs).
const BUTTON: u64 = 1 << 31;
const CANDIDATE: u64 = BUTTON - 1;

#[derive(Clone, Default)]
pub(crate) struct Learn(Arc<AtomicU64>);

impl Learn {
    // Keep live mode (even generation) while retiring pre-switch sweeps.
    pub fn new_scene(&self) {
        self.0.fetch_add(2 << 32, Ordering::AcqRel);
    }

    pub fn arm(&self) {
        self.0.fetch_add(1 << 32, Ordering::AcqRel);
    }

    pub fn arm_button(&self) {
        self.0.fetch_add((1 << 32) | BUTTON, Ordering::AcqRel);
    }

    pub fn candidate(&self) -> Option<(Source, u8)> {
        Self::decode(self.0.load(Ordering::Acquire))
    }

    pub fn finish(&self) -> Option<(Source, u8)> {
        let next = u64::from(self.generation().wrapping_add(1));
        Self::decode(self.0.swap(next << 32, Ordering::AcqRel))
    }

    pub fn generation(&self) -> u32 {
        (self.0.load(Ordering::Acquire) >> 32) as u32
    }

    fn decode(word: u64) -> Option<(Source, u8)> {
        let [input, channel, cc, position] = ((word & CANDIDATE) as u32).to_be_bytes();
        let input = usize::from(input.checked_sub(1)?);
        Some((Source { input, channel, cc }, position))
    }

    fn observe(&self, word: u64, source: Source, position: u8, eligible: bool) -> bool {
        let selected = (word & CANDIDATE) as u32;
        let value =
            u32::from_be_bytes([source.input as u8 + 1, source.channel, source.cc, position]);
        if selected == 0 {
            if !eligible {
                return false;
            }
        } else if selected >> 8 != value >> 8 {
            return false;
        }
        // Only one callback writes a given source. If Learn ended during
        // this update, consume the candidate anyway so it cannot fire live.
        let next = (word & !CANDIDATE) | u64::from(value);
        self.0
            .compare_exchange(word, next, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            || selected != 0
    }
}

#[derive(Default)]
pub(super) struct Controls {
    pub(super) activity: Arc<Activity>,
    input: usize,
    learn: Learn,
    writers: Vec<ControlWriter>,
}

pub(crate) struct ControlPort {
    activity: Arc<Activity>,
    lost: Arc<AtomicBool>,
    spare: Vec<ControlReader>,
}

struct ControlWriter {
    key: Arc<AtomicU16>,
    queue: Producer<Motion>,
    overflow: Arc<AtomicBool>,
}

pub(crate) struct ControlReader {
    key: Arc<AtomicU16>,
    queue: Consumer<Motion>,
    overflow: Arc<AtomicBool>,
}

#[derive(Debug)]
pub(crate) struct Motion {
    key: u16,
    pub generation: u32,
    pub position: u8,
}

impl Writer {
    // At most one distinct assigned source per instrument, even if every
    // target moves to the same input. Recycle these queues on reassignment.
    pub fn control_port(&mut self, input: usize, learn: &Learn, count: usize) -> ControlPort {
        self.controls.input = input;
        self.controls.learn = learn.clone();
        let mut spare = Vec::with_capacity(count);
        for _ in 0..count {
            let (tx, rx) = RingBuffer::new(CAPACITY);
            let overflow = Arc::new(AtomicBool::new(false));
            let key = Arc::new(AtomicU16::new(0));
            self.controls.writers.push(ControlWriter {
                key: key.clone(),
                queue: tx,
                overflow: overflow.clone(),
            });
            spare.push(ControlReader {
                key,
                queue: rx,
                overflow,
            });
        }
        ControlPort {
            activity: self.controls.activity.clone(),
            lost: self.lost.clone(),
            spare,
        }
    }

    pub(super) fn capture_cc(&mut self, at: std::time::Instant, channel: u8, cc: u8, position: u8) {
        let source = Source {
            input: self.controls.input,
            channel,
            cc,
        };
        let learn = &self.controls.learn;
        let word = learn.0.load(Ordering::Acquire);
        let generation = (word >> 32) as u32;
        let button_learn = word & BUTTON != 0;
        if let Some(buttons) = &mut self.buttons {
            let (revision, pressed) = buttons.update(channel, cc, position);
            // Panic is never a candidate. Finish tracking a captured button
            // even while confirmation publishes its new assignment.
            let eligible = pressed && revision != super::buttons::PANIC;
            if button_learn && learn.observe(word, source, position, eligible) {
                return;
            }
            if revision != 0 {
                if pressed {
                    buttons.press(at, channel, cc, revision);
                }
                return;
            }
        }
        if !button_learn && generation % 2 == 1 && learn.observe(word, source, position, true) {
            return;
        }
        let key = u16::from_be_bytes([channel, cc]);
        for writer in &mut self.controls.writers {
            if writer.key.load(Ordering::Acquire) == key {
                let motion = Motion {
                    key,
                    generation,
                    position,
                };
                if !writer.overflow.load(Ordering::Acquire) && writer.queue.push(motion).is_err() {
                    writer.overflow.store(true, Ordering::Release);
                }
                break;
            }
        }
    }
}

impl ControlPort {
    pub fn activity(
        &self,
        now: std::time::Instant,
        window: std::time::Duration,
    ) -> rindra_control::Activity {
        if self.lost() {
            return rindra_control::Activity::Disconnected;
        }
        self.activity.recent(now, window)
    }

    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    pub fn watch(&mut self, channel: u8, cc: u8) -> ControlReader {
        let reader = self.spare.pop().expect("one queue per potential target");
        reader
            .key
            .store(u16::from_be_bytes([channel, cc]), Ordering::Release);
        reader
    }

    pub fn release(&mut self, mut reader: ControlReader) {
        reader.key.store(0, Ordering::Release);
        reader.discard();
        self.spare.push(reader);
    }
}

impl ControlReader {
    /// A captured value supersedes unread positions from before Learn. The
    /// same input produces both, so old positions form a prefix. Keep any
    /// live movement already queued since the control thread disarmed.
    pub fn discard_before(&mut self, generation: u32) {
        for _ in 0..self.queue.slots() {
            if self.queue.peek().is_ok_and(|m| m.generation == generation) {
                break;
            }
            let _ = self.queue.pop();
        }
    }

    fn discard(&mut self) {
        for _ in 0..self.queue.slots() {
            let _ = self.queue.pop();
        }
        self.overflow.store(false, Ordering::Release);
    }

    /// A gap could conceal a marker crossing. Discard the incomplete sweep
    /// before accepting new positions and tell the caller to rearm Pickup.
    pub fn positions(&mut self) -> Option<impl Iterator<Item = Motion> + '_> {
        if self.overflow.load(Ordering::Acquire) {
            self.discard();
            return None;
        }
        let key = self.key.load(Ordering::Acquire);
        // A callback can finish a write just after a slot is reassigned.
        Some(
            (0..self.queue.slots())
                .map(|_| self.queue.pop().unwrap())
                .filter(move |m| m.key == key),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi::pipe;
    use std::time::Instant;

    #[test]
    fn learn_latches_first_eligible_source_across_ports_and_only_its_latest_position() {
        let learn = Learn::default();
        let (mut a, _first) = pipe();
        let (mut b, _second) = pipe();
        let mut port = a.control_port(0, &learn, 1);
        b.control_port(1, &learn, 1);
        let mut assigned = port.watch(16, 119);
        let now = Instant::now();
        a.capture(now, &[0xbf, 119, 90]);
        learn.arm();
        for bytes in [
            &[0xb0, 21][..],
            &[0xb0, 21, 128],
            &[0xb0, 21, 7, 8],
            &[0x90, 21, 127],
            &[0xb0, 64, 0],
            &[0xbf, 120, 127],
            &[0xbf, 127, 0],
        ] {
            a.capture(now, bytes);
        }
        assert_eq!(learn.candidate(), None);
        b.capture(now, &[0xbf, 119, 0]);
        let source = Source {
            input: 1,
            channel: 16,
            cc: 119,
        };
        assert_eq!(learn.candidate(), Some((source, 0)));
        a.capture(now, &[0xbf, 119, 12]);
        b.capture(now, &[0xb0, 119, 13]);
        b.capture(now, &[0xbf, 118, 14]);
        assert_eq!(learn.candidate(), Some((source, 0)));
        for p in (0..=127).cycle().take(CAPACITY * 4) {
            b.capture(now, &[0xbf, 119, p]);
        }
        assert_eq!(learn.finish(), Some((source, 127)));
        a.capture(now, &[0xbf, 119, 1]);
        assert!(
            assigned
                .positions()
                .unwrap()
                .map(|m| (m.generation, m.position))
                .eq([(0, 90), (1, 12), (2, 1)])
        );
        learn.arm();
        assert_eq!(learn.candidate(), None);
        a.capture(now, &[0xb0, 0, 0]);
        assert_eq!(
            learn.finish(),
            Some((
                Source {
                    input: 0,
                    channel: 1,
                    cc: 0
                },
                0
            ))
        );
    }
}
