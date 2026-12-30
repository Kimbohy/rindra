//! Resolve console edits on the control thread. The callback receives only
//! fixed-size fader values, never a graph, string or hardware assignment.
use super::{Change, Kind, Level, Mix, NamedBus, Routing, Send, scenes};
use crate::audio::play::{Player, options::Options};
use rindra_core::Engine;
use rtrb::{Consumer, Producer, RingBuffer};

pub(in crate::audio::play) enum Setup<'a> {
    Bus(&'a str, &'a str),
    Send(&'a str, &'a str, &'a str),
    Master(&'a str, &'a str),
}

impl Level {
    fn edited(mut self, value: &str) -> Result<Self, &'static str> {
        match value {
            "mute" => self.muted = true,
            "unmute" => self.muted = false,
            _ => {
                self.db = value
                    .parse()
                    .map_err(|_| "Choose −60 to 0 dB, mute or unmute.")?;
                self.linear()?;
            }
        }
        Ok(self)
    }
}

impl std::fmt::Display for Level {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} dB{}",
            self.db,
            if self.muted { " · muted" } else { "" }
        )
    }
}

impl Mix {
    pub fn configure(&mut self, setup: Setup<'_>) -> Result<(), &'static str> {
        match setup {
            Setup::Bus(kind, name) => {
                let kind = match kind {
                    "group" => Kind::Group,
                    "monitor" => Kind::Monitor,
                    "output" => Kind::Output,
                    _ => return Err("Use --bus group|monitor|output NAME."),
                };
                self.buses.push(NamedBus {
                    name: name.into(),
                    kind,
                    master: Level::default(),
                });
            }
            Setup::Master(bus, value) => {
                let (_, level) = self.fader(None, bus)?;
                *level = level.edited(value)?;
            }
            Setup::Send(from, to, value) => {
                let index = self.sends.iter().position(|s| s.from == from && s.to == to);
                if value == "off" {
                    self.sends
                        .remove(index.ok_or("Cannot remove an unknown send.")?);
                } else if let Some(i) = index {
                    self.sends[i].level = self.sends[i].level.edited(value)?;
                } else {
                    if matches!(value, "mute" | "unmute") {
                        return Err("Give a new send a level in dB first.");
                    }
                    self.sends.push(Send {
                        from: from.into(),
                        to: to.into(),
                        level: Level::default().edited(value)?,
                    });
                }
                if to == "main" && self.has_scenes() {
                    let level = self
                        .sends
                        .iter()
                        .find(|s| s.from == from && s.to == to)
                        .map(|s| s.level);
                    self.configure_scenes(from, value, level);
                }
            }
        }
        Ok(())
    }

    // Routing::changes follows this same fixed order, masters then sends.
    fn fader(&mut self, from: Option<&str>, to: &str) -> Result<(usize, &mut Level), &'static str> {
        if let Some(from) = from {
            self.sends
                .iter_mut()
                .enumerate()
                .find(|(_, s)| s.from == from && s.to == to)
                .map(|(i, s)| (self.buses.len() + i, &mut s.level))
                .ok_or("Unknown send. Add a route with --send before playback.")
        } else {
            self.buses
                .iter_mut()
                .enumerate()
                .find(|(_, b)| b.name == to)
                .map(|(i, b)| (i, &mut b.master))
                .ok_or("Unknown bus. Type mix to list the available buses.")
        }
    }

    pub fn show(&self, routing: &Routing) {
        println!("Mixer · output assignments");
        for output in &routing.outputs {
            println!("  {} → {}", output.name, output.pair);
        }
        for b in &self.buses {
            let role = match b.kind {
                Kind::Group => "group",
                Kind::Monitor => "private mix",
                Kind::Output => "audience mix",
            };
            println!("  master {} · {} · {role}", b.name, b.master);
        }
        for s in &self.sends {
            println!("  {} → {} · {}", s.from, s.to, s.level);
        }
    }
}

pub(in crate::audio::play) struct Controller {
    edits: Producer<Change>,
    scenes: scenes::Switches,
}
pub(in crate::audio::play) struct Port {
    edits: Consumer<Change>,
    scenes: scenes::Port,
}

