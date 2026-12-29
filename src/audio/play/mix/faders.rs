//! Absolute MIDI controls for direct instrument sends to Main. The control
//! thread owns Pickup and the accepted mix. The renderer sees only gains.
use super::{Change, Mix, Routing};
use crate::audio::play::options::Spec;
use crate::midi;
use rindra_core::Pickup;
use rtrb::Producer;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub(in crate::audio::play) enum MainFader {
    #[default]
    Off,
    Pickup {
        input: usize,
        channel: u8,
        cc: u8,
        from_db: f32,
        to_db: f32,
    },
}

impl MainFader {
    pub fn input(self) -> Option<usize> {
        match self {
            Self::Off => None,
            Self::Pickup { input, .. } => Some(input),
        }
    }
}

struct Target {
    send: usize,
    from_db: f32,
    to_db: f32,
    pickup: Option<Pickup>,
    pending: Option<f32>,
}

impl Target {
    fn reset(&mut self, db: f32, position: Option<u8>) {
        self.pickup = Pickup::new(self.from_db, self.to_db, db, position);
        self.pending = None;
    }

    fn show(&self, mix: &Mix) {
        let status = match &self.pickup {
            None => "outside range · level held".to_owned(),
            Some(p) => match p.waiting_for() {
                Some(marker) => format!("Pickup at {marker}"),
                None => "following".to_owned(),
            },
        };
        println!(
            "  {} → main · {} to {} dB · {status}",
            mix.sends[self.send].from, self.from_db, self.to_db
        );
    }
}

#[derive(Default)]
struct Control {
    reader: Option<midi::ControlReader>,
    position: Option<u8>,
    targets: Vec<Target>,
}

// Source identity is the input position, MIDI channel and controller number.
pub(in crate::audio::play) struct MidiFaders(BTreeMap<(usize, u8, u8), Control>);

impl MidiFaders {
    pub fn prepare(layers: &[Spec], mix: &Mix) -> Result<Self, String> {
        let mut controls = BTreeMap::<_, Control>::new();
        for (i, layer) in layers.iter().enumerate() {
            let MainFader::Pickup {
                input,
                channel,
                cc,
                from_db,
                to_db,
            } = layer.main_fader
            else {
                continue;
            };
            if !(1..=16).contains(&channel) || cc >= 120 || cc == 64 {
                return Err("Choose channel 1–16 and CC 0–119, excluding sustain (64).".into());
            }
            if from_db == to_db || ![from_db, to_db].iter().all(|db| (-60.0..=0.0).contains(db)) {
                return Err("Choose two distinct fader endpoints from −60 to 0 dB.".into());
            }
            let name = (i + 1).to_string();
            let send = mix
                .sends
                .iter()
                .position(|s| s.from == name && s.to == "main")
                .ok_or_else(|| {
                    format!("Instrument {name} needs a direct Main send for --main-fader.")
                })?;
            let control = controls.entry((input, channel, cc)).or_default();
            control.targets.push(Target {
                send,
                from_db,
                to_db,
                pickup: Pickup::new(from_db, to_db, mix.sends[send].level.db, None),
                pending: None,
            });
        }
        Ok(Self(controls))
    }

    pub fn connect(&mut self, input: usize, writer: &mut midi::Writer) {
        for (&(source, channel, cc), control) in &mut self.0 {
            if source == input {
                control.reader = Some(writer.watch_control(channel, cc));
            }
        }
    }

    pub fn show(&self, mix: &Mix) {
        for (&(input, channel, cc), control) in &self.0 {
            let position = match &control.reader {
                None => "offline".into(),
                _ => control
                    .position
                    .map_or_else(|| "unknown".into(), |v| v.to_string()),
            };
            println!(
                "MIDI fader · input {} · Ch {channel} · CC {cc} · position {position}",
                input + 1
            );
            for target in &control.targets {
                target.show(mix);
            }
        }
    }

    pub(super) fn edited(&mut self, mix: &Mix, index: usize) {
        for control in self.0.values_mut() {
            for target in &mut control.targets {
                if mix.buses.len() + target.send == index {
                    target.reset(mix.sends[target.send].level.db, control.position);
                    target.show(mix);
                    return;
                }
            }
        }
    }

    pub(super) fn poll(
        &mut self,
        mix: &mut Mix,
        routing: &mut Routing,
        edits: &mut Producer<Change>,
    ) {
        for (&(input, channel, cc), control) in &mut self.0 {
            let Some(reader) = &mut control.reader else {
                continue;
            };
            // Reserve one edit per linked target before consuming any movement.
            // A busy mixer leaves the sweep queued for the next poll.
            let Ok(chunk) = edits.write_chunk_uninit(control.targets.len()) else {
                continue;
            };
            let Some(positions) = reader.positions() else {
                if reader.lost() {
                    control.reader = None;
                } else {
                    eprintln!(
                        "Input {} · Ch {channel} · CC {cc} overflow · waiting for Pickup again.",
                        input + 1
                    );
                }
                control.position = None;
                for target in &mut control.targets {
                    target.reset(mix.sends[target.send].level.db, None);
                }
                continue;
            };
            // Every crossing and endpoint matters even when the whole sweep
            // fits in one poll. Publish just the final gains in one batch.
            for position in positions {
                control.position = Some(position);
                for target in &mut control.targets {
                    if let Some(pickup) = &mut target.pickup {
                        target.pending = Some(pickup.update(position));
                    }
                }
            }
            chunk.fill_from_iter(control.targets.iter_mut().filter_map(|target| {
                let db = target.pending.take()?;
                let level = &mut mix.sends[target.send].level;
                if level.db == db {
                    return None;
                }
                level.db = db;
                let change = &mut routing.changes[mix.buses.len() + target.send];
                change.gain = level.linear().expect("validated MIDI fader range");
                Some(*change)
            }));
        }
    }
}
