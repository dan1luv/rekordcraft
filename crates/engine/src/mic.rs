//! The microphone (rekordbox's manual, p. 169): an input's sound through FEEDBACK REDUCER, a
//! three-band EQ and one of three effects into the master, with TALKOVER lowering the rest
//! while someone speaks. The input's stream only queues its frames; everything else is done on
//! the output's audio thread. The master's part of it is after the effects and before the
//! master level, so recordings and the headphones' master have the voice as well.

use crate::control::{db2ratio, Behavior, Control, Registry};
use crate::dsp::{Biquad, Shape};
use crate::fx::Reverb;
use crossbeam_queue::ArrayQueue;
use std::f64::consts::PI;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;

/// MIC FX.
pub const FX: [&str; 3] = ["ECHO", "REVERB", "PITCH"];
/// Talkover Level's choices in dB.
pub const TALKOVER_DB: [i8; 4] = [-6, -12, -18, -24];

const GROUP: &str = "[Microphone]";
/// Frames the input's queue holds.
const QUEUE: usize = 48_000;
/// The bands of the EQ, and its reach either way in dB (a DJM's microphone EQ).
const EQ_HZ: [f64; 3] = [100.0, 2_500.0, 10_000.0];
const EQ_DB: f64 = 12.0;
/// The voice is there above this peak, and for `HOLD_S` after it.
const VOICE: f32 = 0.01;
const HOLD_S: f64 = 0.3;
/// Filters that change follow every so many frames.
const STEP: usize = 32;
/// An echo or a reverb rings on for this long after MIC ON is off.
const TAIL_S: f64 = 4.0;
/// The longest echo.
const ECHO_S: f64 = 1.0;

/// The controls; `on` is Mixxx's name for a microphone that is heard, the rest are ours.
pub struct MicControls {
    pub on: Arc<Control>,
    /// The input's gain, as a ratio.
    pub gain: Arc<Control>,
    /// LOW, MID, HI.
    pub eq: [Arc<Control>; 3],
    pub fx_on: Arc<Control>,
    /// Which of [`FX`].
    pub fx: Arc<Control>,
    pub fx_level: Arc<Control>,
    pub talkover: Arc<Control>,
    /// Talkover Mode: only the middle of the other sound is lowered.
    pub advanced: Arc<Control>,
    /// Talkover Level as a ratio.
    pub duck: Arc<Control>,
    pub reducer: Arc<Control>,
    /// FEEDBACK REDUCER's HEAVY type.
    pub heavy: Arc<Control>,
    pub vu: Arc<Control>,
}

impl MicControls {
    pub(crate) fn new(r: &Registry) -> Self {
        let add = |item: &str, b: Behavior, v: f64| r.add(GROUP, item, b, v, false);
        let knob = |item: &str| add(item, Behavior::pot(0.0, 1.0), 0.5);
        MicControls {
            on: add("talkover", Behavior::TOGGLE, 0.0),
            gain: add("pregain", Behavior::pot(0.0, 16.0), 1.0),
            eq: [knob("rekordcraft_low"), knob("rekordcraft_mid"), knob("rekordcraft_high")],
            fx_on: add("rekordcraft_fx", Behavior::TOGGLE, 0.0),
            fx: add("rekordcraft_fx_type", Behavior::Plain, 0.0),
            fx_level: knob("rekordcraft_fx_level"),
            talkover: add("rekordcraft_ducking", Behavior::TOGGLE, 0.0),
            advanced: add("rekordcraft_ducking_advanced", Behavior::TOGGLE, 1.0),
            duck: add("rekordcraft_ducking_level", Behavior::Plain, db2ratio(-18.0)),
            reducer: add("rekordcraft_feedback", Behavior::TOGGLE, 0.0),
            heavy: add("rekordcraft_feedback_heavy", Behavior::TOGGLE, 0.0),
            vu: add("vu_meter", Behavior::Plain, 0.0),
        }
    }
}

/// What the input's stream hands over.
pub(crate) struct Input {
    q: ArrayQueue<f32>,
    rate: AtomicU32,
    /// Frames the device gives at a time.
    chunk: AtomicU32,
}

