//! Effects, laid out as Mixxx's: four effect units (`[EffectRack1_EffectUnitN]`), each a chain
//! of three effect slots (`[EffectRack1_EffectUnitN_EffectM]`), routed to decks 1–4 or to the
//! main mix (`group_[Channel1]_enable`, `group_[Master]_enable`).
//!
//! A unit is a bus: the decks routed to it are summed after their faders, run through its chain
//! and mixed back in. A deck routed to several units goes through the first one that has an
//! effect on. A unit routed to the main mix works on the mix and takes no decks.
//!
//! Parameters are `parameterK` from 0 to 1 (Mixxx gives them the effect's own range); each
//! effect reads them in its own units. `meta` drives the parameters linked to it, and a unit's
//! `super1` drives the metas of its slots, as in Mixxx. Beat-synced parameters step through
//! [`BEATS`] and follow the tempo of the routed deck.
//!
//! FX1 and FX2 also have a single mode, one effect in place of the three: see [`crate::single`].
//!
//! Every slot's memory is made up front: switching effects on the audio thread allocates nothing.

use crate::control::{Behavior, ButtonMode, Control, ControlId, Registry};
use crate::dsp::{Biquad, Shape};
use crate::single::{self, Single, SingleControls};
use signalsmith_stretch::Stretch;
use std::f64::consts::PI;
use std::sync::Arc;

pub const UNITS: usize = 4;
/// rekordcraft's PAD FX units, one per deck (`[EffectRack1_EffectUnit5]`–`8`), after Mixxx's four.
/// They are not buses: each runs on its own deck's sound, after the fader and before the deck goes
/// to a Beat FX unit, so a pad effect and FX1/FX2 can be on together, as in rekordbox.
pub const PAD_UNITS: usize = 4;
const ALL_UNITS: usize = UNITS + PAD_UNITS;
pub const SLOTS: usize = 3;
pub const PARAMS: usize = 8;
pub const BUTTONS: usize = 2;
/// The note values a beat-synced parameter steps through, in beats.
pub const BEATS: [f64; 10] = [1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0, 1.0 / 2.0, 3.0 / 4.0, 1.0, 2.0, 4.0, 8.0, 16.0];
pub const BEAT_LABELS: [&str; 10] = ["1/16", "1/8", "1/4", "1/2", "3/4", "1", "2", "4", "8", "16"];
/// What a unit can be routed to.
pub const ROUTES: [&str; 7] = ["[Channel1]", "[Channel2]", "[Channel3]", "[Channel4]", "[Master]", "[Headphone]", "[Sampler]"];
const MASTER_ROUTE: usize = 4;
/// rekordbox's S: the unit on the sampler's players (`group_[Sampler]_enable`).
pub const SAMPLER_ROUTE: usize = 6;
/// Delay memory per slot, in frames: 5.4 s at 48 kHz.
pub(crate) const RING_FRAMES: usize = 1 << 18;
const MAX_RATE: f64 = 192_000.0;

/// How a parameter follows its slot's meta knob (Mixxx's link types).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    None = 0,
    Linked = 1,
    /// The left half of the meta knob sweeps it; the right half leaves it at 1.
    Left = 2,
    /// The right half sweeps it; the left half leaves it at 0.
    Right = 3,
    LeftRight = 4,
}

impl Link {
    fn from(v: f64) -> Link {
        match v as i64 {
            1 => Link::Linked,
            2 => Link::Left,
            3 => Link::Right,
            4 => Link::LeftRight,
            _ => Link::None,
        }
    }

    /// The parameter for a meta value.
    pub fn apply(self, meta: f64, inverse: bool) -> Option<f64> {
        let v = match self {
            Link::None => return None,
            Link::Linked => meta,
            Link::Left => (meta * 2.0).min(1.0),
            Link::Right => (meta * 2.0 - 1.0).max(0.0),
            Link::LeftRight => (meta * 2.0 - 1.0).abs(),
        };
        Some(if inverse { 1.0 - v } else { v })
    }
}

pub struct Param {
    pub name: &'static str,
    pub short: &'static str,
    /// From 0 to 1.
    pub default: f64,
    pub link: Link,
    pub inverse: bool,
    /// Steps through [`BEATS`].
    pub beats: bool,
}

const fn p(name: &'static str, short: &'static str, default: f64) -> Param {
    Param { name, short, default, link: Link::None, inverse: false, beats: false }
}

const fn linked(name: &'static str, short: &'static str, default: f64, link: Link) -> Param {
    Param { name, short, default, link, inverse: false, beats: false }
}

/// A beat-synced parameter, starting on `BEATS[index]`.
const fn beats(name: &'static str, short: &'static str, index: usize) -> Param {
    Param { name, short, default: index as f64 / (BEATS.len() - 1) as f64, link: Link::None, inverse: false, beats: true }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Echo,
    Reverb,
    Filter,
    Moog,
    Flanger,
    Phaser,
    Bitcrusher,
    Autopan,
    Tremolo,
    Distortion,
    Roll,
    Brake,
    Noise,
    Compressor,
    Pitch,
}

pub struct Manifest {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub params: &'static [Param],
    pub buttons: &'static [&'static str],
    /// Where the meta knob starts.
    pub meta: f64,
    kind: Kind,
}

impl Manifest {
    /// The beat-synced parameter, if the effect has one.
    pub fn beat_param(&self) -> Option<usize> {
        self.params.iter().position(|p| p.beats)
    }

    /// For an effect without a beat: the parameter the BEAT ◀ ▶ buttons set in percent (as
    /// rekordbox's REVERB amount), the first one the LEVEL/DEPTH knob doesn't move.
    pub fn pct_param(&self) -> Option<usize> {
        if self.beat_param().is_some() {
            return None;
        }
        self.params.iter().position(|p| p.link == Link::None)
    }
}

