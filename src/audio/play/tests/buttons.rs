mod learn;
mod panic;

use super::*;
use Message::{NoteOff, NoteOn, Sustain};

fn setup<'a>(args: &'a [String]) -> (options::Options<'a>, SimulatedRack, mix::Controller) {
    let mut options = options::Options::parse(args).unwrap();
    let mut rack = SimulatedRack::from_options(&mut options, 2);
    let mixer = mix::Controller::attach(&mut rack.player);
    (options, rack, mixer)
}

fn on(key: u8) -> Message {
    NoteOn { key, velocity: 90 }
}

fn off(key: u8) -> Message {
    NoteOff { key, velocity: 0 }
}

#[test]
fn two_next_presses_keep_chord_pedal_and_shared_bass_releases_in_order() {
    let args: Vec<_> = "keys foot --vst3 piano --keys 60 127 --vst3 organ --keys 60 127 \
        --vst3 bass --keys 0 59 --pedal off --scene 1,3 --scene 2,3 --scene 3 \
        --scene-setting 2 start -2 --scene-cc 2 16 80 next --scene-cc 2 16 81 previous \
        --scene-cc 1 1 82 1"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let at = Instant::now() - Duration::from_secs(1);
    for cc in [[0xb0, 80, 127], [0xbf, 81, 127], [0xbf, 80, 63]] {
        rack.inputs[1].capture(at, &cc);
    }
    rack.inputs[0].capture(at, &[0xbf, 80, 127]); // wrong input
    mixer.poll(&mut options);
    assert!(!mixer.switching()); // Previous at the start stays put.
    for key in [48, 60, 64] {
        rack.inputs[0].capture(at, &[0x90, key, 90]);
    }
    rack.inputs[0].capture(at, &[0xb0, 64, 127]);
    rack.check(1, [&[on(60), on(64), Sustain(127)], &[], &[on(48)]]);
    mixer.command(&mut options, "learn 1").unwrap();
    rack.inputs[1].capture(at, &[0xbf, 80, 64]);
    mixer.poll(&mut options);
    assert!(mixer.switching());
    assert_eq!(rack.player.engine.scene(), Some(0));

    // One more real press while the first change is still waiting. Holding
    // either press and varying the down value must not advance again.
    for value in [127, 100, 64, 63, 0, 127, 78] {
        rack.inputs[1].capture(at, &[0xbf, 80, value]);
    }
    mixer.poll(&mut options);
    rack.inputs[0].capture(at, &[0x90, 60, 90]);
    rack.check(1, [&[], &[Sustain(127), on(58)], &[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(1));
    assert!(!mixer.switching());
    assert!(mixer.command(&mut options, "learn cancel").is_err());

    mixer.poll(&mut options);
    assert!(mixer.switching());
    for key in [60, 64, 60, 48] {
        rack.inputs[0].capture(at, &[0x80, key, 0]);
    }
    rack.inputs[0].capture(at, &[0xb0, 64, 0]);
    rack.check(
        1,
        [
            &[off(60), off(64), Sustain(0)],
            &[off(58), Sustain(0)],
            &[off(48)],
        ],
    );
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(2));
    assert_eq!(rack.player.engine.held_presses(), 0);
    // No wrap at the end. Release and press Previous, then use the
    // keyboard's direct selection button to go back to scene 1.
    for (cc, expected) in [(80, 2), (81, 1), (82, 0)] {
        let (input, status) = if cc == 82 { (0, 0xb0) } else { (1, 0xbf) };
        for value in [0, 64, 127, 0] {
            rack.inputs[input].capture(at, &[status, cc, value]);
        }
        mixer.poll(&mut options);
        rack.check(1, [&[], &[], &[]]);
        mixer.poll(&mut options);
        assert_eq!(rack.player.engine.scene(), Some(expected));
    }
}

#[test]
fn rejected_next_does_not_skip_a_scene_or_become_a_learn_candidate() {
    let args: Vec<_> = "keys --vst3 piano --vst3 offline --scene 1 --scene 2 --scene 1 \
        --scene-cc 1 1 80 next --scene-cc 1 1 81 3"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    rack.player.instruments[1].sound = Sound::Plugin(None);
    let step = |rack: &mut SimulatedRack| {
        rack.player.block(Instant::now(), 8).unwrap();
        worker_block(&mut rack.workers[0], 1, 0.0);
    };
    rack.player.controls.transpose.store(4, Ordering::Release);
    step(&mut rack);
    mixer.command(&mut options, "learn 1").unwrap();
    for value in [127, 0, 127, 0] {
        rack.inputs[0].capture(Instant::now(), &[0xb0, 80, value]);
    }
    for rejected in 1..=2 {
        mixer.poll(&mut options);
        step(&mut rack);
        mixer.poll(&mut options);
        assert_eq!(rack.player.engine.scene(), Some(0));
        assert_eq!(rack.player.engine.statistics().rejected_scenes, rejected);
        assert_eq!(rack.player.engine.transpose(), 4);
        assert!(mixer.command(&mut options, "learn confirm").is_err());
    }
    rack.inputs[0].capture(Instant::now(), &[0xb0, 21, 60]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn confirm").unwrap();
    assert!(matches!(
        options.layers[0].main_fader,
        mix::MainFader::Pickup { cc: 21, .. }
    ));
    rack.inputs[0].capture(Instant::now(), &[0xb0, 81, 127]);
    mixer.poll(&mut options);
    step(&mut rack);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(2));
}

#[test]
fn losing_the_controller_cancels_queued_and_in_flight_presses_only() {
    let args: Vec<_> = "keys foot --vst3 piano --scene 1 --scene 1 --scene-setting 2 start 7 \
        --scene-cc 2 1 80 next --scene-cc 1 1 80 next"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    rack.check(1, [&[]]);
    for value in [127, 0, 127] {
        rack.inputs[1].capture(Instant::now(), &[0xb0, 80, value]);
    }
    mixer.poll(&mut options);
    assert!(mixer.switching());
    rack.player.keyboards[1].reader.stop();
    rack.inputs[0].capture(Instant::now(), &[0x90, 60, 90]);
    rack.check(1, [&[on(60)]]);
    mixer.poll(&mut options);
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    assert_eq!(rack.player.engine.scene(), Some(0));
    rack.inputs[0].capture(Instant::now(), &[0xb0, 80, 127]);
    mixer.poll(&mut options);
    rack.inputs[0].capture(Instant::now(), &[0x80, 60, 0]);
    rack.inputs[0].capture(Instant::now(), &[0x90, 60, 90]);
    rack.check(1, [&[off(60), on(67)]]);
    assert_eq!(rack.player.engine.scene(), Some(1));
}

#[test]
fn learn_preserves_the_order_of_inputs_used_only_for_scene_buttons() {
    let args: Vec<_> = "keys fader foot --vst3 piano --main-fader 2 1 21 -24 0 \
        --scene 1 --scene 1 --scene-cc 3 1 80 next"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let original = options.layers[0].main_fader;
    mixer.command(&mut options, "learn 1").unwrap();
    rack.inputs[0].capture(Instant::now(), &[0xb0, 22, 64]);
    mixer.poll(&mut options);
    // Moving off input 2 would leave a gap before the scene controller.
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    assert_eq!(options.layers[0].main_fader, original);
    mixer.command(&mut options, "learn cancel").unwrap();
    mixer.command(&mut options, "learn 1").unwrap();
    rack.inputs[1].capture(Instant::now(), &[0xb0, 22, 64]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn confirm").unwrap();
    assert!(matches!(
        options.layers[0].main_fader,
        mix::MainFader::Pickup {
            input: 1,
            cc: 22,
            ..
        }
    ));
}
