use super::*;

#[test]
fn panic_silences_both_pairs_and_a_held_button_allows_a_fresh_attack() {
    let args: Vec<_> = "keys --panic-cc 1 1 83 --pair 2 main --pair 1 monitor --master monitor -12"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = options::Options::parse(&args).unwrap();
    let (mut keys, reader) = midi::pipe();
    options.midi_controls.connect(0, &mut keys, &options.mix);
    let mut player = Player::new(
        48000,
        vec![reader],
        Controls::with_midi(&options.midi_controls),
        options.routing.bind(4).unwrap(),
    )
    .unwrap();
    let now = Instant::now();
    // Start each attack at the beginning of the 512-frame block.
    let age = Duration::from_millis(12);
    let mut out = [0.0f32; 2048];
    for bytes in [
        [0x90, 60, 127],
        [0x90, 64, 127],
        [0xb0, 64, 127],
        [0x80, 60, 0],
    ] {
        keys.capture(now - age, &bytes);
    }
    player.render(&mut out, now);
    assert!(peak(&out) > 0.0);
    keys.capture(now, &[0xb0, 83, 64]);
    player.render(&mut out, now);
    assert_eq!(peak(&out), 0.0);
    let later = now + Duration::from_millis(20);
    keys.capture(later - age, &[0x90, 69, 127]);
    keys.capture(later, &[0xb0, 83, 127]);
    player.render(&mut out, later);
    assert!(peak(&out) > 0.0);
    let gain = 10f32.powf(-12.0 / 20.0);
    for &[monitor, right, main, other] in out.as_chunks::<4>().0 {
        assert_eq!(monitor, right);
        assert_eq!(main, other);
        assert!((monitor - main * gain).abs() < 0.00001);
    }
    keys.capture(later, &[0xb0, 83, 63]);
    keys.capture(later, &[0xb0, 83, 64]);
    player.render(&mut out, later);
    assert_eq!(peak(&out), 0.0);
    assert!(!player.controls.failed.load(Ordering::Acquire));
}

#[test]
fn panic_bypasses_full_queues_and_an_offline_worker_without_a_control_poll() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 1 21 -24 0 --vst3 offline \
        --scene 1,2 --scene 1 --scene-cc 1 1 80 next --panic-cc 1 1 83"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    rack.player.instruments[1].sound = Sound::Plugin(None);
    let now = Instant::now();
    rack.inputs[0].capture(now, &[0x90, 60, 90]);
    rack.player.block(now, 8).unwrap();
    let (before, notes) = worker_block(&mut rack.workers[0], 1, 0.2);
    assert_eq!(notes, [on(60)]);
    // Fill the note queue exactly. Overflow would disconnect this keyboard.
    for _ in 0..midi::CAPACITY {
        for bytes in [
            [0x90, 61, 90],
            [0xb0, 21, 60],
            [0xb0, 80, 0],
            [0xb0, 80, 127],
        ] {
            rack.inputs[0].capture(now, &bytes);
        }
    }
    for _ in 0..32 {
        mixer.command(&mut options, "master main -3").unwrap();
    }
    assert!(mixer.command(&mut options, "master main -4").is_err());
    rack.inputs[0].capture(now, &[0xb0, 83, 127]);
    rack.player.block(now, 8).unwrap();
    let (after, notes) = worker_block(&mut rack.workers[0], 1, 0.0);
    assert!(notes.is_empty());
    assert!(after.generation > before.generation);
    assert_eq!(rack.player.engine.held_presses(), 0);
    assert!(!rack.player.engine.is_enabled(1));
    assert_eq!(rack.player.feeds[0].samples, [[0.0; 2]; 8]);
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    let later = now + Duration::from_millis(5);
    rack.inputs[0].capture(later, &[0x90, 62, 90]);
    rack.player.block(later, 8).unwrap();
    assert_eq!(worker_block(&mut rack.workers[0], 1, 0.0).1, [on(62)]);
}

