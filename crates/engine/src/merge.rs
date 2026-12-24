//! rekordbox's MERGE FX (its manual, p. 185): one button to leave a track with. On, a build up:
//! an effect on the deck (BUILD FX) and a sound of its own (BUILD SAMPLE), both shaped by one
//! knob. Off, the RELEASE FX ends the track and the sound, and a while later the DROP SAMPLE
//! plays.
//!
//! Two units, `[MergeFx1]` for deck 1 or 3 and `[MergeFx2]` for deck 2 or 4. What MERGE FX1–4
//! are made of is in `[MergeFx]` (`typeT_build_fx` and so on), each an index of the lists here.
//! The names, the presets, how long after the release the drop comes and how far the knob takes
//! each part follow rekordbox 7; the effects' and samples' sound is rekordcraft's own, the
//! samples drawn by [`kit`] beforehand.

use crate::control::{Behavior, Control, ControlId, Registry};
use crate::dsp::{Biquad, Filter, Shape};
use crate::fx::{limit, Ctx, Kind, Slot, BUTTONS, PARAMS};
use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

pub const UNITS: usize = 2;
/// MERGE FX1–4.
pub const TYPES: usize = 4;

pub const BUILD_FX: [&str; 10] = ["ECHO", "FILTER ECHO", "JET ECHO", "SPACE UP", "SPACE DOWN", "ROLL", "ROLL UP", "ZIP DOWN", "LONG DOWN ECHO", "BRAKE DOWN ECHO"];
pub const BUILD_SAMPLES: [&str; 13] = [
    "-",
    "MOBIUS UP SAW",
    "MOBIUS LFO UP SAW",
    "MOBIUS DOWN SAW",
    "NOISE",
    "REPEAT SNARE9",
    "REPEAT UP SNARE9",
    "REPEAT SNARE8",
    "REPEAT UP SNARE8",
    "REPEAT CLAP",
    "REPEAT CYMBAL",
    "REPEAT SAMPLE",
    "REPEAT UP SAMPLE",
];
/// Effects, then samples that play over a short echo.
pub const RELEASE_FX: [&str; 15] = [
    "-",
    "ECHO OUT",
    "UP ECHO OUT",
    "DOWN ECHO OUT",
    "REVERB OUT",
    "VINYL BRAKE ECHO",
    "CRASH CYMBAL",
    "SNARE",
    "BOOM DOWN LIFTER1",
    "BOOM DOWN LIFTER2",
    "NOISE DOWN LIFTER1",
    "NOISE DOWN LIFTER2",
    "IMPACT KICK",
    "IMPACT SNARE",
    "SHORT BOOM",
];
pub const DROP_SAMPLES: [&str; 5] = ["-", "NEEDLE SCRATCH NOISE", "HORN", "REWIND", "SAMPLER"];

const ECHO_OUT: usize = 1;
const UP_ECHO_OUT: usize = 2;
const DOWN_ECHO_OUT: usize = 3;
const REVERB_OUT: usize = 4;
const BRAKE_ECHO: usize = 5;
const FIRST_RELEASE_SAMPLE: usize = 6;
/// From the release to the drop: this many beats after an echo or a reverb …
const DROP_BEATS: f64 = 2.0;
/// … and this long (seconds) after the brake and the samples of [`RELEASE_FX`].
const DROP_S: [f64; 10] = [1.0, 1.8, 0.72, 2.0, 1.6, 2.2, 3.6, 1.5, 2.5, 0.72];

/// What one of MERGE FX1–4 is made of: indices of the lists above.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Pattern {
    pub build_fx: usize,
    pub build_sample: usize,
    pub release_fx: usize,
    pub drop_sample: usize,
}

const fn pattern(build_fx: usize, build_sample: usize, release_fx: usize, drop_sample: usize) -> Pattern {
    Pattern { build_fx, build_sample, release_fx, drop_sample }
}

/// rekordbox's presets.
pub const PRESETS: [(&str, Pattern); 8] = [
    ("SNARE RISER", pattern(1, 5, 13, 0)),
    ("ROLL RISER", pattern(5, 1, 8, 0)),
    ("JET RISER", pattern(2, 4, 5, 1)),
    ("SPACE RISER", pattern(3, 2, 2, 0)),
    ("FILTER DROP", pattern(1, 4, 1, 0)),
    ("SPACE DROP", pattern(4, 0, 5, 0)),
    ("ZIP DROP", pattern(7, 3, 12, 0)),
    ("ECHO DROP", pattern(9, 0, 5, 3)),
];
/// The presets MERGE FX1–4 start with.
pub const DEFAULTS: [usize; TYPES] = [0, 3, 5, 7];

/// `state` of a unit.
pub const OFF: f64 = 0.0;
pub const BUILDING: f64 = 1.0;
pub const RELEASING: f64 = 2.0;

pub struct UnitControls {
    /// The MERGE FX button.
    pub enabled: Arc<Control>,
    /// Ends it at once, without the release.
    pub cancel: Arc<Control>,
    /// The knob: 0.5 is the centre, and it goes back there on release.
    pub knob: Arc<Control>,
    /// 0 is the unit's first deck (1 or 2), 1 its second (3 or 4).
    pub deck: Arc<Control>,
    pub assign: [Arc<Control>; 2],
    /// Which of MERGE FX1–4, from 0.
    pub kind: Arc<Control>,
    pub next: Arc<Control>,
    pub prev: Arc<Control>,
    /// Published: [`OFF`], [`BUILDING`] or [`RELEASING`].
    pub state: Arc<Control>,
}

pub struct MergeControls {
    /// Preferences' "Enable MERGE FX".
    pub on: Arc<Control>,
    /// The deck stops when its MERGE FX has ended.
    pub stop_deck: Arc<Control>,
    /// SAMPLE VOL; 0.5 is as made.
    pub volume: Arc<Control>,
    pub units: [UnitControls; UNITS],
    types: [[Arc<Control>; 4]; TYPES],
}

impl MergeControls {
    pub fn new(r: &Registry) -> Self {
        let units = std::array::from_fn(|u| {
            let g = format!("[MergeFx{}]", u + 1);
            let push = |item: &str| r.add(&g, item, Behavior::BUTTON, 0.0, true);
            UnitControls {
                enabled: r.add(&g, "enabled", Behavior::TOGGLE, 0.0, false),
                cancel: push("cancel"),
                knob: r.add(&g, "super1", Behavior::pot(0.0, 1.0), 0.5, false),
                deck: r.add(&g, "deck", Behavior::Plain, 0.0, false),
                assign: std::array::from_fn(|k| push(&format!("assign_deck{}", u + 1 + 2 * k))),
                kind: r.add(&g, "type", Behavior::Plain, 0.0, false),
                next: push("type_next"),
                prev: push("type_prev"),
                state: r.add(&g, "state", Behavior::Plain, OFF, false),
            }
        });
        let types = std::array::from_fn(|t| {
            let p = PRESETS[DEFAULTS[t]].1;
            [("build_fx", p.build_fx), ("build_sample", p.build_sample), ("release_fx", p.release_fx), ("drop_sample", p.drop_sample)]
                .map(|(part, v)| r.add("[MergeFx]", &format!("type{}_{part}", t + 1), Behavior::Plain, v as f64, false))
        });
        let g = "[MergeFx]";
        MergeControls {
            on: r.add(g, "enabled", Behavior::Plain, 0.0, false),
            stop_deck: r.add(g, "stop_deck", Behavior::Plain, 0.0, false),
            volume: r.add(g, "volume", Behavior::pot(0.0, 1.0), 0.5, false),
            units,
            types,
        }
    }

