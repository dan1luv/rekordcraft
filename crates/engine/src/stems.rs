//! STEMS: a track's parts (vocal, instruments, bass, drums) beside its own samples. A worker of
//! the app fills [`Stems`] piece by piece while the deck plays; the audio thread reads the
//! pieces that are there without locking.
//!
//! The drums are not stored: they are the track less the other parts, so with every part on the
//! deck plays the track itself, sample for sample.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, OnceLock};

/// Frames of a piece.
pub const PIECE: usize = 1 << 16;

/// The parts, in the order of [`Stems`]'s pieces; [`DRUMS`] is the remainder.
pub const VOCAL: usize = 0;
pub const INST: usize = 1;
pub const BASS: usize = 2;
pub const DRUMS: usize = 3;

/// The gain of a STEM ISO knob at `v` (0..1), as rekordbox's: silent at the left, the part's own
/// level around the middle (a little width to find it by hand), +6 dB at the right.
pub fn iso_gain(v: f64) -> f32 {
    let k = v.clamp(0.0, 1.0) * 255.0;
    let g = if k < 11.0 {
        0.0006 * k * k
    } else if k < 124.0 {
        1.0 - (124.0 - k) * 0.0082
    } else if k <= 131.0 {
        1.0
    } else {
        (1.0 + (k - 131.0) * 0.008_16).min(1.995_26)
    };
    g as f32
}

/// Around a piece's edge the parts must be there this many frames ahead and behind, so that
/// playing into a missing one fades instead of clicking.
const MARGIN: f64 = 2_048.0;

/// One part of one piece: interleaved stereo.
type Part = Box<[i16]>;

/// A track's parts at the track's own sample rate, as far as they are known.
pub struct Stems {
    frames: usize,
    /// How many parts are stored: 2 (vocal, instruments with the bass) or 3 (the bass apart).
    parts: usize,
    /// What a stored sample is multiplied by; set before the first piece.
    scale: OnceLock<f32>,
    pieces: Vec<OnceLock<Vec<Part>>>,
    /// Where the deck plays (frames), for the worker to start there.
    pub playhead: AtomicU64,
}

impl Stems {
    /// For a track of `frames` frames; `four`: the bass is a part of its own.
    pub fn new(frames: usize, four: bool) -> Stems {
        Stems {
            frames,
            parts: if four { 3 } else { 2 },
            scale: OnceLock::new(),
            pieces: (0..frames.div_ceil(PIECE)).map(|_| OnceLock::new()).collect(),
            playhead: AtomicU64::new(0),
        }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// How many parts are stored (the drums are not).
    pub fn parts(&self) -> usize {
        self.parts
    }

    pub fn pieces(&self) -> usize {
        self.pieces.len()
    }

    /// The frames piece `k` covers.
    pub fn range(&self, k: usize) -> std::ops::Range<usize> {
        k * PIECE..((k + 1) * PIECE).min(self.frames)
    }

    /// Part `part` of piece `k` as sound (interleaved stereo), when it is there.
    pub fn part(&self, k: usize, part: usize) -> Option<impl Iterator<Item = f32> + '_> {
        let scale = *self.scale.get()?;
        let p = self.pieces.get(k)?.get()?.get(part)?;
        Some(p.iter().map(move |x| f32::from(*x) * scale))
    }

    pub fn has(&self, k: usize) -> bool {
        self.pieces.get(k).is_some_and(|p| p.get().is_some())
    }

    /// The share of the track that is there.
    pub fn done(&self) -> f32 {
        let n = (0..self.pieces.len()).filter(|&k| self.has(k)).count();
        n as f32 / self.pieces.len().max(1) as f32
    }

    /// The gain of the stored samples. Only the first call counts.
    pub fn set_scale(&self, scale: f32) {
        let _ = self.scale.set(scale);
    }

    /// Store piece `k`: each part as interleaved stereo. A piece of the wrong size is refused.
    pub fn set(&self, k: usize, parts: Vec<Vec<i16>>) -> bool {
        let len = self.range(k).len() * 2;
        let fits = self.scale.get().is_some() && k < self.pieces.len() && parts.len() == self.parts && parts.iter().all(|p| p.len() == len);
        fits && self.pieces[k].set(parts.into_iter().map(Vec::into_boxed_slice).collect()).is_ok()
    }

    /// Whether the parts are there at a frame. Outside the track there is nothing to wait for.
    pub fn at(&self, f: f64) -> bool {
        f < 0.0 || f >= self.frames as f64 || self.has(f as usize / PIECE)
    }

    fn near(&self, f: f64) -> bool {
        self.at(f) && self.at(f - MARGIN) && self.at(f + MARGIN)
    }

    /// The track's frame `i`, `mix`, with only the parts that are `on` in it; whole where the
    /// parts are not there. For drawing, not for the audio thread.
    pub fn sounding(&self, i: usize, mix: [f32; 2], on: [bool; 4]) -> [f32; 2] {
        let (Some(p), Some(g)) = (self.pieces.get(i / PIECE).and_then(|p| p.get()), self.scale.get()) else { return mix };
        let o = (i % PIECE) * 2;
        let mut out = if on[DRUMS] { mix } else { [0.0; 2] };
        for (part, on_k) in p.iter().zip(on) {
            if on_k != on[DRUMS] {
                let g = if on_k { *g } else { -*g };
                out[0] += g * f32::from(part[o]);
                out[1] += g * f32::from(part[o + 1]);
            }
        }
        out
    }

