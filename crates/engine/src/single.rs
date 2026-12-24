//! The single mode of rekordbox's BEAT FX (its manual, p. 136 and 176–179): a unit runs one
//! effect with two knobs and two buttons of its own in place of three effects.
//!
//! In single mode a unit's three slots change their roles, so that a controller's knobs, buttons
//! and lamps work without a mapping of their own: slot 1's `enabled` and `meta` are the effect
//! and its LEVEL/DEPTH, slot 2's the first parameter's button and knob, slot 3's the second's.
//! `rekordcraft_single` on the unit is the mode, `rekordcraft_single_effect` an index into
//! [`EFFECTS`] and `rekordcraft_single_beat` one into the effect's own list of beats.
//!
//! The effects, their order, parameters and beats are rekordbox 7's; how they sound is
//! rekordcraft's own. All memory is made up front, nothing allocates on the audio thread.

use crate::control::{Behavior, Control, Registry};
use crate::dsp::{Biquad, Shape};
use crate::fx::{limit, Ctx, Reverb, Ring, SlotControls, RING_FRAMES};
use crate::merge::{semis, Shifter};
use std::f64::consts::PI;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

/// The units with a single mode: FX1 and FX2.
pub const UNITS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Delay,
    Echo,
    Spiral,
    Reverb,
    RevDelay,
    MtDelay,
    PitchEcho,
    Trans,
    Pan,
    Filter,
    Flanger,
    Phaser,
    SlipRoll,
    Roll,
    RevRoll,
    Robot,
    Pitch,
    EnigmaJet,
    MobiusSaw,
    MobiusTri,
    LowCutEcho,
    PingPong,
    Helix,
    VinylBrake,
    Stretch,
    BpfEcho,
    Noise,
    SpiralUp,
    ReverbUp,
    HpfEcho,
    LpfEcho,
    CrushEcho,
    SpiralDown,
    ReverbDown,
}

/// What an effect's ‹ › steps through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Steps {
    /// Nothing: the effect has no beat.
    None,
    /// Beats; below 0 backwards.
    Beats(&'static [f64]),
    Percent(&'static [f64]),
}

impl Steps {
    pub fn list(&self) -> &'static [f64] {
        match self {
            Steps::None => &[],
            Steps::Beats(l) | Steps::Percent(l) => l,
        }
    }

    /// Step `i` as shown between ‹ and ›.
    pub fn label(&self, i: usize) -> String {
        let Some(&v) = self.list().get(i) else { return String::new() };
        if let Steps::Percent(_) = self {
            return format!("{v:.0}%");
        }
        let sign = if v < 0.0 { "-" } else { "" };
        let v = v.abs();
        if v == 0.75 {
            "3/4".into()
        } else if v < 1.0 {
            format!("{sign}1/{:.0}", 1.0 / v)
        } else {
            format!("{sign}{v:.0}")
        }
    }
}

/// A parameter knob: its name, and whether it works from its centre to either side.
#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub name: &'static str,
    pub centre: bool,
}

pub struct Manifest {
    pub name: &'static str,
    pub kind: Kind,
    /// None where the effect has one knob only.
    pub knobs: [Option<Knob>; 2],
    pub buttons: [&'static str; 2],
    pub steps: Steps,
    /// The step it starts on.
    pub step: usize,
}

const ECHO: Steps = Steps::Beats(&[0.0625, 0.125, 0.25, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0]);
const CUT: Steps = Steps::Beats(&[0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0]);
const SWEEP: Steps = Steps::Beats(&[0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0]);
const TURN: Steps = Steps::Beats(&[
    -64.0, -32.0, -16.0, -8.0, -4.0, -2.0, -1.0, -0.5, -0.25, -0.125, -0.0625, 0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0,
]);
const ROOM: Steps = Steps::Percent(&[1.0, 10.0, 25.0, 50.0, 75.0, 90.0, 100.0]);
const TUNE: Steps = Steps::Percent(&[-50.0, -37.0, -25.0, 0.0, 26.0, 50.0, 100.0]);

/// From the minimum.
const fn m(name: &'static str) -> Option<Knob> {
    Some(Knob { name, centre: false })
}

/// From the centre.
const fn c(name: &'static str) -> Option<Knob> {
    Some(Knob { name, centre: true })
}

const fn fx(name: &'static str, kind: Kind, knobs: [Option<Knob>; 2], buttons: [&'static str; 2], steps: Steps, step: usize) -> Manifest {
    Manifest { name, kind, knobs, buttons, steps, step }
}

const CUTS: [&str; 2] = ["LOW CUT", "HI CUT"];
const HOLD: [&str; 2] = ["REV", "FREEZE"];
const TONE: [&str; 2] = ["TONE", "PHASE"];

/// rekordbox's single mode effects in its order.
pub static EFFECTS: [Manifest; 34] = [
    fx("DELAY", Kind::Delay, [c("SWING"), c("LR RATIO")], CUTS, ECHO, 5),
    fx("ECHO", Kind::Echo, [m("FEEDBACK"), c("FILTER")], HOLD, ECHO, 5),
    fx("SPIRAL", Kind::Spiral, [m("FEEDBACK"), c("PITCH")], CUTS, ECHO, 5),
    fx("REVERB", Kind::Reverb, [m("ROOM SIZE"), m("DECAY")], CUTS, ROOM, 3),
    fx("REV DELAY", Kind::RevDelay, [c("SWING"), c("LR RATIO")], CUTS, ECHO, 5),
    fx("MT DELAY", Kind::MtDelay, [c("SWING"), m("TAP NUM")], CUTS, ECHO, 5),
    fx("PITCH ECHO", Kind::PitchEcho, [m("FEEDBACK"), c("PITCH")], HOLD, ECHO, 5),
    fx("TRANS", Kind::Trans, [m("DUTY"), c("SWING")], CUTS, CUT, 4),
    fx("PAN", Kind::Pan, [m("LFO AMP"), m("LFO")], CUTS, CUT, 4),
    fx("FILTER", Kind::Filter, [m("RESONANCE"), m("LFO AMP")], TONE, SWEEP, 6),
    fx("FLANGER", Kind::Flanger, [m("FEEDBACK"), m("LFO AMP")], TONE, SWEEP, 6),
    fx("PHASER", Kind::Phaser, [m("FEEDBACK"), c("STAGE")], TONE, SWEEP, 6),
    fx("SLIP ROLL", Kind::SlipRoll, [m("DUTY"), c("SWING")], CUTS, CUT, 4),
    fx("ROLL", Kind::Roll, [m("DUTY"), c("SWING")], CUTS, CUT, 4),
    fx("REV ROLL", Kind::RevRoll, [m("DUTY"), c("SWING")], CUTS, CUT, 4),
    fx("ROBOT", Kind::Robot, [c("PITCH"), m("MOD")], CUTS, TUNE, 3),
    fx("PITCH", Kind::Pitch, [c("PITCH"), None], CUTS, TUNE, 0),
    fx("ENIGMA JET", Kind::EnigmaJet, [m("FEEDBACK"), c("MOD")], HOLD, TURN, 17),
    fx("MOBIUS SAW", Kind::MobiusSaw, [m("ECHO LEVEL"), c("MOD")], HOLD, TURN, 17),
    fx("MOBIUS TRI", Kind::MobiusTri, [m("ECHO LEVEL"), c("MOD")], HOLD, TURN, 17),
    fx("LOW CUT ECHO", Kind::LowCutEcho, [m("FEEDBACK"), c("SWING")], HOLD, ECHO, 5),
    fx("PING PONG", Kind::PingPong, [m("FEEDBACK"), c("FILTER")], HOLD, ECHO, 5),
    fx("HELIX", Kind::Helix, [c("TIME"), c("SPEED")], CUTS, CUT, 4),
    fx("VINYL BRAKE", Kind::VinylBrake, [m("REPEAT"), c("ECHO")], ["ON", "BPF"], CUT, 6),
    fx("STRETCH", Kind::Stretch, [c("LOW / HI CUT"), None], ["REPITCH", "BPF"], CUT, 5),
    fx("BPF ECHO", Kind::BpfEcho, [m("ECHO MIX"), m("MOD")], HOLD, Steps::None, 0),
    fx("NOISE", Kind::Noise, [m("VOL"), m("MOD")], ["CRUSH", "FREEZE"], Steps::None, 0),
    fx("SPIRAL UP", Kind::SpiralUp, [m("ECHO MIX"), m("PITCH")], CUTS, Steps::None, 0),
    fx("REVERB UP", Kind::ReverbUp, [m("TIME"), m("HPF")], CUTS, Steps::None, 0),
    fx("HPF ECHO", Kind::HpfEcho, [m("ECHO MIX"), m("MOD")], HOLD, Steps::None, 0),
    fx("LPF ECHO", Kind::LpfEcho, [m("ECHO MIX"), m("MOD")], HOLD, Steps::None, 0),
    fx("CRUSH ECHO", Kind::CrushEcho, [m("ECHO MIX"), m("MOD")], HOLD, Steps::None, 0),
    fx("SPIRAL DOWN", Kind::SpiralDown, [m("ECHO MIX"), m("PITCH")], CUTS, Steps::None, 0),
    fx("REVERB DOWN", Kind::ReverbDown, [m("TIME"), m("LPF")], CUTS, Steps::None, 0),
];

