//! The user's MIDI setting, as rekordbox's MIDI LEARN: functions put on a controller's buttons
//! and knobs, on top of its mapping. A code here is four hex digits: the status byte (with the
//! MIDI channel) and the note or controller number, `900B`.
//!
//! The mapping itself is not changed. A code given to a function no longer reaches the mapping;
//! one of the mapping's own controls moved to another code is translated at the door, both
//! ways, so its script still sees the number it was written for.

use crate::mapping::{opt, Mapping};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// What sends the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Button,
    Pad,
    /// 0–7F.
    Knob,
    /// 0–3FFF: a second message, 20h above, has the fine half.
    KnobFine,
    Rotary,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Button, Kind::Pad, Kind::Knob, Kind::KnobFine, Kind::Rotary];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Button => "Button",
            Kind::Pad => "Pad",
            Kind::Knob => "Knob/Slider(0h-7Fh)",
            Kind::KnobFine => "Knob/Slider(0h-3FFFh)",
            Kind::Rotary => "Rotary",
        }
    }

    pub fn pressed(self) -> bool {
        matches!(self, Kind::Button | Kind::Pad)
    }
}

/// The window's tabs, as rekordbox's for what rekordcraft has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Deck,
    Pad,
    Fx,
    Sampler,
    Mixer,
    Browse,
    Other,
}

impl Tab {
    pub const ALL: [(Tab, &'static str); 7] =
        [(Tab::Deck, "DECK"), (Tab::Pad, "PAD"), (Tab::Fx, "FX"), (Tab::Sampler, "SAMPLER"), (Tab::Mixer, "MIXER"), (Tab::Browse, "BROWSE"), (Tab::Other, "OTHER")];
}

/// How a press or turn reaches the control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// As the control behaves: a push, a toggle, a knob.
    Plain,
    /// A knob whose top is the control's bottom.
    Inverted,
    /// A press sets this value.
    Value(f64),
    /// A pad mode: a press sets the mode, and is sent back. Pioneer's controllers light the
    /// button and switch their pads only then.
    Mode(f64),
}

/// When a button's light is on.
#[derive(Clone, Debug, PartialEq)]
pub enum Light {
    None,
    /// The control (group, item) is not 0.
    On(String, String),
    /// The control has this value.
    Is(String, String, f64),
}

/// Something that can be put on a controller. In `group` and the light's, `#` is the deck.
#[derive(Clone, Debug)]
pub struct Function {
    pub id: String,
    pub tab: Tab,
    /// The ADD menu's submenu; empty: the menu itself.
    pub menu: &'static str,
    pub deck: bool,
    pub kind: Kind,
    pub group: String,
    pub item: String,
    pub act: Act,
    pub light: Light,
    pub comment: String,
}

/// A function the user added, with its codes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub function: String,
    /// 1–4, or 0 for a function of no deck.
    pub deck: u8,
    pub input: Option<u16>,
    pub output: Option<u16>,
    /// None: as the function's.
    pub kind: Option<Kind>,
    pub comment: Option<String>,
}

/// One of the mapping's own controls, moved or taken out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Moved {
    /// Where it is now; None: nowhere.
    pub input: Option<u16>,
    /// Not listed any more.
    pub deleted: bool,
}

/// What the user changed for one mapping.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiSetting {
    pub rows: Vec<Row>,
    /// By the code the mapping gives the control.
    pub moved: BTreeMap<u16, Moved>,
}

