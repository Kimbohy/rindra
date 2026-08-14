//! Offline version of design/note-trace.csv. No MIDI or audio devices are opened.
use rindra_core::Message::{NoteOff, NoteOn, Sustain};
use rindra_core::{
    Command, Engine, Layer, Limits, Message, Pedal, Scene, Source, Timed, Transpose,
};

const PIANO: usize = 0;
const BASS: usize = 1;

#[derive(Debug, PartialEq)]
struct Delivery {
    sample: u64,
    instrument: usize,
    message: Message,
}

fn performance(block_sizes: &[u32]) -> Vec<Delivery> {
    let piano = Layer::new(
        Source {
            input: 0,
            channel: 1,
        },
        PIANO,
    );
    let mut bass = Layer::new(
        Source {
            input: 1,
            channel: 1,
        },
        BASS,
    );
    bass.transpose = Transpose::Custom(-12);
    bass.pedal = Pedal::Ignore;

    let mut engine = Engine::new(
        2,
        2,
        vec![Scene {
            layers: vec![piano, bass],
        }],
        Limits::default(),
    )
    .unwrap();
    let a = engine.connect(0).unwrap();
    let b = engine.connect(1).unwrap();
    let on = |velocity| NoteOn { key: 60, velocity };
    let off = NoteOff {
        key: 60,
        velocity: 0,
    };
    let events = [
        (32, b.midi(1, on(64))),
        (120, a.midi(1, Sustain(127))),
        (127, a.midi(1, on(90))),
        (128, Command::Transpose(2)),
        (128, a.midi(1, on(0))),
        (160, a.midi(1, on(80))),
        (256, a.midi(1, Sustain(0))),
        (303, a.midi(1, off)),
        (384, b.midi(1, off)),
    ]
    .map(|(sample, command)| Timed { sample, command });

    let mut remaining = events.as_slice();
    let mut trace = Vec::new();
    for &frames in block_sizes {
        let start = engine.sample();
        let used = engine.process(frames, remaining).unwrap();
        remaining = &remaining[used..];
        for instrument in [PIANO, BASS] {
            for event in engine.events(instrument) {
                assert_eq!(event.channel, 1);
                assert!(event.offset < frames);
                trace.push(Delivery {
                    sample: start + u64::from(event.offset),
                    instrument,
                    message: event.message,
                });
            }
        }
    }
    assert!(remaining.is_empty());
    assert_eq!(engine.held_presses(), 0);
    assert_eq!(engine.statistics(), Default::default());
    trace.sort_by_key(|e| e.sample);
    trace
}

fn main() {
    println!("Rindra · Two keyboards · 48 kHz · Silent event trace");
    println!("Sample  Instrument  Event");
    for event in performance(&[128; 4]) {
        let name = ["Piano", "Bass"][event.instrument];
        println!("{:>6}  {name:<10}  {:?}", event.sample, event.message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expected(second_pitch: u8) -> Vec<Delivery> {
        [
            (
                32,
                BASS,
                NoteOn {
                    key: 48,
                    velocity: 64,
                },
            ),
            (120, PIANO, Sustain(127)),
            (
                127,
                PIANO,
                NoteOn {
                    key: 60,
                    velocity: 90,
                },
            ),
            (
                128,
                PIANO,
                NoteOff {
                    key: 60,
                    velocity: 0,
                },
            ),
            (
                160,
                PIANO,
                NoteOn {
                    key: second_pitch,
                    velocity: 80,
                },
            ),
            (256, PIANO, Sustain(0)),
            (
                303,
                PIANO,
                NoteOff {
                    key: second_pitch,
                    velocity: 0,
                },
            ),
            (
                384,
                BASS,
                NoteOff {
                    key: 48,
                    velocity: 0,
                },
            ),
        ]
        .map(|(sample, instrument, message)| Delivery {
            sample,
            instrument,
            message,
        })
        .into()
    }

    #[test]
    fn eight_messages_on_fixed_and_variable_intervals() {
        for sizes in [&[128; 4][..], &[64; 7], &[48, 80, 96, 32, 128, 64]] {
            assert_eq!(performance(sizes), expected(62), "intervals {sizes:?}");
        }
    }

    #[test]
    fn mid_block_change_waits_for_the_boundary_at_256() {
        assert_eq!(performance(&[256; 2]), expected(60));
    }
}