/// What an effect comes back with: the beat it was left on, and the knobs its SNAPSHOT kept.
pub struct Saved {
    step: AtomicUsize,
    knobs: [AtomicU32; 2],
}

impl Saved {
    pub fn step(&self) -> usize {
        self.step.load(Relaxed)
    }

    pub fn set_step(&self, i: usize) {
        self.step.store(i, Relaxed);
    }

    pub fn knobs(&self) -> [f32; 2] {
        [0, 1].map(|k| f32::from_bits(self.knobs[k].load(Relaxed)))
    }

    pub fn set_knobs(&self, v: [f32; 2]) {
        for (k, v) in self.knobs.iter().zip(v) {
            k.store(v.clamp(0.0, 1.0).to_bits(), Relaxed);
        }
    }
}

pub struct SingleControls {
    pub mode: Arc<Control>,
    pub effect: Arc<Control>,
    pub beat: Arc<Control>,
    /// One for each of [`EFFECTS`].
    pub saved: Vec<Saved>,
}

impl SingleControls {
    pub(crate) fn new(r: &Registry, group: &str) -> Self {
        SingleControls {
            mode: r.add(group, "rekordcraft_single", Behavior::TOGGLE, 0.0, true),
            effect: r.add(group, "rekordcraft_single_effect", Behavior::Plain, 0.0, true),
            beat: r.add(group, "rekordcraft_single_beat", Behavior::Plain, EFFECTS[0].step as f64, false),
            saved: EFFECTS.iter().map(|m| Saved { step: AtomicUsize::new(m.step), knobs: [0.5f32, 0.5].map(|v| AtomicU32::new(v.to_bits())) }).collect(),
        }
    }

    /// The effect chosen: an index into [`EFFECTS`].
    pub fn index(&self) -> usize {
        (self.effect.get().max(0.0) as usize).min(EFFECTS.len() - 1)
    }

    /// The step the chosen effect is on.
    pub fn step(&self) -> usize {
        (self.beat.get().max(0.0) as usize).min(EFFECTS[self.index()].steps.list().len().saturating_sub(1))
    }

    /// Move the beat by `by` steps, no further than its ends.
    pub(crate) fn move_step(&self, by: i64) {
        let last = EFFECTS[self.index()].steps.list().len() as i64 - 1;
        if last >= 0 {
            let to = (self.step() as i64 + by).clamp(0, last) as usize;
            self.beat.publish(to as f64);
            self.saved[self.index()].set_step(to);
        }
    }
}

/// What a [`Single`] is to play: an index into [`EFFECTS`], the beat (or percentage), the level
/// and the two knobs, the two buttons.
pub(crate) struct Ask {
    pub effect: usize,
    pub step: f64,
    pub knobs: [f64; 3],
    pub buttons: [bool; 2],
}

/// How far apart the smoothed values are worked out, in frames.
const CHUNK: usize = 32;
/// The longest repeat, as rekordbox's.
const MOST_S: f64 = 4.0;
/// An effect switched off rings on until it was this quiet for a whole repeat, or this long.
const SILENCE: f32 = 0.0005;
const RING_ON_S: f64 = 30.0;
/// Shepard tone's voices, an octave apart.
const VOICES: usize = 7;
/// Phaser stages at most.
const STAGES: usize = 12;

/// A delay memory read no further back than it was started.
struct Tape {
    ring: Ring,
    from: u64,
}

impl Tape {
    fn new() -> Self {
        Tape { ring: Ring::new(), from: 0 }
    }

    fn restart(&mut self) {
        self.from = self.ring.w;
    }

    fn push(&mut self, x: [f32; 2]) {
        self.ring.push(limit(x[0]), limit(x[1]));
    }

    fn at(&self, pos: f64) -> [f32; 2] {
        if pos < self.from as f64 || pos >= self.ring.w as f64 {
            return [0.0; 2];
        }
        self.ring.at(pos.min(self.ring.w as f64 - 1.0)).into()
    }

    /// `d` frames before the next one.
    fn back(&self, d: f64) -> [f32; 2] {
        self.at(self.ring.w as f64 - d.clamp(1.0, (RING_FRAMES - 2) as f64))
    }
}

/// How the effect and the sound itself go together.
#[derive(Clone, Copy, PartialEq)]
enum Mix {
    /// The effect comes over the sound, which gives way in the knob's upper half; switched off
    /// it rings on.
    Over,
    /// From the sound to the effect.
    Instead,
    /// The knob is the effect's depth.
    Depth,
    /// As `Depth`, and what the effect left in its memory rings on.
    DepthOver,
}

fn mix(kind: Kind) -> Mix {
    use Kind::*;
    match kind {
        Delay | Echo | Spiral | Reverb | RevDelay | MtDelay | PitchEcho | LowCutEcho | PingPong => Mix::Over,
        Trans | Pan | Filter | Flanger | Phaser | SlipRoll | Roll | RevRoll | Robot | Pitch | EnigmaJet | Helix => Mix::Instead,
        VinylBrake | Stretch => Mix::Depth,
        MobiusSaw | MobiusTri | Noise | BpfEcho | HpfEcho | LpfEcho | CrushEcho | SpiralUp | SpiralDown | ReverbUp | ReverbDown => Mix::DepthOver,
    }
}

/// Whether the buttons are LOW CUT and HI CUT.
fn cuts(kind: Kind) -> bool {
    use Kind::*;
    matches!(kind, Delay | Spiral | Reverb | RevDelay | MtDelay | Trans | Pan | SlipRoll | Roll | RevRoll | Robot | Pitch | Helix | SpiralUp | SpiralDown | ReverbUp | ReverbDown)
}

/// One frame's settings, eased.
#[derive(Clone, Copy)]
struct Now {
    level: f64,
    p: [f64; 2],
    b: [bool; 2],
    /// The beat's length in frames, held to what the memory takes; the beat itself (or the
    /// percentage).
    len: f64,
    step: f64,
    /// 1 while on, easing to 0 when switched off.
    on: f32,
    ctx: Ctx,
}

