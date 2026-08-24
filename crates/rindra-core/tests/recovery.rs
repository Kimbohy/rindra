use rindra_core::Message::{NoteOff, NoteOn, Sustain};
use rindra_core::*;

const SOURCE: Source = Source {
    input: 0,
    channel: 1,
};
const ON: Message = NoteOn {
    key: 60,
    velocity: 90,
};
const OFF: Message = NoteOff {
    key: 60,
    velocity: 0,
};

fn setup(limits: Limits) -> (Engine, Connection) {
    let scenes = vec![
        Scene {
            layers: vec![Layer::new(SOURCE, 0), Layer::new(SOURCE, 1)],
        },
        Scene {
            layers: vec![Layer::new(SOURCE, 1)],
        },
    ];
    let mut e = Engine::new(1, 2, scenes, limits).unwrap();
    let a = e.connect(0).unwrap();
    (e, a)
}

fn run(e: &mut Engine, events: &[Command]) {
    let events: Vec<_> = events
        .iter()
        .map(|&command| Timed {
            sample: e.sample(),
            command,
        })
        .collect();
    assert_eq!(e.process(4, &events).unwrap(), events.len());
}

const PIANO: [[f32; 2]; 4] = [[0.25, -0.25], [0.0, 0.125], [0.5, 0.25], [-0.125, 0.0]];
const STRINGS: [[f32; 2]; 4] = [[0.25, 0.125]; 4];

#[test]
fn queue_overflow_resets_the_affected_worker_without_silencing_the_other_one() {
    let (mut e, a) = setup(Limits {
        events_per_worker: 1,
        presses: 4,
    });
    run(&mut e, &[a.midi(1, ON)]);
    let old = e.ticket(1).unwrap();
    // Only strings play the second attack. Their release queue is now full.
    run(&mut e, &[Command::Scene(1), a.midi(1, ON), a.midi(1, OFF)]);
    assert_eq!(e.events(0)[0].message, OFF);
    assert_eq!(e.generation(0), Some(0));
    assert!(e.events(1).is_empty());
    assert_eq!(e.ticket(1), None);
    assert_ne!(e.generation(1), Some(old.generation));
    assert_eq!(e.statistics().queue_overflows, 1);

    let mut main = [[0.0; 2]; 4];
    let report = e.mix(
        4,
        &[
            AudioBlock {
                ticket: e.ticket(0).unwrap(),
                samples: &PIANO,
            },
            AudioBlock {
                ticket: old,
                samples: &STRINGS,
            },
        ],
        &mut main,
    );
    assert_eq!(main, PIANO);
    assert_eq!(
        report,
        MixReport {
            mixed: 1,
            rejected: 1,
            missing: 0
        }
    );
    assert!(!e.enable(1, old.generation));
    assert!(e.enable(1, e.generation(1).unwrap()));
    run(&mut e, &[a.midi(1, OFF)]);
    assert!(e.events(1).is_empty());
    assert_eq!(e.held_presses(), 0);
}

#[test]
fn a_full_press_pool_releases_the_input_and_requires_a_fresh_connection() {
    let (mut e, a) = setup(Limits {
        presses: 1,
        events_per_worker: 4,
    });
    run(&mut e, &[a.midi(1, ON), a.midi(1, ON), a.midi(1, OFF)]);
    assert_eq!(e.statistics().press_overflows, 1);
    assert_eq!(e.statistics().stale_inputs, 1);
    assert_eq!(e.held_presses(), 0);
    assert_eq!(e.events(0)[1].message, OFF);
    assert!(!e.is_connected(a));
    let replacement = e.connect(0).unwrap();
    assert!(e.is_connected(replacement));
    assert!(!e.is_connected(a));
}

#[test]
fn late_audio_is_never_shifted_into_the_next_interval() {
    let (mut e, _) = setup(Limits::default());
    e.process(41 * 4, &[]).unwrap();
    run(&mut e, &[]);
    let late = e.ticket(1).unwrap();
    let mut main = [[9.0; 2]; 4];
    let report = e.mix(
        41 * 4,
        &[AudioBlock {
            ticket: e.ticket(0).unwrap(),
            samples: &PIANO,
        }],
        &mut main,
    );
    assert_eq!(main, PIANO);
    assert_eq!(report.missing, 1);

    run(&mut e, &[]);
    let good = e.ticket(1).unwrap();
    let report = e.mix(
        42 * 4,
        &[
            AudioBlock {
                ticket: late,
                samples: &STRINGS,
            },
            AudioBlock {
                ticket: good,
                samples: &STRINGS[..3],
            },
            AudioBlock {
                ticket: e.ticket(0).unwrap(),
                samples: &PIANO,
            },
            AudioBlock {
                ticket: good,
                samples: &STRINGS,
            },
            AudioBlock {
                ticket: good,
                samples: &STRINGS,
            },
        ],
        &mut main,
    );
    assert_eq!(
        report,
        MixReport {
            mixed: 2,
            rejected: 3,
            missing: 0
        }
    );
    assert_eq!(main, PIANO.map(|[l, r]| [l + 0.25, r + 0.125]));
}

