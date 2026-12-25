//! One open MIDI controller running a mapping, without the device: messages go in with
//! [`Session::receive`], bytes for the device come out of [`Session::take_sent`]. Input
//! handling follows Mixxx's `MidiController` and the control behaviours' `setValueFromMidi`
//! (GPL-2.0-or-later).

use crate::learn::{self, Act, Kind, Light, MidiSetting};
use crate::mapping::{midi_key, opt, Mapping, SettingValue};
use crate::script::{Level, LogLine, Script};
use crate::soft::{self, SoftTakeover};
use crate::surface::Surface;
use rekordcraft_engine::control::{Behavior, ButtonMode, Control, ControlId, Registry};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Mixxx's power-window and long-press-latching time.
const BUTTON_HOLD: Duration = Duration::from_millis(300);

struct OutState {
    control: Arc<Control>,
    seq: u64,
    /// The last value byte sent; -1: none yet.
    last: i32,
}

/// A function of the user's MIDI setting, ready to run.
struct Assigned {
    input: u16,
    kind: Kind,
    act: Act,
    control: Arc<Control>,
}

/// Its light.
struct Lamp {
    code: u16,
    control: Arc<Control>,
    /// On at this value, else at any but 0.
    at: Option<f64>,
    lit: Option<bool>,
}

pub struct Session {
    pub mapping: Mapping,
    /// The user's MIDI setting, over the mapping.
    user: MidiSetting,
    assigned: Vec<Assigned>,
    lamps: Vec<Lamp>,
    /// A controller tells its pad modes when it is opened, which is no press.
    opened: std::time::Instant,
    /// The half of a 14-bit turn waiting for the other: its code and value.
    half: Option<(u16, u8)>,
    reg: Arc<Registry>,
    surface: Option<Arc<Surface>>,
    script: Option<Script>,
    /// Input mappings by MIDI key, in file order.
    inputs: HashMap<u16, Vec<usize>>,
    outputs: Vec<(usize, Option<OutState>)>,
    /// A 14-bit half waiting for its other half: (input index, its 7 bits).
    fourteen: Vec<(usize, u8)>,
    soft: HashMap<ControlId, SoftTakeover>,
    /// When a power-window or long-press-latching button was last pressed.
    pressed: HashMap<ControlId, Instant>,
    controls: HashMap<(String, String), Option<Arc<Control>>>,
    warned: HashSet<String>,
    start: Instant,
    log: Vec<LogLine>,
    sent: Vec<Vec<u8>>,
    features: Vec<Vec<u8>>,
    /// The last HID input report: an identical one is not passed on, as in Mixxx.
    last_report: Vec<u8>,
}

impl Session {
    /// Load the mapping's scripts, run their `init` and send every LED's state.
    pub fn new(
        mapping: Mapping,
        reg: Arc<Registry>,
        surface: Option<Arc<Surface>>,
        settings: HashMap<String, SettingValue>,
        device_name: &str,
        reader: Option<crate::script::Reader>,
    ) -> Session {
        let mut log = Vec::new();
        let script = match Script::load(&mapping, reg.clone(), surface.clone(), settings, device_name, reader) {
            Ok(s) => Some(s),
            Err((e, lines)) => {
                log.extend(lines);
                log.push(LogLine { level: Level::Error, text: format!("Scripts disabled: {e}") });
                None
            }
        };
        let mut inputs: HashMap<u16, Vec<usize>> = HashMap::new();
        for (i, m) in mapping.inputs.iter().enumerate() {
            inputs.entry(m.key).or_default().push(i);
        }
        let mut s = Session {
            reg,
            surface,
            script,
            inputs,
            outputs: Vec::new(),
            fourteen: Vec::new(),
            soft: HashMap::new(),
            pressed: HashMap::new(),
            controls: HashMap::new(),
            warned: HashSet::new(),
            start: Instant::now(),
            log,
            sent: Vec::new(),
            features: Vec::new(),
            last_report: Vec::new(),
            user: MidiSetting::default(),
            assigned: Vec::new(),
            lamps: Vec::new(),
            half: None,
            opened: std::time::Instant::now(),
            mapping,
        };
        let outs: Vec<(usize, Option<OutState>)> = (0..s.mapping.outputs.len())
            .map(|i| {
                let (g, k) = (s.mapping.outputs[i].group.clone(), s.mapping.outputs[i].item.clone());
                (i, s.known(&g, &k).map(|c| OutState { seq: c.seq(), control: c, last: -1 }))
            })
            .collect();
        s.outputs = outs;
        s.update_outputs(true);
        s.collect();
        s
    }

