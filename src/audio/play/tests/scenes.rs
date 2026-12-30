use super::*;
use Message::{NoteOff, NoteOn, Sustain};

fn on(key: u8) -> Message {
    NoteOn { key, velocity: 90 }
}

fn off(key: u8) -> Message {
    NoteOff { key, velocity: 0 }
}

#[test]
fn held_keys_and_pedal_keep_their_destinations_across_a_scene_boundary() {
    for entry in ["immediate", "next"] {
        let args: Vec<_> = format!(
            "keys upper --vst3 piano --vst3 organ --pedal-entry {entry} \
            --vst3 bass --input 2 --pedal 1 --scene 1,3 --scene 2,3"
        )
        .split_whitespace()
        .map(String::from)
        .collect();
        let mut options = options::Options::parse(&args).unwrap();
        let mut rack = SimulatedRack::from_options(&mut options, 2);
        let mut mixer = mix::Controller::attach(&mut rack.player);
        let at = Instant::now() - Duration::from_secs(1);
        rack.player.controls.transpose.store(2, Ordering::Release);
        rack.inputs[0].capture(at, &[0xb0, 64, 100]);
        rack.inputs[0].capture(at, &[0x90, 60, 90]);
        rack.inputs[1].capture(at, &[0x90, 48, 90]);
        rack.check(1, [&[Sustain(100), on(62)], &[], &[Sustain(100), on(50)]]);
        mixer.command(&mut options, "scene 2").unwrap();
        mixer.poll(&mut options);
        assert!(mixer.switching());
        assert_eq!(rack.player.engine.scene(), Some(0));
        assert_eq!(rack.player.engine.transpose(), 2);
        // The repeat lands at offset zero. Neither the held piano attack
        // nor the shared bass should be retriggered.
        rack.inputs[0].capture(at, &[0x90, 60, 90]);
        let organ = if entry == "immediate" {
            vec![Sustain(100), on(60)]
        } else {
            vec![on(60)]
        };
        rack.check(1, [&[], &organ, &[]]);
        assert_eq!(rack.player.engine.scene(), Some(1));
        assert_eq!(rack.player.engine.transpose(), 0);
        assert_eq!(rack.player.engine.held_presses(), 3);
        mixer.poll(&mut options);
        assert!(!mixer.switching());
        rack.inputs[0].capture(at, &[0x80, 60, 0]);
        rack.inputs[1].capture(at, &[0x80, 48, 0]);
        rack.check(1, [&[off(62)], &[], &[off(50)]]);
        rack.inputs[0].capture(at, &[0x80, 60, 0]);
        rack.inputs[0].capture(at, &[0xb0, 64, 0]);
        let organ = if entry == "immediate" {
            vec![off(60), Sustain(0)]
        } else {
            vec![off(60)]
        };
        rack.check(1, [&[Sustain(0)], &organ, &[Sustain(0)]]);
        assert_eq!(rack.player.engine.held_presses(), 0);
        rack.inputs[0].capture(at, &[0xb0, 64, 127]);
        rack.check(1, [&[], &[Sustain(127)], &[Sustain(127)]]);
    }
}

#[test]
fn failed_selection_preserves_learn_and_transpose_and_partial_selection_cancels_both() {
    let args: Vec<_> = "keys upper --vst3 piano --vst3 organ --vst3 bass --input 2 \
        --scene 1 --scene 2 --scene 2,3 --scene 3 \
        --scene-setting 1 remember-transpose on --scene-setting 2 start -3 \
        --scene-setting 4 start +4"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    rack.block(5, &[], [&[], &[], &[]]);
    for command in [
        "scene",
        "scenes 1",
        "scene 0",
        "scene 5",
        "scene -1",
        "scene 2 3",
        "scene 1 start 49",
        "scene 2 remember-main 0",
        "scene 1 remember-transpose on extra",
    ] {
        assert!(mixer.command(&mut options, command).is_err());
    }
    mixer.command(&mut options, "learn 1").unwrap();
    rack.inputs[0].capture(Instant::now(), &[0xb0, 21, 55]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "scene 1").unwrap();
    assert!(!mixer.switching());
    mixer.command(&mut options, "scene 2").unwrap();
    // The requested worker fails after the request but before the boundary.
    let Sound::Plugin(Some(remote)) = &rack.player.instruments[1].sound else {
        unreachable!()
    };
    remote.stop();
    rack.inputs[0].capture(Instant::now(), &[0x90, 60, 90]);
    rack.player.block(Instant::now(), 8).unwrap();
    assert_eq!(worker_block(&mut rack.workers[0], 1, 0.0).1, [on(65)]);
    assert!(worker_block(&mut rack.workers[2], 1, 0.0).1.is_empty());
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(0));
    assert_eq!(rack.player.engine.statistics().rejected_scenes, 1);
    assert_eq!(rack.player.engine.transpose(), 5);
    mixer.command(&mut options, "learn confirm").unwrap();

    mixer.command(&mut options, "learn 3").unwrap();
    rack.inputs[0].capture(Instant::now(), &[0xb0, 22, 55]);
    mixer.command(&mut options, "scene 3").unwrap();
    rack.inputs[0].capture(Instant::now(), &[0x80, 60, 0]);
    rack.inputs[1].capture(Instant::now(), &[0x90, 60, 90]);
    rack.player.block(Instant::now(), 8).unwrap();
    assert_eq!(worker_block(&mut rack.workers[0], 1, 0.0).1, [off(65)]);
    assert_eq!(worker_block(&mut rack.workers[2], 1, 0.0).1, [on(60)]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(2));
    assert_eq!(rack.player.engine.transpose(), 0);
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    assert_eq!(options.layers[2].main_fader, mix::MainFader::Off);

    mixer.command(&mut options, "scene 4").unwrap();
    rack.player.keyboards[1].reader.stop();
    rack.player.block(Instant::now(), 8).unwrap();
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(2));
    assert_eq!(rack.player.engine.statistics().rejected_scenes, 2);
    assert_eq!(rack.player.engine.transpose(), 0);
    mixer.command(&mut options, "scene 1").unwrap();
    rack.player.block(Instant::now(), 8).unwrap();
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.transpose(), 5);
}