impl Controller {
    pub fn attach(player: &mut Player) -> Self {
        let (tx, rx) = RingBuffer::new(32);
        let (scenes, port) = scenes::Switches::new();
        player.faders = Some(Port {
            edits: rx,
            scenes: port,
        });
        Self { edits: tx, scenes }
    }

    pub fn switching(&self) -> bool {
        self.scenes.pending
    }

    pub fn poll(&mut self, options: &mut Options<'_>) {
        let awaiting_reply = self.switching();
        self.scenes.poll(options);
        if !self.switching() {
            options
                .midi_controls
                .poll(&mut options.mix, &mut options.routing, &mut self.edits);
            // Leave the reply poll free for console actions and save completion,
            // even when a controller sends presses continuously.
            if !awaiting_reply
                && let Some((source, generation)) = options
                    .midi_controls
                    .buttons
                    .take(std::time::Instant::now())
                && let Some(index) = options.mix.button_destination(source)
                && let Err(error) =
                    self.scenes
                        .request(options, index, Some(source.input), generation)
            {
                eprintln!("{error}");
            }
        }
    }

    #[cfg(test)]
    pub fn command(&mut self, options: &mut Options<'_>, line: &str) -> Result<(), &'static str> {
        self.command_at(options, line, options.midi_controls.panic().generation())
    }

    pub fn command_at(
        &mut self,
        options: &mut Options<'_>,
        line: &str,
        panic_generation: u64,
    ) -> Result<(), &'static str> {
        if self.switching() {
            return Err("Scene change pending.");
        }
        let parts: Vec<_> = line.split_whitespace().take(5).collect();
        let (from, to, value) = match parts.as_slice() {
            ["scenes"] => {
                options.mix.show_scenes(&options.routing);
                return Ok(());
            }
            ["scene", number] => {
                let index = options.mix.scene_index(number)?;
                return self.scenes.request(options, index, None, panic_generation);
            }
            ["scene", number, key, value] => {
                options.mix.set_scene(number, key, value)?;
                options.mix.show_scenes(&options.routing);
                return Ok(());
            }
            ["scene" | "scenes", ..] => {
                return Err("Use scenes, scene N or scene N SETTING VALUE.");
            }
            ["learn", args @ ..] => {
                return options
                    .midi_controls
                    .command(&mut options.layers, &mut options.mix, args);
            }
            ["mix"] => {
                options.mix.show(&options.routing);
                options.midi_controls.show(&options.mix);
                return Ok(());
            }
            ["master", bus, value] => (None, *bus, *value),
            ["send", from, to, value] => (Some(*from), *to, *value),
            _ => {
                return Err(
                    "Use mix, master BUS DB|mute|unmute or send SOURCE BUS DB|mute|unmute.",
                );
            }
        };
        let (index, level) = options.mix.fader(from, to)?;
        let next = level.edited(value)?;
        let change = &mut options.routing.changes[index];
        let update = Change {
            gain: next.linear()?,
            muted: next.muted,
            ..*change
        };
        // A following save sees exactly the edits accepted by the queue.
        self.edits
            .push(update)
            .map_err(|_| "Mixer busy. Change skipped, try again.")?;
        *change = update;
        *level = next;
        if !matches!(value, "mute" | "unmute") {
            options.midi_controls.edited(&options.mix, index);
        }
        if let Some(from) = from {
            println!("{from} → {to} · {next}");
        } else {
            println!("Master {to} · {next}");
        }
        Ok(())
    }
}

impl Port {
    pub fn cancel(&mut self, recall: scenes::Recall) -> Result<(), &'static str> {
        self.scenes.cancel(recall)
    }

    pub fn finish(
        &mut self,
        recall: scenes::Recall,
        ready: u16,
        previous_transpose: i8,
        engine: &mut Engine,
    ) -> Result<(), &'static str> {
        self.scenes
            .finish(recall, ready, previous_transpose, engine)
    }

    pub fn apply(&mut self, engine: &mut Engine) -> Result<Option<scenes::Recall>, &'static str> {
        // Read the switch first. All earlier edits must apply before recall.
        let recall = self.scenes.take();
        // Snapshot the work budget even if new edits arrive during this block.
        for _ in 0..self.edits.slots() {
            let change = self.edits.pop().map_err(|_| "Missing mixer edit.")?;
            if !change.apply(engine) {
                return Err("Invalid mixer edit.");
            }
        }
        Ok(recall)
    }
}