impl MidiSetting {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.moved.is_empty()
    }

    /// One code has one function: take `code` from all that have it. `known` are the codes of
    /// the mapping's own controls.
    pub fn free(&mut self, code: u16, known: &BTreeSet<u16>) {
        for r in &mut self.rows {
            if r.input == Some(code) {
                if r.output == r.input {
                    r.output = None;
                }
                r.input = None;
            }
        }
        for m in self.moved.values_mut().filter(|m| m.input == Some(code)) {
            m.input = None;
        }
        if known.contains(&code) {
            self.moved.entry(code).or_default();
        }
    }

    /// Give row `i` a code; its light gets the same one, as in rekordbox.
    pub fn assign(&mut self, i: usize, code: u16, known: &BTreeSet<u16>) {
        self.free(code, known);
        let Some(r) = self.rows.get_mut(i) else { return };
        r.input = Some(code);
        r.output = function(&r.function).filter(|f| r.kind.unwrap_or(f.kind).pressed() && f.light != Light::None).map(|_| code);
    }

    /// Move the mapping's control `from` to `code`.
    pub fn shift(&mut self, from: u16, code: u16, known: &BTreeSet<u16>) {
        self.free(code, known);
        if from == code {
            self.moved.remove(&from);
        } else {
            self.moved.insert(from, Moved { input: Some(code), deleted: false });
        }
    }

    /// The code a message is for in the mapping: None when it is taken from it.
    pub fn to_mapping(&self, code: u16) -> Option<u16> {
        let fine = |c: u16| c.checked_sub(0x20).filter(|_| c >> 12 == 0xB && c & 0xFF >= 0x20 && c & 0xFF < 0x40);
        if let Some((from, _)) = self.moved.iter().find(|(_, m)| m.input == Some(code)) {
            return Some(*from);
        }
        if self.moved.contains_key(&code) {
            return None;
        }
        // The fine half of a moved fader goes with it.
        if let Some(c) = fine(code) {
            if let Some((from, _)) = self.moved.iter().find(|(_, m)| m.input == Some(c)) {
                return Some(from + 0x20);
            }
            if self.moved.contains_key(&c) {
                return None;
            }
        }
        Some(code)
    }

    /// Where a light the mapping sends to `code` goes: None when its place is taken.
    pub fn from_mapping(&self, code: u16) -> Option<u16> {
        if self.rows.iter().any(|r| r.input == Some(code) || r.output == Some(code)) {
            return None;
        }
        match self.moved.get(&code) {
            Some(m) => m.input,
            None if self.moved.values().any(|m| m.input == Some(code)) => None,
            None => Some(code),
        }
    }
}

/// A control of the mapping as the window lists it.
#[derive(Clone, Debug)]
pub struct Own {
    pub code: u16,
    pub name: String,
    pub tab: Tab,
    pub deck: u8,
    pub kind: Kind,
}

/// The mapping's controls, one per code, in its order.
pub fn own(m: &Mapping) -> Vec<Own> {
    let codes: BTreeSet<u16> = m.inputs.iter().map(|i| code(i.status, i.midino)).collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for i in &m.inputs {
        let c = code(i.status, i.midino);
        if !crate::mapping::two_byte(i.status) || i.status >= 0xF0 || i.options & opt::FOURTEEN_LSB != 0 {
            continue;
        }
        let cc = i.status & 0xF0 == 0xB0;
        // A fader's fine half is not listed: it goes with the coarse one.
        let low = i.item.to_ascii_lowercase().ends_with("lsb");
        if cc && low && (0x20..0x40).contains(&i.midino) && codes.contains(&(c - 0x20)) || !seen.insert(c) {
            continue;
        }
        let fine = cc && i.midino < 0x20 && codes.contains(&(c + 0x20)) && (i.options & opt::FOURTEEN_MSB != 0 || i.item.to_ascii_lowercase().ends_with("msb"));
        let about = i.description.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = if about.is_empty() { i.item.clone() } else { about };
        let digits = |g: &str| g.strip_prefix("[Channel").and_then(|r| r.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok());
        let kind = if !cc { Kind::Button } else if fine { Kind::KnobFine } else { Kind::Knob };
        out.push(Own { code: c, tab: tab_of(i.status, &i.group, &format!("{} {name}", i.item)), name, deck: digits(&i.group).unwrap_or(0), kind });
    }
    out
}

/// The tab a mapping's control belongs to, from its names.
fn tab_of(status: u8, group: &str, names: &str) -> Tab {
    let n = names.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if group.starts_with("[Sampler") {
        Tab::Sampler
    } else if group.starts_with("[EffectRack") {
        Tab::Fx
    } else if has(&["hotcue", "hot cue", "hot_cue", "pad", "slicer"]) {
        Tab::Pad
    } else if group == "[Playlist]" || group == "[Library]" || group == "[PreviewDeck1]" || has(&["loadselected", "loadbutton", "rotaryselector"]) {
        Tab::Browse
    } else if has(&["effect", "filter"]) {
        Tab::Fx
    } else if group.starts_with("[Master]") || group.starts_with("[Main]") || group.starts_with("[Equalizer") || has(&["volume", "deckfader", "eqknob", "gain", "headphone", "pfl", "crossfader"]) {
        Tab::Mixer
    } else if (0x97..=0x9A).contains(&status) {
        Tab::Pad
    } else if group.starts_with("[Channel") {
        Tab::Deck
    } else {
        Tab::Other
    }
}

pub fn code(status: u8, number: u8) -> u16 {
    u16::from(status) << 8 | u16::from(number)
}

