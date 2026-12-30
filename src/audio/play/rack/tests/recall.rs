use super::*;
use crate::audio::play::{Player, mix::Controller};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::Instant;

fn player(options: &Options<'_>) -> (Player, Controller) {
    let (_input, reader) = crate::midi::pipe();
    let mut player = Player::new(
        48000,
        vec![reader],
        Arc::default(),
        options.routing.bind(2).unwrap(),
    )
    .unwrap();
    let mixer = Controller::attach(&mut player);
    (player, mixer)
}

fn switch(player: &mut Player, mixer: &mut Controller, options: &mut Options<'_>, scene: &str) {
    mixer.command(options, scene).unwrap();
    player.block(Instant::now(), 8).unwrap();
    mixer.poll(options);
    assert!(!mixer.switching());
}

fn main_level(options: &Options<'_>) -> serde_json::Value {
    serde_json::to_value(&options.mix).unwrap()["sends"][0]["level"].clone()
}

#[test]
fn verified_save_changes_the_recall_level_without_replacing_later_live_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.rindra");
    let args: Vec<_> = "keys --vst3 piano --scene 1 --scene 1 --start-transpose -2 \
        --scene-setting 1 start 3 --scene-setting 1 remember-transpose on \
        --scene-setting 2 remember-main off"
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut options = Options::parse(&args).unwrap();
    options.layers[0].plugin = fixture().plugin;
    let (mut live, mut mixer) = player(&options);
    mixer.command(&mut options, "send 1 main -12").unwrap();
    live.controls.transpose.store(5, Ordering::Release);
    switch(&mut live, &mut mixer, &mut options, "scene 2");
    assert_eq!(live.engine.transpose(), -2);
    mixer.command(&mut options, "send 1 main -8").unwrap();
    mixer.command(&mut options, "send 1 main mute").unwrap();
    live.controls.transpose.store(7, Ordering::Release);

    let mut writer = Writer::default();
    writer.start(path.clone(), &options.layers, &options.mix);
    mixer.command(&mut options, "send 1 main -4").unwrap();
    mixer.command(&mut options, "send 1 main unmute").unwrap();
    mixer.command(&mut options, "scene 2 start -6").unwrap();
    let finish_save = |writer: &mut Writer, options: &mut Options<'_>| {
        while writer.0.is_some() {
            writer.poll(&mut options.mix);
            std::thread::yield_now();
        }
    };
    finish_save(&mut writer, &mut options);
    assert_eq!(main_level(&options), json!({"db":-4.0,"muted":false}));
    assert_eq!(live.controls.transpose.load(Ordering::Acquire), 7);

    // Existing paths fail publication. The failed -4 dB save must never
    // become the level restored on entry.
    writer.start(path.clone(), &options.layers, &options.mix);
    finish_save(&mut writer, &mut options);
    switch(&mut live, &mut mixer, &mut options, "scene 1");
    assert_eq!(live.engine.transpose(), 5);
    assert_eq!(main_level(&options), json!({"db":-12.0,"muted":false}));
    switch(&mut live, &mut mixer, &mut options, "scene 2");
    assert_eq!(live.engine.transpose(), -6);
    assert_eq!(main_level(&options), json!({"db":-8.0,"muted":true}));

    let args = ["keys".into(), "--rack".into(), path.display().to_string()];
    let mut reopened = Options::parse(&args).unwrap();
    let (mut live, mut mixer) = player(&reopened);
    live.block(Instant::now(), 8).unwrap();
    assert_eq!(live.engine.transpose(), 3);
    assert_eq!(main_level(&reopened), json!({"db":-12.0,"muted":false}));
    live.controls.transpose.store(9, Ordering::Release);
    switch(&mut live, &mut mixer, &mut reopened, "scene 2");
    assert_eq!(live.engine.transpose(), -2);
    assert_eq!(main_level(&reopened), json!({"db":-8.0,"muted":true}));
    mixer.command(&mut reopened, "send 1 main unmute").unwrap();
    switch(&mut live, &mut mixer, &mut reopened, "scene 1");
    assert_eq!(live.engine.transpose(), 9);
    switch(&mut live, &mut mixer, &mut reopened, "scene 2");
    assert_eq!(main_level(&reopened), json!({"db":-8.0,"muted":true}));
}

#[test]
fn implicit_scene_inherits_global_start_and_replacing_scenes_resets_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("implicit.rindra");
    let mut mix = Mix::stereo([-18.0]);
    mix.set_global_start("-48").unwrap();
    mix.set_scene("1", "start", "+48").unwrap();
    save(&path, &[fixture()], &mix).unwrap();
    let mut args = vec!["keys".into(), "--rack".into(), path.display().to_string()];
    let options = Options::parse(&args).unwrap();
    assert_eq!(options.routing.opening_transpose, 48);
    assert_eq!(options.routing.scene_masks, [1]);
    args.extend(["--scene", "1", "--scene", "1"].map(String::from));
    let replaced = Options::parse(&args).unwrap();
    assert_eq!(replaced.routing.opening_transpose, -48);
    assert_eq!(replaced.routing.scene_masks, [1, 1]);
    args.extend(
        [
            "--start-transpose",
            "12",
            "--scene-setting",
            "1",
            "start",
            "global",
        ]
        .map(String::from),
    );
    assert_eq!(Options::parse(&args).unwrap().routing.opening_transpose, 12);
}

#[test]
fn schema_nine_validates_all_settings_before_loading_instruments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.rindra");
    let mut mix = Mix::stereo([-18.0]);
    mix.define_scenes(&["1", "1"], 1).unwrap();
    mix.set_scene("2", "remember-transpose", "on").unwrap();
    save(&path, &[fixture()], &mix).unwrap();
    let mut settings = json!(null);
    rewrite(&path, WITH_SCENES, |doc| {
        assert!(doc["mix"].get("memory").is_none());
        settings = doc["mix"]["settings"].clone();
    });
    assert!(load(&path).is_err());
    for bad in [
        json!(null),
        json!({"global_start": 49, "scenes": settings["scenes"]}),
        json!({"global_start": 0, "scenes": []}),
        json!({"global_start": 0, "scenes": [settings["scenes"][0]]}),
    ] {
        rewrite(&path, WITH_SETTINGS, |doc| doc["mix"]["settings"] = bad);
        assert!(load(&path).is_err());
    }
    for (field, value) in [
        ("start", json!({"fixed":-49})),
        ("start", json!("live")),
        ("remember_main", json!(null)),
        ("remember_transpose", json!("on")),
        ("live_transpose", json!(12)),
    ] {
        rewrite(&path, WITH_SETTINGS, |doc| {
            doc["mix"]["settings"] = settings.clone();
            doc["mix"]["settings"]["scenes"][1][field] = value;
        });
        assert!(load(&path).is_err());
    }
}
