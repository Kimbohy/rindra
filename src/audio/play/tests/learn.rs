use super::*;
use mix::{MainFader, Setup};
use rindra_core::Message::{NoteOff, NoteOn, Sustain};

fn setup<'a>(args: &'a [String]) -> (options::Options<'a>, SimulatedRack, mix::Controller) {
    let mut options = options::Options::parse(args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mixer = mix::Controller::attach(&mut rack.player);
    (options, rack, mixer)
}

fn sweep(writer: &mut midi::Writer, cc: u8, positions: &[u8]) {
    for &position in positions {
        writer.capture(Instant::now(), &[0xbf, cc, position]);
    }
}

#[test]
fn learn_keeps_a_chord_and_pedal_live_and_links_only_after_confirmation() {
    let args: Vec<_> = "keys surface --vst3 piano --main-fader 2 16 21 -24 0 \
        --vst3 pad --gain -14"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let mut expected = options.mix.clone();
    let piano = options.layers[0].main_fader;
    // The existing target is already following. Reaching either end during
    // capture would be audible if these movements escaped to the mixer.
    sweep(&mut rack.inputs[1], 21, &[32]);
    mixer.poll(&mut options);
    let chord: &[Message] = &[
        NoteOn {
            key: 60,
            velocity: 90,
        },
        NoteOn {
            key: 64,
            velocity: 90,
        },
    ];
    rack.block(0, &[[0x9f, 60, 90], [0x9f, 64, 90]], [chord; 2]);
    mixer.command(&mut options, "learn 2 0 -24").unwrap();
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    sweep(&mut rack.inputs[0], 64, &[127]);
    sweep(&mut rack.inputs[1], 21, &[127, 0]);
    sweep(&mut rack.inputs[0], 21, &[0, 32, 127]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, expected);
    assert_eq!(options.layers[1].main_fader, MainFader::Off);
    rack.check(16, [&[Sustain(127)]; 2]);
    for value in (0..=127).cycle().take(midi::CAPACITY * 8) {
        sweep(&mut rack.inputs[1], 21, &[value]);
    }
    let released: &[Message] = &[
        NoteOff {
            key: 60,
            velocity: 0,
        },
        NoteOff {
            key: 64,
            velocity: 0,
        },
        Sustain(0),
    ];
    rack.block(
        0,
        &[[0x9f, 60, 0], [0x8f, 64, 0], [0xbf, 64, 0]],
        [released; 2],
    );
    assert_eq!(rack.player.engine.held_presses(), 0);
    // Move after the preview but before confirming. Use the last physical
    // position for Pickup, even if there has been no intervening poll.
    sweep(&mut rack.inputs[1], 21, &[106]);
    mixer.command(&mut options, "learn confirm").unwrap();
    assert_eq!(options.layers[0].main_fader, piano);
    assert_eq!(
        options.layers[1].main_fader,
        MainFader::Pickup {
            input: 1,
            channel: 16,
            cc: 21,
            from_db: 0.0,
            to_db: -24.0,
        }
    );
    sweep(&mut rack.inputs[1], 21, &[100, 71]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, expected);
    sweep(&mut rack.inputs[1], 21, &[30, 0]);
    mixer.poll(&mut options);
    expected.configure(Setup::Send("1", "main", "-24")).unwrap();
    expected.configure(Setup::Send("2", "main", "0")).unwrap();
    assert_eq!(options.mix, expected);
}

#[test]
fn learn_cancel_holds_even_deferred_sweeps_and_preserves_untouched_pickup() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 16 21 -24 0 \
        --vst3 pad --main-fader 1 16 22 -24 0 --vst3 brass --main-fader 1 16 23 -24 0"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let expected = options.mix.clone();
    for cc in 21..=23 {
        // Anchor at 20 instead of marker 32. The untouched control should
        // still follow even if we never reach 32 again.
        sweep(&mut rack.inputs[0], cc, &[100, 20]);
    }
    mixer.poll(&mut options);
    for _ in 0..32 {
        mixer.command(&mut options, "master main unmute").unwrap();
    }
    sweep(&mut rack.inputs[0], 22, &[127]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn 3").unwrap();
    sweep(&mut rack.inputs[0], 21, &[127, 100]);
    mixer.poll(&mut options);
    assert!(mixer.command(&mut options, "learn 1").is_err());
    sweep(&mut rack.inputs[0], 22, &[0, 110]);
    mixer.command(&mut options, "learn cancel").unwrap();
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    rack.check(16, [&[]; 3]);
    for cc in [21, 22] {
        sweep(&mut rack.inputs[0], cc, &[80, 32]);
    }
    mixer.poll(&mut options);
    assert_eq!(options.mix, expected);
    for cc in 21..=23 {
        sweep(&mut rack.inputs[0], cc, &[0]);
    }
    mixer.poll(&mut options);
    let mut changed = expected;
    for i in ["1", "2", "3"] {
        changed.configure(Setup::Send(i, "main", "-24")).unwrap();
    }
    assert_eq!(options.mix, changed);
}

#[test]
fn learn_replace_only_unlinks_the_chosen_source_and_reuses_subscriptions() {
    let args: Vec<_> = "keys upper --vst3 piano --main-fader 1 16 21 -24 0 \
        --vst3 pad --main-fader 1 16 21 0 -24 --vst3 bass --input 2 --main-fader 2 16 21 -30 -6"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let mut expected = options.mix.clone();
    mixer.command(&mut options, "learn 1").unwrap();
    sweep(&mut rack.inputs[0], 21, &[32]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn replace").unwrap();
    assert_eq!(options.layers[1].main_fader, MainFader::Off);
    sweep(&mut rack.inputs[0], 21, &[127, 0]);
    sweep(&mut rack.inputs[1], 21, &[64, 127]);
    mixer.poll(&mut options);
    expected.configure(Setup::Send("1", "main", "-24")).unwrap();
    expected.configure(Setup::Send("3", "main", "-6")).unwrap();
    assert_eq!(options.mix, expected);

    for cc in 22..=31 {
        mixer.command(&mut options, "learn 3").unwrap();
        sweep(&mut rack.inputs[1], cc, &[127]);
        mixer.poll(&mut options);
        mixer.command(&mut options, "learn confirm").unwrap();
        sweep(&mut rack.inputs[1], cc - 1, &[127, 0]);
        mixer.poll(&mut options);
        assert_eq!(options.mix, expected);
    }
    sweep(&mut rack.inputs[1], 31, &[0]);
    mixer.poll(&mut options);
    expected.configure(Setup::Send("3", "main", "-30")).unwrap();
    assert_eq!(options.mix, expected);
}

#[test]
fn learn_rejects_missing_routes_bad_ranges_and_a_lost_candidate() {
    let args: Vec<_> = "keys upper --vst3 piano --vst3 bass --input 2 --send 2 main off"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let expected = options.mix.clone();
    for cmd in [
        "learn",
        "learn 0",
        "learn 2",
        "learn 3",
        "learn main",
        "learn 1 -60",
        "learn 1 -10 -10",
        "learn 1 0 -61",
        "learn 1 NaN 0",
        "learn 1 0 1",
        "learn 1 -24 0 extra",
        "learn replace",
        "learn cancel",
    ] {
        assert!(mixer.command(&mut options, cmd).is_err(), "{cmd}");
    }
    mixer.command(&mut options, "learn 1").unwrap();
    mixer.command(&mut options, "learn cancel").unwrap();
    mixer.command(&mut options, "learn 1").unwrap();
    sweep(&mut rack.inputs[1], 21, &[64]);
    mixer.poll(&mut options);
    rack.player.keyboards[1].reader.stop();
    mixer.poll(&mut options);
    sweep(&mut rack.inputs[0], 22, &[0]);
    mixer.poll(&mut options);
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    assert_eq!(options.layers[0].main_fader, MainFader::Off);

    mixer.command(&mut options, "learn 1").unwrap();
    sweep(&mut rack.inputs[0], 22, &[100]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn confirm").unwrap();
    sweep(&mut rack.inputs[0], 22, &[20]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, expected);
    sweep(&mut rack.inputs[0], 22, &[0]);
    mixer.poll(&mut options);
    assert_ne!(options.mix, expected);
}

#[test]
fn learn_rejects_a_gap_in_the_saved_input_order_without_changing_the_mapping() {
    let args: Vec<_> =
        "keys surface bass --vst3 piano --main-fader 2 16 21 -24 0 --vst3 bass --input 3"
            .split_whitespace()
            .map(String::from)
            .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let old = options.layers[0].main_fader;
    mixer.command(&mut options, "learn 1").unwrap();
    sweep(&mut rack.inputs[2], 22, &[32]);
    mixer.poll(&mut options);
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    assert_eq!(options.layers[0].main_fader, old);
    mixer.command(&mut options, "learn cancel").unwrap();
    sweep(&mut rack.inputs[1], 21, &[32, 0]);
    mixer.poll(&mut options);
    let mut expected = mix::Mix::stereo([-18.0; 2]);
    expected.configure(Setup::Send("1", "main", "-24")).unwrap();
    assert_eq!(options.mix, expected);
}

#[test]
fn sine_learns_a_live_control_and_waits_for_a_level_inside_the_range() {
    let args = ["keys".into()];
    let mut options = options::Options::parse(&args).unwrap();
    let (mut input, reader) = midi::pipe();
    options.midi_controls.connect(0, &mut input, &options.mix);
    let mut player = Player::new(
        48000,
        vec![reader],
        Arc::default(),
        options.routing.bind(2).unwrap(),
    )
    .unwrap();
    let mut mixer = mix::Controller::attach(&mut player);
    let mut expected = options.mix.clone();
    mixer.command(&mut options, "learn 1 -30 -6").unwrap();
    sweep(&mut input, 21, &[127]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn confirm").unwrap();
    sweep(&mut input, 21, &[64, 0]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, expected);
    mixer.command(&mut options, "send 1 main -18").unwrap();
    sweep(&mut input, 21, &[64, 127]);
    mixer.poll(&mut options);
    expected.configure(Setup::Send("1", "main", "-6")).unwrap();
    assert_eq!(options.mix, expected);
}

#[test]
fn cancelling_before_the_first_poll_keeps_the_newest_physical_position() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 16 21 -24 0"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let held = options.mix.clone();
    // An unread position predates the capture. Going from 127 to 80
    // after cancellation never reaches the marker at 32.
    sweep(&mut rack.inputs[0], 21, &[0]);
    mixer.command(&mut options, "learn 1").unwrap();
    sweep(&mut rack.inputs[0], 21, &[127]);
    mixer.command(&mut options, "learn cancel").unwrap();
    sweep(&mut rack.inputs[0], 21, &[100, 80]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, held);
    sweep(&mut rack.inputs[0], 21, &[32, 0]);
    mixer.poll(&mut options);
    assert_ne!(options.mix, held);
}