/// The effects, in the order `loaded_effect` counts them (from 1; 0 is an empty slot).
pub static EFFECTS: [Manifest; 15] = [
    Manifest {
        id: "org.mixxx.effects.echo",
        name: "Echo",
        description: "Repeats of the sound, a note value apart, fading by the feedback",
        params: &[beats("Time", "Time", 3), p("Feedback", "Feedback", 0.5), p("Ping Pong", "PingPong", 0.0), linked("Send", "Send", 1.0, Link::Linked)],
        buttons: &[],
        meta: 0.5,
        kind: Kind::Echo,
    },
    Manifest {
        id: "org.mixxx.effects.reverb",
        name: "Reverb",
        description: "A room around the sound",
        params: &[p("Decay", "Decay", 0.5), p("Damping", "Damping", 0.5), linked("Send", "Send", 0.5, Link::Linked)],
        buttons: &[],
        meta: 0.5,
        kind: Kind::Reverb,
    },
    Manifest {
        id: "org.mixxx.effects.filter",
        name: "Filter",
        description: "Low-pass on the left of the knob, high-pass on the right",
        params: &[linked("Low Pass", "LPF", 1.0, Link::Left), p("Resonance", "Q", 0.15), linked("High Pass", "HPF", 0.0, Link::Right)],
        buttons: &[],
        meta: 0.5,
        kind: Kind::Filter,
    },
    Manifest {
        id: "org.mixxx.effects.moogladder4filter",
        name: "Moog Ladder 4 Filter",
        description: "A resonant 24 dB low-pass ladder, and a high-pass",
        params: &[linked("Low Pass", "LPF", 1.0, Link::Left), p("Resonance", "Res", 0.4), linked("High Pass", "HPF", 0.0, Link::Right)],
        buttons: &[],
        meta: 0.5,
        kind: Kind::Moog,
    },
    Manifest {
        id: "org.mixxx.effects.flanger",
        name: "Flanger",
        description: "A sweeping comb filter",
        params: &[beats("Speed", "Speed", 7), p("Depth", "Depth", 0.5), p("Manual", "Manual", 0.5), p("Regeneration", "Regen", 0.25), linked("Mix", "Mix", 1.0, Link::Linked)],
        buttons: &[],
        meta: 0.5,
        kind: Kind::Flanger,
    },
    Manifest {
        id: "org.mixxx.effects.phaser",
        name: "Phaser",
        description: "Sweeping notches from a chain of all-pass filters",
        params: &[beats("Rate", "Rate", 7), p("Range", "Range", 0.5), p("Feedback", "Feedback", 0.5), p("Stages", "Stages", 0.4), p("Stereo", "Stereo", 0.5), linked("Mix", "Mix", 1.0, Link::Linked)],
        buttons: &[],
        meta: 0.5,
        kind: Kind::Phaser,
    },
    Manifest {
        id: "org.mixxx.effects.bitcrusher",
        name: "Bitcrusher",
        description: "Fewer bits and a lower sample rate",
        params: &[linked("Bit Depth", "Bits", 0.0, Link::Linked), linked("Downsampling", "Down", 0.0, Link::Linked)],
        buttons: &[],
        meta: 0.0,
        kind: Kind::Bitcrusher,
    },
    Manifest {
        id: "org.mixxx.effects.autopan",
        name: "Autopan",
        description: "Moves the sound left and right",
        params: &[beats("Period", "Period", 5), p("Smoothing", "Smooth", 0.5), linked("Width", "Width", 0.5, Link::Linked)],
        buttons: &[],
        meta: 0.5,
        kind: Kind::Autopan,
    },
    Manifest {
        id: "org.mixxx.effects.tremolo",
        name: "Tremolo",
        description: "Cuts the volume in time with the beat",
        params: &[linked("Depth", "Depth", 1.0, Link::Linked), beats("Rate", "Rate", 2), p("Shape", "Shape", 0.2)],
        buttons: &[],
        meta: 1.0,
        kind: Kind::Tremolo,
    },
    Manifest {
        id: "org.mixxx.effects.distortion",
        name: "Distortion",
        description: "Overdrive; the button makes it a hard clip",
        params: &[linked("Drive", "Drive", 0.0, Link::Linked)],
        buttons: &["Hard Clip"],
        meta: 0.0,
        kind: Kind::Distortion,
    },
    Manifest {
        id: "rekordcraft.effects.roll",
        name: "Roll",
        description: "Repeats the note value from the moment it is switched on",
        params: &[beats("Length", "Length", 3), linked("Mix", "Mix", 1.0, Link::Linked)],
        buttons: &[],
        meta: 1.0,
        kind: Kind::Roll,
    },
    Manifest {
        id: "rekordcraft.effects.brake",
        name: "Vinyl Brake",
        description: "Slows the sound to a stop, as a turntable switched off",
        params: &[beats("Time", "Time", 5), linked("Mix", "Mix", 1.0, Link::Linked)],
        buttons: &[],
        meta: 1.0,
        kind: Kind::Brake,
    },
    Manifest {
        id: "org.mixxx.effects.whitenoise",
        name: "White Noise",
        description: "Noise over the sound, through a filter",
        params: &[linked("Level", "Level", 0.0, Link::Linked), p("Color", "Color", 0.7)],
        buttons: &[],
        meta: 0.0,
        kind: Kind::Noise,
    },
    Manifest {
        id: "org.mixxx.effects.compressor",
        name: "Compressor",
        description: "Evens out the level",
        params: &[linked("Threshold", "Thresh", 0.5, Link::Linked), p("Ratio", "Ratio", 0.2), p("Attack", "Attack", 0.2), p("Release", "Release", 0.3)],
        buttons: &["Auto Makeup"],
        meta: 0.5,
        kind: Kind::Compressor,
    },
    Manifest {
        id: "org.mixxx.effects.pitchshift",
        name: "Pitch Shift",
        description: "Raises or lowers the pitch by up to an octave",
        params: &[linked("Pitch", "Pitch", 0.5, Link::Linked), p("Mix", "Mix", 1.0)],
        buttons: &[],
        meta: 0.5,
        kind: Kind::Pitch,
    },
];

/// The name of `loaded_effect` value `n`, or None for an empty slot.
pub fn effect(n: f64) -> Option<&'static Manifest> {
    let n = n.round() as usize;
    (n >= 1).then(|| EFFECTS.get(n - 1)).flatten()
}

pub struct SlotControls {
    /// rekordcraft's beat − / + (rekordbox's FX BEAT buttons): step the beat value, or the
    /// setting in percent (`Manifest::pct_param`) by 10 % for effects that don't keep time.
    pub beats_down: Arc<Control>,
    pub beats_up: Arc<Control>,
    pub group: String,
    pub enabled: Arc<Control>,
    pub loaded: Arc<Control>,
    pub loaded_effect: Arc<Control>,
    pub selector: Arc<Control>,
    pub next: Arc<Control>,
    pub prev: Arc<Control>,
    pub clear: Arc<Control>,
    pub meta: Arc<Control>,
    pub num_params: Arc<Control>,
    pub num_buttons: Arc<Control>,
    pub params: Vec<Arc<Control>>,
    pub params_loaded: Vec<Arc<Control>>,
    pub link_type: Vec<Arc<Control>>,
    pub link_inverse: Vec<Arc<Control>>,
    pub buttons: Vec<Arc<Control>>,
    pub buttons_loaded: Vec<Arc<Control>>,
}

pub struct UnitControls {
    pub group: String,
    pub enabled: Arc<Control>,
    pub mix: Arc<Control>,
    pub super1: Arc<Control>,
    pub mix_mode: Arc<Control>,
    pub clear: Arc<Control>,
    pub focused: Arc<Control>,
    /// PAD FX units only: a release echo is on. The deck's own sound fades out over a beat and
    /// only the echo goes on (rekordbox's release FX ECHO).
    pub release: Arc<Control>,
    /// rekordbox's beat FX tempo mode: 0 is BPM auto mode (the routed deck's tempo), above
    /// 0 the tempo tapped in BPM tap mode.
    pub tap_bpm: Arc<Control>,
    /// `group_X_enable` for each of [`ROUTES`].
    pub routes: Vec<Arc<Control>>,
    pub slots: Vec<SlotControls>,
    /// FX1's and FX2's single mode.
    pub single: Option<SingleControls>,
    /// PAD FX units only: an effect of the single mode beside the three of the slots.
    pub pad: Option<PadControls>,
}

/// One of [`single::EFFECTS`] on a PAD FX unit, for the pads the slots have no effect for.
pub struct PadControls {
    /// An index into [`single::EFFECTS`]; it stays after the pad is let go, for what rings on.
    pub effect: Arc<Control>,
    pub on: Arc<Control>,
    /// The length in beats, or the percentage of an effect without one.
    pub beat: Arc<Control>,
    /// LEVEL/DEPTH and the effect's two knobs.
    pub knobs: [Arc<Control>; 3],
}

impl PadControls {
    fn new(r: &Registry, g: &str) -> Self {
        let plain = |item: &str, d: f64| r.add(g, item, Behavior::Plain, d, false);
        PadControls {
            effect: plain("rekordcraft_pad_effect", 0.0),
            on: plain("rekordcraft_pad_on", 0.0),
            beat: plain("rekordcraft_pad_beat", 1.0),
            knobs: ["level", "knob1", "knob2"].map(|k| plain(&format!("rekordcraft_pad_{k}"), 0.5)),
        }
    }
}

impl UnitControls {
    /// Whether the unit runs one effect in place of three.
    pub fn is_single(&self) -> bool {
        self.single.as_ref().is_some_and(|c| c.mode.get_bool())
    }
}

pub struct FxControls {
    pub units: Vec<UnitControls>,
    first: ControlId,
    last: ControlId,
}

const TOGGLE: Behavior = Behavior::TOGGLE;
const PUSH: Behavior = Behavior::BUTTON;
const POWER: Behavior = Behavior::Button { mode: ButtonMode::PowerWindow, states: 2 };