/// A unit's single effect: memory enough for any of them.
pub(crate) struct Single {
    kind: Kind,
    was_on: bool,
    ramp: f32,
    /// Frames since it was switched on, and since it was last heard after it was switched off.
    age: f64,
    quiet: f64,
    off_for: f64,
    tape: Tape,
    echo: Tape,
    reverb: Reverb,
    shift: Shifter,
    /// 0–1 the buttons' cuts, 2–5 the effect's own.
    filters: [Biquad; 6],
    eased: [f64; 3],
    delay: f64,
    phase: f64,
    lfo: f64,
    voices: [[f64; 2]; VOICES],
    stages: [[(f32, f32); STAGES]; 2],
    fed: [f32; 2],
    hold: [f32; 2],
    count: f64,
    pos: f64,
    speed: f64,
    /// The roll's length, to notice that it changed.
    len: f64,
    /// The memory's end when the effect was switched on.
    start: f64,
    seed: u32,
    kept_seed: u32,
}

impl Single {
    pub(crate) fn new() -> Self {
        Single {
            kind: EFFECTS[0].kind,
            was_on: false,
            ramp: 0.0,
            age: 0.0,
            quiet: 0.0,
            off_for: 0.0,
            tape: Tape::new(),
            echo: Tape::new(),
            reverb: Reverb::new(),
            shift: Shifter::new(),
            filters: [Biquad::default(); 6],
            eased: [0.5; 3],
            delay: 0.0,
            phase: 0.0,
            lfo: 0.0,
            voices: [[0.0; 2]; VOICES],
            stages: [[(0.0, 0.0); STAGES]; 2],
            fed: [0.0; 2],
            hold: [0.0; 2],
            count: 0.0,
            pos: 0.0,
            speed: 1.0,
            len: 0.0,
            start: 0.0,
            seed: 0x2545_f491,
            kept_seed: 0x2545_f491,
        }
    }

    pub(crate) fn load(&mut self, kind: Kind) {
        if kind != self.kind {
            self.kind = kind;
            // Whatever the last effect left does not ring on in this one.
            self.ramp = 0.0;
            self.was_on = false;
        }
    }

    /// Whether it is heard, given whether it is on.
    pub(crate) fn sounds(&self, on: bool) -> bool {
        on || self.ramp > 0.0
    }

    fn restart(&mut self) {
        self.age = 0.0;
        self.tape.restart();
        self.echo.restart();
        self.reverb.clear();
        for f in &mut self.filters {
            f.reset();
        }
        self.delay = 0.0;
        self.phase = 0.0;
        self.lfo = 0.0;
        for (i, v) in self.voices.iter_mut().enumerate() {
            *v = [i as f64 * 0.137, i as f64 * 0.137 + 0.31].map(f64::fract);
        }
        self.stages = [[(0.0, 0.0); STAGES]; 2];
        self.fed = [0.0; 2];
        self.hold = [0.0; 2];
        self.count = 0.0;
        self.pos = self.tape.ring.w as f64;
        self.start = self.pos;
        self.speed = 1.0;
        self.len = 0.0;
        self.kept_seed = self.seed;
    }

    pub(crate) fn run(&mut self, c: &SingleControls, slots: &[SlotControls], on: bool, io: &mut [f32], ctx: Ctx) {
        let step = EFFECTS[c.index()].steps.list().get(c.step()).copied().unwrap_or(0.5);
        let knobs = [slots[0].meta.get(), slots[1].meta.get(), slots[2].meta.get()];
        let buttons = [slots[1].enabled.get_bool(), slots[2].enabled.get_bool()];
        self.play(&Ask { effect: c.index(), step, knobs, buttons }, on, io, ctx);
    }

    pub(crate) fn play(&mut self, ask: &Ask, on: bool, io: &mut [f32], ctx: Ctx) {
        let man = &EFFECTS[ask.effect];
        self.load(man.kind);
        let (want, step) = (ask.knobs, ask.step);
        if on && !self.was_on {
            self.restart();
            self.eased = want;
        }
        if !on && self.was_on {
            self.off_for = 0.0;
            self.quiet = 0.0;
        }
        self.was_on = on;
        if !self.sounds(on) {
            return;
        }
        let over = matches!(mix(self.kind), Mix::Over | Mix::DepthOver);
        let most = (MOST_S * ctx.rate).min((RING_FRAMES - 8) as f64);
        let len = (step.abs() * ctx.beat).clamp(0.01 * ctx.rate, most);
        // FREEZE lasts as long as the effect is on, or it would never end.
        let b = [ask.buttons[0], ask.buttons[1] && (on || man.buttons[1] != "FREEZE")];
        let ease = 1.0 - (-(CHUNK as f64) / (ctx.rate * 0.015)).exp();
        let ramp_by = 1.0 - (-1.0 / (ctx.rate as f32 * 0.005)).exp();
        let mut loudest = 0f32;
        for chunk in io.chunks_mut(CHUNK * 2) {
            for (e, w) in self.eased.iter_mut().zip(want) {
                *e += (w - *e) * ease;
            }
            let mut n = Now { level: self.eased[0], p: [self.eased[1], self.eased[2]], b, len, step, on: self.ramp, ctx };
            self.tune(&n);
            for fr in chunk.chunks_exact_mut(2) {
                let target = on as u8 as f32;
                self.ramp += (target - self.ramp) * ramp_by;
                if (self.ramp - target).abs() < 1e-4 {
                    // Kept above 0 while the effect rings on.
                    self.ramp = if on || !over { target } else { 1e-5 };
                }
                n.on = if self.ramp <= 1e-5 { 0.0 } else { self.ramp };
                let x = [fr[0], fr[1]];
                let (dry, wet) = self.tick(x, &n);
                let wet = self.cut(wet, &n);
                loudest = loudest.max(wet[0].abs()).max(wet[1].abs());
                for k in 0..2 {
                    let dry = x[k] + (dry[k] - x[k]) * n.on;
                    fr[k] = dry + wet[k] * if over { 1.0 } else { n.on };
                }
                self.age += 1.0;
            }
        }
        if !on && over {
            let frames = (io.len() / 2) as f64;
            self.off_for += frames;
            self.quiet = if loudest < SILENCE { self.quiet + frames } else { 0.0 };
            if self.quiet > self.delay.max(0.25 * ctx.rate) || self.off_for > RING_ON_S * ctx.rate {
                self.ramp = 0.0;
            }
        }
    }