/// Four hex digits of a note or controller message.
pub fn parse_code(s: &str) -> Option<u16> {
    let s = s.trim();
    let v = u16::from_str_radix(s, 16).ok().filter(|_| s.len() == 4)?;
    (matches!(v >> 12, 0x9 | 0xB) && v & 0x80 == 0).then_some(v)
}

/// The code of a message the user made for a function of this kind: a press, or a turn.
pub fn learned(kind: Kind, msg: &[u8]) -> Option<u16> {
    let &[status, number, value] = msg else { return None };
    let c = code(status, number);
    match (status & 0xF0, kind) {
        (0x90 | 0xB0, Kind::Button | Kind::Pad) => (value > 0).then_some(c),
        (0xB0, Kind::KnobFine) if (0x20..0x40).contains(&number) => Some(c - 0x20),
        (0xB0, Kind::Knob | Kind::KnobFine | Kind::Rotary) => Some(c),
        _ => None,
    }
}

pub fn function(id: &str) -> Option<&'static Function> {
    FUNCTIONS.iter().find(|f| f.id == id)
}

/// All that can be assigned, in the ADD menu's order. The names are those rekordbox gives them
/// in its MIDI files, where it has the function.
pub static FUNCTIONS: LazyLock<Vec<Function>> = LazyLock::new(functions);

const DECK: &str = "[Channel#]";

struct List(Vec<Function>);

impl List {
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, tab: Tab, menu: &'static str, id: &str, kind: Kind, group: &str, item: &str, light: Light, comment: &str) -> &mut Function {
        let deck = group.contains('#');
        self.0.push(Function { id: id.into(), tab, menu, deck, kind, group: group.into(), item: item.into(), act: Act::Plain, light, comment: comment.into() });
        self.0.last_mut().unwrap()
    }
}

fn on(group: &str, item: &str) -> Light {
    Light::On(group.into(), item.into())
}

