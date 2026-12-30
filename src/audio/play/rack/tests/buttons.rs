use super::*;
use serde_json::json;

#[test]
fn saved_buttons_keep_a_dedicated_input_and_can_be_replaced_or_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("buttons.rindra");
    let args: Vec<_> = "keys foot --vst3 piano --scene 1 --scene 1 --scene-setting 2 start +3 \
        --scene-cc 2 16 119 next --scene-cc 2 16 0 previous --scene-cc 1 1 81 2"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = Options::parse(&args).unwrap();
    options.layers[0].plugin = fixture().plugin;
    save(&path, &options.layers, &options.mix).unwrap();
    let mut open = vec!["keys".into(), "--rack".into(), path.display().to_string()];
    assert!(Options::parse(&open).is_err());
    open.insert(1, "foot".into());
    let saved = Options::parse(&open).unwrap();
    assert_eq!(saved.mix, options.mix);
    assert_eq!(schema(&saved.mix), 10);
    open.remove(1);
    open.push("--scene-cc".into());
    open.push("off".into());
    let cleared = Options::parse(&open).unwrap();
    assert_eq!(schema(&cleared.mix), WITH_SETTINGS);
    assert_eq!(cleared.mix.scene_sources().count(), 0);
    open.pop();
    open.extend(["1", "1", "22", "2"].map(String::from));
    let replaced = Options::parse(&open).unwrap();
    assert_eq!(replaced.mix.scene_sources().count(), 1);
    assert_eq!(replaced.mix.scene_sources().next().unwrap().cc, 22);
    open.extend(["--scene", "1"].map(String::from));
    assert!(Options::parse(&open).is_err()); // target 2 no longer exists
    assert_eq!(load(&path).unwrap().1, options.mix);
}

#[test]
fn reject_bad_button_sources_collisions_targets_and_schema_even_with_valid_checksums() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("buttons.rindra");
    let args: Vec<_> = "keys --vst3 piano --main-fader 1 1 21 -24 0 --scene 1 --scene 1 \
        --scene-cc 1 1 80 next"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = Options::parse(&args).unwrap();
    options.layers[0].plugin = fixture().plugin;
    save(&path, &options.layers, &options.mix).unwrap();
    rewrite(&path, WITH_SCENES, |_| {});
    assert!(load(&path).is_err());
    let button = json!({"source":{"input":0, "channel":1, "cc":80}, "action":"next"});
    for bad in [
        json!([]),
        json!([button, button]),
        json!([{"source":button["source"],"action":{"select":2}}]),
        json!([{"source":button["source"],"action":"unknown"}]),
        json!([{"source":button["source"],"action":"next","down":true}]),
    ] {
        rewrite(&path, WITH_BUTTONS, |doc| doc["mix"]["scene_buttons"] = bad);
        assert!(load(&path).is_err());
    }
    for (field, value) in [
        ("input", 8),
        ("input", 2),
        ("channel", 0),
        ("channel", 17),
        ("cc", 64),
        ("cc", 120),
        ("cc", 21),
    ] {
        rewrite(&path, WITH_BUTTONS, |doc| {
            doc["mix"]["scene_buttons"] = json!([button]);
            doc["mix"]["scene_buttons"][0]["source"][field] = json!(value);
        });
        assert!(load(&path).is_err());
    }
    rewrite(&path, WITH_BUTTONS, |doc| {
        doc["mix"]["scene_buttons"] = json!([button])
    });
    assert_eq!(load(&path).unwrap().1, options.mix);
}

#[test]
fn save_during_button_review_keeps_the_old_snapshot_then_reopens_on_the_dedicated_input() {
    use crate::audio::play::{Player, mix::Controller};
    use std::time::Instant;

    let dir = tempfile::tempdir().unwrap();
    let before = dir.path().join("before.rindra");
    let after = dir.path().join("after.rindra");
    let args: Vec<_> = "keys foot --controller 2 --vst3 piano --scene 1 --scene 1"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = Options::parse(&args).unwrap();
    options.layers[0].plugin = fixture().plugin;
    let (_keyboard, keys) = crate::midi::pipe();
    let (mut foot, reader) = crate::midi::pipe();
    options.midi_controls.connect(1, &mut foot, &options.mix);
    let mut player = Player::new(
        48000,
        vec![keys, reader],
        Arc::default(),
        options.routing.bind(2).unwrap(),
    )
    .unwrap();
    let mut mixer = Controller::attach(&mut player);
    mixer.command(&mut options, "learn scene 2").unwrap();
    foot.capture(Instant::now(), &[0xbf, 80, 127]);
    mixer.poll(&mut options);
    let mut writer = Writer::default();
    writer.start(before.clone(), &options.layers, &options.mix);
    mixer.command(&mut options, "learn confirm").unwrap();
    // Accepting an older save must not overwrite the newer mapping.
    options.mix.accept_saved_levels(writer.finish().unwrap());
    save(&after, &options.layers, &options.mix).unwrap();
    let mut open = vec!["keys".into(), "--rack".into(), before.display().to_string()];
    let first = Options::parse(&open).unwrap();
    assert_eq!(schema(&first.mix), WITH_SCENES);
    assert_eq!(first.mix.scene_sources().count(), 0);
    open[2] = after.display().to_string();
    assert!(Options::parse(&open).is_err());
    open.insert(1, "foot".into());
    let mut reopened = Options::parse(&open).unwrap();
    assert_eq!(schema(&reopened.mix), WITH_BUTTONS);
    assert_eq!(reopened.mix, options.mix);

    // Opening a rack forgets the old down state. The very first down works.
    let (_keyboard, keys) = crate::midi::pipe();
    let (mut foot, reader) = crate::midi::pipe();
    reopened.midi_controls.connect(1, &mut foot, &reopened.mix);
    let mut player = Player::new(
        48000,
        vec![keys, reader],
        Arc::default(),
        reopened.routing.bind(2).unwrap(),
    )
    .unwrap();
    let mut mixer = Controller::attach(&mut player);
    foot.capture(Instant::now(), &[0xbf, 80, 64]);
    mixer.poll(&mut reopened);
    player.block(Instant::now(), 8).unwrap();
    mixer.poll(&mut reopened);
    assert_eq!(player.engine.scene(), Some(1));
}