    pub fn scripts_running(&self) -> bool {
        self.script.is_some()
    }

    /// The seconds of the track one jog tick moves deck `d` by, while it scratches.
    #[cfg(test)]
    pub(crate) fn scratch_tick_s(&self, d: usize) -> f64 {
        self.script.as_ref().map_or(0.0, |s| s.st.borrow().tick_s(d))
    }

    /// Take the user's MIDI setting, now and whenever it changes.
    pub fn set_user(&mut self, user: MidiSetting) {
        let mut assigned = Vec::new();
        let mut lamps = Vec::new();
        // The lights left behind go out.
        let old: Vec<u16> = self.lamps.iter().filter(|l| l.lit == Some(true)).map(|l| l.code).collect();
        for r in &user.rows {
            let Some(f) = learn::function(&r.function) else { continue };
            let at = |s: &str| s.replace('#', &r.deck.max(1).to_string());
            let Some(control) = self.known(&at(&f.group), &f.item) else { continue };
            let kind = r.kind.unwrap_or(f.kind);
            if let Some(input) = r.input {
                assigned.push(Assigned { input, kind, act: f.act, control });
            }
            let lamp = match &f.light {
                Light::None => None,
                Light::On(g, i) => Some((g, i, None)),
                Light::Is(g, i, v) => Some((g, i, Some(*v))),
            };
            if let (Some((g, i, value)), Some(code)) = (lamp, r.output) {
                if let Some(control) = self.known(&at(g), i) {
                    lamps.push(Lamp { code, control, at: value, lit: None });
                }
            }
        }
        (self.user, self.assigned, self.lamps, self.half) = (user, assigned, lamps, None);
        for code in old {
            if !self.lamps.iter().any(|l| l.code == code) {
                self.light(code, false);
            }
        }
    }

    fn light(&mut self, code: u16, on: bool) {
        self.sent.push(vec![(code >> 8) as u8, code as u8, if on { 0x7F } else { 0 }]);
    }

    /// A press sent back to the controller while it is assigned to a pad mode, so that its pads
    /// switch as they will then.
    pub fn echo(&mut self, code: u16) {
        self.light(code, true);
    }

    /// Run a message the user's setting has a function for.
    fn receive_assigned(&mut self, code: u16, value: u8) {
        let coarse = code.wrapping_sub(0x20);
        let is_fine = code >> 12 == 0xB && (0x20..0x40).contains(&(code & 0xFF));
        let hit = |a: &Assigned| a.input == code || (is_fine && a.kind == Kind::KnobFine && a.input == coarse);
        let hits: Vec<usize> = (0..self.assigned.len()).filter(|&i| hit(&self.assigned[i])).collect();
        if hits.is_empty() {
            return;
        }
        // Both halves of a 14-bit turn, in either order.
        let other = self.half.take();
        for i in hits {
            let a = &self.assigned[i];
            let (kind, act) = (a.kind, a.act);
            let c = crate::instead(&self.reg, &a.control).unwrap_or_else(|| a.control.clone());
            match kind {
                Kind::Button | Kind::Pad => match act {
                    Act::Value(v) if value > 0 => self.write(&c, v),
                    Act::Mode(v) if value > 0 && self.opened.elapsed().as_millis() >= 1000 => {
                        self.write(&c, v);
                        self.light(code, true);
                    }
                    Act::Value(_) | Act::Mode(_) => {}
                    Act::Plain | Act::Inverted => self.set_from_midi(&c, 0x90, f64::from(value)),
                },
                Kind::Rotary => {
                    let turn = f64::from(value) - if value >= 64 { 128.0 } else { 0.0 };
                    match c.behavior {
                        Behavior::Encoder => self.write(&c, turn),
                        b => self.write(&c, b.param_to_value((b.value_to_param(c.get()) + turn / 127.0).clamp(0.0, 1.0))),
                    }
                }
                Kind::Knob | Kind::KnobFine => {
                    let mut v = f64::from(value);
                    if kind == Kind::KnobFine {
                        let fine = code != a.input;
                        let pair = if fine { coarse } else { code + 0x20 };
                        let Some((_, o)) = other.filter(|o| o.0 == pair) else {
                            self.half = Some((code, value));
                            continue;
                        };
                        let (hi, lo) = if fine { (o, value) } else { (value, o) };
                        v = (f64::from(u16::from(hi) << 7 | u16::from(lo)) / 128.0).min(127.0);
                    }
                    let p = c.behavior.midi_to_param(v);
                    self.write(&c, c.behavior.param_to_value(if act == Act::Inverted { 1.0 - p } else { p }));
                }
            }
        }
    }