    /// What MERGE FX `t` (from 0) is made of.
    pub fn pattern(&self, t: usize) -> Pattern {
        let [a, b, c, d] = std::array::from_fn(|k| self.types[t.min(TYPES - 1)][k].get().max(0.0) as usize);
        pattern(a.min(BUILD_FX.len() - 1), b.min(BUILD_SAMPLES.len() - 1), c.min(RELEASE_FX.len() - 1), d.min(DROP_SAMPLES.len() - 1))
    }

    /// Heard from the next time MERGE FX is turned on.
    pub fn set_pattern(&self, t: usize, p: Pattern) {
        for (c, v) in self.types[t].iter().zip([p.build_fx, p.build_sample, p.release_fx, p.drop_sample]) {
            c.publish(v as f64);
        }
    }
}

/// A sampler slot's sound for REPEAT SAMPLE (part 0) or SAMPLER (part 1) of a MERGE FX: stereo
/// frames and their rate.
pub type Clip = (Arc<Vec<f32>>, u32);

// ---- the samples ----

const KIT_RATE: f64 = 48_000.0;
const SNARE9: usize = 0;
const SNARE8: usize = 1;
const CLAP: usize = 2;
const CYMBAL: usize = 3;
/// Those of [`RELEASE_FX`], then of [`DROP_SAMPLES`].
const KIT_RELEASE: usize = 4;
const KIT_DROP: usize = 13;
const KIT_LEN: usize = 16;

static KIT: OnceLock<Vec<Vec<f32>>> = OnceLock::new();

/// Draw the samples, once: some tenths of a second, so not on the audio or the UI thread.
/// Until then MERGE FX plays without them.
pub fn kit() -> &'static [Vec<f32>] {
    KIT.get_or_init(|| (0..KIT_LEN).map(draw).collect())
}

struct Noise(u32);

impl Noise {
    #[inline]
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// One sample of the kit: stereo frames at [`KIT_RATE`], its peak at 0.8.
fn draw(k: usize) -> Vec<f32> {
    let secs = [0.3, 0.3, 0.35, 0.5, 2.4, 0.9, 2.2, 1.8, 2.4, 3.8, 1.8, 2.8, 0.9, 0.9, 1.5, 1.1][k];
    let n = (secs * KIT_RATE) as usize;
    let mut noise = Noise(0x02f6_e2b1 + k as u32 * 7919);
    let mut f = [Biquad::default(); 3];
    let mut phase = [0f64; 8];
    let mut out = Vec::with_capacity(n * 2);
    let decay = |t: f64, s: f64| (-t / s).exp();
    // The frequency falling from `a` to `b`, most of the way within `s` seconds.
    let fall = |t: f64, a: f64, b: f64, s: f64| b + (a - b) * decay(t, s);
    let turn = |p: &mut f64, hz: f64| {
        *p = (*p + hz / KIT_RATE).fract();
        *p
    };
    let sine = |p: f64| (2.0 * PI * p).sin();
    match k {
        CYMBAL | 4 => f[0].set(Shape::HighPass, if k == CYMBAL { 6_500.0 } else { 3_500.0 }, 0.8, KIT_RATE),
        CLAP => f[0].set(Shape::HighPass, 700.0, 0.7, KIT_RATE),
        _ => f[0].set(Shape::HighPass, 900.0, 0.7, KIT_RATE),
    }
    f[1].set(Shape::LowPass, if k == CLAP { 2_600.0 } else { 9_000.0 }, 0.9, KIT_RATE);
    for i in 0..n {
        let t = i as f64 / KIT_RATE;
        let white = [noise.next(), noise.next()];
        // Filtered noise, a little wider than mono.
        if matches!(k, 6..=9) && i % 32 == 0 {
            let hz = match k {
                6 | 7 => fall(t, 2_500.0, 120.0, 0.35),
                8 => fall(t, 14_000.0, 150.0, 0.7),
                _ => fall(t, 16_000.0, 150.0, 1.2),
            };
            f[2].set(Shape::LowPass, hz, 1.1, KIT_RATE);
        }
        let hiss: [f64; 2] = std::array::from_fn(|c| {
            let w = white[0] * 0.75 + white[c] * 0.25;
            f64::from(if matches!(k, 6..=9) { f[2].tick(c, w) } else { let h = f[0].tick(c, w); f[1].tick(c, h) })
        });
        let (tone, air) = match k {
            SNARE9 => {
                let (a, b) = (turn(&mut phase[0], fall(t, 260.0, 185.0, 0.02)), turn(&mut phase[1], fall(t, 420.0, 330.0, 0.02)));
                ((sine(a) * 0.6 + sine(b) * 0.35) * decay(t, 0.05), 0.9 * decay(t, 0.075))
            }
            SNARE8 => {
                let (a, b) = (turn(&mut phase[0], 238.0), turn(&mut phase[1], 476.0));
                ((sine(a) * 0.7 + sine(b) * 0.4) * decay(t, 0.07), 0.45 * decay(t, 0.05))
            }
            CLAP => {
                let bursts: f64 = [0.0, 0.011, 0.023].iter().filter(|s| t >= **s).map(|s| decay(t - s, 0.006)).sum();
                (0.0, bursts + if t > 0.03 { 0.6 * decay(t - 0.03, 0.08) } else { 0.0 })
            }
            CYMBAL | 4 => {
                let metal: f64 = [317.0, 465.0, 604.0, 823.0, 1_116.0, 1_493.0].iter().enumerate().map(|(j, hz)| if turn(&mut phase[j], hz * 4.1) < 0.5 { 1.0 } else { -1.0 }).sum();
                let s = if k == CYMBAL { 0.12 } else { 0.6 };
                // Through the noise's filter on the next frames would smear it: a high pass by hand.
                let high = metal - phase[7];
                phase[7] += high * 0.6;
                (high * 0.06 * decay(t, s), decay(t, s))
            }
            5 => {
                let a = turn(&mut phase[0], fall(t, 300.0, 180.0, 0.03));
                (sine(a) * 0.7 * decay(t, 0.09), 0.8 * decay(t, 0.09) + 0.25 * decay(t, 0.3))
            }
            6 | 7 | 12 => {
                let (from, to, s) = [(110.0, 28.0, 0.7), (75.0, 32.0, 0.5), (90.0, 38.0, 0.2)][if k == 12 { 2 } else { k - 6 }];
                let a = turn(&mut phase[0], fall(t, from, to, s));
                (sine(a) * decay(t, s * 0.9), if k == 12 { 0.12 * decay(t, 0.05) } else { 0.8 * decay(t, s * 0.5) })
            }
            8 | 9 => (0.0, decay(t, if k == 8 { 0.9 } else { 1.5 })),
            10 => {
                let a = turn(&mut phase[0], fall(t, 190.0, 46.0, 0.035));
                (sine(a) * decay(t, 0.28), 0.18 * decay(t, 0.4) + 0.4 * decay(t, 0.01))
            }
            11 => {
                let a = turn(&mut phase[0], fall(t, 280.0, 170.0, 0.03));
                (sine(a) * 0.7 * decay(t, 0.1), 0.8 * decay(t, 0.1) + 0.3 * decay(t, 0.8))
            }
            // A needle pulled over the grooves: the noise in strokes.
            13 => {
                let stroke = (t * 5.5).fract();
                (0.0, (PI * stroke).sin().powi(2) * (1.0 - t / secs) * (0.6 + 0.4 * sine(t * 90.0)))
            }
            // An air horn: three notes, three blasts.
            14 => {
                let chord: f64 = [349.0, 440.0, 523.0].iter().enumerate().map(|(j, hz)| turn(&mut phase[j], hz * (1.0 + 0.004 * sine(t * 6.0))) * 2.0 - 1.0).sum();
                let on = [(0.0, 0.18), (0.24, 0.42), (0.48, 1.3)].iter().any(|(a, b)| (*a..*b).contains(&t));
                let env = &mut phase[6];
                *env += (f64::from(u8::from(on)) - *env) * 0.004;
                ((chord * 0.7).tanh() * *env, 0.0)
            }
            // A record spun back: a wavering tone and its hiss, faster, then slower.
            _ => {
                let speed = (PI * (t / secs).powf(0.6)).sin().max(0.0);
                let a = turn(&mut phase[0], 200.0 + 1_900.0 * speed);
                let b = turn(&mut phase[1], (200.0 + 1_900.0 * speed) * 1.52);
                let wow = 0.6 + 0.4 * sine((t * 14.0).fract());
                (((a * 2.0 - 1.0) * 0.4 + (b * 2.0 - 1.0) * 0.3) * wow * speed, 0.5 * speed * wow)
            }
        };
        let end = ((n - i) as f64 / (0.02 * KIT_RATE)).min(1.0);
        for h in hiss {
            out.push(((tone + h * air) * end) as f32);
        }
    }
    let top = out.iter().fold(1e-6f32, |a, x| a.max(x.abs()));
    out.iter_mut().for_each(|x| *x *= 0.8 / top);
    out
}

// ---- the parts ----

/// `v0` at an amount of `a0`, `v1` at `a1`, straight between and held outside.
fn lin(a: f64, a0: f64, a1: f64, v0: f64, v1: f64) -> f64 {
    v0 + (v1 - v0) * ((a - a0) / (a1 - a0)).clamp(0.0, 1.0)
}

/// Changes the pitch by reading a short delay at another speed, two readers in turns.
pub(crate) struct Shifter {
    ring: Vec<f32>,
    w: usize,
    phase: f64,
}

const SHIFT_FRAMES: usize = 1 << 13;

impl Shifter {
    pub(crate) fn new() -> Self {
        Shifter { ring: vec![0.0; SHIFT_FRAMES * 2], w: 0, phase: 0.0 }
    }