impl FxControls {
    pub fn new(r: &Registry) -> Self {
        let first = r.len() as ControlId;
        let pot = |g: &str, item: &str, d: f64, ev: bool| r.add(g, item, Behavior::pot(0.0, 1.0), d, ev);
        let units = (1..=ALL_UNITS)
            .map(|u| {
                let g = format!("[EffectRack1_EffectUnit{u}]");
                let slots = (1..=SLOTS)
                    .map(|e| {
                        let eg = format!("[EffectRack1_EffectUnit{u}_Effect{e}]");
                        let plain = |item: &str| r.add(&eg, item, Behavior::Plain, 0.0, false);
                        SlotControls {
                            enabled: r.add(&eg, "enabled", TOGGLE, 0.0, false),
                            loaded: plain("loaded"),
                            loaded_effect: r.add(&eg, "loaded_effect", Behavior::Plain, 0.0, true),
                            selector: r.add(&eg, "effect_selector", Behavior::Encoder, 0.0, true),
                            next: r.add(&eg, "next_effect", PUSH, 0.0, true),
                            prev: r.add(&eg, "prev_effect", PUSH, 0.0, true),
                            clear: r.add(&eg, "clear", PUSH, 0.0, true),
                            beats_down: r.add(&eg, "beats_down", PUSH, 0.0, true),
                            beats_up: r.add(&eg, "beats_up", PUSH, 0.0, true),
                            meta: pot(&eg, "meta", 0.5, true),
                            num_params: plain("num_parameters"),
                            num_buttons: plain("num_button_parameters"),
                            params: (1..=PARAMS).map(|k| pot(&eg, &format!("parameter{k}"), 0.0, false)).collect(),
                            params_loaded: (1..=PARAMS).map(|k| plain(&format!("parameter{k}_loaded"))).collect(),
                            link_type: (1..=PARAMS)
                                .map(|k| r.add(&eg, &format!("parameter{k}_link_type"), Behavior::Button { mode: ButtonMode::Toggle, states: 5 }, 0.0, true))
                                .collect(),
                            link_inverse: (1..=PARAMS).map(|k| r.add(&eg, &format!("parameter{k}_link_inverse"), TOGGLE, 0.0, true)).collect(),
                            buttons: (1..=BUTTONS).map(|k| r.add(&eg, &format!("button_parameter{k}"), TOGGLE, 0.0, false)).collect(),
                            buttons_loaded: (1..=BUTTONS).map(|k| plain(&format!("button_parameter{k}_loaded"))).collect(),
                            group: eg,
                        }
                    })
                    .collect();
                UnitControls {
                    enabled: r.add(&g, "enabled", POWER, 1.0, false),
                    mix: pot(&g, "mix", 1.0, false),
                    super1: pot(&g, "super1", 0.5, true),
                    mix_mode: r.add(&g, "mix_mode", TOGGLE, 0.0, false),
                    clear: r.add(&g, "clear", PUSH, 0.0, true),
                    focused: r.add(&g, "focused_effect", Behavior::Button { mode: ButtonMode::Toggle, states: 4 }, 0.0, false),
                    release: r.add(&g, "rekordcraft_release", TOGGLE, 0.0, false),
                    tap_bpm: r.add(&g, "rekordcraft_tap_bpm", Behavior::Plain, 0.0, false),
                    // Unit 1 starts on deck 1 and unit 2 on deck 2, as in Mixxx.
                    routes: ROUTES
                        .iter()
                        .enumerate()
                        .map(|(i, route)| r.add(&g, &format!("group_{route}_enable"), POWER, (i + 1 == u && u <= 2 || u > UNITS && i + 1 + UNITS == u) as u8 as f64, false))
                        .collect(),
                    single: (u <= single::UNITS).then(|| SingleControls::new(r, &g)),
                    pad: (u > UNITS).then(|| PadControls::new(r, &g)),
                    group: g,
                    slots,
                }
            })
            .collect();
        FxControls { units, first, last: r.len() as ControlId - 1 }
    }

    pub fn owns(&self, id: ControlId) -> bool {
        (self.first..=self.last).contains(&id)
    }

    /// Put effect `n` (from 1; 0 empties it) in a slot. Takes effect at the next buffer.
    pub fn load(&self, reg: &Registry, unit: usize, slot: usize, n: usize) {
        reg.set(&self.units[unit].slots[slot].loaded_effect, n as f64);
    }
}

/// Delay memory: stereo frames, written in a circle.
pub(crate) struct Ring {
    buf: Vec<f32>,
    /// Frames written so far.
    pub(crate) w: u64,
}

impl Ring {
    pub(crate) fn new() -> Self {
        Ring { buf: vec![0.0; RING_FRAMES * 2], w: 0 }
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
    }

    #[inline]
    pub(crate) fn push(&mut self, l: f32, r: f32) {
        let i = (self.w as usize & (RING_FRAMES - 1)) * 2;
        self.buf[i] = l;
        self.buf[i + 1] = r;
        self.w += 1;
    }

    /// The frame at an absolute position (interpolated), which must be among the last
    /// `RING_FRAMES` written.
    #[inline]
    pub(crate) fn at(&self, pos: f64) -> (f32, f32) {
        let pos = pos.max(0.0);
        let i = pos.floor();
        let f = (pos - i) as f32;
        let a = (i as usize & (RING_FRAMES - 1)) * 2;
        let b = ((i as usize + 1) & (RING_FRAMES - 1)) * 2;
        (self.buf[a] + (self.buf[b] - self.buf[a]) * f, self.buf[a + 1] + (self.buf[b + 1] - self.buf[a + 1]) * f)
    }

    /// `d` frames before the next one to be written (at least 1).
    #[inline]
    fn delayed(&self, d: f64) -> (f32, f32) {
        self.at(self.w as f64 - d.clamp(1.0, (RING_FRAMES - 2) as f64))
    }
}

/// Freeverb (Jezar's public-domain design): eight combs and four all-passes per side.
pub(crate) struct Reverb {
    combs: [[Comb; 8]; 2],
    allpasses: [[Allpass; 4]; 2],
    rate: f64,
}

struct Comb {
    buf: Vec<f32>,
    len: usize,
    i: usize,
    store: f32,
}

struct Allpass {
    buf: Vec<f32>,
    len: usize,
    i: usize,
}

const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;

impl Reverb {
    pub(crate) fn new() -> Self {
        let max = |t: usize| ((t + STEREO_SPREAD) as f64 * MAX_RATE / 44_100.0).ceil() as usize + 1;
        Reverb {
            combs: std::array::from_fn(|_| std::array::from_fn(|k| Comb { buf: vec![0.0; max(COMB_TUNING[k])], len: 1, i: 0, store: 0.0 })),
            allpasses: std::array::from_fn(|_| std::array::from_fn(|k| Allpass { buf: vec![0.0; max(ALLPASS_TUNING[k])], len: 1, i: 0 })),
            rate: 0.0,
        }
    }