    /// Set the filters for the next frames.
    fn tune(&mut self, n: &Now) {
        let rate = n.ctx.rate;
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let hz = |v: f64| 20.0 * 1000f64.powf(v.clamp(0.0, 1.0));
        self.reverb.set_rate(rate);
        self.filters[0].set(Shape::HighPass, 300.0, q, rate);
        self.filters[1].set(Shape::LowPass, 3000.0, q, rate);
        // The LFO of the effects without a beat: once in two beats.
        let wobble = |amount: f64| amount * 0.18 * (2.0 * PI * self.lfo).sin();
        let mut set = |k: usize, s: Shape, f: f64, q: f64| self.filters[k].set(s, f.clamp(20.0, rate * 0.45), q, rate);
        match self.kind {
            // FILTER: to the left the repeats lose highs, to the right lows.
            Kind::Echo | Kind::PingPong | Kind::Stretch => {
                let k = n.p[(self.kind != Kind::Stretch) as usize];
                set(2, Shape::LowPass, 20_000.0 * 0.01f64.powf((1.0 - 2.0 * k).max(0.0)), q);
                set(3, Shape::HighPass, 20.0 * 200f64.powf((2.0 * k - 1.0).max(0.0)), q);
                set(4, Shape::HighPass, 500.0, 0.9);
                set(5, Shape::LowPass, 2500.0, 0.9);
            }
            Kind::LowCutEcho => set(2, Shape::HighPass, 400.0, q),
            Kind::BpfEcho => {
                let v = 0.5 + wobble(n.p[1]);
                set(2, Shape::HighPass, hz(v * n.level), 0.7 + n.level);
                set(3, Shape::LowPass, hz(1.0 - (1.0 - v) * 0.7 * n.level), 0.7 + n.level);
            }
            Kind::HpfEcho => set(2, Shape::HighPass, hz(n.level * (0.85 + wobble(n.p[1]))), 0.7 + n.level),
            Kind::LpfEcho => set(2, Shape::LowPass, hz(1.0 - n.level * (0.7 + wobble(n.p[1]))), 0.7 + n.level),
            Kind::ReverbUp => set(2, Shape::HighPass, hz(n.level * n.p[1] * 0.9), 0.8),
            Kind::ReverbDown => set(2, Shape::LowPass, hz(1.0 - n.level * n.p[1] * 0.75), 0.8),
            Kind::Noise => {
                let v = 0.35 + 0.6 * n.level + wobble(n.p[1]);
                set(2, Shape::HighPass, hz(v - 0.2), 1.2);
                set(3, Shape::LowPass, hz(v), 1.5);
            }
            Kind::VinylBrake => {
                set(4, Shape::HighPass, 500.0, 0.9);
                set(5, Shape::LowPass, 2500.0, 0.9);
            }
            Kind::Filter => {
                // Around 1 kHz, an LFO AMP of 1 reaching both ends; TONE two octaves higher.
                let wide = 0.33 * n.p[1];
                let mid = if n.b[0] { 0.72 } else { 0.55 };
                for ch in 0..2 {
                    let at = self.phase + if n.b[1] { 0.5 * ch as f64 } else { 0.0 };
                    set(2 + ch, Shape::LowPass, hz(mid + wide * (2.0 * PI * at).cos()), 0.7 + 7.0 * n.p[0]);
                }
            }
            _ => {}
        }
    }

    /// LOW CUT, HI CUT, and the BPF of VINYL BRAKE and STRETCH.
    fn cut(&mut self, mut x: [f32; 2], n: &Now) -> [f32; 2] {
        let (low, high) = match self.kind {
            Kind::VinylBrake | Kind::Stretch => (n.b[1].then_some(4), n.b[1].then_some(5)),
            _ if cuts(self.kind) => (n.b[0].then_some(0), n.b[1].then_some(1)),
            _ => (None, None),
        };
        for k in [low, high].into_iter().flatten() {
            for (ch, x) in x.iter_mut().enumerate() {
                *x = self.filters[k].tick(ch, *x);
            }
        }
        x
    }

    /// Both channels through filter `k`.
    fn pass(&mut self, k: usize, x: [f32; 2]) -> [f32; 2] {
        [self.filters[k].tick(0, x[0]), self.filters[k].tick(1, x[1])]
    }

    /// The delay eased towards `to` frames.
    fn towards(&mut self, to: f64, rate: f64) -> f64 {
        self.delay = if self.delay == 0.0 { to } else { self.delay + (to - self.delay) / (0.05 * rate) };
        self.delay
    }

    /// REV: a room behind the repeats.
    fn room(&mut self, x: [f32; 2], on: bool) -> [f32; 2] {
        if !on {
            return x;
        }
        let (l, r) = self.reverb.tick((x[0] + x[1]) * 0.015, 0.84, 0.25);
        [x[0] + l * 1.6, x[1] + r * 1.6]
    }

    /// The echo behind the effects without a beat, half a beat apart.
    fn trail(&mut self, x: [f32; 2], send: f64, n: &Now) -> [f32; 2] {
        let e = self.echo.back((0.5 * n.ctx.beat).min((RING_FRAMES - 8) as f64).round());
        let freeze = n.b[1] && self.age >= 0.5 * n.ctx.beat;
        let (send, fb) = if freeze { (0.0, 1.0) } else { (send as f32 * n.on, 0.55) };
        self.echo.push([x[0] * send + e[0] * fb, x[1] * send + e[1] * fb]);
        self.delay = 0.5 * n.ctx.beat;
        e
    }

