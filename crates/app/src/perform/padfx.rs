//! PAD FX1 / PAD FX2, as rekordbox's: sixteen pads per bank and deck, each an effect that is on
//! while the pad is held. The effects, their groups, parameters and defaults are rekordbox's
//! (`PadFxView`, `PadFxSettings.xml`); the gear below the pads turns their edit mode on, where
//! every pad gets another effect, beat or value ([`App::padfx_edit`]).
//!
//! How they sound is rekordcraft's own: an effect runs on the deck's PAD FX unit in the engine
//! (`fx::PAD_UNITS`), in one of its three slots, as an effect of BEAT FX's single mode beside
//! them, or as a SOUND COLOR FX, so FX1, FX2 and the channel's CFX stay as they are. Pads held
//! together sound together; of two with the same effect the last one does.
//!
//! Release FX (the pads marked R) turn the other pads off and end the sound: V.BRAKE and BACKSPIN
//! slow it to a stop, ECHO fades the deck out over a beat and lets the echo ring on. The sound
//! comes back when the pad is let go or, with HOLD ON, pressed again.

use super::{chevron_down, e, flat, Look, PadMode, PAD_BG};
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use rekordcraft_engine::deck::{DeckControls, BEAT_SIZES};
use rekordcraft_engine::{cfx, fx, single};
use serde::{Deserialize, Serialize};

/// What an effect without settings of its own does (ACTIVE CENSOR, the units' release FX).
#[derive(Clone, Copy)]
pub enum Act {
    /// An effect of the engine with its parameters, by name, from 0 to 1.
    Fx { effect: &'static str, params: &'static [(&'static str, f64)] },
    /// The deck plays backwards with slip on (Mixxx's censor, `reverseroll`).
    Reverse,
}

#[derive(Clone, Copy)]
pub struct Pad {
    pub name: &'static str,
    /// The number on the right: a beat (as 1/16 … 16).
    pub beat: Option<f64>,
    pub release: bool,
    pub act: Act,
}

// rekordbox's pad colours (`colorTableIndex`), as drawn.
const CYAN: Color32 = Color32::from_rgb(0x52, 0xd2, 0xf0); // 9
const TEAL: Color32 = Color32::from_rgb(0x38, 0x9e, 0x90); // 14
const BLUE: Color32 = Color32::from_rgb(0x3b, 0x55, 0xe6); // 1
const SKY: Color32 = Color32::from_rgb(0x5a, 0xa8, 0xf0); // 5
const GREEN: Color32 = Color32::from_rgb(0x5c, 0xd0, 0x48); // 22
const PURPLE: Color32 = Color32::from_rgb(0xa4, 0x3c, 0xe2); // 56

/// rekordbox's menu of pad colours, 4 × 4, row by row.
pub(crate) const PAD_COLORS: [Color32; 16] = [
    Color32::from_rgb(0xde, 0x44, 0xcf),
    PURPLE,
    Color32::from_rgb(0xaa, 0x72, 0xff),
    Color32::from_rgb(0x64, 0x73, 0xff),
    BLUE,
    SKY,
    CYAN,
    TEAL,
    Color32::from_rgb(0x10, 0xb1, 0x76),
    GREEN,
    Color32::from_rgb(0xa5, 0xe1, 0x16),
    Color32::from_rgb(0xb4, 0xbe, 0x04),
    Color32::from_rgb(0xc3, 0xaf, 0x04),
    Color32::from_rgb(0xe0, 0x64, 0x1b),
    Color32::from_rgb(0xe6, 0x28, 0x28),
    Color32::from_rgb(0xff, 0x12, 0x7b),
];

const fn fx(name: &'static str, beat: Option<f64>, effect: &'static str, params: &'static [(&'static str, f64)]) -> Pad {
    Pad { name, beat, release: false, act: Act::Fx { effect, params } }
}

const fn release(name: &'static str, beat: f64, effect: &'static str, params: &'static [(&'static str, f64)]) -> Pad {
    Pad { name, beat: Some(beat), release: true, act: Act::Fx { effect, params } }
}

/// What the edit mode sets on a pad beside its effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Beat,
    /// REVERB's room size, from 1.
    Room,
    /// ROBOT's pitch and the SOUND COLOR FX with a left and a right side.
    Side,
    /// HPF's and LPF's knob, which have one side.
    Amount,
    Level,
    Hold,
}