    /// A stored part at a fractional position, interpolated as the track itself is.
    fn read(&self, part: usize, pos: f64) -> (f32, f32) {
        let i = pos as isize;
        let t = (pos - i as f64) as f32;
        let last = self.frames as isize - 1;
        let at = |k: isize| -> [f32; 2] {
            let k = (i + k).clamp(0, last) as usize;
            match self.pieces[k / PIECE].get() {
                Some(p) => {
                    let o = (k % PIECE) * 2;
                    [f32::from(p[part][o]), f32::from(p[part][o + 1])]
                }
                None => [0.0; 2],
            }
        };
        let p = [at(-1), at(0), at(1), at(2)];
        let g = self.scale.get().copied().unwrap_or(0.0);
        let cr = |ch: usize| g * crate::deck::catmull_rom(p[0][ch], p[1][ch], p[2][ch], p[3][ch], t);
        (cr(0), cr(1))
    }
}

/// The audio thread's side: the parts' gains on one deck.
pub(crate) struct StemMix {
    pub stems: Option<Arc<Stems>>,
    /// Gains now, eased towards `want`.
    now: [f32; 4],
    want: [f32; 4],
    /// STEM FX: the share of each part that goes through the effects, eased likewise.
    fx: [f32; 4],
    fx_want: [f32; 4],
    /// How much of the gains applies: 0 where the parts are not there (the track plays whole).
    there: f32,
    ease: f32,
}

impl Default for StemMix {
    fn default() -> Self {
        StemMix { stems: None, now: [1.0; 4], want: [1.0; 4], fx: [1.0; 4], fx_want: [1.0; 4], there: 0.0, ease: 1.0 }
    }
}

impl StemMix {
    /// Before a buffer: the gains the controls ask for, and the parts the effects are for.
    pub fn begin(&mut self, mut want: [f32; 4], mut fx: [bool; 4], out_rate: u32) {
        // Without the bass apart it goes with the instruments.
        if self.stems.as_ref().is_some_and(|s| s.parts < 3) {
            want[BASS] = want[INST];
            fx[BASS] = fx[INST];
        }
        self.want = want;
        self.fx_want = fx.map(|on| on as u8 as f32);
        self.ease = 1.0 - (-1.0 / (out_rate as f32 * 0.005)).exp();
        if self.stems.is_none() {
            self.now = want;
            self.fx = self.fx_want;
            self.there = 0.0;
        }
    }

    /// The share of the drums that goes through the effects.
    pub fn drums_fx(&self) -> f32 {
        if self.stems.is_some() { self.fx[DRUMS] } else { 1.0 }
    }

    /// Whether some of the track goes past the effects.
    pub fn split(&self) -> bool {
        self.stems.is_some() && (self.fx != [1.0; 4] || self.fx_want != [1.0; 4])
    }

    /// The track's frame `mix`, read at `pos`, with the parts at their gains: what goes through
    /// the effects, and what goes past them. Where the parts are not there all of it goes
    /// through.
    #[inline]
    pub fn apply(&mut self, mix: (f32, f32), pos: f64) -> [(f32, f32); 2] {
        const NONE: (f32, f32) = (0.0, 0.0);
        let Some(s) = self.stems.as_deref() else { return [mix, NONE] };
        let split = self.fx != [1.0; 4] || self.fx_want != [1.0; 4];
        if self.now == [1.0; 4] && self.want == [1.0; 4] && !split {
            // Every part on: the track itself. The parts may take effect at once.
            self.there = s.near(pos) as u8 as f32;
            return [mix, NONE];
        }
        self.there += (s.near(pos) as u8 as f32 - self.there) * self.ease;
        for (g, w) in self.now.iter_mut().zip(self.want).chain(self.fx.iter_mut().zip(self.fx_want)) {
            *g += (w - *g) * self.ease;
            if (*g - w).abs() < 1e-4 {
                *g = w;
            }
        }
        if self.there < 1e-4 {
            return [mix, NONE];
        }
        let through: [f32; 4] = std::array::from_fn(|k| 1.0 + (self.now[k] * self.fx[k] - 1.0) * self.there);
        let past: [f32; 4] = std::array::from_fn(|k| self.now[k] * (1.0 - self.fx[k]) * self.there);
        let mut out = [through, past].map(|g| (mix.0 * g[DRUMS], mix.1 * g[DRUMS]));
        for k in 0..s.parts {
            let d = [through[k] - through[DRUMS], past[k] - past[DRUMS]];
            if d != [0.0; 2] {
                let (l, r) = s.read(k, pos);
                for (o, d) in out.iter_mut().zip(d) {
                    o.0 += d * l;
                    o.1 += d * r;
                }
            }
        }
        out
    }
}