fn functions() -> Vec<Function> {
    use Kind::{Button, KnobFine, Pad, Rotary};
    let mut l = List(Vec::new());
    // DECK.
    for (id, item, lit, about) in [
        ("PlayPause", "play", "play", "Play/Pause"),
        ("Cue", "cue_default", "cue_indicator", "Cue"),
        ("JumpToTrackStart", "start", "", "Jump to track start"),
        ("Sync", "sync_enabled", "sync_enabled", "BEAT SYNC On/Off"),
        ("Master", "sync_leader", "sync_leader", "MASTER"),
        ("MasterTempo", "keylock", "keylock", "MASTER TEMPO On/Off"),
        ("Slip", "slip_enabled", "slip_enabled", "SLIP On/Off"),
        ("Quantize", "quantize", "quantize", "QUANTIZE On/Off"),
        ("Reverse", "reverse", "reverse", "Reverse while held"),
        ("SlipReverse", "reverseroll", "reverseroll", "SLIP REVERSE while held"),
        ("LoopIn", "loop_in", "loop_enabled", "Loop in/Loop in adjust"),
        ("LoopOut", "loop_out", "loop_enabled", "Loop out/Loop out adjust"),
        ("ReloopExit", "reloop_toggle", "loop_enabled", "Reloop/Exit"),
        ("4BeatLoop", "beatloop_4_toggle", "beatloop_4_enabled", "4 beat loop"),
        ("LoopHalf", "loop_halve", "", "Loop 1/2X"),
        ("LoopDouble", "loop_double", "", "Loop 2X"),
        ("SemitoneUp", "pitch_up", "", "Key up a semitone"),
        ("SemitoneDown", "pitch_down", "", "Key down a semitone"),
        ("KeyReset", "reset_key", "", "KEY RESET"),
    ] {
        let light = if lit.is_empty() { Light::None } else { on(DECK, lit) };
        let f = l.add(Tab::Deck, "", id, Button, DECK, item, light, about);
        if id == "Master" {
            f.act = Act::Value(1.0);
        }
    }
    // The fader's far end is the faster one.
    l.add(Tab::Deck, "", "TempoSlider", KnobFine, DECK, "rate", Light::None, "Tempo Control").act = Act::Inverted;
    for (id, k, about) in [
        ("ActivePartVocal", 1, "ACTIVE STEM VOCAL"),
        ("ActivePartInst", 2, "ACTIVE STEM INST"),
        ("ActivePartBass", 3, "ACTIVE STEM BASS"),
        ("ActivePartDrums", 4, "ACTIVE STEM DRUMS"),
    ] {
        l.add(Tab::Deck, "STEMS", id, Button, DECK, &format!("rekordcraft_active_part_{k}"), on(DECK, &format!("rekordcraft_active_part_{k}_lit")), about);
    }
    // PAD.
    for (id, mode, about) in [
        ("HotCue", 1.0, "HOT CUE mode"),
        ("PadFx1", 2.0, "PAD FX1 mode"),
        ("PadFx2", 12.0, "PAD FX2 mode"),
        ("Slicer", 3.0, "SLICER mode"),
        ("BeatJump", 4.0, "BEAT JUMP mode"),
        ("BeatLoop", 5.0, "BEAT LOOP mode"),
        ("Keyboard", 6.0, "KEYBOARD mode"),
        ("KeyShift", 7.0, "KEY SHIFT mode"),
        ("SequenceCall", 8.0, "SEQUENCE CALL mode"),
        ("ActiveCensor", 9.0, "ACTIVE CENSOR mode"),
        ("Stems", 10.0, "STEMS mode"),
    ] {
        l.add(Tab::Pad, "Pad mode", id, Button, DECK, "rekordcraft_pad_mode", Light::Is(DECK.into(), "rekordcraft_pad_mode_shown".into(), mode), about).act = Act::Mode(mode);
    }
    type PadRow = (&'static str, &'static str, fn(usize) -> String, fn(usize) -> Light, &'static str);
    let pads: [PadRow; 9] = [
        ("Pads of the mode on screen", "", |k| format!("rekordcraft_pad_{k}"), |k| on(DECK, &format!("rekordcraft_pad_{k}_lit")), "as in the pad mode on screen"),
        ("Pads of the mode on screen", "+Shift", |k| format!("rekordcraft_pad_{k}_shift"), |k| on(DECK, &format!("rekordcraft_pad_{k}_lit")), "with SHIFT, as in the pad mode on screen"),
        ("HOT CUE", "_HotCue", |k| format!("hotcue_{k}_activate"), |k| on(DECK, &format!("hotcue_{k}_enabled")), "HOT CUE"),
        ("HOT CUE", "_HotCue+Shift", |k| format!("hotcue_{k}_clear"), |k| on(DECK, &format!("hotcue_{k}_enabled")), "Delete HOT CUE"),
        ("PAD FX", "_PadFx1", |k| format!("rekordcraft_pad_fx_1_pad_{k}"), |_| Light::None, "PAD FX1 (momentary)"),
        ("PAD FX", "_PadFx2", |k| format!("rekordcraft_pad_fx_2_pad_{k}"), |_| Light::None, "PAD FX2 (momentary)"),
        ("SLICER", "_Slicer", |k| format!("rekordcraft_slicer_pad_{k}"), |_| Light::None, "SLICER (while the deck shows SLICER)"),
        ("SEQUENCE CALL", "_SequenceCall", |k| format!("rekordcraft_seq_call_pad_{k}"), |_| Light::None, "SEQUENCE CALL"),
        ("SEQUENCE CALL", "_SequenceCall+Shift", |k| format!("rekordcraft_seq_stop_pad_{k}"), |_| Light::None, "SEQUENCE CALL stop"),
    ];
    for (menu, suffix, item, light, about) in pads {
        for k in 1..=8 {
            l.add(Tab::Pad, menu, &format!("PAD{k}{suffix}"), Pad, DECK, &item(k), light(k), &format!("Pad {k}: {about}"));
        }
    }
    for (n, size) in ["1", "2", "4", "8"].iter().enumerate() {
        for (side, dir) in [(1, "backward"), (2, "forward")] {
            let k = 2 * n + side;
            l.add(Tab::Pad, "BEAT JUMP", &format!("PAD{k}_BeatJump"), Pad, DECK, &format!("beatjump_{size}_{dir}"), Light::None, &format!("BEAT JUMP {size}, {dir}"));
        }
    }
    // FX.
    for u in 1..=2 {
        let menu = if u == 1 { "FX1" } else { "FX2" };
        for n in 1..=3 {
            let g = format!("[EffectRack1_EffectUnit{u}_Effect{n}]");
            l.add(Tab::Fx, menu, &format!("FX{u}-{n}On"), Button, &g, "enabled", on(&g, "enabled"), &format!("FX{u}-{n} effect On/Off"));
            l.add(Tab::Fx, menu, &format!("FX{u}-{n}Select"), Button, &g, "next_effect", Light::None, &format!("FX{u}-{n} next effect"));
            l.add(Tab::Fx, menu, &format!("FX{u}-{n}"), KnobFine, &g, "meta", Light::None, &format!("FX{u}-{n} effect depth"));
        }
        let g = format!("[EffectRack1_EffectUnit{u}]");
        for ch in 1..=4 {
            let item = format!("group_[Channel{ch}]_enable");
            l.add(Tab::Fx, menu, &format!("FX{u}Assign.CH{ch}"), Button, &g, &item, on(&g, &item), &format!("FX{u} on channel {ch}"));
        }
    }
    l.add(Tab::Fx, "", "CFXParameter", KnobFine, "[QuickEffectRack1_[Channel#]]", "super1", Light::None, "Sound Color FX");
    for (id, k, about) in [("FXPartSelectVocal", 1, "STEM FX VOCAL"), ("FXPartSelectInst", 2, "STEM FX INST"), ("FXPartSelectBass", 3, "STEM FX BASS"), ("FXPartSelectDrums", 4, "STEM FX DRUMS")] {
        l.add(Tab::Fx, "STEM FX", id, Button, "[Channel1]", &format!("rekordcraft_fx_part_{k}"), on("[Channel1]", &format!("rekordcraft_fx_part_{k}_lit")), about);
    }
    // SAMPLER.
    for n in 1..=16 {
        let g = format!("[Sampler{n}]");
        l.add(Tab::Sampler, "Play", &format!("Sampler{n}.Start"), Pad, &g, "start_play", on(&g, "play"), &format!("Sample slot {n} play"));
        l.add(Tab::Sampler, "Stop", &format!("Sampler{n}.Stop"), Pad, &g, "stop", on(&g, "play"), &format!("Sample slot {n} stop"));
    }
    // MIXER.
    l.add(Tab::Mixer, "", "ChannelFader", KnobFine, DECK, "volume", Light::None, "Channel fader");
    l.add(Tab::Mixer, "", "CrossFader", KnobFine, "[Master]", "crossfader", Light::None, "Crossfader");
    l.add(Tab::Mixer, "", "Gain", KnobFine, DECK, "pregain", Light::None, "TRIM");
    for (id, p, about) in [("EQHigh", 3, "EQ HIGH"), ("EQMid", 2, "EQ MID"), ("EQLow", 1, "EQ LOW")] {
        l.add(Tab::Mixer, "", id, KnobFine, "[EqualizerRack1_[Channel#]_Effect1]", &format!("parameter{p}"), Light::None, about);
    }
    l.add(Tab::Mixer, "", "HeadphoneCue", Button, DECK, "pfl", on(DECK, "pfl"), "Headphone CUE");
    l.add(Tab::Mixer, "", "HeadphoneMixing", KnobFine, "[Master]", "headMix", Light::None, "Headphone MIX");
    l.add(Tab::Mixer, "", "HeadphoneLevel", KnobFine, "[Master]", "headGain", Light::None, "Headphone level");
    l.add(Tab::Mixer, "", "MasterLevel", KnobFine, "[Master]", "gain", Light::None, "Master level");
    l.add(Tab::Mixer, "STEM ISO", "PartIsolator", Button, DECK, "stem_iso", on(DECK, "stem_iso"), "STEM ISO On/Off");
    for (id, item, about) in [("PartIsolatorVocal", "stem_iso_vocal", "STEM ISO VOCAL"), ("PartIsolatorInst", "stem_iso_inst", "STEM ISO INST"), ("PartIsolatorDrums", "stem_iso_drums", "STEM ISO DRUMS")] {
        l.add(Tab::Mixer, "STEM ISO", id, KnobFine, DECK, item, Light::None, about);
    }
    // BROWSE.
    l.add(Tab::Browse, "", "Browse", Rotary, "[Library]", "MoveVertical", Light::None, "Track/Folder select");
    l.add(Tab::Browse, "", "TrackPrev", Button, "[Library]", "MoveUp", Light::None, "Row up");
    l.add(Tab::Browse, "", "TrackNext", Button, "[Library]", "MoveDown", Light::None, "Row down");
    l.add(Tab::Browse, "", "Forward", Button, "[Library]", "MoveFocusForward", Light::None, "Between the tree and the list; a folder opens or closes");
    l.add(Tab::Browse, "", "Load", Button, DECK, "LoadSelectedTrack", Light::None, "Load to deck");
    for (id, col, about) in [("SortBPM", 15.0, "Sort by BPM"), ("SortARTIST", 1.0, "Sort by ARTIST")] {
        l.add(Tab::Browse, "", id, Button, "[Library]", "sort_column_toggle", Light::None, about).act = Act::Value(col);
    }
    // OTHER.
    l.add(Tab::Other, "", "Recording", Button, "[Recording]", "toggle_recording", Light::None, "REC On/Off");
    l.0
}
