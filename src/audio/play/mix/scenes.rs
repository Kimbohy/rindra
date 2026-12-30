//! Scenes share prepared instruments. The saved levels stay separate from
//! edits remembered for the show. Rack indices are zero-based.
use super::{Change, Level, MidiControls, Mix, Routing, Send};
use crate::audio::play::options::Options;
use rindra_core::Engine;
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Part {
    instrument: usize,
    main: Option<Level>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Remembered {
    pub main: Option<Vec<Part>>,
    pub transpose: Option<i8>,
}

fn direct(sends: &[Send], instrument: usize) -> Option<usize> {
    let name = (instrument + 1).to_string();
    sends.iter().position(|s| s.to == "main" && s.from == name)
}

impl Mix {
    pub fn has_scenes(&self) -> bool {
        !self.scenes.is_empty()
    }

    pub fn define_scenes(
        &mut self,
        lists: &[&str],
        instruments: usize,
    ) -> Result<(), &'static str> {
        if lists.is_empty() {
            return Ok(());
        }
        let mut scenes = Vec::new();
        for list in lists {
            let mut parts = Vec::new();
            for text in list.split(',') {
                let number = text
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=instruments).contains(n))
                    .ok_or("Use --scene N[,N...] with instrument numbers starting at 1.")?;
                let instrument = number - 1;
                let main = direct(&self.sends, instrument).map(|i| self.sends[i].level);
                parts.push(Part { instrument, main });
            }
            scenes.push(parts);
        }
        self.scenes = scenes;
        self.reset_preferences();
        Ok(())
    }

    // An empty list represents an ordinary rack without explicit scenes.
    pub(super) fn scene_masks(&self, instruments: usize) -> Result<Vec<u16>, &'static str> {
        self.validate_settings()?;
        if !(1..=u16::BITS as usize).contains(&instruments) {
            return Err("Choose 1 to 16 instruments.");
        }
        if !self.has_scenes() {
            return Ok(vec![u16::MAX >> (16 - instruments)]);
        }
        let mut masks = Vec::new();
        for (index, scene) in self.scenes.iter().enumerate() {
            let mut mask = 0;
            for part in scene {
                if part.instrument >= instruments || mask & (1 << part.instrument) != 0 {
                    return Err("Unknown or repeated instrument in scene.");
                }
                mask |= 1 << part.instrument;
                let send = direct(&self.sends, part.instrument).map(|i| self.sends[i].level);
                if send.is_some() != part.main.is_some() || (index == 0 && send != part.main) {
                    return Err("Scene levels do not match the rack's direct Main sends.");
                }
                if let Some(level) = part.main {
                    level.linear()?;
                }
            }
            if mask == 0 {
                return Err("A scene needs at least one instrument.");
            }
            masks.push(mask);
        }
        Ok(masks)
    }

    // A startup --send applies to every scene containing this instrument.
    // Editing a mute must preserve the independent levels and vice versa.
    pub(super) fn configure_scenes(&mut self, from: &str, value: &str, level: Option<Level>) {
        let Ok(number) = from.parse::<usize>() else {
            return;
        };
        for part in self
            .scenes
            .iter_mut()
            .flatten()
            .filter(|p| p.instrument + 1 == number)
        {
            match (&mut part.main, level) {
                (Some(old), Some(next)) if matches!(value, "mute" | "unmute") => {
                    old.muted = next.muted
                }
                (Some(old), Some(next)) => old.db = next.db,
                _ => part.main = level,
            }
        }
    }

    fn active_levels(&self) -> Vec<Part> {
        let mut parts = self.scenes[self.current].clone();
        for part in &mut parts {
            part.main = direct(&self.sends, part.instrument).map(|i| self.sends[i].level);
        }
        parts
    }

    fn remember(&mut self, transpose: i8) {
        let prefs = self.preferences(self.current);
        let memory = Remembered {
            main: prefs.remember_main.then(|| self.active_levels()),
            transpose: prefs.remember_transpose.then_some(transpose),
        };
        self.memory.insert(self.current, memory);
    }

    fn incoming_transpose(&self, index: usize) -> i8 {
        self.memory
            .get(&index)
            .and_then(|m| m.transpose)
            .unwrap_or_else(|| self.starting_transpose(index))
    }

    // Explicit saves include the active edits even when Main recall is off.
    // Temporary shifts never travel with the rack.
    pub fn snapshot(&self) -> Self {
        let mut copy = self.clone();
        if copy.has_scenes() {
            for (index, memory) in std::mem::take(&mut copy.memory) {
                if let Some(parts) = memory.main {
                    copy.scenes[index] = parts;
                }
            }
            copy.scenes[self.current] = self.active_levels();
            // Use the first scene containing each instrument for its rack
            // send. A fading tail may still carry a discarded live edit.
            for part in copy.scenes.iter().rev().flatten() {
                if let Some(level) = part.main {
                    let send = direct(&copy.sends, part.instrument).expect("validated scene send");
                    copy.sends[send].level = level;
                }
            }
            copy.current = 0;
        }
        copy
    }

    pub fn accept_saved_levels(&mut self, snapshot: Self) {
        // Only advance the saved Main levels. The show can have moved on
        // while the file was being written.
        self.scenes = snapshot.scenes;
    }
}

// One switch in flight. Later edits and saves wait on the control thread for
// the audio thread's decision. The callback never waits for either queue.
pub(super) struct Switches {
    requests: Producer<Recall>,
    replies: Consumer<Reply>,
    pub pending: bool,
}

