use super::*;

#[test]
fn linked_main_faders_pick_up_independently_and_leave_monitor_audio_unchanged() {
    let args: Vec<_> = "keys surface --vst3 piano --gain -18 --main-fader 2 1 21 -24 0 \
        --vst3 pad --gain -14 --main-fader 2 1 21 0 -24 --pair 1 main --pair 2 monitor"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 4);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    let render = |rack: &mut SimulatedRack| {
        let mut samples = [[0.0_f32; 4]; 8];
        rack.player
            .render(samples.as_flattened_mut(), Instant::now());
        for (i, worker) in rack.workers.iter_mut().enumerate() {
            // Put each instrument on one side of both stereo pairs.
            worker
                .step(|_, events, audio| {
                    assert!(events.is_empty());
                    let mut frame = [0.0; 2];
                    frame[i] = 0.125;
                    audio.fill(frame);
                    Ok(())
                })
                .unwrap();
        }
        samples
    };
    let amp = |db: f32| 0.125 * 10.0_f32.powf(db / 20.0);
    render(&mut rack);
    let baseline = render(&mut rack);
    let initial = [amp(-18.0), amp(-14.0)];
    assert_eq!(
        baseline[7],
        [initial[0], initial[1], initial[0], initial[1]]
    );

    // Same CC on another device or channel, or another CC on the right
    // channel, must not count as a physical position for this assignment.
    let now = Instant::now();
    for p in [0, 127, 0] {
        rack.inputs[0].capture(now, &[0xb0, 21, p]);
        rack.inputs[1].capture(now, &[0xb1, 21, p]);
        rack.inputs[1].capture(now, &[0xb0, 22, p]);
    }
    let mut sweep = |positions: &[u8]| {
        for &p in positions {
            rack.inputs[1].capture(now, &[0xb0, 21, p]);
        }
        mixer.poll(&mut options);
        let block = render(&mut rack);
        for frame in block {
            assert_eq!(frame[2..], initial);
        }
        block
    };
    // Skipping 74 catches the pad. Skipping 32 catches the piano.
    assert_eq!(sweep(&[106, 71]), baseline);
    let pad = sweep(&[30]);
    assert!(pad.iter().all(|f| f[0] == initial[0]));
    assert!(pad.windows(2).all(|pair| pair[0][1] < pair[1][1]));
    assert!((pad[7][1] - amp(-14.0 * 30.0 / 71.0)).abs() < 1e-6);
    let both = sweep(&[0]);
    assert!(both.windows(2).all(|pair| pair[0][0] > pair[1][0]));
    assert_eq!(both[7][..2], [amp(-24.0), amp(0.0)]);
    // A visit to either end restores full travel even within one poll.
    let middle = sweep(&[127, 64]);
    assert!((middle[7][0] - amp(-24.0 * 63.0 / 127.0)).abs() < 1e-6);
    assert!((middle[7][1] - amp(-24.0 * 64.0 / 127.0)).abs() < 1e-6);
}

#[test]
fn manual_edits_rearm_only_the_edited_send_and_mutes_keep_following() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 1 21 -24 0 \
        --vst3 pad --main-fader 1 1 21 -24 0"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    let mut sweep = |positions: &[u8]| {
        for &p in positions {
            rack.inputs[0].capture(Instant::now(), &[0xb0, 21, p]);
        }
    };
    let expected = |first, second| {
        let mut mix = mix::Mix::stereo([-18.0; 2]);
        mix.configure(mix::Setup::Send("1", "main", first)).unwrap();
        mix.configure(mix::Setup::Send("2", "main", second))
            .unwrap();
        mix
    };
    sweep(&[100, 30, 0]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, expected("-24", "-24"));
    mixer.command(&mut options, "send 1 main -40").unwrap();
    sweep(&[127]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, expected("-40", "0"));
    mixer.command(&mut options, "send 1 main -18").unwrap();
    sweep(&[0]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, expected("-18", "-24"));
    mixer.command(&mut options, "send 1 main mute").unwrap();
    sweep(&[127]);
    mixer.poll(&mut options);
    let mut muted = expected("0", "0");
    muted
        .configure(mix::Setup::Send("1", "main", "mute"))
        .unwrap();
    assert_eq!(options.mix, muted);
    mixer.command(&mut options, "send 1 main unmute").unwrap();
    assert_eq!(options.mix, expected("0", "0"));
}

#[test]
fn busy_mixer_defers_both_targets_and_a_lost_sweep_requires_fresh_pickup() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 16 21 -24 0 \
        --vst3 pad --main-fader 1 16 21 -24 0"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    for _ in 0..31 {
        mixer.command(&mut options, "master main unmute").unwrap();
    }
    let original = options.mix.clone();
    let now = Instant::now();
    for p in [100, 32, 127] {
        rack.inputs[0].capture(now, &[0xbf, 21, p]);
    }
    mixer.poll(&mut options);
    assert_eq!(options.mix, original);
    rack.check(16, [&[], &[]]);
    mixer.poll(&mut options);
    let mut loud = original.clone();
    for layer in ["1", "2"] {
        loud.configure(mix::Setup::Send(layer, "main", "0"))
            .unwrap();
    }
    assert_eq!(options.mix, loud);
    let on = Message::NoteOn {
        key: 60,
        velocity: 90,
    };
    rack.inputs[0].capture(now, &[0x9f, 60, 90]);
    rack.inputs[0].capture(now, &[0xbf, 64, 127]);
    for i in 0..=midi::CAPACITY {
        rack.inputs[0].capture(now, &[0xbf, 21, (i % 128) as u8]);
    }
    mixer.poll(&mut options);
    let held: &[Message] = &[on, Message::Sustain(127)];
    rack.check(16, [held; 2]);
    for p in [0, 100] {
        rack.inputs[0].capture(now, &[0xbf, 21, p]);
    }
    mixer.poll(&mut options);
    assert_eq!(options.mix, loud);
    for p in [127, 0] {
        rack.inputs[0].capture(now, &[0xbf, 21, p]);
    }
    rack.inputs[0].capture(now, &[0x9f, 60, 0]);
    rack.inputs[0].capture(now, &[0xbf, 64, 0]);
    mixer.poll(&mut options);
    assert_ne!(options.mix, loud);
    let released: &[Message] = &[
        Message::NoteOff {
            key: 60,
            velocity: 0,
        },
        Message::Sustain(0),
    ];
    rack.check(16, [released; 2]);
    assert_eq!(rack.player.engine.held_presses(), 0);
}

#[test]
fn disconnect_drops_an_unread_sweep_without_moving_the_held_mix() {
    let args: Vec<_> = "keys surface --vst3 piano --main-fader 2 1 21 -24 0"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    let now = Instant::now();
    rack.inputs[0].capture(now, &[0x90, 60, 90]);
    rack.inputs[1].capture(now, &[0xb0, 21, 32]);
    mixer.poll(&mut options);
    rack.check(
        1,
        [&[Message::NoteOn {
            key: 60,
            velocity: 90,
        }]],
    );
    let accepted = options.mix.clone();
    rack.inputs[1].capture(now, &[0xb0, 21, 127]);
    rack.player.keyboards[1].reader.stop();
    mixer.poll(&mut options);
    rack.check(1, [&[]]);
    assert_eq!(options.mix, accepted);
    assert_eq!(rack.player.engine.held_presses(), 1);
    rack.inputs[0].capture(now, &[0x80, 60, 0]);
    rack.check(
        1,
        [&[Message::NoteOff {
            key: 60,
            velocity: 0,
        }]],
    );
    assert_eq!(rack.player.engine.held_presses(), 0);
}