    #[inline]
    pub(crate) fn tick(&mut self, x: (f32, f32), ratio: f64) -> (f32, f32) {
        const WINDOW: f64 = 2400.0;
        let i = (self.w & (SHIFT_FRAMES - 1)) * 2;
        (self.ring[i], self.ring[i + 1]) = x;
        self.w += 1;
        self.phase = (self.phase + (1.0 - ratio) / WINDOW).rem_euclid(1.0);
        let mut out = (0.0, 0.0);
        for p in [self.phase, (self.phase + 0.5).fract()] {
            let back = 2.0 + p * WINDOW;
            let whole = back as usize;
            let t = (back - whole as f64) as f32;
            let at = |k: usize, c: usize| self.ring[(self.w.wrapping_sub(k) & (SHIFT_FRAMES - 1)) * 2 + c];
            let g = (PI * p).sin().powi(2) as f32;
            out.0 += (at(whole, 0) + (at(whole + 1, 0) - at(whole, 0)) * t) * g;
            out.1 += (at(whole, 1) + (at(whole + 1, 1) - at(whole, 1)) * t) * g;
        }
        out
    }
}

/// An echo without lows whose repeats may each come higher or lower.
struct Echo {
    ring: Vec<f32>,
    w: u64,
    /// Nothing before this is read: the ring is not emptied on the audio thread.
    from: u64,
    delay: f64,
    shift: Shifter,
    hp: Biquad,
}

const ECHO_FRAMES: usize = 1 << 18;

/// How [`Echo::run`] repeats: `delay` frames apart, each `fb` of the one before and at `ratio`
/// times its pitch. `send` (what goes in) and `dry` (what stays of the sound itself) go from the
/// first value to the second within the buffer.
#[derive(Clone, Copy)]
struct Repeat {
    delay: f64,
    send: (f64, f64),
    fb: f64,
    ratio: f64,
    dry: (f64, f64),
}

fn repeat(delay: f64, send: f64, fb: f64) -> Repeat {
    Repeat { delay, send: (send, send), fb, ratio: 1.0, dry: (1.0, 1.0) }
}

/// `n` semitones as a ratio.
pub(crate) fn semis(n: f64) -> f64 {
    2f64.powf(n / 12.0)
}

impl Echo {
    fn new() -> Self {
        Echo { ring: vec![0.0; ECHO_FRAMES * 2], w: 0, from: 0, delay: 0.0, shift: Shifter::new(), hp: Biquad::default() }
    }

    fn restart(&mut self) {
        self.from = self.w;
        self.delay = 0.0;
        self.hp.reset();
    }

    #[inline]
    fn push(&mut self, l: f32, r: f32) {
        let i = (self.w as usize & (ECHO_FRAMES - 1)) * 2;
        self.ring[i] = limit(l);
        self.ring[i + 1] = limit(r);
        self.w += 1;
    }

    /// Take `buf` × `send` in without a repeat, for a release that comes later.
    fn listen(&mut self, buf: &[f32], send: f32, rate: f64) {
        self.hp.set(Shape::HighPass, 180.0, 0.7, rate);
        for fr in buf.chunks_exact(2) {
            let (l, r) = (self.hp.tick(0, fr[0]), self.hp.tick(1, fr[1]));
            self.push(l * send, r * send);
        }
    }

    fn run(&mut self, buf: &mut [f32], r: Repeat, rate: f64) {
        let delay = r.delay.clamp(1.0, (ECHO_FRAMES - 2) as f64);
        self.hp.set(Shape::HighPass, 180.0, 0.7, rate);
        let ease = 1.0 - (-1.0 / (rate * 0.05)).exp();
        let n = (buf.len() / 2).max(1) as f64;
        let along = |v: (f64, f64), i: usize| (v.0 + (v.1 - v.0) * i as f64 / n) as f32;
        for (i, fr) in buf.chunks_exact_mut(2).enumerate() {
            self.delay = if self.delay == 0.0 { delay } else { self.delay + (delay - self.delay) * ease };
            let mut e = self.back(self.delay);
            if r.ratio != 1.0 {
                e = self.shift.tick(e, r.ratio);
            }
            let (send, dry, fb) = (along(r.send, i), along(r.dry, i), r.fb as f32);
            let (x, y) = (self.hp.tick(0, fr[0]) * send, self.hp.tick(1, fr[1]) * send);
            self.push(x + e.0 * fb, y + e.1 * fb);
            fr[0] = fr[0] * dry + e.0;
            fr[1] = fr[1] * dry + e.1;
        }
    }

    #[inline]
    fn back(&self, d: f64) -> (f32, f32) {
        let pos = self.w as f64 - d;
        if pos < self.from as f64 {
            return (0.0, 0.0);
        }
        let i = pos as u64;
        let t = (pos - i as f64) as f32;
        let at = |k: u64, c: usize| self.ring[(k as usize & (ECHO_FRAMES - 1)) * 2 + c];
        (at(i, 0) + (at(i + 1, 0) - at(i, 0)) * t, at(i, 1) + (at(i + 1, 1) - at(i, 1)) * t)
    }
}

/// Run an effect of the FX units with its parameters.
fn slot(s: &mut Slot, kind: Kind, params: &[f64], buf: &mut [f32], ctx: Ctx) {
    let mut p = [0.0; PARAMS];
    p[..params.len()].copy_from_slice(params);
    s.process(kind, &p, &[false; BUTTONS], buf, ctx);
}

/// `fx::BEATS` as a parameter.
const fn beat(index: usize) -> f64 {
    index as f64 / (crate::fx::BEATS.len() - 1) as f64
}
const ONE_BEAT: f64 = beat(5);
const FOUR_BEATS: f64 = beat(7);

/// BUILD FX on the deck.
struct Build {
    /// Roll or brake; flanger or crusher; reverb.
    slots: [Box<Slot>; 3],
    echo: [Echo; 2],
    shift: Shifter,
    filter: Filter,
    /// Frames since it was turned on.
    age: f64,
}

impl Build {
    fn new() -> Self {
        Build { slots: std::array::from_fn(|_| Box::new(Slot::new())), echo: std::array::from_fn(|_| Echo::new()), shift: Shifter::new(), filter: Filter::new(KIT_RATE), age: 0.0 }
    }

