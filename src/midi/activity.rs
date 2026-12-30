//! One recent message per physical input, independent of all playback queues.
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub(super) struct Activity {
    opened: Instant,
    latest: AtomicU64,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            opened: Instant::now(),
            latest: AtomicU64::new(0),
        }
    }
}

impl Activity {
    pub(super) fn record(&self, at: Instant, bytes: &[u8]) {
        let &[status, key @ 0..=127, value @ 0..=127] = bytes else {
            return;
        };
        match status >> 4 {
            8 | 9 => (),
            11 if key < 120 => (),
            _ => return,
        }
        // Forty bits of milliseconds and three bytes fit in one read. The
        // timestamp uses the existing arrival clock, even during MIDI Learn.
        let ms = at.saturating_duration_since(self.opened).as_millis() as u64;
        let message = u32::from_be_bytes([0, status, key, value]);
        self.latest
            .store((ms << 24) | u64::from(message), Ordering::Relaxed);
    }

    pub(super) fn recent(&self, now: Instant, window: Duration) -> rindra_control::Activity {
        use rindra_control::Activity as Event;

        let word = self.latest.load(Ordering::Relaxed);
        let elapsed = now.saturating_duration_since(self.opened);
        if word == 0 || elapsed.saturating_sub(Duration::from_millis(word >> 24)) >= window {
            return Event::Idle;
        }
        let [_, status, key, value] = (word as u32).to_be_bytes();
        let channel = (status & 15) + 1;
        match (status >> 4, key, value) {
            (8, _, _) | (9, _, 0) => Event::NoteOff { channel, key },
            (9, _, _) => Event::NoteOn {
                channel,
                key,
                velocity: value,
            },
            (_, 64, _) => Event::Sustain { channel, value },
            _ => Event::ControlChange {
                channel,
                cc: key,
                value,
            },
        }
    }
}