#[test]
fn replacing_a_worker_reconciles_sustain_without_replaying_notes() {
    let (mut e, a) = setup(Limits::default());
    run(&mut e, &[a.midi(1, ON), a.midi(1, Sustain(127))]);
    let old = e.ticket(1).unwrap();
    e.stop(1);
    run(&mut e, &[]);
    assert_eq!(e.ticket(1), None);
    assert!(e.enable(1, e.generation(1).unwrap()));
    run(&mut e, &[a.midi(1, OFF), a.midi(1, ON)]);
    assert_eq!(
        e.events(1).iter().map(|m| m.message).collect::<Vec<_>>(),
        [Sustain(127), ON]
    );
    let now = e.ticket(1).unwrap();
    let stale = Ticket {
        generation: old.generation,
        ..now
    };
    let mut main = [[1.0; 2]; 4];
    let report = e.mix(
        now.start,
        &[AudioBlock {
            ticket: stale,
            samples: &STRINGS,
        }],
        &mut main,
    );
    assert_eq!(report.rejected, 1);
    assert_eq!(main, [[0.0; 2]; 4]);
}

#[test]
fn panic_bypasses_a_full_queue_and_invalidates_retiring_audio() {
    let (mut e, a) = setup(Limits {
        events_per_worker: 2,
        presses: 4,
    });
    run(
        &mut e,
        &[
            Command::Transpose(2),
            a.midi(1, ON),
            a.midi(1, Sustain(127)),
        ],
    );
    run(&mut e, &[Command::Scene(1), a.midi(1, ON), a.midi(1, ON)]);
    assert_eq!(e.events(1).len(), 2);
    let piano = e.ticket(0).unwrap();
    let strings = e.ticket(1).unwrap();
    e.panic();
    assert_eq!(e.transpose(), 2);
    assert_eq!(e.scene(), Some(1));
    assert_eq!(e.held_presses(), 0);
    assert!(e.events(1).is_empty());
    let mut main = [[1.0; 2]; 4];
    let report = e.mix(
        4,
        &[
            AudioBlock {
                ticket: piano,
                samples: &PIANO,
            },
            AudioBlock {
                ticket: strings,
                samples: &STRINGS,
            },
        ],
        &mut main,
    );
    assert_eq!(report.rejected, 2);
    assert_eq!(main, [[0.0; 2]; 4]);
    run(&mut e, &[a.midi(1, ON)]);
    assert_eq!(e.events(1).len(), 1);
    assert_eq!(
        e.events(1)[0].message,
        NoteOn {
            key: 62,
            velocity: 90
        }
    );
    assert_eq!(e.statistics().queue_overflows, 0);
}

#[test]
fn volume_is_per_instrument_and_malformed_samples_do_not_poison_the_piano() {
    let (mut e, _) = setup(Limits::default());
    assert!(e.set_gain(1, 0.5));
    assert!(!e.set_gain(1, f32::NAN));
    run(&mut e, &[]);
    let mut main = [[0.0; 2]; 4];
    let mut samples = STRINGS;
    samples[2][0] = f32::NAN;
    e.mix(
        0,
        &[
            AudioBlock {
                ticket: e.ticket(0).unwrap(),
                samples: &PIANO,
            },
            AudioBlock {
                ticket: e.ticket(1).unwrap(),
                samples: &samples,
            },
        ],
        &mut main,
    );
    assert_eq!(main[0], [0.375, -0.1875]);
    assert_eq!(main[2], PIANO[2]);
    assert!(e.set_gain(1, 0.0));
    run(&mut e, &[]);
    e.mix(
        4,
        &[AudioBlock {
            ticket: e.ticket(1).unwrap(),
            samples: &STRINGS,
        }],
        &mut main,
    );
    assert_eq!(main.map(|frame| frame[0]), [0.09375, 0.0625, 0.03125, 0.0]);
}

#[test]
fn a_mix_consumes_the_interval_even_when_a_worker_misses_its_deadline() {
    let (mut e, _) = setup(Limits::default());
    run(&mut e, &[]);
    let piano = AudioBlock {
        ticket: e.ticket(0).unwrap(),
        samples: &PIANO,
    };
    let late = AudioBlock {
        ticket: e.ticket(1).unwrap(),
        samples: &STRINGS,
    };
    let mut main = [[0.0; 2]; 4];
    e.mix(0, std::slice::from_ref(&piano), &mut main);
    assert_eq!(main, PIANO);
    let report = e.mix(0, &[piano, late], &mut main);
    assert_eq!(report.rejected, 2);
    assert_eq!(main, [[0.0; 2]; 4]);
}

#[test]
fn an_old_release_cannot_terminate_a_new_voice_after_recovery() {
    let (mut e, a) = setup(Limits::default());
    run(&mut e, &[a.midi(1, ON)]);
    e.stop(1);
    assert!(e.enable(1, e.generation(1).unwrap()));
    run(&mut e, &[a.midi(1, ON), a.midi(1, OFF)]);
    assert_eq!(e.events(0).len(), 2);
    assert_eq!(e.events(1).len(), 1);
    assert_eq!(e.events(1)[0].message, ON);
    run(&mut e, &[a.midi(1, OFF)]);
    assert_eq!(e.events(1)[0].message, OFF);
}

#[test]
fn mix_prepared_instrument_buffers_in_place() {
    let (mut e, _) = setup(Limits::default());
    run(&mut e, &[]);
    let instruments = [
        (e.ticket(0).unwrap(), PIANO),
        (e.ticket(1).unwrap(), STRINGS),
    ];
    let mut main = [[0.0; 2]; 4];
    let blocks = instruments.iter().map(|(ticket, samples)| AudioBlock {
        ticket: *ticket,
        samples,
    });
    assert_eq!(e.mix_iter(0, blocks, &mut main).mixed, 2);
    assert_eq!(main[0], [0.5, -0.125]);
    assert_eq!(main[1], [0.25, 0.25]);
}
