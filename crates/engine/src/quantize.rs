//! Quantize: where points are set, and how jumps and reverse keep to the beat. The beat lengths
//! and the mode are the user's (rekordbox's Preferences › Controller › Others), one set for all
//! decks; a deck's Q turns them on for it.
//!
//! A jump while playing keeps the beat in one of two ways: at once, landing as far from the point
//! as the play position is from the nearest beat like it (so a little before the point when
//! pressed early), or, with `wait`, on the point itself when playback reaches that beat.

use crate::control::{Behavior, Control, Registry};
use crate::deck::Deck;
use std::sync::Arc;

/// The settings: beat lengths in beats, 0 for off.
pub struct QuantizeControls {
    /// Jumps wait for the beat, rather than land in time at once.
    pub wait: Arc<Control>,
    /// Where cue points, hot cues and loop points are set.
    pub snap: Arc<Control>,
    pub hotcue: Arc<Control>,
    /// Loops: a hot cue that holds one, RELOOP, a beat loop's start, the sampler's Loop slots.
    pub looping: Arc<Control>,
    pub reverse: Arc<Control>,
    /// Hits recorded by the sampler's sequencer.
    pub sequencer: Arc<Control>,
}

impl QuantizeControls {
    /// The same controls each time.
    pub(crate) fn new(r: &Registry) -> Self {
        let c = |item: &str, d: f64| {
            r.add(
                "[Master]",
                &format!("rekordcraft_quantize_{item}"),
                Behavior::Plain,
                d,
                false,
            )
        };
        QuantizeControls {
            wait: c("wait", 0.0),
            snap: c("snap", 1.0),
            hotcue: c("hotcue", 0.25),
            looping: c("loop", 1.0),
            reverse: c("reverse", 1.0),
            sequencer: c("sequencer", 0.25),
        }
    }
}

/// A jump waiting for its beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wait {
    HotCue(usize),
    Reloop,
    LoopIn,
}

/// `x` taken into -unit/2 … unit/2 by whole units.
fn centred(x: f64, unit: f64) -> f64 {
    let d = x.rem_euclid(unit);
    if d > unit / 2.0 {
        d - unit
    } else {
        d
    }
}

/// The longest of `unit`, its half, its quarter … that fits in `length`.
fn fitting(mut unit: f64, length: f64) -> f64 {
    while unit > length + 1e-6 && unit > 1.0 / 1024.0 {
        unit /= 2.0;
    }
    unit
}

impl Deck {
    /// The beat length of a kind of quantize; None while Q or it is off.
    fn unit(&self, kind: &Control) -> Option<f64> {
        let u = kind.get();
        (self.c.quantize.get_bool() && u > 0.0).then_some(u)
    }

    fn snapped(&self, pos: f64, unit: Option<f64>) -> f64 {
        unit.and_then(|u| self.beat_pos((self.beat_index(pos)? / u).round() * u))
            .unwrap_or(pos)
    }

    /// Where a point set at `pos` goes (SNAP).
    pub(crate) fn quantized(&self, pos: f64) -> f64 {
        self.snapped(pos, self.unit(&self.c.q.snap))
    }

    /// Where a beat loop set at `pos` starts.
    pub(crate) fn loop_start_at(&self, pos: f64) -> f64 {
        self.snapped(pos, self.unit(&self.c.q.looping))
    }

    /// Where a jump to `a` lands to stay in time by `unit`; with a loop's end, inside the loop.
    fn in_time(&self, a: f64, end: Option<f64>, unit: f64) -> Option<f64> {
        let (now, at) = (self.beat_index(self.pos())?, self.beat_index(a)?);
        let to = match end {
            Some(b) => at + (now - at).rem_euclid(fitting(unit, self.beat_index(b)? - at)),
            None => at + centred(now - at, unit),
        };
        // Before the track's start: the same place in the next one.
        self.beat_pos(to).and_then(|p| {
            if p < 0.0 {
                self.beat_pos(to + unit)
            } else {
                Some(p)
            }
        })
    }

    /// Jump to `to` as a quantized jump does: a deck in sync stays where it lands in the beat.
    fn land(&mut self, to: f64) {
        if let (Some(from), Some(i)) = (self.beat_index(self.pos()), self.beat_index(to)) {
            self.perf.sync.offset = (self.perf.sync.offset + i - from).rem_euclid(1.0);
        }
        self.jump(to);
    }

    /// Where a waiting jump goes, its loop's end, and its beat length.
    fn wait_target(&self, w: Wait) -> Option<(f64, Option<f64>, Option<f64>)> {
        let q = &self.c.q;
        let (a, b) = match w {
            Wait::HotCue(i) => self.hotcue(i)?,
            Wait::Reloop | Wait::LoopIn => self.loop_markers().map(|(a, b)| (a, Some(b)))?,
        };
        let kind = if b.is_some() { &q.looping } else { &q.hotcue };
        Some((
            a,
            b,
            self.unit(kind)
                .filter(|_| self.is_playing() && self.beat_index(a).is_some()),
        ))
    }

    /// Call a hot cue, RELOOP or go to the loop in: at once, or when its beat comes.
    pub(crate) fn launch(&mut self, w: Wait) {
        let Some((a, b, unit)) = self.wait_target(w) else {
            return;
        };
        self.perf.wait = None;
        match unit {
            Some(_) if self.c.q.wait.get_bool() => {
                self.perf.wait = Some(w);
                return;
            }
            Some(u) => {
                let to = self.in_time(a, b, u).unwrap_or(a);
                self.land(to);
            }
            None => {
                self.perf.sync.realign = true;
                self.jump(a);
            }
        }
        self.launched(w, a, b);
    }

