//! Rindra's device-independent musical engine.
//!
//! MIDI channels use 1..=16. Input, scene and instrument slots are zero-based.
//! Prepare the engine and its velocity tables before rendering. The caller merges
//! MIDI inputs in stable sample order and owns any events beyond the current block.

#![forbid(unsafe_code)]

mod controls;
mod engine;
mod mixer;
mod worker;

pub use controls::{Curve, Pickup, Velocity};
pub use engine::{Engine, Limits, Statistics};
pub use mixer::{Bus, BusKind, BusOutput, MixPlan, MixSource};
pub use worker::{AudioBlock, MixReport, Ticket};

/// A keyboard role on a particular MIDI channel.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Source {
    pub input: usize,
    pub channel: u8,
}

/// Identifies a single connection. A newly attached keyboard gets a fresh identity.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Connection {
    input: usize,
    generation: u64,
}

impl Connection {
    pub fn midi(self, channel: u8, message: Message) -> Command {
        Command::Midi {
            connection: self,
            channel,
            message,
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Message {
    NoteOn {
        key: u8,
        velocity: u8,
    },
    NoteOff {
        key: u8,
        velocity: u8,
    },
    /// Raw CC64 value. 64 and above is down.
    Sustain(u8),
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Command {
    Midi {
        connection: Connection,
        channel: u8,
        message: Message,
    },
    Disconnect(Connection),
    Transpose(i8),
    Scene(usize),
    Panic,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Timed {
    pub sample: u64,
    pub command: Command,
}

/// An instrument's events are already ordered within its requested interval.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Output {
    pub offset: u32,
    pub channel: u8,
    pub message: Message,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Transpose {
    Global,
    Off,
    Custom(i8),
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Pedal {
    Ignore,
    Immediate(Source),
    NextPress(Source),
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub source: Source,
    pub instrument: usize,
    pub output_channel: u8,
    pub keys: std::ops::RangeInclusive<u8>,
    pub velocity: Velocity,
    pub transpose: Transpose,
    pub pedal: Pedal,
}

impl Layer {
    pub fn new(source: Source, instrument: usize) -> Self {
        Self {
            source,
            instrument,
            output_channel: source.channel,
            keys: 0..=127,
            velocity: Velocity::default(),
            transpose: Transpose::Global,
            pedal: Pedal::Immediate(source),
        }
    }
}

/// A prepared setlist entry. Switching scenes never edits this list of routes.
#[derive(Debug, Clone)]
pub struct Scene {
    pub layers: Vec<Layer>,
}