impl Input {
    pub fn new() -> Self {
        Input { q: ArrayQueue::new(QUEUE), rate: AtomicU32::new(48_000), chunk: AtomicU32::new(512) }
    }

    /// A stream at `rate` starts, or (0) stopped.
    pub fn begin(&self, rate: u32) {
        if rate > 0 {
            self.rate.store(rate, Relaxed);
        }
        while self.q.pop().is_some() {}
    }

    pub fn push(&self, frames: impl ExactSizeIterator<Item = f32>) {
        self.chunk.store(frames.len() as u32, Relaxed);
        for x in frames {
            // The newest win when nothing reads them.
            let _ = self.q.force_push(if x.is_finite() { x } else { 0.0 });
        }
    }
}

/// Finds a howl: a tone with next to nothing else in the sound, that stays on its pitch and
/// does not fade. A voice has harmonics, so it is not one.
#[derive(Default)]
struct Detector {
    x: [f64; 2],
    /// Sums over the window of x², x·y and y², y being both neighbours' sum. For a tone y is x
    /// times twice the cosine of its frequency.
    xx: f64,
    xy: f64,
    yy: f64,
    n: usize,
    f: f64,
    rms: f64,
    seen: u32,
}

impl Detector {
    /// The howl's frequency, once it is sure.
    fn tick(&mut self, x: f32, rate: f64, heavy: bool) -> Option<f64> {
        let x = f64::from(x);
        let (y, mid) = (x + self.x[0], self.x[1]);
        self.x = [mid, x];
        self.xx += mid * mid;
        self.xy += mid * y;
        self.yy += y * y;
        self.n += 1;
        if (self.n as f64) < rate * 0.02 {
            return None;
        }
        let (xx, xy, yy, n) = (self.xx, self.xy, self.yy, self.n as f64);
        (self.xx, self.xy, self.yy, self.n) = (0.0, 0.0, 0.0, 0);
        let rms = (xx / n).sqrt();
        // What a tone does not explain, of the sound's bend (which weighs the harmonics).
        let bend = yy - 4.0 * xy + 4.0 * xx;
        let rest = (yy - xy * xy / xx.max(1e-12)) / bend.max(1e-12);
        let f = (xy / (2.0 * xx.max(1e-12))).clamp(-1.0, 1.0).acos() * rate / (2.0 * PI);
        let tone = rms > 0.01 && rest < if heavy { 0.04 } else { 0.01 } && (100.0..16_000.0).contains(&f);
        let same = tone && (f / self.f.max(1.0) - 1.0).abs() < 0.015 && rms > self.rms * 0.7;
        self.seen = if same { self.seen + 1 } else { u32::from(tone) };
        (self.f, self.rms) = (f, rms);
        if self.seen < if heavy { 5 } else { 10 } {
            return None;
        }
        self.seen = 0;
        Some(f)
    }
}

/// A cut of FEEDBACK REDUCER; none at 0 dB.
#[derive(Clone, Copy, Default)]
struct Cut {
    f: f64,
    db: f64,
    /// Seconds since the howl was last heard.
    age: f64,
    b: Biquad,
}

#[derive(Default)]
struct Reducer {
    d: Detector,
    cuts: [Cut; 8],
    heavy: bool,
}

