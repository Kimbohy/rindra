//! The control thread owns Main faders, buttons and their shared Learn
//! session. The renderer sees only accepted gains and scene requests.
mod learn;

use super::{Change, Mix, Routing};
use crate::audio::play::options::Spec;
use crate::midi::{self, Source};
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
    instrument: usize,
    send: usize,
    from_db: f32,
    to_db: f32,
    pickup: Option<Pickup>,
    pending: Option<f32>,
}

impl Target {
    fn new(instrument: usize, mix: &Mix, from_db: f32, to_db: f32) -> Result<Self, &'static str> {
        if from_db == to_db || ![from_db, to_db].iter().all(|db| (-60.0..=0.0).contains(db)) {
            return Err("Choose two distinct fader endpoints from −60 to 0 dB.");
        }
        let name = (instrument + 1).to_string();
        let send = mix
            .sends
            .iter()
            .position(|s| s.from == name && s.to == "main")
            .ok_or("Choose an instrument with a direct Main send.")?;
        Ok(Self {
            instrument,
            send,
            from_db,
            to_db,
            pickup: Pickup::new(from_db, to_db, mix.sends[send].level.db, None),
            pending: None,
        })
    }

    fn reset(&mut self, mix: &Mix, position: Option<u8>) {
        self.pickup = Pickup::new(
            self.from_db,
            self.to_db,
            mix.sends[self.send].level.db,
            position,
        );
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

impl Control {
    fn rearm(&mut self, mix: &Mix, position: Option<u8>) {
        self.position = position;
        for target in &mut self.targets {
            target.reset(mix, position);
        }
    }
}

pub(in crate::audio::play) struct MidiControls {
    instruments: usize,
    controls: BTreeMap<Source, Control>,
    ports: BTreeMap<usize, midi::ControlPort>,
    pub(super) buttons: midi::Buttons,
    learn: midi::Learn,
    draft: Option<learn::Draft>,
}

impl MidiControls {
    pub fn prepare(layers: &[Spec], mix: &Mix, instruments: usize) -> Result<Self, String> {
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
            let source = Source { input, channel, cc };
            source.validate()?;
            let target = Target::new(i, mix, from_db, to_db)
                .map_err(|e| format!("Instrument {} · {e}", i + 1))?;
            let control = controls.entry(source).or_default();
            control.targets.push(target);
        }
        if let Some(source) = mix
            .button_sources()
            .find(|source| controls.contains_key(source))
        {
            return Err(format!(
                "{source} cannot be both a button and a Main fader."
            ));
        }
        Ok(Self {
            instruments,
            controls,
            ports: BTreeMap::new(),
            buttons: Default::default(),
            learn: Default::default(),
            draft: None,
        })
    }

    pub fn inputs(&self) -> impl Iterator<Item = (usize, &midi::ControlPort)> {
        self.ports.iter().map(|(&input, port)| (input, port))
    }

    pub fn panic(&self) -> &midi::Panic {
        &self.buttons.panic
    }

    pub fn connect(&mut self, input: usize, writer: &mut midi::Writer, mix: &Mix) {
        let scenes = mix.scene_sources().map(|s| (s, midi::Button::Scene));
        let panics = mix.panic_sources().map(|s| (s, midi::Button::Panic));
        self.buttons.connect(input, writer, scenes.chain(panics));
        let mut port = writer.control_port(input, &self.learn, self.instruments);
        for (source, control) in &mut self.controls {
            if source.input == input {
                control.reader = Some(port.watch(source.channel, source.cc));
            }
        }
        self.ports.insert(input, port);
    }

    pub fn show(&self, mix: &Mix) {
        for (source, control) in &self.controls {
            let position = match &control.reader {
                None => "offline".into(),
                _ => control
                    .position
                    .map_or_else(|| "unknown".into(), |v| v.to_string()),
            };
            println!("MIDI fader · {source} · position {position}");
            for target in &control.targets {
                target.show(mix);
            }
        }
        self.preview(mix);
    }

    pub(super) fn edited(&mut self, mix: &Mix, index: usize) {
        for control in self.controls.values_mut() {
            for target in &mut control.targets {
                if mix.buses.len() + target.send == index {
                    target.reset(mix, control.position);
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
        let generation = self.learn.generation();
        for (source, control) in &mut self.controls {
            let Some(reader) = &mut control.reader else {
                continue;
            };
            if self.ports[&source.input].lost() {
                control.reader = None;
                control.rearm(mix, None);
                continue;
            }
            // Reserve one edit per linked target before consuming any movement.
            // A busy mixer leaves the sweep queued for the next poll.
            let count = if self.draft.is_some() {
                0
            } else {
                control.targets.len()
            };
            let Ok(chunk) = edits.write_chunk_uninit(count) else {
                continue;
            };
            let Some(positions) = reader.positions() else {
                eprintln!("{source} overflow · waiting for Pickup again.");
                control.rearm(mix, None);
                continue;
            };
            // Every crossing and endpoint matters even when the whole sweep
            // fits in one poll. Publish just the final gains in one batch.
            for motion in positions {
                let position = motion.position;
                // Include sweeps deferred by a busy mixer, and callbacks that
                // finish writing after Learn ends. Never replay them as edits.
                let hold = self.draft.is_some() || motion.generation != generation;
                if hold && control.position == Some(position) {
                    continue;
                }
                control.position = Some(position);
                for target in &mut control.targets {
                    if hold || routing.scene_masks[mix.current] & (1 << target.instrument) == 0 {
                        target.reset(mix, control.position);
                    } else if let Some(pickup) = &mut target.pickup {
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
        self.poll_learn(mix);
    }
}
