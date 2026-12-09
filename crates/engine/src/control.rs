//! The control registry: every piece of player state is a named control, `[group],item`, with
//! the names Mixxx uses (`[Channel1],play`, `[Master],crossfader`), so Mixxx's controller
//! mappings, the GUI and the audio engine all read and write the same values.
//!
//! A control holds an `f64` in an atomic, so any thread reads it without a lock. A write from
//! outside the engine (GUI, controller) also queues an event for the audio thread, so a button
//! pressed and released within one audio buffer is still seen as a press and a release.
//!
//! The value ⇄ parameter (0..1) and MIDI conversions follow Mixxx's control behaviours
//! (`src/control/controlbehavior.cpp`, GPL-2.0-or-later).

use crossbeam_queue::ArrayQueue;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, RwLock};

pub type ControlId = u32;

/// How a push button reacts to presses (Mixxx's `ControlPushButton::ButtonMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonMode {
    /// 1 while held, 0 when released.
    Push,
    /// Each press moves to the next state (`states` states).
    Toggle,
    /// Toggles on a short press; a long press acts while held.
    PowerWindow,
    /// Toggles on press; released too early (a tap) the toggle is reverted.
    LongPressLatching,
    /// Fires on press only.
    Trigger,
}

/// How a control's value maps to a 0..1 parameter and to MIDI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Behavior {
    /// The parameter is the value.
    Plain,
    /// Linear between `min` and `max`; `oob` lets the value leave that range (rate under sync).
    Pot { min: f64, max: f64, oob: bool },
    /// Linear, reversed.
    PotInv { min: f64, max: f64 },
    /// Logarithmic taper: the parameter is linear in dB down to `min_db`.
    Log { min: f64, max: f64, min_db: f64 },
    /// Audio taper: below `neutral` the parameter is linear in dB from `min_db` to 0 dB (value
    /// 1), above it from 0 dB to `max_db`.
    AudioTaper { min_db: f64, max_db: f64, neutral: f64 },
    /// A button with a mode and a number of states.
    Button { mode: ButtonMode, states: u8 },
    /// A relative control: MIDI values are passed through.
    Encoder,
}