impl Reducer {
    fn run(&mut self, buf: &mut [f32], rate: f64, heavy: bool) {
        if heavy != self.heavy {
            *self = Reducer { heavy, ..Default::default() };
        }
        let q = if heavy { 4.0 } else { 14.0 };
        for x in buf.iter_mut() {
            for c in self.cuts.iter_mut().filter(|c| c.db < 0.0) {
                *x = c.b.tick(0, *x);
            }
            let Some(f) = self.d.tick(*x, rate, heavy) else { continue };
            let near = |c: &Cut| c.db < 0.0 && (c.f / f - 1.0).abs() < 0.5 / q;
            let c = match self.cuts.iter().position(near) {
                Some(k) => &mut self.cuts[k],
                None => {
                    // A free one, else the one that was needed longest ago.
                    let free = |c: &Cut| if c.db < 0.0 { c.age } else { f64::INFINITY };
                    let Some(c) = self.cuts.iter_mut().max_by(|a, b| free(a).total_cmp(&free(b))) else { continue };
                    *c = Cut { f, ..Default::default() };
                    c
                }
            };
            c.db = (c.db - if heavy { 18.0 } else { 12.0 }).max(-36.0);
            c.age = 0.0;
            c.b.set_bell(c.f, rate, q, db2ratio(c.db));
        }
        let dt = buf.len() as f64 / rate;
        for c in self.cuts.iter_mut().filter(|c| c.db < 0.0) {
            c.age += dt;
            // Half a minute of quiet: it is let go, slowly.
            if c.age > 30.0 {
                c.db = (c.db + 3.0 * dt).min(0.0);
                c.b.set_bell(c.f, rate, q, db2ratio(c.db));
            }
        }
    }
}

/// PITCH: two readers of a short line, half a length apart, each faded out where it jumps.
struct Pitch {
    buf: Vec<f32>,
    at: usize,
    phase: f64,
}

impl Pitch {
    fn tick(&mut self, x: f32, ratio: f64, rate: f64) -> f32 {
        let n = self.buf.len();
        self.buf[self.at] = x;
        let len = (rate * 0.05).min(n as f64 - 4.0);
        self.phase = (self.phase + (1.0 - ratio) / len).rem_euclid(1.0);
        let mut y = 0.0;
        for p in [self.phase, (self.phase + 0.5) % 1.0] {
            let d = p * len + 1.0;
            let (i, t) = (d as usize, d.fract() as f32);
            let read = |k: usize| self.buf[(self.at + n - k) % n];
            y += (read(i) * (1.0 - t) + read(i + 1) * t) * (PI * p).sin().powi(2) as f32;
        }
        self.at = (self.at + 1) % n;
        y
    }
}

pub(crate) struct MicCore {
    c: Arc<MicControls>,
    input: Arc<Input>,
    /// Frames of the output device's buffer.
    pub block: usize,
    /// The reading place between the last two frames taken.
    ab: [f32; 2],
    frac: f64,
    primed: bool,
    mono: Vec<f32>,
    out: Vec<f32>,
    /// MIC ON, eased, with the gain.
    gain: f32,
    /// Seconds an effect still rings.
    tail: f64,
    reducer: Reducer,
    eq: [Biquad; 3],
    kind: usize,
    /// The effect's part of the sound, eased.
    wet: f32,
    echo: Vec<f32>,
    echo_at: usize,
    echo_len: f64,
    reverb: Reverb,
    pitch: Pitch,
    voice: Biquad,
    /// Seconds the voice still counts as there.
    hold: f64,
    /// How far down the whole of the rest is, and its middle, 0–1.
    ducked: [f32; 2],
    bell: Biquad,
    vu: f32,
}

impl MicCore {
    pub fn new(c: Arc<MicControls>, input: Arc<Input>) -> Self {
        const MAX_RATE: f64 = 192_000.0;
        MicCore {
            c,
            input,
            block: 512,
            ab: [0.0; 2],
            frac: 0.0,
            primed: false,
            mono: vec![0.0; crate::MAX_FRAMES],
            out: vec![0.0; crate::MAX_FRAMES * 2],
            gain: 0.0,
            tail: 0.0,
            reducer: Default::default(),
            eq: Default::default(),
            kind: 0,
            wet: 0.0,
            echo: vec![0.0; (MAX_RATE * ECHO_S) as usize + 2],
            echo_at: 0,
            echo_len: 0.0,
            reverb: Reverb::new(),
            pitch: Pitch { buf: vec![0.0; (MAX_RATE * 0.06) as usize], at: 0, phase: 0.0 },
            voice: Default::default(),
            hold: 0.0,
            ducked: [0.0; 2],
            bell: Default::default(),
            vu: 0.0,
        }
    }

