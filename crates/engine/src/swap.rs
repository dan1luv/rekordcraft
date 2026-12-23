//! GROOVE CIRCUIT's DRUM SWAP: up to eight drum loops on a deck that play instead of the track's
//! drums (SINGLE) or along with them (MULTI).
//!
//! A loop is made ready for the deck's track beforehand ([`fit`]): at the track's own tempo and
//! sample rate, so that it is read frame for frame beside the track. What the deck does then
//! (tempo, keylock, pitch bend, scratching) happens to the loop as well. It runs on through the
//! deck's loops and jumps and only keeps to the phase of the beat.

use crate::deck::catmull_rom;
use signalsmith_stretch::Stretch;
use std::sync::Arc;

/// Loops on a deck: banks A and B of four.
pub const SLOTS: usize = 8;
/// The longest loop, in beats.
pub const MAX_BEATS: u32 = 32;

/// A loop as the deck plays it: stereo, at the track's sample rate and tempo.
#[derive(Clone)]
pub struct Loop {
    pub samples: Arc<Vec<f32>>,
    pub beats: u32,
}

/// `samples` (stereo at `rate`), a loop, made `frames` long at `out_rate` with its pitch kept.
/// Not for the audio thread.
pub fn fit(samples: &[f32], rate: u32, frames: usize, out_rate: u32) -> Vec<f32> {
    let n = samples.len() / 2;
    if n < 2 || frames < 2 {
        return Vec::new();
    }
    let ratio = n as f64 / frames as f64;
    let pitch = f64::from(rate) / f64::from(out_rate);
    // The same speed to half a percent: only resampled, which keeps the hits sharpest.
    if (ratio / pitch - 1.0).abs() < 0.005 {
        return (0..frames).flat_map(|i| { let (l, r) = read(samples, n, i as f64 * ratio); [l, r] }).collect();
    }
    let mut st = Stretch::preset_default(2, out_rate);
    st.set_transpose_factor(pitch as f32, None);
    // Fed round and round; the second time round has no beginning or end.
    let (mut at, mut carry) = (0usize, 0.0);
    let mut feed = |count: usize| -> Vec<f32> {
        let v = (0..count).flat_map(|i| { let k = (at + i) % n; [samples[k * 2], samples[k * 2 + 1]] }).collect();
        at += count;
        v
    };
    st.seek(feed(st.input_latency()), ratio);
    let skip = frames + st.output_latency();
    let mut out = vec![0.0; (skip + frames) * 2];
    for block in out.chunks_mut(2048) {
        let want = (block.len() / 2) as f64 * ratio + carry;
        carry = want.fract();
        st.process(feed(want as usize), &mut *block);
    }
    out.split_off(skip * 2)
}

/// A loop's frame at a fractional position, round its ends.
#[inline]
fn read(s: &[f32], n: usize, pos: f64) -> (f32, f32) {
    let i = pos as usize;
    let t = (pos - i as f64) as f32;
    let k = [(i + n - 1) % n, i % n, (i + 1) % n, (i + 2) % n];
    let ch = |c: usize| catmull_rom(s[k[0] * 2 + c], s[k[1] * 2 + c], s[k[2] * 2 + c], s[k[3] * 2 + c], t);
    (ch(0), ch(1))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Off,
    /// For the next beat: `pos` is below 0 until then.
    Waiting,
    On,
    /// Fading out.
    Leaving,
}

struct Slot {
    audio: Option<Loop>,
    state: State,
    pos: f64,
    /// How fast it is read beside the track: 1 but for keeping to an uneven grid.
    rate: f64,
    gain: f32,
    want: f32,
    /// After a jump: where it was, fading out by this share.
    old: (f64, f32),
}

impl Slot {
    fn frames(&self) -> usize {
        self.audio.as_ref().map_or(0, |a| a.samples.len() / 2)
    }

    fn beat(&self) -> f64 {
        self.audio.as_ref().map_or(1.0, |a| (a.samples.len() / 2) as f64 / f64::from(a.beats.max(1)))
    }

    fn active(&self) -> bool {
        matches!(self.state, State::Waiting | State::On)
    }
}

/// The audio thread's side: the loops of one deck.
pub(crate) struct SwapMix {
    slots: [Slot; SLOTS],
    ease: f32,
    any: bool,
}

impl Default for SwapMix {
    fn default() -> Self {
        SwapMix { slots: std::array::from_fn(|_| Slot { audio: None, state: State::Off, pos: 0.0, rate: 1.0, gain: 0.0, want: 0.0, old: (0.0, 0.0) }), ease: 1.0, any: false }
    }
}

