//! Soft takeover: a knob whose position does not match the control's value is ignored until
//! it reaches it, so moving it does not make the value jump. Mixxx's `SoftTakeover`
//! (`src/controllers/softtakeover.cpp`, GPL-2.0-or-later).

use rekordcraft_engine::control::{Behavior, Control};

/// Parameter distance that counts as "far".
const THRESHOLD: f64 = 3.0 / 128.0;
/// A value arriving sooner than this after the last accepted one is never ignored.
const OVERRIDE_MS: f64 = 50.0;

/// One control's soft takeover. Times are milliseconds from any fixed start; 0 stands for
/// "ignore the next value", as in Mixxx.
#[derive(Clone, Debug, Default)]
pub struct SoftTakeover {
    time: f64,
    prev: f64,
}

/// Soft takeover works on knobs and faders only (Mixxx's `ControlPotmeter`).
pub fn applies(c: &Control) -> bool {
    matches!(c.behavior, Behavior::Pot { .. } | Behavior::PotInv { .. } | Behavior::Log { .. } | Behavior::AudioTaper { .. })
}

impl SoftTakeover {
    /// Whether to ignore a new parameter for a control now at `current`. `now` must be well
    /// above `OVERRIDE_MS`.
    pub fn ignore(&mut self, now: f64, current: f64, new: f64) -> bool {
        let mut ignore = false;
        if self.time == 0.0 {
            ignore = true;
            self.time = 1.0;
        } else if now - self.time > OVERRIDE_MS {
            let difference = current - new;
            let prev_diff = current - self.prev;
            if ((prev_diff < 0.0 && difference < 0.0) || (prev_diff > 0.0 && difference > 0.0))
                && difference.abs() > THRESHOLD
                && prev_diff.abs() > THRESHOLD
            {
                ignore = true;
            }
        }
        if !ignore {
            self.time = now;
        }
        self.prev = new;
        ignore
    }

    pub fn ignore_next(&mut self) {
        self.time = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_knob_waits_until_it_crosses() {
        let mut st = SoftTakeover::default();
        let t = 10_000.0;
        // The first value after enabling is dropped.
        assert!(st.ignore(t, 0.5, 0.1));
        // Far below, still below, later: ignored.
        assert!(st.ignore(t + 100.0, 0.5, 0.12));
        // Crossed to the other side: taken.
        assert!(!st.ignore(t + 200.0, 0.5, 0.55));
        // Close values are always taken.
        assert!(!st.ignore(t + 300.0, 0.55, 0.56));
    }
}