    /// The input's next frames at the output's rate; silence while it has too few. The two
    /// devices' clocks drift apart: what has piled up is dropped.
    fn read(&mut self, frames: usize, rate: f64) {
        let step = f64::from(self.input.rate.load(Relaxed)) / rate;
        let enough = self.input.chunk.load(Relaxed) as usize + (self.block as f64 * step) as usize;
        if self.input.q.len() > enough * 3 {
            while self.input.q.len() > enough {
                self.input.q.pop();
            }
        }
        self.primed |= self.input.q.len() >= enough;
        for x in &mut self.mono[..frames] {
            if self.primed {
                self.frac += step;
                while self.frac >= 1.0 {
                    self.frac -= 1.0;
                    self.ab[0] = self.ab[1];
                    self.ab[1] = self.input.q.pop().unwrap_or_else(|| {
                        self.primed = false;
                        0.0
                    });
                }
            } else {
                self.ab = [self.ab[1], 0.0];
                self.frac = 0.0;
            }
            *x = self.ab[0] + (self.ab[1] - self.ab[0]) * self.frac as f32;
        }
    }

    /// Add the microphone to `mix`; `beat` is the playing deck's frames per beat.
    pub fn run(&mut self, mix: &mut [f32], rate: u32, beat: Option<f64>) {
        let on = self.c.on.get_bool();
        let resting = !on && self.gain == 0.0 && self.tail <= 0.0;
        if resting && self.ducked == [0.0; 2] {
            return;
        }
        let (frames, rate) = (mix.len() / 2, f64::from(rate.max(1)));
        let dt = frames as f64 / rate;
        if resting {
            self.mono[..frames].fill(0.0);
            self.hold = 0.0;
        } else {
            self.read(frames, rate);
            self.sound(frames, rate, beat, on);
            self.tail = if on { TAIL_S } else { self.tail - dt };
        }
        self.duck(mix, rate, on);
        if !resting {
            for (o, x) in mix.iter_mut().zip(&self.out[..frames * 2]) {
                *o += x;
            }
        }
        if !on && self.tail <= 0.0 && !resting {
            // Nothing of it is left for the next time.
            self.gain = 0.0;
            self.echo.fill(0.0);
            self.reverb.clear();
            self.pitch.buf.fill(0.0);
            self.eq.iter_mut().for_each(Biquad::reset);
            self.reducer = Default::default();
            self.primed = false;
            self.vu = 0.0;
            self.c.vu.publish(0.0);
        }
    }

