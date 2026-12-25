//! The JavaScript side of a controller mapping: a QuickJS runtime with Mixxx's script API
//! (`prelude.js` on top of the natives here). Scratching, braking, spinback and soft start
//! follow Mixxx's `ControllerScriptInterfaceLegacy` (GPL-2.0-or-later).

use crate::mapping::{Mapping, SettingValue};
use crate::soft::{self, SoftTakeover};
use crate::surface::Surface;
use rekordcraft_engine::control::{Control, ControlId, Registry};
use rquickjs::context::EvalOptions;
use rquickjs::{CatchResultExt, Context, Ctx, Function, IntoJs, Object, Runtime, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PRELUDE: &str = include_str!("prelude.js");
/// A script call that runs longer than this is stopped (an endless loop would hang the
/// controller).
const CALL_LIMIT: Duration = Duration::from_secs(2);
/// Times handed to scripts and soft takeover start here, well above soft takeover's 50 ms.
const EPOCH_MS: f64 = 100_000.0;
const DECKS: usize = 17;
const SCRATCH_DT: f64 = 0.001;
const BRAKE_RAMP_TO: f64 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct LogLine {
    pub level: Level,
    pub text: String,
}

/// One step of `dt` seconds of a released platter going from speed `v` to `goal` (1 = the
/// track's normal speed, negative backwards): fast while far from it, slowing as it gets near,
/// as friction and the motor bring a spun record back; it lands on `goal` exactly.
/// `tau`: seconds for the gap to shrink by e.
pub fn spin_down(v: f64, goal: f64, dt: f64, tau: f64) -> f64 {
    /// The gap shrinks by e every `tau` seconds, and by at least MIN per second.
    const MIN: f64 = 1.2;
    let gap = goal - v;
    let step = (gap.abs() * (1.0 - (-dt / tau).exp())).max(MIN * dt);
    if gap.abs() <= step { goal } else { v + step * gap.signum() }
}

/// Mixxx's `AlphaBetaFilter`: smooths jog wheel ticks into a velocity.
#[derive(Clone, Copy, Debug, Default)]
struct AlphaBeta {
    init: bool,
    dt: f64,
    x: f64,
    v: f64,
    alpha: f64,
    beta: f64,
}

impl AlphaBeta {
    fn init(&mut self, dt: f64, v: f64, alpha: f64, beta: f64) {
        *self = AlphaBeta { init: true, dt, x: 0.0, v, alpha, beta };
    }

    fn observation(&mut self, dx: f64) {
        if !self.init {
            return;
        }
        let px = self.x + self.v * self.dt;
        let r = dx - px;
        self.x = px + r * self.alpha;
        self.v += r * self.beta / self.dt;
        self.x -= dx;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ScratchDeck {
    /// The scratch timer runs.
    timer: bool,
    last_step: f64,
    acc: f64,
    last_movement: f64,
    dx: f64,
    ramp_to: f64,
    ramp: bool,
    ramp_factor: f64,
    filter: AlphaBeta,
    brake: bool,
    spinback: bool,
    soft_start: bool,
    /// Touched while the deck plays, with Vinyl Speed Adjust's TOUCH/BRAKE set: it slows down by
    /// itself until the hand turns it. How far the hand has turned it since.
    touch: Option<f64>,
    /// Let go after scratching (`scratchDisable` with a ramp): while the platter still turns
    /// on its own the track follows it, then it goes back to the deck's speed.
    release: bool,
}

/// After letting go, the platter counts as still turning while its ticks come this often (ms).
const FREE_SPIN_MS: f64 = 40.0;
/// How fast the track gets back to the deck's speed once the platter stops (rekordbox's
/// RELEASE/START at its default is close to at once).
const RELEASE_TAU: f64 = 0.08;

/// How far (seconds of the track) the hand turns a platter that slows down before it takes over.
const HAND_TAKES: f64 = 0.01;

/// Reads a HID input (false) or feature (true) report by ID, without the ID.
pub type Reader = Box<dyn FnMut(bool, u8) -> Vec<u8>>;

/// What the natives share with the host.
pub struct State {
    reg: Arc<Registry>,
    surface: Option<Arc<Surface>>,
    start: Instant,
    controls: HashMap<(String, String), Option<Arc<Control>>>,
    warned: HashSet<String>,
    settings: HashMap<String, SettingValue>,
    pub log: Vec<LogLine>,
    /// Bytes for the device (MIDI messages, HID output reports).
    pub sent: Vec<Vec<u8>>,
    /// HID feature reports for the device.
    pub features: Vec<Vec<u8>>,
    /// Reads an input (false) or feature (true) report from the device, for
    /// `controller.getInputReport` / `getFeatureReport`.
    pub reader: Option<Reader>,
    protocol: &'static str,
    /// Watched controls: key → (control, last seen change counter).
    watched: HashMap<String, (Arc<Control>, u64)>,
    triggered: Vec<String>,
    soft: HashMap<ControlId, SoftTakeover>,
    /// MIDI keys with `midi.makeInputHandler` handlers.
    pub handlers: HashSet<u16>,
    /// MIDI keys with an XML script binding (a handler may not take them).
    pub bound: HashSet<u16>,
    next_timer: f64,
    decks: [ScratchDeck; DECKS],
}

impl State {
    pub fn now(&self) -> f64 {
        EPOCH_MS + self.start.elapsed().as_secs_f64() * 1000.0
    }

    pub fn say(&mut self, level: Level, text: impl Into<String>) {
        let text = text.into();
        // A script logging in a loop must not eat memory; errors are always kept.
        if self.log.len() < 2_000 || level == Level::Error {
            self.log.push(LogLine { level, text });
        }
    }

    fn control(&mut self, group: &str, item: &str) -> Option<Arc<Control>> {
        let k = (group.to_string(), item.to_string());
        if let Some(c) = self.controls.get(&k) {
            return c.clone();
        }
        let c = self.reg.find(group, item);
        self.controls.insert(k, c.clone());
        c
    }

    /// The control, or a warning (once per name) that it does not exist.
    fn known(&mut self, group: &str, item: &str) -> Option<Arc<Control>> {
        let c = self.control(group, item);
        if c.is_none() && self.warned.insert(format!("{group},{item}")) {
            self.say(Level::Warning, format!("Unknown control ({group}, {item})"));
        }
        c
    }

    fn get(&mut self, group: &str, item: &str) -> f64 {
        self.known(group, item).map_or(0.0, |c| c.get())
    }

    fn put(&mut self, group: &str, item: &str, v: f64) {
        if let Some(c) = self.control(group, item) {
            self.write(&c, v);
        }
    }

    /// Every write a script makes goes here.
    fn write(&self, c: &Control, v: f64) {
        self.reg.set(c, v);
        if let Some(s) = &self.surface {
            s.note(c, c.get());
        }
    }

    fn soft_ignores(&mut self, c: &Control, param: f64) -> bool {
        let now = self.now();
        match self.soft.get_mut(&c.id) {
            Some(st) => st.ignore(now, c.get_param(), param),
            None => false,
        }
    }

    fn deck_group(deck: usize) -> String {
        format!("[Channel{deck}]")
    }

    fn deck_rate(&mut self, g: &str) -> f64 {
        let rate = self.control(g, "rate_ratio").map_or(0.0, |c| c.get());
        if self.control(g, "reverse").is_some_and(|c| c.get() == 1.0) {
            -rate
        } else {
            rate
        }
    }

    fn playing(&mut self, g: &str) -> bool {
        self.control(g, "play").is_some_and(|c| c.get_bool())
    }

    fn setting_on(&mut self, g: &str, item: &str) -> bool {
        self.control(g, item).is_some_and(|c| c.get_bool())
    }

    /// The speed after one tick of the scratch timer on the way from `v` to `to`, in a straight
    /// line that takes the setting's milliseconds from standing to normal speed.
    fn vinyl_step(&mut self, g: &str, item: &str, v: f64, to: f64) -> Option<f64> {
        let ms = self.control(g, item).map_or(0.0, |c| c.get());
        let by = SCRATCH_DT * 1000.0 / ms;
        (ms >= 2.0).then(|| v + (to - v).clamp(-by, by))
    }

    fn deck(&mut self, deck: f64) -> Option<usize> {
        let d = deck as i64;
        if (0..DECKS as i64).contains(&d) {
            Some(d as usize)
        } else {
            self.say(Level::Warning, format!("Invalid deck number {deck}"));
            None
        }
    }

    fn scratch_enable(&mut self, deck: f64, per_rev: f64, rpm: f64, alpha: f64, beta: f64, ramp: bool) {
        let Some(d) = self.deck(deck) else { return };
        let g = Self::deck_group(d);
        // JOG Rotation Speed, for the mappings that turn the jog as a record at 33⅓ rpm.
        let rpm = if (33.0..34.0).contains(&rpm) && self.setting_on(&g, "rekordcraft_jog_45") { 45.0 } else { rpm };
        let per_sec = rpm * per_rev.trunc() / 60.0;
        if per_sec == 0.0 {
            self.say(Level::Warning, "Invalid rpm or intervalsPerRev supplied to scratchEnable. Ignoring request.");
            return;
        }
        let mut init_v = 0.0;
        let mut touch = None;
        if ramp {
            if self.control(&g, "scratch2_enable").is_some_and(|c| c.get() == 1.0) {
                init_v = self.control(&g, "scratch2").map_or(0.0, |c| c.get());
            } else if self.playing(&g) {
                init_v = self.deck_rate(&g);
                touch = self.setting_on(&g, "rekordcraft_vinyl_brake").then_some(0.0);
            }
        }
        let now = self.now();
        let s = &mut self.decks[d];
        s.touch = touch;
        s.dx = 1.0 / per_sec;
        s.acc = 0.0;
        s.ramp = false;
        s.ramp_factor = 0.001;
        s.brake = false;
        s.release = false;
        if alpha != 0.0 && beta != 0.0 {
            s.filter.init(SCRATCH_DT, init_v, alpha, beta);
        } else {
            s.filter.init(SCRATCH_DT, init_v, 1.0 / 512.0, 1.0 / 512.0 / 1024.0);
        }
        s.timer = true;
        s.last_step = now;
        self.put(&g, "scratch2_enable", 1.0);
    }

    #[cfg(test)]
    pub(crate) fn tick_s(&self, d: usize) -> f64 {
        self.decks[d].dx
    }

    fn scratch_tick(&mut self, deck: f64, interval: f64) {
        let Some(d) = self.deck(deck) else { return };
        let now = self.now();
        self.decks[d].last_movement = now;
        self.decks[d].acc += interval;
    }

    fn scratch_disable(&mut self, deck: f64, ramp: bool) {
        let Some(d) = self.deck(deck) else { return };
        let g = Self::deck_group(d);
        self.decks[d].ramp_to = 0.0;
        if !ramp {
            self.put(&g, "scratch2_enable", 0.0);
        } else if self.playing(&g) {
            self.decks[d].ramp_to = self.deck_rate(&g);
        }
        self.decks[d].last_movement = self.now();
        self.decks[d].ramp = true;
        self.decks[d].release = ramp;
    }

    fn brake(&mut self, deck: f64, activate: bool, mut factor: f64, rate: f64) {
        let Some(d) = self.deck(deck) else { return };
        let g = Self::deck_group(d);
        self.put(&g, "scratch2_enable", if activate { 1.0 } else { 0.0 });
        if !activate {
            let s = &mut self.decks[d];
            s.brake = false;
            s.spinback = false;
            s.timer = false;
            return;
        }
        let init_rate = if rate < -BRAKE_RAMP_TO {
            let s = &mut self.decks[d];
            s.spinback = true;
            s.brake = false;
            s.ramp_to = -BRAKE_RAMP_TO;
            rate
        } else if rate > BRAKE_RAMP_TO {
            if self.decks[d].spinback || self.decks[d].brake {
                return;
            }
            let mut r = self.deck_rate(&g);
            let s = &mut self.decks[d];
            s.brake = true;
            s.spinback = false;
            s.ramp_to = BRAKE_RAMP_TO;
            if s.soft_start {
                s.soft_start = false;
                r = s.filter.v;
            }
            r
        } else {
            let s = &mut self.decks[d];
            s.brake = false;
            s.spinback = false;
            s.timer = false;
            self.put(&g, "play", 0.0);
            return;
        };
        let now = self.now();
        self.decks[d].timer = true;
        self.decks[d].last_step = now;
        self.put(&g, "scratch2", init_rate);
        if factor > 1.0 {
            factor = (factor - 1.0) / 10.0 + 1.0;
        }
        let s = &mut self.decks[d];
        s.filter.init(SCRATCH_DT, init_rate, 1.0 / 512.0, 1.0 / 512.0 / 1024.0 * factor);
        s.ramp = true;
        s.release = false;
    }

    fn soft_start(&mut self, deck: f64, activate: bool, mut factor: f64) {
        let Some(d) = self.deck(deck) else { return };
        let g = Self::deck_group(d);
        self.decks[d].timer = false;
        self.put(&g, "scratch2_enable", if activate { 1.0 } else { 0.0 });
        self.decks[d].soft_start = activate;
        if !activate {
            return;
        }
        let mut init_rate = 0.0;
        self.decks[d].ramp_to = self.deck_rate(&g);
        let s = &mut self.decks[d];
        if s.brake || s.spinback {
            s.brake = false;
            s.spinback = false;
            init_rate = s.filter.v;
        }
        s.timer = true;
        let now = self.now();
        self.decks[d].last_step = now;
        self.put(&g, "play", 1.0);
        self.put(&g, "scratch2", init_rate);
        if factor > 1.0 {
            factor = (factor - 1.0) / 10.0 + 1.0;
        }
        let s = &mut self.decks[d];
        s.filter.init(SCRATCH_DT, init_rate, 1.0 / 512.0, 1.0 / 512.0 / 1024.0 * factor);
        s.ramp = true;
        s.release = false;
    }

    /// Mixxx's scratch timer: every millisecond, feed the filter and set `scratch2`.
    fn scratch_process(&mut self, now: f64) {
        for d in 0..DECKS {
            if !self.decks[d].timer {
                continue;
            }
            let steps = ((now - self.decks[d].last_step) as i64).clamp(0, 20);
            for _ in 0..steps {
                self.decks[d].last_step += 1.0;
                if !self.scratch_step(d, now) {
                    break;
                }
            }
            if self.decks[d].timer && now - self.decks[d].last_step > 20.0 {
                self.decks[d].last_step = now;
            }
        }
    }

    /// One tick of the scratch timer; false once it stops.
    fn scratch_step(&mut self, d: usize, now: f64) -> bool {
        let g = Self::deck_group(d);
        let (v, to) = (self.decks[d].filter.v, self.decks[d].ramp_to);
        let slowed = if self.decks[d].touch.is_some() { self.vinyl_step(&g, "rekordcraft_vinyl_brake", v, 0.0) } else { None };
        let started = if self.decks[d].release { self.vinyl_step(&g, "rekordcraft_vinyl_start", v, to) } else { None };
        let s = &mut self.decks[d];
        if s.release {
            s.touch = None;
        }
        if let Some(moved) = s.touch.as_mut() {
            *moved += s.dx * s.acc;
            if moved.abs() > HAND_TAKES || v == 0.0 {
                s.touch = None;
            }
        }
        if let (Some(v), true) = (slowed, s.touch.is_some()) {
            s.filter.v = v;
        } else if s.ramp && s.release && !s.soft_start && !s.brake && !s.spinback {
            if now - s.last_movement < FREE_SPIN_MS {
                // Let go while it turns (a backspin, or a push forward): the track follows the
                // platter as it slows down by itself, until it is down to the deck's speed;
                // there the deck takes over and plays on.
                let before = s.filter.v - s.ramp_to;
                s.filter.observation(s.dx * s.acc);
                let after = s.filter.v - s.ramp_to;
                if before * after <= 0.0 {
                    s.filter.v = s.ramp_to;
                }
            } else {
                // Stopped: back to the deck's speed.
                s.filter.v = started.unwrap_or_else(|| spin_down(s.filter.v, s.ramp_to, SCRATCH_DT, RELEASE_TAU));
            }
        } else if s.ramp && !s.soft_start && now - s.last_movement >= 1.0 {
            s.filter.observation(s.ramp_to * s.ramp_factor);
        } else if s.soft_start {
            s.filter.observation(s.ramp_to * SCRATCH_DT);
        } else {
            s.filter.observation(s.dx * s.acc);
        }
        let rate = s.filter.v;
        s.acc = 0.0;
        self.put(&g, "scratch2", rate);
        let (ramp, ramp_to, brake, spinback, soft_start) = {
            let s = &self.decks[d];
            (s.ramp, s.ramp_to, s.brake, s.spinback, s.soft_start)
        };
        let playing = self.playing(&g);
        let loaded = self.control(&g, "track_loaded").is_some_and(|c| c.get_bool());
        let done = (ramp && (ramp_to - rate).abs() <= 0.00001)
            || (brake && rate < ramp_to)
            || ((spinback || soft_start) && rate > ramp_to)
            || ((brake || soft_start) && !playing)
            || !loaded;
        if done {
            self.decks[d].ramp = false;
            if brake || spinback {
                self.put(&g, "scratch2", 0.0);
                self.put(&g, "play", 0.0);
            }
            self.put(&g, "scratch2_enable", 0.0);
            let s = &mut self.decks[d];
            s.timer = false;
            s.dx = 0.0;
            s.brake = false;
            s.spinback = false;
            s.soft_start = false;
            s.release = false;
            return false;
        }
        true
    }
}

/// `engine.getSetting`'s value.
struct JsSetting(Option<SettingValue>);

impl<'js> IntoJs<'js> for JsSetting {
    fn into_js(self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        Ok(match self.0 {
            None => Value::new_undefined(ctx.clone()),
            Some(SettingValue::Bool(b)) => Value::new_bool(ctx.clone(), b),
            Some(SettingValue::Int(i)) => Value::new_number(ctx.clone(), i as f64),
            Some(SettingValue::Real(r)) => Value::new_number(ctx.clone(), r),
            Some(SettingValue::Enum(s)) => s.into_js(ctx)?,
        })
    }
}

pub struct Script {
    // Field order: the context goes before its runtime.
    ctx: Context,
    _rt: Runtime,
    pub st: Rc<RefCell<State>>,
    deadline: Rc<Cell<Option<Instant>>>,
    prefixes: Vec<String>,
}

macro_rules! native {
    ($obj:expr, $ctx:expr, $name:literal, $f:expr) => {
        $obj.set($name, Function::new($ctx.clone(), $f)?)?
    };
}

impl Script {
    /// Load a mapping's scripts and run their `init`. On failure the error is returned (and
    /// logged); Mixxx then runs the mapping without scripts.
    pub fn load(
        mapping: &Mapping,
        reg: Arc<Registry>,
        surface: Option<Arc<Surface>>,
        settings: HashMap<String, SettingValue>,
        device_name: &str,
        reader: Option<Reader>,
    ) -> Result<Script, (String, Vec<LogLine>)> {
        let st = Rc::new(RefCell::new(State {
            reg,
            surface,
            start: Instant::now(),
            controls: HashMap::new(),
            warned: HashSet::new(),
            settings,
            log: Vec::new(),
            sent: Vec::new(),
            features: Vec::new(),
            reader,
            protocol: match mapping.protocol {
                crate::mapping::Protocol::Midi => "midi",
                crate::mapping::Protocol::Hid => "hid",
                crate::mapping::Protocol::Bulk => "bulk",
            },
            watched: HashMap::new(),
            triggered: Vec::new(),
            soft: HashMap::new(),
            handlers: HashSet::new(),
            bound: mapping
                .inputs
                .iter()
                .filter(|i| i.options & crate::mapping::opt::SCRIPT != 0)
                .map(|i| i.key)
                .collect(),
            next_timer: f64::INFINITY,
            decks: [ScratchDeck::default(); DECKS],
        }));
        let fail = |st: &Rc<RefCell<State>>, e: String| {
            let mut s = st.borrow_mut();
            s.say(Level::Error, e.clone());
            (e, std::mem::take(&mut s.log))
        };
        let rt = Runtime::new().map_err(|e| fail(&st, e.to_string()))?;
        rt.set_memory_limit(256 << 20);
        rt.set_max_stack_size(1 << 20);
        let deadline: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
        let dl = deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || dl.get().is_some_and(|d| Instant::now() > d))));
        let ctx = Context::full(&rt).map_err(|e| fail(&st, e.to_string()))?;
        let script = Script { ctx, _rt: rt, st: st.clone(), deadline, prefixes: Vec::new() };
        script
            .ctx
            .with(|ctx| -> rquickjs::Result<()> { install(&ctx, &st) })
            .map_err(|e| fail(&st, format!("script API: {e}")))?;
        script.eval("prelude.js", PRELUDE).map_err(|e| fail(&st, e))?;
        let mut script = script;
        for f in &mapping.script_files {
            let Some(path) = &f.path else {
                return Err(fail(&st, format!("Script file not found: {}", f.filename)));
            };
            let code = std::fs::read_to_string(path).map_err(|e| fail(&st, format!("{}: {e}", path.display())))?;
            script.eval_file(&f.filename, code + "\n").map_err(|e| fail(&st, e))?;
            if !f.prefix.is_empty() {
                script.prefixes.push(f.prefix.clone());
            }
        }
        let name = device_name.to_string();
        for p in script.prefixes.clone() {
            let ok = script.call_bool("__callPrefix", (p.clone(), "init", vec![Value_::S(name.clone()), Value_::B(false)]));
            if !ok {
                let e = format!("{p}.init failed");
                let mut s = st.borrow_mut();
                let log = std::mem::take(&mut s.log);
                return Err((e, log));
            }
        }
        Ok(script)
    }

    /// Evaluate a mapping's script file. Qt's engine lets a top-level `class`, `let` or
    /// `const` reuse a name an earlier file declared with `var` (the S4 MK3 script's `Deck`);
    /// QuickJS follows the standard and refuses. Such a declaration is turned into a `var`
    /// assignment, which has the same effect here.
    fn eval_file(&self, file: &str, mut code: String) -> Result<(), String> {
        for _ in 0..32 {
            match self.eval(file, &code) {
                Err(e) if e.contains("redeclaration of '") => {
                    let name = e.split("redeclaration of '").nth(1).and_then(|r| r.split('\'').next()).unwrap_or("").to_string();
                    match redeclare_as_var(&code, &name) {
                        Some(c) => code = c,
                        None => return Err(e),
                    }
                }
                r => return r,
            }
        }
        Err(format!("{file}: too many redeclarations"))
    }

    fn eval(&self, file: &str, code: &str) -> Result<(), String> {
        self.deadline.set(Some(Instant::now() + CALL_LIMIT * 5));
        let r = self.ctx.with(|ctx| {
            let mut o = EvalOptions::default();
            o.strict = false;
            o.global = true;
            o.filename = Some(file.to_string());
            ctx.eval_with_options::<(), _>(code, o).catch(&ctx).map_err(|e| format!("{file}: {e}"))
        });
        self.deadline.set(None);
        r
    }

    /// Call a global function the prelude defines; exceptions are logged.
    fn call<A, R>(&self, name: &str, args: A) -> Option<R>
    where
        A: for<'js> rquickjs::function::IntoArgs<'js>,
        R: for<'js> rquickjs::FromJs<'js>,
    {
        self.deadline.set(Some(Instant::now() + CALL_LIMIT));
        let r = self.ctx.with(|ctx| {
            let f: rquickjs::Result<Function> = ctx.globals().get(name);
            let r = f.and_then(|f| f.call::<A, R>(args)).catch(&ctx);
            r.map_err(|e| e.to_string())
        });
        self.deadline.set(None);
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.st.borrow_mut().say(Level::Error, format!("{name}: {e}"));
                None
            }
        }
    }

    fn call_bool<A>(&self, name: &str, args: A) -> bool
    where
        A: for<'js> rquickjs::function::IntoArgs<'js>,
    {
        self.call::<A, bool>(name, args).unwrap_or(false)
    }

    /// A script-binding input: `key` is the function (or expression) named in the XML.
    pub fn binding(&self, code: &str, channel: u8, control: u8, value: u8, status: u8, group: &str) {
        self.call::<_, ()>(
            "__binding",
            (code.to_string(), i32::from(channel), i32::from(control), i32::from(value), i32::from(status), group.to_string()),
        );
    }

    /// Handlers added with `midi.makeInputHandler`.
    pub fn handle(&self, key: u16, channel: u8, control: u8, value: u8, status: u8) {
        self.call::<_, ()>("__handle", (i32::from(key), i32::from(channel), i32::from(control), i32::from(value), i32::from(status)));
    }

    /// Data that is not a short MIDI message (sysex, HID reports): each script's
    /// `incomingData`.
    pub fn incoming(&self, data: &[u8]) {
        if self.prefixes.is_empty() {
            return;
        }
        let bytes: Vec<i32> = data.iter().map(|b| i32::from(*b)).collect();
        self.call::<_, ()>("__incoming", (self.prefixes.clone(), bytes));
    }

    /// Timers, scratching, and callbacks of controls that changed.
    pub fn tick(&self) {
        let now = self.st.borrow().now();
        self.st.borrow_mut().scratch_process(now);
        if self.st.borrow().next_timer <= now {
            // `__tick` reports the next due time, timers added by its callbacks included.
            let next = self.call::<_, f64>("__tick", (now,)).unwrap_or(-1.0);
            self.st.borrow_mut().next_timer = if next < 0.0 { f64::INFINITY } else { next };
        }
        let changed: Vec<(String, f64)> = {
            let mut s = self.st.borrow_mut();
            let mut out = Vec::new();
            let triggered = std::mem::take(&mut s.triggered);
            for (k, (c, seq)) in s.watched.iter_mut() {
                let now_seq = c.seq();
                if now_seq != *seq || triggered.contains(k) {
                    *seq = now_seq;
                    out.push((k.clone(), c.get()));
                }
            }
            out
        };
        for (k, v) in changed {
            self.call::<_, ()>("__dispatch", (k, v));
        }
    }

    /// Run each script's `shutdown`.
    pub fn shutdown(&self) {
        for p in &self.prefixes {
            self.call_bool("__callPrefix", (p.clone(), "shutdown", Vec::<Value_>::new()));
        }
        // Stop scratching the decks, as Mixxx does when the controller closes.
        let mut s = self.st.borrow_mut();
        for d in 0..DECKS {
            if s.decks[d].timer {
                let g = State::deck_group(d);
                s.put(&g, "scratch2_enable", 0.0);
            }
        }
    }

    pub fn take_log(&self) -> Vec<LogLine> {
        std::mem::take(&mut self.st.borrow_mut().log)
    }

    pub fn take_sent(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.st.borrow_mut().sent)
    }

    pub fn take_features(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.st.borrow_mut().features)
    }

    /// Evaluate code in the script's global scope (tests, the developer console).
    pub fn run(&self, code: &str) -> Result<(), String> {
        self.eval("<console>", code)
    }
}

