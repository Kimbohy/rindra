//! Rack-wide bindings for momentary scene switches. Only logical MIDI
//! sources and destinations are saved, never the current button state.
use super::Mix;
use crate::midi::Source;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::audio::play) struct SceneButton {
    source: Source,
    action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    Next,
    Previous,
    Select(usize),
}

impl SceneButton {
    pub fn parse(
        input: usize,
        channel: &str,
        cc: &str,
        target: &str,
    ) -> Result<Self, &'static str> {
        let usage = "Use --scene-cc INPUT CHANNEL CC next|previous|N.";
        let source = Source {
            input,
            channel: channel.parse().map_err(|_| usage)?,
            cc: cc.parse().map_err(|_| usage)?,
        };
        let action = match target {
            "next" => Action::Next,
            "previous" => Action::Previous,
            _ => Action::Select(
                target
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .ok_or(usage)?,
            ),
        };
        Ok(Self { source, action })
    }
}

impl Mix {
    pub fn scene_sources(&self) -> impl Iterator<Item = Source> + '_ {
        self.scene_buttons.iter().map(|button| button.source)
    }

    pub fn set_buttons(&mut self, buttons: Vec<SceneButton>) {
        self.scene_buttons = buttons;
    }

    pub(super) fn validate_buttons(&self) -> Result<(), &'static str> {
        let mut used = BTreeSet::new();
        for button in &self.scene_buttons {
            button.source.validate()?;
            if !used.insert(button.source) {
                return Err("Choose one scene action per input, channel and CC.");
            }
            if let Action::Select(index) = button.action
                && index >= self.scenes.len().max(1)
            {
                return Err("Scene button refers to an unknown scene.");
            }
        }
        Ok(())
    }

    pub(super) fn show_buttons(&self) {
        for button in &self.scene_buttons {
            let action = match button.action {
                Action::Next => "next".into(),
                Action::Previous => "previous".into(),
                Action::Select(index) => format!("scene {}", index + 1),
            };
            println!("Scene button · {} → {action}", button.source);
        }
    }

    pub(super) fn button_destination(&self, assignment: usize) -> Option<(usize, usize)> {
        let button = self.scene_buttons[assignment];
        let index = match button.action {
            Action::Next if self.current + 1 < self.scenes.len() => self.current + 1,
            Action::Previous if self.current > 0 => self.current - 1,
            Action::Select(index) => index,
            _ => {
                println!(
                    "Scene {} · end of list in this direction.",
                    self.current + 1
                );
                return None;
            }
        };
        Some((index, button.source.input))
    }
}
