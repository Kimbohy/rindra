//! Immutable rack snapshots. No hardware identifiers, paths or live MIDI.
//! A saved document cannot direct the host to load a particular executable.
use super::options::Spec;
use crate::plugins::live::{Plugin, Snapshot};
use rindra_protocol::{Class, MAX_STATE, valid_id};
use rusqlite::{Connection, OpenFlags, limits::Limit, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const APP: i32 = i32::from_be_bytes(*b"RNDR");
const VERSION: i32 = 1;
const ENCODING: &str = "vst3-host/0.12.0";
const MAX_MANIFEST: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    input: usize,
    gain_db: f32,
    velocity: [u8; 2],
    class: Class,
    captured_at: u64,
    state: [u8; 32],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    encoding: String,
    layers: Vec<Layer>,
}

pub(super) fn save(path: &Path, specs: &[Spec]) -> Result<()> {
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
    tx.pragma_update(None, "user_version", VERSION)?;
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
            gain_db: spec.gain_db,
            velocity: spec.velocity,
            class: snap.class.clone(),
            captured_at: snap.captured_at,
            state,
        });
    }
    let bytes = serde_json::to_vec(&Manifest {
        encoding: ENCODING.into(),
        layers,
    })?;
    tx.execute(
        "INSERT INTO rack VALUES(1,?,?)",
        params![bytes, &Sha256::digest(&bytes)[..]],
    )?;
    tx.commit()?;
    drop(db);
    // Reopen the closed database before publication. Never replace a file
    // another process created during verification.
    let restored = load(tmp.path())?;
    if restored.len() != specs.len()
        || restored.iter().zip(specs).any(|(a, b)| {
            a.input != b.input
                || a.gain_db != b.gain_db
                || a.velocity != b.velocity
                || a.plugin.snapshot != b.plugin.snapshot
        })
    {
        return Err("Rack verification failed.".into());
    }
    tmp.persist_noclobber(path)?;
    Ok(())
}

pub(super) fn load(path: &Path) -> Result<Vec<Spec>> {
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, (MAX_STATE + 4096) as i32)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    let tx = db.transaction()?;
    if tx.query_row("PRAGMA application_id", [], |r| r.get::<_, i32>(0))? != APP
        || tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))? != VERSION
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
    let mut specs = vec![];
    let mut states = std::collections::HashMap::<_, Arc<[u8]>>::new();
    for layer in rack.layers {
        if !valid_id(&layer.class.id)
            || layer.input >= 16
            || !(-60.0..=0.0).contains(&layer.gain_db)
            || !Spec::valid_range(layer.velocity)
        {
            return Err("Invalid plugin identity, input, gain or velocity range.".into());
        }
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
            gain_db: layer.gain_db,
            velocity: layer.velocity,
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
    let count = specs.iter().map(|s| s.input).max().unwrap() + 1;
    if (0..count).any(|i| !specs.iter().any(|s| s.input == i)) {
        return Err("Rack keyboard assignments are incomplete.".into());
    }
    Ok(specs)
}

/// Only one write at a time. Drain an accepted save on shutdown.
#[derive(Default)]
pub(super) struct Writer(Option<std::thread::JoinHandle<()>>);

impl Writer {
    pub fn start(&mut self, path: std::path::PathBuf, layers: &[Spec]) {
        if self.0.as_ref().is_some_and(|job| !job.is_finished()) {
            eprintln!("A save is still running. Try again when it finishes.");
            return;
        }
        let specs = layers.to_vec();
        match std::thread::Builder::new()
            .name("Rindra save".into())
            .spawn(move || match save(&path, &specs) {
                Ok(()) => println!("Saved rack · {}", path.display()),
                Err(e) => eprintln!("Cannot save {} · {e}", path.display()),
            }) {
            Ok(job) => self.0 = Some(job),
            Err(e) => eprintln!("Cannot start save · {e}"),
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Some(job) = self.0.take() {
            let _ = job.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::options::Options;
    use super::*;

    fn fixture() -> Spec {
        Spec {
            input: 0,
            gain_db: -9.5,
            velocity: [32, 99],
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
            gain_db: -21.0,
            velocity: [1, 127],
            ..first.clone()
        };
        save(&path, &[first.clone(), second]).unwrap();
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
        save(&copy, &options.layers).unwrap();
        let restored = load(&copy).unwrap();
        assert_eq!(restored.len(), 2);
        assert_eq!(restored[0].plugin.snapshot, first.plugin.snapshot);
        assert_eq!(restored[1].plugin.snapshot, first.plugin.snapshot);
        assert_eq!((restored[1].input, restored[1].gain_db), (1, -21.0));
        assert_eq!(restored[0].mapping().map(31), None);
        assert_eq!(restored[1].mapping().map(31), Some(31));
        assert!(restored[0].plugin.path.as_os_str().is_empty());
        assert!(restored[0].plugin.preset.is_none());
    }

    #[test]
    fn failed_save_cannot_replace_or_publish_a_partial_rack() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.rindra");
        let mut unresolved = fixture();
        unresolved.plugin.snapshot = None;
        assert!(save(&path, &[fixture(), unresolved]).is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        std::fs::write(&path, b"keep").unwrap();
        assert!(save(&path, &[fixture()]).is_err());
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
            "PRAGMA user_version=2",
            "PRAGMA application_id=0",
        ] {
            save(&path, &[fixture()]).unwrap();
            Connection::open(&path).unwrap().execute_batch(sql).unwrap();
            assert!(load(&path).is_err(), "{sql}");
            std::fs::remove_file(&path).unwrap();
        }
        for invalid in [
            Spec {
                gain_db: 1.0,
                ..fixture()
            },
            Spec {
                input: 16,
                ..fixture()
            },
            Spec {
                velocity: [50, 1],
                ..fixture()
            },
        ] {
            assert!(save(&path, &[invalid]).is_err());
            assert!(!path.exists());
        }
    }
}