pub(super) struct Port {
    requests: Consumer<Recall>,
    replies: Producer<Reply>,
}

struct Selection {
    ready: u16,
    previous_transpose: i8,
}

struct Reply {
    index: usize,
    result: Result<Selection, &'static str>,
}

pub(in crate::audio::play) struct Recall {
    pub index: usize,
    pub mask: u16,
    pub button_input: Option<usize>,
    pub panic_generation: u64,
    pub transpose: i8,
    changes: [Option<Change>; 16],
}

impl Mix {
    fn main_levels(&self, index: usize) -> impl Iterator<Item = (usize, Level)> + '_ {
        self.memory
            .get(&index)
            .and_then(|m| m.main.as_ref())
            .unwrap_or(&self.scenes[index])
            .iter()
            .filter_map(|part| Some((direct(&self.sends, part.instrument)?, part.main?)))
    }

    fn switch(
        &mut self,
        index: usize,
        previous_transpose: i8,
        routing: &mut Routing,
        controls: &mut MidiControls,
    ) {
        self.remember(previous_transpose);
        self.current = index;
        let remembered = self.memory.remove(&index).and_then(|m| m.main);
        for part in remembered.as_ref().unwrap_or(&self.scenes[index]) {
            let Some(level) = part.main else { continue };
            let i = direct(&self.sends, part.instrument).expect("validated scene send");
            self.sends[i].level = level;
            let change = &mut routing.changes[self.buses.len() + i];
            change.gain = level.linear().expect("validated Main gain");
            change.muted = level.muted;
        }
        controls.scene_changed(self);
    }

    pub fn show_scenes(&self, routing: &Routing) {
        for (i, &mask) in routing.scene_masks.iter().enumerate() {
            let marker = if self.current == i {
                " · selected"
            } else {
                ""
            };
            println!(
                "Scene {} · instruments {}{marker} · {}",
                i + 1,
                numbers(mask),
                self.describe_settings(i)
            );
        }
        self.show_buttons();
    }
}

fn numbers(mask: u16) -> String {
    (0..16)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| (i + 1).to_string())
        .collect::<Vec<_>>()
        .join(",")
}

impl Switches {
    pub fn new() -> (Self, Port) {
        let (requests, rx) = RingBuffer::new(1);
        let (tx, replies) = RingBuffer::new(1);
        (
            Self {
                requests,
                replies,
                pending: false,
            },
            Port {
                requests: rx,
                replies: tx,
            },
        )
    }

    pub fn request(
        &mut self,
        options: &Options<'_>,
        index: usize,
        button_input: Option<usize>,
        panic_generation: u64,
    ) -> Result<(), &'static str> {
        let mix = &options.mix;
        let number = index + 1;
        if index == mix.current {
            println!("Scene {number} already selected.");
            return Ok(());
        }
        let mut changes = [None; 16];
        for (slot, (send, level)) in changes.iter_mut().zip(mix.main_levels(index)) {
            *slot = Some(Change {
                gain: level.linear()?,
                muted: level.muted,
                ..options.routing.changes[mix.buses.len() + send]
            });
        }
        let mask = options.routing.scene_masks[index];
        self.requests
            .push(Recall {
                index,
                mask,
                button_input,
                panic_generation,
                transpose: mix.incoming_transpose(index),
                changes,
            })
            .map_err(|_| "Scene change busy.")?;
        self.pending = true;
        Ok(())
    }

    pub fn poll(&mut self, options: &mut Options<'_>) {
        let Ok(Reply { index, result }) = self.replies.pop() else {
            return;
        };
        self.pending = false;
        let number = index + 1;
        let mask = options.routing.scene_masks[index];
        let Selection {
            ready,
            previous_transpose,
        } = match result {
            Ok(selection) => selection,
            Err(reason) => {
                eprintln!(
                    "Scene {number} unavailable · {reason} · keeping scene {}",
                    options.mix.current + 1
                );
                return;
            }
        };
        let transpose = options.mix.incoming_transpose(index);
        options.mix.switch(
            index,
            previous_transpose,
            &mut options.routing,
            &mut options.midi_controls,
        );
        println!(
            "Scene {number} selected · {} of {} active · transpose {transpose}",
            (ready & mask).count_ones(),
            mask.count_ones()
        );
        if mask & !ready != 0 {
            eprintln!(
                "Scene {number} · skipped instruments {}",
                numbers(mask & !ready)
            );
        }
    }
}

impl Port {
    pub fn take(&mut self) -> Option<Recall> {
        self.requests.pop().ok()
    }

    pub fn cancel(&mut self, recall: Recall) -> Result<(), &'static str> {
        self.replies
            .push(Reply {
                index: recall.index,
                result: Err("cancelled by Panic"),
            })
            .map_err(|_| "Missing scene reply slot.")
    }

    pub fn finish(
        &mut self,
        recall: Recall,
        ready: u16,
        previous_transpose: i8,
        engine: &mut Engine,
    ) -> Result<(), &'static str> {
        let result = if engine.scene() == Some(recall.index) {
            for change in recall.changes.into_iter().flatten() {
                if !change.apply(engine) {
                    return Err("Invalid scene fader.");
                }
            }
            Ok(Selection {
                ready,
                previous_transpose,
            })
        } else if ready & recall.mask == 0 {
            Err("no ready instruments")
        } else {
            Err("controller disconnected")
        };
        self.replies
            .push(Reply {
                index: recall.index,
                result,
            })
            .map_err(|_| "Missing scene reply slot.")
    }
}
