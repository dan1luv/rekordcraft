//! rekordbox's SOUND COLOR FX (CFX): one knob per channel (decks 1–4, the sampler, the
//! master), the effect off with the knob in the middle and growing as it turns either way, a
//! different sound left and right. One PARAM knob shapes every channel's effect.
//!
//! The decks' knobs and their on/off are Mixxx's quick effect controls
//! (`[QuickEffectRack1_[ChannelN]] super1` / `enabled`); the sampler and the master have their
//! own (`[QuickEffectRack1_[Sampler]]`, `[QuickEffectRack1_[Master]]`). Each channel's effect is
//! `rekordcraft_cfx` (an index of [`NAMES`]), PARAM is `[QuickEffectRack1] rekordcraft_parameter`.
//!
//! The nine effects are rekordbox's USER list. Their sound is rekordcraft's own, built from the
//! effect units' parts (`fx::Slot`); left and right as the DJ mixers' manuals describe them.

use crate::control::{Behavior, Control, Registry};
use crate::deck::DeckControls;
use crate::dsp::Filter;
use crate::fx::{Ctx, Kind, Slot, BUTTONS, PAD_UNITS, PARAMS};
use std::sync::Arc;

/// rekordbox's CFX, in its order (`CFX_USER_ID`, `MULTI_CFX_ID_CHn`).
pub const NAMES: [&str; 9] = ["FILTER", "JET", "CRUSH", "NOISE", "PITCH", "SPACE", "DUB ECHO", "SWEEP", "GATE COMP"];
pub const FILTER: usize = 0;
const JET: usize = 1;
const CRUSH: usize = 2;
const NOISE: usize = 3;
const PITCH: usize = 4;
const SPACE: usize = 5;
const DUB_ECHO: usize = 6;
const SWEEP: usize = 7;
const GATE_COMP: usize = 8;

/// The channels with a CFX knob: decks 1–4, then the sampler and the master.
pub const CHANNELS: usize = 6;
pub const SAMPLER: usize = 4;
pub const MASTER: usize = 5;

pub struct CfxChannel {
    /// The COLOR knob: 0.5 is off, 0 and 1 the most.
    pub knob: Arc<Control>,
    pub enabled: Arc<Control>,
    /// The effect, an index of [`NAMES`].
    pub kind: Arc<Control>,
}

pub struct CfxControls {
    pub channels: Vec<CfxChannel>,
    /// The CFX of each deck's PAD FX, beside the channel's own.
    pub pads: Vec<CfxChannel>,
    /// PARAM, 0 to 1 (0.5 at first).
    pub param: Arc<Control>,
}

impl CfxControls {
    /// `decks` are decks 1–4, whose quick effect knobs are their COLOR knobs.
    pub fn new(r: &Registry, decks: &[Arc<DeckControls>]) -> Self {
        let kind = |g: &str| r.add(&format!("[QuickEffectRack1_{g}]"), "rekordcraft_cfx", Behavior::Plain, FILTER as f64, false);
        let mut channels: Vec<CfxChannel> = decks.iter().map(|d| CfxChannel { knob: d.filter.clone(), enabled: d.filter_enabled.clone(), kind: kind(&d.group) }).collect();
        for g in ["[Sampler]", "[Master]"] {
            let qg = format!("[QuickEffectRack1_{g}]");
            channels.push(CfxChannel { knob: r.add(&qg, "super1", Behavior::pot(0.0, 1.0), 0.5, false), enabled: r.add(&qg, "enabled", Behavior::TOGGLE, 1.0, false), kind: kind(g) });
        }
        let pads = (1..=PAD_UNITS)
            .map(|n| {
                let g = format!("[PadFx{n}]");
                let qg = format!("[QuickEffectRack1_{g}]");
                CfxChannel { knob: r.add(&qg, "super1", Behavior::pot(0.0, 1.0), 0.5, false), enabled: r.add(&qg, "enabled", Behavior::TOGGLE, 0.0, false), kind: kind(&g) }
            })
            .collect();
        CfxControls { channels, pads, param: r.add("[QuickEffectRack1]", "rekordcraft_parameter", Behavior::pot(0.0, 1.0), 0.5, false) }
    }
}

/// One channel's effect memory.
struct Proc {
    fx: Box<Slot>,
    /// The sound's filter (FILTER, CRUSH, NOISE) or the echo's or reverb's (SPACE, DUB ECHO);
    /// SWEEP's band uses both.
    f: [Filter; 2],
    kind: usize,
    /// The knob's amount, eased per buffer.
    amount: f64,
    active: bool,
    /// Frames of echo or reverb still ringing after the knob came back to the middle.
    tail: f64,
    gate_env: f32,
    gate_gain: f32,
    dry: Vec<f32>,
}

