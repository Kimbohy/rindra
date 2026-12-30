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
        rewrite(&path, VERSION, |doc| doc["mix"]["scene_buttons"] = bad);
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
        rewrite(&path, VERSION, |doc| {
            doc["mix"]["scene_buttons"] = json!([button]);
            doc["mix"]["scene_buttons"][0]["source"][field] = json!(value);
        });
        assert!(load(&path).is_err());
    }
    rewrite(&path, VERSION, |doc| {
        doc["mix"]["scene_buttons"] = json!([button])
    });
    assert_eq!(load(&path).unwrap().1, options.mix);
}
