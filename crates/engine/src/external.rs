//! Mixer Mode External (rekordbox's manual, p. 229): the decks, the sampler and the preview each
//! go to an output pair of their own, for a DJ mixer outside. What that mixer does is left out
//! here: trims, equalizers, faders, the crossfader, CFX, MERGE FX, the headphones.

use crate::{dsp, MAX_FRAMES, NO_PAIR, NUM_DECKS};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

/// Decks 1–4, the sampler, the preview.
pub const OUTPUTS: usize = NUM_DECKS + 2;
pub const SAMPLER: usize = NUM_DECKS;
pub(crate) const PREVIEW: usize = NUM_DECKS + 1;

/// The output pair of each (0 = channels 1–2); None: not heard.
pub type Pairs = [Option<u8>; OUTPUTS];

pub(crate) struct Routing {
    on: AtomicBool,
    pairs: [AtomicU8; OUTPUTS],
}

impl Routing {
    pub(crate) fn new() -> Self {
        Routing { on: AtomicBool::new(false), pairs: [const { AtomicU8::new(NO_PAIR) }; OUTPUTS] }
    }

    pub(crate) fn set(&self, pairs: Option<&Pairs>) {
        for (to, p) in self.pairs.iter().zip(pairs.into_iter().flatten()) {
            to.store(p.unwrap_or(NO_PAIR), Relaxed);
        }
        self.on.store(pairs.is_some(), Relaxed);
    }

    pub(crate) fn on(&self) -> bool {
        self.on.load(Relaxed)
    }
}

/// The outputs' sound while a block is rendered.
pub(crate) struct Outs {
    pub(crate) buf: [Vec<f32>; OUTPUTS],
    limiters: [dsp::Limiter; OUTPUTS],
}

impl Outs {
    pub(crate) fn new() -> Self {
        Outs { buf: std::array::from_fn(|_| vec![0.0; MAX_FRAMES * 2]), limiters: std::array::from_fn(|_| dsp::Limiter::new(48_000.0)) }
    }

    pub(crate) fn begin(&mut self, frames: usize) {
        for b in &mut self.buf {
            b[..frames * 2].fill(0.0);
        }
    }

    pub(crate) fn add(&mut self, k: usize, sound: &[f32]) {
        for (o, s) in self.buf[k].iter_mut().zip(sound) {
            *o += s;
        }
    }

    /// Write the block to the device's `channels`; outputs on the same pair add up.
    pub(crate) fn write(&mut self, to: &Routing, out: &mut [f32], channels: usize, rate: u32) {
        out.fill(0.0);
        let frames = out.len() / channels;
        for ((b, l), p) in self.buf.iter_mut().zip(&mut self.limiters).zip(&to.pairs) {
            let at = 2 * usize::from(p.load(Relaxed));
            if at + 1 >= channels {
                continue;
            }
            let b = &mut b[..frames * 2];
            l.set_rate(f64::from(rate));
            l.process(b);
            for (fr, s) in out.chunks_exact_mut(channels).zip(b.chunks_exact(2)) {
                for (o, s) in fr[at..at + 2].iter_mut().zip(s) {
                    *o = (*o + s).clamp(-1.0, 1.0);
                }
            }
        }
    }
}