pub fn db2ratio(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

pub fn ratio2db(r: f64) -> f64 {
    20.0 * r.log10()
}

impl Behavior {
    pub const BUTTON: Behavior = Behavior::Button { mode: ButtonMode::Push, states: 2 };
    pub const TOGGLE: Behavior = Behavior::Button { mode: ButtonMode::Toggle, states: 2 };

    pub fn pot(min: f64, max: f64) -> Self {
        Behavior::Pot { min, max, oob: false }
    }

    fn range(&self) -> Option<(f64, f64)> {
        match *self {
            Behavior::Pot { min, max, .. } | Behavior::PotInv { min, max } | Behavior::Log { min, max, .. } => Some((min, max)),
            Behavior::AudioTaper { max_db, .. } => Some((0.0, db2ratio(max_db))),
            _ => None,
        }
    }

    /// Clamp a value written to the control.
    pub fn filter(&self, v: f64) -> f64 {
        match (*self, self.range()) {
            (Behavior::Pot { oob: true, .. }, _) => v,
            (_, Some((lo, hi))) => v.clamp(lo, hi),
            _ => v,
        }
    }

    pub fn value_to_param(&self, v: f64) -> f64 {
        match *self {
            Behavior::Plain | Behavior::Button { .. } | Behavior::Encoder => v,
            Behavior::Pot { min, max, .. } => lin_param(v, min, max),
            Behavior::PotInv { min, max } => 1.0 - lin_param(v, min, max),
            Behavior::Log { min, max, min_db } => {
                if max == min {
                    return 0.0;
                }
                let off = db2ratio(min_db);
                let lin = lin_param(v, min, max);
                let db = ratio2db(lin + off * (1.0 - lin));
                1.0 - db / min_db
            }
            Behavior::AudioTaper { min_db, max_db, neutral } => {
                let off = db2ratio(min_db);
                if v <= 0.0 {
                    0.0
                } else if v < 1.0 {
                    if min_db != 0.0 {
                        -(ratio2db(v + off * (1.0 - v)) - min_db) / min_db * neutral
                    } else {
                        v * neutral
                    }
                } else if v == 1.0 {
                    neutral
                } else if v < db2ratio(max_db) {
                    ratio2db(v) / max_db * (1.0 - neutral) + neutral
                } else {
                    1.0
                }
            }
        }
    }

    pub fn param_to_value(&self, p: f64) -> f64 {
        match *self {
            Behavior::Plain | Behavior::Button { .. } | Behavior::Encoder => p,
            Behavior::Pot { min, max, .. } => min + p * (max - min),
            Behavior::PotInv { min, max } => min + (1.0 - p) * (max - min),
            Behavior::Log { min, max, min_db } => {
                let off = db2ratio(min_db);
                let db = (1.0 - p) * min_db;
                let lin = (db2ratio(db) - off) / (1.0 - off);
                min + lin * (max - min)
            }
            Behavior::AudioTaper { min_db, max_db, neutral } => {
                let off = db2ratio(min_db);
                if p <= 0.0 {
                    0.0
                } else if p < neutral {
                    if min_db != 0.0 {
                        let db = p * min_db / -neutral + min_db;
                        (db2ratio(db) - off) / (1.0 - off)
                    } else {
                        p / neutral
                    }
                } else if p == neutral {
                    1.0
                } else if p < 1.0 {
                    db2ratio((p - neutral) * max_db / (1.0 - neutral))
                } else {
                    db2ratio(max_db)
                }
            }
        }
    }

    /// A 7-bit MIDI value (0..127) as a parameter. Knobs put their centre (64) exactly at 0.5.
    pub fn midi_to_param(&self, m: f64) -> f64 {
        match *self {
            Behavior::Plain | Behavior::Button { .. } => m / 127.0,
            Behavior::Encoder => m,
            Behavior::AudioTaper { neutral, .. } if neutral != 0.0 && neutral != 1.0 => {
                let corr = (neutral * 127.0).ceil() - neutral * 127.0;
                if (m - corr) / 127.0 < neutral {
                    m / (127.0 + corr / neutral)
                } else {
                    (m - corr / neutral) / (127.0 - corr / neutral)
                }
            }
            Behavior::AudioTaper { .. } => m / 127.0,
            _ => {
                if m > 64.0 {
                    (m - 1.0) / 126.0
                } else {
                    m / 128.0
                }
            }
        }
    }

    /// The value as a 7-bit MIDI value, for outputs and soft takeover.
    pub fn value_to_midi(&self, v: f64) -> f64 {
        let p = self.value_to_param(v);
        match *self {
            Behavior::Plain | Behavior::Button { .. } => p * 127.0,
            Behavior::Encoder => v,
            Behavior::AudioTaper { neutral, .. } if neutral != 0.0 && neutral != 1.0 => {
                let corr = (neutral * 127.0).ceil() - neutral * 127.0;
                if p < neutral {
                    p * 127.0 + corr * p / neutral
                } else {
                    p * 127.0 + corr * (1.0 - p) / neutral
                }
            }
            Behavior::AudioTaper { .. } => p * 127.0,
            _ => {
                if p > 0.5 {
                    p * 126.0 + 1.0
                } else {
                    p * 128.0
                }
            }
        }
    }
}

fn lin_param(v: f64, min: f64, max: f64) -> f64 {
    if max == min {
        return 0.0;
    }
    (v.clamp(min.min(max), max.max(min)) - min) / (max - min)
}

/// `[group],item`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConfigKey {
    pub group: String,
    pub item: String,
}

impl ConfigKey {
    pub fn new(group: impl Into<String>, item: impl Into<String>) -> Self {
        ConfigKey { group: group.into(), item: item.into() }
    }
}

impl std::fmt::Display for ConfigKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{},{}", self.group, self.item)
    }
}

