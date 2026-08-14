use rindra_core::Message::{NoteOff, NoteOn, Sustain};
use rindra_core::*;

const A: Source = Source {
    input: 0,
    channel: 1,
};
const B: Source = Source {
    input: 1,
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

fn setup(layers: Vec<Vec<Layer>>) -> (Engine, Connection) {
    let scenes = layers.into_iter().map(|layers| Scene { layers }).collect();
    let mut engine = Engine::new(2, 2, scenes, Limits::default()).unwrap();
    let a = engine.connect(0).unwrap();
    (engine, a)
}

fn play(e: &mut Engine, commands: &[Command]) {
    let mut events = Vec::new();
    for (offset, &command) in commands.iter().enumerate() {
        events.push(Timed {
            sample: e.sample() + offset as u64,
            command,
        });
    }
    assert_eq!(e.process(128, &events).unwrap(), events.len());
}

fn messages(e: &Engine, slot: usize) -> Vec<Message> {
    e.events(slot).iter().map(|m| m.message).collect()
}

#[test]
fn repeated_presses_are_released_oldest_first_across_transpose_changes() {
    let (mut e, a) = setup(vec![vec![Layer::new(A, 0)]]);
    play(&mut e, &[a.midi(1, ON), Command::Transpose(12)]);
    play(&mut e, &[a.midi(1, ON), a.midi(1, OFF), a.midi(1, OFF)]);
    assert_eq!(
        messages(&e, 0),
        [
            NoteOn {
                key: 72,
                velocity: 90
            },
            OFF,
            NoteOff {
                key: 72,
                velocity: 0
            }
        ]
    );
    assert_eq!(e.held_presses(), 0);
}

#[test]
fn filtered_presses_and_out_of_range_pitches_still_own_releases() {
    let mut layer = Layer::new(A, 0);
    layer.velocity = Velocity::new(80, 127, None, Curve::Linear).unwrap();
    let (mut e, a) = setup(vec![vec![layer]]);
    play(
        &mut e,
        &[
            a.midi(
                1,
                NoteOn {
                    key: 60,
                    velocity: 79,
                },
            ),
            a.midi(1, ON),
            a.midi(1, OFF),
        ],
    );
    assert_eq!(messages(&e, 0), [ON]);
    let high = NoteOn {
        key: 127,
        velocity: 80,
    };
    let high_off = NoteOff {
        key: 127,
        velocity: 9,
    };
    play(
        &mut e,
        &[Command::Transpose(2), a.midi(1, high), a.midi(1, OFF)],
    );
    assert_eq!(messages(&e, 0), [OFF]);
    play(
        &mut e,
        &[Command::Transpose(0), a.midi(1, high), a.midi(1, high_off)],
    );
    assert_eq!(messages(&e, 0), [high]);
    play(&mut e, &[a.midi(1, high_off)]);
    assert_eq!(messages(&e, 0), [high_off]);
    assert_eq!(e.held_presses(), 0);
}

#[test]
fn input_loss_releases_only_its_keys_and_pedals_and_invalidates_old_messages() {
    let (mut e, a) = setup(vec![vec![Layer::new(A, 0), Layer::new(B, 1)]]);
    let b = e.connect(1).unwrap();
    play(
        &mut e,
        &[a.midi(1, ON), a.midi(1, Sustain(127)), b.midi(1, ON)],
    );
    play(&mut e, &[Command::Disconnect(a)]);
    assert_eq!(messages(&e, 0), [OFF, Sustain(0)]);
    assert!(e.events(1).is_empty());
    let fresh = e.connect(0).unwrap();
    play(
        &mut e,
        &[fresh.midi(1, ON), a.midi(1, OFF), Command::Disconnect(a)],
    );
    assert_eq!(messages(&e, 0), [ON]);
    assert_eq!(e.statistics().stale_inputs, 2);
    assert_eq!(e.held_presses(), 2);
    play(&mut e, &[b.midi(1, OFF), fresh.midi(1, OFF)]);
    assert_eq!(messages(&e, 0), [OFF]);
    assert_eq!(messages(&e, 1), [OFF]);
}

#[test]
fn shared_pedal_disconnect_keeps_the_other_key_held() {
    let mut upper = Layer::new(B, 1);
    upper.pedal = Pedal::Immediate(A);
    let (mut e, a) = setup(vec![vec![Layer::new(A, 0), upper]]);
    let b = e.connect(1).unwrap();
    play(
        &mut e,
        &[
            a.midi(1, Sustain(64)),
            b.midi(1, ON),
            Command::Disconnect(a),
        ],
    );
    assert_eq!(messages(&e, 1), [Sustain(64), ON, Sustain(0)]);
    assert_eq!(e.held_presses(), 1);
}

#[test]
fn pedal_entry_respects_the_edge_and_releases_retiring_instruments() {
    for entry in [Pedal::Immediate(A), Pedal::NextPress(A), Pedal::Ignore] {
        let mut strings = Layer::new(A, 1);
        strings.pedal = entry;
        let (mut e, a) = setup(vec![vec![Layer::new(A, 0)], vec![strings]]);
        play(
            &mut e,
            &[
                a.midi(1, ON),
                a.midi(1, Sustain(127)),
                a.midi(1, OFF),
                Command::Scene(1),
            ],
        );
        assert_eq!(messages(&e, 0), [ON, Sustain(127), OFF]);
        let g = NoteOn {
            key: 67,
            velocity: 80,
        };
        let release = NoteOff {
            key: 67,
            velocity: 0,
        };
        play(
            &mut e,
            &[
                a.midi(1, g),
                a.midi(1, Sustain(127)),
                a.midi(1, release),
                a.midi(1, Sustain(0)),
            ],
        );
        assert_eq!(messages(&e, 0), [Sustain(0)]);
        if entry == Pedal::Immediate(A) {
            assert_eq!(messages(&e, 1), [Sustain(127), g, release, Sustain(0)]);
        } else {
            assert_eq!(messages(&e, 1), [g, release]);
        }
        play(&mut e, &[a.midi(1, Sustain(64)), a.midi(1, Sustain(63))]);
        if entry == Pedal::Ignore {
            assert!(e.events(1).is_empty());
        } else {
            assert_eq!(messages(&e, 1), [Sustain(64), Sustain(63)]);
        }
    }
}

#[test]
fn a_scene_switch_changes_new_attacks_and_keeps_held_destinations() {
    let (mut e, a) = setup(vec![
        vec![Layer::new(A, 0), Layer::new(A, 1)],
        vec![Layer::new(A, 1)],
    ]);
    play(&mut e, &[a.midi(1, ON), Command::Scene(1)]);
    play(&mut e, &[a.midi(1, OFF), a.midi(1, ON)]);
    assert_eq!(messages(&e, 0), [OFF]);
    assert_eq!(messages(&e, 1), [OFF, ON]);
}

#[test]
fn flexible_mode_keeps_position_on_empty_failure_and_restores_only_new_attacks() {
    let (mut e, a) = setup(vec![
        vec![Layer::new(A, 0)],
        vec![Layer::new(A, 0), Layer::new(A, 1)],
        vec![Layer::new(A, 1)],
        vec![],
    ]);
    e.stop(1);
    play(&mut e, &[Command::Scene(1), a.midi(1, ON)]);
    assert_eq!(e.scene(), Some(1));
    assert_eq!(e.skipped_layers().collect::<Vec<_>>(), [1]);
    assert_eq!(messages(&e, 0), [ON]);
    play(&mut e, &[Command::Scene(2)]);
    assert_eq!(e.scene(), Some(1));
    assert_eq!(e.statistics().rejected_scenes, 1);
    assert!(e.enable(1, e.generation(1).unwrap()));
    play(&mut e, &[a.midi(1, OFF), a.midi(1, ON)]);
    assert_eq!(messages(&e, 1), [ON]);
    assert_eq!(e.skipped_layers().count(), 0);
    play(&mut e, &[Command::Scene(3)]);
    assert_eq!(e.scene(), Some(3));
}

#[test]
fn splits_apply_before_transpose_and_velocity_is_per_layer() {
    let mut strings = Layer::new(A, 1);
    strings.velocity = Velocity::new(80, 127, Some(110), Curve::Linear).unwrap();
    strings.keys = 60..=72;
    strings.output_channel = 9;
    strings.transpose = Transpose::Off;
    let (mut e, a) = setup(vec![vec![Layer::new(A, 0), strings]]);
    play(
        &mut e,
        &[
            Command::Transpose(12),
            a.midi(
                1,
                NoteOn {
                    key: 59,
                    velocity: 127,
                },
            ),
        ],
    );
    assert!(e.events(1).is_empty());
    for (input, result) in [(79, None), (80, Some(1)), (90, Some(37)), (110, Some(110))] {
        play(
            &mut e,
            &[
                a.midi(
                    1,
                    NoteOn {
                        key: 60,
                        velocity: input,
                    },
                ),
                a.midi(1, OFF),
            ],
        );
        assert_eq!(
            messages(&e, 0),
            [
                NoteOn {
                    key: 72,
                    velocity: input
                },
                NoteOff {
                    key: 72,
                    velocity: 0
                }
            ]
        );
        if let Some(v) = result {
            assert_eq!(
                messages(&e, 1),
                [
                    NoteOn {
                        key: 60,
                        velocity: v
                    },
                    OFF
                ]
            );
            assert!(e.events(1).iter().all(|m| m.channel == 9));
        } else {
            assert!(e.events(1).is_empty());
        }
    }
}

#[test]
fn invalid_settings_and_malformed_events_are_rejected() {
    let mut invalid = Layer::new(A, 0);
    invalid.output_channel = 17;
    assert!(
        Engine::new(
            1,
            1,
            vec![Scene {
                layers: vec![invalid]
            }],
            Limits::default()
        )
        .is_err()
    );
    let (mut e, a) = setup(vec![vec![Layer::new(A, 0)]]);
    play(
        &mut e,
        &[
            a.midi(0, ON),
            a.midi(1, Sustain(255)),
            a.midi(
                1,
                NoteOn {
                    key: 128,
                    velocity: 127,
                },
            ),
            a.midi(1, OFF),
        ],
    );
    assert_eq!(e.statistics().invalid, 3);
    assert_eq!(e.statistics().unmatched_releases, 1);
    assert!(e.events(0).is_empty());
}

#[test]
fn late_release_runs_at_zero_and_unordered_block_is_rejected_before_changes() {
    let (mut e, a) = setup(vec![vec![Layer::new(A, 0)]]);
    play(&mut e, &[a.midi(1, ON)]);
    let release = Timed {
        sample: 100,
        command: a.midi(1, OFF),
    };
    assert!(
        e.process(
            128,
            &[
                Timed {
                    sample: 200,
                    command: Command::Panic
                },
                release
            ]
        )
        .is_err()
    );
    assert_eq!(e.sample(), 128);
    assert_eq!(e.held_presses(), 1);
    e.process(128, &[release]).unwrap();
    assert_eq!(
        e.events(0),
        [Output {
            offset: 0,
            channel: 1,
            message: OFF
        }]
    );
    assert_eq!(e.statistics().late, 1);
}

#[test]
fn repeated_switches_keep_fifteen_instruments_and_two_keyboards_independent() {
    let layered = Scene {
        layers: (0..15)
            .map(|slot| Layer::new(if slot == 14 { B } else { A }, slot))
            .collect(),
    };
    let solo = Scene {
        layers: vec![Layer::new(A, 0), Layer::new(B, 14)],
    };
    let mut e = Engine::new(2, 15, vec![layered, solo], Limits::default()).unwrap();
    let a = e.connect(0).unwrap();
    let b = e.connect(1).unwrap();
    play(&mut e, &[b.midi(1, ON)]);
    for _ in 0..100 {
        play(
            &mut e,
            &[
                Command::Scene(0),
                a.midi(1, ON),
                a.midi(1, Sustain(127)),
                a.midi(1, OFF),
            ],
        );
        for slot in 0..14 {
            assert_eq!(messages(&e, slot), [ON, Sustain(127), OFF]);
        }
        assert!(e.events(14).is_empty());
        play(
            &mut e,
            &[
                Command::Scene(1),
                a.midi(1, ON),
                a.midi(1, Sustain(0)),
                a.midi(1, OFF),
            ],
        );
        assert_eq!(messages(&e, 0), [ON, Sustain(0), OFF]);
        for slot in 1..14 {
            assert_eq!(messages(&e, slot), [Sustain(0)]);
        }
        assert!(e.events(14).is_empty());
        assert_eq!(e.held_presses(), 1);
    }
    play(&mut e, &[b.midi(1, OFF)]);
    assert_eq!(messages(&e, 14), [OFF]);
    assert_eq!(e.held_presses(), 0);
    assert_eq!(e.statistics(), Statistics::default());
}
