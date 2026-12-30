//! Portable logical routes. Only the controller owns names and decibel values.
mod buttons;
mod controls;
mod faders;
mod scenes;
mod settings;

use crate::audio::stream::Pair;
pub(super) use buttons::SceneButton;
pub(super) use controls::{Controller, Port, Setup};
pub(super) use faders::{MainFader, MidiControls};
use rindra_core::{Bus, BusKind, Engine, MixPlan, MixSource};
pub(super) use scenes::Recall;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mix {
    buses: Vec<NamedBus>,
    sends: Vec<Send>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scenes: Vec<Vec<scenes::Part>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<settings::Settings>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scene_buttons: Vec<SceneButton>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    panic_buttons: Vec<crate::midi::Source>,
    #[serde(skip)]
    memory: BTreeMap<usize, scenes::Remembered>,
    #[serde(skip)]
    current: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Group,
    Output,
    Monitor,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedBus {
    name: String,
    kind: Kind,
    master: Level,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    from: String,
    to: String,
    level: Level,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    db: f32,
    muted: bool,
}

impl Level {
    fn linear(self) -> Result<f32, &'static str> {
        if !(-60.0..=0.0).contains(&self.db) {
            return Err("Mixer levels must be between −60 and 0 dB.");
        }
        Ok(10.0f32.powf(self.db / 20.0))
    }
}

pub(super) struct Routing {
    plan: MixPlan,
    pub scene_masks: Vec<u16>,
    pub opening_transpose: i8,
    pub outputs: Vec<Assignment>,
    changes: Vec<Change>,
}

pub(super) struct Assignment {
    pub pair: Pair,
    pub name: String,
    pub bus: Bus,
}

/// Validated for this endpoint before any workers or MIDI ports are opened.
pub(super) struct Playback<'a> {
    pub routing: &'a Routing,
    pub channels: usize,
}

#[derive(Clone, Copy)]
struct Change {
    source: Option<MixSource>,
    bus: Bus,
    gain: f32,
    muted: bool,
}

impl Change {
    fn apply(self, engine: &mut Engine) -> bool {
        if let Some(source) = self.source {
            engine.set_send_gain(source, self.bus, self.gain)
                && engine.set_send_mute(source, self.bus, self.muted)
        } else {
            engine.set_master_gain(self.bus, self.gain)
                && engine.set_master_mute(self.bus, self.muted)
        }
    }
}

impl Routing {
    pub fn has_return_output(&self) -> bool {
        self.changes.iter().any(|c| {
            matches!(c.source, Some(MixSource::ConsoleReturn))
                && self.outputs.iter().any(|o| o.bus == c.bus)
        })
    }

    pub fn bind(&self, channels: usize) -> Result<Playback<'_>, String> {
        for output in &self.outputs {
            output.pair.validate(channels)?;
        }
        Ok(Playback {
            routing: self,
            channels,
        })
    }

    pub fn prepare(&self, engine: &mut Engine, frames: usize) -> Result<(), &'static str> {
        engine.prepare_mixer(&self.plan, frames)?;
        if !self.changes.iter().all(|c| c.apply(engine)) {
            return Err("Invalid mixer control.");
        }
        Ok(())
    }
}

impl Mix {
    // Explicitly project only the current controls. The saved mix also holds
    // scene memories, MIDI mappings and other unrelated performance data.
    pub fn status(&self) -> rindra_control::Mix {
        use rindra_control as api;
        let level = |value: Level| api::Level {
            db: value.db,
            muted: value.muted,
        };
        api::Mix {
            buses: self
                .buses
                .iter()
                .map(|bus| api::Bus {
                    name: bus.name.clone(),
                    kind: match bus.kind {
                        Kind::Group => api::BusKind::Group,
                        Kind::Output => api::BusKind::Output,
                        Kind::Monitor => api::BusKind::Monitor,
                    },
                    master: level(bus.master),
                })
                .collect(),
            sends: self
                .sends
                .iter()
                .map(|send| api::Send {
                    from: send.from.clone(),
                    to: send.to.clone(),
                    level: level(send.level),
                })
                .collect(),
        }
    }