pub struct Control {
    pub key: ConfigKey,
    pub id: ControlId,
    pub behavior: Behavior,
    pub default: f64,
    bits: AtomicU64,
    /// Bumped on every change: readers that poll (controller connections, the GUI) compare it.
    seq: AtomicU64,
    /// Writes from outside the engine are queued for the audio thread.
    engine_event: bool,
}

impl Control {
    #[inline]
    pub fn get(&self) -> f64 {
        f64::from_bits(self.bits.load(Relaxed))
    }

    #[inline]
    pub fn get_bool(&self) -> bool {
        self.get() != 0.0
    }

    /// Change counter: different from a previous read means the value was written since.
    #[inline]
    pub fn seq(&self) -> u64 {
        self.seq.load(Relaxed)
    }

    /// Store a value without telling the engine: for values the engine itself publishes
    /// (position, meters) and for the engine's own corrections.
    #[inline]
    pub fn publish(&self, v: f64) {
        let old = self.bits.swap(v.to_bits(), Relaxed);
        if old != v.to_bits() {
            self.seq.fetch_add(1, Relaxed);
        }
    }

    pub fn get_param(&self) -> f64 {
        self.behavior.value_to_param(self.get())
    }
}

/// Upper bound of queued control events between two audio buffers.
const EVENT_QUEUE: usize = 4096;

pub struct Registry {
    controls: RwLock<Vec<Arc<Control>>>,
    by_key: RwLock<HashMap<ConfigKey, ControlId>>,
    aliases: RwLock<HashMap<ConfigKey, ConfigKey>>,
    events: ArrayQueue<(ControlId, f64)>,
}

impl Default for Registry {
    fn default() -> Self {
        Registry {
            controls: RwLock::new(Vec::new()),
            by_key: RwLock::new(HashMap::new()),
            aliases: RwLock::new(HashMap::new()),
            events: ArrayQueue::new(EVENT_QUEUE),
        }
    }
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a control (or return the existing one with that key).
    pub fn add(&self, group: &str, item: &str, behavior: Behavior, default: f64, engine_event: bool) -> Arc<Control> {
        let key = ConfigKey::new(group, item);
        if let Some(c) = self.get(&key) {
            return c;
        }
        let mut controls = self.controls.write().unwrap();
        let id = controls.len() as ControlId;
        let c = Arc::new(Control {
            key: key.clone(),
            id,
            behavior,
            default,
            bits: AtomicU64::new(default.to_bits()),
            seq: AtomicU64::new(0),
            engine_event,
        });
        controls.push(c.clone());
        self.by_key.write().unwrap().insert(key, id);
        c
    }

    /// Make `alias` another name for `target` (old Mixxx names, such as `[Master]` for `[Main]`).
    pub fn alias(&self, alias: ConfigKey, target: ConfigKey) {
        self.aliases.write().unwrap().insert(alias, target);
    }

    fn resolve(&self, key: &ConfigKey) -> Option<ControlId> {
        let by_key = self.by_key.read().unwrap();
        if let Some(id) = by_key.get(key) {
            return Some(*id);
        }
        let aliases = self.aliases.read().unwrap();
        aliases.get(key).and_then(|t| by_key.get(t)).copied()
    }

    pub fn get(&self, key: &ConfigKey) -> Option<Arc<Control>> {
        let id = self.resolve(key)?;
        self.by_id(id)
    }

    pub fn find(&self, group: &str, item: &str) -> Option<Arc<Control>> {
        self.get(&ConfigKey::new(group, item))
    }

    pub fn by_id(&self, id: ControlId) -> Option<Arc<Control>> {
        self.controls.read().unwrap().get(id as usize).cloned()
    }