    fn restart(&mut self) {
        self.slots.iter_mut().for_each(|s| s.restart());
        self.echo.iter_mut().for_each(Echo::restart);
        self.age = 0.0;
    }

    /// `x` is the knob, -1 to 1.
    fn run(&mut self, k: usize, buf: &mut [f32], x: f64, ctx: Ctx) {
        let (a, left) = (x.abs(), x <= 0.0);
        let (rate, one) = (ctx.rate, ctx.beat);
        let [e0, e1] = &mut self.echo;
        let [timed, color, space] = &mut self.slots;
        // The filter knob: low pass left of the centre, high pass right.
        let (f, shift) = (&mut self.filter, &mut self.shift);
        let mut filter = |buf: &mut [f32], x: f64| f.process_q(buf, 0.5 + x * 0.42, rate, 1.6);
        let level = lin(a, 0.0, 0.25, 0.0, 0.5);
        match k {
            0 => {
                e0.run(buf, repeat(one * if left { 0.125 } else { 0.75 }, level, 0.6), rate);
                e1.run(buf, repeat(one * 0.5, if left { lin(a, 0.0, 0.4, 0.0, 0.3) } else { 0.0 }, lin(a, 0.0, 1.0, 0.6, 0.8)), rate);
            }
            1 => {
                filter(buf, x);
                e0.run(buf, repeat(one * 0.75, level, 0.6), rate);
            }
            2 => {
                let deep = lin(a, 0.0, 1.0, 0.4, 0.9);
                slot(color, Kind::Flanger, &[FOUR_BEATS, deep, if left { 0.6 } else { 0.25 }, deep, lin(a, 0.0, 0.25, 0.0, 1.0)], buf, ctx);
                e0.run(buf, repeat(one * 0.75, level, 0.6), rate);
            }
            3 => {
                filter(buf, a * 0.7);
                if left {
                    // Its own echoes, each a little higher, take the track's place.
                    let dry = lin(a, 0.3, 1.0, 1.0, 0.0);
                    e0.run(buf, Repeat { ratio: semis(1.0), dry: (dry, dry), ..repeat(one * 0.25, lin(a, 0.0, 0.17, 0.0, 0.6), lin(a, 0.0, 0.67, 0.6, 0.93)) }, rate);
                } else {
                    slot(space, Kind::Reverb, &[0.9, 0.2, a], buf, ctx);
                }
            }
            4 => {
                filter(buf, -a * 0.7);
                if left {
                    e0.run(buf, Repeat { ratio: semis(-1.0), ..repeat(one * 0.25, lin(a, 0.0, 0.3, 0.0, 0.6), lin(a, 0.0, 1.0, 0.6, 0.9)) }, rate);
                } else {
                    slot(space, Kind::Reverb, &[0.95, 0.6, a], buf, ctx);
                }
            }
            5 => {
                let (mix, sweep) = if left { (1.0, 0.0) } else { (lin(a, 0.0, 1.0, 1.0, 0.5), lin(a, 0.0, 0.25, 0.0, 0.7)) };
                slot(timed, Kind::Roll, &[ONE_BEAT, mix], buf, ctx);
                slot(color, Kind::Flanger, &[FOUR_BEATS, 0.6, 0.4, 0.7, sweep], buf, ctx);
            }
            6 => {
                slot(timed, Kind::Roll, &[ONE_BEAT, lin(a, 0.0, 1.0, 0.5, 1.0)], buf, ctx);
                e0.run(buf, Repeat { ratio: semis(1.0), ..repeat(one * 0.25, if left { lin(a, 0.0, 0.3, 0.0, 0.35) } else { 0.0 }, 0.85) }, rate);
                pitch(shift, buf, if left { 0.0 } else { a * 12.0 });
            }
            7 => {
                pitch(shift, buf, if left { lin(a, 0.0, 0.5, 0.0, -12.0) } else { a * -12.0 });
                if left {
                    filter(buf, lin(a, 0.5, 1.0, 0.0, -1.0));
                } else {
                    slot(color, Kind::Bitcrusher, &[a * 0.6, a * 0.5], buf, ctx);
                }
            }
            8 | 9 => {
                let frames = (buf.len() / 2) as f64;
                let long = repeat(one * if left { 1.0 } else { 0.5 }, 0.8, if k == 9 { 0.9 } else { 0.75 });
                if k == 9 {
                    slot(timed, Kind::Brake, &[FOUR_BEATS, 1.0], buf, ctx);
                    e0.run(buf, long, rate);
                } else {
                    // The track gives way to its echo over the first beat.
                    let dry = |age: f64| (1.0 - age / one).max(0.0);
                    e0.run(buf, Repeat { dry: (dry(self.age), dry(self.age + frames)), ..long }, rate);
                }
                pitch(shift, buf, if left { 0.0 } else { a * -12.0 });
            }
            _ => {}
        }
        self.age += (buf.len() / 2) as f64;
    }
}

/// `buf` higher by `by` semitones. Near 0 it is left as it is, so that the centre is the track
/// itself.
fn pitch(s: &mut Shifter, buf: &mut [f32], by: f64) {
    let (wet, ratio) = (((by.abs() - 0.02) * 5.0).clamp(0.0, 1.0) as f32, semis(by));
    for fr in buf.chunks_exact_mut(2) {
        let (l, r) = s.tick((fr[0], fr[1]), ratio);
        fr[0] += (l - fr[0]) * wet;
        fr[1] += (r - fr[1]) * wet;
    }
}

/// RELEASE FX on one sound: the deck, and the build sample.
struct Release {
    echo: Echo,
    brake: Box<Slot>,
    room: Box<Slot>,
}

impl Release {
    fn new() -> Self {
        Release { echo: Echo::new(), brake: Box::new(Slot::new()), room: Box::new(Slot::new()) }
    }

    fn restart(&mut self) {
        self.echo.restart();
        self.brake.restart();
        self.room.restart();
    }

    /// Before the release: what its echo repeats at first.
    fn listen(&mut self, k: usize, buf: &[f32], rate: f64) {
        if !matches!(k, REVERB_OUT | BRAKE_ECHO) {
            self.echo.listen(buf, Self::echo(k).1 as f32, rate);
        }
    }

    /// The echo's delay in beats, its feedback and its semitones per repeat.
    fn echo(k: usize) -> (f64, f64, f64) {
        match k {
            ECHO_OUT => (0.5, 0.7, 0.0),
            UP_ECHO_OUT => (0.25, 0.8, 0.7),
            DOWN_ECHO_OUT => (0.25, 0.8, -1.05),
            _ => (0.25, 0.4, 0.0),
        }
    }