#[test]
fn panic_cancels_pending_and_queued_switches_and_clears_current_and_retiring_voices() {
    let args: Vec<_> = "keys foot --vst3 piano --vst3 organ --scene 1 --scene 2 \
        --scene-setting 2 start -2 --scene-cc 2 1 80 previous --panic-cc 2 1 83"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let at = Instant::now();
    for bytes in [[0x90, 60, 90], [0x90, 64, 90], [0xb0, 64, 127]] {
        rack.inputs[0].capture(at, &bytes);
    }
    rack.check(1, [&[on(60), on(64), Sustain(127)], &[]]);
    mixer.command(&mut options, "scene 2").unwrap();
    rack.inputs[0].capture(at, &[0x90, 67, 90]);
    rack.check(1, [&[], &[Sustain(127), on(65)]]);
    mixer.poll(&mut options);
    rack.player.controls.transpose.store(5, Ordering::Release);
    let press = |input: &mut midi::Writer| {
        input.capture(at, &[0xb0, 80, 64]);
        input.capture(at, &[0xb0, 80, 0]);
    };
    press(&mut rack.inputs[1]);
    mixer.poll(&mut options);
    assert!(mixer.switching());
    press(&mut rack.inputs[1]);
    rack.inputs[1].capture(at, &[0xb0, 83, 127]);
    rack.check(1, [&[], &[]]);
    mixer.poll(&mut options);
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    assert_eq!(rack.player.engine.scene(), Some(1));
    assert_eq!(rack.player.engine.transpose(), 5);
    assert_eq!(rack.player.engine.held_presses(), 0);
    for key in [60, 64, 67] {
        rack.inputs[0].capture(Instant::now(), &[0x80, key, 0]);
    }
    rack.inputs[0].capture(Instant::now(), &[0x90, 61, 90]);
    rack.check(1, [&[], &[on(66)]]);
    // A console switch typed before Panic can still be waiting behind
    // the original scene reply. It must not change the next block either.
    mixer.command_at(&mut options, "scene 1", 0).unwrap();
    rack.check(1, [&[], &[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(1));
    press(&mut rack.inputs[1]);
    mixer.poll(&mut options);
    rack.check(1, [&[], &[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(0));
}

#[test]
fn existing_panic_stays_live_while_arming_and_reviewing_another_button() {
    let args: Vec<_> = "keys foot --vst3 piano --panic-cc 1 16 83 --panic-cc 2 16 83"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    mixer.command(&mut options, "learn panic").unwrap();
    rack.block(
        0,
        &[[0x9f, 60, 90], [0xbf, 64, 127]],
        [&[on(60), Sustain(127)]],
    );
    rack.inputs[1].capture(Instant::now(), &[0xbf, 83, 127]);
    rack.check(16, [&[]]);
    mixer.poll(&mut options);
    assert!(mixer.command(&mut options, "learn replace").is_err());
    assert_eq!(rack.player.engine.held_presses(), 0);

    rack.block(0, &[[0x9f, 61, 90], [0xbf, 84, 64]], [&[on(61)]]);
    mixer.poll(&mut options);
    rack.inputs[0].capture(Instant::now(), &[0xbf, 83, 127]);
    rack.check(16, [&[]]);
    assert_eq!(rack.player.engine.held_presses(), 0);
    mixer.command(&mut options, "learn confirm").unwrap();
    assert_eq!(options.mix.panic_sources().count(), 3);
    rack.block(0, &[[0x9f, 62, 90], [0xbf, 84, 127]], [&[on(62)]]);
    rack.block(0, &[[0xbf, 84, 63], [0xbf, 84, 64]], [&[]]);
    assert_eq!(rack.player.engine.held_presses(), 0);
}

#[test]
fn converting_a_scene_button_or_linked_faders_requires_explicit_replacement() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 16 21 -24 0 \
        --vst3 pad --main-fader 1 16 21 0 -24 --scene 1 --scene 2 --scene-cc 1 16 80 next"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    for cc in [80, 21] {
        let original = options.mix.clone();
        for command in ["learn cancel", "learn replace"] {
            mixer.command(&mut options, "learn panic").unwrap();
            rack.block(0, &[[0xbf, cc, 0], [0xbf, cc, 64]], [&[], &[]]);
            mixer.poll(&mut options);
            assert!(!mixer.switching());
            assert!(mixer.command(&mut options, "learn confirm").is_err());
            assert_eq!(options.mix, original);
            mixer.command(&mut options, command).unwrap();
        }
        rack.block(0, &[[0x9f, 60, 90], [0xbf, cc, 127]], [&[on(60)], &[]]);
        rack.block(0, &[[0xbf, cc, 0], [0xbf, cc, 127]], [&[], &[]]);
        assert_eq!(rack.player.engine.held_presses(), 0);
    }
    assert_eq!(options.mix.scene_sources().count(), 0);
    assert_eq!(options.mix.panic_sources().count(), 2);
    assert!(
        options
            .layers
            .iter()
            .all(|l| l.main_fader == mix::MainFader::Off)
    );
}
