//! Portable scene preferences. Only the starting pitch belongs in a rack.
use super::Mix;
use crate::audio::play::options::semitones;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    global_start: i8,
    scenes: Vec<Preferences>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preferences {
    pub remember_main: bool,
    pub remember_transpose: bool,
    start: Start,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum Start {
    Global,
    Fixed(i8),
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            remember_main: true,
            remember_transpose: false,
            start: Start::Global,
        }
    }
}

const RANGE: &str = "Choose a starting transpose from −48 to 48 semitones.";

fn toggle(value: &str) -> Result<bool, &'static str> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("Choose on or off for scene recall."),
    }
}

impl Mix {
    pub fn has_settings(&self) -> bool {
        self.settings.is_some()
    }

    pub(super) fn validate_settings(&self) -> Result<(), &'static str> {
        if let Some(settings) = &self.settings {
            if settings.scenes.len() != self.scenes.len().max(1) {
                return Err("Expected settings for every scene.");
            }
            if !(-48..=48).contains(&settings.global_start)
                || settings
                    .scenes
                    .iter()
                    .any(|p| matches!(p.start, Start::Fixed(n) if !(-48..=48).contains(&n)))
            {
                return Err(RANGE);
            }
        }
        Ok(())
    }

    pub(super) fn preferences(&self, index: usize) -> Preferences {
        self.settings
            .as_ref()
            .map(|s| s.scenes[index])
            .unwrap_or_default()
    }

    pub(super) fn global_start(&self) -> i8 {
        self.settings.as_ref().map_or(0, |s| s.global_start)
    }

    pub(super) fn starting_transpose(&self, index: usize) -> i8 {
        match self.preferences(index).start {
            Start::Global => self.global_start(),
            Start::Fixed(n) => n,
        }
    }

    pub(super) fn scene_index(&self, number: &str) -> Result<usize, &'static str> {
        number
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=self.scenes.len().max(1)).contains(n))
            .map(|n| n - 1)
            .ok_or("Choose a scene number from scenes.")
    }

    fn settings_mut(&mut self) -> &mut Settings {
        self.settings.get_or_insert_with(|| Settings {
            global_start: 0,
            scenes: vec![Preferences::default(); self.scenes.len().max(1)],
        })
    }

    pub fn set_global_start(&mut self, value: &str) -> Result<(), &'static str> {
        self.settings_mut().global_start = semitones(value).ok_or(RANGE)?;
        Ok(())
    }

    // Replacing the list keeps the global start. Scene numbers now refer to
    // new selections, so their settings start from the defaults.
    pub(super) fn reset_preferences(&mut self) {
        if let Some(settings) = &mut self.settings {
            settings.scenes = vec![Preferences::default(); self.scenes.len().max(1)];
        }
    }

    pub fn set_scene(&mut self, number: &str, key: &str, value: &str) -> Result<(), &'static str> {
        let index = self.scene_index(number)?;
        let mut prefs = self.preferences(index);
        match key {
            "remember-main" => prefs.remember_main = toggle(value)?,
            "remember-transpose" => prefs.remember_transpose = toggle(value)?,
            "start" => {
                prefs.start = match value {
                    "global" => Start::Global,
                    _ => Start::Fixed(semitones(value).ok_or(RANGE)?),
                }
            }
            _ => {
                return Err(
                    "Choose remember-main on|off, remember-transpose on|off or start global|N.",
                );
            }
        }
        self.settings_mut().scenes[index] = prefs;
        // Disabling recall discards that part of a previous visit. Leave
        // the active levels and pitch alone until the next actual switch.
        if let Some(memory) = self.memory.get_mut(&index) {
            if !prefs.remember_main {
                memory.main = None;
            }
            if !prefs.remember_transpose {
                memory.transpose = None;
            }
        }
        Ok(())
    }

    pub(super) fn describe_settings(&self, index: usize) -> String {
        let prefs = self.preferences(index);
        let state = |enabled| if enabled { "on" } else { "off" };
        let start = match prefs.start {
            Start::Global => format!("global ({})", self.global_start()),
            Start::Fixed(n) => n.to_string(),
        };
        format!(
            "start {start} · remember-main {} · remember-transpose {}",
            state(prefs.remember_main),
            state(prefs.remember_transpose)
        )
    }
}
