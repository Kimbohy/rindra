//! Per-layer velocity controls. Only the controls travel with a rack.
use rindra_core::{Curve, Velocity};
use serde::{Deserialize, Serialize};
use std::fmt;

// Keep the rack encoding in the player and the MIDI core dependency-free.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Curve", rename_all = "lowercase")]
enum SavedCurve {
    Linear,
    Soft,
    Hard,
    Fixed(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Response {
    #[serde(with = "SavedCurve")]
    pub curve: Curve,
    pub ramp_end: Option<u8>,
}

impl Default for Response {
    fn default() -> Self {
        Self {
            curve: Curve::Linear,
            ramp_end: None,
        }
    }
}

impl Response {
    pub fn validate(self, [min, max]: [u8; 2]) -> Result<(), &'static str> {
        if let Curve::Fixed(value) = self.curve {
            if !(1..=127).contains(&value) {
                return Err("Fixed velocity must be from 1 to 127.");
            }
            if self.ramp_end.is_some() {
                return Err("Fixed velocity cannot use a velocity ramp.");
            }
        }
        if let Some(end) = self.ramp_end {
            if min == 1 {
                return Err("A velocity ramp needs a velocity minimum above 1.");
            }
            if end <= min || end > max {
                return Err("End the velocity ramp above the minimum and at or below the maximum.");
            }
        }
        Ok(())
    }

    pub fn prepare(self, [min, max]: [u8; 2]) -> Velocity {
        Velocity::new(min, max, self.ramp_end, self.curve).expect("validated velocity settings")
    }
}

impl fmt::Display for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let curve = match self.curve {
            Curve::Linear => "linear",
            Curve::Soft => "soft",
            Curve::Hard => "hard",
            Curve::Fixed(value) => return write!(f, "fixed {value}"),
        };
        match self.ramp_end {
            Some(end) => write!(f, "{curve}, gradual to {end}"),
            None => write!(f, "{curve}, immediate"),
        }
    }
}