    pub fn len(&self) -> usize {
        self.controls.read().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every control's key, sorted.
    pub fn keys(&self) -> Vec<ConfigKey> {
        let mut v: Vec<_> = self.by_key.read().unwrap().keys().cloned().collect();
        v.sort();
        v
    }

    /// Write a value as the GUI or a controller does: clamped by the behaviour, then handed to
    /// the engine.
    pub fn set(&self, c: &Control, v: f64) {
        let v = c.behavior.filter(v);
        c.bits.store(v.to_bits(), Relaxed);
        c.seq.fetch_add(1, Relaxed);
        if c.engine_event {
            // A full queue means the audio thread is not running: the value is still stored.
            let _ = self.events.push((c.id, v));
        }
    }

    pub fn set_param(&self, c: &Control, p: f64) {
        self.set(c, c.behavior.param_to_value(p));
    }

    /// Set by name; unknown names are ignored and reported as `false`.
    pub fn set_value(&self, group: &str, item: &str, v: f64) -> bool {
        match self.find(group, item) {
            Some(c) => {
                self.set(&c, v);
                true
            }
            None => false,
        }
    }

    pub fn value(&self, group: &str, item: &str) -> Option<f64> {
        self.find(group, item).map(|c| c.get())
    }

    /// Back to the default value (`engine.reset`).
    pub fn reset(&self, c: &Control) {
        self.set(c, c.default);
    }

    /// The events written since the last call (audio thread).
    #[inline]
    pub(crate) fn pop_event(&self) -> Option<(ControlId, f64)> {
        self.events.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn pot_round_trip() {
        let b = Behavior::pot(-1.0, 1.0);
        assert!(close(b.value_to_param(0.0), 0.5));
        assert!(close(b.param_to_value(0.25), -0.5));
        // MIDI centre is exactly the middle.
        assert!(close(b.param_to_value(b.midi_to_param(64.0)), 0.0));
        assert!(close(b.param_to_value(b.midi_to_param(127.0)), 1.0));
        assert!(close(b.param_to_value(b.midi_to_param(0.0)), -1.0));
    }

    #[test]
    fn audio_taper_neutral() {
        // [ChannelN],pregain: -12..+12 dB, unity at the knob's centre.
        let b = Behavior::AudioTaper { min_db: -12.0, max_db: 12.0, neutral: 0.5 };
        assert!(close(b.param_to_value(0.5), 1.0));
        assert!(close(b.param_to_value(1.0), db2ratio(12.0)));
        assert!(close(b.param_to_value(0.0), 0.0));
        for p in [0.1, 0.3, 0.7, 0.9] {
            assert!(close(b.value_to_param(b.param_to_value(p)), p), "p={p}");
        }
        // MIDI 64 lands on unity.
        assert!(close(b.param_to_value(b.midi_to_param(64.0)), 1.0));
        // [ChannelN],volume: -20..0 dB with unity at the top.
        let v = Behavior::AudioTaper { min_db: -20.0, max_db: 0.0, neutral: 1.0 };
        assert!(close(v.param_to_value(1.0), 1.0));
        assert!(close(v.param_to_value(v.midi_to_param(127.0)), 1.0));
    }

    #[test]
    fn log_round_trip() {
        let b = Behavior::Log { min: 0.0, max: 4.0, min_db: -40.0 };
        for p in [0.0, 0.2, 0.5, 0.8, 1.0] {
            assert!(close(b.value_to_param(b.param_to_value(p)), p), "p={p}");
        }
    }

    #[test]
    fn registry_set_queues_events() {
        let r = Registry::new();
        let play = r.add("[Channel1]", "play", Behavior::TOGGLE, 0.0, true);
        let vu = r.add("[Channel1]", "vu_meter", Behavior::Plain, 0.0, false);
        r.set(&play, 1.0);
        r.set(&play, 0.0);
        r.set(&vu, 0.5);
        assert_eq!(r.pop_event(), Some((play.id, 1.0)));
        assert_eq!(r.pop_event(), Some((play.id, 0.0)));
        assert_eq!(r.pop_event(), None);
        r.alias(ConfigKey::new("[Master]", "x"), ConfigKey::new("[Channel1]", "play"));
        assert_eq!(r.find("[Master]", "x").unwrap().id, play.id);
    }
}