    /// `age`: frames since the release at the buffer's start.
    fn run(&mut self, k: usize, buf: &mut [f32], age: f64, ctx: Ctx) {
        let (delay, fb, by) = Self::echo(k);
        match k {
            REVERB_OUT => {
                let half = ctx.beat * 0.5;
                for (i, fr) in buf.chunks_exact_mut(2).enumerate() {
                    let g = (1.0 - (age + i as f64) / half).max(0.0) as f32;
                    fr[0] *= g;
                    fr[1] *= g;
                }
                slot(&mut self.room, Kind::Reverb, &[0.8, 0.4, 0.9], buf, ctx);
            }
            BRAKE_ECHO => {
                // A second to stand still.
                slot(&mut self.brake, Kind::Brake, &[ONE_BEAT, 1.0], buf, Ctx { beat: ctx.rate, ..ctx });
                self.echo.run(buf, repeat(ctx.beat * 0.5, 0.5, 0.55), ctx.rate);
            }
            _ => {
                let open = if age == 0.0 { 1.0 } else { 0.0 };
                self.echo.run(buf, Repeat { send: (open * fb, 0.0), dry: (open, 0.0), ratio: semis(by), ..repeat(ctx.beat * delay, 0.0, fb) }, ctx.rate);
            }
        }
    }
}

/// Where a voice reads: the kit, or a MERGE FX's clip (its part).
#[derive(Clone, Copy, PartialEq)]
enum Source {
    Kit(usize),
    Clip(usize, usize),
}

/// A sample playing once.
#[derive(Clone, Copy)]
struct Voice {
    from: Source,
    /// In the sample's frames; below 0 it still waits.
    pos: f64,
    speed: f64,
    gain: f32,
    /// Fades out when another takes over.
    leaving: bool,
}

type Clips = [[Option<Clip>; 2]; TYPES];

/// Add a voice to `out`; false when it has ended.
fn voice(v: &mut Voice, clips: &Clips, out: &mut [f32], rate: f64) -> bool {
    let (s, r): (&[f32], f64) = match v.from {
        Source::Kit(k) => match KIT.get() {
            Some(kit) => (&kit[k], KIT_RATE),
            None => return false,
        },
        Source::Clip(t, part) => match &clips[t][part] {
            Some((s, r)) => (s, f64::from(*r)),
            None => return false,
        },
    };
    let (n, step) = (s.len() / 2, r / rate * v.speed);
    let fade = (-1.0 / (rate * 0.004)).exp() as f32;
    for fr in out.chunks_exact_mut(2) {
        if v.pos >= 0.0 {
            let i = v.pos as usize;
            if i + 1 >= n || v.gain < 1e-4 {
                return false;
            }
            let t = (v.pos - i as f64) as f32;
            fr[0] += (s[i * 2] + (s[i * 2 + 2] - s[i * 2]) * t) * v.gain;
            fr[1] += (s[i * 2 + 1] + (s[i * 2 + 3] - s[i * 2 + 1]) * t) * v.gain;
        }
        v.pos += step;
        if v.leaving {
            v.gain *= fade;
        }
    }
    true
}

/// Octaves of the endless saw.
const OCTAVES: usize = 7;

/// BUILD SAMPLE: a saw that rises or falls without end, noise, or a hit repeated on the beat.
struct Sound {
    phase: [[f64; 2]; OCTAVES],
    /// Where in its octave the saw is.
    turn: f64,
    lfo: f64,
    noise: Noise,
    filter: [Biquad; 2],
    voices: [Option<Voice>; 2],
    /// The deck's beat at the buffer's start, and the last step a hit was on.
    beat: f64,
    step: i64,
}

impl Sound {
    fn new() -> Self {
        Sound { phase: std::array::from_fn(|i| [0.13 * i as f64, 0.57 * i as f64]), turn: 0.0, lfo: 0.0, noise: Noise(0x51f1_5e0d), filter: Default::default(), voices: [None; 2], beat: 0.0, step: i64::MIN }
    }

    fn restart(&mut self, beat: f64) {
        self.turn = 0.0;
        self.lfo = 0.0;
        self.filter.iter_mut().for_each(Biquad::reset);
        self.voices = [None; 2];
        self.beat = beat;
        self.step = i64::MIN;
    }

    /// Hits per beat: more the further the knob is from the centre.
    fn notes(a: f64) -> f64 {
        [1.0, 2.0, 4.0, 8.0][(a * 4.0).clamp(0.0, 3.0) as usize]
    }

    /// Write sound `k` of [`BUILD_SAMPLES`] of MERGE FX `t`. `beat` is the deck's while it plays.
    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, k: usize, t: usize, clips: &Clips, out: &mut [f32], a: f64, beat: Option<f64>, ctx: Ctx) {
        out.fill(0.0);
        let frames = out.len() / 2;
        match k {
            1..=3 => self.saw(k, out, a, ctx),
            4 => {
                // As the CFX's noise: silent in the centre, then higher and louder.
                let hz = 300.0 * 30f64.powf(a);
                self.filter[0].set(Shape::HighPass, hz * 0.6, 0.9, ctx.rate);
                self.filter[1].set(Shape::LowPass, (hz * 2.5).min(ctx.rate * 0.45), 1.2, ctx.rate);
                let level = (lin(a, 0.0, 0.3, 0.0, 0.22) + a * 0.12) as f32;
                for x in out.chunks_exact_mut(2).flat_map(|fr| fr.iter_mut().enumerate()) {
                    let y = self.filter[0].tick(x.0, self.noise.next());
                    *x.1 = self.filter[1].tick(x.0, y) * level;
                }
            }
            5..=12 => {
                let from = match k {
                    5 | 6 => Source::Kit(SNARE9),
                    7 | 8 => Source::Kit(SNARE8),
                    9 => Source::Kit(CLAP),
                    10 => Source::Kit(CYMBAL),
                    _ => Source::Clip(t, 0),
                };
                let speed = if matches!(k, 6 | 8 | 12) { semis(a * 12.0) } else { 1.0 };
                let notes = Self::notes(a);
                if let Some(b) = beat.filter(|b| (b - self.beat).abs() > 0.02) {
                    self.beat = b;
                }
                let per = 1.0 / ctx.beat;
                for i in 0..frames {
                    let step = ((self.beat + i as f64 * per) * notes + 1e-6).floor() as i64;
                    if step != self.step {
                        // Turned on within a beat, the first hit is on the next step.
                        if self.step != i64::MIN {
                            for v in self.voices.iter_mut().flatten() {
                                v.leaving = true;
                            }
                            let free = self.voices.iter().position(Option::is_none).unwrap_or(0);
                            self.voices[free] = Some(Voice { from, pos: -(i as f64) * speed, speed, gain: 0.6, leaving: false });
                        }
                        self.step = step;
                    }
                }
                self.beat += frames as f64 * per;
                for v in &mut self.voices {
                    if v.as_mut().is_some_and(|v| !voice(v, clips, out, ctx.rate)) {
                        *v = None;
                    }
                }
            }
            _ => {}
        }
    }