/// A plain value handed to a script function.
enum Value_ {
    S(String),
    B(bool),
}

impl<'js> IntoJs<'js> for Value_ {
    fn into_js(self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        match self {
            Value_::S(s) => s.into_js(ctx),
            Value_::B(b) => Ok(Value::new_bool(ctx.clone(), b)),
        }
    }
}

fn install<'js>(ctx: &Ctx<'js>, st: &Rc<RefCell<State>>) -> rquickjs::Result<()> {
    let n = Object::new(ctx.clone())?;
    let s = st.clone();
    native!(n, ctx, "log", move |level: i32, text: String| {
        let level = match level {
            0 => Level::Debug,
            1 => Level::Info,
            2 => Level::Warning,
            _ => Level::Error,
        };
        s.borrow_mut().say(level, text);
    });
    let s = st.clone();
    native!(n, ctx, "now", move || s.borrow().now().floor());
    let s = st.clone();
    native!(n, ctx, "exists", move |g: String, i: String| s.borrow_mut().control(&g, &i).is_some());
    let s = st.clone();
    native!(n, ctx, "get", move |g: String, i: String| s.borrow_mut().get(&g, &i));
    let s = st.clone();
    native!(n, ctx, "set", move |g: String, i: String, v: f64| {
        let mut s = s.borrow_mut();
        if v.is_nan() {
            s.say(Level::Warning, format!("Script tried setting ({g}, {i}) to NotANumber (NaN)"));
            return;
        }
        if let Some(c) = s.known(&g, &i) {
            let p = c.behavior.value_to_param(v);
            let iso = crate::instead(&s.reg, &c);
            let (c, v) = iso.map_or((c, v), |i| { let v = i.behavior.param_to_value(p); (i, v) });
            if !s.soft_ignores(&c, p) {
                s.write(&c, v);
            }
        }
    });
    let s = st.clone();
    native!(n, ctx, "getParam", move |g: String, i: String| {
        let mut s = s.borrow_mut();
        s.known(&g, &i).map_or(0.0, |c| crate::instead(&s.reg, &c).unwrap_or(c).get_param())
    });
    let s = st.clone();
    native!(n, ctx, "setParam", move |g: String, i: String, p: f64| {
        let mut s = s.borrow_mut();
        if p.is_nan() {
            s.say(Level::Warning, format!("Script tried setting ({g}, {i}) to NotANumber (NaN)"));
            return;
        }
        if let Some(c) = s.known(&g, &i) {
            let c = crate::instead(&s.reg, &c).unwrap_or(c);
            if !s.soft_ignores(&c, p) {
                s.write(&c, c.behavior.param_to_value(p));
            }
        }
    });
    let s = st.clone();
    native!(n, ctx, "paramFor", move |g: String, i: String, v: f64| {
        s.borrow_mut().known(&g, &i).map_or(0.0, |c| if v.is_nan() { 0.0 } else { c.behavior.value_to_param(v) })
    });
    let s = st.clone();
    native!(n, ctx, "reset", move |g: String, i: String| {
        let mut s = s.borrow_mut();
        if let Some(c) = s.known(&g, &i) {
            s.write(&c, c.default);
        }
    });
    let s = st.clone();
    native!(n, ctx, "defaultValue", move |g: String, i: String| s.borrow_mut().known(&g, &i).map_or(0.0, |c| c.default));
    let s = st.clone();
    native!(n, ctx, "defaultParam", move |g: String, i: String| {
        s.borrow_mut().known(&g, &i).map_or(0.0, |c| c.behavior.value_to_param(c.default))
    });
    let s = st.clone();
    native!(n, ctx, "setting", move |name: String| {
        let mut s = s.borrow_mut();
        let v = s.settings.get(&name).cloned();
        if v.is_none() {
            s.say(Level::Warning, format!("Unknown controllerSetting ({name}) returning undefined"));
        }
        JsSetting(v)
    });
    let s = st.clone();
    native!(n, ctx, "watch", move |key: String, g: String, i: String| {
        let mut s = s.borrow_mut();
        if let Some(c) = s.control(&g, &i) {
            let seq = c.seq();
            s.watched.insert(key, (c, seq));
        }
    });
    let s = st.clone();
    native!(n, ctx, "unwatch", move |key: String| {
        s.borrow_mut().watched.remove(&key);
    });
    let s = st.clone();
    native!(n, ctx, "trigger", move |key: String| {
        let mut s = s.borrow_mut();
        if !s.triggered.contains(&key) {
            s.triggered.push(key);
        }
    });
    let s = st.clone();
    native!(n, ctx, "timerAdded", move |due: f64| {
        let mut s = s.borrow_mut();
        s.next_timer = s.next_timer.min(due);
    });
    let s = st.clone();
    native!(n, ctx, "send", move |bytes: Vec<f64>| {
        s.borrow_mut().sent.push(bytes.into_iter().map(|b| b as i64 as u8).collect());
    });
    let s = st.clone();
    native!(n, ctx, "protocol", move || s.borrow().protocol);
    let s = st.clone();
    native!(n, ctx, "feature", move |bytes: Vec<f64>| {
        s.borrow_mut().features.push(bytes.into_iter().map(|b| b as i64 as u8).collect());
    });
    let s = st.clone();
    native!(n, ctx, "getReport", move |feature: bool, id: i32| {
        // Take the reader out while it runs: it must not hold the state borrowed.
        let reader = s.borrow_mut().reader.take();
        match reader {
            Some(mut r) => {
                let out = r(feature, id as u8);
                s.borrow_mut().reader = Some(r);
                out.into_iter().map(i32::from).collect::<Vec<i32>>()
            }
            None => Vec::new(),
        }
    });
    let s = st.clone();
    native!(n, ctx, "addHandler", move |status: i32, midino: i32| {
        let mut s = s.borrow_mut();
        let key = crate::mapping::midi_key(status as u8, midino as u8);
        if s.bound.contains(&key) {
            return -1;
        }
        s.handlers.insert(key);
        i32::from(key)
    });
    let s = st.clone();
    native!(n, ctx, "removeHandler", move |key: i32| {
        s.borrow_mut().handlers.remove(&(key as u16));
    });
    let s = st.clone();
    native!(n, ctx, "softTakeover", move |g: String, i: String, on: bool| {
        let mut s = s.borrow_mut();
        let Some(c) = s.control(&g, &i) else { return };
        if !on {
            s.soft.remove(&c.id);
        } else if soft::applies(&c) {
            s.soft.entry(c.id).or_default();
        }
    });
    let s = st.clone();
    native!(n, ctx, "softTakeoverIgnoreNext", move |g: String, i: String| {
        let mut s = s.borrow_mut();
        let Some(c) = s.control(&g, &i) else { return };
        if let Some(st) = s.soft.get_mut(&c.id) {
            st.ignore_next();
        }
    });
    let s = st.clone();
    native!(n, ctx, "scratchEnable", move |d: f64, per_rev: f64, rpm: f64, a: f64, b: f64, ramp: bool| {
        s.borrow_mut().scratch_enable(d, per_rev, rpm, a, b, ramp)
    });
    let s = st.clone();
    native!(n, ctx, "scratchTick", move |d: f64, interval: f64| s.borrow_mut().scratch_tick(d, interval));
    let s = st.clone();
    native!(n, ctx, "scratchDisable", move |d: f64, ramp: bool| s.borrow_mut().scratch_disable(d, ramp));
    let s = st.clone();
    native!(n, ctx, "brake", move |d: f64, on: bool, factor: f64, rate: f64| s.borrow_mut().brake(d, on, factor, rate));
    let s = st.clone();
    native!(n, ctx, "softStart", move |d: f64, on: bool, factor: f64| s.borrow_mut().soft_start(d, on, factor));
    ctx.globals().set("__n", n)?;
    Ok(())
}

/// `class NAME`, `let NAME`, `const NAME` at the start of a line, as a `var`.
fn redeclare_as_var(code: &str, name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(code.len() + 16);
    let mut done = false;
    for line in code.split_inclusive('\n') {
        if !done {
            for kw in ["class ", "let ", "const "] {
                if let Some(rest) = line.strip_prefix(kw) {
                    let after = rest.strip_prefix(name);
                    if after.is_some_and(|a| !a.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$')) {
                        if kw == "class " {
                            out.push_str(&format!("var {name} = class {rest}"));
                        } else {
                            out.push_str(&format!("var {rest}"));
                        }
                        done = true;
                        break;
                    }
                }
            }
            if done {
                continue;
            }
        }
        out.push_str(line);
    }
    done.then_some(out)
}
