//! One pending Main assignment. Only confirmed mappings reach the rack.
use super::{MainFader, MidiFaders, Mix, Spec, Target};

pub(super) struct Draft {
    target: Target,
    previewed: bool,
}

const USAGE: &str = "Use learn N [FROM_DB TO_DB], learn confirm, learn replace or learn cancel.";

impl MidiFaders {
    pub(in crate::audio::play::mix) fn command(
        &mut self,
        layers: &mut [Spec],
        mix: &Mix,
        args: &[&str],
    ) -> Result<(), &'static str> {
        match args {
            ["cancel"] if self.draft.is_some() => {
                self.finish(mix);
                println!("MIDI Learn cancelled.");
                Ok(())
            }
            ["confirm" | "replace"] => self.confirm(layers, mix, args[0] == "replace"),
            [number] | [number, _, _] => {
                let number = number
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=self.instruments).contains(n))
                    .ok_or(USAGE)?;
                if self.draft.is_some() {
                    return Err(
                        "Already learning. Type learn cancel before choosing another target.",
                    );
                }
                let instrument = number - 1;
                let current = self.controls.iter().find_map(|(source, control)| {
                    let target = control
                        .targets
                        .iter()
                        .find(|t| t.instrument == instrument)?;
                    Some((source, target))
                });
                let (from_db, to_db) = match args {
                    [_, from, to] => (
                        from.parse().map_err(|_| USAGE)?,
                        to.parse().map_err(|_| USAGE)?,
                    ),
                    _ => current.map_or((-24.0, 0.0), |(_, t)| (t.from_db, t.to_db)),
                };
                let target = Target::new(instrument, mix, from_db, to_db)?;
                if let Some((source, old)) = current {
                    println!("Current assignment · {source}");
                    old.show(mix);
                }
                self.draft = Some(Draft {
                    target,
                    previewed: false,
                });
                self.learn.arm();
                println!(
                    "MIDI Learn armed · {number} → main · {from_db} to {to_db} dB · move a fader or type learn cancel"
                );
                Ok(())
            }
            _ => Err(USAGE),
        }
    }

    pub(super) fn preview(&self, mix: &Mix) {
        let Some(draft) = &self.draft else { return };
        let target = &draft.target;
        let Some((source, position)) = self.learn.candidate() else {
            println!(
                "MIDI Learn · waiting for a fader for instrument {}",
                target.instrument + 1
            );
            return;
        };
        println!("MIDI Learn detected · {source} · position {position}");
        if let Some(control) = self.controls.get(&source) {
            println!("Existing assignments for this control");
            for linked in &control.targets {
                linked.show(mix);
            }
        } else {
            println!("No existing assignments for this control.");
        }
        let level = mix.sends[target.send].level;
        println!(
            "Proposed · {} → main · {level} · {} to {} dB",
            target.instrument + 1,
            target.from_db,
            target.to_db
        );
        if !(target.from_db.min(target.to_db)..=target.from_db.max(target.to_db))
            .contains(&level.db)
        {
            println!("Outside range · level held until a manual edit brings it into range.");
        }
        println!(
            "Type learn confirm to keep other links, learn replace to unlink other targets of this control, or learn cancel."
        );
    }

    pub(super) fn poll_learn(&mut self, mix: &Mix) {
        let Some(draft) = &mut self.draft else { return };
        let Some((source, position)) = self.learn.candidate() else {
            return;
        };
        if self.ports[&source.input].lost() {
            self.finish(mix);
            eprintln!("MIDI Learn cancelled · {source} disconnected.");
            return;
        }
        if let Some(control) = self.controls.get_mut(&source)
            && control.position != Some(position)
        {
            control.rearm(mix, Some(position));
        }
        if !draft.previewed {
            draft.previewed = true;
            self.preview(mix);
        }
    }

    pub(in crate::audio::play::mix) fn scene_changed(&mut self, mix: &Mix) {
        if self.draft.is_some() {
            self.finish(mix);
            println!("MIDI Learn cancelled on scene change.");
        } else {
            self.learn.new_scene();
        }
        for control in self.controls.values_mut() {
            control.rearm(mix, control.position);
        }
    }

    fn finish(&mut self, mix: &Mix) -> Target {
        if let Some((source, position)) = self.learn.finish()
            && let Some(control) = self.controls.get_mut(&source)
        {
            if let Some(reader) = &mut control.reader {
                reader.discard_before(self.learn.generation());
            }
            let physical = (!self.ports[&source.input].lost()).then_some(position);
            if control.position != physical {
                control.rearm(mix, physical);
            }
        }
        self.draft.take().expect("active MIDI Learn").target
    }

    fn confirm(
        &mut self,
        layers: &mut [Spec],
        mix: &Mix,
        replace: bool,
    ) -> Result<(), &'static str> {
        let Some(draft) = &self.draft else {
            return Err(USAGE);
        };
        let Some((source, _)) = self.learn.candidate().filter(|_| draft.previewed) else {
            return Err("Wait for a MIDI Learn preview before confirming.");
        };
        if self.ports[&source.input].lost() {
            self.finish(mix);
            return Err("MIDI Learn cancelled · controller disconnected.");
        }
        let target = &draft.target;
        let instrument = target.instrument;
        // Sine instruments have live targets only. In a VST3 rack, moving the
        // last assignment off a dedicated input could leave a gap on reopen.
        if let Some(layer) = layers.get_mut(instrument) {
            let old = layer.main_fader;
            layer.main_fader = MainFader::Pickup {
                input: source.input,
                channel: source.channel,
                cc: source.cc,
                from_db: target.from_db,
                to_db: target.to_db,
            };
            if let Err(error) = Spec::input_count(layers, mix) {
                layers[instrument].main_fader = old;
                return Err(error);
            }
        }

        // Release an empty subscription before claiming a new one. Preserve
        // every other source's reader and each unaffected target's Pickup.
        self.controls.retain(|key, control| {
            control.targets.retain(|linked| {
                if linked.instrument == instrument {
                    return false;
                }
                if replace && *key == source {
                    if let Some(layer) = layers.get_mut(linked.instrument) {
                        layer.main_fader = MainFader::Off;
                    }
                    return false;
                }
                true
            });
            if !control.targets.is_empty() || *key == source {
                return true;
            }
            if let Some(reader) = control.reader.take() {
                self.ports.get_mut(&key.input).unwrap().release(reader);
            }
            false
        });
        let control = self.controls.entry(source).or_default();
        if control.reader.is_none() {
            let port = self.ports.get_mut(&source.input).unwrap();
            control.reader = Some(port.watch(source.channel, source.cc));
        }
        // Arm the subscription before switching back to live movement.
        let mut target = self.finish(mix);
        let control = self.controls.get_mut(&source).unwrap();
        target.reset(mix, control.position);
        control.targets.push(target);
        println!(
            "MIDI Learn assigned · {source} → instrument {} main",
            instrument + 1
        );
        self.show(mix);
        Ok(())
    }
}
