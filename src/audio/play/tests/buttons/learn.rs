use super::*;
use mix::MainFader;

fn cc(writer: &mut midi::Writer, cc: u8, values: &[u8]) {
    for &value in values {
        writer.capture(Instant::now(), &[0xbf, cc, value]);
    }
}

#[test]
fn learn_requires_a_fresh_press_and_keeps_notes_and_pedal_live() {
    let args: Vec<_> = "keys foot --controller 2 --vst3 piano --scene 1 --scene 1"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    for cmd in [
        "learn scene",
        "learn scene 0",
        "learn scene 3",
        "learn scene next 3",
    ] {
        assert!(mixer.command(&mut options, cmd).is_err(), "{cmd}");
    }
    cc(&mut rack.inputs[1], 80, &[127]); // already down when armed
    mixer.command(&mut options, "learn scene next").unwrap();
    assert!(mixer.command(&mut options, "learn 1").is_err());
    assert!(mixer.command(&mut options, "learn scene 1").is_err());
    rack.block(
        0,
        &[[0x9f, 60, 90], [0xbf, 64, 127]],
        [&[on(60), Sustain(127)]],
    );
    cc(&mut rack.inputs[1], 80, &[64, 63, 0]);
    cc(&mut rack.inputs[0], 120, &[127]);
    mixer.poll(&mut options);
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    cc(&mut rack.inputs[1], 80, &[64, 0, 127]);
    assert!(mixer.command(&mut options, "learn confirm").is_err()); // no preview
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    rack.block(0, &[[0x8f, 60, 0], [0xbf, 64, 0]], [&[off(60), Sustain(0)]]);
    assert_eq!(rack.player.engine.held_presses(), 0);
    mixer.command(&mut options, "learn confirm").unwrap();
    cc(&mut rack.inputs[1], 80, &[64, 100, 127, 63]);
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    cc(&mut rack.inputs[1], 80, &[127, 0]);
    mixer.poll(&mut options);
    rack.check(16, [&[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(1));
}

#[test]
fn replacing_an_existing_button_needs_explicit_review_and_swallows_the_press() {
    let args: Vec<_> = "keys --vst3 piano --scene 1 --scene 1 --scene 1 --scene-cc 1 16 80 next"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let initial = options.mix.clone();
    mixer.command(&mut options, "learn scene 3").unwrap();
    cc(&mut rack.inputs[0], 80, &[127, 0, 127]);
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    assert_eq!(options.mix, initial);
    mixer.command(&mut options, "learn cancel").unwrap();
    cc(&mut rack.inputs[0], 80, &[100, 0]);
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    assert_eq!(options.mix, initial);

    mixer.command(&mut options, "learn scene 3").unwrap();
    cc(&mut rack.inputs[0], 80, &[127]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn replace").unwrap();
    assert_eq!(options.mix.scene_sources().count(), 1);
    cc(&mut rack.inputs[0], 80, &[64, 0]);
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    cc(&mut rack.inputs[0], 80, &[64, 0]);
    mixer.poll(&mut options);
    rack.check(16, [&[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(2));

    mixer.command(&mut options, "learn scene previous").unwrap();
    cc(&mut rack.inputs[0], 81, &[127, 0]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn confirm").unwrap();
    cc(&mut rack.inputs[0], 81, &[127, 0]);
    mixer.poll(&mut options);
    rack.check(16, [&[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(1));
}

#[test]
fn replacing_linked_faders_keeps_levels_and_other_controls_and_recycles_the_reader() {
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 16 21 -24 0 \
        --vst3 pad --main-fader 1 16 21 0 -24 --vst3 bass --main-fader 1 16 22 -24 0 \
        --scene 1,2,3 --scene 1"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    let initial = options.mix.clone();
    let original = options
        .layers
        .iter()
        .map(|s| s.main_fader)
        .collect::<Vec<_>>();
    mixer.command(&mut options, "learn scene next").unwrap();
    cc(&mut rack.inputs[0], 21, &[0, 127, 0, 127]);
    mixer.poll(&mut options);
    assert_eq!(options.mix, initial);
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    mixer.command(&mut options, "learn cancel").unwrap();
    assert!(
        options
            .layers
            .iter()
            .map(|s| s.main_fader)
            .eq(original.iter().copied())
    );

    mixer.command(&mut options, "learn scene next").unwrap();
    cc(&mut rack.inputs[0], 21, &[0, 127, 0]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn replace").unwrap();
    assert_eq!(options.layers[0].main_fader, MainFader::Off);
    assert_eq!(options.layers[1].main_fader, MainFader::Off);
    assert_eq!(options.layers[2].main_fader, original[2]);
    let mut expected = initial;
    expected.set_buttons(vec![
        mix::SceneButton::parse(0, "16", "21", "next").unwrap(),
    ]);
    assert_eq!(options.mix, expected);
    // All three fader slots must remain available after the conversion.
    for (command, number) in [("learn 1", 23), ("learn 2", 24)] {
        mixer.command(&mut options, command).unwrap();
        cc(&mut rack.inputs[0], number, &[0]);
        mixer.poll(&mut options);
        mixer.command(&mut options, "learn confirm").unwrap();
    }
    cc(&mut rack.inputs[0], 21, &[127, 0]);
    mixer.poll(&mut options);
    rack.check(16, [&[], &[], &[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(1));
}

#[test]
fn a_second_button_switch_cancels_the_draft_and_preserves_the_first_mapping() {
    let args: Vec<_> = "keys --vst3 piano --scene 1 --scene 1 --scene-cc 1 16 80 previous \
        --scene-cc 1 16 81 next"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    mixer.command(&mut options, "learn scene 2").unwrap();
    cc(&mut rack.inputs[0], 80, &[127]);
    mixer.poll(&mut options);
    cc(&mut rack.inputs[0], 81, &[64, 0]);
    mixer.poll(&mut options);
    rack.check(16, [&[]]);
    mixer.poll(&mut options);
    assert!(mixer.command(&mut options, "learn replace").is_err());
    assert_eq!(rack.player.engine.scene(), Some(1));
    cc(&mut rack.inputs[0], 80, &[127, 0, 127]);
    mixer.poll(&mut options);
    rack.check(16, [&[]]);
    mixer.poll(&mut options);
    assert_eq!(rack.player.engine.scene(), Some(0));
}

#[test]
fn losing_the_candidate_before_or_after_preview_preserves_the_old_assignment() {
    let args: Vec<_> = "keys foot --vst3 piano --scene 1 --scene 1 --scene-cc 2 16 80 next"
        .split_whitespace()
        .map(String::from)
        .collect();
    for preview in [false, true] {
        let (mut options, mut rack, mut mixer) = setup(&args);
        let initial = options.mix.clone();
        mixer.command(&mut options, "learn scene previous").unwrap();
        cc(&mut rack.inputs[1], 80, &[127]);
        if preview {
            mixer.poll(&mut options);
        }
        rack.player.keyboards[1].reader.stop();
        if !preview {
            mixer.poll(&mut options);
        }
        assert!(mixer.command(&mut options, "learn replace").is_err());
        assert_eq!(options.mix, initial);
        mixer.command(&mut options, "learn scene next").unwrap();
        cc(&mut rack.inputs[0], 80, &[127, 0]);
        mixer.poll(&mut options);
        mixer.command(&mut options, "learn confirm").unwrap();
        assert_eq!(options.mix.scene_sources().count(), 2);
    }
}

#[test]
fn learning_on_a_spare_input_cannot_leave_a_gap_after_moving_a_fader() {
    let args: Vec<_> = "keys surface foot --controller 3 --vst3 piano --main-fader 2 16 21 -24 0 \
        --scene 1 --scene 1"
        .split_whitespace()
        .map(String::from)
        .collect();
    let (mut options, mut rack, mut mixer) = setup(&args);
    mixer.command(&mut options, "learn 1").unwrap();
    cc(&mut rack.inputs[0], 22, &[0]);
    mixer.poll(&mut options);
    mixer.command(&mut options, "learn confirm").unwrap();
    mixer.command(&mut options, "learn scene next").unwrap();
    cc(&mut rack.inputs[2], 80, &[127, 0]);
    mixer.poll(&mut options);
    assert!(mixer.command(&mut options, "learn confirm").is_err());
    mixer.command(&mut options, "learn cancel").unwrap();
    cc(&mut rack.inputs[2], 80, &[127]);
    mixer.poll(&mut options);
    assert!(!mixer.switching());
    assert_eq!(options.mix.scene_sources().count(), 0);
}