impl SwapMix {
    /// Another loop (or none) in a slot; what it played stops. Returns the old one.
    pub fn set(&mut self, k: usize, audio: Option<Loop>) -> Option<Loop> {
        let s = &mut self.slots[k];
        s.state = State::Off;
        std::mem::replace(&mut s.audio, audio.filter(|a| a.samples.len() >= 8 && a.beats > 0))
    }

    /// Start a slot's loop on the next beat; `phase` is where in the beat the deck is.
    pub fn start(&mut self, k: usize, phase: f64) -> bool {
        let s = &mut self.slots[k];
        if s.audio.is_none() {
            return false;
        }
        (s.state, s.pos, s.rate, s.gain, s.old) = (State::Waiting, -(1.0 - phase) * s.beat(), 1.0, 0.0, (0.0, 0.0));
        self.any = true;
        true
    }

    pub fn stop(&mut self, k: usize) {
        let s = &mut self.slots[k];
        s.state = match s.state {
            State::On | State::Leaving => State::Leaving,
            _ => State::Off,
        };
    }

    /// The deck stands still: nothing to fade.
    pub fn silence(&mut self) {
        for s in &mut self.slots {
            s.state = State::Off;
        }
        self.any = false;
    }

    pub fn active(&self, k: usize) -> bool {
        self.slots[k].active()
    }

    pub fn any_active(&self) -> bool {
        self.any && self.slots.iter().any(Slot::active)
    }

    /// Where a slot's loop is, 0..1; -1 while it does not sound.
    pub fn position(&self, k: usize) -> f64 {
        let s = &self.slots[k];
        if s.state == State::On { s.pos / s.frames().max(1) as f64 } else { -1.0 }
    }

    /// Before a buffer that moves the deck on by about `ahead` track frames: the slots' gains
    /// and the beat's phase, unless it is to be left alone. Returns the slot whose loop begins
    /// in it.
    pub fn begin(&mut self, gains: [f32; SLOTS], phase: Option<f64>, ahead: f64, rate: u32, out_rate: u32) -> Option<usize> {
        if !self.any {
            return None;
        }
        self.ease = 1.0 - (-1.0 / (out_rate as f32 * 0.002)).exp();
        let rate = f64::from(rate.max(1));
        let mut begins = None;
        for (k, (s, gain)) in self.slots.iter_mut().zip(gains).enumerate() {
            s.want = if s.state == State::Leaving { 0.0 } else { gain };
            if !s.active() {
                continue;
            }
            if let Some(phase) = phase {
                let beat = s.beat();
                let mut off = phase - (s.pos / beat).rem_euclid(1.0);
                off -= off.round();
                let off = off * beat;
                s.rate = 1.0;
                if s.state == State::Waiting {
                    s.pos += off;
                } else if off.abs() > rate * 0.01 {
                    s.old = (s.pos, 1.0);
                    s.pos = (s.pos + off).rem_euclid(s.frames() as f64);
                } else {
                    // The grid's rounding, or a tempo that wanders: catch up in half a second.
                    s.rate += (off / (rate * 0.5)).clamp(-0.03, 0.03);
                }
            }
            if s.state == State::Waiting && s.pos + ahead >= 0.0 {
                s.state = State::On;
                begins = Some(k);
            }
        }
        begins
    }

    /// The loops' sum where the deck is, which then moves on by `step` track frames.
    #[inline]
    pub fn next(&mut self, step: f64) -> (f32, f32) {
        let mut out = (0.0, 0.0);
        if !self.any {
            return out;
        }
        let ease = self.ease;
        let mut any = false;
        for s in &mut self.slots {
            if s.state == State::Off {
                continue;
            }
            any = true;
            let Some(a) = s.audio.as_ref() else {
                s.state = State::Off;
                continue;
            };
            let n = a.samples.len() / 2;
            let step = step * s.rate;
            if s.pos < 0.0 {
                // Its first hit comes at full level.
                s.gain = s.want;
                s.pos += step;
                continue;
            }
            s.gain += (s.want - s.gain) * ease;
            if s.state == State::Leaving && s.gain < 1e-4 {
                s.state = State::Off;
                continue;
            }
            let wrap = |p: f64| if p >= n as f64 || p < 0.0 { p.rem_euclid(n as f64) } else { p };
            s.pos = wrap(s.pos);
            let (mut l, mut r) = read(&a.samples, n, s.pos);
            if s.old.1 > 0.0 {
                let (ol, or) = read(&a.samples, n, wrap(s.old.0));
                let g = s.old.1;
                l += (ol - l) * g;
                r += (or - r) * g;
                s.old = (wrap(s.old.0 + step), if g < 1e-3 { 0.0 } else { g * (1.0 - ease) });
            }
            out.0 += l * s.gain;
            out.1 += r * s.gain;
            s.pos = wrap(s.pos + step);
        }
        self.any = any;
        out
    }
}
