//! Momentary CCs are consumed before faders and Learn. The MIDI callback
//! tracks edges even when the control thread is waiting for a scene reply.
use super::{Source, Writer};
use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const CAPACITY: usize = 8;

struct Button {
    assignment: usize,
    down: bool,
}

struct Press {
    at: Instant,
    assignment: usize,
}

pub(super) struct ButtonWriter {
    bindings: BTreeMap<(u8, u8), Button>,
    queue: Producer<Press>,
    overflow: Arc<AtomicBool>,
}

impl ButtonWriter {
    pub(super) fn capture(&mut self, at: Instant, channel: u8, cc: u8, value: u8) -> bool {
        let Some(button) = self.bindings.get_mut(&(channel, cc)) else {
            return false;
        };
        let down = value >= 64;
        let pressed = down && !button.down;
        button.down = down;
        if pressed && !self.overflow.load(Ordering::Acquire) {
            let press = Press {
                at,
                assignment: button.assignment,
            };
            if self.queue.push(press).is_err() {
                self.overflow.store(true, Ordering::Release);
            }
        }
        true
    }
}

struct Port {
    input: usize,
    queue: Consumer<Press>,
    overflow: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Buttons(Vec<Port>);

impl Buttons {
    pub fn connect(
        &mut self,
        input: usize,
        writer: &mut Writer,
        sources: impl Iterator<Item = Source>,
    ) {
        let bindings: BTreeMap<_, _> = sources
            .enumerate()
            .filter(|(_, source)| source.input == input)
            .map(|(assignment, source)| {
                (
                    (source.channel, source.cc),
                    Button {
                        assignment,
                        down: false,
                    },
                )
            })
            .collect();
        if bindings.is_empty() {
            return;
        }
        let (tx, rx) = RingBuffer::new(CAPACITY);
        let overflow = Arc::new(AtomicBool::new(false));
        writer.buttons = Some(ButtonWriter {
            bindings,
            queue: tx,
            overflow: overflow.clone(),
        });
        self.0.push(Port {
            input,
            queue: rx,
            overflow,
            lost: writer.lost.clone(),
        });
    }

    // Take just one press. Resolve relative actions only after the previous
    // request has been acknowledged, including requests that were rejected.
    pub fn take(&mut self, now: Instant) -> Option<usize> {
        self.0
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
                let at = port.queue.peek().ok()?.at;
                (at <= now).then_some(((at, port.input), port))
            })
            .min_by_key(|(key, _)| *key)
            .and_then(|(_, port)| port.queue.pop().ok())
            .map(|press| press.assignment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi::{Learn, pipe};
    use rindra_core::Message;
    use std::time::Duration;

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
        buttons.connect(1, &mut b, sources.into_iter());
        buttons.connect(0, &mut a, sources.into_iter());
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
            assert_eq!(buttons.take(now), Some(assignment));
        }
        assert_eq!(buttons.take(now), None);
        assert_eq!(buttons.take(later), Some(1));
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
        buttons.connect(0, &mut tx, sources.into_iter());
        buttons.connect(1, &mut other, sources.into_iter());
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
        assert_eq!(buttons.take(now), Some(1));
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
        assert_eq!(buttons.take(now), Some(0));
    }
}