impl Proc {
    fn new() -> Self {
        Proc { fx: Box::new(Slot::new()), f: [Filter::new(48_000.0), Filter::new(48_000.0)], kind: FILTER, amount: 0.0, active: false, tail: 0.0, gate_env: 0.0, gate_gain: 1.0, dry: vec![0.0; crate::MAX_FRAMES * 2] }
    }
}

pub(crate) struct CfxCore {
    c: Arc<CfxControls>,
    ch: Vec<Proc>,
    pads: Vec<Proc>,
}

/// Echo and reverb ring on this long after the knob comes back (seconds).
const TAIL_S: f64 = 6.0;

impl CfxCore {
    pub(crate) fn new(c: Arc<CfxControls>) -> Self {
        CfxCore { ch: (0..c.channels.len()).map(|_| Proc::new()).collect(), pads: c.pads.iter().map(|_| Proc::new()).collect(), c }
    }

    /// Run channel `n`'s CFX on `buf`; `beat` is its frames per beat, if known.
    pub(crate) fn run(&mut self, n: usize, buf: &mut [f32], rate: u32, beat: Option<f64>) {
        if let (Some(cc), Some(p)) = (self.c.channels.get(n), self.ch.get_mut(n)) {
            p.run(cc, self.c.param.get(), buf, rate, beat);
        }
    }

    /// Run deck `n`'s PAD FX one, PARAM in its middle.
    pub(crate) fn pad(&mut self, n: usize, buf: &mut [f32], rate: u32, beat: Option<f64>) {
        if let (Some(cc), Some(p)) = (self.c.pads.get(n), self.pads.get_mut(n)) {
            p.run(cc, 0.5, buf, rate, beat);
        }
    }
}

