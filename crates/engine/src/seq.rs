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
    /// Recorded hits snap to multiples of `grid`.
    pub quantize: Arc<Control>,
    /// In beats; 0: they do not snap ([`crate::quantize`]).
    pub grid: Arc<Control>,
    /// Slots whose hits are not played: one bit per slot.
    pub mute: Arc<Control>,
    /// The sampler deck leads the decks' sync.
    pub master: Arc<Control>,
    /// The sequence keeps to Ableton Link's beat while Link is on.
    pub link: Arc<Control>,
    /// The metronome, on the sequence's beats, or a playing deck's while it does not play.
    pub metronome: Arc<Control>,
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
            grid: crate::quantize::QuantizeControls::new(r).sequencer,
            mute: ev("mute", Behavior::Plain, 0.0),
            master: ev("master", Behavior::TOGGLE, 0.0),
            link: ev("rekordcraft_link", Behavior::TOGGLE, 0.0),
            metronome: ev("metronome", Behavior::TOGGLE, 0.0),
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

/// The sampler's metronome: a click on each beat as it goes by.
#[derive(Default)]
pub(crate) struct Clicker {
    /// The beat last clicked, and the position last seen.
    last: Option<(f64, f64)>,
    /// Beats gone by since the last click.
    since: f64,
    /// The click sounding: phase, pitch in Hz, level.
    sound: Option<(f32, f32, f32)>,
}

impl Clicker {
    /// Add the clicks to `out`. `now` is where the beats are at its start (in beats) and their
    /// tempo; `down` tells whether a beat is a bar's first; `click` is the pitch of those and of
    /// the others, and the level.
    pub fn run(&mut self, out: &mut [f32], rate: u32, now: Option<(f64, f64)>, down: impl Fn(f64) -> bool, (hi, lo, gain): (f32, f32, f32)) {
        let rate = rate.max(1);
        if now.is_none() {
            self.last = None;
            self.since = f64::INFINITY;
        }
        let step = now.map_or(0.0, |(_, bpm)| bpm / 60.0 / f64::from(rate));
        let turn = std::f32::consts::TAU / rate as f32;
        let decay = (-1.0 / (rate as f32 * 0.012)).exp();
        for (i, o) in out.chunks_exact_mut(2).enumerate() {
            if let Some((from, _)) = now {
                let at = from + i as f64 * step;
                let beat = at.floor();
                // On a beat, not somewhere after it (started or moved there); again on the same
                // one when a loop came back to it.
                let new = self.last.is_none_or(|(last, before)| beat != last || at < before - 0.5);
                self.since += step;
                if new && at - beat < 0.02 {
                    // A loop's end that falls inside a block was clicked already as the next
                    // beat: its start is the same moment.
                    if self.since > 0.2 {
                        self.sound = Some((0.0, if down(beat) { hi } else { lo }, gain));
                        self.since = 0.0;
                    }
                    self.last = Some((beat, at));
                } else if let Some(l) = &mut self.last {
                    l.1 = at;
                }
            }
            if let Some((phase, hz, g)) = self.sound {
                let v = phase.sin() * g;
                o[0] += v;
                o[1] += v;
                self.sound = (g > 0.002).then_some((phase + hz * turn, hz, g * decay));
            }
        }
    }
}

/// The audio-thread half.
pub(crate) struct SeqCore {
    pub c: Arc<SeqControls>,
    hits: Vec<(u8, f64)>,
    pos: f64,
    was_playing: bool,
    /// Its speed against `bpm`: a little off 1 while it catches up with Link's beat.
    speed: f64,
    /// A hit just recorded ahead of the position: it already sounded, so it is not played again
    /// as the position passes it this time round.
    skip: Option<usize>,
    /// Hits recorded, for the app to keep.
    pub recorded: Arc<ArrayQueue<(u8, f64)>>,
}