    /// The microphone's own chain, from `mono` to `out`.
    fn sound(&mut self, frames: usize, rate: f64, beat: Option<f64>, on: bool) {
        let c = self.c.clone();
        let mono = &mut self.mono[..frames];
        let ease = |s: f64| (1.0 - (-1.0 / (rate * s)).exp()) as f32;
        let gain = if on { c.gain.get() as f32 } else { 0.0 };
        let e = ease(0.01);
        for x in mono.iter_mut() {
            self.gain += (gain - self.gain) * e;
            *x *= self.gain;
        }
        if gain == 0.0 && self.gain < 1e-5 {
            self.gain = 0.0;
        }
        if c.reducer.get_bool() {
            self.reducer.run(mono, rate, c.heavy.get_bool());
        } else if self.reducer.cuts.iter().any(|c| c.db < 0.0) {
            self.reducer = Default::default();
        }
        let [low, mid, high] = &mut self.eq;
        let g = |k: usize| db2ratio((c.eq[k].get() * 2.0 - 1.0) * EQ_DB);
        low.set_low_shelf(EQ_HZ[0], rate, 1.4, g(0));
        mid.set_bell(EQ_HZ[1], rate, 0.7, g(1));
        high.set_high_shelf(EQ_HZ[2], rate, 1.4, g(2));
        // Meter and TALKOVER hear the voice without its effect (nor the stand's rumble).
        self.voice.set(Shape::HighPass, 150.0, 0.7, rate);
        let (mut peak, mut said) = (0f32, 0f32);
        for x in mono.iter_mut() {
            *x = self.eq.iter_mut().fold(*x, |x, f| f.tick(0, x));
            peak = peak.max(x.abs());
            said = said.max(self.voice.tick(0, *x).abs());
        }
        let dt = frames as f64 / rate;
        self.hold = if said > VOICE { HOLD_S } else { (self.hold - dt).max(0.0) };
        self.vu = peak.min(1.0).max(self.vu - (dt * 2.0) as f32).max(0.0);
        c.vu.publish(f64::from(self.vu));

        let kind = (c.fx.get().max(0.0) as usize).min(FX.len() - 1);
        if kind != self.kind {
            self.kind = kind;
            self.wet = 0.0;
            self.echo.fill(0.0);
            self.reverb.clear();
        }
        let level = c.fx_level.get() as f32;
        // PITCH's knob is the pitch, an octave down to one up; there is no sound beside it.
        let octaves = f64::from(level) * 2.0 - 1.0;
        let send = if c.fx_on.get_bool() { 1.0 } else { 0.0 };
        let wet = match kind {
            2 if octaves.abs() < 0.02 => 0.0,
            2 => send,
            _ => send * level,
        };
        // ECHO: half a beat of what plays, else a quarter of a second.
        let want = beat.map_or(0.25 * rate, |b| b / 2.0).clamp(0.05 * rate, ECHO_S * rate);
        if self.echo_len == 0.0 {
            self.echo_len = want;
        }
        self.reverb.set_rate(rate);
        let (n, slow) = (self.echo.len(), f64::from(ease(0.1)));
        for (x, o) in mono.iter().zip(self.out[..frames * 2].chunks_exact_mut(2)) {
            self.wet += (wet - self.wet) * e;
            let (l, r) = match kind {
                0 => {
                    self.echo_len += (want - self.echo_len) * slow;
                    let (i, t) = (self.echo_len as usize, self.echo_len.fract() as f32);
                    let read = |k: usize| self.echo[(self.echo_at + n - k) % n];
                    let y = read(i) * (1.0 - t) + read(i + 1) * t;
                    self.echo[self.echo_at] = x * self.wet + y * 0.5;
                    self.echo_at = (self.echo_at + 1) % n;
                    (x + y, x + y)
                }
                1 => {
                    let (l, r) = self.reverb.tick(x * self.wet * 0.03, 0.84, 0.3);
                    (x + l, x + r)
                }
                _ => {
                    let y = self.pitch.tick(*x, octaves.exp2(), rate);
                    let y = x + (y - x) * self.wet;
                    (y, y)
                }
            };
            (o[0], o[1]) = (l, r);
        }
    }

