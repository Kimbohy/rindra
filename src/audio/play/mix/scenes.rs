//! Scenes share prepared instruments. Only membership and direct Main levels
//! vary here. All indexing inside the rack is zero-based.
use super::{Change, Level, MidiFaders, Mix, Routing, Send};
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
        Ok(())
    }

    // An empty list represents an ordinary rack without explicit scenes.
    pub(super) fn scene_masks(&self, instruments: usize) -> Result<Vec<u16>, &'static str> {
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

    fn remember(&mut self) {
        if let Some(scene) = self.scenes.get_mut(self.current) {
            for part in scene {
                part.main = direct(&self.sends, part.instrument).map(|i| self.sends[i].level);
            }
        }
    }

    fn recall(&mut self, index: usize) {
        self.current = index;
        for part in &self.scenes[index] {
            if let Some(level) = part.main {
                let send = direct(&self.sends, part.instrument).expect("validated scene send");
                self.sends[send].level = level;
            }
        }
    }

    // A save remembers the active scene's edits, but always opens scene 1.
    pub fn snapshot(&self) -> Self {
        let mut copy = self.clone();
        if copy.has_scenes() {
            copy.remember();
            copy.recall(0);
        }
        copy
    }
}

// One switch in flight. Later edits and saves wait on the control thread for
// the audio thread's decision. The callback never waits for either queue.
pub(super) struct Switches {
    requests: Producer<Recall>,
    replies: Consumer<(usize, u16)>,
    pub pending: bool,
}

pub(super) struct Port {
    requests: Consumer<Recall>,
    replies: Producer<(usize, u16)>,
}

pub(in crate::audio::play) struct Recall {
    pub index: usize,
    pub mask: u16,
    changes: [Option<Change>; 16],
}

impl Mix {
    fn main_levels(&self, index: usize) -> impl Iterator<Item = (usize, Level)> + '_ {
        self.scenes[index]
            .iter()
            .filter_map(|part| Some((direct(&self.sends, part.instrument)?, part.main?)))
    }

    fn switch(&mut self, index: usize, routing: &mut Routing, faders: &mut MidiFaders) {
        self.remember();
        self.recall(index);
        for (i, level) in self.main_levels(index) {
            let change = &mut routing.changes[self.buses.len() + i];
            change.gain = level.linear().expect("validated Main gain");
            change.muted = level.muted;
        }
        faders.scene_changed(self);
    }

    pub fn show_scenes(&self, routing: &Routing) {
        for (i, &mask) in routing.scene_masks.iter().enumerate() {
            let marker = if self.current == i {
                " · selected"
            } else {
                ""
            };
            println!("Scene {} · instruments {}{marker}", i + 1, numbers(mask));
        }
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

    pub fn request(&mut self, options: &Options<'_>, number: &str) -> Result<(), &'static str> {
        let mix = &options.mix;
        let number = number
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=options.routing.scene_masks.len()).contains(n))
            .ok_or("Choose a scene number from scenes.")?;
        let index = number - 1;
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
                changes,
            })
            .map_err(|_| "Scene change busy.")?;
        self.pending = true;
        Ok(())
    }

    pub fn poll(&mut self, options: &mut Options<'_>) {
        let Ok((index, ready)) = self.replies.pop() else {
            return;
        };
        self.pending = false;
        let number = index + 1;
        let mask = options.routing.scene_masks[index];
        if ready & mask == 0 {
            eprintln!(
                "Scene {number} unavailable · no ready instruments · keeping scene {}",
                options.mix.current + 1
            );
            return;
        }
        options
            .mix
            .switch(index, &mut options.routing, &mut options.midi_faders);
        println!(
            "Scene {number} selected · {} of {} active · transpose 0",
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

    pub fn finish(
        &mut self,
        recall: Recall,
        ready: u16,
        engine: &mut Engine,
    ) -> Result<(), &'static str> {
        let accepted = engine.scene() == Some(recall.index);
        if accepted {
            for change in recall.changes.into_iter().flatten() {
                if !change.apply(engine) {
                    return Err("Invalid scene fader.");
                }
            }
        }
        self.replies
            .push((recall.index, if accepted { ready } else { 0 }))
            .map_err(|_| "Missing scene reply slot.")
    }
}