impl Proc {
    fn run(&mut self, cc: &CfxChannel, param: f64, buf: &mut [f32], rate: u32, beat: Option<f64>) {
        let knob = if cc.enabled.get_bool() { cc.knob.get() } else { 0.5 };
        let x = ((knob - 0.5) * 2.0).clamp(-1.0, 1.0);
        let kind = (cc.kind.get().round().max(0.0) as usize).min(NAMES.len() - 1);
        let rate_f = f64::from(rate);
        let p = self;
        if kind != p.kind {
            p.fx.reset();
            p.kind = kind;
            p.tail = 0.0;
            p.active = false;
        }
        let frames = buf.len() / 2;
        // The amount eases so turning the knob doesn't step.
        p.amount += (x.abs() - p.amount) * 0.5;
        let a = if x.abs() < 0.01 && p.amount < 0.01 { 0.0 } else { p.amount };
        let rings = matches!(kind, SPACE | DUB_ECHO);
        if a == 0.0 {
            // FILTER fades itself out; echo and reverb ring on; the rest stop here.
            if kind == FILTER {
                p.f[0].process_q(buf, 0.5, rate_f, filter_q(param));
                return;
            }
            if !(rings && p.tail > 0.0) {
                p.active = false;
                return;
            }
            p.tail -= frames as f64;
        } else {
            if !p.active {
                p.fx.reset();
                p.active = true;
            }
            if rings {
                p.tail = TAIL_S * rate_f;
            }
        }
        let side = if x < 0.0 { -1.0 } else { 1.0 };
        let sx = side * a;
        let ctx = Ctx { rate: rate_f, beat: beat.unwrap_or(rate_f * 0.5) };
        let mut prm = [0.0; PARAMS];
        let btn = [false; BUTTONS];
        // A filter knob position for the sound's colour: `k` of the way to the end.
        let colour = |k: f64| 0.5 + sx * 0.5 * k;
        match kind {
            FILTER => {
                // Left a low-pass, right a high-pass; PARAM the resonance.
                p.f[0].process_q(buf, knob_of(x), rate_f, filter_q(param));
            }
            JET => {
                // A flanger held still, its comb moving with the knob: up to the right, down
                // to the left; PARAM the feedback.
                prm[..5].copy_from_slice(&[1.0, 0.0, if side > 0.0 { a } else { 1.0 - a }, 0.35 + 0.6 * param, (a * 5.0).min(1.0)]);
                p.fx.process(Kind::Flanger, &prm, &btn, buf, ctx);
            }
            CRUSH => {
                // Fewer bits and a lower rate, then a low-pass (left) or high-pass (right).
                prm[0] = a * (0.4 + 0.6 * param);
                prm[1] = a * 0.7;
                p.fx.process(Kind::Bitcrusher, &prm, &btn, buf, ctx);
                p.f[0].process(buf, colour(0.6), rate_f);
            }
            NOISE => {
                // White noise over the sound, both through a low-pass (left) or a high-pass.
                prm[0] = a * (0.5 + param);
                prm[1] = 0.5 + sx * 0.4;
                p.fx.process(Kind::Noise, &prm, &btn, buf, ctx);
                p.f[0].process(buf, colour(0.75), rate_f);
            }
            PITCH => {
                // Down to the left, up to the right; PARAM the range (±12 semitones at most).
                prm[0] = 0.5 + sx * 0.5 * (0.25 + 0.75 * param);
                prm[1] = (a * 8.0).min(1.0);
                p.fx.process(Kind::Pitch, &prm, &btn, buf, ctx);
            }
            SPACE | DUB_ECHO => {
                // A reverb or a dub echo sent as the knob turns, the wet sound through a
                // low-pass (left) or high-pass (right); PARAM the decay or feedback.
                p.dry[..buf.len()].copy_from_slice(buf);
                if kind == SPACE {
                    prm[..3].copy_from_slice(&[0.3 + 0.6 * param, 0.5, a]);
                    p.fx.process(Kind::Reverb, &prm, &btn, buf, ctx);
                } else {
                    prm[..4].copy_from_slice(&[3.0 / 9.0, 0.45 + 0.45 * param, 0.0, a]);
                    p.fx.process(Kind::Echo, &prm, &btn, buf, ctx);
                }
                for (o, d) in buf.iter_mut().zip(&p.dry[..]) {
                    *o -= d;
                }
                p.f[0].process(buf, colour(0.7), rate_f);
                for (o, d) in buf.iter_mut().zip(&p.dry[..]) {
                    *o += d;
                }
            }
            SWEEP => {
                if side < 0.0 {
                    // A gate in time with the beat; PARAM its length (1/8 to 1/2 beat).
                    prm[..3].copy_from_slice(&[a, (1.0 + (param * 2.0).round()) / 9.0, 0.2]);
                    p.fx.process(Kind::Tremolo, &prm, &btn, buf, ctx);
                } else {
                    // A band-pass closing in on the middle; PARAM the resonance.
                    let q = filter_q(param);
                    p.f[0].process_q(buf, 0.5 + 0.28 * a, rate_f, q);
                    p.f[1].process_q(buf, 0.5 - 0.25 * a, rate_f, q);
                }
            }
            GATE_COMP => {
                if side > 0.0 {
                    // A compressor, harder as the knob turns; PARAM the ratio.
                    prm[..4].copy_from_slice(&[a, 0.2 + 0.6 * param, 0.1, 0.3]);
                    p.fx.process(Kind::Compressor, &prm, &[true, false], buf, ctx);
                } else {
                    // A gate: the sound under a threshold, higher as the knob turns, is cut.
                    let thr_db = -60.0 + (40.0 + 20.0 * param as f32) * a as f32;
                    let att = 1.0 - (-1.0 / (rate as f32 * 0.001)).exp();
                    let rel = 1.0 - (-1.0 / (rate as f32 * 0.05)).exp();
                    let glide = 1.0 - (-1.0 / (rate as f32 * 0.005)).exp();
                    for fr in buf.chunks_exact_mut(2) {
                        let peak = fr[0].abs().max(fr[1].abs());
                        p.gate_env += (peak - p.gate_env) * if peak > p.gate_env { att } else { rel };
                        let open = 20.0 * p.gate_env.max(1e-6).log10() >= thr_db;
                        p.gate_gain += (if open { 1.0 } else { 0.0 } - p.gate_gain) * glide;
                        fr[0] *= p.gate_gain;
                        fr[1] *= p.gate_gain;
                    }
                }
            }
            _ => {}
        }
    }
}

/// The channel filter's knob for a CFX position from −1 to 1.
fn knob_of(x: f64) -> f64 {
    0.5 + x * 0.5
}

/// PARAM as a filter's Q: Butterworth in the middle, up to about 2.8 at the right.
fn filter_q(param: f64) -> f64 {
    std::f64::consts::FRAC_1_SQRT_2 * 2f64.powf((param - 0.5) * 4.0)
}