impl Field {
    /// The values its menu offers and the ones that can be typed.
    fn range(self) -> (i32, i32, usize) {
        match self {
            Field::Room => (1, 100, 10),
            Field::Side => (-100, 100, 20),
            _ => (0, 100, 10),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Beat,
    Color,
    Scene,
    Release,
}

/// The groups in the effect menu's order.
pub(crate) const GROUPS: [(Group, &str); 4] = [(Group::Beat, "BEAT FX"), (Group::Color, "SOUND COLOR FX"), (Group::Scene, "SCENE FX"), (Group::Release, "RELEASE FX")];

/// How an effect of the pads runs in the engine; the numbers are its parameters.
#[derive(Clone, Copy)]
enum Run {
    /// In a slot of the PAD FX unit; LEVEL/DEPTH goes to the parameters of the second list, and
    /// REVERB's room size to its decay.
    Slot(&'static str, &'static [(&'static str, f64)], &'static [&'static str]),
    /// As an effect of BEAT FX's single mode, with its two knobs.
    Single(&'static str, [f64; 2]),
    /// As a SOUND COLOR FX: the knob goes this way with the value.
    Color(&'static str, f64),
    /// The deck's own loop roll.
    Loop,
}

/// An effect a pad can have.
pub struct Info {
    /// Its name in the settings: rekordbox's, with the group where two share it.
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    pub color: Color32,
    fields: [Option<Field>; 2],
    /// The beat it starts on.
    beat: f64,
    run: Run,
}

const fn beat_fx(name: &'static str, color: Color32, beat: f64, run: Run) -> Info {
    Info { id: name, name, group: Group::Beat, color, fields: [Some(Field::Beat), Some(Field::Level)], beat, run }
}

const fn color_fx(id: &'static str, name: &'static str, color: Color32, field: Field, run: Run) -> Info {
    Info { id, name, group: Group::Color, color, fields: [Some(field), None], beat: 1.0, run }
}

const fn scene_fx(id: &'static str, name: &'static str, color: Color32) -> Info {
    Info { id, name, group: Group::Scene, color, fields: [Some(Field::Level), None], beat: 1.0, run: Run::Single(name, [0.5, 0.5]) }
}

const fn release_fx(id: &'static str, name: &'static str, beat: f64, run: Run) -> Info {
    Info { id, name, group: Group::Release, color: BLUE, fields: [Some(Field::Beat), Some(Field::Hold)], beat, run }
}

// The engine's nearest effect stands in where rekordcraft has no exact one: FILTER LFO is the
// phaser, BACKSPIN the brake.
const BRAKE: Run = Run::Slot("Vinyl Brake", &[("Mix", 1.0)], &[]);

/// rekordbox's PAD FX in the order of its menus.
pub static FXS: [Info; 39] = [
    beat_fx("DELAY", SKY, 1.0, Run::Slot("Echo", &[("Feedback", 0.0)], &["Send"])),
    beat_fx("ECHO", SKY, 1.0, Run::Slot("Echo", &[("Feedback", 0.5)], &["Send"])),
    beat_fx("SPIRAL", GREEN, 1.0, Run::Single("SPIRAL", [0.4, 0.5])),
    Info { fields: [Some(Field::Room), Some(Field::Level)], ..beat_fx("REVERB", GREEN, 1.0, Run::Slot("Reverb", &[("Damping", 0.5)], &["Send"])) },
    beat_fx("TRANS", CYAN, 1.0, Run::Slot("Tremolo", &[("Shape", 0.0)], &["Depth"])),
    beat_fx("FILTER LFO", TEAL, 4.0, Run::Slot("Phaser", &[("Range", 0.8), ("Feedback", 0.6), ("Stages", 0.4), ("Stereo", 0.0)], &["Mix"])),
    beat_fx("FLANGER", TEAL, 4.0, Run::Slot("Flanger", &[("Manual", 0.5), ("Regeneration", 0.5)], &["Depth", "Mix"])),
    beat_fx("PHASER", TEAL, 4.0, Run::Single("PHASER", [0.5, 0.5])),
    Info { fields: [Some(Field::Side), Some(Field::Level)], ..beat_fx("ROBOT", PURPLE, 1.0, Run::Single("ROBOT", [0.5, 1.0])) },
    beat_fx("SLIP ROLL", CYAN, 1.0, Run::Single("SLIP ROLL", [1.0, 0.5])),
    beat_fx("ROLL", CYAN, 1.0, Run::Slot("Roll", &[], &["Mix"])),
    beat_fx("REV ROLL", CYAN, 1.0, Run::Single("REV ROLL", [1.0, 0.5])),
    beat_fx("MT DELAY", SKY, 1.0, Run::Slot("Echo", &[("Feedback", 0.4), ("Ping Pong", 0.5)], &["Send"])),
    beat_fx("UP ECHO", SKY, 1.0, Run::Single("PITCH ECHO", [0.6, 0.6])),
    beat_fx("DOWN ECHO", SKY, 1.0, Run::Single("PITCH ECHO", [0.6, 0.4])),
    beat_fx("REV DELAY", SKY, 1.0, Run::Single("REV DELAY", [0.5, 0.5])),
    beat_fx("PAN", PURPLE, 1.0, Run::Slot("Autopan", &[("Smoothing", 0.5)], &["Width"])),
    Info { fields: [Some(Field::Beat), None], ..beat_fx("SLIP LOOP", CYAN, 1.0, Run::Loop) },
    color_fx("CRUSH", "CRUSH", PURPLE, Field::Side, Run::Color("CRUSH", 1.0)),
    color_fx("SPACE", "SPACE", GREEN, Field::Side, Run::Color("SPACE", 1.0)),
    color_fx("DUB ECHO", "DUB ECHO", SKY, Field::Side, Run::Color("DUB ECHO", 1.0)),
    color_fx("PITCH", "PITCH", PURPLE, Field::Side, Run::Color("PITCH", 1.0)),
    color_fx("HPF", "HPF", TEAL, Field::Amount, Run::Color("FILTER", 1.0)),
    color_fx("LPF", "LPF", TEAL, Field::Amount, Run::Color("FILTER", -1.0)),
    color_fx("SWEEP", "SWEEP", TEAL, Field::Side, Run::Color("SWEEP", 1.0)),
    color_fx("NOISE CFX", "NOISE", PURPLE, Field::Side, Run::Color("NOISE", 1.0)),
    color_fx("GATE COMP", "GATE COMP", CYAN, Field::Side, Run::Color("GATE COMP", 1.0)),
    scene_fx("BPF ECHO", "BPF ECHO", SKY),
    scene_fx("NOISE SCENE", "NOISE", PURPLE),
    scene_fx("SPIRAL UP", "SPIRAL UP", GREEN),
    scene_fx("REVERB UP", "REVERB UP", GREEN),
    scene_fx("HPF ECHO", "HPF ECHO", SKY),
    scene_fx("LPF ECHO", "LPF ECHO", SKY),
    scene_fx("CRUSH ECHO", "CRUSH ECHO", SKY),
    scene_fx("SPIRAL DOWN", "SPIRAL DOWN", GREEN),
    scene_fx("REVERB DOWN", "REVERB DOWN", GREEN),
    release_fx("V.BRAKE", "V.BRAKE", 0.75, BRAKE),
    release_fx("ECHO RELEASE", "ECHO", 0.5, Run::Slot("Echo", &[("Feedback", 0.6), ("Send", 1.0)], &[])),
    release_fx("BACKSPIN", "BACKSPIN", 1.0, BRAKE),
];

/// An effect's colour on the pads: the one chosen in Preferences › View › Color, or its own.
pub(crate) fn color_of(info: &Info, chosen: &std::collections::BTreeMap<String, u8>) -> Color32 {
    chosen.get(info.id).and_then(|n| PAD_COLORS.get(usize::from(*n).wrapping_sub(1))).copied().unwrap_or(info.color)
}

impl App {
    pub(super) fn padfx_color(&self, info: &Info) -> Color32 {
        color_of(info, &self.prefs.settings.padfx_colors)
    }

    /// Hands Preferences › View's choices to what draws waveforms and cues.
    pub(crate) fn sync_look(&self) {
        let s = &self.prefs.settings;
        crate::waveform::set_look(crate::waveform::Look { hot_cue: s.hot_cue_color, half: s.half_wave, phrase_names: s.phrase_names });
    }
}

/// A pad's effect and what is set on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PadSet {
    /// [`Info::id`].
    pub fx: String,
    pub beat: f64,
    /// The room size, the pitch or the colour knob.
    pub value: i32,
    pub level: i32,
    /// A release FX stays on until the next press.
    pub hold: bool,
}

impl PadSet {
    /// Effect `fx` as rekordbox puts it on a pad.
    fn new(fx: &Info) -> Self {
        PadSet { fx: fx.id.into(), beat: fx.beat, value: if fx.id == "ROBOT" { 0 } else { 50 }, level: 50, hold: false }
    }

    pub fn info(&self) -> &'static Info {
        FXS.iter().find(|f| f.id == self.fx).unwrap_or(&FXS[1])
    }

    fn label(&self, f: Field) -> String {
        match f {
            Field::Beat => beat_label(self.beat),
            Field::Room | Field::Side | Field::Amount => self.value.to_string(),
            Field::Level => self.level.to_string(),
            Field::Hold => if self.hold { "ON" } else { "OFF" }.into(),
        }
    }
}

/// The number on a pad's right: rekordbox shows the first setting.
pub fn set_label(p: &PadSet) -> String {
    p.info().fields[0].map_or(String::new(), |f| p.label(f))
}

/// The pads as rekordbox sets them up: the effect, its beat, and its level or value.
type Preset = (&'static str, f64, i32);
const PAD_FX1: [Preset; 16] = [
    ("ROLL", 0.5, 50),
    ("SWEEP", 1.0, 80),
    ("FLANGER", 16.0, 70),
    ("V.BRAKE", 0.75, 50),
    ("ECHO", 0.25, 30),
    ("ECHO", 0.5, 30),
    ("REVERB", 1.0, 30),
    ("ECHO RELEASE", 0.5, 50),
    ("TRANS", 0.5, 50),
    ("CRUSH", 1.0, 40),
    ("FILTER LFO", 4.0, 100),
    ("BACKSPIN", 4.0, 50),
    ("MT DELAY", 0.125, 30),
    ("DUB ECHO", 1.0, 30),
    ("SPACE", 1.0, 30),
    ("ECHO RELEASE", 1.0, 50),
];
/// PAD FX2: four pads each, from 1/16 to 1/2 beat.
const PAD_FX2: [&str; 4] = ["SLIP LOOP", "REV ROLL", "TRANS", "MT DELAY"];

fn preset(bank: u8, k: usize) -> PadSet {
    let (id, beat, n) = if bank == 2 { (PAD_FX2[k / 4 % 4], [0.0625, 0.125, 0.25, 0.5][k % 4], 50) } else { PAD_FX1[k % 16] };
    let fx = FXS.iter().find(|f| f.id == id).unwrap_or(&FXS[1]);
    let (value, level) = if fx.group == Group::Color { (n, 50) } else { (50, n) };
    PadSet { beat, value, level, ..PadSet::new(fx) }
}

/// Where a changed pad is kept in the settings.
fn key(i: usize, bank: u8, k: usize) -> u8 {
    (i * 32 + usize::from(bank == 2) * 16 + k) as u8
}

/// The beats rekordbox's menu has.
const BEATS: [f64; 11] = [1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0, 1.0 / 2.0, 3.0 / 4.0, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];

/// The ones an effect can keep here: the units' slots go up to 16.
fn beats_of(f: &Info) -> impl Iterator<Item = f64> {
    let all = !matches!(f.run, Run::Slot(..));
    let rolls = matches!(f.run, Run::Loop);
    BEATS.into_iter().filter(move |b| (all || *b < 32.0) && (!rolls || BEAT_SIZES.contains(b)))
}

/// Which part of the engine a pad's effect took.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Place {
    Slot(usize),
    Single,
    Color,
    /// An index into `BEAT_SIZES`.
    Loop(usize),
}

/// A pad that is on.
struct On {
    bank: u8,
    k: usize,
    place: Place,
    set: PadSet,
}

/// A deck's PAD FX between frames.
#[derive(Default)]
pub struct PadFx {
    /// The edit mode is on.
    pub edit: bool,
    /// Oldest first.
    on: Vec<On>,
}

impl PadFx {
    pub fn lit(&self, bank: u8, k: usize) -> bool {
        self.on.iter().any(|o| (o.bank, o.k) == (bank, k))
    }
}

/// Start effect `id` with its beat in a free slot of deck `i`, beside the pads'; with none free,
/// in place of what runs at `was`.
pub(super) fn start_beside(i: usize, c: &DeckControls, id: &str, beat: f64, was: Option<Place>) -> Place {
    let fx = FXS.iter().find(|f| f.id == id).expect("one of the pads' effects");
    let free = e().fx.units[fx::UNITS + i].slots.iter().position(|s| !s.enabled.get_bool());
    let place = free.map(Place::Slot).or(was).unwrap_or(Place::Slot(0));
    start(i, c, &PadSet { beat, ..PadSet::new(fx) }, place);
    place
}

/// Take what runs at `place` on deck `i` off.
pub(super) fn stop(i: usize, c: &DeckControls, place: Place) {
    let unit = &e().fx.units[fx::UNITS + i];
    match place {
        Place::Slot(s) => {
            e().set(&unit.slots[s].enabled, 0.0);
            e().set(&unit.release, 0.0);
        }
        Place::Single => e().set(&unit.pad.as_ref().expect("a PAD FX unit").on, 0.0),
        Place::Color => e().set(&e().cfx.pads[i].enabled, 0.0),
        Place::Loop(j) => super::press(&c.p.rolls[j], false),
    }
}

/// Start `p` at `place`.
fn start(i: usize, c: &DeckControls, p: &PadSet, place: Place) {
    let unit = &e().fx.units[fx::UNITS + i];
    let level = f64::from(p.level) / 100.0;
    match (p.info().run, place) {
        (Run::Slot(effect, params, to_level), Place::Slot(s)) => {
            // ROLL is all roll from the middle on, as the mixers' LEVEL/DEPTH.
            let level = if effect == "Roll" { (level * 2.0).min(1.0) } else { level };
            let room = (effect == "Reverb").then_some(("Decay", f64::from(p.value) / 100.0));
            let all: Vec<(&str, f64)> = params.iter().copied().chain(to_level.iter().map(|n| (*n, level))).chain(room).collect();
            let release = p.info().group == Group::Release && effect == "Echo";
            load(i, s, effect, &all, Some(p.beat), release);
        }
        (Run::Single(name, knobs), Place::Single) => {
            let u = unit.pad.as_ref().expect("a PAD FX unit");
            let n = single::EFFECTS.iter().position(|m| m.name == name).unwrap_or(0);
            let level = if name.ends_with("ROLL") { (level * 2.0).min(1.0) } else { level };
            for (c, v) in u.knobs.iter().zip([level, knobs[0], knobs[1]]) {
                e().set(c, v);
            }
            e().set(&u.beat, if p.info().fields[0] == Some(Field::Side) { p.value.into() } else { p.beat });
            e().set(&u.effect, n as f64);
            e().set(&u.on, 1.0);
        }
        (Run::Color(name, side), Place::Color) => {
            let u = &e().cfx.pads[i];
            e().set(&u.kind, cfx::NAMES.iter().position(|n| *n == name).unwrap_or(0) as f64);
            e().set(&u.knob, 0.5 + side * f64::from(p.value) / 200.0);
            e().set(&u.enabled, 1.0);
        }
        (Run::Loop, Place::Loop(j)) => super::press(&c.p.rolls[j], true),
        _ => {}
    }
}

/// Put `effect` into slot `s` of deck `i`'s PAD FX unit and turn it on.
fn load(i: usize, s: usize, effect: &str, params: &[(&str, f64)], beat: Option<f64>, release: bool) {
    let unit = &e().fx.units[fx::UNITS + i];
    let slot = &unit.slots[s];
    let Some(n) = fx::EFFECTS.iter().position(|m| m.name == effect) else { return };
    let m = &fx::EFFECTS[n];
    // Every parameter at its default, then the pad's own; the beat on the effect's beat
    // parameter.
    for (k, pm) in m.params.iter().enumerate() {
        let v = params.iter().find(|(name, _)| *name == pm.name).map_or(pm.default, |(_, v)| *v);
        e().set(&slot.params[k], v);
    }
    if let (Some(b), Some(k)) = (beat, m.beat_param()) {
        let idx = fx::BEATS.iter().position(|x| (*x - b).abs() < 1e-9).unwrap_or(3);
        e().set(&slot.params[k], idx as f64 / (fx::BEATS.len() - 1) as f64);
    }
    for b in &slot.buttons {
        e().set(b, 0.0);
    }
    e().set(&unit.release, release as u8 as f64);
    e().set(&slot.loaded_effect, (n + 1) as f64);
    e().set(&slot.enabled, 1.0);
}

impl App {
    /// Bank 1 or 2's pad `k` of deck `i`.
    pub(crate) fn pad_set(&self, i: usize, bank: u8, k: usize) -> PadSet {
        self.prefs.perf_pad_fx.get(&key(i, bank, k)).cloned().unwrap_or_else(|| preset(bank, k))
    }

    fn change_pad_set(&mut self, i: usize, bank: u8, k: usize, to: PadSet) {
        if to == preset(bank, k) {
            self.prefs.perf_pad_fx.remove(&key(i, bank, k));
        } else {
            self.prefs.perf_pad_fx.insert(key(i, bank, k), to);
        }
        self.save_prefs();
    }

    pub(super) fn padfx_editing(&self, i: usize) -> bool {
        let d = &self.perf.decks[i];
        d.padfx.edit && d.pad_mode == PadMode::PadFx
    }

    /// Bank 1 or 2's pad `k` of deck `i` pressed or let go.
    pub(super) fn padfx_pad(&mut self, i: usize, bank: u8, k: usize, down: bool) {
        let lit = self.perf.decks[i].padfx.lit(bank, k);
        let p = self.pad_set(i, bank, k);
        let release = p.info().group == Group::Release;
        if release && p.hold {
            // HOLD ON: a press turns it on, the next one off.
            if !down {
                return;
            }
            if lit {
                return self.padfx_stop(i, |o| (o.bank, o.k) == (bank, k));
            }
        } else if !down {
            return self.padfx_stop(i, |o| (o.bank, o.k) == (bank, k));
        }
        if self.padfx_editing(i) || lit {
            return;
        }
        if release {
            self.padfx_stop(i, |_| true);
        }
        let unit = &e().fx.units[fx::UNITS + i];
        let on = &self.perf.decks[i].padfx.on;
        let place = match p.info().run {
            Run::Slot(..) => {
                // The slot of the same effect, else a free one, else the one taken first.
                let same = on.iter().find(|o| o.set.fx == p.fx).map(|o| o.place);
                let first = on.iter().map(|o| o.place).find(|p| matches!(p, Place::Slot(_)));
                let free = unit.slots.iter().position(|s| !s.enabled.get_bool()).map(Place::Slot);
                same.or(free).or(first).unwrap_or(Place::Slot(0))
            }
            Run::Single(..) => Place::Single,
            Run::Color(..) => Place::Color,
            Run::Loop => Place::Loop(BEAT_SIZES.iter().position(|s| (*s - p.beat).abs() < 1e-9).unwrap_or(5)),
        };
        let d = &mut self.perf.decks[i];
        start(i, d.player.controls(), &p, place);
        // Whatever ran there gave way; an earlier loop ends once the new one holds the deck.
        d.padfx.on.retain(|o| match (o.place, place) {
            (Place::Loop(a), Place::Loop(b)) => {
                if a != b {
                    stop(i, d.player.controls(), o.place);
                }
                false
            }
            (a, b) => a != b,
        });
        d.padfx.on.push(On { bank, k, place, set: p });
    }

    /// Turn the pads off that `which` picks.
    fn padfx_stop(&mut self, i: usize, which: impl Fn(&On) -> bool) {
        let d = &mut self.perf.decks[i];
        d.padfx.on.retain(|o| {
            let off = which(o);
            if off {
                stop(i, d.player.controls(), o.place);
            }
            !off
        });
    }

    /// Every pad effect of deck `i` off, on leaving PERFORMANCE or entering the edit mode.
    pub(super) fn padfx_off(&mut self, i: usize) {
        self.padfx_stop(i, |_| true);
    }

    /// The beat of bank `bank`'s held pads a step up or down, for as long as they are held.
    pub(super) fn padfx_beat(&mut self, i: usize, bank: u8, up: bool) {
        let d = &mut self.perf.decks[i];
        for o in d.padfx.on.iter_mut().filter(|o| o.bank == bank && o.set.info().fields[0] == Some(Field::Beat)) {
            let list: Vec<f64> = beats_of(o.set.info()).collect();
            let Some(at) = list.iter().position(|b| (*b - o.set.beat).abs() < 1e-9) else { continue };
            let to = if up { (at + 1).min(list.len() - 1) } else { at.saturating_sub(1) };
            if to == at {
                continue;
            }
            o.set.beat = list[to];
            let c = d.player.controls();
            match o.place {
                // Only the beat, or the effect would start anew.
                Place::Slot(s) => {
                    let slot = &e().fx.units[fx::UNITS + i].slots[s];
                    let beat = fx::effect(slot.loaded_effect.get()).and_then(|m| m.beat_param());
                    if let (Some(k), Some(n)) = (beat, fx::BEATS.iter().position(|b| *b == list[to])) {
                        e().set(&slot.params[k], n as f64 / (fx::BEATS.len() - 1) as f64);
                    }
                }
                Place::Loop(old) => {
                    if let Some(j) = BEAT_SIZES.iter().position(|b| *b == list[to]) {
                        o.place = Place::Loop(j);
                        start(i, c, &o.set, o.place);
                        stop(i, c, Place::Loop(old));
                    }
                }
                _ => start(i, c, &o.set, o.place),
            }
        }
    }

    /// A pad in the edit mode, in `b`: its effect, and one or two settings.
    pub(super) fn padfx_edit(&mut self, ui: &mut egui::Ui, i: usize, bank: u8, k: usize, b: Rect, ls: f32) {
        let p = self.pad_set(i, bank, k);
        let info = p.info();
        let id = ui.scope_id().with(("padfx-edit", i, bank, k));
        ui.painter().rect_filled(b, 1.5, PAD_BG);
        // The effect over its settings on the tall pads, before them in the list.
        let two = info.fields[1].is_some();
        let (fx_r, rest) = if b.height() > b.width() * 0.4 {
            b.split_top_bottom_at_fraction(0.5)
        } else {
            b.split_left_right_at_fraction(if two { 0.5 } else { 0.7 })
        };
        let field = |n: usize| if two { let (l, r) = rest.split_left_right_at_fraction(0.5); if n == 0 { l } else { r } } else { rest };
        let mut to = None;
        let color = self.padfx_color(info);
        let resp = edit_field(ui, fx_r, id, info.name, Some(color), ls).on_hover_text(info.name);
        egui::Popup::menu(&resp).show(|ui| {
            theme::rb_menu_style(ui);
            for (g, title) in GROUPS {
                ui.menu_button(title, |ui| {
                    theme::rb_menu_style(ui);
                    for f in FXS.iter().filter(|f| f.group == g) {
                        if theme::menu_tick(ui, f.id == info.id, true, f.name) {
                            to = Some(PadSet::new(f));
                            ui.close();
                        }
                    }
                });
            }
        });
        for (n, f) in info.fields.into_iter().flatten().enumerate() {
            let fid = id.with(f);
            let tip = match f {
                Field::Beat => "Beat",
                Field::Room => "Room size",
                Field::Side if info.id == "ROBOT" => "Pitch",
                Field::Side | Field::Amount => "Parameter",
                Field::Level => "LEVEL/DEPTH",
                Field::Hold => "HOLD ON: a click turns the effect on, the next one off. HOLD OFF: it is on while the pad is held",
            };
            let resp = edit_field(ui, field(n), fid, &p.label(f), None, ls).on_hover_text(tip);
            let typed = fid.with("typed");
            if resp.clicked() {
                ui.data_mut(|d| d.insert_temp(typed, p.label(f)));
            }
            egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                theme::rb_menu_style(ui);
                let mut set = p.clone();
                let mut chosen = false;
                match f {
                    Field::Beat => {
                        for beat in beats_of(info) {
                            if theme::menu_tick(ui, beat == p.beat, true, &beat_label(beat)) {
                                (set.beat, chosen) = (beat, true);
                            }
                        }
                    }
                    Field::Hold => {
                        for (hold, name) in [(true, "HOLD ON"), (false, "HOLD OFF")] {
                            if theme::menu_tick(ui, hold == p.hold, true, name) {
                                (set.hold, chosen) = (hold, true);
                            }
                        }
                    }
                    _ => {
                        let (lo, hi, step) = f.range();
                        let now = if f == Field::Level { p.level } else { p.value };
                        // Any number, typed; one out of range changes nothing.
                        let mut text = ui.data(|d| d.get_temp::<String>(typed)).unwrap_or_default();
                        let te = ui.add(egui::TextEdit::singleline(&mut text).id(typed).desired_width(48.0));
                        let enter = ui.input(|inp| inp.key_pressed(egui::Key::Enter));
                        ui.data_mut(|d| d.insert_temp(typed, text.clone()));
                        let mut pick = None;
                        if enter {
                            pick = Some(text.trim().parse().ok().filter(|v| (lo..=hi).contains(v)).unwrap_or(now));
                        } else if !te.has_focus() {
                            te.request_focus();
                        }
                        for v in std::iter::once(lo).chain((lo / 10 * 10..=hi).step_by(step).filter(|v| *v > lo)) {
                            if theme::menu_tick(ui, v == now, true, &v.to_string()) {
                                pick = Some(v);
                            }
                        }
                        if let Some(v) = pick {
                            *if f == Field::Level { &mut set.level } else { &mut set.value } = v;
                            chosen = true;
                        }
                    }
                }
                if chosen {
                    to = Some(set);
                    ui.close();
                }
            });
        }
        if let Some(to) = to.filter(|to| *to != p) {
            self.change_pad_set(i, bank, k, to);
        }
    }
}

/// A field of the edit mode: its colour, its text and the arrow of its menu.
fn edit_field(ui: &mut egui::Ui, r: Rect, id: egui::Id, text: &str, color: Option<Color32>, ls: f32) -> egui::Response {
    let r = r.shrink(1.0);
    let resp = flat(ui, r, id, &[""], false, Look::Fill, 12.0 * ls);
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let mut x = r.left() + 5.0 * ls;
    if let Some(col) = color {
        let chip = Rect::from_center_size(Pos2::new(x + 5.0 * ls, r.center().y), Vec2::splat(10.0 * ls));
        p.rect_filled(chip, 0.0, col);
        x = chip.right() + 5.0 * ls;
    }
    let arrow = r.right() - 8.0 * ls;
    // A long name gets smaller rather than cut.
    let mut font = egui::FontId::proportional(14.0 * ls);
    let room = arrow - 6.0 * ls - x;
    let w = p.layout_no_wrap(text.into(), font.clone(), Color32::WHITE).size().x;
    font.size *= (room / w.max(1.0)).clamp(0.6, 1.0);
    p.text(Pos2::new(x, r.center().y), egui::Align2::LEFT_CENTER, text, font, Color32::WHITE);
    chevron_down(&p, Pos2::new(arrow, r.center().y), 3.0 * ls, Color32::from_gray(0xa0));
    resp
}

/// ACTIVE CENSOR's effects, its left column.
pub const CENSOR: [Pad; 4] = [
    Pad { name: "REV ROLL", beat: None, release: false, act: Act::Reverse },
    fx("TRANS", Some(0.25), "Tremolo", &[("Depth", 1.0), ("Shape", 0.0)]),
    fx("ECHO", None, "Echo", &[("Feedback", 0.6), ("Send", 1.0)]),
    release("V.BRAKE", 0.75, "Vinyl Brake", &[("Mix", 1.0)]),
];

/// A beat as rekordbox writes it: 1/16 … 1/2, 3/4, then whole beats.
pub fn beat_label(b: f64) -> String {
    if b >= 1.0 {
        format!("{}", b as u32)
    } else if (b - 0.75).abs() < 1e-9 {
        "3/4".to_string()
    } else {
        format!("1/{}", (1.0 / b).round() as u32)
    }
}

/// Turn pad `p` on (held) or off on deck `i` (0-based).
pub fn set(i: usize, c: &DeckControls, p: &Pad, on: bool) {
    match p.act {
        Act::Reverse => super::press(&c.p.reverseroll, on),
        Act::Fx { effect, params } => {
            let unit = &e().fx.units[fx::UNITS + i];
            if on {
                load(i, 0, effect, params, p.beat, p.release && effect == "Echo");
            } else {
                e().set(&unit.slots[0].enabled, 0.0);
                e().set(&unit.release, 0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::ENGINE_TEST;

    fn effects(i: usize) -> Vec<Place> {
        let u = &e().fx.units[fx::UNITS + i];
        let mut v: Vec<Place> = (0..fx::SLOTS).filter(|s| u.slots[*s].enabled.get_bool()).map(Place::Slot).collect();
        v.extend(u.pad.as_ref().unwrap().on.get_bool().then_some(Place::Single));
        v.extend(e().cfx.pads[i].enabled.get_bool().then_some(Place::Color));
        v.extend(e().deck(rekordcraft_engine::Channel::Deck(i as u8 + 1)).p.rolls.iter().position(|r| r.get_bool()).map(Place::Loop));
        v
    }

    fn put(app: &mut App, k: usize, id: &str) {
        let f = FXS.iter().find(|f| f.id == id).unwrap();
        app.change_pad_set(2, 1, k, PadSet::new(f));
    }

    /// Every effect of the menu turns something on in the engine and off again, and names what
    /// the engine has.
    #[test]
    fn every_effect_turns_on_and_off() {
        let _guard = ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.prefs.perf_pad_fx.clear();
        for f in &FXS {
            match f.run {
                Run::Slot(name, params, level) => {
                    let m = fx::EFFECTS.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("{name}"));
                    for p in params.iter().map(|p| p.0).chain(level.iter().copied()) {
                        assert!(m.params.iter().any(|q| q.name == p), "{}: {p}", f.id);
                    }
                }
                Run::Single(name, _) => assert!(single::EFFECTS.iter().any(|m| m.name == name), "{name}"),
                Run::Color(name, _) => assert!(cfx::NAMES.contains(&name), "{name}"),
                Run::Loop => {}
            }
            assert_eq!(FXS.iter().filter(|g| g.id == f.id).count(), 1, "{}", f.id);
            put(&mut app, 3, f.id);
            app.padfx_pad(2, 1, 3, true);
            assert_eq!(effects(2).len(), 1, "{}", f.id);
            assert!(app.perf.decks[2].padfx.lit(1, 3));
            app.padfx_pad(2, 1, 3, false);
            assert_eq!(effects(2), [], "{}", f.id);
        }
    }

    /// Pads held together sound together, of the same effect the last; a release FX ends the
    /// others, and with HOLD ON it stays until the next press.
    #[test]
    fn pads_go_together_until_a_release_fx() {
        let _guard = ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.prefs.perf_pad_fx.clear();
        let lit = |app: &App| (0..16).filter(|k| app.perf.decks[2].padfx.lit(1, *k)).collect::<Vec<_>>();
        // ROLL, SWEEP, ECHO 1/4, then ECHO 1/2 in the first one's place.
        for k in [0, 1, 4, 5] {
            app.padfx_pad(2, 1, k, true);
        }
        assert_eq!(lit(&app), [0, 1, 5]);
        assert_eq!(effects(2), [Place::Slot(0), Place::Slot(1), Place::Color]);
        // The one that gave way takes nothing with it.
        app.padfx_pad(2, 1, 4, false);
        assert_eq!(lit(&app), [0, 1, 5]);
        // ECHO, a release FX.
        app.padfx_pad(2, 1, 7, true);
        assert_eq!((lit(&app), effects(2)), (vec![7], vec![Place::Slot(0)]));
        for k in [0, 1, 5, 7] {
            app.padfx_pad(2, 1, k, false);
        }
        assert_eq!((lit(&app), effects(2)), (vec![], vec![]));
        app.change_pad_set(2, 1, 3, PadSet { hold: true, ..preset(1, 3) });
        app.padfx_pad(2, 1, 3, true);
        app.padfx_pad(2, 1, 3, false);
        assert_eq!(lit(&app), [3], "HOLD ON");
        app.padfx_pad(2, 1, 3, true);
        app.padfx_pad(2, 1, 3, false);
        assert_eq!((lit(&app), effects(2)), (vec![], vec![]));
        // The beat of a held loop, while it is held.
        app.padfx_pad(2, 2, 3, true);
        app.padfx_beat(2, 2, true);
        assert_eq!(effects(2), [Place::Loop(6)], "one beat, not the 3/4 no loop has");
        app.padfx_pad(2, 2, 3, false);
        assert_eq!(effects(2), []);
        assert_eq!(app.pad_set(2, 2, 3), preset(2, 3));
        // In the edit mode the pads are silent.
        app.perf.decks[2].pad_mode = PadMode::PadFx;
        app.perf.decks[2].padfx.edit = true;
        app.padfx_pad(2, 1, 0, true);
        assert_eq!(effects(2), []);
    }

    /// The edit mode's fields: a number typed, one out of range, one picked, another effect.
    #[test]
    fn the_edit_mode_takes_the_mouse_and_the_keyboard() {
        let mut app = App::test_app();
        app.prefs.perf_pad_fx.clear();
        let ctx = egui::Context::default();
        let b = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(240.0, 24.0));
        // Each menu line by its text, as drawn in the last frame.
        let frame = |app: &mut App, events: Vec<egui::Event>| -> Vec<(String, Rect)> {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 900.0))), events, ..Default::default() };
            let out = ctx.run_ui(input, |ui| app.padfx_edit(ui, 0, 1, 4, b, 1.0));
            fn texts(s: &egui::Shape, v: &mut Vec<(String, Rect)>) {
                match s {
                    egui::Shape::Text(t) => v.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    egui::Shape::Vec(l) => l.iter().for_each(|s| texts(s, v)),
                    _ => {}
                }
            }
            let mut v = Vec::new();
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut v));
            v
        };
        let click = |app: &mut App, at: Pos2| {
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for ev in [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
                frame(app, ev);
            }
            // Until a menu has faded in.
            (0..30).map(|_| frame(app, vec![])).last().unwrap()
        };
        let line = |shown: &[(String, Rect)], name: &str| shown.iter().rev().find(|t| t.0 == name).unwrap_or_else(|| panic!("no {name} in {shown:?}")).1.center();
        let level = Pos2::new(230.0, 32.0);
        let set = |app: &App| app.pad_set(0, 1, 4);
        assert_eq!((set(&app).fx.as_str(), set(&app).level), ("ECHO", 30));
        let shown = click(&mut app, level);
        let ninety = line(&shown, "90");
        click(&mut app, ninety);
        assert_eq!(set(&app).level, 90, "picked");
        // Another effect, from the second group.
        let shown = click(&mut app, Pos2::new(60.0, 32.0));
        let group = line(&shown, "SOUND COLOR FX");
        let shown = click(&mut app, group);
        let gate = line(&shown, "GATE COMP");
        click(&mut app, gate);
        assert_eq!((set(&app).fx.as_str(), set(&app).value), ("GATE COMP", 50));
        // Typed, on its one field.
        for (typed, value) in [("-77", -77), ("150", -77)] {
            click(&mut app, Pos2::new(230.0, 32.0));
            let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
            let input = |events| egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 900.0))), events, ..Default::default() };
            for ev in [vec![key(egui::Key::A, egui::Modifiers::COMMAND)], vec![egui::Event::Text(typed.into())], vec![key(egui::Key::Enter, Default::default())], vec![], vec![]] {
                let _ = ctx.run_ui(input(ev), |ui| app.padfx_edit(ui, 0, 1, 4, b, 1.0));
            }
            assert_eq!(set(&app).value, value, "{typed}");
        }
    }

    #[test]
    fn only_changed_pads_are_kept() {
        let mut app = App::test_app();
        app.prefs.perf_pad_fx.clear();
        let to = PadSet { level: 77, ..preset(2, 15) };
        app.change_pad_set(3, 2, 15, to.clone());
        assert_eq!(app.pad_set(3, 2, 15), to);
        assert_eq!(app.pad_set(2, 2, 15), preset(2, 15), "another deck's");
        let kept = serde_json::to_string(&app.prefs.perf_pad_fx).unwrap();
        assert_eq!(serde_json::from_str::<std::collections::BTreeMap<u8, PadSet>>(&kept).unwrap(), app.prefs.perf_pad_fx);
        app.change_pad_set(3, 2, 15, preset(2, 15));
        assert!(app.prefs.perf_pad_fx.is_empty());
    }

    #[test]
    fn beats_are_written_as_rekordbox_writes_them() {
        let got: Vec<String> = [1.0 / 16.0, 0.5, 0.75, 1.0, 32.0].map(super::beat_label).into();
        assert_eq!(got, ["1/16", "1/2", "3/4", "1", "32"]);
    }
}