    /// Seed both independent sends at the existing instrument level. Choosing
    /// Monitor for the first time must not unexpectedly raise a quiet rack.
    pub fn stereo(gains: impl IntoIterator<Item = f32>) -> Self {
        let buses = [("main", Kind::Output), ("monitor", Kind::Monitor)]
            .into_iter()
            .map(|(name, kind)| NamedBus {
                name: name.into(),
                kind,
                master: Level::default(),
            })
            .collect();
        let mut sends = Vec::new();
        for (i, db) in gains.into_iter().enumerate() {
            for to in ["main", "monitor"] {
                sends.push(Send {
                    from: (i + 1).to_string(),
                    to: to.into(),
                    level: Level { db, muted: false },
                });
            }
        }
        Self {
            buses,
            sends,
            scenes: Vec::new(),
            settings: None,
            scene_buttons: Vec::new(),
            panic_buttons: Vec::new(),
            memory: BTreeMap::new(),
            current: 0,
        }
    }

    /// Pair assignments are local and deliberately absent from the rack.
    pub fn resolve(&self, instruments: usize, pairs: &[(Pair, &str)]) -> Result<Routing, String> {
        self.validate_buttons()?;
        let mut plan = MixPlan::default();
        let mut names = BTreeMap::new();
        let mut changes = Vec::with_capacity(self.buses.len() + self.sends.len());
        for spec in &self.buses {
            let name = spec.name.as_str();
            if !name.starts_with(char::is_alphabetic)
                || !name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                || name == "return"
            {
                return Err("Bus names must start with a letter and use letters, digits, - or _. The name return is reserved.".into());
            }
            let bus = match (name, spec.kind) {
                ("main", Kind::Output) => Bus::MAIN,
                ("monitor", Kind::Monitor) => Bus::MONITOR,
                ("main" | "monitor", _) => return Err("Invalid main or monitor bus type.".into()),
                (_, Kind::Group) => plan.add_bus(BusKind::Group),
                (_, Kind::Monitor) => plan.add_bus(BusKind::Monitor),
                (_, Kind::Output) => plan.add_bus(BusKind::Output),
            };
            if names.insert(name, (bus, spec.kind)).is_some() {
                return Err(format!("Duplicate mixer bus {name}."));
            }
            changes.push(Change {
                source: None,
                bus,
                gain: spec.master.linear()?,
                muted: spec.master.muted,
            });
        }
        if !names.contains_key("main") || !names.contains_key("monitor") {
            return Err("A mixer needs both main and monitor buses.".into());
        }
        let lookup = |name: &str| names.get(name).copied().ok_or("Unknown mixer bus.");
        let default = [(Pair::default(), "main")];
        let pairs = if pairs.is_empty() {
            &default[..]
        } else {
            pairs
        };
        let mut outputs: Vec<Assignment> = Vec::new();
        for &(pair, name) in pairs {
            let (bus, kind) = lookup(name)?;
            if kind == Kind::Group {
                return Err("Choose an output or monitor mix. A group is internal.".into());
            }
            if outputs.iter().any(|o| o.pair == pair) {
                return Err(format!("Already assigned {pair}."));
            }
            if outputs.iter().any(|o| o.bus == bus) {
                return Err(format!("Mix {name} already has a stereo pair."));
            }
            outputs.push(Assignment {
                pair,
                name: name.into(),
                bus,
            });
        }
        for send in &self.sends {
            let source = match send.from.as_str() {
                "return" => MixSource::ConsoleReturn,
                s if s.starts_with(|c: char| c.is_ascii_digit()) => {
                    let n = s
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=instruments).contains(n) && !s.starts_with('0'))
                        .ok_or("Invalid mixer instrument number.")?;
                    MixSource::Instrument(n - 1)
                }
                name => MixSource::Bus(lookup(name)?.0),
            };
            let (bus, _) = lookup(&send.to)?;
            let gain = send.level.linear()?;
            plan.send(source, bus, gain);
            changes.push(Change {
                source: Some(source),
                bus,
                gain,
                muted: send.level.muted,
            });
        }
        plan.validate(instruments)?;
        Ok(Routing {
            plan,
            scene_masks: self.scene_masks(instruments)?,
            opening_transpose: self.starting_transpose(0),
            outputs,
            changes,
        })
    }
}
