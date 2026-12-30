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
pub(super) enum Action {
    Next,
    Previous,
    Select(usize),
}

impl Action {
    pub(super) fn parse(target: &str) -> Result<Self, &'static str> {
        match target {
            "next" => Ok(Self::Next),
            "previous" => Ok(Self::Previous),
            _ => target
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .map(Self::Select)
                .ok_or("Choose next, previous or a scene number."),
        }
    }

    pub(super) fn validate(self, mix: &Mix) -> Result<(), &'static str> {
        if let Self::Select(index) = self
            && index >= mix.scenes.len().max(1)
        {
            return Err("Scene button refers to an unknown scene.");
        }
        Ok(())
    }
}

impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Next => f.write_str("next"),
            Self::Previous => f.write_str("previous"),
            Self::Select(index) => write!(f, "scene {}", index + 1),
        }
    }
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
        let action = Action::parse(target)?;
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
            button.action.validate(self)?;
        }
        Ok(())
    }

    pub(super) fn show_buttons(&self) {
        for button in &self.scene_buttons {
            println!("Scene button · {} → {}", button.source, button.action);
        }
    }

    pub(super) fn button_action(&self, source: Source) -> Option<Action> {
        self.scene_buttons
            .iter()
            .find(|b| b.source == source)
            .map(|b| b.action)
    }

    pub(super) fn assign_button(&mut self, source: Source, action: Action) {
        if let Some(button) = self.scene_buttons.iter_mut().find(|b| b.source == source) {
            button.action = action;
        } else {
            self.scene_buttons.push(SceneButton { source, action });
        }
    }

    pub(super) fn button_destination(&self, source: Source) -> Option<usize> {
        let index = match self.button_action(source)? {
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
        Some(index)
    }
}