#[test]
fn recall_ramps_shared_main_rearms_pickup_and_leaves_tails_and_monitor_alone() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 1 21 -24 0 \
        --vst3 pad --main-fader 1 1 21 -24 0 --scene 1,2 --scene 2 \
        --pair 1 main --pair 2 monitor"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 4);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    let amp = |db: f32| 0.125 * 10.0_f32.powf(db / 20.0);
    let monitor = [amp(-18.0); 2];
    // Keep both workers producing audio even when the piano is a tail.
    let mut render =
        |mixer: &mut mix::Controller, options: &mut options::Options<'_>, sweep: &[u8]| {
            for &position in sweep {
                rack.inputs[0].capture(Instant::now(), &[0xb0, 21, position]);
            }
            mixer.poll(options);
            rack.player.block(Instant::now(), 8).unwrap();
            for (i, worker) in rack.workers.iter_mut().enumerate() {
                worker
                    .step(|_, _, audio| {
                        let mut frame = [0.0; 2];
                        frame[i] = 0.125;
                        audio.fill(frame);
                        Ok(())
                    })
                    .unwrap();
            }
            mixer.poll(options);
            (
                rack.player.feeds[0].samples.clone(),
                rack.player.feeds[1].samples.clone(),
            )
        };
    render(&mut mixer, &mut options, &[]);
    let (main, _) = render(&mut mixer, &mut options, &[100, 30, 0]);
    assert_eq!(main[7], [amp(-24.0); 2]);
    // An accepted edit in the same interval belongs to the outgoing scene.
    mixer.command(&mut options, "send 2 main -12").unwrap();
    mixer.command(&mut options, "scene 2").unwrap();
    let (main, phones) = render(&mut mixer, &mut options, &[127]);
    assert!(main.windows(2).all(|pair| pair[0][1] < pair[1][1]));
    assert_eq!(main[7], [amp(-24.0), amp(-18.0)]);
    assert_eq!(phones, [monitor; 8]);
    // Ignore the queued sweep and wait for the recalled marker (32).
    let (main, _) = render(&mut mixer, &mut options, &[110, 60]);
    assert_eq!(main[7], [amp(-24.0), amp(-18.0)]);
    let (main, _) = render(&mut mixer, &mut options, &[25, 0, 127]);
    assert_eq!(main[7], [amp(-24.0), amp(0.0)]);
    mixer.command(&mut options, "send 2 main mute").unwrap();
    mixer.command(&mut options, "scene 1").unwrap();
    let (main, phones) = render(&mut mixer, &mut options, &[]);
    assert_eq!(main[7], [amp(-24.0), amp(-12.0)]);
    assert_eq!(phones, [monitor; 8]);
    mixer.command(&mut options, "scene 2").unwrap();
    let (main, _) = render(&mut mixer, &mut options, &[]);
    assert_eq!(main[7], [amp(-24.0), 0.0]);
}