    /// TALKOVER: the rest of the sound makes room for the voice.
    fn duck(&mut self, mix: &mut [f32], rate: f64, on: bool) {
        let talks = on && self.c.talkover.get_bool() && self.hold > 0.0;
        let advanced = self.c.advanced.get_bool();
        let to = [talks && !advanced, talks && advanced].map(|b| f32::from(u8::from(b)));
        if to == [0.0; 2] && self.ducked.iter().all(|d| *d < 1e-4) {
            if self.ducked[1] != 0.0 {
                self.bell.reset();
            }
            self.ducked = [0.0; 2];
            return;
        }
        let ease = |s: f64| (1.0 - (-1.0 / (rate * s)).exp()) as f32;
        let (down, up) = (ease(0.02), ease(0.3));
        let less = 1.0 - self.c.duck.get().clamp(0.0, 1.0) as f32;
        for block in mix.chunks_mut(STEP * 2) {
            if self.ducked[1] > 0.0 || to[1] > 0.0 {
                self.bell.set_bell(1_000.0, rate, 0.4, f64::from(1.0 - less * self.ducked[1]).max(1e-3));
            }
            for f in block.chunks_exact_mut(2) {
                for (d, to) in self.ducked.iter_mut().zip(to) {
                    *d += (to - *d) * if to > *d { down } else { up };
                }
                let g = 1.0 - less * self.ducked[0];
                for (ch, x) in f.iter_mut().enumerate() {
                    if self.ducked[1] > 0.0 {
                        *x = self.bell.tick(ch, *x);
                    }
                    *x *= g;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Core, Engine};

    const RATE: f64 = 48_000.0;

    fn sine(hz: f64, amp: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| (amp * (2.0 * PI * hz * i as f64 / RATE).sin()) as f32).collect()
    }

    /// A voice: a pitch with harmonics that get weaker, moving a little.
    fn voice(n: usize) -> Vec<f32> {
        let mut at = 0.0f64;
        (0..n)
            .map(|i| {
                at += 2.0 * PI * (140.0 + 6.0 * (i as f64 / RATE * 30.0).sin()) / RATE;
                (1..=12).map(|h| 0.15 / f64::from(h) * (at * f64::from(h)).sin()).sum::<f64>() as f32
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// What the engine plays (left) with `input` in the microphone.
    fn play(e: &Engine, core: &mut Core, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        for x in input.chunks(256) {
            e.mic_input().push(x.iter().copied());
            let mut buf = vec![0.0; 512];
            core.process(&mut buf, 2, RATE as u32);
            out.extend(buf.iter().step_by(2));
        }
        out
    }

    fn on(e: &Engine) {
        e.set(&e.mic.on, 1.0);
    }

    #[test]
    fn it_is_heard_only_while_on_and_the_eq_shapes_it() {
        let (e, mut core) = Engine::offline();
        let x = sine(1000.0, 0.2, 24_000);
        assert_eq!(rms(&play(&e, &mut core, &x)), 0.0);
        on(&e);
        let y = play(&e, &mut core, &x);
        assert!((rms(&y[12_000..]) / rms(&x) - 1.0).abs() < 0.02, "{}", rms(&y[12_000..]));
        assert!((e.mic.vu.get() - 0.2).abs() < 0.02);
        // LOW and HI down leave 1 kHz nearly alone, 40 Hz loses about 12 dB with LOW.
        e.set(&e.mic.eq[0], 0.0);
        let low = play(&e, &mut core, &sine(30.0, 0.2, 48_000));
        let db = 20.0 * (rms(&low[24_000..]) / rms(&x)).log10();
        assert!((-13.0..-9.0).contains(&db), "{db}");
        e.set(&e.mic.on, 0.0);
        play(&e, &mut core, &vec![0.0; 5 * 48_000]);
        assert_eq!(rms(&play(&e, &mut core, &x)), 0.0);
        assert_eq!(e.mic.vu.get(), 0.0);
    }

    #[test]
    fn another_rate_of_the_input_keeps_its_pitch() {
        let (e, mut core) = Engine::offline();
        e.mic_input().begin(24_000);
        on(&e);
        let x: Vec<f32> = (0..24_000).map(|i| (0.3 * (2.0 * PI * 500.0 * f64::from(i) / 24_000.0).sin()) as f32).collect();
        let mut out = Vec::new();
        for x in x.chunks(128) {
            e.mic_input().push(x.iter().copied());
            let mut buf = vec![0.0; 512];
            core.process(&mut buf, 2, RATE as u32);
            out.extend(buf.iter().step_by(2).copied());
        }
        let late = &out[24_000..];
        let ups = late.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((249..=251).contains(&ups), "{ups}");
    }

    #[test]
    fn each_effect_does_its_own() {
        for (kind, name) in FX.iter().enumerate() {
            let (e, mut core) = Engine::offline();
            on(&e);
            e.set(&e.mic.fx, kind as f64);
            e.set(&e.mic.fx_on, 1.0);
            e.set(&e.mic.fx_level, 1.0);
            let mut x = vec![0.0; 9_600];
            x.extend(sine(400.0, 0.3, 4_800));
            x.extend(vec![0.0; 24_000]);
            let y = play(&e, &mut core, &x);
            assert!(y.iter().all(|x| x.abs() <= 1.0));
            // After the word: the echo a quarter of a second behind it, the reverb at once.
            let (gap, back) = (rms(&y[16_500..20_500]), rms(&y[22_600..26_000]));
            match *name {
                "ECHO" => assert!(gap < 0.001 && back > 0.1, "{gap} {back}"),
                "REVERB" => assert!(gap > 0.003 && gap > back, "{gap} {back}"),
                _ => {
                    // An octave up.
                    let ups = y[11_000..14_000].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
                    assert!((45..=56).contains(&ups), "{ups}");
                }
            }
        }
    }

    #[test]
    fn talkover_lowers_the_rest_while_someone_talks() {
        for (advanced, hz, expect) in [(false, 60.0, -18.0), (false, 1000.0, -18.0), (true, 1000.0, -18.0), (true, 30.0, 0.0)] {
            let (e, _) = Engine::offline();
            let mut mic = MicCore::new(e.mic.clone(), Arc::new(Input::new()));
            on(&e);
            e.set(&e.mic.talkover, 1.0);
            e.set(&e.mic.advanced, f64::from(u8::from(advanced)));
            let level = |mic: &mut MicCore, talk: bool, blocks: usize| {
                let mut at = 0;
                let mut last = Vec::new();
                for _ in 0..blocks {
                    mic.hold = if talk { 0.3 } else { 0.0 };
                    let mut mix: Vec<f32> = (0..256).flat_map(|i| [(0.5 * (2.0 * PI * hz * f64::from(i + at) / RATE).sin()) as f32; 2]).collect();
                    mic.duck(&mut mix, RATE, true);
                    at += 256;
                    last.extend(mix.iter().step_by(2));
                }
                20.0 * (rms(&last[last.len() - 9_600..]) / (0.5 / 2f64.sqrt())).log10()
            };
            let down = level(&mut mic, true, 100);
            assert!((down - expect).abs() < 1.5, "{advanced} {hz}: {down}");
            let back = level(&mut mic, false, 700);
            assert!(back.abs() < 0.1, "{back}");
        }
        // The voice itself opens it, at once, and silence does not.
        let (e, mut core) = Engine::offline();
        on(&e);
        e.set(&e.mic.talkover, 1.0);
        play(&e, &mut core, &vec![0.0; 9_600]);
        assert_eq!(core.mic.hold, 0.0);
        play(&e, &mut core, &voice(9_600));
        assert!(core.mic.hold > 0.0 && core.mic.ducked[1] > 0.9, "{:?}", core.mic.ducked);
    }

    /// A room: what is played comes back into the microphone, loudest at `hz`.
    fn room(reducer: Option<bool>, hz: f64) -> f64 {
        let (e, mut core) = Engine::offline();
        on(&e);
        if let Some(heavy) = reducer {
            e.set(&e.mic.reducer, 1.0);
            e.set(&e.mic.heavy, f64::from(u8::from(heavy)));
        }
        let mut res = Biquad::default();
        res.set_bell(hz, RATE, 3.0, db2ratio(9.0));
        let words = voice(48_000 * 6);
        let mut back = vec![0.0f32; 256];
        let mut last = Vec::new();
        for w in words.chunks(256) {
            let x: Vec<f32> = w.iter().zip(&back).map(|(w, b)| w * 0.3 + res.tick(0, *b) * 0.5).collect();
            e.mic_input().push(x.into_iter());
            let mut buf = vec![0.0; 512];
            core.process(&mut buf, 2, RATE as u32);
            back = buf.iter().step_by(2).copied().collect();
            last.extend_from_slice(&back);
        }
        rms(&last[last.len() - 48_000..])
    }

    #[test]
    fn the_reducer_stops_a_howl_and_leaves_a_voice_alone() {
        for hz in [700.0, 2_300.0] {
            let howl = room(None, hz);
            assert!(howl > 0.4, "no howl to stop: {howl}");
            for heavy in [false, true] {
                let left = room(Some(heavy), hz);
                assert!(left < howl * 0.35, "{hz} {heavy}: {left} of {howl}");
            }
        }
        for heavy in [false, true] {
            let mut r = Reducer::default();
            let mut x = voice(48_000 * 3);
            x.chunks_mut(256).for_each(|b| r.run(b, RATE, heavy));
            assert!(r.cuts.iter().all(|c| c.db == 0.0), "{heavy}: {:?}", r.cuts.map(|c| (c.f, c.db)));
            let mut x = sine(1_234.0, 0.3, 48_000);
            x.chunks_mut(256).for_each(|b| r.run(b, RATE, heavy));
            assert!(r.cuts.iter().any(|c| (c.f - 1_234.0).abs() < 5.0) && rms(&x[40_000..]) < 0.05);
        }
    }
}