impl SeqCore {
    pub fn new(c: Arc<SeqControls>, recorded: Arc<ArrayQueue<(u8, f64)>>) -> Self {
        SeqCore { c, hits: Vec::with_capacity(MAX_HITS), pos: 0.0, was_playing: false, speed: 1.0, skip: None, recorded }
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

    /// The position in beats from the pattern's start, while it plays.
    pub fn place(&self) -> Option<f64> {
        self.playing().then_some(self.pos)
    }

    /// A slot was played: while recording, it goes into the pattern.
    pub fn played(&mut self, slot: u8) {
        if !(self.c.rec.get_bool() && self.playing()) || self.hits.len() >= MAX_HITS {
            return;
        }
        let len = self.c.length();
        let mut t = self.pos;
        let grid = self.c.grid.get();
        if self.c.quantize.get_bool() && grid > 0.0 {
            t = (t / grid).round() * grid;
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
        let frames = ahead * 60.0 / (self.c.bpm.get().max(1.0) * self.speed) * f64::from(rate);
        // Rounded down: the block stops at or just before the hit, which then starts the next
        // block (rounded up, it would fall at the end of this one and sound a block early).
        Some((frames.floor() as usize).max(1))
    }

    /// Move on by `frames`; call `hit` for each slot whose hit falls in them. `link` is Ableton
    /// Link's tempo and beat, while it is on.
    pub fn advance(&mut self, frames: usize, rate: u32, link: Option<(f64, f64)>, mut hit: impl FnMut(u8)) {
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
        let started = !std::mem::replace(&mut self.was_playing, true);
        self.speed = 1.0;
        if let Some((_, beat)) = link.filter(|_| self.c.link.get_bool()) {
            // How far Link's beat is ahead, by the shortest way.
            let e = (beat - self.pos + 0.5).rem_euclid(1.0) - 0.5;
            if started && e < 0.0 {
                // The pattern begins on the beat about to come.
                self.pos = len + e;
            } else {
                self.speed = 1.0 + (e * 0.5).clamp(-0.03, 0.03);
            }
        }
        let step = frames as f64 / f64::from(rate.max(1)) * self.c.bpm.get().max(1.0) * self.speed / 60.0;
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

/// A sampler slot as a rendered sequence hears it ([`render`]).
#[derive(Clone)]
pub struct SeqSlot {
    /// The slot's number, from 0.
    pub slot: u8,
    /// Stereo, interleaved, at `rate`.
    pub samples: Arc<Vec<f32>>,
    pub rate: u32,
    pub gain: f64,
    /// Where it starts, in milliseconds.
    pub start: f64,
    /// Loop, not One Shot.
    pub looping: bool,
    /// Master Tempo, for a slot whose `speed` is not 1.
    pub keylock: bool,
    pub speed: f64,
}

/// One pass of a sequence of `beats` beats as stereo samples at `rate`, for a deck (SEQUENCE
/// LOAD). An engine of its own plays it, so it sounds as the sampler does (without the sampler's
/// fader and effects), and plays it once before the pass that is kept: what rings on past the
/// end is then heard at the start, and the pass loops without a seam. Not for the audio thread.
pub fn render(slots: &[SeqSlot], hits: &[(u8, f64)], bpm: f64, beats: f64, rate: u32) -> Vec<f32> {
    let frames = (beats * 60.0 / bpm.max(1.0) * f64::from(rate)).round().max(1.0) as usize;
    let (engine, mut core) = crate::Engine::offline();
    for s in slots {
        let ch = crate::Channel::Sampler(s.slot + 1);
        engine.send(ch, crate::deck::DeckCmd::Load { samples: s.samples.clone(), rate: s.rate });
        let c = engine.deck(ch);
        for (c, v) in [(&c.pregain, s.gain), (&c.start_point, s.start), (&c.repeat, f64::from(u8::from(s.looping))), (&c.keylock, f64::from(u8::from(s.keylock))), (&c.rate_ratio, s.speed)] {
            engine.set(c, v);
        }
    }
    let q = &engine.seq;
    // A pass is a whole number of frames.
    engine.set(&q.bpm, beats * 60.0 * f64::from(rate) / frames as f64);
    engine.set(&q.bars, beats / 4.0);
    engine.send_seq(SeqCmd::Pattern(Arc::new(hits.iter().filter(|h| slots.iter().any(|s| s.slot == h.0)).copied().collect())));
    engine.set_record_source(5);
    let (mut buf, mut out) = (vec![0.0; 2 * 4096], Vec::with_capacity(frames));
    engine.set(&q.play, 1.0);
    for pass in 0..2 {
        engine.set_recording(pass == 1);
        let mut left = frames;
        while left > 0 {
            let n = left.min(4096);
            core.process(&mut buf[..2 * n], 2, rate);
            engine.take_recorded(&mut out);
            left -= n;
        }
    }
    let mut out = out.concat();
    // Turned down if it would clip in a file; the live mix has a limiter for that.
    let peak = out.iter().fold(0f32, |m, x| m.max(x.abs()));
    if peak > 1.0 {
        out.iter_mut().for_each(|x| *x /= peak);
    }
    out
}
