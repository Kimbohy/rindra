//! Read-only session data. All instrument, input, scene and pair numbers start
//! at one. Keep this projection independent of private device and rack data.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub const VERSION: u8 = 1;
/// Maximum size of a single JSON reply over the local inspection socket.
pub const MAX_REPLY_BYTES: usize = 64 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub version: u8,
    pub sample_rate_hz: u32,
    pub scenes: Vec<Vec<usize>>,
    pub mix: Mix,
    pub midi: Vec<Input>,
    pub instruments: Vec<Instrument>,
    pub outputs: Vec<Output>,
    /// Absent when the last block expired, overflowed or predates Panic.
    pub audio: Option<Audio>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Audio {
    pub age_ms: u64,
    pub active_scene: Option<usize>,
    pub transpose_semitones: i8,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub input: usize,
    pub activity: Activity,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Activity {
    Idle,
    Disconnected,
    NoteOn { channel: u8, key: u8, velocity: u8 },
    NoteOff { channel: u8, key: u8 },
    Sustain { channel: u8, value: u8 },
    ControlChange { channel: u8, cc: u8, value: u8 },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instrument {
    pub instrument: usize,
    pub input: usize,
    pub kind: Kind,
    pub keys: [u8; 2],
    pub velocity: [u8; 2],
    pub transpose: Transpose,
    pub pedal_input: Option<usize>,
    pub signal: Signal,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Sine,
    Vst3,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transpose {
    Global,
    Off,
    Fixed(i8),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Signal {
    Unavailable,
    Offline,
    Online { peak: Stereo },
}

/// A silent channel has no finite dBFS value and is encoded as null.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stereo {
    pub left_dbfs: Option<f32>,
    pub right_dbfs: Option<f32>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub bus: String,
    pub pair: usize,
    pub reading: Option<Reading>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reading {
    pub muted: bool,
    pub peak: Stereo,
    pub limited: bool,
}

/// Accepted control settings. The audio thread applies edits at a block boundary.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mix {
    pub buses: Vec<Bus>,
    pub sends: Vec<Send>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bus {
    pub name: String,
    pub kind: BusKind,
    pub master: Level,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BusKind {
    Group,
    Output,
    Monitor,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Send {
    /// A decimal instrument number, a group name or the console return.
    pub from: String,
    pub to: String,
    pub level: Level,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub db: f32,
    pub muted: bool,
}
