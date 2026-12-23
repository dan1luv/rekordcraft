//! One open MIDI controller running a mapping, without the device: messages go in with
//! [`Session::receive`], bytes for the device come out of [`Session::take_sent`]. Input
//! handling follows Mixxx's `MidiController` and the control behaviours' `setValueFromMidi`
//! (GPL-2.0-or-later).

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

pub struct Session {
    pub mapping: Mapping,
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
            self.receive_short(status, control, value);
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
        let c = crate::stem_iso(&self.reg, &c).unwrap_or(c);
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
            self.sent.push(vec![m.status, m.midino, byte]);
            o.last = i32::from(byte);
        }
    }

    fn collect(&mut self) {
        if let Some(s) = &self.script {
            self.sent.extend(s.take_sent());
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