    fn update_lamps(&mut self) {
        let mut change = Vec::new();
        for l in &mut self.lamps {
            let v = l.control.get();
            let on = l.at.map_or(v != 0.0, |at| v == at);
            if l.lit != Some(on) {
                l.lit = Some(on);
                change.push((l.code, on));
            }
        }
        for (code, on) in change {
            // Several functions may share a light: any of them keeps it on.
            let on = on || self.lamps.iter().any(|l| l.code == code && l.lit == Some(true));
            self.light(code, on);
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

    fn known(&mut self, group: &str, item: &str) -> Option<Arc<Control>> {
        let c = self.control(group, item);
        if c.is_none() && self.warned.insert(format!("{group},{item}")) {
            self.log.push(LogLine { level: Level::Warning, text: format!("Unknown control ({group}, {item}) in the mapping") });
        }
        c
    }

    /// A message from the device: a short MIDI message, or sysex.
    pub fn receive(&mut self, data: &[u8]) {
        let Some(&status) = data.first() else { return };
        if status == 0xF8 || status < 0x80 {
            return;
        }
        if status == 0xF0 {
            self.receive_sysex(data);
        } else {
            let control = data.get(1).copied().unwrap_or(0);
            let value = data.get(2).copied().unwrap_or(0);
            self.receive_routed(status, control, value);
        }
        self.collect();
    }

    /// An input report from a HID device: to the scripts' `incomingData`.
    pub fn receive_report(&mut self, data: &[u8]) {
        if data.is_empty() || data == self.last_report.as_slice() {
            return;
        }
        self.last_report = data.to_vec();
        if let Some(s) = &self.script {
            s.incoming(data);
        }
        self.collect();
    }

    fn receive_sysex(&mut self, data: &[u8]) {
        let key = midi_key(data[0], 0xFF);
        let scripted = self.inputs.get(&key).is_some_and(|l| l.iter().any(|&i| self.mapping.inputs[i].options & opt::SCRIPT != 0));
        if scripted {
            if let Some(s) = &self.script {
                s.incoming(data);
            }
        }
    }

    /// The user's functions first; what they leave goes to the mapping, under its own codes.
    fn receive_routed(&mut self, status: u8, control: u8, value: u8) {
        if self.user.is_empty() || !matches!(status & 0xF0, 0x80 | 0x90 | 0xB0) {
            return self.receive_short(status, control, value);
        }
        // Note off is a note on with 0.
        let off = status & 0xF0 == 0x80;
        let code = learn::code(if off { status | 0x10 } else { status }, control);
        for c in self.user.to_mapping(code) {
            self.receive_short((c >> 8) as u8 & if off { 0xEF } else { 0xFF }, c as u8, value);
        }
        // After the mapping: of two pad modes on one button, the one added here is shown.
        self.receive_assigned(code, if off { 0 } else { value });
    }

    fn receive_short(&mut self, status: u8, control: u8, value: u8) {
        let key = midi_key(status, control);
        let list = self.inputs.get(&key).cloned().unwrap_or_default();
        for i in list {
            self.process(i, status, control, value);
        }
        if let Some(s) = &self.script {
            if s.st.borrow().handlers.contains(&key) {
                s.handle(key, status & 0x0F, control, value, status);
            }
        }
    }

    fn process(&mut self, i: usize, status: u8, control: u8, value: u8) {
        let channel = status & 0x0F;
        let mut op = if status & 0xF0 == 0xF0 { status } else { status & 0xF0 };
        let m = &self.mapping.inputs[i];
        let options = m.options;
        if options & opt::SCRIPT != 0 {
            if let Some(s) = &self.script {
                s.binding(&m.item, channel, control, value, status, &m.group);
            }
            return;
        }
        let (group, item) = (m.group.clone(), m.item.clone());
        let Some(c) = self.known(&group, &item) else { return };
        let c = crate::instead(&self.reg, &c).unwrap_or(c);
        let mut new = f64::from(value);
        let is14 = options & (opt::FOURTEEN_MSB | opt::FOURTEEN_LSB) != 0;
        if !is14 && !self.fourteen.is_empty() {
            self.fourteen.clear();
        }
        if is14 {
            let pos = self.fourteen.iter().position(|(j, _)| {
                let o = &self.mapping.inputs[*j];
                o.group == group && o.item == item
            });
            match pos {
                Some(p) => {
                    let (j, other) = self.fourteen.remove(p);
                    let other_opts = self.mapping.inputs[j].options;
                    if other_opts & options & (opt::FOURTEEN_MSB | opt::FOURTEEN_LSB) != 0 {
                        // Two MSBs or two LSBs: both dropped.
                        return;
                    }
                    let v = if options & opt::FOURTEEN_MSB != 0 {
                        (u32::from(value) << 7) | u32::from(other)
                    } else {
                        (u32::from(other) << 7) | u32::from(value)
                    };
                    new = (f64::from(v) / 128.0).min(127.0);
                }
                None => {
                    self.fourteen.push((i, value));
                    return;
                }
            }
        } else if op == 0xE0 {
            // Pitch bend: both data bytes are the value.
            let v = (u32::from(value) << 7) | u32::from(control);
            new = (f64::from(v) / 128.0).min(127.0);
        } else {
            let prev = c.behavior.value_to_midi(c.get());
            new = compute_value(options, prev, new);
        }
        if options & (opt::BUTTON | opt::SWITCH) != 0 {
            op = 0x90;
        }
        if options & opt::SOFT_TAKEOVER != 0 && soft::applies(&c) {
            let now = 100_000.0 + self.start.elapsed().as_secs_f64() * 1000.0;
            let st = self.soft.entry(c.id).or_default();
            if st.ignore(now, c.get_param(), c.behavior.midi_to_param(new)) {
                return;
            }
        }
        self.set_from_midi(&c, op, new);
    }

    /// Mixxx's `setValueFromMidi`: buttons react to presses and releases by their mode,
    /// everything else takes the value through its behaviour.
    fn set_from_midi(&mut self, c: &Control, op: u8, v: f64) {
        match c.behavior {
            Behavior::Button { mode, states } => {
                let pressed = !(op == 0x80 || v == 0.0);
                let now = Instant::now();
                let held = |p: &HashMap<ControlId, Instant>| p.get(&c.id).is_some_and(|t| now.duration_since(*t) < BUTTON_HOLD);
                match mode {
                    ButtonMode::PowerWindow if states == 2 => {
                        if pressed {
                            self.write(c, if c.get() != 0.0 { 0.0 } else { 1.0 });
                            self.pressed.insert(c.id, now);
                        } else if !held(&self.pressed) {
                            self.write(c, 0.0);
                        }
                    }
                    ButtonMode::Toggle | ButtonMode::LongPressLatching => {
                        if states > 1 {
                            let n = i64::from(states);
                            if pressed {
                                let next = (c.get() as i64 + 1).rem_euclid(n);
                                self.write(c, next as f64);
                                if mode == ButtonMode::LongPressLatching {
                                    self.pressed.insert(c.id, now);
                                }
                            } else if mode == ButtonMode::LongPressLatching && held(&self.pressed) && c.get() >= 1.0 {
                                let back = (c.get() as i64 - 1).rem_euclid(n);
                                self.write(c, back as f64);
                            }
                        }
                    }
                    _ => self.write(c, if pressed { 1.0 } else { 0.0 }),
                }
            }
            b => self.write(c, b.param_to_value(b.midi_to_param(v))),
        }
    }

    fn write(&self, c: &Control, v: f64) {
        self.reg.set(c, v);
        if let Some(s) = &self.surface {
            s.note(c, c.get());
        }
    }

    /// Timers, scratching, script callbacks and LEDs; call every millisecond or so.
    pub fn tick(&mut self) {
        if let Some(s) = &self.script {
            s.tick();
        }
        self.update_outputs(false);
        self.collect();
        self.update_lamps();
    }

    fn update_outputs(&mut self, all: bool) {
        for (i, out) in self.outputs.iter_mut() {
            let Some(o) = out else { continue };
            let seq = o.control.seq();
            if !all && seq == o.seq {
                continue;
            }
            o.seq = seq;
            let m = &self.mapping.outputs[*i];
            let v = o.control.get();
            let byte = if v >= m.min && v <= m.max { m.on } else { m.off };
            if i32::from(byte) == o.last || byte == 0xFF {
                continue;
            }
            o.last = i32::from(byte);
            self.sent.extend(redirect(&self.user, vec![m.status, m.midino, byte]));
        }
    }

    fn collect(&mut self) {
        if let Some(s) = &self.script {
            self.sent.extend(s.take_sent().into_iter().filter_map(|m| redirect(&self.user, m)));
            self.features.extend(s.take_features());
            self.log.extend(s.take_log());
        }
    }

    /// Run the scripts' `shutdown` (which usually turns the LEDs off).
    pub fn shutdown(&mut self) {
        if let Some(s) = &self.script {
            s.shutdown();
        }
        self.collect();
    }

    pub fn take_sent(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.sent)
    }

    pub fn take_features(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.features)
    }