    pub(crate) fn set_rate(&mut self, rate: f64) {
        if rate == self.rate {
            return;
        }
        self.rate = rate;
        let len = |t: usize| (((t as f64) * rate / 44_100.0) as usize).max(1);
        for (side, (combs, aps)) in self.combs.iter_mut().zip(self.allpasses.iter_mut()).enumerate() {
            for (c, t) in combs.iter_mut().zip(COMB_TUNING) {
                c.len = len(t + side * STEREO_SPREAD).min(c.buf.len());
                c.i = 0;
            }
            for (a, t) in aps.iter_mut().zip(ALLPASS_TUNING) {
                a.len = len(t + side * STEREO_SPREAD).min(a.buf.len());
                a.i = 0;
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        for c in self.combs.iter_mut().flatten() {
            c.buf.fill(0.0);
            c.store = 0.0;
        }
        for a in self.allpasses.iter_mut().flatten() {
            a.buf.fill(0.0);
        }
    }

    #[inline]
    pub(crate) fn tick(&mut self, input: f32, feedback: f32, damp: f32) -> (f32, f32) {
        let mut out = [0f32; 2];
        for (side, o) in out.iter_mut().enumerate() {
            let mut acc = 0.0;
            for c in &mut self.combs[side] {
                let y = c.buf[c.i];
                c.store = y * (1.0 - damp) + c.store * damp;
                c.buf[c.i] = input + c.store * feedback;
                c.i = if c.i + 1 >= c.len { 0 } else { c.i + 1 };
                acc += y;
            }
            for a in &mut self.allpasses[side] {
                let b = a.buf[a.i];
                let y = -acc + b;
                a.buf[a.i] = acc + b * 0.5;
                a.i = if a.i + 1 >= a.len { 0 } else { a.i + 1 };
                acc = y;
            }
            *o = acc;
        }
        (out[0], out[1])
    }
}

/// A soft saturation close to tanh for |x| < 3.
#[inline]
fn sat(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Unchanged within ±1, softly held under ±2 beyond: keeps feedback from running away.
#[inline]
pub(crate) fn limit(x: f32) -> f32 {
    if x.abs() <= 1.0 {
        x
    } else {
        x.signum() * (1.0 + sat(x.abs() - 1.0) * 0.5)
    }
}

/// What a slot needs to know about the sound it works on.
#[derive(Clone, Copy)]
pub(crate) struct Ctx {
    pub(crate) rate: f64,
    /// Frames per beat (the routed deck's tempo; 120 BPM without one).
    pub(crate) beat: f64,
}

/// One slot's state: the memory of every effect, so any can be loaded.
pub(crate) struct Slot {
    kind: Option<Kind>,
    /// Enable ramp, 0 (off) to 1 (on).
    ramp: f32,
    was_on: bool,
    ring: Ring,
    reverb: Reverb,
    pitch: Stretch,
    pitch_in: Vec<f32>,
    biquads: [Biquad; 4],
    /// Moog ladder stages per side.
    ladder: [[f32; 4]; 2],
    /// Phaser all-passes: (x1, y1) per stage per side; its feedback.
    phaser: [[(f32, f32); 12]; 2],
    phaser_fb: [f32; 2],
    phase: f64,
    /// Smoothed values: delay time, cutoffs.
    smooth: [f64; 3],
    hold: [f32; 2],
    hold_count: f64,
    env: f32,
    noise: u32,
    /// Roll and brake: where they started, frames since, speed.
    start: f64,
    count: f64,
    speed: f64,
    len: f64,
}

impl Slot {
    pub(crate) fn new() -> Self {
        Slot {
            kind: None,
            ramp: 0.0,
            was_on: false,
            ring: Ring::new(),
            reverb: Reverb::new(),
            pitch: Stretch::preset_cheaper(2, 48_000),
            pitch_in: vec![0.0; crate::MAX_FRAMES * 2],
            biquads: [Biquad::default(); 4],
            ladder: [[0.0; 4]; 2],
            phaser: [[(0.0, 0.0); 12]; 2],
            phaser_fb: [0.0; 2],
            phase: 0.0,
            smooth: [-1.0; 3],
            hold: [0.0; 2],
            hold_count: 0.0,
            env: 0.0,
            noise: 0x1234_5678,
            start: 0.0,
            count: 0.0,
            speed: 1.0,
            len: 0.0,
        }
    }

    /// Back to silence, as when an effect is loaded.
    pub(crate) fn reset(&mut self) {
        self.ring.clear();
        self.clear();
    }

    /// Start over without emptying the delay memory, which takes too long while sound plays.
    pub(crate) fn restart(&mut self) {
        self.clear();
        self.start();
    }

    fn clear(&mut self) {
        self.reverb.clear();
        self.pitch.reset();
        for b in &mut self.biquads {
            b.reset();
        }
        self.ladder = [[0.0; 4]; 2];
        self.phaser = [[(0.0, 0.0); 12]; 2];
        self.phaser_fb = [0.0; 2];
        self.phase = 0.0;
        self.smooth = [-1.0; 3];
        self.hold = [0.0; 2];
        self.hold_count = 0.0;
        self.env = 0.0;
    }

    /// Switched on: roll and brake start from now.
    fn start(&mut self) {
        self.start = self.ring.w as f64;
        self.count = 0.0;
        self.speed = 1.0;
        self.len = 0.0;
    }

    /// Ease a smoothed value toward its target, once per buffer.
    fn ease(&mut self, k: usize, target: f64, amount: f64) -> f64 {
        let s = &mut self.smooth[k];
        *s = if *s < 0.0 { target } else { *s + (target - *s) * amount };
        *s
    }

    pub(crate) fn process(&mut self, kind: Kind, p: &[f64; PARAMS], b: &[bool; BUTTONS], buf: &mut [f32], ctx: Ctx) {
        let rate = ctx.rate;
        let beats = |v: f64| BEATS[(v * (BEATS.len() - 1) as f64).round().clamp(0.0, (BEATS.len() - 1) as f64) as usize];
        match kind {
            Kind::Echo => {
                let target = (beats(p[0]) * ctx.beat).min((RING_FRAMES - 4) as f64);
                let delay = self.ease(0, target, 0.3);
                let (fb, pp, send) = (p[1] as f32 * 0.95, p[2] as f32, p[3] as f32);
                for fr in buf.chunks_exact_mut(2) {
                    let (dl, dr) = self.ring.delayed(delay);
                    let (fl, fr_) = (dl * fb, dr * fb);
                    let wl = fr[0] * send + (1.0 - pp) * fl + pp * fr_;
                    let wr = fr[1] * send + (1.0 - pp) * fr_ + pp * fl;
                    self.ring.push(limit(wl), limit(wr));
                    fr[0] += dl;
                    fr[1] += dr;
                }
            }
            Kind::Reverb => {
                self.reverb.set_rate(rate);
                let feedback = (p[0] * 0.28 + 0.7) as f32;
                let damp = (p[1] * 0.4) as f32;
                let send = p[2] as f32;
                for fr in buf.chunks_exact_mut(2) {
                    let input = (fr[0] + fr[1]) * 0.015 * send;
                    let (l, r) = self.reverb.tick(input, feedback, damp);
                    fr[0] += l * 3.0;
                    fr[1] += r * 3.0;
                }
            }
            Kind::Filter | Kind::Moog => {
                let hz = |v: f64| 20.0 * (20_000.0f64 / 20.0).powf(v.clamp(0.0, 1.0));
                let lp = self.ease(0, p[0], 0.5);
                let hp = self.ease(1, p[2], 0.5);
                if kind == Kind::Filter {
                    let q = 0.5 + p[1] * 6.0;
                    if lp < 0.999 {
                        self.biquads[0].set(Shape::LowPass, hz(lp), q, rate);
                        self.biquads[1].set(Shape::LowPass, hz(lp), std::f64::consts::FRAC_1_SQRT_2, rate);
                    }
                    if hp > 0.001 {
                        self.biquads[2].set(Shape::HighPass, hz(hp), q, rate);
                        self.biquads[3].set(Shape::HighPass, hz(hp), std::f64::consts::FRAC_1_SQRT_2, rate);
                    }
                    for fr in buf.chunks_exact_mut(2) {
                        for (ch, x) in fr.iter_mut().enumerate() {
                            let mut y = *x;
                            if lp < 0.999 {
                                let a = self.biquads[0].tick(ch, y);
                                y = self.biquads[1].tick(ch, a);
                            }
                            if hp > 0.001 {
                                let a = self.biquads[2].tick(ch, y);
                                y = self.biquads[3].tick(ch, a);
                            }
                            *x = y;
                        }
                    }
                } else {
                    let g = (1.0 - (-2.0 * PI * hz(lp).min(rate * 0.45) / rate).exp()) as f32;
                    let k = (p[1] * 3.9) as f32;
                    if hp > 0.001 {
                        self.biquads[2].set(Shape::HighPass, hz(hp), 0.9, rate);
                    }
                    for fr in buf.chunks_exact_mut(2) {
                        for (ch, x) in fr.iter_mut().enumerate() {
                            let mut y = *x;
                            if lp < 0.999 || k > 0.0 {
                                let s = &mut self.ladder[ch];
                                let mut v = sat(y - k * s[3]);
                                for st in s.iter_mut() {
                                    *st += g * (v - sat(*st));
                                    v = *st;
                                }
                                // Resonance takes level; give some back.
                                y = s[3] * (1.0 + k * 0.5);
                            }
                            if hp > 0.001 {
                                y = self.biquads[2].tick(ch, y);
                            }
                            *x = y;
                        }
                    }
                }
            }
            Kind::Flanger => {
                let period = beats(p[0]) * ctx.beat;
                let (depth, regen, mix) = (p[1], p[3] as f32 * 0.9, p[4] as f32);
                let center = (0.5 + p[2] * 4.5) * 1e-3 * rate;
                for fr in buf.chunks_exact_mut(2) {
                    self.phase = (self.phase + 1.0 / period.max(1.0)).fract();
                    let d = center * (1.0 + depth * (2.0 * PI * self.phase).sin()) + 1.0;
                    let (wl, wr) = self.ring.delayed(d);
                    self.ring.push(fr[0] + wl * regen, fr[1] + wr * regen);
                    fr[0] = fr[0] * (1.0 - 0.5 * mix) + wl * 0.5 * mix;
                    fr[1] = fr[1] * (1.0 - 0.5 * mix) + wr * 0.5 * mix;
                }
            }
            Kind::Phaser => {
                let period = beats(p[0]) * ctx.beat;
                let (range, fb, mix) = (p[1], p[2] as f32 * 0.7, p[5] as f32);
                let stages = 2 * (1 + (p[3] * 5.0).round() as usize);
                let stereo = p[4] * 0.5;
                for fr in buf.chunks_exact_mut(2) {
                    self.phase = (self.phase + 1.0 / period.max(1.0)).fract();
                    for (ch, x) in fr.iter_mut().enumerate() {
                        let lfo = 0.5 + 0.5 * (2.0 * PI * (self.phase + stereo * ch as f64)).sin();
                        let f = 200.0 * (1.0 + range * 20.0).powf(lfo);
                        let t = (PI * f.min(rate * 0.45) / rate).tan();
                        let a = ((t - 1.0) / (t + 1.0)) as f32;
                        let mut v = *x + self.phaser_fb[ch] * fb;
                        for s in self.phaser[ch].iter_mut().take(stages) {
                            let y = a * v + s.0 - a * s.1;
                            *s = (v, y);
                            v = y;
                        }
                        self.phaser_fb[ch] = v;
                        *x = *x * (1.0 - 0.5 * mix) + v * 0.5 * mix;
                    }
                }
            }
            Kind::Bitcrusher => {
                let bits = 16.0 - p[0] * 14.0;
                let scale = 2f64.powf(bits - 1.0) as f32;
                let step = 1.0 - p[1].powf(0.5) * 0.98;
                for fr in buf.chunks_exact_mut(2) {
                    self.hold_count += step;
                    if self.hold_count >= 1.0 {
                        self.hold_count -= 1.0;
                        self.hold = [fr[0], fr[1]];
                    }
                    fr[0] = (self.hold[0] * scale).round() / scale;
                    fr[1] = (self.hold[1] * scale).round() / scale;
                }
            }
            Kind::Autopan => {
                let period = beats(p[0]) * ctx.beat;
                let sharp = 1.0 + (1.0 - p[1]) * 8.0;
                let width = p[2] as f32;
                for fr in buf.chunks_exact_mut(2) {
                    self.phase = (self.phase + 1.0 / period.max(1.0)).fract();
                    let s = ((2.0 * PI * self.phase).sin() * sharp).clamp(-1.0, 1.0);
                    let pos = (0.5 + 0.5 * s) as f32;
                    fr[0] *= 1.0 - width * pos;
                    fr[1] *= 1.0 - width * (1.0 - pos);
                }
            }
            Kind::Tremolo => {
                let period = beats(p[1]) * ctx.beat;
                let depth = p[0] as f32;
                let sharp = 0.5 + (1.0 - p[2]) * 10.0;
                for fr in buf.chunks_exact_mut(2) {
                    self.phase = (self.phase + 1.0 / period.max(1.0)).fract();
                    let w = (0.5 + (2.0 * PI * self.phase).cos() * sharp).clamp(0.0, 1.0) as f32;
                    let g = 1.0 - depth * (1.0 - w);
                    fr[0] *= g;
                    fr[1] *= g;
                }
            }
            Kind::Distortion => {
                let drive = p[0] as f32;
                let g = 1.0 + drive * 30.0;
                for x in buf.iter_mut() {
                    *x = if b[0] { (*x * g).clamp(-1.0, 1.0) * (1.0 - 0.6 * drive) } else { sat(*x * g) * (1.0 - 0.5 * drive) };
                }
            }
            Kind::Roll => {
                if self.len == 0.0 {
                    self.len = (beats(p[0]) * ctx.beat).clamp(1.0, (RING_FRAMES - 4) as f64).round();
                }
                let mix = p[1] as f32;
                for fr in buf.chunks_exact_mut(2) {
                    let (l, r) = if self.count < self.len {
                        self.ring.push(fr[0], fr[1]);
                        (fr[0], fr[1])
                    } else {
                        self.ring.at(self.start + self.count % self.len)
                    };
                    self.count += 1.0;
                    fr[0] += (l - fr[0]) * mix;
                    fr[1] += (r - fr[1]) * mix;
                }
            }
            Kind::Brake => {
                let time = (beats(p[0]) * ctx.beat).max(1.0);
                let mix = p[1] as f32;
                for fr in buf.chunks_exact_mut(2) {
                    self.ring.push(fr[0], fr[1]);
                    let (l, r) = if self.speed > 0.0 {
                        let v = self.ring.at(self.start.min(self.ring.w as f64 - 1.0));
                        self.start += self.speed;
                        self.speed -= 1.0 / time;
                        v
                    } else {
                        (0.0, 0.0)
                    };
                    fr[0] += (l - fr[0]) * mix;
                    fr[1] += (r - fr[1]) * mix;
                }
            }
            Kind::Noise => {
                let level = p[0] as f32 * 0.3;
                let f = 200.0 * 100f64.powf(p[1]);
                self.biquads[0].set(Shape::LowPass, f.min(rate * 0.45), 0.7, rate);
                for fr in buf.chunks_exact_mut(2) {
                    for (ch, x) in fr.iter_mut().enumerate() {
                        self.noise ^= self.noise << 13;
                        self.noise ^= self.noise >> 17;
                        self.noise ^= self.noise << 5;
                        let n = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
                        *x += self.biquads[0].tick(ch, n) * level;
                    }
                }
            }
            Kind::Compressor => {
                let thr_db = -40.0 * p[0] as f32;
                let ratio = 1.0 + p[1] as f32 * 19.0;
                let att = (-1.0 / (rate * (0.001 + p[2] * 0.099))).exp() as f32;
                let rel = (-1.0 / (rate * (0.02 + p[3] * 0.98))).exp() as f32;
                let makeup = if b[0] { -thr_db * (1.0 - 1.0 / ratio) * 0.5 } else { 0.0 };
                for fr in buf.chunks_exact_mut(2) {
                    let peak = fr[0].abs().max(fr[1].abs());
                    let c = if peak > self.env { att } else { rel };
                    self.env = peak + (self.env - peak) * c;
                    let db = 20.0 * self.env.max(1e-6).log10();
                    let over = (db - thr_db).max(0.0);
                    let g = 10f32.powf((makeup - over * (1.0 - 1.0 / ratio)) / 20.0);
                    fr[0] *= g;
                    fr[1] *= g;
                }
            }
            Kind::Pitch => {
                let semis = ((p[0] - 0.5) * 24.0) as f32;
                let mix = p[1] as f32;
                self.pitch.set_transpose_factor_semitones(semis, None);
                let n = buf.len();
                self.pitch_in[..n].copy_from_slice(buf);
                self.pitch.process(&self.pitch_in[..n], &mut buf[..n]);
                for (o, i) in buf.iter_mut().zip(&self.pitch_in[..n]) {
                    *o = *i + (*o - *i) * mix;
                }
            }
        }
    }
}

/// What the units hold at start, off.
const DEFAULTS: [[&str; SLOTS]; UNITS] = [
    ["Reverb", "Filter", "Flanger"],
    ["Echo", "Roll", "Phaser"],
    ["Echo", "Reverb", "Filter"],
    ["Flanger", "Phaser", "Bitcrusher"],
];

/// The audio-thread half.
pub struct FxCore {
    c: Arc<FxControls>,
    slots: Vec<Slot>,
    /// A unit's input (its decks, summed) and work buffers.
    pub(crate) bus: Vec<Vec<f32>>,
    used: [bool; ALL_UNITS],
    dry: Vec<f32>,
    tmp: Vec<f32>,
    mix_now: [f32; ALL_UNITS],
    /// Frames since a PAD FX unit's release echo started.
    released: [f64; ALL_UNITS],
    singles: Vec<Single>,
    /// The PAD FX units' own.
    pads: Vec<Single>,
    /// The mode each unit is in, and where the other mode left the slots' knobs.
    single_now: [bool; single::UNITS],
    metas: [[f64; SLOTS]; single::UNITS],
    /// Mixer Mode External: FX1 and FX2 once more for every deck and the sampler, whose sounds
    /// leave apart and cannot share a unit's bus.
    voices: Option<Box<Voices>>,
}

/// The channels FX1 and FX2 can be on, but the master.
const VOICE_ROUTES: usize = SAMPLER_ROUTE;

/// A unit's sound of its own for one channel.
struct Voice {
    slots: [Slot; SLOTS],
    single: Single,
    mix: f32,
}

pub struct Voices(Vec<Voice>);

impl Voices {
    pub(crate) fn new() -> Box<Self> {
        Box::new(Voices((0..single::UNITS * VOICE_ROUTES).map(|_| Voice { slots: std::array::from_fn(|_| Slot::new()), single: Single::new(), mix: 1.0 }).collect()))
    }
}

impl FxCore {
    pub fn new(c: Arc<FxControls>) -> Self {
        let mut fx = FxCore {
            c,
            slots: (0..ALL_UNITS * SLOTS).map(|_| Slot::new()).collect(),
            bus: (0..UNITS).map(|_| vec![0.0; crate::MAX_FRAMES * 2]).collect(),
            used: [false; ALL_UNITS],
            dry: vec![0.0; crate::MAX_FRAMES * 2],
            tmp: vec![0.0; crate::MAX_FRAMES * 2],
            mix_now: [1.0; ALL_UNITS],
            released: [0.0; ALL_UNITS],
            singles: (0..single::UNITS).map(|_| Single::new()).collect(),
            pads: (0..PAD_UNITS).map(|_| Single::new()).collect(),
            single_now: [false; single::UNITS],
            metas: [[0.5; SLOTS]; single::UNITS],
            voices: None,
        };
        for (u, names) in DEFAULTS.iter().enumerate() {
            for (s, name) in names.iter().enumerate() {
                let n = EFFECTS.iter().position(|m| m.name == *name).map_or(0, |i| i + 1);
                fx.load(u, s, n);
            }
        }
        fx
    }

    pub fn owns(&self, id: ControlId) -> bool {
        self.c.owns(id)
    }

    /// A control of ours changed.
    pub fn event(&mut self, id: ControlId, v: f64) {
        let c = self.c.clone();
        for u in 0..ALL_UNITS {
            let uc = &c.units[u];
            if self.single_event(u, uc, id, v) {
                return;
            }
            if id == uc.super1.id {
                for (s, sc) in uc.slots.iter().enumerate() {
                    sc.meta.publish(v);
                    self.apply_links(u, s);
                }
                return;
            }
            if id == uc.clear.id && v > 0.0 {
                for s in 0..SLOTS {
                    self.load(u, s, 0);
                }
                return;
            }
            for (s, sc) in uc.slots.iter().enumerate() {
                let cur = sc.loaded_effect.get().round() as i64;
                let n = EFFECTS.len() as i64;
                // Step through the effects, past the end back to the first.
                let step = |by: i64| ((cur - 1 + by).rem_euclid(n) + 1) as usize;
                if id == sc.meta.id || sc.link_type.iter().chain(&sc.link_inverse).any(|c| c.id == id) {
                    self.apply_links(u, s);
                } else if id == sc.loaded_effect.id {
                    self.load(u, s, v.round().max(0.0) as usize);
                } else if id == sc.next.id && v > 0.0 {
                    self.load(u, s, step(1));
                } else if id == sc.prev.id && v > 0.0 {
                    self.load(u, s, step(-1));
                } else if id == sc.selector.id && v != 0.0 {
                    self.load(u, s, step(v.signum() as i64));
                } else if id == sc.clear.id && v > 0.0 {
                    self.load(u, s, 0);
                } else if (id == sc.beats_down.id || id == sc.beats_up.id) && v > 0.0 {
                    let by = if id == sc.beats_up.id { 1.0 } else { -1.0 };
                    let m = (cur >= 1).then(|| EFFECTS.get(cur as usize - 1)).flatten();
                    match m.and_then(|m| m.beat_param()) {
                        Some(b) => {
                            let steps = (BEATS.len() - 1) as f64;
                            let i = (sc.params[b].get() * steps).round();
                            sc.params[b].publish((i + by).clamp(0.0, steps) / steps);
                        }
                        None => {
                            // rekordbox's percentage, in 10 % steps; the knob's depth stays.
                            if let Some(k) = m.and_then(|m| m.pct_param()) {
                                sc.params[k].publish((((sc.params[k].get() * 10.0).round() + by).clamp(0.0, 10.0)) / 10.0);
                            }
                        }
                    }
                } else {
                    continue;
                }
                return;
            }
        }
    }

    /// What a control does in single mode, if it does something else there.
    fn single_event(&mut self, u: usize, uc: &UnitControls, id: ControlId, v: f64) -> bool {
        let Some(c) = &uc.single else { return false };
        if id == c.mode.id {
            self.set_single(u, uc, v > 0.0);
            return true;
        }
        if id == c.effect.id {
            self.load_single(u, uc, c.index());
            return true;
        }
        if !self.single_now[u] {
            return false;
        }
        if id == uc.super1.id {
            uc.slots[0].meta.publish(v);
            return true;
        }
        let n = single::EFFECTS.len() as i64;
        let step = |by: i64| (c.index() as i64 + by).rem_euclid(n) as usize;
        for (s, sc) in uc.slots.iter().enumerate() {
            let first = s == 0;
            if id == sc.meta.id {
                return true;
            } else if id == sc.next.id || id == sc.prev.id || id == sc.selector.id {
                let by = if id == sc.prev.id { -v } else { v };
                if first && by != 0.0 {
                    self.load_single(u, uc, step(by.signum() as i64));
                }
                return true;
            } else if id == sc.beats_up.id || id == sc.beats_down.id {
                if first && v > 0.0 {
                    c.move_step(if id == sc.beats_up.id { 1 } else { -1 });
                }
                return true;
            }
        }
        false
    }

    /// Go between three effects and one. What was on goes off; each mode finds its knobs where
    /// it left them.
    fn set_single(&mut self, u: usize, uc: &UnitControls, on: bool) {
        if std::mem::replace(&mut self.single_now[u], on) == on {
            return;
        }
        for (sc, kept) in uc.slots.iter().zip(&mut self.metas[u]) {
            sc.enabled.publish(0.0);
            let now = sc.meta.get();
            sc.meta.publish(std::mem::replace(kept, now));
        }
    }

    /// Choose the single effect: it comes with its own beat and the knobs its SNAPSHOT kept.
    fn load_single(&mut self, u: usize, uc: &UnitControls, n: usize) {
        let Some(c) = &uc.single else { return };
        c.effect.publish(n as f64);
        c.beat.publish(c.saved[n].step() as f64);
        let knobs = c.saved[n].knobs();
        for (k, v) in knobs.into_iter().enumerate() {
            if self.single_now[u] {
                uc.slots[k + 1].meta.publish(f64::from(v));
                uc.slots[k + 1].enabled.publish(0.0);
            } else {
                self.metas[u][k + 1] = f64::from(v);
            }
        }
        self.singles[u].load(single::EFFECTS[n].kind);
    }

    fn load(&mut self, u: usize, s: usize, n: usize) {
        let sc = &self.c.units[u].slots[s];
        let m = (n >= 1).then(|| EFFECTS.get(n - 1)).flatten();
        let slot = &mut self.slots[u * SLOTS + s];
        slot.kind = m.map(|m| m.kind);
        slot.reset();
        slot.start();
        sc.loaded_effect.publish(if m.is_some() { n as f64 } else { 0.0 });
        sc.loaded.publish(m.is_some() as u8 as f64);
        let params = m.map(|m| m.params).unwrap_or(&[]);
        let buttons = m.map(|m| m.buttons).unwrap_or(&[]);
        sc.num_params.publish(params.len() as f64);
        sc.num_buttons.publish(buttons.len() as f64);
        // A PAD FX unit keeps the parameters the pad set before loading its effect.
        if u >= UNITS {
            for k in 0..PARAMS {
                sc.params_loaded[k].publish((k < params.len()) as u8 as f64);
                sc.link_type[k].publish(0.0);
            }
            for (k, b) in sc.buttons_loaded.iter().enumerate() {
                b.publish((k < buttons.len()) as u8 as f64);
            }
            return;
        }
        for k in 0..PARAMS {
            let pm = params.get(k);
            sc.params_loaded[k].publish(pm.is_some() as u8 as f64);
            sc.params[k].publish(pm.map(|p| p.default).unwrap_or(0.0));
            sc.link_type[k].publish(pm.map(|p| p.link as u8 as f64).unwrap_or(0.0));
            sc.link_inverse[k].publish(pm.map(|p| p.inverse as u8 as f64).unwrap_or(0.0));
        }
        for k in 0..BUTTONS {
            sc.buttons_loaded[k].publish((k < buttons.len()) as u8 as f64);
            sc.buttons[k].publish(0.0);
        }
        if let Some(m) = m {
            sc.meta.publish(m.meta);
        }
        self.apply_links(u, s);
    }

    fn apply_links(&self, u: usize, s: usize) {
        let sc = &self.c.units[u].slots[s];
        let meta = sc.meta.get();
        let n = sc.num_params.get() as usize;
        for k in 0..n.min(PARAMS) {
            if let Some(v) = Link::from(sc.link_type[k].get()).apply(meta, sc.link_inverse[k].get_bool()) {
                sc.params[k].publish(v);
            }
        }
    }

    /// Whether a unit changes the sound now: on, with an effect on or still fading out.
    fn active(&self, u: usize) -> bool {
        let uc = &self.c.units[u];
        let single = self.single_now.get(u) == Some(&true);
        uc.enabled.get_bool()
            && ((0..SLOTS).any(|s| {
                let slot = &self.slots[u * SLOTS + s];
                slot.kind.is_some() && (!single && uc.slots[s].enabled.get_bool() || slot.ramp > 0.0)
            }) || self.singles.get(u).is_some_and(|s| s.sounds(single && uc.slots[0].enabled.get_bool()))
                || uc.pad.as_ref().is_some_and(|c| self.pads[u - UNITS].sounds(c.on.get_bool())))
    }

    /// Start a buffer: empty the buses.
    pub(crate) fn begin(&mut self, frames: usize) {
        for (b, used) in self.bus.iter_mut().zip(self.used.iter_mut()) {
            if *used {
                b[..frames * 2].fill(0.0);
            }
            *used = false;
        }
    }

    /// The unit channel `n` (0-based: decks, preview decks, sampler players) goes through, if
    /// any: the first active one routed to it (a sampler player by the S route).
    pub(crate) fn unit_for_deck(&mut self, n: usize, frames: usize) -> Option<usize> {
        let route = if n < MASTER_ROUTE {
            n
        } else if n >= crate::NUM_DECKS + crate::NUM_PREVIEW {
            SAMPLER_ROUTE
        } else {
            return None;
        };
        let u = (0..UNITS).find(|&u| self.c.units[u].routes[route].get_bool() && !self.c.units[u].routes[MASTER_ROUTE].get_bool() && self.active(u))?;
        if !self.used[u] {
            self.bus[u][..frames * 2].fill(0.0);
            self.used[u] = true;
        }
        Some(u)
    }

    /// Run the decks' units and add them to `mix`; `beat_of` gives the frames per beat of deck n.
    pub(crate) fn mix_buses(&mut self, mix: &mut [f32], rate: u32, beat_of: impl Fn(usize) -> Option<f64>) {
        let frames = mix.len() / 2;
        for u in 0..UNITS {
            if !self.used[u] {
                continue;
            }
            let beat = (0..MASTER_ROUTE).filter(|&n| self.c.units[u].routes[n].get_bool()).find_map(&beat_of);
            let mut bus = std::mem::take(&mut self.bus[u]);
            self.run(u, &mut bus[..frames * 2], rate, beat);
            for (o, s) in mix.iter_mut().zip(&bus[..frames * 2]) {
                *o += s;
            }
            self.bus[u] = bus;
        }
    }

    /// Run deck `n`'s PAD FX unit on its sound, if a pad effect is on; `beat` is the deck's frames
    /// per beat.
    pub(crate) fn pad(&mut self, n: usize, buf: &mut [f32], rate: u32, beat: Option<f64>) {
        let u = UNITS + n;
        if n >= PAD_UNITS || !self.active(u) {
            if n < PAD_UNITS {
                self.released[u] = 0.0;
            }
            return;
        }
        if self.c.units[u].release.get_bool() {
            let len = beat.unwrap_or(f64::from(rate) * 0.5).max(1.0);
            for fr in buf.chunks_exact_mut(2) {
                let g = (1.0 - self.released[u] / len).max(0.0) as f32;
                fr[0] *= g;
                fr[1] *= g;
                self.released[u] += 1.0;
            }
        } else {
            self.released[u] = 0.0;
        }
        self.run(u, buf, rate, beat);
    }

    /// Run the units routed to the main mix on it.
    pub(crate) fn master(&mut self, mix: &mut [f32], rate: u32, beat: Option<f64>) {
        for u in 0..UNITS {
            if self.c.units[u].routes[MASTER_ROUTE].get_bool() && self.active(u) {
                self.run(u, mix, rate, beat);
            }
        }
    }

    /// Voices for [`FxCore::split`]; the ones it had come back.
    pub(crate) fn set_voices(&mut self, v: Box<Voices>) -> Option<Box<Voices>> {
        self.voices.replace(v)
    }

    /// Mixer Mode External: run the unit channel `n` (0–3 the decks, 4 the sampler) is assigned
    /// to on its sound alone.
    pub(crate) fn split(&mut self, n: usize, io: &mut [f32], rate: u32, beat: Option<f64>) {
        let Some(mut voices) = self.voices.take() else { return };
        let route = if n < MASTER_ROUTE { n } else { SAMPLER_ROUTE };
        for u in 0..single::UNITS {
            let uc = &self.c.units[u];
            if !uc.routes[route].get_bool() || uc.routes[MASTER_ROUTE].get_bool() || !uc.enabled.get_bool() {
                continue;
            }
            let v = &mut voices.0[u * VOICE_ROUTES + n.min(VOICE_ROUTES - 1)];
            for (slot, of) in v.slots.iter_mut().zip(&self.slots[u * SLOTS..]) {
                if slot.kind != of.kind {
                    slot.kind = of.kind;
                    slot.ramp = 0.0;
                    slot.was_on = false;
                    slot.reset();
                }
            }
            if let Some(c) = &uc.single {
                v.single.load(single::EFFECTS[c.index()].kind);
            }
            let single = self.single_now[u];
            let sounds = v.slots.iter().zip(&uc.slots).any(|(s, c)| s.kind.is_some() && (!single && c.enabled.get_bool() || s.ramp > 0.0)) || v.single.sounds(single && uc.slots[0].enabled.get_bool());
            if sounds {
                self.swap(u, v);
                self.run(u, io, rate, beat);
                self.swap(u, v);
                break;
            }
        }
        self.voices = Some(voices);
    }

    /// Put a voice in its unit's place, or back.
    fn swap(&mut self, u: usize, v: &mut Voice) {
        self.slots[u * SLOTS..][..SLOTS].swap_with_slice(&mut v.slots);
        std::mem::swap(&mut self.singles[u], &mut v.single);
        std::mem::swap(&mut self.mix_now[u], &mut v.mix);
    }

    fn run(&mut self, u: usize, io: &mut [f32], rate: u32, beat: Option<f64>) {
        let n = io.len();
        // BPM tap mode: the tapped tempo in place of the deck's.
        let tap = self.c.units[u].tap_bpm.get();
        let beat = if tap > 0.0 { Some(f64::from(rate) * 60.0 / tap) } else { beat };
        let ctx = Ctx { rate: f64::from(rate), beat: beat.unwrap_or(f64::from(rate) * 0.5) };
        let ease = 1.0 - (-1.0 / (rate as f32 * 0.01)).exp();
        self.dry[..n].copy_from_slice(io);
        let uc = &self.c.units[u];
        let single = self.single_now.get(u) == Some(&true);
        for s in 0..SLOTS {
            let sc = &uc.slots[s];
            let slot = &mut self.slots[u * SLOTS + s];
            let Some(kind) = slot.kind else { continue };
            let on = !single && sc.enabled.get_bool();
            if on && !slot.was_on {
                slot.start();
            }
            slot.was_on = on;
            if !on && slot.ramp <= 0.0 {
                continue;
            }
            let p: [f64; PARAMS] = std::array::from_fn(|k| sc.params[k].get());
            let b: [bool; BUTTONS] = std::array::from_fn(|k| sc.buttons[k].get_bool());
            let tmp = &mut self.tmp[..n];
            tmp.copy_from_slice(io);
            slot.process(kind, &p, &b, tmp, ctx);
            let target = on as u8 as f32;
            for (o, w) in io.chunks_exact_mut(2).zip(tmp.chunks_exact(2)) {
                slot.ramp += (target - slot.ramp) * ease;
                if (slot.ramp - target).abs() < 1e-4 {
                    slot.ramp = target;
                }
                o[0] += (w[0] - o[0]) * slot.ramp;
                o[1] += (w[1] - o[1]) * slot.ramp;
            }
        }
        if let (Some(c), Some(s)) = (&uc.single, self.singles.get_mut(u)) {
            s.run(c, &uc.slots, single && uc.slots[0].enabled.get_bool(), io, ctx);
        }
        if let Some(c) = &uc.pad {
            let effect = (c.effect.get().max(0.0) as usize).min(single::EFFECTS.len() - 1);
            let ask = single::Ask { effect, step: c.beat.get(), knobs: std::array::from_fn(|k| c.knobs[k].get()), buttons: [false; 2] };
            self.pads[u - UNITS].play(&ask, c.on.get_bool(), io, ctx);
        }
        // The unit's mix: dry to wet.
        let mix = uc.mix.get() as f32;
        for (o, d) in io.chunks_exact_mut(2).zip(self.dry.chunks_exact(2)) {
            self.mix_now[u] += (mix - self.mix_now[u]) * ease;
            o[0] = d[0] + (o[0] - d[0]) * self.mix_now[u];
            o[1] = d[1] + (o[1] - d[1]) * self.mix_now[u];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Arc<Registry>, FxCore) {
        let reg = Arc::new(Registry::new());
        let c = Arc::new(FxControls::new(&reg));
        (reg, FxCore::new(c))
    }

    fn sine(frames: usize, hz: f64, rate: f64) -> Vec<f32> {
        (0..frames * 2).map(|i| (0.5 * (2.0 * PI * hz * (i / 2) as f64 / rate).sin()) as f32).collect()
    }

    fn by_name(name: &str) -> usize {
        EFFECTS.iter().position(|m| m.name == name).unwrap() + 1
    }

    #[test]
    fn loading_sets_up_the_slot() {
        let (_reg, mut fx) = setup();
        let c = fx.c.clone();
        let s = &c.units[0].slots[0];
        fx.event(s.loaded_effect.id, by_name("Echo") as f64);
        assert_eq!(s.loaded.get(), 1.0);
        assert_eq!(s.num_params.get(), 4.0);
        assert_eq!(s.params_loaded[3].get(), 1.0);
        assert_eq!(s.params_loaded[4].get(), 0.0);
        // Send is linked to meta (0.5).
        assert_eq!(s.params[3].get(), 0.5);
        fx.event(s.next.id, 1.0);
        assert_eq!(effect(s.loaded_effect.get()).unwrap().name, "Reverb");
        fx.event(s.selector.id, -1.0);
        assert_eq!(effect(s.loaded_effect.get()).unwrap().name, "Echo");
        fx.event(s.prev.id, 1.0);
        assert_eq!(effect(s.loaded_effect.get()).unwrap().name, EFFECTS.last().unwrap().name);
        fx.event(s.clear.id, 1.0);
        assert_eq!(s.loaded.get(), 0.0);
    }

    #[test]
    fn super_knob_drives_linked_parameters() {
        let (_reg, mut fx) = setup();
        let c = fx.c.clone();
        let s = &c.units[1].slots[0];
        fx.event(s.loaded_effect.id, by_name("Filter") as f64);
        fx.event(c.units[1].super1.id, 0.25);
        assert_eq!(s.meta.get(), 0.25);
        assert_eq!(s.params[0].get(), 0.5, "low-pass halfway closed");
        assert_eq!(s.params[2].get(), 0.0, "high-pass open");
        fx.event(c.units[1].super1.id, 0.75);
        assert_eq!(s.params[0].get(), 1.0);
        assert_eq!(s.params[2].get(), 0.5);
        // Unlinked: the parameter stays.
        s.link_type[0].publish(0.0);
        s.meta.publish(0.0);
        fx.event(s.meta.id, 0.0);
        assert_eq!(s.params[0].get(), 1.0);
    }

    #[test]
    fn every_effect_changes_the_sound_and_stays_finite() {
        for n in 1..=EFFECTS.len() {
            let (_reg, mut fx) = setup();
            let c = fx.c.clone();
            let s = &c.units[0].slots[0];
            fx.event(s.loaded_effect.id, n as f64);
            s.meta.publish(1.0);
            fx.event(s.meta.id, 1.0);
            // Every parameter somewhere in the middle, so each effect does something.
            for (k, p) in effect(n as f64).unwrap().params.iter().enumerate() {
                if p.link == Link::None {
                    s.params[k].publish(if p.beats { 0.3 } else { 0.6 });
                }
            }
            s.enabled.publish(1.0);
            let rate = 48_000.0;
            let mut diff = 0.0f64;
            for block in 0..40 {
                let dry = sine(512, 220.0 + block as f64, rate);
                let mut io = dry.clone();
                fx.run(0, &mut io, 48_000, Some(rate * 0.25));
                assert!(io.iter().all(|x| x.is_finite() && x.abs() < 8.0), "{}", EFFECTS[n - 1].name);
                diff += io.iter().zip(&dry).map(|(a, b)| f64::from((a - b).abs())).sum::<f64>();
            }
            assert!(diff > 1.0, "{} does nothing ({diff})", EFFECTS[n - 1].name);
            // Off: back to the dry sound once the ramp is down.
            s.enabled.publish(0.0);
            for _ in 0..20 {
                let mut io = sine(512, 220.0, rate);
                fx.run(0, &mut io, 48_000, Some(rate * 0.25));
            }
            let dry = sine(512, 220.0, rate);
            let mut io = dry.clone();
            fx.run(0, &mut io, 48_000, Some(rate * 0.25));
            assert_eq!(io, dry, "{} off", EFFECTS[n - 1].name);
        }
    }

    #[test]
    fn echo_repeats_on_the_beat() {
        let (_reg, mut fx) = setup();
        let c = fx.c.clone();
        let s = &c.units[0].slots[0];
        fx.event(s.loaded_effect.id, by_name("Echo") as f64);
        // 1/2 beat at 1000 frames per beat; full send, no feedback.
        s.params[0].publish(3.0 / 9.0);
        s.params[1].publish(0.0);
        s.params[3].publish(1.0);
        s.enabled.publish(1.0);
        // Let the enable ramp settle on silence first.
        for _ in 0..10 {
            let mut z = vec![0.0f32; 1024];
            fx.run(0, &mut z, 48_000, Some(1000.0));
        }
        let mut io = vec![0.0f32; 2048];
        io[0] = 1.0;
        io[1] = 1.0;
        fx.run(0, &mut io, 48_000, Some(1000.0));
        assert!((io[1000] - 1.0).abs() < 1e-3 && (io[1001] - 1.0).abs() < 1e-3, "{}", io[1000]);
        assert!(io[2..1000].iter().all(|x| x.abs() < 1e-6));
    }

    #[test]
    fn a_pad_fx_unit_works_on_its_deck_beside_fx1() {
        let (engine, mut core) = crate::Engine::offline();
        // FX1 on deck 1 with its filter on (no tail), then deck 1's PAD FX unit with noise.
        let fx1 = &engine.fx.units[0];
        engine.set(&fx1.slots[1].enabled, 1.0);
        let pad = &engine.fx.units[UNITS];
        assert!(pad.routes[0].get_bool() && !pad.routes[1].get_bool(), "on deck 1 only");
        let s = &pad.slots[0];
        let noise = by_name("White Noise");
        engine.set(&s.params[0], 1.0);
        engine.set(&s.loaded_effect, noise as f64);
        let mut out = vec![0.0f32; 1024];
        core.process(&mut out, 2, 48_000);
        assert!(out.iter().all(|x| *x == 0.0), "silent while off");
        // The pad's level stays: loading a PAD FX unit keeps what the pad set.
        assert_eq!(s.params[0].get(), 1.0);
        engine.set(&s.enabled, 1.0);
        for _ in 0..5 {
            core.process(&mut out, 2, 48_000);
        }
        assert!(out.iter().any(|x| x.abs() > 0.01), "noise from deck 1's pad");
        engine.set(&s.enabled, 0.0);
        for _ in 0..20 {
            core.process(&mut out, 2, 48_000);
        }
        assert!(out.iter().all(|x| x.abs() < 1e-3), "off when the pad is let go");
    }

    /// rekordbox's S assign button: the unit works on the sampler's players.
    #[test]
    fn units_work_on_the_sampler_through_the_engine() {
        let (engine, mut core) = crate::Engine::offline();
        let u = &engine.fx.units[0];
        for r in &u.routes {
            engine.set(r, 0.0);
        }
        engine.set(&u.routes[SAMPLER_ROUTE], 1.0);
        engine.fx.load(&engine.controls, 0, 0, by_name("White Noise"));
        engine.set(&u.slots[0].enabled, 1.0);
        engine.set(&u.super1, 1.0);
        let mut out = vec![0.0f32; 1024];
        for _ in 0..5 {
            core.process(&mut out, 2, 48_000);
        }
        assert!(out.iter().any(|x| x.abs() > 0.01), "noise on the sampler");
    }

    #[test]
    fn units_work_on_the_main_mix_through_the_engine() {
        let (engine, mut core) = crate::Engine::offline();
        let u = &engine.fx.units[0];
        engine.set(&u.routes[MASTER_ROUTE], 1.0);
        engine.fx.load(&engine.controls, 0, 0, by_name("White Noise"));
        let mut out = vec![0.0f32; 1024];
        core.process(&mut out, 2, 48_000);
        assert!(out.iter().all(|x| *x == 0.0), "silent while off");
        engine.set(&u.slots[0].enabled, 1.0);
        engine.set(&u.super1, 1.0);
        for _ in 0..5 {
            core.process(&mut out, 2, 48_000);
        }
        assert!(out.iter().any(|x| x.abs() > 0.01), "noise on the master");
    }
}

#[cfg(test)]
mod beat_button_tests {
    use super::*;

    #[test]
    fn beat_buttons_step_the_beat_value() {
        let r = Registry::new();
        let c = Arc::new(FxControls::new(&r));
        let mut fx = FxCore::new(c.clone());
        let s = &c.units[0].slots[0];
        let echo = EFFECTS.iter().position(|e| e.name == "Echo").unwrap() + 1;
        fx.event(s.loaded_effect.id, echo as f64);
        let b = EFFECTS[echo - 1].beat_param().unwrap();
        let steps = (BEATS.len() - 1) as f64;
        let before = (s.params[b].get() * steps).round();
        fx.event(s.beats_up.id, 1.0);
        assert_eq!((s.params[b].get() * steps).round(), before + 1.0);
        fx.event(s.beats_down.id, 1.0);
        fx.event(s.beats_down.id, 1.0);
        assert_eq!((s.params[b].get() * steps).round(), before - 1.0);
    }
}
