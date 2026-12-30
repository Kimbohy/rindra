//! One pending Main fader or button. Only confirmed mappings reach the rack.
use super::super::buttons::{Action, ButtonTarget};
use super::{MainFader, MidiControls, Mix, Spec, Target};
use crate::midi::Source;

enum Proposal {
    Main(Target),
    Button(ButtonTarget),
}

pub(super) struct Draft {
    target: Proposal,
    previewed: bool,
}

const USAGE: &str = "Use learn N [FROM_DB TO_DB], learn scene next|previous|N, learn panic, learn confirm, learn replace or learn cancel.";

impl MidiControls {
    pub(in crate::audio::play::mix) fn command(
        &mut self,
        layers: &mut [Spec],
        mix: &mut Mix,
        args: &[&str],
    ) -> Result<(), &'static str> {
        match args {
            ["cancel"] if self.draft.is_some() => {
                self.finish(mix);
                println!("MIDI Learn cancelled.");
                Ok(())
            }
            ["confirm" | "replace"] => self.confirm(layers, mix, args[0] == "replace"),
            _ if self.draft.is_some() => {
                Err("Already learning. Type learn cancel before choosing another target.")
            }
            ["scene", _] | ["panic"] => {
                let action = if let ["scene", name] = args {
                    let scene = Action::parse(name)?;
                    scene.validate(mix)?;
                    ButtonTarget::Scene(scene)
                } else {
                    ButtonTarget::Panic
                };
                self.draft = Some(Draft {
                    target: Proposal::Button(action),
                    previewed: false,
                });
                self.learn.arm_button();
                println!(
                    "MIDI Learn armed · {action} · press a momentary button or type learn cancel"
                );
                Ok(())
            }
            [number] | [number, _, _] => {
                let number = number
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=self.instruments).contains(n))
                    .ok_or(USAGE)?;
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
                    target: Proposal::Main(target),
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
        let Some((source, position)) = self.learn.candidate() else {
            match &draft.target {
                Proposal::Main(target) => println!(
                    "MIDI Learn · waiting for a fader for instrument {}",
                    target.instrument + 1
                ),
                Proposal::Button(action) => {
                    println!("MIDI Learn · waiting for a press for {action}")
                }
            }
            return;
        };
        println!("MIDI Learn detected · {source} · position {position}");
        if let Some(control) = self.controls.get(&source) {
            println!("Existing assignments for this control");
            for linked in &control.targets {
                linked.show(mix);
            }
        } else if let Some(action) = mix.button_action(source) {
            println!("Existing scene button · {action}");
        } else {
            println!("No existing assignments for this control.");
        }
        let target = match &draft.target {
            Proposal::Button(action) => {
                let kind = match action {
                    ButtonTarget::Scene(_) => "scene",
                    ButtonTarget::Panic => "Panic",
                };
                println!("Proposed {kind} button · {source} → {action}");
                if self.controls.contains_key(&source) || mix.button_action(source).is_some() {
                    println!(
                        "Type learn replace to remove the existing assignments or learn cancel."
                    );
                } else {
                    println!("Type learn confirm to assign this button or learn cancel.");
                }
                return;
            }
            Proposal::Main(target) => target,
        };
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

    fn finish(&mut self, mix: &Mix) -> Option<Proposal> {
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
        self.draft.take().map(|draft| draft.target)
    }

    fn confirm(
        &mut self,
        layers: &mut [Spec],
        mix: &mut Mix,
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
        let target = match &draft.target {
            Proposal::Button(action) => {
                if !replace
                    && (self.controls.contains_key(&source) || mix.button_action(source).is_some())
                {
                    return Err("Control already assigned. Type learn replace or learn cancel.");
                }
                return self.assign_button(layers, mix, source, *action);
            }
            Proposal::Main(target) => target,
        };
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
            if let Err(error) = Spec::input_count(layers, mix.button_sources()) {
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
        let Some(Proposal::Main(mut target)) = self.finish(mix) else {
            return Err(USAGE);
        };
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

    fn assign_button(
        &mut self,
        layers: &mut [Spec],
        mix: &mut Mix,
        source: Source,
        action: ButtonTarget,
    ) -> Result<(), &'static str> {
        // Replacing linked faders keeps their input in use. A newly learned
        // spare input must still follow the other rack inputs without gaps.
        if !layers.is_empty() {
            Spec::input_count(layers, mix.button_sources().chain([source]))?;
        }
        // Publish before ending capture. While the button is held, further
        // down messages still belong to the same physical press.
        let port = self
            .ports
            .get_mut(&source.input)
            .ok_or("Missing controller input.")?;
        self.buttons.assign(source, action.kind())?;
        if let Some(control) = self.controls.remove(&source) {
            for target in control.targets {
                if let Some(layer) = layers.get_mut(target.instrument) {
                    layer.main_fader = MainFader::Off;
                }
            }
            if let Some(reader) = control.reader {
                port.release(reader);
            }
        }
        mix.assign_button(source, action);
        self.finish(mix);
        println!("MIDI Learn assigned · {source} → {action}");
        Ok(())
    }
}