    fn noise(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// One frame: what is left of the sound itself, and the effect.
    fn tick(&mut self, x: [f32; 2], n: &Now) -> ([f32; 2], [f32; 2]) {
        let rate = n.ctx.rate;
        let [p1, p2] = n.p;
        let swing = |v: f64| 2.0 * v - 1.0;
        self.lfo = (self.lfo + 0.5 / n.ctx.beat).fract();
        let scale = |v: [f32; 2], g: f64| [v[0] * g as f32, v[1] * g as f32];
        // The two gains of `Mix::Over` and the one of `Mix::Instead`.
        let (keep, over) = ((2.0 - 2.0 * n.level).min(1.0), (2.0 * n.level).min(1.0));
        let instead = 1.0 - (1.0 - n.level).powi(3);
        let sent = scale(x, f64::from(n.on));
        let wet = match self.kind {
            Kind::Delay | Kind::RevDelay | Kind::MtDelay => {
                let d = self.towards(n.len.min(0.5 * RING_FRAMES as f64 - 8.0) * (1.0 + swing(p1) / 3.0 * (self.kind != Kind::MtDelay) as u8 as f64), rate);
                self.tape.push(sent);
                match self.kind {
                    Kind::Delay => {
                        // LR RATIO brings one side's repeat closer.
                        let r = swing(p2);
                        let (l, r) = (d * (1.0 - 0.5 * (-r).max(0.0)), d * (1.0 - 0.5 * r.max(0.0)));
                        [self.tape.back(l + 1.0)[0], self.tape.back(r + 1.0)[1]]
                    }
                    Kind::RevDelay => {
                        // Each repeat's length backwards, one after another.
                        self.count += 1.0;
                        if self.count >= d {
                            self.count -= d;
                        }
                        let t = self.count;
                        let edge = (t.min(d - t) / (0.004 * rate)).clamp(0.0, 1.0);
                        let v = scale(self.tape.back(2.0 * t + 1.0), edge);
                        let r = swing(p2) as f32;
                        [v[0] * (1.0 - r.max(0.0)), v[1] * (1.0 - (-r).max(0.0))]
                    }
                    _ => {
                        let taps = 1 + (p2 * 7.0).round() as usize;
                        let mut out = [0.0f32; 2];
                        for k in 1..=taps {
                            let late = if k % 2 == 1 { swing(p1) / 3.0 } else { 0.0 };
                            let v = self.tape.back(d * (k as f64 + late) / taps as f64 + 1.0);
                            let g = 1.0 - 0.7 * (k - 1) as f32 / taps as f32;
                            // From side to side.
                            let near = if k % 2 == 1 { [1.0, 0.35] } else { [0.35, 1.0] };
                            for ch in 0..2 {
                                out[ch] += v[ch] * g * if taps == 1 { 1.0 } else { near[ch] * 0.8 };
                            }
                        }
                        out
                    }
                }
            }
            Kind::Echo | Kind::Spiral | Kind::PitchEcho | Kind::LowCutEcho | Kind::PingPong => {
                // Lit from before, FREEZE first takes a repeat to hold.
                let freeze = n.b[1] && self.kind != Kind::Spiral && self.age >= n.len;
                let swung = self.kind == Kind::LowCutEcho;
                let d = self.towards(n.len * if swung { 1.0 + swing(p2) / 3.0 } else { 1.0 }, rate);
                // Whole frames while frozen, or each round would lose some highs.
                let mut e = self.tape.back(if freeze { d.round() } else { d });
                let heard = e;
                if !freeze {
                    e = match self.kind {
                        Kind::Echo | Kind::PingPong => {
                            let v = self.pass(2, e);
                            self.pass(3, v)
                        }
                        // A major third each round for SPIRAL at the end of its knob, an octave
                        // for PITCH ECHO.
                        Kind::Spiral => self.shift.tick(e.into(), semis(swing(p2) * 4.0)).into(),
                        Kind::PitchEcho if (p2 - 0.5).abs() > 0.004 => self.shift.tick(e.into(), semis(swing(p2) * 12.0)).into(),
                        _ => e,
                    };
                }
                let mut input = if swung { self.pass(2, sent) } else { sent };
                if self.kind == Kind::PingPong {
                    input = [(input[0] + input[1]) * 0.7, 0.0];
                    e.swap(0, 1);
                }
                if self.kind == Kind::Spiral {
                    let (l, r) = self.reverb.tick((e[0] + e[1]) * 0.015, 0.8, 0.3);
                    e = [e[0] * 0.8 + l * 0.8, e[1] * 0.8 + r * 0.8];
                }
                let (send, fb) = if freeze { (0.0, 1.0) } else { (1.0, p1 as f32 * 0.95) };
                self.tape.push([input[0] * send + e[0] * fb, input[1] * send + e[1] * fb]);
                self.room(heard, n.b[0] && self.kind != Kind::Spiral)
            }
            Kind::Reverb => {
                // The percentage is how much of the sound goes in.
                let input = (sent[0] + sent[1]) * 0.015 * (0.4 + 1.2 * n.step as f32 / 100.0);
                // ROOM SIZE: how long before the room answers; DECAY: how long it rings.
                self.tape.push([input; 2]);
                let early = self.tape.back((0.002 + 0.1 * p1) * rate);
                let (l, r) = self.reverb.tick(early[0], (0.7 + 0.28 * p2) as f32, 0.4 - 0.3 * p1 as f32);
                self.delay = 0.1 * rate;
                [l * 3.0, r * 3.0]
            }
            Kind::Trans => {
                let long = n.len;
                self.phase = (self.phase + 0.5 / long).fract();
                let split = 0.5 + 0.17 * swing(p2);
                let (t, part) = if self.phase < split { (self.phase, split) } else { (self.phase - split, 1.0 - split) };
                let open = part * (0.05 + 0.9 * p1);
                let edge = 0.003 * rate / (2.0 * long);
                scale(x, (t / edge).min((open - t) / edge).clamp(0.0, 1.0))
            }
            Kind::Pan => {
                self.phase = (self.phase + 1.0 / n.len).fract();
                let s = ((2.0 * PI * self.phase).sin() * (1.0 + 9.0 * p2 * p2)).clamp(-1.0, 1.0) * p1;
                [x[0] * (1.0 - s.max(0.0)) as f32, x[1] * (1.0 - (-s).max(0.0)) as f32]
            }
            Kind::Filter => {
                self.phase = (self.phase + 1.0 / (n.step * n.ctx.beat)).fract();
                [self.filters[2].tick(0, x[0]), self.filters[3].tick(1, x[1])]
            }
            Kind::Flanger => {
                self.phase = (self.phase + 1.0 / (n.step * n.ctx.beat)).fract();
                let base = if n.b[0] { 0.0008 } else { 0.002 } * rate;
                let mut out = [0.0; 2];
                for (ch, o) in out.iter_mut().enumerate() {
                    let at = self.phase + if n.b[1] { 0.5 * ch as f64 } else { 0.0 };
                    let d = base * 6f64.powf(p2 * (2.0 * PI * at).cos()).max(0.1) + 1.0;
                    *o = self.tape.back(d)[ch];
                }
                let fb = p1 as f32 * 0.9;
                self.tape.push([x[0] + out[0] * fb, x[1] + out[1] * fb]);
                [(x[0] + out[0]) * 0.6, (x[1] + out[1]) * 0.6]
            }
            Kind::Phaser => {
                self.phase = (self.phase + 1.0 / (n.step * n.ctx.beat)).fract();
                let stages = 2 * (1 + (p2 * 5.0).round() as usize).min(STAGES / 2);
                let low = if n.b[0] { 500.0 } else { 180.0 };
                let mut out = [0.0; 2];
                for ch in 0..2 {
                    let at = self.phase + if n.b[1] { 0.5 * ch as f64 } else { 0.0 };
                    let f: f64 = low * 18f64.powf(0.5 + 0.5 * (2.0 * PI * at).cos());
                    let t = (PI * f.min(rate * 0.45) / rate).tan();
                    let a = ((t - 1.0) / (t + 1.0)) as f32;
                    let mut v = x[ch] + self.fed[ch] * p1 as f32 * 0.8;
                    for s in self.stages[ch].iter_mut().take(stages) {
                        let y = a * v + s.0 - a * s.1;
                        *s = (v, y);
                        v = y;
                    }
                    self.fed[ch] = limit(v);
                    out[ch] = (x[ch] + v) * 0.6;
                }
                out
            }
            Kind::SlipRoll | Kind::Roll | Kind::RevRoll => {
                // SLIP ROLL takes the sound anew when its length changes, the others keep it.
                let len = n.len.round();
                if self.len != len {
                    if self.kind == Kind::SlipRoll || self.len == 0.0 {
                        self.start = self.tape.ring.w as f64;
                    }
                    self.count = 0.0;
                    self.len = len;
                }
                let kept = self.tape.ring.w as f64 - self.start;
                if kept < (RING_FRAMES - 8) as f64 {
                    self.tape.push(x);
                }
                // The first round is the sound itself.
                if kept < len && self.count == 0.0 {
                    return (scale(x, 1.0 - instead), scale(x, instead));
                }
                let t = self.count % (2.0 * len);
                self.count += 1.0;
                let split = (len * (1.0 + 0.34 * swing(p2))).round();
                let (t, part) = if t < split { (t, split) } else { (t - split, 2.0 * len - split) };
                let open = part * (0.1 + 0.9 * p1);
                let edge = 0.002 * rate;
                let v = self.tape.at(self.start + if self.kind == Kind::RevRoll { len - 1.0 - t.min(len - 1.0) } else { t });
                scale(v, (t / edge).min((open - t) / edge).clamp(0.0, 1.0))
            }
            Kind::Robot | Kind::Pitch => {
                let by = (1.0 + n.step / 100.0) * semis(swing(p1) * 12.0);
                if self.kind == Kind::Pitch {
                    self.shift.tick(x.into(), by.clamp(0.25, 4.0)).into()
                } else {
                    // One pitch for everything: the sound pulsing at the voice's rate.
                    self.phase = (self.phase + (110.0 * by).min(0.4 * rate) / rate).fract();
                    let pulse = (0.5 + 0.5 * (2.0 * PI * self.phase).cos()).powi(3) * 2.2;
                    let v = self.shift.tick(x.into(), (1.0 + n.step / 100.0).clamp(0.25, 4.0)).into();
                    scale(v, 1.0 + (pulse - 1.0) * p2)
                }
            }
            Kind::EnigmaJet => {
                if !n.b[1] {
                    self.phase = (self.phase + 0.25 / (n.step * n.ctx.beat)).rem_euclid(1.0);
                }
                let mut out = [0.0f32; 2];
                for k in 0..4 {
                    for (ch, o) in out.iter_mut().enumerate() {
                        let at = (self.phase + 0.25 * k as f64 + 0.12 * swing(p2) * ch as f64).rem_euclid(1.0);
                        // Each notch rises (or falls) for ever: quiet where it starts and ends.
                        let d = 0.0003 * 32f64.powf(1.0 - at) * rate + 1.0;
                        *o += self.tape.back(d)[ch] * (PI * at).sin().powi(2) as f32;
                    }
                }
                let fb = p1 as f32 * 0.45;
                self.tape.push([x[0] + out[0] * fb, x[1] + out[1] * fb]);
                self.room([(x[0] + out[0]) * 0.6, (x[1] + out[1]) * 0.6], n.b[0])
            }
            Kind::MobiusSaw | Kind::MobiusTri => {
                let v = self.shepard(n);
                let v = scale(v, f64::from(n.on) * n.level * 0.5);
                let e = self.echo.back((0.75 * n.ctx.beat).min((RING_FRAMES - 8) as f64));
                self.delay = 0.75 * n.ctx.beat;
                self.echo.push([v[0] + e[0] * 0.5, v[1] + e[1] * 0.5]);
                let g = p1 as f32;
                self.room([v[0] + e[0] * g, v[1] + e[1] * g], n.b[0])
            }
            Kind::Noise => {
                // FREEZE: the same noise over and over, a sixteenth of a beat long.
                self.count += 1.0;
                if self.count >= n.ctx.beat / 16.0 {
                    self.count = 0.0;
                    if n.b[1] {
                        self.seed = self.kept_seed;
                    } else {
                        self.kept_seed = self.seed;
                    }
                }
                let mut v = [self.noise(), self.noise()];
                if n.b[0] {
                    // CRUSH: held for a while, and coarse.
                    if self.age % (rate / 6000.0).round() == 0.0 {
                        self.hold = v.map(|v| (v * 3.0).round() / 3.0);
                    }
                    v = self.hold;
                }
                let v = self.pass(2, v);
                let v = self.pass(3, v);
                self.delay = 0.0;
                scale(v, p1 * p1 * 0.5 * f64::from(n.on) * (n.level * 8.0).min(1.0))
            }
            Kind::Helix => {
                // The beat just played, going round faster and faster (or slower).
                let len = (n.len * 4f64.powf(-swing(p1))).clamp(0.01 * rate, (MOST_S * rate).min((RING_FRAMES - 8) as f64)).round();
                let kept = self.tape.ring.w as f64 - self.start;
                if kept < (RING_FRAMES - 8) as f64 {
                    self.tape.push(x);
                }
                if kept < len {
                    return (scale(x, 1.0 - instead), scale(x, instead));
                }
                let edge = 0.003 * rate;
                let v = scale(self.tape.at(self.start + self.count), (self.count / edge).min((len - self.count) / edge).clamp(0.0, 1.0));
                self.count += self.speed;
                if self.count >= len {
                    self.count %= len;
                }
                self.speed = (self.speed * 2f64.powf(swing(p2) / len)).clamp(0.125, 8.0);
                v
            }
            Kind::VinylBrake => {
                self.tape.push(x);
                // REPEAT: how often it starts again while ON is lit.
                const EVERY: [f64; 9] = [0.125, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];
                if n.b[0] && self.count >= EVERY[(p1 * 8.0).round() as usize] * n.ctx.beat {
                    self.count = 0.0;
                    self.speed = 1.0;
                    self.pos = self.tape.ring.w as f64 - 1.0;
                }
                let slowest = 1.0 - over;
                let edge = (self.count / (0.002 * rate)).min(1.0);
                // Louder at first than when it stands.
                let g = if self.speed > 0.0 { edge * (self.speed * 8.0).min(1.0) } else { 0.0 };
                let v = scale(self.tape.at(self.pos), g);
                self.count += 1.0;
                self.pos += self.speed;
                // Slowed only in part, it comes back to the beat once it is a round behind.
                if self.tape.ring.w as f64 - self.pos > (RING_FRAMES - 16) as f64 {
                    self.pos = self.tape.ring.w as f64 - 1.0;
                }
                self.speed = (self.speed - 1.0 / n.len).max(slowest);
                // ECHO: to the left half a beat apart, to the right three quarters.
                let k = swing(p2);
                let e = self.echo.back((if k < 0.0 { 0.5 } else { 0.75 } * n.ctx.beat).min((RING_FRAMES - 8) as f64));
                self.echo.push([v[0] + e[0] * 0.5, v[1] + e[1] * 0.5]);
                let k = k.abs() as f32;
                return ([0.0; 2], [v[0] + e[0] * k, v[1] + e[1] * k]);
            }
            Kind::Stretch => {
                self.tape.push(x);
                // Each beat's length starts in time and drags behind until the next one.
                if self.count >= n.len {
                    self.count = 0.0;
                    self.start = self.tape.ring.w as f64 - 1.0;
                }
                let speed = 1.0 - 0.75 * n.level;
                let t = self.count;
                self.count += 1.0;
                let v = if n.b[0] {
                    self.pos = if t == 0.0 { self.start } else { self.pos + speed };
                    self.tape.at(self.pos)
                } else {
                    // Two overlapping grains from the slowed place, at the sound's own pitch.
                    let grain = 0.06 * rate;
                    let mut out = [0.0f32; 2];
                    for k in 0..2 {
                        let at = t / grain + 0.5 * k as f64;
                        let (whole, part) = (at.floor(), at.fract());
                        let from = ((whole - 0.5 * k as f64) * grain).max(0.0);
                        let g = (PI * part).sin().powi(2);
                        let s = self.tape.at(self.start + from * speed + (t - from));
                        out[0] += s[0] * g as f32;
                        out[1] += s[1] * g as f32;
                    }
                    out
                };
                let edge = 0.003 * rate;
                let v = if self.age < n.len { scale(v, 1.0) } else { scale(v, (t / edge).min((n.len - t) / edge).clamp(0.0, 1.0)) };
                let v = self.pass(2, v);
                return ([0.0; 2], self.pass(3, v));
            }
            Kind::BpfEcho | Kind::HpfEcho | Kind::LpfEcho | Kind::CrushEcho => {
                let v = match self.kind {
                    Kind::BpfEcho => {
                        let v = self.pass(2, x);
                        self.pass(3, v)
                    }
                    Kind::CrushEcho => {
                        let deep = (n.level * (1.0 + 0.3 * p2 * (2.0 * PI * self.lfo).sin())).clamp(0.0, 1.0);
                        self.count += 1.0 - 0.95 * deep.sqrt();
                        if self.count >= 1.0 {
                            self.count -= 1.0;
                            self.hold = x;
                        }
                        let steps = 2f64.powf(15.0 - 12.0 * deep) as f32;
                        self.hold.map(|v| (v * steps).round() / steps)
                    }
                    _ => self.pass(2, x),
                };
                let e = self.trail(v, p1 * over, n);
                return (v, self.room(e, n.b[0]));
            }
            Kind::SpiralUp | Kind::SpiralDown => {
                let up = if self.kind == Kind::SpiralUp { 1.0 } else { -1.0 };
                let d = self.towards((0.5 * n.ctx.beat).min((RING_FRAMES - 8) as f64), rate);
                let e = self.echo.back(d);
                let e: [f32; 2] = self.shift.tick(e.into(), semis(up * 12.0 * p2 * n.level)).into();
                let (l, r) = self.reverb.tick((e[0] + e[1]) * 0.015, 0.8, 0.3);
                let fb = (0.3 + 0.62 * n.level) as f32;
                self.echo.push([sent[0] * over as f32 + (e[0] + l) * fb * 0.85, sent[1] * over as f32 + (e[1] + r) * fb * 0.85]);
                return (scale(x, 1.0 - 0.9 * n.level * p1), scale(e, 1.4 * p1 * over));
            }
            Kind::ReverbUp | Kind::ReverbDown => {
                let v = self.pass(2, x);
                let input = (v[0] + v[1]) * 0.015 * (n.level as f32) * n.on;
                let (l, r) = self.reverb.tick(input, (0.75 + 0.235 * p1) as f32, 0.15);
                self.delay = 0.1 * rate;
                return (scale(v, 1.0 - 0.8 * n.level * n.level), [l * 3.0, r * 3.0]);
            }
        };
        match mix(self.kind) {
            Mix::Over => (scale(x, keep), scale(wet, over)),
            Mix::Instead => (scale(x, 1.0 - instead), scale(wet, instead)),
            Mix::Depth | Mix::DepthOver => (x, wet),
        }
    }

    /// A tone that rises (or falls) for ever: voices an octave apart, each quiet at the bottom
    /// and at the top.
    fn shepard(&mut self, n: &Now) -> [f32; 2] {
        let rate = n.ctx.rate;
        // An octave in the beats chosen; FREEZE holds the tone where it is.
        if !n.b[1] {
            let to = self.phase + 1.0 / (n.step * n.ctx.beat);
            self.phase = to.rem_euclid(1.0);
            if to >= 1.0 {
                self.voices.rotate_right(1);
            } else if to < 0.0 {
                self.voices.rotate_left(1);
            }
        }
        // MOD: to the right it pulses, to the left its pitch wavers.
        let m = 2.0 * n.p[1] - 1.0;
        let t = 2.0 * PI * self.lfo * 8.0;
        let waver = 1.0 + 0.06 * (-m).max(0.0) * t.sin();
        let pulse = 1.0 - m.max(0.0) * (0.5 + 0.5 * t.sin());
        let mut sum = [0.0f64; 2];
        for (o, voice) in self.voices.iter_mut().enumerate() {
            let g = (PI * (o as f64 + self.phase) / VOICES as f64).sin().powi(2);
            let hz = 55.0 * 2f64.powf(o as f64 + self.phase) * waver;
            for (ch, p) in voice.iter_mut().enumerate() {
                let step = hz * if ch == 0 { 0.997 } else { 1.003 } / rate;
                *p = (*p + step).fract();
                sum[ch] += g * if self.kind == Kind::MobiusTri {
                    1.0 - 4.0 * (*p - 0.5).abs()
                } else {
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
                    2.0 * *p - 1.0 - edge
                };
            }
        }
        [(sum[0] * pulse * 0.4) as f32, (sum[1] * pulse * 0.4) as f32]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::UnitControls;
    use crate::{Core, Engine};

    /// FX1 on the main mix, in single mode, with effect `name`; the core and a sine to feed it.
    fn setup(name: &str) -> (Engine, Core) {
        let (engine, mut core) = Engine::offline();
        let u = unit(&engine);
        engine.set(&u.single.as_ref().unwrap().effect, index(name) as f64);
        engine.set(&u.single.as_ref().unwrap().mode, 1.0);
        silence(&mut core);
        (engine, core)
    }

    fn unit(e: &Engine) -> &UnitControls {
        &e.fx.units[0]
    }

    fn index(name: &str) -> usize {
        EFFECTS.iter().position(|m| m.name == name).unwrap()
    }

    fn silence(core: &mut Core) {
        core.process(&mut [0.0; 256], 2, 48_000);
    }

    /// The effect alone, without the rest of the engine.
    struct Bench {
        engine: Engine,
        fx: Single,
        at: usize,
    }

    const RATE: f64 = 48_000.0;
    const BEAT: f64 = 9_600.0;

    impl Bench {
        fn new(name: &str) -> Self {
            let (engine, _core) = setup(name);
            let b = Bench { engine, fx: Single::new(), at: 0 };
            b.step(EFFECTS[index(name)].step);
            b.knobs(0.5, 0.5, 0.5);
            b
        }

        fn step(&self, i: usize) {
            unit(&self.engine).single.as_ref().unwrap().beat.publish(i as f64);
        }

        fn knobs(&self, level: f64, a: f64, b: f64) {
            for (s, v) in unit(&self.engine).slots.iter().zip([level, a, b]) {
                s.meta.publish(v);
            }
        }

        fn button(&self, k: usize, on: bool) {
            unit(&self.engine).slots[k + 1].enabled.publish(on as u8 as f64);
        }

        fn run(&mut self, on: bool, input: &[f32]) -> Vec<f32> {
            let mut out = input.to_vec();
            let u = unit(&self.engine);
            for b in out.chunks_mut(512) {
                self.fx.run(u.single.as_ref().unwrap(), &u.slots, on, b, Ctx { rate: RATE, beat: BEAT });
            }
            self.at += input.len() / 2;
            out
        }

        fn sine(&self, frames: usize) -> Vec<f32> {
            (0..frames * 2).map(|i| (0.4 * (2.0 * PI * 220.0 * (self.at + i / 2) as f64 / RATE).sin()) as f32).collect()
        }
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0.0, |p, x| p.max(x.abs()))
    }

    fn click(frames: usize) -> Vec<f32> {
        let mut v = vec![0.0; frames * 2];
        v[0] = 0.8;
        v[1] = 0.8;
        v
    }

    #[test]
    fn rekordboxs_list() {
        for m in &EFFECTS {
            assert!(m.steps == Steps::None || m.step < m.steps.list().len(), "{}", m.name);
            assert_eq!(EFFECTS.iter().filter(|o| o.kind == m.kind).count(), 1, "{}", m.name);
        }
        let label = |name: &str, i: usize| EFFECTS[index(name)].steps.label(i);
        assert_eq!((label("ECHO", 0), label("ECHO", 4), label("ECHO", 9)), ("1/16".into(), "3/4".into(), "16".into()));
        assert_eq!((label("MOBIUS SAW", 0), label("MOBIUS SAW", 7), label("MOBIUS SAW", 21)), ("-64".into(), "-1/2".into(), "64".into()));
        assert_eq!((label("PITCH", 0), label("REVERB", 6), label("NOISE", 0)), ("-50%".into(), "100%".into(), String::new()));
    }

    #[test]
    fn every_effect_works_stays_in_bounds_and_lets_the_sound_go() {
        for m in &EFFECTS {
            for (level, a, b, buttons) in [(0.5, 0.5, 0.5, false), (1.0, 1.0, 1.0, true), (0.7, 0.9, 0.0, false), (0.4, 0.1, 0.9, true)] {
                let mut t = Bench::new(m.name);
                t.knobs(level, a, b);
                t.button(0, buttons);
                t.button(1, buttons);
                let mut changed = 0.0;
                for _ in 0..8 {
                    let x = t.sine(BEAT as usize);
                    let y = t.run(true, &x);
                    assert!(y.iter().all(|v| v.is_finite() && v.abs() < 4.0), "{} {level} {a} {b}: {}", m.name, peak(&y));
                    changed += x.iter().zip(&y).map(|(x, y)| (x - y).abs()).sum::<f32>() / x.len() as f32;
                }
                assert!(changed > 0.01, "{} does nothing at {level} {a} {b}", m.name);
                // Off: at the latest after its last echo the sound is as it came.
                for _ in 0..(32.0 * RATE / BEAT) as usize {
                    t.run(false, &vec![0.0; BEAT as usize * 2]);
                }
                assert!(!t.fx.sounds(false), "{} never ends", m.name);
                let x = t.sine(4800);
                assert_eq!(t.run(false, &x), x, "{} off", m.name);
            }
        }
    }

    #[test]
    fn at_level_0_the_sound_stays_itself() {
        for m in EFFECTS.iter().filter(|m| m.kind != Kind::VinylBrake) {
            let mut t = Bench::new(m.name);
            t.knobs(0.0, 0.5, 0.5);
            // Some filters turn the phase even fully open: the loudness is what counts.
            let mut y = Vec::new();
            for _ in 0..4 {
                y = t.run(true, &t.sine(BEAT as usize));
            }
            assert!((peak(&y) - 0.4).abs() < 0.04, "{}: {}", m.name, peak(&y));
        }
    }

    #[test]
    fn echo_comes_back_on_the_beat_and_freeze_keeps_it() {
        let mut t = Bench::new("ECHO");
        t.run(true, &vec![0.0; 9600]);
        let y = t.run(true, &click(BEAT as usize * 3));
        let at = |k: usize| peak(&y[(k * BEAT as usize - 4) * 2..(k * BEAT as usize + 4) * 2]);
        assert!(at(1) > 0.7, "{}", at(1));
        assert!(at(2) > 0.2 && at(2) < at(1), "{}", at(2));
        assert!(peak(&y[20..(BEAT as usize - 4) * 2]) < 1e-3);
        // Held, the repeats neither fade nor take anything in.
        t.button(1, true);
        let rounds: Vec<f32> = (0..6).map(|_| peak(&t.run(true, &vec![0.0; BEAT as usize * 2]))).collect();
        assert!(rounds[5] > 0.95 * rounds[1] && rounds[5] > 0.02, "{rounds:?}");
        // Switched off it dies away even so.
        for _ in 0..(20.0 * RATE / BEAT) as usize {
            t.run(false, &vec![0.0; BEAT as usize * 2]);
        }
        assert!(!t.fx.sounds(false));
    }

    #[test]
    fn a_roll_repeats_its_first_beat_and_a_reverse_roll_turns_it() {
        for (name, back) in [("ROLL", false), ("SLIP ROLL", false), ("REV ROLL", true)] {
            let mut t = Bench::new(name);
            t.knobs(1.0, 1.0, 0.5);
            let n = BEAT as usize;
            // Something that never repeats by itself.
            let x: Vec<f32> = (0..n * 6).map(|i| (0.5 * ((i / 2) as f64 * (i / 2) as f64 * 1e-6).sin()) as f32).collect();
            let y = t.run(true, &x);
            for f in [n + 1000, n + 5000, 2 * n + 3000] {
                let in_round = f % n;
                let want = x[if back { n - 1 - in_round } else { in_round } * 2];
                assert!((y[f * 2] - want).abs() < 1e-3, "{name} at {f}: {} for {want}", y[f * 2]);
            }
        }
    }

    #[test]
    fn trans_cuts_the_sound_in_half_and_duty_widens_it() {
        let open = |duty: f64| {
            let mut t = Bench::new("TRANS");
            t.knobs(1.0, duty, 0.5);
            let y = t.run(true, &vec![0.5; BEAT as usize * 2 * 4]);
            y.iter().filter(|v| **v > 0.25).count() as f64 / y.len() as f64
        };
        assert!((open(0.5) - 0.5).abs() < 0.03, "{}", open(0.5));
        assert!(open(1.0) > 0.85 && open(0.0) < 0.1);
    }

    #[test]
    fn mobius_goes_up_or_down_with_the_sign_of_its_beat() {
        // Zero crossings of the lowest voices tell little; the voices' own turn tells it all.
        for (step, up) in [(17, true), (4, false)] {
            let mut t = Bench::new("MOBIUS SAW");
            t.step(step);
            t.run(true, &vec![0.0; 2000]);
            let from = t.fx.phase;
            t.run(true, &vec![0.0; 2000]);
            assert_eq!((t.fx.phase - from).rem_euclid(1.0) < 0.5, up);
        }
    }

    #[test]
    fn in_single_mode_the_slots_are_the_effect_and_its_two_parameters() {
        let (engine, mut core) = setup("ECHO");
        let u = unit(&engine);
        let c = u.single.as_ref().unwrap();
        // Next and back walk through rekordbox's list, round its ends.
        engine.set(&u.slots[0].next, 1.0);
        silence(&mut core);
        assert_eq!(EFFECTS[c.index()].name, "SPIRAL");
        for _ in 0..3 {
            engine.set(&u.slots[0].prev, 1.0);
        }
        silence(&mut core);
        assert_eq!(EFFECTS[c.index()].name, "REVERB DOWN");
        let multi = u.slots[0].loaded_effect.get();
        engine.set(&c.effect, index("ECHO") as f64);
        engine.set(&u.slots[0].beats_up, 1.0);
        silence(&mut core);
        assert_eq!(EFFECTS[c.index()].steps.label(c.step()), "2");
        assert_eq!(u.slots[0].loaded_effect.get(), multi, "the three effects stay");
        // The unit's knob is LEVEL/DEPTH alone.
        engine.set(&u.super1, 0.8);
        silence(&mut core);
        assert_eq!([0, 1, 2].map(|k| u.slots[k].meta.get()), [0.8, 0.5, 0.5]);
        // An effect comes back on the beat it was left on.
        engine.set(&c.effect, index("ROLL") as f64);
        engine.set(&c.effect, index("ECHO") as f64);
        silence(&mut core);
        assert_eq!(c.step(), 6);
    }

    #[test]
    fn a_snapshot_comes_back_with_its_effect() {
        let (engine, mut core) = setup("ECHO");
        let u = unit(&engine);
        let c = u.single.as_ref().unwrap();
        engine.set(&u.slots[0].meta, 0.9);
        c.saved[index("ECHO")].set_knobs([0.25, 0.75]);
        engine.set(&u.slots[1].enabled, 1.0);
        engine.set(&c.effect, index("ROLL") as f64);
        silence(&mut core);
        assert_eq!([0, 1, 2].map(|k| u.slots[k].meta.get()), [0.9, 0.5, 0.5]);
        assert!(!u.slots[1].enabled.get_bool(), "another effect's button");
        engine.set(&c.effect, index("ECHO") as f64);
        silence(&mut core);
        assert_eq!([0, 1, 2].map(|k| u.slots[k].meta.get()), [0.9, 0.25, 0.75], "not LEVEL/DEPTH");
    }

    #[test]
    fn each_mode_keeps_its_knobs_and_goes_off_when_left() {
        let (engine, mut core) = Engine::offline();
        let u = unit(&engine);
        let c = u.single.as_ref().unwrap();
        for (s, v) in u.slots.iter().zip([0.1, 0.2, 0.3]) {
            engine.set(&s.meta, v);
        }
        engine.set(&u.slots[1].enabled, 1.0);
        silence(&mut core);
        let params: Vec<f64> = u.slots.iter().flat_map(|s| s.params.iter().map(|p| p.get())).collect();
        engine.set(&c.mode, 1.0);
        silence(&mut core);
        assert!(u.is_single() && u.slots.iter().all(|s| !s.enabled.get_bool() && s.meta.get() == 0.5));
        engine.set(&u.slots[0].enabled, 1.0);
        engine.set(&u.slots[0].meta, 0.6);
        engine.set(&u.slots[1].meta, 0.7);
        silence(&mut core);
        engine.set(&c.mode, 0.0);
        silence(&mut core);
        assert_eq!([0, 1, 2].map(|k| u.slots[k].meta.get()), [0.1, 0.2, 0.3]);
        assert!(u.slots.iter().all(|s| !s.enabled.get_bool()));
        assert_eq!(u.slots.iter().flat_map(|s| s.params.iter().map(|p| p.get())).collect::<Vec<_>>(), params, "single mode's knobs do not turn the three effects");
        engine.set(&c.mode, 1.0);
        silence(&mut core);
        assert_eq!([0, 1, 2].map(|k| u.slots[k].meta.get()), [0.6, 0.7, 0.5]);
    }

    #[test]
    fn it_sounds_through_the_engine() {
        let (engine, mut core) = setup("MOBIUS SAW");
        let u = unit(&engine);
        engine.set(&u.routes[4], 1.0);
        let mut run = || {
            let mut out = vec![0.0f32; 9600];
            for b in out.chunks_mut(1024) {
                core.process(b, 2, 48_000);
            }
            peak(&out)
        };
        assert_eq!(run(), 0.0);
        engine.set(&u.slots[0].enabled, 1.0);
        assert!(run() > 0.05);
        // Three effects again: it goes, but for its echo.
        engine.set(&u.single.as_ref().unwrap().mode, 0.0);
        for _ in 0..200 {
            run();
        }
        assert_eq!(run(), 0.0);
    }
}
