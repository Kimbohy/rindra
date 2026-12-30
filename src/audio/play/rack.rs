//! Immutable rack snapshots. No hardware identifiers, paths or live MIDI.
//! A saved document cannot direct the host to load a particular executable.
use super::{
    mix::{MainFader, MidiControls, Mix},
    options::Spec,
    response::Response,
    sustain::Sustain,
};
use crate::plugins::live::{Plugin, Snapshot};
use rindra_core::Transpose;
use rindra_protocol::{Class, MAX_STATE, valid_id};
use rusqlite::{Connection, OpenFlags, limits::Limit, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const APP: i32 = i32::from_be_bytes(*b"RNDR");
const SINGLE_SCENE: i32 = 7;
const WITH_SCENES: i32 = 8;
const WITH_SETTINGS: i32 = 9;
const WITH_BUTTONS: i32 = 10;
const VERSION: i32 = 11;
const ENCODING: &str = "vst3-host/0.12.0";
const MAX_MANIFEST: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    input: usize,
    // Schema 1 kept a single Main gain on each layer.
    #[serde(skip_serializing_if = "Option::is_none")]
    gain_db: Option<f32>,
    // A missing range means all keys only in schemas 1 and 2.
    keys: Option<[u8; 2]>,
    velocity: [u8; 2],
    // Through schema 4 every layer played accepted velocities unchanged.
    response: Option<Response>,
    // Schema 4 stores the layer's mode, never the live global shift.
    transpose: Option<String>,
    // Save the route only. A physical pedal may be down during capture.
    sustain: Option<Sustain>,
    main_fader: Option<MainFader>,
    class: Class,
    captured_at: u64,
    state: [u8; 32],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    encoding: String,
    layers: Vec<Layer>,
    mix: Option<Mix>,
}

fn schema(mix: &Mix) -> i32 {
    if mix.panic_sources().next().is_some() {
        VERSION
    } else if mix.scene_sources().next().is_some() {
        WITH_BUTTONS
    } else if mix.has_settings() {
        WITH_SETTINGS
    } else if mix.has_scenes() {
        WITH_SCENES
    } else {
        SINGLE_SCENE
    }
}

pub(super) fn save(path: &Path, specs: &[Spec], mix: &Mix) -> Result<Mix> {
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("rindra"))
    {
        return Err("Choose a new .rindra filename.".into());
    }
    if path.try_exists()? {
        return Err("File exists. Choose a new name to keep the previous rack.".into());
    }
    if !(1..=16).contains(&specs.len()) {
        return Err("Save requires a VST3 rack.".into());
    }
    let tmp = NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    let mut db = Connection::open_with_flags(tmp.path(), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=EXTRA;")?;
    let tx = db.transaction()?;
    tx.pragma_update(None, "application_id", APP)?;
    tx.pragma_update(None, "user_version", schema(mix))?;
    tx.execute_batch(
        "CREATE TABLE rack(id INTEGER PRIMARY KEY CHECK(id=1), manifest BLOB NOT NULL, hash BLOB NOT NULL) STRICT;
         CREATE TABLE patches(hash BLOB PRIMARY KEY, data BLOB NOT NULL) STRICT;",
    )?;
    let mut layers = Vec::new();
    for (i, spec) in specs.iter().enumerate() {
        let snap = spec.plugin.snapshot.as_ref().ok_or_else(|| {
            format!(
                "Instrument {} has no captured patch. Rack unchanged.",
                i + 1
            )
        })?;
        let state: [u8; 32] = Sha256::digest(&snap.bytes).into();
        tx.execute(
            "INSERT INTO patches VALUES(?,?) ON CONFLICT(hash) DO NOTHING",
            params![state, &*snap.bytes],
        )?;
        layers.push(Layer {
            input: spec.input,
            gain_db: None,
            keys: Some(spec.keys),
            velocity: spec.velocity,
            response: Some(spec.response),
            transpose: Some(spec.transpose_setting()),
            sustain: Some(spec.sustain),
            main_fader: Some(spec.main_fader),
            class: snap.class.clone(),
            captured_at: snap.captured_at,
            state,
        });
    }
    let manifest = Manifest {
        encoding: ENCODING.into(),
        layers,
        mix: Some(mix.snapshot()),
    };
    let bytes = serde_json::to_vec(&manifest)?;
    if bytes.len() > MAX_MANIFEST {
        return Err("Rack settings exceed 1 MiB.".into());
    }
    tx.execute(
        "INSERT INTO rack VALUES(1,?,?)",
        params![bytes, &Sha256::digest(&bytes)[..]],
    )?;
    tx.commit()?;
    drop(db);
    // Reopen the closed database before publication. Never replace a file
    // another process created during verification.
    let (restored, saved_mix) = load(tmp.path())?;
    if Some(&saved_mix) != manifest.mix.as_ref()
        || restored.len() != specs.len()
        || restored.iter().zip(specs).any(|(a, b)| {
            a.input != b.input
                || a.keys != b.keys
                || a.velocity != b.velocity
                || a.response != b.response
                || a.transpose != b.transpose
                || a.sustain != b.sustain
                || a.main_fader != b.main_fader
                || a.plugin.snapshot != b.plugin.snapshot
        })
    {
        return Err("Rack verification failed.".into());
    }
    tmp.persist_noclobber(path)?;
    Ok(saved_mix)
}