    fn launched(&mut self, w: Wait, a: f64, b: Option<f64>) {
        if let (Some(b), true) = (b, w != Wait::LoopIn) {
            self.set_loop_pub(Some((a, b)));
        }
    }

    /// Output frames until the beat index's distance from `at` is a multiple of `unit`, the way
    /// the deck plays now.
    fn frames_to(&self, at: f64, unit: f64, out_rate: u32) -> Option<f64> {
        let step = f64::from(self.rate) / f64::from(out_rate.max(1)) * self.speed();
        let now = self.beat_index(self.pos())?;
        if step == 0.0 {
            return Some(f64::INFINITY);
        }
        let dir = step.signum();
        let left = ((at - now) * dir).rem_euclid(unit);
        let frames = |beats: f64| Some((self.beat_pos(now + dir * beats)? - self.pos()) / step);
        // Just past it, by less than a frame: that is the one.
        if frames(left - unit)? > -0.5 {
            return Some(0.0);
        }
        let mut n = frames(left)?;
        // Out of a loop that ends before: at its end.
        if let (Some((a, b)), true) = (self.looping(), self.perf.wait.is_some()) {
            let end = if dir > 0.0 { b } else { a };
            n = n.min(((end - self.pos()) / step).max(0.0));
        }
        Some(n)
    }

    /// Output frames until a waiting jump or change of direction, for a block to end there.
    pub(crate) fn frames_to_beat(&self, out_rate: u32) -> Option<f64> {
        if !self.is_playing() {
            return None;
        }
        let jump = self.perf.wait.and_then(|w| {
            let (a, _, unit) = self.wait_target(w)?;
            self.frames_to(self.beat_index(a)?, unit?, out_rate)
        });
        let turn = self
            .unit(&self.c.q.reverse)
            .filter(|_| self.turn_waits())
            .and_then(|u| self.frames_to(0.0, u, out_rate));
        match (jump, turn) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// REVERSE was turned on and may have to wait. SLIP REVERSE does not: it goes back to the
    /// timeline by itself.
    fn turn_waits(&self) -> bool {
        self.c.reverse.get_bool() && !self.perf.turned && self.is_playing() && !self.perf.slip_temp
    }

    /// Before a block: the jump or change of direction whose beat has come.
    pub(crate) fn quantize_tick(&mut self, out_rate: u32) {
        if let Some(w) = self.perf.wait {
            let target = if self.is_playing() {
                self.wait_target(w)
            } else {
                None
            };
            match target {
                // Stopped, or the point is gone.
                None => self.perf.wait = None,
                Some((a, b, unit)) => {
                    let left = unit.and_then(|u| self.frames_to(self.beat_index(a)?, u, out_rate));
                    if left.is_none_or(|n| n < 1.0) {
                        self.perf.wait = None;
                        self.land(a);
                        self.launched(w, a, b);
                    }
                }
            }
        }
        let want = self.c.reverse.get_bool();
        if want && !self.perf.turned {
            let left = self
                .unit(&self.c.q.reverse)
                .filter(|_| self.turn_waits())
                .and_then(|u| self.frames_to(0.0, u, out_rate));
            if left.is_none_or(|n| n < 1.0) {
                self.perf.turned = true;
                self.perf.turned_at = self.beat_index(self.pos());
            }
        } else if !want && self.perf.turned {
            self.perf.turned = false;
            // Slip puts it back on its timeline.
            if self.is_playing() && self.perf.slip_pos.is_none() {
                self.forward_in_time();
            }
        }
    }

    /// Forward again after REVERSE: moved by up to half a beat length, to where the beats go on
    /// as if it had not turned.
    fn forward_in_time(&mut self) {
        let (Some(u), Some(now), Some(turned)) = (
            self.unit(&self.c.q.reverse),
            self.beat_index(self.pos()),
            self.perf.turned_at,
        ) else {
            return;
        };
        // As far past the turn as it is before it now.
        let on = 2.0 * turned - now;
        let mut to = now + centred(on - now, u);
        if let Some((a, b)) = self
            .looping()
            .and_then(|(a, b)| Some((self.beat_index(a)?, self.beat_index(b)?)))
        {
            to = a + (to - a).rem_euclid((b - a).max(1e-6));
        }
        if let Some(p) = self.beat_pos(to).filter(|p| *p >= 0.0) {
            self.perf.sync.offset =
                (self.perf.sync.offset + ((to - on) / u).round() * u).rem_euclid(1.0);
            self.jump(p);
        }
    }

    /// A Loop slot of the sampler, just started while the beat is at `beat` (at `bpm`): in time
    /// at once, that far into the sample.
    pub(crate) fn start_in_time(&mut self, beat: f64, bpm: f64, unit: f64) {
        let per_beat = 60.0 / bpm.max(1.0) * f64::from(self.rate) * self.c.rate_ratio.get();
        let length = self.c.track_samples.get() / 2.0 - self.pos();
        if per_beat <= 0.0 || length <= 0.0 {
            return;
        }
        let unit = fitting(unit, length / per_beat);
        self.jump(self.pos() + beat.rem_euclid(unit) * per_beat);
    }
}
