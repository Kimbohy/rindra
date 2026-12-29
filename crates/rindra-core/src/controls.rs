#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Curve {
    Linear,
    Soft,
    Hard,
    Fixed(u8),
}

/// Prepared mapping for all possible attack velocities. Zero means no attack.
#[derive(Clone, Debug)]
pub struct Velocity([u8; 128]);

impl Default for Velocity {
    fn default() -> Self {
        Self(std::array::from_fn(|i| i as u8))
    }
}

impl Velocity {
    /// Both limits are inclusive. A ramp starts at velocity 1 on the first
    /// accepted strike and rejoins the normal curve at the supplied end.
    pub fn new(min: u8, max: u8, ramp_end: Option<u8>, curve: Curve) -> Option<Self> {
        if min == 0
            || min > max
            || max > 127
            || ramp_end.is_some_and(|end| end <= min || end > max)
            || matches!(curve, Curve::Fixed(0 | 128..))
        {
            return None;
        }
        let mut table = [0; 128];
        for v in min..=max {
            let raw = match ramp_end {
                Some(end) if v < end => {
                    1.0 + f64::from(v - min) * f64::from(end - 1) / f64::from(end - min)
                }
                _ => f64::from(v),
            };
            let x = (raw - 1.0) / 126.0;
            let value = match curve {
                Curve::Linear => raw,
                Curve::Soft => 1.0 + 126.0 * x.sqrt(),
                Curve::Hard => 1.0 + 126.0 * x * x,
                Curve::Fixed(fixed) => f64::from(fixed),
            };
            table[v as usize] = value.round() as u8;
        }
        Some(Self(table))
    }

    pub fn map(&self, velocity: u8) -> Option<u8> {
        self.0.get(velocity as usize).copied().filter(|v| *v != 0)
    }
}

/// One absolute controller target. Linked faders have independent pickup states.
#[derive(Debug, Clone)]
pub struct Pickup {
    from: f32,
    to: f32,
    db: f32,
    previous: Option<u8>,
    marker: u8,
    anchor: Option<(u8, f32)>,
}

impl Pickup {
    /// Construct on recall or when the level is edited on screen. A disconnected
    /// fader has no previous position. Reject levels outside the assignment.
    pub fn new(from: f32, to: f32, db: f32, previous: Option<u8>) -> Option<Self> {
        if !(to - from).is_finite()
            || from == to
            || !(from.min(to)..=from.max(to)).contains(&db)
            || previous.is_some_and(|v| v > 127)
        {
            return None;
        }
        let marker = ((db - from) / (to - from) * 127.0).round() as u8;
        Some(Self {
            from,
            to,
            db,
            previous,
            marker,
            anchor: (previous == Some(marker)).then_some((marker, db)),
        })
    }

    pub fn waiting_for(&self) -> Option<u8> {
        self.anchor.is_none().then_some(self.marker)
    }

    pub fn update(&mut self, position: u8) -> f32 {
        if position > 127 || self.previous == Some(position) {
            return self.db;
        }
        let previous = self.previous.replace(position);
        if let Some((anchor, level)) = self.anchor {
            // Contact can itself be at an end after a skipped marker. Keep
            // that level on return. At other ends avoid rounding the result
            // of interpolation outside the assigned interval on recall.
            self.db = if position == anchor {
                level
            } else if position == 0 {
                self.from
            } else if position == 127 {
                self.to
            } else if position < anchor {
                level + (self.from - level) * (f32::from(anchor - position) / f32::from(anchor))
            } else {
                level + (self.to - level) * (f32::from(position - anchor) / f32::from(127 - anchor))
            };
            if position == 0 || position == 127 {
                self.anchor = Some((position, self.db));
            }
        } else if position == self.marker
            || previous.is_some_and(|old| (old < self.marker) != (position < self.marker))
        {
            // A controller may skip the marker. Capture its actual contact point.
            self.anchor = Some((position, self.db));
        }
        self.db
    }
}