pub(super) fn load(path: &Path) -> Result<(Vec<Spec>, Mix)> {
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, (MAX_STATE + 4096) as i32)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    let tx = db.transaction()?;
    let version = tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))?;
    if tx.query_row("PRAGMA application_id", [], |r| r.get::<_, i32>(0))? != APP
        || !(1..=VERSION).contains(&version)
    {
        return Err("Unsupported Rindra rack or schema version.".into());
    }
    let (bytes, hash): (Vec<u8>, Vec<u8>) =
        tx.query_row("SELECT manifest,hash FROM rack WHERE id=1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    if bytes.len() > MAX_MANIFEST || hash != Sha256::digest(&bytes)[..] {
        return Err("Rack settings checksum or size mismatch.".into());
    }
    let rack: Manifest = serde_json::from_slice(&bytes)?;
    if rack.encoding != ENCODING || !(1..=16).contains(&rack.layers.len()) {
        return Err("Unsupported state format or layer count.".into());
    }
    let mix = match (version, rack.mix) {
        (1, None) => {
            let gains = rack
                .layers
                .iter()
                .map(|layer| layer.gain_db)
                .collect::<Option<Vec<_>>>()
                .ok_or("Missing schema 1 gain.")?;
            Mix::stereo(gains)
        }
        (2..=VERSION, Some(mix)) if rack.layers.iter().all(|layer| layer.gain_db.is_none()) => mix,
        _ => return Err("Rack mixer does not match the schema version.".into()),
    };
    // Schemas 1–6 import into the same single-scene mix as schema 7.
    if schema(&mix) != version.max(SINGLE_SCENE) {
        return Err("Scene list, settings or buttons do not match the rack schema.".into());
    }
    mix.resolve(rack.layers.len(), &[])?;
    let mut specs = vec![];
    let mut states = std::collections::HashMap::<_, Arc<[u8]>>::new();
    for layer in rack.layers {
        let keys = match (version, layer.keys) {
            (1 | 2, None) => Spec::ALL_KEYS,
            (3..=VERSION, Some(keys)) if Spec::valid_range(keys, 0) => keys,
            _ => return Err("Invalid key range for this rack schema.".into()),
        };
        let transpose = match (version, layer.transpose.as_deref()) {
            (1..=3, None) => Transpose::Global,
            (4..=VERSION, Some(value)) => Spec::parse_transpose(value)?,
            _ => return Err("Layer transpose does not match the rack schema.".into()),
        };
        if !valid_id(&layer.class.id) || !Spec::valid_range(layer.velocity, 1) {
            return Err("Invalid plugin identity or velocity range.".into());
        }
        let response = match (version, layer.response) {
            (1..=4, None) => Response::default(),
            (5..=VERSION, Some(response)) => response,
            _ => return Err("Velocity response does not match the rack schema.".into()),
        };
        response.validate(layer.velocity)?;
        let sustain = match (version, layer.sustain) {
            (1..=5, None) => Sustain::default(),
            (6..=VERSION, Some(sustain)) => sustain,
            _ => return Err("Pedal settings do not match the rack schema.".into()),
        };
        let main_fader = match (version, layer.main_fader) {
            (1..=6, None) => MainFader::Off,
            (7..=VERSION, Some(fader)) => fader,
            _ => return Err("Main fader assignment does not match the rack schema.".into()),
        };
        let bytes = match states.entry(layer.state) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let data: Vec<u8> = tx.query_row(
                    "SELECT data FROM patches WHERE hash=?",
                    [layer.state],
                    |r| r.get(0),
                )?;
                if !(1..=MAX_STATE).contains(&data.len())
                    || layer.state != Sha256::digest(&data)[..]
                {
                    return Err("Plugin patch checksum or size mismatch.".into());
                }
                entry.insert(data.into()).clone()
            }
        };
        specs.push(Spec {
            input: layer.input,
            keys,
            velocity: layer.velocity,
            response,
            transpose,
            sustain,
            main_fader,
            plugin: Plugin {
                snapshot: Some(Snapshot {
                    class: layer.class,
                    bytes,
                    captured_at: layer.captured_at,
                }),
                ..Default::default()
            },
        });
    }
    Spec::input_count(&specs, mix.button_sources())?;
    MidiControls::prepare(&specs, &mix, specs.len())?;
    Ok((specs, mix))
}

struct SavedRack {
    path: PathBuf,
    mix: Mix,
}

/// Only one write at a time. Drain an accepted save on shutdown.
#[derive(Default)]
pub(super) struct Writer(Option<std::thread::JoinHandle<Option<SavedRack>>>);

impl Writer {
    pub fn start(&mut self, path: PathBuf, layers: &[Spec], mix: &Mix) {
        if self.0.is_some() {
            eprintln!("A save is still running. Try again when it finishes.");
            return;
        }
        let specs = layers.to_vec();
        let mix = mix.clone();
        match std::thread::Builder::new()
            .name("Rindra save".into())
            .spawn(move || match save(&path, &specs, &mix) {
                Ok(mix) => Some(SavedRack { path, mix }),
                Err(e) => {
                    eprintln!("Cannot save {} · {e}", path.display());
                    None
                }
            }) {
            Ok(job) => self.0 = Some(job),
            Err(e) => eprintln!("Cannot start save · {e}"),
        }
    }

