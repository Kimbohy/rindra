//! One saved pedal assignment expands to a route per MIDI channel at startup.
use rindra_core::{Pedal, Source};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum PedalSource {
    #[default]
    Own,
    Off,
    // Zero-based position in the rack, like the layer's note input.
    Input(usize),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Entry {
    #[default]
    Immediate,
    Next,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sustain {
    pub source: PedalSource,
    pub entry: Entry,
}

impl Sustain {
    pub fn input(self, own: usize) -> Option<usize> {
        match self.source {
            PedalSource::Own => Some(own),
            PedalSource::Off => None,
            PedalSource::Input(input) => Some(input),
        }
    }

    pub fn route(self, notes: Source) -> Pedal {
        let Some(input) = self.input(notes.input) else {
            return Pedal::Ignore;
        };
        let source = Source { input, ..notes };
        match self.entry {
            Entry::Immediate => Pedal::Immediate(source),
            Entry::Next => Pedal::NextPress(source),
        }
    }
}

impl fmt::Display for Sustain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.source {
            PedalSource::Off => return write!(f, "off"),
            PedalSource::Own => write!(f, "own input")?,
            PedalSource::Input(input) => write!(f, "input {}", input + 1)?,
        }
        match self.entry {
            Entry::Immediate => write!(f, ", immediate"),
            Entry::Next => write!(f, ", next press"),
        }
    }
}