    pub fn take_log(&mut self) -> Vec<LogLine> {
        std::mem::take(&mut self.log)
    }

    /// Run code in the mapping's script scope.
    pub fn run(&mut self, code: &str) -> Result<(), String> {
        let r = self.script.as_ref().map_or(Err("scripts are not running".into()), |s| s.run(code));
        self.collect();
        r
    }
}

/// A message the mapping sends, to where the user's MIDI setting has its control now.
fn redirect(user: &MidiSetting, mut m: Vec<u8>) -> Option<Vec<u8>> {
    if user.is_empty() || m.len() != 3 || !matches!(m[0] & 0xF0, 0x80 | 0x90 | 0xB0) {
        return Some(m);
    }
    let off = m[0] & 0xF0 == 0x80;
    let to = user.from_mapping(learn::code(if off { m[0] | 0x10 } else { m[0] }, m[1]))?;
    m[0] = (to >> 8) as u8 & if off { 0xEF } else { 0xFF };
    m[1] = to as u8;
    Some(m)
}

/// Mixxx's `MidiController::computeValue`: what an input option makes of a MIDI value, given
/// the control's current value as MIDI.
pub fn compute_value(options: u32, prev: f64, new: f64) -> f64 {
    let mut new = new;
    if options == 0 {
        return new;
    }
    if options & opt::INVERT != 0 {
        return 127.0 - new;
    }
    if options & (opt::ROT64 | opt::ROT64_INV) != 0 {
        let mut diff = new - 64.0;
        if diff == -1.0 || diff == 1.0 {
            diff /= 16.0;
        } else {
            diff += if diff > 0.0 { -1.0 } else { 1.0 };
        }
        let v = if options & opt::ROT64 != 0 { prev + diff } else { prev - diff };
        return v.clamp(0.0, 127.0);
    }
    if options & opt::ROT64_FAST != 0 {
        return (prev + (new - 64.0) * 1.5).clamp(0.0, 127.0);
    }
    if options & opt::DIFF != 0 {
        if new >= 64.0 {
            new -= 128.0;
        }
        new += prev;
    }
    if options & opt::SELECT_KNOB != 0 && new >= 64.0 {
        new -= 128.0;
    }
    if options & opt::BUTTON != 0 {
        new = if new != 0.0 { 1.0 } else { 0.0 };
    }
    if options & opt::SWITCH != 0 {
        new = 1.0;
    }
    if options & opt::SPREAD64 != 0 {
        new -= 64.0;
    }
    if options & opt::HERC_JOG != 0 {
        if new > 64.0 {
            new -= 128.0;
        }
        new += prev;
    }
    if options & opt::HERC_JOG_FAST != 0 {
        if new > 64.0 {
            new -= 128.0;
        }
        new = prev + new * 3.0;
    }
    new
}