    pub fn poll(&mut self, mix: &mut Mix) {
        if self.0.as_ref().is_some_and(|job| job.is_finished())
            && let Some(saved) = self.finish()
        {
            mix.accept_saved_levels(saved);
        }
    }

    fn finish(&mut self) -> Option<Mix> {
        match self.0.take()?.join() {
            Ok(Some(SavedRack { path, mix })) => {
                println!("Saved rack · {}", path.display());
                Some(mix)
            }
            Ok(None) => None,
            Err(_) => {
                eprintln!("Rack writer stopped unexpectedly.");
                None
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    mod buttons;
    mod recall;

    use super::super::{
        options::Options,
        sustain::{Entry, PedalSource},
    };
    use super::*;
    use rindra_core::Curve;

    fn fixture() -> Spec {
        Spec {
            input: 0,
            keys: [0, 59],
            velocity: [32, 99],
            response: Response {
                curve: Curve::Soft,
                ramp_end: Some(64),
            },
            transpose: Transpose::Custom(-12),
            sustain: Sustain::default(),
            main_fader: MainFader::Off,
            plugin: Plugin {
                path: "private/path.vst3".into(),
                preset: Some("private/file.vstpreset".into()),
                snapshot: Some(Snapshot {
                    class: Class {
                        id: "0123456789abcdef0123456789abcdef".into(),
                        vendor: "Vendor".into(),
                        name: "Pianô".into(),
                        version: "1".into(),
                        categories: vec!["Instrument".into()],
                    },
                    bytes: vec![0, 255, 1, 7].into(),
                    captured_at: 123,
                }),
                ..Default::default()
            },
        }
    }

    #[test]
    fn independent_layers_share_bytes_and_keep_routes_when_offline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Sunday Session.rindra");
        let first = fixture();
        let second = Spec {
            input: 1,
            keys: [60, 127],
            velocity: [1, 127],
            response: Response {
                curve: Curve::Fixed(96),
                ramp_end: None,
            },
            transpose: Transpose::Off,
            sustain: Sustain {
                source: PedalSource::Input(0),
                entry: Entry::Next,
            },
            ..first.clone()
        };
        save(&path, &[first.clone(), second], &Mix::stereo([-9.5, -21.0])).unwrap();
        let db = Connection::open(&path).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM patches", [], |r| r.get::<_, u32>(0))
                .unwrap(),
            1
        );
        drop(db);
        assert!(
            !std::fs::read(&path)
                .unwrap()
                .windows(8)
                .any(|w| w == b"private/")
        );
        let mut args = vec![
            "other".into(),
            "--rack".into(),
            path.to_str().unwrap().to_string(),
        ];
        assert!(Options::parse(&args).is_err());
        args.insert(0, "keyboard".into());
        let options = Options::parse(&args).unwrap();
        let copy = dir.path().join("copy.rindra");
        save(&copy, &options.layers, &options.mix).unwrap();
        let (restored, mix) = load(&copy).unwrap();
        assert_eq!(restored.len(), 2);
        assert_eq!(restored[0].plugin.snapshot, first.plugin.snapshot);
        assert_eq!(restored[1].plugin.snapshot, first.plugin.snapshot);
        assert_eq!(restored[1].input, 1);
        assert_eq!(restored[0].sustain, Sustain::default());
        assert_eq!(restored[1].sustain.source, PedalSource::Input(0));
        assert_eq!(restored[1].sustain.entry, Entry::Next);
        assert_eq!(restored[0].keys, [0, 59]);
        assert_eq!(restored[1].keys, [60, 127]);
        assert_eq!(restored[0].transpose, Transpose::Custom(-12));
        assert_eq!(restored[1].transpose, Transpose::Off);
        assert_eq!(restored[0].response, first.response);
        assert_eq!(restored[1].response.curve, Curve::Fixed(96));
        assert_eq!(mix, Mix::stereo([-9.5, -21.0]));
        assert_eq!(restored[0].mapping().map(31), None);
        assert_eq!(restored[0].mapping().map(32), Some(1));
        assert_eq!(restored[1].mapping().map(31), Some(96));
        assert!(restored[0].plugin.path.as_os_str().is_empty());
        assert!(restored[0].plugin.preset.is_none());
    }

    #[test]
    fn failed_save_cannot_replace_or_publish_a_partial_rack() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.rindra");
        let mut unresolved = fixture();
        unresolved.plugin.snapshot = None;
        assert!(save(&path, &[fixture(), unresolved], &Mix::stereo([-9.5, -9.5])).is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        std::fs::write(&path, b"keep").unwrap();
        assert!(save(&path, &[fixture()], &Mix::stereo([-9.5])).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        assert!(load(&path).is_err());
    }

    #[test]
    fn reject_corrupt_unsupported_and_invalid_racks_before_loading_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.rindra");
        for sql in [
            "UPDATE rack SET manifest=x'ff'",
            "UPDATE patches SET data=x'ff'",
            "DELETE FROM patches",
            "PRAGMA user_version=1",
            "PRAGMA user_version=2",
            "PRAGMA user_version=3",
            "PRAGMA user_version=4",
            "PRAGMA user_version=5",
            "PRAGMA user_version=6",
            "PRAGMA user_version=8",
            "PRAGMA user_version=9",
            "PRAGMA user_version=10",
            "PRAGMA user_version=11",
            "PRAGMA user_version=12",
            "PRAGMA application_id=0",
        ] {
            save(&path, &[fixture()], &Mix::stereo([-9.5])).unwrap();
            Connection::open(&path).unwrap().execute_batch(sql).unwrap();
            assert!(load(&path).is_err(), "{sql}");
            std::fs::remove_file(&path).unwrap();
        }
        assert!(save(&path, &[fixture()], &Mix::stereo([1.0])).is_err());
        assert!(!path.exists());
        for invalid in [
            Spec {
                input: 16,
                ..fixture()
            },
            Spec {
                velocity: [50, 1],
                ..fixture()
            },
            Spec {
                keys: [60, 59],
                ..fixture()
            },
            Spec {
                keys: [0, 128],
                ..fixture()
            },
            Spec {
                transpose: Transpose::Custom(-49),
                ..fixture()
            },
        ] {
            assert!(save(&path, &[invalid], &Mix::stereo([-9.5])).is_err());
            assert!(!path.exists());
        }
    }

    fn rewrite(path: &Path, version: i32, edit: impl FnOnce(&mut serde_json::Value)) {
        let db = Connection::open(path).unwrap();
        let bytes: Vec<u8> = db
            .query_row("SELECT manifest FROM rack", [], |r| r.get(0))
            .unwrap();
        let mut manifest = serde_json::from_slice(&bytes).unwrap();
        edit(&mut manifest);
        let bytes = serde_json::to_vec(&manifest).unwrap();
        db.execute(
            "UPDATE rack SET manifest=?, hash=?",
            params![bytes, &Sha256::digest(&bytes)[..]],
        )
        .unwrap();
        db.pragma_update(None, "user_version", version).unwrap();
    }

    #[test]
    fn save_from_second_scene_remembers_both_mixes_and_opens_the_first() {
        use crate::audio::play::{Player, mix::Controller};
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scenes.rindra");
        let args: Vec<_> = "keys upper --vst3 piano --vst3 pad --input 2 --scene 1,2 --scene 2"
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut options = Options::parse(&args).unwrap();
        for layer in &mut options.layers {
            layer.plugin = fixture().plugin;
        }
        let (_writers, readers): (Vec<_>, Vec<_>) = (0..2).map(|_| crate::midi::pipe()).unzip();
        let mut player = Player::new(
            48000,
            readers,
            Arc::default(),
            options.routing.bind(2).unwrap(),
        )
        .unwrap();
        let mut mixer = Controller::attach(&mut player);
        mixer.command(&mut options, "send 2 main -12").unwrap();
        mixer.command(&mut options, "scene 2").unwrap();
        player.block(std::time::Instant::now(), 8).unwrap();
        mixer.poll(&mut options);
        mixer.command(&mut options, "send 2 main -6").unwrap();
        mixer.command(&mut options, "send 2 main mute").unwrap();
        mixer.command(&mut options, "master monitor -3").unwrap();
        let mut writer = Writer::default();
        writer.start(path.clone(), &options.layers, &options.mix);
        mixer.command(&mut options, "send 2 main -1").unwrap();
        drop(writer);
        let mut open = vec![
            "keys".into(),
            "upper".into(),
            "--rack".into(),
            path.display().to_string(),
        ];
        let saved = Options::parse(&open).unwrap();
        assert_eq!(saved.routing.scene_masks, [3, 2]);
        let mix = serde_json::to_value(&saved.mix).unwrap();
        assert!(mix.get("current").is_none());
        assert_eq!(mix["buses"][1]["master"]["db"], -3.0);
        let first = json!({"db":-12.0,"muted":false});
        assert_eq!(mix["sends"][2]["level"], first);
        assert_eq!(mix["scenes"][0][1]["main"], first);
        assert_eq!(mix["scenes"][1][0]["main"], json!({"db":-6.0,"muted":true}));
        open.extend(["--send", "2", "main", "unmute"].map(String::from));
        let unmuted = serde_json::to_value(Options::parse(&open).unwrap().mix).unwrap();
        assert_eq!(unmuted["scenes"][0][1]["main"], first);
        assert_eq!(
            unmuted["scenes"][1][0]["main"],
            json!({"db":-6.0,"muted":false})
        );
        open.extend(["--send", "2", "main", "off"].map(String::from));
        let indirect = serde_json::to_value(Options::parse(&open).unwrap().mix).unwrap();
        assert!(indirect["scenes"][0][1]["main"].is_null());
        assert!(indirect["scenes"][1][0]["main"].is_null());
    }

    #[test]
    fn reject_invalid_scene_membership_levels_and_versions_even_with_valid_checksums() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scenes.rindra");
        let mut mix = Mix::stereo([-18.0]);
        mix.define_scenes(&["1", "1"], 1).unwrap();
        save(&path, &[fixture()], &mix).unwrap();
        rewrite(&path, SINGLE_SCENE, |_| {});
        assert!(load(&path).is_err());
        let part = json!({"instrument":0,"main":{"db":-18.0,"muted":false}});
        for bad in [
            json!([]),
            json!([[part], []]),
            json!([[part], [part, part]]),
            json!([[part], [{"instrument":1,"main":part["main"]}]]),
            json!([[part], [{"instrument":0,"main":null}]]),
            json!([[part], [{"instrument":0,"main":{"db":4.0,"muted":false}}]]),
            json!([[{"instrument":0,"main":{"db":-12.0,"muted":false}}]]),
        ] {
            rewrite(&path, WITH_SCENES, |manifest| {
                manifest["mix"]["scenes"] = bad
            });
            assert!(load(&path).is_err());
        }
        rewrite(&path, WITH_SCENES, |manifest| {
            manifest["mix"]["scenes"] = json!([[part]]);
            manifest["mix"]["current"] = json!(1);
        });
        assert!(load(&path).is_err());
    }