#[test]
fn learned_panic_keeps_its_input_and_reopens_released_independently_of_scene_buttons() {
    use crate::audio::play::{Controls, Player, mix::Controller};
    use std::time::Instant;

    let dir = tempfile::tempdir().unwrap();
    let before = dir.path().join("before.rindra");
    let after = dir.path().join("after.rindra");
    let args: Vec<_> = "keys foot --controller 2 --vst3 piano --scene-cc 1 1 80 next"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = Options::parse(&args).unwrap();
    options.layers[0].plugin = fixture().plugin;
    let (_keys, keys) = crate::midi::pipe();
    let (mut foot, reader) = crate::midi::pipe();
    options.midi_controls.connect(1, &mut foot, &options.mix);
    let mut player = Player::new(
        48000,
        vec![keys, reader],
        Controls::with_midi(&options.midi_controls),
        options.routing.bind(2).unwrap(),
    )
    .unwrap();
    let mut mixer = Controller::attach(&mut player);
    mixer.command(&mut options, "learn panic").unwrap();
    foot.capture(Instant::now(), &[0xbf, 83, 127]);
    mixer.poll(&mut options);
    save(&before, &options.layers, &options.mix).unwrap();
    mixer.command(&mut options, "learn confirm").unwrap();
    save(&after, &options.layers, &options.mix).unwrap();
    assert_eq!(schema(&load(&before).unwrap().1), WITH_BUTTONS);
    let mut open = vec!["keys".into(), "--rack".into(), after.display().to_string()];
    assert!(Options::parse(&open).is_err());
    open.insert(1, "foot".into());
    let mut rack = Options::parse(&open).unwrap();
    assert_eq!(schema(&rack.mix), 11);
    assert_eq!(rack.mix, options.mix);
    let (mut foot, _reader) = crate::midi::pipe();
    rack.midi_controls.connect(1, &mut foot, &rack.mix);
    foot.capture(Instant::now(), &[0xbf, 83, 64]);
    assert_eq!(rack.midi_controls.panic().generation(), 1);

    open.extend(["--scene-cc", "off"].map(String::from));
    let panic_only = Options::parse(&open).unwrap();
    assert_eq!(schema(&panic_only.mix), 11);
    assert_eq!(panic_only.mix.scene_sources().count(), 0);
    open.remove(1);
    open[3] = "--panic-cc".into();
    let cleared = Options::parse(&open).unwrap();
    assert_eq!(cleared.mix, load(&before).unwrap().1);
    open.pop();
    open.extend(["1", "1", "119"].map(String::from));
    let replaced = Options::parse(&open).unwrap();
    assert_eq!(replaced.mix.panic_sources().next().unwrap().cc, 119);
    assert_eq!(replaced.mix.scene_sources().count(), 1);
    assert_eq!(load(&after).unwrap().1, options.mix);
}

#[test]
fn reject_conflicting_or_misversioned_panic_buttons_with_valid_checksums() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("panic.rindra");
    let args: Vec<_> =
        "keys --vst3 piano --main-fader 1 1 21 -24 0 --scene-cc 1 1 80 next --panic-cc 1 1 83"
            .split_whitespace()
            .map(String::from)
            .collect();
    let mut options = Options::parse(&args).unwrap();
    options.layers[0].plugin = fixture().plugin;
    save(&path, &options.layers, &options.mix).unwrap();
    rewrite(&path, WITH_BUTTONS, |_| {});
    assert!(load(&path).is_err());
    let source = json!({"input":0, "channel":1, "cc":83});
    for bad in [
        json!([]),
        json!([source, source]),
        json!([{"input":0,"channel":1,"cc":83,"down":true}]),
        json!([{"input":0,"channel":1,"cc":64}]),
        json!([{"input":0,"channel":1,"cc":21}]),
        json!([{"input":0,"channel":1,"cc":80}]),
        json!([{"input":2,"channel":1,"cc":83}]),
    ] {
        rewrite(&path, VERSION, |doc| doc["mix"]["panic_buttons"] = bad);
        assert!(load(&path).is_err());
    }
    rewrite(&path, VERSION, |doc| {
        doc["mix"]["panic_buttons"] = json!([source])
    });
    assert_eq!(load(&path).unwrap().1, options.mix);
}
