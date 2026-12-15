//! The sampler deck's sequencer, as rekordbox's: a pattern of 1, 2 or 4 bars at the sampler
//! deck's tempo, recorded by playing the sampler slots while REC is on, played back on the
//! audio thread so each hit lands in time. Slots can be muted; MASTER makes the sampler deck
//! the sync leader of the decks.

use crate::control::{Behavior, Control, Registry};
use crossbeam_queue::ArrayQueue;
use std::sync::Arc;

/// Slots the sequencer plays: the sampler channels.
pub const SLOTS: usize = crate::NUM_SAMPLERS;

/// Most hits a pattern holds; recording past it is ignored (nothing allocates on the audio
/// thread).
pub const MAX_HITS: usize = 4096;

/// Hits snap to sixteenth notes when the sequencer quantizes.
const GRID: f64 = 0.25;

/// The sequencer's controls, group `[SamplerSequencer]`.
pub struct SeqControls {
    /// The sampler deck's tempo.
    pub bpm: Arc<Control>,
    /// Playing (also while recording).
    pub play: Arc<Control>,
    /// Recording: slots played now go into the pattern.
    pub rec: Arc<Control>,
    /// Length in bars: 1, 2 or 4.
    pub bars: Arc<Control>,
    /// Recorded hits snap to sixteenths.
    pub quantize: Arc<Control>,
    /// Slots whose hits are not played: one bit per slot.
    pub mute: Arc<Control>,
    /// The sampler deck leads the decks' sync.
    pub master: Arc<Control>,
    /// Where the pattern is, in beats from its start.
    pub beat: Arc<Control>,
}

impl SeqControls {
    pub(crate) fn new(r: &Registry) -> Self {
        let g = "[SamplerSequencer]";
        let ev = |item: &str, b: Behavior, d: f64| r.add(g, item, b, d, true);
        SeqControls {
            bpm: ev("bpm", Behavior::pot(20.0, 300.0), 120.0),
            play: ev("play", Behavior::TOGGLE, 0.0),
            rec: ev("rec", Behavior::TOGGLE, 0.0),
            bars: ev("bars", Behavior::Plain, 1.0),
            quantize: ev("quantize", Behavior::TOGGLE, 1.0),
            mute: ev("mute", Behavior::Plain, 0.0),
            master: ev("master", Behavior::TOGGLE, 0.0),
            beat: r.add(g, "beat", Behavior::Plain, 0.0, false),
        }
    }

    /// The pattern's length in beats.
    pub fn length(&self) -> f64 {
        let bars = self.bars.get().round();
        4.0 * if bars >= 4.0 { 4.0 } else if bars >= 2.0 { 2.0 } else { 1.0 }
    }
}

/// What the app tells the sequencer.
pub enum SeqCmd {
    /// A new pattern: (slot, beat) hits.
    Pattern(Arc<Vec<(u8, f64)>>),
    /// Forget a slot's hits.
    Erase(u8),
}

/// The audio-thread half.
pub(crate) struct SeqCore {
    pub c: Arc<SeqControls>,
    hits: Vec<(u8, f64)>,
    pos: f64,
    was_playing: bool,
    /// A hit just recorded ahead of the position: it already sounded, so it is not played again
    /// as the position passes it this time round.
    skip: Option<usize>,
    /// Hits recorded, for the app to keep.
    pub recorded: Arc<ArrayQueue<(u8, f64)>>,
}

impl SeqCore {
    pub fn new(c: Arc<SeqControls>, recorded: Arc<ArrayQueue<(u8, f64)>>) -> Self {
        SeqCore { c, hits: Vec::with_capacity(MAX_HITS), pos: 0.0, was_playing: false, skip: None, recorded }
    }

    pub fn command(&mut self, cmd: SeqCmd, trash: &mut dyn FnMut(Arc<Vec<(u8, f64)>>)) {
        match cmd {
            SeqCmd::Pattern(p) => {
                self.hits.clear();
                self.hits.extend(p.iter().take(MAX_HITS).copied());
                self.skip = None;
                trash(p);
            }
            SeqCmd::Erase(slot) => {
                self.hits.retain(|h| h.0 != slot);
                self.skip = None;
            }
        }
    }

    pub fn playing(&self) -> bool {
        self.c.play.get_bool()
    }

    /// The position as a fraction of a beat, while it plays (for sync).
    pub fn beat(&self) -> Option<f64> {
        self.playing().then(|| self.pos.rem_euclid(1.0))
    }

    /// A slot was played: while recording, it goes into the pattern.
    pub fn played(&mut self, slot: u8) {
        if !(self.c.rec.get_bool() && self.playing()) || self.hits.len() >= MAX_HITS {
            return;
        }
        let len = self.c.length();
        let mut t = self.pos;
        if self.c.quantize.get_bool() {
            t = (t / GRID).round() * GRID;
        }
        let t = t.rem_euclid(len);
        if self.hits.iter().any(|h| h.0 == slot && (h.1 - t).abs() < 1e-6) {
            return;
        }
        self.hits.push((slot, t));
        if t > self.pos {
            self.skip = Some(self.hits.len() - 1);
        }
        let _ = self.recorded.push((slot, t));
    }

    /// Frames from now to the next hit after the position (so a block can end there and the hit
    /// start exactly on its frame); None when nothing plays.
    pub fn frames_to_next(&self, rate: u32) -> Option<usize> {
        if !self.playing() || self.hits.is_empty() {
            return None;
        }
        let len = self.c.length();
        let ahead = self
            .hits
            .iter()
            .map(|h| if h.1 > self.pos + 1e-9 { h.1 - self.pos } else { h.1 + len - self.pos })
            .fold(f64::INFINITY, f64::min);
        let frames = ahead * 60.0 / self.c.bpm.get().max(1.0) * f64::from(rate);
        // Rounded down: the block stops at or just before the hit, which then starts the next
        // block (rounded up, it would fall at the end of this one and sound a block early).
        Some((frames.floor() as usize).max(1))
    }

    /// Move on by `frames`; call `hit` for each slot whose hit falls in them.
    pub fn advance(&mut self, frames: usize, rate: u32, mut hit: impl FnMut(u8)) {
        let playing = self.playing();
        if !playing {
            if self.was_playing {
                self.pos = 0.0;
                self.c.beat.publish(0.0);
            }
            self.was_playing = false;
            return;
        }
        let len = self.c.length();
        self.was_playing = true;
        let step = frames as f64 / f64::from(rate.max(1)) * self.c.bpm.get().max(1.0) / 60.0;
        let (a, b) = (self.pos, self.pos + step);
        let mute = self.c.mute.get() as u64;
        for (k, &(slot, t)) in self.hits.iter().enumerate() {
            let inside = (t >= a && t < b) || (b >= len && t < b - len);
            if !inside || mute >> slot & 1 == 1 {
                continue;
            }
            if self.skip == Some(k) {
                self.skip = None;
                continue;
            }
            hit(slot);
        }
        self.pos = if b >= len { b - len } else { b };
        self.c.beat.publish(self.pos);
    }
}