    #[test]
    fn schema_one_opens_with_original_levels_and_upgrades_only_a_new_copy() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("legacy.rindra");
        let new = dir.path().join("updated.rindra");
        save(&old, &[fixture(), fixture()], &Mix::stereo([0.0; 2])).unwrap();
        rewrite(&old, 1, |manifest| {
            manifest.as_object_mut().unwrap().remove("mix");
            for layer in manifest["layers"].as_array_mut().unwrap() {
                let fields = layer.as_object_mut().unwrap();
                fields.remove("keys");
                fields.remove("transpose");
                fields.remove("response");
                fields.remove("sustain");
                fields.remove("main_fader");
            }
            manifest["layers"][0]["gain_db"] = (-13.25).into();
            manifest["layers"][1]["gain_db"] = (-60.0).into();
        });
        let original = std::fs::read(&old).unwrap();
        let args = [
            "keyboard".into(),
            "--rack".into(),
            old.to_str().unwrap().into(),
            "--mix".into(),
            "monitor".into(),
        ];
        let options = Options::parse(&args).unwrap();
        assert_eq!(options.routing.outputs[0].name, "monitor");
        assert_eq!(options.mix, Mix::stereo([-13.25, -60.0]));
        assert!(
            options
                .layers
                .iter()
                .all(|layer| layer.response == Response::default())
        );
        assert!(options.layers.iter().all(|layer| layer.keys == [0, 127]));
        assert!(
            options
                .layers
                .iter()
                .all(|layer| layer.transpose == Transpose::Global)
        );
        save(&new, &options.layers, &options.mix).unwrap();
        let reopened = [
            "new-input".into(),
            "--rack".into(),
            new.to_str().unwrap().into(),
        ];
        let copy = Options::parse(&reopened).unwrap();
        assert_eq!(copy.routing.outputs.len(), 1);
        assert_eq!(copy.routing.outputs[0].name, "main");
        assert_eq!(copy.routing.outputs[0].pair.first(), 0);
        assert_eq!(copy.mix, options.mix);
        assert_eq!(copy.layers[1].plugin.snapshot, fixture().plugin.snapshot);
        assert_eq!(std::fs::read(&old).unwrap(), original);
        assert_eq!(
            Connection::open(new)
                .unwrap()
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
                .unwrap(),
            SINGLE_SCENE
        );
        rewrite(&old, 1, |manifest| {
            manifest["layers"][0]["gain_db"] = 1.into()
        });
        assert!(load(&old).is_err());
    }

    #[test]
    fn schema_two_defaults_to_all_keys_but_new_racks_require_explicit_ranges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy-mix.rindra");
        let mut mix = Mix::stereo([-17.5]);
        mix.configure(super::super::mix::Setup::Master("monitor", "mute"))
            .unwrap();
        save(&path, &[fixture()], &mix).unwrap();
        rewrite(&path, SINGLE_SCENE, |manifest| {
            manifest["layers"][0]
                .as_object_mut()
                .unwrap()
                .remove("keys");
        });
        assert!(load(&path).is_err());
        rewrite(&path, 2, |manifest| {
            let fields = manifest["layers"][0].as_object_mut().unwrap();
            fields.remove("transpose");
            fields.remove("response");
            fields.remove("sustain");
            fields.remove("main_fader");
        });
        let (layers, restored) = load(&path).unwrap();
        assert_eq!(restored, mix);
        assert_eq!(layers[0].keys, [0, 127]);
        assert_eq!(layers[0].transpose, Transpose::Global);
        assert_eq!(layers[0].velocity, fixture().velocity);
        assert_eq!(layers[0].response, Response::default());
        let copy = dir.path().join("copy.rindra");
        save(&copy, &layers, &restored).unwrap();
        assert_eq!(load(&copy).unwrap().0[0].keys, [0, 127]);
    }

    #[test]
    fn schema_three_preserves_splits_and_defaults_to_global_on_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.rindra");
        save(&path, &[fixture()], &Mix::stereo([-9.5])).unwrap();
        rewrite(&path, 3, |manifest| {
            let fields = manifest["layers"][0].as_object_mut().unwrap();
            fields.remove("transpose");
            fields.remove("response");
            fields.remove("sustain");
            fields.remove("main_fader");
        });
        let original = std::fs::read(&path).unwrap();
        let (layers, mix) = load(&path).unwrap();
        assert_eq!(layers[0].keys, [0, 59]);
        assert_eq!(layers[0].response, Response::default());
        assert_eq!(layers[0].transpose, Transpose::Global);
        let copy = dir.path().join("upgraded.rindra");
        save(&copy, &layers, &mix).unwrap();
        let (restored, _) = load(&copy).unwrap();
        assert_eq!(restored[0].transpose, Transpose::Global);
        assert_eq!(restored[0].keys, layers[0].keys);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn schema_four_keeps_velocity_limits_and_upgrades_to_immediate_linear() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transpose.rindra");
        save(&path, &[fixture()], &Mix::stereo([-9.5])).unwrap();
        rewrite(&path, SINGLE_SCENE, |manifest| {
            manifest["layers"][0]
                .as_object_mut()
                .unwrap()
                .remove("response");
        });
        assert!(load(&path).is_err());
        rewrite(&path, 4, |manifest| {
            let fields = manifest["layers"][0].as_object_mut().unwrap();
            fields.remove("sustain");
            fields.remove("main_fader");
        });
        let original = std::fs::read(&path).unwrap();
        let (layers, mix) = load(&path).unwrap();
        assert_eq!(layers[0].response, Response::default());
        let copy = dir.path().join("copy.rindra");
        save(&copy, &layers, &mix).unwrap();
        let (restored, _) = load(&copy).unwrap();
        assert_eq!(restored[0].transpose, Transpose::Custom(-12));
        let mapping = restored[0].mapping();
        for v in 0..=127 {
            assert_eq!(mapping.map(v), (32..=99).contains(&v).then_some(v));
        }
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn schema_five_follows_its_own_input_immediately_and_preserves_velocity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("response.rindra");
        let copy = dir.path().join("copy.rindra");
        save(&path, &[fixture()], &Mix::stereo([-9.5])).unwrap();
        rewrite(&path, SINGLE_SCENE, |manifest| {
            manifest["layers"][0]
                .as_object_mut()
                .unwrap()
                .remove("sustain");
        });
        assert!(load(&path).is_err());
        rewrite(&path, 5, |manifest| {
            manifest["layers"][0]
                .as_object_mut()
                .unwrap()
                .remove("main_fader");
        });
        let original = std::fs::read(&path).unwrap();
        let (layers, mix) = load(&path).unwrap();
        assert_eq!(layers[0].sustain, Sustain::default());
        save(&copy, &layers, &mix).unwrap();
        let (restored, _) = load(&copy).unwrap();
        assert_eq!(restored[0].sustain, Sustain::default());
        assert_eq!(restored[0].response, fixture().response);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn schema_six_has_no_midi_faders_and_keeps_its_pedal_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pedal.rindra");
        let mut layer = fixture();
        layer.sustain.entry = Entry::Next;
        save(&path, &[layer], &Mix::stereo([-9.5])).unwrap();
        rewrite(&path, SINGLE_SCENE, |manifest| {
            manifest["layers"][0]
                .as_object_mut()
                .unwrap()
                .remove("main_fader");
        });
        assert!(load(&path).is_err());
        rewrite(&path, 6, |_| {});
        let original = std::fs::read(&path).unwrap();
        let (layers, mix) = load(&path).unwrap();
        assert_eq!(layers[0].main_fader, MainFader::Off);
        assert_eq!(layers[0].sustain.entry, Entry::Next);
        let copy = dir.path().join("copy.rindra");
        save(&copy, &layers, &mix).unwrap();
        assert_eq!(load(&copy).unwrap().0[0].main_fader, MainFader::Off);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn saved_faders_validate_sources_ranges_and_targets_before_plugin_discovery() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fader.rindra");
        let mut layer = fixture();
        layer.main_fader = MainFader::Pickup {
            input: 0,
            channel: 1,
            cc: 21,
            from_db: 0.0,
            to_db: -24.0,
        };
        let valid = serde_json::to_value(layer.main_fader).unwrap();
        save(&path, &[layer], &Mix::stereo([-9.5])).unwrap();
        for (key, value) in [
            ("input", json!(usize::MAX)),
            ("input", json!(2)),
            ("channel", json!(17)),
            ("cc", json!(64)),
            ("cc", json!(127)),
            ("from_db", json!(-24)),
            ("to_db", json!(-70)),
            ("position", json!(65)),
        ] {
            rewrite(&path, SINGLE_SCENE, |manifest| {
                let mapping = &mut manifest["layers"][0]["main_fader"];
                *mapping = valid.clone();
                mapping["pickup"][key] = value.clone();
            });
            assert!(load(&path).is_err(), "{key} = {value}");
        }
        rewrite(&path, SINGLE_SCENE, |manifest| {
            manifest["layers"][0]["main_fader"] = valid;
            manifest["mix"]["sends"].as_array_mut().unwrap().remove(0);
        });
        assert!(
            load(&path)
                .err()
                .unwrap()
                .to_string()
                .contains("direct Main send")
        );
    }

    #[test]
    fn save_during_learn_omits_the_candidate_and_only_confirmation_adds_the_controller() {
        use crate::audio::play::{Player, mix::Controller};
        let dir = tempfile::tempdir().unwrap();
        let before = dir.path().join("before.rindra");
        let after = dir.path().join("after.rindra");
        let args: Vec<_> = "keys surface --controller 2 --vst3 piano --main-fader 1 1 7 -24 0"
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut options = Options::parse(&args).unwrap();
        options.layers[0].plugin = fixture().plugin;
        let old = options.layers[0].main_fader;
        let (_keys, notes) = crate::midi::pipe();
        let (mut surface, reader) = crate::midi::pipe();
        options.midi_controls.connect(1, &mut surface, &options.mix);
        let mut player = Player::new(
            48000,
            vec![notes, reader],
            Arc::default(),
            options.routing.bind(2).unwrap(),
        )
        .unwrap();
        let mut mixer = Controller::attach(&mut player);
        mixer.command(&mut options, "learn 1 0 -30").unwrap();
        surface.capture(std::time::Instant::now(), &[0xbe, 119, 76]);
        mixer.poll(&mut options);
        mixer.command(&mut options, "send 1 main -12").unwrap();
        let mut writer = Writer::default();
        writer.start(before.clone(), &options.layers, &options.mix);
        mixer.command(&mut options, "learn confirm").unwrap();
        save(&after, &options.layers, &options.mix).unwrap();
        drop(writer);

        let mut ids = vec!["keys".into(), "--rack".into(), before.display().to_string()];
        let first = Options::parse(&ids).unwrap();
        assert_eq!(first.layers[0].main_fader, old);
        assert_eq!(first.mix, options.mix);
        ids.extend(["--controller".into(), "2".into()]);
        ids.insert(1, "surface".into());
        assert!(Options::parse(&ids).is_ok());
        ids.truncate(4);
        ids[3] = after.display().to_string();
        let second = Options::parse(&ids).unwrap();
        assert_eq!(
            second.layers[0].main_fader,
            MainFader::Pickup {
                input: 1,
                channel: 15,
                cc: 119,
                from_db: 0.0,
                to_db: -30.0,
            }
        );
        assert_eq!(second.mix, options.mix);
    }

    #[test]
    fn save_keeps_accepted_main_levels_and_mappings_but_rearms_pickup_on_open() {
        use crate::audio::play::{
            Player,
            mix::{Controller, Setup},
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.rindra");
        let args: Vec<_> = "keys surface --vst3 piano --gain -18 --main-fader 2 1 21 -24 0 \
            --vst3 pad --gain -14 --main-fader 2 1 21 0 -24"
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut options = Options::parse(&args).unwrap();
        for layer in &mut options.layers {
            layer.plugin = fixture().plugin;
        }
        let (_keys, notes) = crate::midi::pipe();
        let (mut surface, reader) = crate::midi::pipe();
        options.midi_controls.connect(1, &mut surface, &options.mix);
        let mut player = Player::new(
            48000,
            vec![notes, reader],
            Arc::default(),
            options.routing.bind(2).unwrap(),
        )
        .unwrap();
        let mut mixer = Controller::attach(&mut player);
        let send = |port: &mut crate::midi::Writer, values: &[u8]| {
            for value in values {
                port.capture(std::time::Instant::now(), &[0xb0, 21, *value]);
            }
        };
        send(&mut surface, &[105, 71, 32, 0]);
        mixer.poll(&mut options);
        let mut expected = Mix::stereo([-18.0, -14.0]);
        expected.configure(Setup::Send("1", "main", "-24")).unwrap();
        expected.configure(Setup::Send("2", "main", "0")).unwrap();
        assert_eq!(options.mix, expected);
        // Save before the render block. Later accepted moves must stay live only.
        let mut writer = Writer::default();
        writer.start(path.clone(), &options.layers, &options.mix);
        send(&mut surface, &[127]);
        mixer.poll(&mut options);
        assert_ne!(options.mix, expected);
        drop(writer);

        let args = [
            "new-keys".into(),
            "new-surface".into(),
            "--rack".into(),
            path.display().to_string(),
        ];
        let mut reopened = Options::parse(&args).unwrap();
        assert_eq!(reopened.mix, expected);
        for (before, after) in options.layers.iter().zip(&reopened.layers) {
            assert_eq!(before.main_fader, after.main_fader);
        }
        let (mut fresh, _reader) = crate::midi::pipe();
        reopened.midi_controls.connect(1, &mut fresh, &reopened.mix);
        send(&mut fresh, &[127, 110]);
        mixer.poll(&mut reopened);
        assert_eq!(reopened.mix, expected);
        send(&mut fresh, &[0, 127]);
        mixer.poll(&mut reopened);
        assert_eq!(reopened.mix, options.mix);
    }

    #[test]
    fn dedicated_pedal_input_is_required_on_reopen_and_invalid_routes_are_rejected() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pedal.rindra");
        let mut layer = fixture();
        layer.sustain.source = PedalSource::Input(1);
        save(&path, &[layer], &Mix::stereo([-9.5])).unwrap();
        let mut args = vec![
            "keys".into(),
            "--rack".into(),
            path.to_str().unwrap().into(),
        ];
        assert!(Options::parse(&args).is_err());
        args.insert(1, "foot".into());
        let rack = Options::parse(&args).unwrap();
        assert_eq!(rack.layers[0].sustain.source, PedalSource::Input(1));
        for bad in [
            json!(null),
            json!({}),
            json!({"source": "own"}),
            json!({"source": "unknown", "entry": "immediate"}),
            json!({"source": "own", "entry": "later"}),
            json!({"source": "off", "entry": "next"}),
            json!({"source": {"input": 2}, "entry": "next"}),
            json!({"source": {"input": usize::MAX}, "entry": "next"}),
            json!({"source": "own", "entry": "immediate", "down": true}),
        ] {
            rewrite(&path, SINGLE_SCENE, |manifest| {
                manifest["layers"][0]["sustain"] = bad.clone();
            });
            assert!(load(&path).is_err(), "{bad}");
        }
    }

    #[test]
    fn invalid_velocity_settings_are_rejected_even_with_correct_checksums() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.rindra");
        save(&path, &[fixture()], &Mix::stereo([-9.5])).unwrap();
        for bad in [
            json!(null),
            json!({}),
            json!({"curve": "unknown"}),
            json!({"curve": "linear", "ramp_end": 32}),
            json!({"curve": "hard", "ramp_end": 100}),
            json!({"curve": {"fixed": 0}}),
            json!({"curve": {"fixed": 128}}),
            json!({"curve": {"fixed": 96}, "ramp_end": 64}),
        ] {
            rewrite(&path, SINGLE_SCENE, |manifest| {
                manifest["layers"][0]["response"] = bad.clone();
            });
            assert!(load(&path).is_err(), "{bad}");
        }
    }

    #[test]
    fn new_racks_require_a_valid_transpose_on_every_layer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layers.rindra");
        let mut second = fixture();
        second.transpose = Transpose::Custom(0);
        save(&path, &[fixture(), second], &Mix::stereo([-20.0; 2])).unwrap();
        assert_eq!(load(&path).unwrap().0[1].transpose, Transpose::Custom(0));
        for setting in ["49", "-49", "follow", "3.5", ""] {
            rewrite(&path, SINGLE_SCENE, |manifest| {
                manifest["layers"][1]["transpose"] = setting.into();
            });
            assert!(load(&path).is_err(), "{setting}");
        }
        rewrite(&path, SINGLE_SCENE, |manifest| {
            manifest["layers"][1]
                .as_object_mut()
                .unwrap()
                .remove("transpose");
        });
        assert!(load(&path).is_err());
    }

    #[test]
    fn valid_checksums_do_not_bypass_route_validation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unsafe.rindra");
        save(&path, &[fixture()], &Mix::stereo([-20.0])).unwrap();
        rewrite(&path, SINGLE_SCENE, |manifest| {
            manifest["mix"]["sends"][0]["from"] = "return".into();
            manifest["mix"]["sends"][0]["level"]["muted"] = true.into();
        });
        assert!(
            load(&path)
                .err()
                .unwrap()
                .to_string()
                .contains("console return")
        );
        rewrite(&path, SINGLE_SCENE, |manifest| {
            manifest.as_object_mut().unwrap().remove("mix");
        });
        assert!(load(&path).is_err());
    }

    #[test]
    fn save_captures_accepted_edits_and_custom_routes_without_the_local_output() {
        use crate::audio::play::{Player, mix::Controller};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.rindra");
        let args: Vec<_> = "keyboard --vst3 test.vst3 --bus group keys --bus monitor drummer \
            --bus output recording --send 1 main off --send 1 keys -9.5 --send keys main 0 \
            --send keys recording -12 --send 1 drummer -21 --send return drummer -18 \
            --master drummer mute --pair 2 drummer --pair 1 recording \
            --return local-console --return-pair 2"
            .split_whitespace()
            .map(String::from)
            .collect();
        let mut options = Options::parse(&args).unwrap();
        assert_eq!(options.capture.as_ref().unwrap().id, "local-console");
        options.layers[0] = fixture();
        let (_writer, reader) = crate::midi::pipe();
        let mut player = Player::new(
            48000,
            vec![reader],
            Arc::default(),
            options.routing.bind(4).unwrap(),
        )
        .unwrap();
        let mut mixer = Controller::attach(&mut player);
        mixer.command(&mut options, "send keys main -7.25").unwrap();
        mixer
            .command(&mut options, "master drummer unmute")
            .unwrap();
        mixer
            .command(&mut options, "send return drummer mute")
            .unwrap();
        let accepted = options.mix.clone();
        let mut writer = Writer::default();
        writer.start(path.clone(), &options.layers, &options.mix);
        mixer.command(&mut options, "master keys mute").unwrap();
        drop(writer);
        let args = [
            "different".into(),
            "--rack".into(),
            path.to_str().unwrap().into(),
        ];
        let copy = Options::parse(&args).unwrap();
        assert_eq!(copy.routing.outputs.len(), 1);
        assert_eq!(copy.routing.outputs[0].name, "main");
        assert_eq!(copy.routing.outputs[0].pair.first(), 0);
        assert!(copy.capture.is_none());
        assert_eq!(copy.mix, accepted);
        assert_ne!(copy.mix, options.mix);
        assert_eq!(copy.layers[0].plugin.snapshot, fixture().plugin.snapshot);
    }
}
