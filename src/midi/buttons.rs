//! Each MIDI producer owns the physical state of every possible button.
//! Only the control thread changes assignments, even while a key is down.
use super::{Source, Writer};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

const CAPACITY: usize = 8;
// Zero is unassigned. Ordinary revisions identify scene buttons.
pub(super) const PANIC: u32 = u32::MAX;

// Console and MIDI can both request silence. A counter lets the audio
// thread and scene switches observe the same reset without clearing a flag.
#[derive(Clone, Default)]
pub(crate) struct Panic(Arc<AtomicU64>);

impl Panic {
    pub fn trigger(&self) {
        self.0.fetch_add(1, Ordering::Release);
    }

    pub fn generation(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Button {
    Scene,
    Panic,
}

const CCS: usize = 120;
const KEYS: usize = 16 * CCS;

fn key(channel: u8, cc: u8) -> usize {
    usize::from(channel - 1) * CCS + usize::from(cc)
}

struct Press {
    at: Instant,
    channel: u8,
    cc: u8,
    revision: u32,
    generation: u64,
}

pub(super) struct ButtonWriter {
    down: [bool; KEYS],
    panic: Panic,
    revisions: Arc<[AtomicU32]>,
    queue: Producer<Press>,
    overflow: Arc<AtomicBool>,
}

impl ButtonWriter {
    // Track unassigned controls too. Confirming or cancelling Learn while
    // held must never turn a repeated down message into a fresh press.
    pub(super) fn update(&mut self, channel: u8, cc: u8, value: u8) -> (u32, bool) {
        let i = key(channel, cc);
        let down = value >= 64;
        let pressed = down && !self.down[i];
        self.down[i] = down;
        (self.revisions[i].load(Ordering::Acquire), pressed)
    }

    pub(super) fn press(&mut self, at: Instant, channel: u8, cc: u8, revision: u32) {
        if revision == PANIC {
            self.panic.trigger();
            return;
        }
        if !self.overflow.load(Ordering::Acquire)
            && self
                .queue
                .push(Press {
                    at,
                    channel,
                    cc,
                    revision,
                    generation: self.panic.generation(),
                })
                .is_err()
        {
            self.overflow.store(true, Ordering::Release);
        }
    }
}

struct Port {
    input: usize,
    revisions: Arc<[AtomicU32]>,
    queue: Consumer<Press>,
    overflow: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Buttons {
    ports: Vec<Port>,
    pub panic: Panic,
}

impl Buttons {
    pub fn connect(
        &mut self,
        input: usize,
        writer: &mut Writer,
        sources: impl Iterator<Item = (Source, Button)>,
    ) {
        // Allocate once, including on spare inputs opened for Learn. Zero
        // means unassigned. Replacing a mapping invalidates its old presses.
        let revisions: Arc<[AtomicU32]> = (0..KEYS).map(|_| AtomicU32::new(0)).collect();
        for (source, button) in sources.filter(|(s, _)| s.input == input) {
            let revision = match button {
                Button::Scene => 1,
                Button::Panic => PANIC,
            };
            revisions[key(source.channel, source.cc)].store(revision, Ordering::Relaxed);
        }
        let (tx, rx) = RingBuffer::new(CAPACITY);
        let overflow = Arc::new(AtomicBool::new(false));
        writer.buttons = Some(ButtonWriter {
            down: [false; KEYS],
            panic: self.panic.clone(),
            revisions: revisions.clone(),
            queue: tx,
            overflow: overflow.clone(),
        });
        self.ports.push(Port {
            input,
            revisions,
            queue: rx,
            overflow,
            lost: writer.lost.clone(),
        });
    }

    pub fn assign(&mut self, source: Source, button: Button) -> Result<(), &'static str> {
        let port = self
            .ports
            .iter()
            .find(|p| p.input == source.input)
            .ok_or("Missing button input.")?;
        let revision = &port.revisions[key(source.channel, source.cc)];
        let next = match button {
            Button::Panic => PANIC,
            Button::Scene => match revision.load(Ordering::Relaxed).wrapping_add(1) {
                0 | PANIC => 1,
                n => n,
            },
        };
        revision.store(next, Ordering::Release);
        Ok(())
    }

    // Take just one press. Resolve relative actions only after the previous
    // request has been acknowledged, including requests that were rejected.
    pub fn take(&mut self, now: Instant) -> Option<(Source, u64)> {
        self.ports
            .iter_mut()
            .filter_map(|port| {
                if port.lost.load(Ordering::Acquire) {
                    return None;
                }
                if port.overflow.load(Ordering::Acquire) {
                    // A missing relative step makes the rest ambiguous. Discard
                    // this input's backlog and wait for a fresh physical press.
                    for _ in 0..port.queue.slots() {
                        let _ = port.queue.pop();
                    }
                    port.overflow.store(false, Ordering::Release);
                    eprintln!(
                        "Input {} · scene button overflow · pending presses discarded.",
                        port.input + 1
                    );
                    return None;
                }
                // Drain only the old backlog, bounded by the queue snapshot.
                for _ in 0..port.queue.slots() {
                    if port.queue.peek().ok()?.generation == self.panic.generation() {
                        break;
                    }
                    let _ = port.queue.pop();
                }
                let at = port.queue.peek().ok()?.at;
                (at <= now).then_some(((at, port.input), port))
            })
            .min_by_key(|(key, _)| *key)
            .and_then(|(_, port)| {
                let press = port.queue.pop().ok()?;
                let revision = &port.revisions[key(press.channel, press.cc)];
                let source = Source {
                    input: port.input,
                    channel: press.channel,
                    cc: press.cc,
                };
                (press.revision == revision.load(Ordering::Acquire))
                    .then_some((source, press.generation))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi::{Learn, pipe};
    use rindra_core::Message;
    use std::time::Duration;

    #[test]
    fn only_a_fresh_press_after_confirmation_can_trigger_the_learned_button() {
        let source = Source {
            input: 0,
            channel: 16,
            cc: 119,
        };
        let (mut tx, _reader) = pipe();
        let learn = Learn::default();
        let _controls = tx.control_port(0, &learn, 1);
        let mut buttons = Buttons::default();
        buttons.connect(0, &mut tx, std::iter::empty());
        let now = Instant::now();
        // Exhaust the entire 7-bit domain on both sides of confirmation.
        // A release in review counts, even without a control-thread poll.
        for before in 0..=127 {
            for after in 0..=127 {
                tx.capture(now, &[0xbf, 119, 0]);
                learn.arm_button();
                tx.capture(now, &[0xbf, 119, 64]);
                tx.capture(now, &[0xbf, 119, before]);
                assert_eq!(learn.candidate(), Some((source, before)));
                assert_eq!(buttons.take(now), None);
                buttons.assign(source, Button::Scene).unwrap();
                assert_eq!(learn.finish(), Some((source, before)));
                tx.capture(now, &[0xbf, 119, after]);
                let expected = matches!((before, after), (0..=63, 64..=127)).then_some((source, 0));
                assert_eq!(buttons.take(now), expected, "{before} → {after}");
                assert_eq!(buttons.take(now), None);
            }
        }
    }

    #[test]
    fn panic_is_edge_triggered_and_cannot_be_captured_in_either_learn_mode() {
        let source = Source {
            input: 0,
            channel: 1,
            cc: 0,
        };
        let (mut tx, _reader) = pipe();
        let mut buttons = Buttons::default();
        buttons.connect(0, &mut tx, [(source, Button::Panic)].into_iter());
        let learn = Learn::default();
        let _port = tx.control_port(0, &learn, 1);
        let now = Instant::now();
        for arm in [Learn::arm, Learn::arm_button] {
            arm(&learn);
            for before in 0..=127 {
                for after in 0..=127 {
                    tx.capture(now, &[0xb0, 0, before]);
                    let previous = buttons.panic.generation();
                    tx.capture(now, &[0xb0, 0, after]);
                    let reset = matches!((before, after), (0..=63, 64..=127));
                    assert_eq!(
                        buttons.panic.generation() - previous,
                        u64::from(reset),
                        "{before} → {after}"
                    );
                }
            }
            assert_eq!(learn.finish(), None);
            assert_eq!(buttons.take(now), None);
        }
    }

    #[test]
    fn reassigning_a_button_invalidates_only_its_queued_presses() {
        let sources = [80, 81].map(|cc| Source {
            input: 0,
            channel: 1,
            cc,
        });
        let (mut tx, _reader) = pipe();
        let mut buttons = Buttons::default();
        buttons.connect(0, &mut tx, sources.into_iter().map(|s| (s, Button::Scene)));
        let now = Instant::now();
        tx.capture(now, &[0xb0, 80, 127]);
        tx.capture(now, &[0xb0, 81, 127]);
        buttons.assign(sources[0], Button::Scene).unwrap();
        tx.capture(now, &[0xb0, 80, 100]);
        assert_eq!(buttons.take(now), None);
        assert_eq!(buttons.take(now), Some((sources[1], 0)));
        assert_eq!(buttons.take(now), None);
        tx.capture(now, &[0xb0, 80, 0]);
        tx.capture(now, &[0xb0, 80, 127]);
        assert_eq!(buttons.take(now), Some((sources[0], 0)));
    }

    #[test]
    fn presses_merge_by_arrival_then_input_and_never_run_early() {
        let sources = [
            Source {
                input: 1,
                channel: 1,
                cc: 80,
            },
            Source {
                input: 0,
                channel: 1,
                cc: 80,
            },
            Source {
                input: 0,
                channel: 1,
                cc: 81,
            },
        ];
        let mut buttons = Buttons::default();
        let (mut a, _first) = pipe();
        let (mut b, _second) = pipe();
        buttons.connect(1, &mut b, sources.into_iter().map(|s| (s, Button::Scene)));
        buttons.connect(0, &mut a, sources.into_iter().map(|s| (s, Button::Scene)));
        let now = Instant::now();
        let later = now + Duration::from_millis(10);
        a.capture(now, &[0xb0, 80, 64]);
        a.capture(now, &[0xb0, 81, 127]);
        a.capture(now, &[0xb0, 80, 63]);
        a.capture(later, &[0xb0, 80, 64]);
        b.capture(now - Duration::from_millis(1), &[0xb0, 80, 127]);
        b.capture(now, &[0xb0, 80, 0]);
        b.capture(now, &[0xb0, 80, 64]);
        for assignment in [0, 1, 2, 0] {
            assert_eq!(buttons.take(now), Some((sources[assignment], 0)));
        }
        assert_eq!(buttons.take(now), None);
        assert_eq!(buttons.take(later), Some((sources[1], 0)));
    }

    #[test]
    fn burst_drops_only_the_overloaded_button_queue_and_requires_a_new_press() {
        let mut buttons = Buttons::default();
        let (mut tx, mut notes) = pipe();
        let (mut other, _reader) = pipe();
        let sources = [0, 1].map(|input| Source {
            input,
            channel: 1,
            cc: 80,
        });
        buttons.connect(0, &mut tx, sources.into_iter().map(|s| (s, Button::Scene)));
        buttons.connect(
            1,
            &mut other,
            sources.into_iter().map(|s| (s, Button::Scene)),
        );
        let mut controls = tx.control_port(0, &Learn::default(), 1);
        let mut fader = controls.watch(1, 21);
        let now = Instant::now();
        tx.capture(now, &[0x90, 60, 90]);
        tx.capture(now, &[0xb0, 64, 127]);
        for _ in 0..crate::midi::CAPACITY * 4 {
            tx.capture(now, &[0xb0, 80, 0]);
            tx.capture(now, &[0xb0, 80, 127]);
        }
        tx.capture(now, &[0xb0, 21, 90]);
        tx.capture(now, &[0x80, 60, 0]);
        tx.capture(now, &[0xb0, 64, 0]);
        other.capture(now, &[0xb0, 80, 127]);
        assert_eq!(buttons.take(now), Some((sources[1], 0)));
        tx.capture(now, &[0xb0, 80, 100]);
        assert_eq!(buttons.take(now), None);
        assert!(!notes.lost());
        assert_eq!(fader.positions().unwrap().next().unwrap().position, 90);
        for message in [
            Message::NoteOn {
                key: 60,
                velocity: 90,
            },
            Message::Sustain(127),
            Message::NoteOff {
                key: 60,
                velocity: 0,
            },
            Message::Sustain(0),
        ] {
            assert_eq!(notes.queue.pop().unwrap().message, message);
        }
        assert!(notes.queue.pop().is_err());
        tx.capture(now, &[0xb0, 80, 0]);
        tx.capture(now, &[0xb0, 80, 127]);
        assert_eq!(buttons.take(now), Some((sources[0], 0)));
    }
}