    /// Saws an octave apart, moving together; each fades in at one end and out at the other.
    fn saw(&mut self, k: usize, out: &mut [f32], a: f64, ctx: Ctx) {
        let up = k != 3;
        let level = 0.15 * if up { lin(a, 0.0, 1.0, 0.8, 1.0) } else { lin(a, 0.5, 1.0, 0.8, 0.0) };
        // An octave in 16 beats; the further the knob, the sooner.
        let move_ = if up { 1.0 } else { -1.0 } * (1.0 + 3.0 * a) / (16.0 * ctx.beat);
        for fr in out.chunks_exact_mut(2) {
            let to = self.turn + move_;
            self.turn = to.rem_euclid(1.0);
            // The top saw becomes the bottom one, and the other way round.
            if to >= 1.0 {
                self.phase.rotate_right(1);
            } else if to < 0.0 {
                self.phase.rotate_left(1);
            }
            self.lfo = (self.lfo + 4.0 / ctx.beat).fract();
            let trem = if k == 2 { 0.55 + 0.45 * (2.0 * PI * self.lfo).cos() } else { 1.0 };
            let mut sum = [0.0f64; 2];
            for (o, phase) in self.phase.iter_mut().enumerate() {
                let at = (o as f64 + self.turn) / OCTAVES as f64;
                let hz = 55.0 * 2f64.powf(o as f64 + self.turn);
                let g = (PI * at).sin().powi(2);
                for c in 0..2 {
                    let step = hz * if c == 0 { 0.997 } else { 1.003 } / ctx.rate;
                    let p = &mut phase[c];
                    *p = (*p + step).fract();
                    // The saw's jump rounded off (polyBLEP), or it would alias.
                    let edge = if *p < step {
                        let t = *p / step;
                        t + t - t * t - 1.0
                    } else if *p > 1.0 - step {
                        let t = (*p - 1.0) / step;
                        t * t + t + t + 1.0
                    } else {
                        0.0
                    };
                    sum[c] += (2.0 * *p - 1.0 - edge) * g;
                }
            }
            fr[0] = (sum[0] * level * trem) as f32;
            fr[1] = (sum[1] * level * trem) as f32;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Off,
    Build,
    Release,
    /// Ended or cancelled: the deck's own sound comes back.
    Fade,
}

struct Unit {
    state: State,
    /// What it works on until it is off: the deck and the MERGE FX.
    deck: usize,
    kind: usize,
    what: Pattern,
    /// The knob, -1 to 1, eased; it stays where it was for the release.
    x: f64,
    /// The release is on, also while it fades.
    released: bool,
    /// Frames since the release, and how many until the drop (None: played or cancelled).
    age: f64,
    drop: Option<f64>,
    /// Frames the release has been silent.
    quiet: f64,
    /// 1 while it is on, fading at the ends.
    wet: f32,
    /// SAMPLE VOL, eased.
    volume: f32,
    build: Build,
    release: [Release; 2],
    sound: Sound,
    /// The release's and the drop's samples.
    shots: [Option<Voice>; 2],
    tmp: Vec<f32>,
    snd: Vec<f32>,
    sounds: bool,
}

/// The longest a release rings before the deck is let go.
const MOST_S: f64 = 12.0;
/// Silent this long, a release is over.
const QUIET_S: f64 = 0.25;
const SILENCE: f32 = 0.0013;

impl Unit {
    fn new() -> Self {
        Unit {
            state: State::Off,
            deck: 0,
            kind: 0,
            what: Pattern::default(),
            x: 0.0,
            released: false,
            age: 0.0,
            drop: None,
            quiet: 0.0,
            wet: 0.0,
            volume: 1.0,
            build: Build::new(),
            release: std::array::from_fn(|_| Release::new()),
            sound: Sound::new(),
            shots: [None; 2],
            tmp: vec![0.0; crate::MAX_FRAMES * 2],
            snd: vec![0.0; crate::MAX_FRAMES * 2],
            sounds: false,
        }
    }
}

/// A deck as its MERGE FX sees it.
pub(crate) struct DeckNow {
    /// The beat at the end of the buffer, while the deck plays.
    pub beat: Option<f64>,
    /// Frames per beat.
    pub beat_frames: Option<f64>,
}

/// The audio-thread half.
pub struct MergeCore {
    c: Arc<MergeControls>,
    units: Vec<Unit>,
    clips: Clips,
}

impl MergeCore {
    pub(crate) fn new(c: Arc<MergeControls>) -> Self {
        MergeCore { c, units: (0..UNITS).map(|_| Unit::new()).collect(), clips: Default::default() }
    }

    /// Give a MERGE FX its clip; the one before comes back.
    pub(crate) fn clip(&mut self, t: usize, part: usize, clip: Option<Clip>) -> Option<Clip> {
        match self.clips.get_mut(t).and_then(|c| c.get_mut(part)) {
            Some(slot) => std::mem::replace(slot, clip),
            None => clip,
        }
    }

    pub(crate) fn event(&mut self, id: ControlId, v: f64) {
        if v < 0.5 {
            return;
        }
        for (uc, u) in self.c.units.iter().zip(&mut self.units) {
            if id == uc.cancel.id {
                uc.enabled.publish(0.0);
                uc.knob.publish(0.5);
                u.stop(true);
            }
            for (k, a) in uc.assign.iter().enumerate() {
                if id == a.id {
                    uc.deck.publish(k as f64);
                }
            }
            for (c, by) in [(&uc.next, 1), (&uc.prev, TYPES - 1)] {
                if id == c.id {
                    uc.kind.publish(((uc.kind.get() as usize + by) % TYPES) as f64);
                }
            }
        }
    }

    /// Deck `i` jumped to a hot cue: a release ends there and the drop does not come. With
    /// `loaded` it has another track, or none, and a build up ends too.
    pub(crate) fn deck_moved(&mut self, i: usize, loaded: bool) {
        for (uc, u) in self.c.units.iter().zip(&mut self.units) {
            if u.deck == i && (u.state == State::Release || loaded && u.state == State::Build) {
                uc.enabled.publish(0.0);
                uc.knob.publish(0.5);
                u.stop(false);
            }
        }
    }

    /// Run deck `i`'s MERGE FX, if any, on its sound; `past` are its parts past the effects
    /// (STEM FX), which end with it. True: the release is over and the deck is to stop.
    pub(crate) fn deck(&mut self, i: usize, buf: &mut [f32], past: Option<&mut [f32]>, now: DeckNow, rate: u32) -> bool {
        let uc = &self.c.units[i % UNITS];
        let u = &mut self.units[i % UNITS];
        let on = uc.enabled.get_bool() && self.c.on.get_bool();
        if u.state == State::Off {
            if (uc.deck.get() as usize).min(1) * UNITS + i % UNITS != i || !on {
                if !on && uc.enabled.get_bool() {
                    uc.enabled.publish(0.0);
                }
                return false;
            }
            u.start(i, uc, &self.c, now.beat.unwrap_or(0.0));
        }
        if u.deck != i {
            return false;
        }
        let rate = f64::from(rate);
        let ctx = Ctx { rate, beat: now.beat_frames.unwrap_or(rate * 0.5) };
        let frames = buf.len() / 2;
        match u.state {
            State::Build if !on => u.let_go(uc, ctx),
            // Turned on again while the last one still rings.
            State::Release | State::Fade if on => u.start(i, uc, &self.c, now.beat.unwrap_or(0.0)),
            _ => {}
        }
        if u.state == State::Build {
            let x = ((uc.knob.get() - 0.5) * 2.0).clamp(-1.0, 1.0);
            u.x += (x - u.x) * (1.0 - (-(frames as f64) / (rate * 0.03)).exp());
            if (u.x - x).abs() < 1e-3 {
                u.x = x;
            }
        }
        let releasing = u.state == State::Release;
        if let Some(past) = past.filter(|_| releasing) {
            for (o, p) in buf.iter_mut().zip(past) {
                *o += std::mem::take(p);
            }
        }
        // The build up, on the deck and as a sound of its own.
        let n = frames * 2;
        let (tmp, snd) = (&mut u.tmp[..n], &mut u.snd[..n]);
        tmp.copy_from_slice(buf);
        u.build.run(u.what.build_fx, tmp, u.x, ctx);
        let start = now.beat.map(|b| b - frames as f64 / ctx.beat);
        u.sound.run(u.what.build_sample, u.kind, &self.clips, snd, u.x.abs(), start, ctx);
        let k = u.what.release_fx;
        let mut over = false;
        if u.released {
            u.release[0].run(k, tmp, u.age, ctx);
            u.release[1].run(k, snd, u.age, ctx);
            let peak = tmp.iter().chain(snd.iter()).fold(0f32, |a, x| a.max(x.abs()));
            u.quiet = if peak < SILENCE { u.quiet + frames as f64 } else { 0.0 };
        } else {
            u.release[0].listen(k, tmp, rate);
            u.release[1].listen(k, snd, rate);
        }
        // Over to it and back within some milliseconds.
        let (to, was) = (if u.state == State::Fade { 0.0 } else { 1.0 }, u.wet);
        let step = (1.0 / (rate * 0.008)) as f32;
        for ((o, w), s) in buf.chunks_exact_mut(2).zip(tmp.chunks_exact(2)).zip(snd.chunks_exact_mut(2)) {
            u.wet += (to - u.wet).clamp(-step, step);
            for c in 0..2 {
                o[c] += (w[c] - o[c]) * u.wet;
                s[c] *= u.wet;
            }
        }
        if u.state == State::Fade && was == 0.0 {
            u.state = State::Off;
            uc.state.publish(OFF);
        }
        if u.released {
            u.age += frames as f64;
        }
        if releasing {
            if u.drop.is_some_and(|at| u.age >= at) {
                u.drop = None;
                u.shots[1] = match u.what.drop_sample {
                    0 => None,
                    4 => Some(Source::Clip(u.kind, 1)),
                    d => Some(Source::Kit(KIT_DROP + d - 1)),
                }
                .map(shot);
            }
            if u.drop.is_none() && (k == 0 || u.quiet > QUIET_S * rate || u.age > MOST_S * rate) {
                over = self.c.stop_deck.get_bool();
                // A deck that is to stop stays silent until it has.
                u.stop(false);
                if over {
                    buf.fill(0.0);
                    u.wet = 0.0;
                }
            }
        }
        u.sounds = true;
        over
    }

    /// Add the units' sounds to the mix: they have no fader of their own but SAMPLE VOL.
    pub(crate) fn mix(&mut self, mix: &mut [f32], rate: u32) {
        let to = (self.c.volume.get() * 2.0) as f32;
        for u in &mut self.units {
            if !std::mem::take(&mut u.sounds) {
                if u.shots.iter().all(Option::is_none) {
                    u.volume = to;
                    continue;
                }
                u.snd[..mix.len()].fill(0.0);
            }
            let snd = &mut u.snd[..mix.len()];
            for s in &mut u.shots {
                if s.as_mut().is_some_and(|v| !voice(v, &self.clips, snd, f64::from(rate))) {
                    *s = None;
                }
            }
            for (o, s) in mix.chunks_exact_mut(2).zip(snd.chunks_exact(2)) {
                u.volume += (to - u.volume) * 0.002;
                o[0] += s[0] * u.volume;
                o[1] += s[1] * u.volume;
            }
        }
    }
}

fn shot(from: Source) -> Voice {
    Voice { from, pos: 0.0, speed: 1.0, gain: 0.8, leaving: false }
}

impl Unit {
    fn start(&mut self, deck: usize, uc: &UnitControls, c: &MergeControls, beat: f64) {
        self.kind = (uc.kind.get().max(0.0) as usize).min(TYPES - 1);
        self.what = c.pattern(self.kind);
        self.deck = deck;
        self.state = State::Build;
        self.x = (uc.knob.get() - 0.5) * 2.0;
        self.released = false;
        self.age = 0.0;
        self.drop = None;
        self.quiet = 0.0;
        self.build.restart();
        self.release.iter_mut().for_each(Release::restart);
        self.sound.restart(beat);
        uc.state.publish(BUILDING);
    }

    /// The button is off: the release, and the drop a while later.
    fn let_go(&mut self, uc: &UnitControls, ctx: Ctx) {
        self.state = State::Release;
        self.released = true;
        self.age = 0.0;
        self.quiet = 0.0;
        self.release.iter_mut().for_each(|r| r.brake.restart());
        let k = self.what.release_fx;
        self.drop = Some(match k {
            0 => 0.0,
            ECHO_OUT..=REVERB_OUT => DROP_BEATS * ctx.beat,
            _ => DROP_S[k - BRAKE_ECHO] * ctx.rate,
        });
        if k >= FIRST_RELEASE_SAMPLE {
            self.shots[0] = Some(shot(Source::Kit(KIT_RELEASE + k - FIRST_RELEASE_SAMPLE)));
        }
        uc.knob.publish(0.5);
        uc.state.publish(RELEASING);
    }

    /// Back to the deck's own sound. A sample that already plays goes on, unless `silent`.
    fn stop(&mut self, silent: bool) {
        self.drop = None;
        if self.state != State::Off {
            self.state = State::Fade;
        }
        if silent {
            for v in self.shots.iter_mut().flatten() {
                v.leaving = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::DeckCmd;
    use crate::{Channel, Core, Engine};

    const RATE: u32 = 48_000;
    const D1: Channel = Channel::Deck(1);

    /// Deck 1 plays a chord at 120 BPM; MERGE FX1 is `p`.
    fn setup(p: Pattern) -> (Engine, Core) {
        kit();
        let (e, mut core) = Engine::offline();
        let n = 60 * RATE as usize;
        let samples: Vec<f32> = (0..n)
            .flat_map(|i| {
                let t = i as f64 / f64::from(RATE);
                let x = ([110.0, 440.0, 2_200.0].iter().map(|hz| (2.0 * PI * hz * t).sin()).sum::<f64>() * 0.15) as f32;
                [x, x]
            })
            .collect();
        e.send(D1, DeckCmd::Load { samples: Arc::new(samples), rate: RATE });
        e.send(D1, DeckCmd::Beats(Arc::new((0..120).map(|b| (f64::from(b) * 24_000.0, b % 4 == 0)).collect())));
        run(&mut core, 64);
        e.set(&e.deck(D1).file_bpm, 120.0);
        e.set(&e.merge.on, 1.0);
        e.merge.set_pattern(0, p);
        e.set(&e.deck(D1).play, 1.0);
        run(&mut core, 24_000);
        (e, core)
    }

    fn run(core: &mut Core, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        out.chunks_mut(1024).for_each(|b| core.process(b, 2, RATE));
        out
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    fn state(e: &Engine) -> f64 {
        e.merge.units[0].state.get()
    }

    /// Frames until the first of `out` above `level`.
    fn onset(out: &[f32], level: f32) -> Option<usize> {
        out.iter().position(|x| x.abs() > level).map(|i| i / 2)
    }

    #[test]
    fn the_kit_is_clean() {
        for (k, s) in kit().iter().enumerate() {
            assert!(s.iter().all(|x| x.is_finite()), "{k}");
            assert!((peak(s) - 0.8).abs() < 1e-3, "{k}: {}", peak(s));
            assert!(peak(&s[s.len() - 40..]) < 0.02, "{k} ends in silence");
            let mean = s.iter().sum::<f32>() / s.len() as f32;
            assert!(mean.abs() < 0.03, "{k}: {mean}");
        }
    }

    #[test]
    fn rekordboxs_presets() {
        let (e, _core) = Engine::offline();
        let names = |p: Pattern| [BUILD_FX[p.build_fx], BUILD_SAMPLES[p.build_sample], RELEASE_FX[p.release_fx], DROP_SAMPLES[p.drop_sample]];
        assert_eq!(names(e.merge.pattern(0)), ["FILTER ECHO", "REPEAT SNARE9", "IMPACT SNARE", "-"]);
        assert_eq!(names(e.merge.pattern(1)), ["SPACE UP", "MOBIUS LFO UP SAW", "UP ECHO OUT", "-"]);
        assert_eq!(names(e.merge.pattern(2)), ["SPACE DOWN", "-", "VINYL BRAKE ECHO", "-"]);
        assert_eq!(names(e.merge.pattern(3)), ["BRAKE DOWN ECHO", "-", "VINYL BRAKE ECHO", "REWIND"]);
    }

    #[test]
    fn every_part_stays_in_bounds_and_the_track_comes_back() {
        for (k, release) in RELEASE_FX.into_iter().enumerate() {
            // Every build effect and sound with some release.
            let p = pattern(k % BUILD_FX.len(), k % 11, k, k % 4);
            for knob in [0.0, 0.5, 1.0] {
                let (e, mut core) = setup(p);
                let u = &e.merge.units[0];
                e.set(&u.knob, knob);
                e.set(&u.enabled, 1.0);
                let out = run(&mut core, 48_000);
                assert_eq!(state(&e), BUILDING);
                assert!(out.iter().all(|x| x.is_finite()));
                e.set(&u.enabled, 0.0);
                let out = run(&mut core, 14 * 48_000);
                assert!(out.iter().all(|x| x.is_finite()));
                assert_eq!(u.knob.get(), 0.5, "the knob goes back to the centre");
                assert_eq!(state(&e), OFF, "{release} is over");
                let after = peak(&run(&mut core, 24_000));
                assert!((0.35..0.46).contains(&after), "the track as it was: {after}");
            }
        }
    }

    #[test]
    fn in_the_centre_a_filter_echo_leaves_the_track_alone() {
        let (e, mut core) = setup(pattern(1, 4, 1, 0));
        let (_e2, mut plain) = setup(pattern(1, 4, 1, 0));
        e.set(&e.merge.units[0].enabled, 1.0);
        let (a, b) = (run(&mut core, 48_000), run(&mut plain, 48_000));
        let most = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(most < 1e-3, "{most}");
        e.set(&e.merge.units[0].knob, 1.0);
        run(&mut core, 24_000);
        run(&mut plain, 24_000);
        let (a, b) = (run(&mut core, 4_800), run(&mut plain, 4_800));
        assert!(a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 0.05));
    }

    #[test]
    fn hits_come_on_the_beat_and_faster_with_the_knob() {
        // The deck's fader down: only the hits are heard.
        let (e, mut core) = setup(pattern(1, 5, 1, 0));
        e.set(&e.deck(D1).volume, 0.0);
        run(&mut core, 12_000);
        // Now at beat 1.5: the first hit is on beat 2.
        e.set(&e.merge.units[0].enabled, 1.0);
        let hits = |out: &[f32]| {
            let (mut at, mut last) = (Vec::new(), -10_000i64);
            for (i, fr) in out.chunks_exact(2).enumerate() {
                if fr[0].abs() > 0.2 && i as i64 - last > 2_000 {
                    at.push(i);
                }
                if fr[0].abs() > 0.2 {
                    last = i as i64;
                }
            }
            at
        };
        let at = hits(&run(&mut core, 48_000));
        assert_eq!(at.len(), 2, "{at:?}");
        for (h, beat) in at.iter().zip([12_000usize, 36_000]) {
            assert!(h.abs_diff(beat) < 200, "{at:?}");
        }
        e.set(&e.merge.units[0].knob, 0.8);
        run(&mut core, 24_000);
        let at = hits(&run(&mut core, 48_000));
        assert_eq!(at.len(), 8, "4 a beat past half way: {at:?}");
    }

    #[test]
    fn echo_out_drops_two_beats_later_and_the_deck_stops() {
        let (e, mut core) = setup(pattern(1, 0, 1, 2));
        let u = &e.merge.units[0];
        e.set(&e.merge.stop_deck, 1.0);
        e.set(&u.enabled, 1.0);
        run(&mut core, 48_000);
        e.set(&u.enabled, 0.0);
        let out = run(&mut core, 47_000);
        assert_eq!(state(&e), RELEASING);
        // Repeats half a beat apart, each quieter.
        let level = |k: usize| peak(&out[(k * 12_000 + 1_000) * 2..(k * 12_000 + 11_000) * 2]);
        for k in 0..3 {
            assert!((level(k + 1) / level(k) - 0.7).abs() < 0.08, "{k}: {} then {}", level(k), level(k + 1));
        }
        // The horn, one second (two beats) after the release.
        assert!(peak(&run(&mut core, 700)) < 0.25);
        assert!(peak(&run(&mut core, 6_000)) > 0.4, "the drop");
        assert_eq!(e.deck(D1).play.get(), 1.0);
        run(&mut core, 10 * 48_000);
        assert_eq!(e.deck(D1).play.get(), 0.0, "stopped");
        assert_eq!(state(&e), OFF);
        assert!(peak(&run(&mut core, 4_800)) < 1e-3);
    }

    #[test]
    fn a_hot_cue_calls_the_drop_and_the_stop_off() {
        let (e, mut core) = setup(pattern(1, 0, 1, 2));
        let (d, u) = (e.deck(D1), &e.merge.units[0]);
        e.set(&d.p.hotcues[0].set, 1.0);
        e.set(&d.p.hotcues[0].set, 0.0);
        run(&mut core, 64);
        e.set(&e.merge.stop_deck, 1.0);
        e.set(&u.enabled, 1.0);
        run(&mut core, 24_000);
        e.set(&u.enabled, 0.0);
        run(&mut core, 24_000);
        e.set(&d.p.hotcues[0].activate, 1.0);
        e.set(&d.p.hotcues[0].activate, 0.0);
        run(&mut core, 2_000);
        assert_eq!(state(&e), OFF);
        let out = run(&mut core, 5 * 48_000);
        assert!((0.35..0.46).contains(&peak(&out)), "only the track: {}", peak(&out));
        assert_eq!(d.play.get(), 1.0);
    }

    #[test]
    fn cancel_ends_it_without_a_release() {
        let (e, mut core) = setup(pattern(9, 5, 13, 3));
        let u = &e.merge.units[0];
        e.set(&u.enabled, 1.0);
        run(&mut core, 48_000);
        e.set(&u.cancel, 1.0);
        e.set(&u.cancel, 0.0);
        run(&mut core, 2_000);
        assert_eq!((state(&e), u.enabled.get()), (OFF, 0.0));
        let out = run(&mut core, 4 * 48_000);
        assert!((0.35..0.46).contains(&peak(&out)), "{}", peak(&out));
    }

    #[test]
    fn a_sampler_slots_sound_is_the_drop() {
        let (e, mut core) = setup(pattern(1, 0, 0, 4));
        let u = &e.merge.units[0];
        e.set_merge_clip(0, 1, Some((Arc::new(vec![0.9; 9_600]), 24_000)));
        e.set(&e.deck(D1).volume, 0.0);
        e.set(&u.enabled, 1.0);
        run(&mut core, 24_000);
        e.set(&u.enabled, 0.0);
        let out = run(&mut core, 24_000);
        assert!(onset(&out, 0.6).is_some_and(|f| f < 1_100), "at once without a release FX: {:?}", onset(&out, 0.6));
        let len = out.chunks_exact(2).filter(|f| f[0] > 0.5).count();
        assert!(len.abs_diff(9_600) < 1_100, "0.2 s whatever its rate: {len}");
    }

    #[test]
    fn units_choose_their_deck_and_type() {
        let (e, mut core) = setup(pattern(1, 0, 1, 0));
        let u = &e.merge.units[1];
        for (c, kind) in [(&u.next, 1.0), (&u.prev, 0.0), (&u.prev, 3.0), (&u.next, 0.0)] {
            e.set(c, 1.0);
            e.set(c, 0.0);
            run(&mut core, 64);
            assert_eq!(u.kind.get(), kind);
        }
        e.set(&u.assign[1], 1.0);
        run(&mut core, 64);
        assert_eq!(u.deck.get(), 1.0);
        assert!(e.controls.find("[MergeFx2]", "assign_deck4").is_some());
        // Not enabled in the preferences: the button does nothing.
        e.set(&e.merge.on, 0.0);
        e.set(&u.enabled, 1.0);
        run(&mut core, 64);
        assert_eq!((u.enabled.get(), u.state.get()), (0.0, OFF));
    }
}