#[test]
fn unavailable_request_on_first_block_keeps_the_opening_scene() {
    let args: Vec<_> = "keys --vst3 piano --vst3 pad --scene 1 --scene 2"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    rack.player.instruments[1].sound = Sound::Plugin(None);
    rack.player.controls.transpose.store(-2, Ordering::Release);
    mixer.command(&mut options, "scene 2").unwrap();
    rack.inputs[0].capture(Instant::now(), &[0x90, 60, 90]);
    rack.player.block(Instant::now(), 8).unwrap();
    mixer.poll(&mut options);
    assert_eq!(worker_block(&mut rack.workers[0], 1, 0.0).1, [on(58)]);
    assert_eq!(rack.player.engine.scene(), Some(0));
    assert!(!mixer.switching());
    mixer.command(&mut options, "scene 1").unwrap();
    assert!(!mixer.switching());
}

#[test]
fn transpose_recall_uses_the_departing_shift_and_keeps_layer_modes_and_releases() {
    let args: Vec<_> = "keys --vst3 piano --vst3 organ --layer-transpose off \
        --vst3 pad --layer-transpose -12 --start-transpose +3 \
        --scene-setting 1 remember-transpose on --scene 1,2,3 --scene 1,2,3 \
        --scene-setting 2 start -2"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    let at = Instant::now() - Duration::from_secs(1);
    rack.inputs[0].capture(at, &[0x90, 60, 90]);
    rack.check(1, [&[on(63)], &[on(60)], &[on(48)]]);
    // A live command immediately before the switch still belongs to scene 1.
    rack.player.controls.transpose.store(5, Ordering::Release);
    mixer.command(&mut options, "scene 2").unwrap();
    rack.inputs[0].capture(at, &[0x90, 60, 90]);
    rack.check(1, [&[on(58)], &[on(60)], &[on(48)]]);
    mixer.poll(&mut options);
    rack.player.controls.transpose.store(7, Ordering::Release);
    mixer.command(&mut options, "scene 2 start 0").unwrap();
    mixer.command(&mut options, "scene 2").unwrap();
    rack.check(1, [&[], &[], &[]]);
    assert_eq!(rack.player.engine.transpose(), 7);
    mixer.command(&mut options, "scene 1").unwrap();
    rack.inputs[0].capture(at, &[0x80, 60, 0]);
    rack.inputs[0].capture(at, &[0x90, 60, 90]);
    rack.check(
        1,
        [&[off(63), on(65)], &[off(60), on(60)], &[off(48), on(48)]],
    );
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.transpose(), 5);
    mixer.command(&mut options, "scene 2").unwrap();
    rack.inputs[0].capture(at, &[0x80, 60, 0]);
    rack.inputs[0].capture(at, &[0x80, 60, 0]);
    rack.check(
        1,
        [
            &[off(58), off(65)],
            &[off(60), off(60)],
            &[off(48), off(48)],
        ],
    );
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.held_presses(), 0);
    assert_eq!(rack.player.engine.transpose(), 0); // fixed zero overrides global +3
    mixer
        .command(&mut options, "scene 1 remember-transpose off")
        .unwrap();
    mixer
        .command(&mut options, "scene 1 remember-transpose on")
        .unwrap();
    mixer.command(&mut options, "scene 1").unwrap();
    rack.check(1, [&[], &[], &[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.transpose(), 3);
}

#[test]
fn main_recall_off_restores_saved_gain_and_pickup_only_on_actual_entry() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 1 21 -24 0 \
        --scene 1 --scene 1 --scene-setting 1 remember-main off \
        --pair 1 main --pair 2 monitor"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 4);
    let mut mixer = mix::Controller::attach(&mut rack.player);
    let amp = |db: f32| 0.125 * 10.0_f32.powf(db / 20.0);
    let mut render = |command: &str, positions: &[u8], expected: f32| {
        if !command.is_empty() {
            mixer.command(&mut options, command).unwrap();
        }
        for &position in positions {
            rack.inputs[0].capture(Instant::now(), &[0xb0, 21, position]);
        }
        mixer.poll(&mut options);
        rack.player.block(Instant::now(), 8).unwrap();
        worker_block(&mut rack.workers[0], 1, 0.125);
        mixer.poll(&mut options);
        assert_eq!(rack.player.feeds[0].samples[7], [expected; 2], "{command}");
        if rack.player.engine.sample() > 8 {
            assert_eq!(rack.player.feeds[1].samples, [[amp(-18.0); 2]; 8]);
        }
    };
    render("", &[], 0.0);
    render("", &[50, 20, 0], amp(-24.0));
    render("send 1 main mute", &[], 0.0);
    render("scene 1", &[], 0.0);
    render("scene 2", &[], amp(-18.0));
    render("send 1 main -6", &[], amp(-6.0));
    render("scene 1", &[127], amp(-18.0));
    render("", &[90, 70], amp(-18.0));
    render("", &[30, 0], amp(-24.0));
    render("scene 2", &[], amp(-6.0));
    render("scene 1", &[], amp(-18.0));
    render("scene 2 remember-main off", &[], amp(-18.0));
    render("scene 2", &[], amp(-18.0));
}
