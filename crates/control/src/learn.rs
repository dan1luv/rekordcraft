//! The user's MIDI setting, as rekordbox's MIDI LEARN: functions put on a controller's buttons
//! and knobs, on top of its mapping. A code here is four hex digits: the status byte (with the
//! MIDI channel) and the note or controller number, `900B`.
//!
//! The mapping itself is not changed. A code given to a function reaches the mapping as well,
//! until the user takes the mapping's control off it; one of the mapping's own controls moved to
//! another code is translated at the door, both ways, so its script still sees the number it was
//! written for.

use crate::mapping::{opt, Mapping};
use crate::surface::Drum;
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
    /// The name in rekordbox's MIDI setting files.
    pub id: String,
    /// The name in the window.
    pub label: String,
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

    /// Give row `i` a code; its light gets the same one, as in rekordbox. What else has that code
    /// keeps it, as there: one button may do several things until the user clears the others.
    pub fn assign(&mut self, i: usize, code: u16) {
        let Some(r) = self.rows.get_mut(i) else { return };
        r.input = Some(code);
        r.output = function(&r.function).filter(|f| r.kind.unwrap_or(f.kind).pressed() && f.light != Light::None).map(|_| code);
    }

    /// Take row `i`'s code off, and the light that came with it.
    pub fn clear(&mut self, i: usize) {
        let Some(r) = self.rows.get_mut(i) else { return };
        if r.output == r.input {
            r.output = None;
        }
        r.input = None;
    }

    /// Move the mapping's control `from` to `code`.
    pub fn shift(&mut self, from: u16, code: u16) {
        if from == code {
            self.moved.remove(&from);
        } else {
            self.moved.insert(from, Moved { input: Some(code), deleted: false });
        }
    }

    /// The mapping's controls a message is for, by their own codes: none when its control was
    /// taken off, several when others were moved here.
    pub fn to_mapping(&self, code: u16) -> Vec<u16> {
        let moved_to = |c: u16| self.moved.iter().filter(move |(_, m)| m.input == Some(c)).map(|(from, _)| *from);
        let mut to: Vec<u16> = moved_to(code).collect();
        // The fine half of a moved fader goes with it.
        let coarse = code.checked_sub(0x20).filter(|_| code >> 12 == 0xB && (0x20..0x40).contains(&(code & 0xFF)));
        if let Some(c) = coarse {
            to.extend(moved_to(c).map(|from| from + 0x20));
        }
        if !self.moved.contains_key(&code) && !coarse.is_some_and(|c| self.moved.contains_key(&c)) {
            to.push(code);
        }
        to
    }

    /// Where a light the mapping sends to `code` goes: None when its control was taken off, or a
    /// function added there has its light on it.
    pub fn from_mapping(&self, code: u16) -> Option<u16> {
        if self.rows.iter().any(|r| r.output == Some(code)) {
            return None;
        }
        match self.moved.get(&code) {
            Some(m) => m.input,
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

/// All that can be assigned, in the ADD menu's order. The tabs, groups and names are those of
/// rekordbox's window and files, for the functions rekordcraft has.
pub static FUNCTIONS: LazyLock<Vec<Function>> = LazyLock::new(functions);

const DECK: &str = "[Channel#]";

#[derive(Default)]
struct List {
    tab: Option<Tab>,
    menu: &'static str,
    all: Vec<Function>,
}

impl List {
    fn at(&mut self, tab: Tab, menu: &'static str) {
        (self.tab, self.menu) = (Some(tab), menu);
    }

    fn add(&mut self, id: &str, label: &str, kind: Kind, (group, item): (&str, &str), light: Light, comment: &str) -> &mut Function {
        let f = Function {
            id: id.into(),
            label: label.into(),
            tab: self.tab.expect("set first"),
            menu: self.menu,
            deck: group.contains('#'),
            kind,
            group: group.into(),
            item: item.into(),
            act: Act::Plain,
            light,
            comment: comment.into(),
        };
        self.all.push(f);
        self.all.last_mut().unwrap()
    }

    /// A deck's button, lit by `lit` ("": no light).
    fn button(&mut self, id: &str, label: &str, item: &str, lit: &str, comment: &str) -> &mut Function {
        let light = if lit.is_empty() { Light::None } else { on(DECK, lit) };
        self.add(id, label, Kind::Button, (DECK, item), light, comment)
    }

    /// A pad mode by its number (`AppAction::PadMode`).
    fn mode(&mut self, id: &str, mode: f64, name: &str) {
        let light = Light::Is(DECK.into(), "rekordcraft_pad_mode_shown".into(), mode);
        self.add(id, &format!("{id}Mode").replace("PadFx", "PadFX"), Kind::Button, (DECK, "rekordcraft_pad_mode"), light, &format!("{name} Mode On/Off")).act = Act::Mode(mode);
    }

    fn pad(&mut self, id: String, label: String, item: String, lit: Option<String>, comment: String) {
        let light = lit.map_or(Light::None, |l| on(DECK, &l));
        self.add(&id, &label, Kind::Pad, (DECK, &item), light, &comment);
    }

    fn knob(&mut self, id: &str, label: &str, at: (&str, &str), comment: &str) -> &mut Function {
        self.add(id, label, Kind::KnobFine, at, Light::None, comment)
    }
}

fn on(group: &str, item: &str) -> Light {
    Light::On(group.into(), item.into())
}

fn functions() -> Vec<Function> {
    let mut l = List::default();
    deck_functions(&mut l);
    pad_functions(&mut l);
    fx_functions(&mut l);
    sampler_functions(&mut l);
    mixer_functions(&mut l);
    l.at(Tab::Browse, "");
    let library = |item| ("[Library]", item);
    l.add("Browse", "Browse", Kind::Rotary, library("MoveVertical"), Light::None, "Browse(Track/Folder Select)");
    l.add("BrowseUp", "Browse Up", Kind::Button, library("MoveUp"), Light::None, "Row up");
    l.add("BrowseDown", "Browse Down", Kind::Button, library("MoveDown"), Light::None, "Row down");
    l.add("Forward", "BrowseForward", Kind::Button, library("MoveFocusForward"), Light::None, "Between the tree and the list; a folder opens or closes");
    l.button("Load", "Load", "LoadSelectedTrack", "", "Load to Deck");
    for (id, column) in [("SortBPM", 15.0), ("SortTRACK", 2.0), ("SortARTIST", 1.0), ("SortKEY", 20.0)] {
        l.add(id, id, Kind::Button, library("sort_column_toggle"), Light::None, &id.replace("Sort", "Sort by ")).act = Act::Value(column);
    }
    l.at(Tab::Other, "MixPointLink");
    l.button("MixPointLink", "MixPointLink", "rekordcraft_mpl_link", "rekordcraft_mpl_linked", "MIX POINT LINK On/Off");
    l.button("MixPointLinkSilent", "MixPointLink Silent", "rekordcraft_mpl_silent", "rekordcraft_mpl_silent_on", "MIX POINT LINK: SILENT On/Off");
    l.button("MixPointSelectPrev", "MixPointSelect Prev", "rekordcraft_mpl_back", "", "MIX POINT SELECT <");
    l.button("MixPointSelectNext", "MixPointSelect Next", "rekordcraft_mpl_next", "", "MIX POINT SELECT >");
    l.button("MixPointLinkExit", "MixPointLink Exit", "rekordcraft_mpl_panel", "", "Show/Hide MIX POINT LINK panel");
    l.at(Tab::Other, "AbletonLink");
    for (id, label, kind, item, about) in [
        ("AbletonLinkTapBpm", "AbletonLink TapBpm", Kind::Button, "tap", "Ableton Link: tap the BPM"),
        ("AbletonLinkBpmUp", "AbletonLink BPM Up", Kind::Button, "bpm_up", "Ableton Link: BPM up"),
        ("AbletonLinkBpmDown", "AbletonLink BPM Down", Kind::Button, "bpm_down", "Ableton Link: BPM down"),
        ("AbletonLinkBpmUpDown", "AbletonLink BPM", Kind::Rotary, "bpm", "Ableton Link: BPM up/down"),
    ] {
        l.add(id, label, kind, (crate::surface::LINK, item), Light::None, about);
    }
    l.at(Tab::Other, "");
    // rekordcraft's own: rekordbox's window has no recording.
    l.add("Recording", "Rec", Kind::Button, ("[Recording]", "toggle_recording"), Light::None, "REC On/Off");
    l.all
}

fn deck_functions(l: &mut List) {
    l.at(Tab::Deck, "");
    for (id, item, lit, about) in [
        ("PlayPause", "play", "play", "Play/Pause"),
        ("Cue", "cue_default", "cue_indicator", "Cue"),
        ("JumpToTrackStart", "start", "", "Jump to track start"),
        ("Slip", "slip_enabled", "slip_enabled", "SLIP On/Off"),
        ("Quantize", "quantize", "quantize", "QUANTIZE On/Off"),
        ("Reverse", "reverse", "reverse", "Reverse while held"),
        ("SlipReverse", "reverseroll", "reverseroll", "SLIP REVERSE while held"),
    ] {
        l.button(id, id, item, lit, about);
    }
    l.button("SearchFwd", "Search Forward", "fwd", "", "Forward while held");
    l.button("SearchRev", "Search Reverse", "back", "", "Back while held");
    l.at(Tab::Deck, "Tempo");
    l.button("MasterTempo", "MasterTempo", "keylock", "keylock", "MASTER TEMPO On/Off");
    // The fader's far end is the faster one.
    l.knob("TempoSlider", "Tempo", (DECK, "rate"), "Tempo Control").act = Act::Inverted;
    l.button("Sync", "Sync", "sync_enabled", "sync_enabled", "Sync On/Off");
    l.button("Master", "Master", "sync_leader", "sync_leader", "Master On/Off").act = Act::Value(1.0);
    l.button("PitchBendUp", "PitchBend Up", "rate_temp_up", "", "Faster while held");
    l.button("PitchBendDown", "PitchBend Down", "rate_temp_down", "", "Slower while held");
    l.at(Tab::Deck, "Loop");
    for (id, label, item, lit, about) in [
        ("4BeatLoop", "4BeatLoop", "rekordcraft_auto_loop_toggle", "loop_enabled", "Auto beat loop of the length set in Preferences › Controller › Deck"),
        ("LoopHalf", "Loop Half", "loop_halve", "", "Loop 1/2X"),
        ("LoopDouble", "Loop Double", "loop_double", "", "Loop 2X"),
        ("LoopIn", "Loop In", "loop_in", "loop_enabled", "Loop in/Loop in adjust"),
        ("LoopOut", "Loop Out", "loop_out", "loop_enabled", "Loop out/Loop out adjust"),
        ("ReloopExit", "ReloopExit", "reloop_toggle", "loop_enabled", "Reloop/Exit"),
    ] {
        l.button(id, label, item, lit, about);
    }
    for (size, name) in beat_loops() {
        l.button(&format!("BeatLoop{}", name.replace('/', "_")), &format!("AutoBeatLoop {name}"), &format!("beatloop_{size}_toggle"), &format!("beatloop_{size}_enabled"), &format!("{name} beat loop"));
    }
    l.at(Tab::Deck, "KeyShift");
    l.button("SemitoneUp", "Semitone Up", "pitch_up", "", "Key up a semitone");
    l.button("SemitoneDown", "Semitone Down", "pitch_down", "", "Key down a semitone");
    l.button("KeyReset", "KeyReset", "reset_key", "", "KEY RESET");
    l.at(Tab::Deck, "STEMS");
    drum(l, "DrumSwapSingle", "DRUM SWAP SINGLE Mode", "single", "A drum loop plays instead of the drums");
    drum(l, "DrumSwapMulti", "DRUM SWAP MULTI Mode", "multi", "Drum loops play along with the drums");
    drum(l, "DrumSwapBankA", "DRUM LOOP BANK A", "bank_a", "Show bank A");
    drum(l, "DrumSwapBankB", "DRUM LOOP BANK B", "bank_b", "Show bank B");
    l.knob("DrumSwapGain", "DRUM SWAP Gain", (DECK, "drum_swap_gain"), "DRUM SWAP gain");
    for n in 1..=4 {
        drum(l, &format!("DrumSwap{n}"), &format!("DRUM SWAP Slot {n} Play/Stop"), &format!("swap_{n}"), &format!("Slot {n} of the bank on screen; during DRUM CAPTURE, captures into it"));
    }
    drum(l, "DrumSwapCapture", "DRUM CAPTURE On/Off", "capture", "DRUM CAPTURE On/Off");
    l.button("DrumSwapCaptureLength", "DRUM CAPTURE Length", "rekordcraft_drum_capture_length", "", "4, 8, 16 or 32 beats");
}

/// A function of GROOVE CIRCUIT with a light.
fn drum(l: &mut List, id: &str, label: &str, item: &str, about: &str) {
    let item = format!("rekordcraft_drum_{item}");
    l.button(id, label, &item, &format!("{item}_lit"), about);
}

/// The beat loops, 1/64 to 512: the size in the controls' names, and on the pads.
fn beat_loops() -> impl Iterator<Item = (String, String)> {
    rekordcraft_engine::BEAT_SIZES.iter().map(|&s| (s.to_string(), if s < 1.0 { format!("1/{}", 1.0 / s) } else { s.to_string() }))
}

fn pad_functions(l: &mut List) {
    l.at(Tab::Pad, "HotCue");
    l.mode("HotCue", 1.0, "HOT CUE");
    for (suffix, name, item, about) in [("", "", "activate", "HOT CUE"), ("+Shift", " Delete", "clear", "Delete HOT CUE")] {
        for k in 1..=16 {
            l.pad(format!("PAD{k}_HotCue{suffix}"), format!("HotCue{k}{name}"), format!("hotcue_{k}_{item}"), Some(format!("hotcue_{k}_enabled")), format!("{about} {}", (b'A' + k - 1) as char));
        }
    }
    l.at(Tab::Pad, "MemoryCue");
    for (id, label, k, about) in [
        ("Parameter1Right_HotCue", "MemoryCueCall Next", 1, "Memory Cue Call(>>)"),
        ("Parameter1Left_HotCue", "MemoryCueCall Back", 2, "Memory Cue Call(<<)"),
        ("Memory", "MemoryCue Set", 3, "Memory Cue Set"),
        ("Delete", "MemoryCue Delete", 4, "Memory Cue Delete"),
    ] {
        l.button(id, label, &format!("rekordcraft_memory_{k}"), "", about);
    }
    l.at(Tab::Pad, "PadFX");
    for (bank, mode) in [(1, 2.0), (2, 12.0)] {
        l.mode(&format!("PadFx{bank}"), mode, &format!("PAD FX{bank}"));
        for k in 1..=8 {
            l.pad(format!("PAD{k}_PadFx{bank}"), format!("PadFX{bank} Pad{k}"), format!("rekordcraft_pad_fx_{bank}_pad_{k}"), None, format!("PAD FX{bank}, while held"));
        }
        for (id, side, item) in [("Right", "Up", "next"), ("Left", "Down", "back")] {
            l.pad(format!("Parameter1{id}_PadFx{bank}"), format!("PadFX{bank}Beat {side}"), format!("rekordcraft_mode_{mode}_page_{item}"), None, "The beat of the pads held".into());
        }
    }
    l.at(Tab::Pad, "Slicer");
    l.mode("Slicer", 3.0, "SLICER");
    l.mode("SlicerLoop", 13.0, "SLICER LOOP");
    for k in 1..=8 {
        l.pad(format!("PAD{k}_Slicer"), format!("Slicer Pad{k}"), format!("rekordcraft_slicer_pad_{k}"), None, "SLICER, while the deck shows SLICER".into());
    }
    l.button("SlicerCapture", "SlicerCapture", "rekordcraft_slicer_capture", "", "SLICER's eight slices to the sampler");
    l.at(Tab::Pad, "BeatJump");
    l.mode("BeatJump", 4.0, "BEAT JUMP");
    for k in 1..=16 {
        let (size, side) = (1 << ((k - 1) / 2), if k % 2 == 1 { "backward" } else { "forward" });
        l.pad(format!("PAD{k}_BeatJump"), format!("BeatJump Pad{k}"), format!("beatjump_{size}_{side}"), None, format!("BEAT JUMP {size}, {side}"));
    }
    page(l, "BeatJump", 4);
    l.at(Tab::Pad, "BeatLoop");
    l.mode("BeatLoop", 5.0, "BEAT LOOP");
    for (k, (size, name)) in beat_loops().enumerate() {
        let k = k + 1;
        l.pad(format!("PAD{k}_BeatLoop"), format!("BeatLoop Pad{k}"), format!("beatloop_{size}_toggle"), Some(format!("beatloop_{size}_enabled")), format!("BEAT LOOP {name}"));
    }
    l.at(Tab::Pad, "ActiveCensor");
    l.mode("ActiveCensor", 9.0, "ACTIVE CENSOR");
    for (k, name) in ["FX1", "FX2", "FX3", "FX4", "In", "Out", "Clear", "On/Off"].into_iter().enumerate() {
        mode_pad(l, "ActiveCensor", format!("ActiveCensor {name}"), 9, k + 1);
    }
    for (name, mode, number, about) in [("KeyShift", 7.0, 7, "KEY SHIFT"), ("Keyboard", 6.0, 6, "KEYBOARD")] {
        l.at(Tab::Pad, name);
        l.mode(name, mode, about);
        for k in 1..=8 {
            mode_pad(l, name, format!("{name} Pad{k}"), number, k);
        }
        page(l, name, number);
    }
    l.at(Tab::Pad, "SampleScratch");
    l.mode("SampleScratch", 14.0, "SAMPLE SCRATCH");
    for k in 1..=8 {
        mode_pad(l, "SampleScratch", format!("SampleScratch Pad{k}"), 14, k);
    }
    for k in 1..=8 {
        l.pad(format!("PAD{k}_SampleScratch+Shift"), format!("SampleScratch Eject Pad{k}"), format!("rekordcraft_mode_14_pad_{k}_shift"), Some(format!("rekordcraft_mode_14_pad_{k}_lit")), String::new());
    }
    l.at(Tab::Pad, "STEMS");
    l.mode("Stems", 10.0, "STEMS");
    let parts = [("Inst", 2), ("Bass", 3), ("Vocal", 1), ("Drums", 4)];
    for (part, k) in parts {
        let item = format!("rekordcraft_active_part_{k}");
        l.pad(format!("ActivePart{part}"), format!("ActiveStem {part}"), item.clone(), Some(format!("{item}_lit")), format!("ACTIVE STEM {}", part.to_uppercase()));
    }
    for (part, k) in parts {
        let item = format!("rekordcraft_fx_part_{k}");
        l.add(&format!("FXPartSelect{part}On"), &format!("ActiveStem FX {part}"), Kind::Pad, ("[Channel1]", &item), on("[Channel1]", &format!("{item}_lit")), &format!("STEM FX {}", part.to_uppercase()));
    }
    // rekordcraft's own.
    l.at(Tab::Pad, "Pads of the mode on screen");
    for (suffix, name, item) in [("", "", ""), ("+Shift", " Shift", "_shift")] {
        for k in 1..=8 {
            l.pad(format!("PAD{k}{suffix}"), format!("Screen Pad{k}{name}"), format!("rekordcraft_pad_{k}{item}"), Some(format!("rekordcraft_pad_{k}_lit")), format!("Pad {k}{}: as in the pad mode on screen", name.to_uppercase()));
        }
    }
}

/// Pad `k` as it works in pad mode `mode`, whichever is on screen.
fn mode_pad(l: &mut List, id: &str, label: String, mode: u8, k: usize) {
    let item = format!("rekordcraft_mode_{mode}_pad_{k}");
    l.pad(format!("PAD{k}_{id}"), label, item.clone(), Some(format!("{item}_lit")), String::new());
}

/// The pads' page in a mode.
fn page(l: &mut List, name: &str, mode: u8) {
    for (id, side, item) in [("Right", "Right", "next"), ("Left", "Left", "back")] {
        l.pad(format!("Parameter1{id}_{name}"), format!("{name} Page {side}"), format!("rekordcraft_mode_{mode}_page_{item}"), None, String::new());
    }
}

fn fx_functions(l: &mut List) {
    for u in 1..=2 {
        l.at(Tab::Fx, if u == 1 { "FX1" } else { "FX2" });
        for n in 1..=3 {
            let g = &format!("[EffectRack1_EffectUnit{u}_Effect{n}]");
            let id = format!("FX{u}-{n}");
            l.knob(&id, &format!("{id} LevelDepth"), (g, "meta"), &format!("{id} level/depth"));
            l.add(&format!("{id}On"), &format!("{id} On"), Kind::Button, (g, "enabled"), on(g, "enabled"), &format!("{id} effect On/Off"));
            l.add(&format!("{id}Select"), &format!("{id} Select Next"), Kind::Button, (g, "next_effect"), Light::None, &format!("{id} next effect"));
            l.add(&format!("{id}SelectBack"), &format!("{id} Select Back"), Kind::Button, (g, "prev_effect"), Light::None, &format!("{id} previous effect"));
        }
        let g = &format!("[EffectRack1_EffectUnit{u}]");
        // In single mode FX{u}-1 is the effect, -2 and -3 its two parameters.
        l.add(&format!("FX{u}Single"), &format!("FX{u} Multi/Single"), Kind::Button, (g, "rekordcraft_single"), on(g, "rekordcraft_single"), &format!("FX{u} single mode On/Off"));
        let first = &format!("[EffectRack1_EffectUnit{u}_Effect1]");
        l.add(&format!("FX{u}-1BeatUp"), &format!("FX{u}-1 Beat Up"), Kind::Button, (first, "beats_up"), Light::None, &format!("FX{u}-1 longer beat"));
        l.add(&format!("FX{u}-1BeatDown"), &format!("FX{u}-1 Beat Down"), Kind::Button, (first, "beats_down"), Light::None, &format!("FX{u}-1 shorter beat"));
        for ch in 1..=4 {
            let item = &format!("group_[Channel{ch}]_enable");
            l.add(&format!("FX{u}Assign{ch}"), &format!("FX{u} AssignDeck{ch}"), Kind::Button, (g, item), on(g, item), &format!("FX{u} on deck {ch}"));
        }
    }
    for u in 1..=2 {
        l.at(Tab::Fx, if u == 1 { "MFX1" } else { "MFX2" });
        let g = &format!("[MergeFx{u}]");
        let id = format!("MFX{u}");
        l.knob(&format!("{id}Parameter"), &format!("{id} Parameter"), (g, "super1"), "MERGE FX parameter");
        l.add(&format!("{id}On"), &format!("{id} On"), Kind::Button, (g, "enabled"), on(g, "enabled"), "MERGE FX On/Off");
        for deck in [u, u + 2] {
            l.add(&format!("{id}AssignDeck{deck}"), &format!("{id} AssignDeck{deck}"), Kind::Button, (g, &format!("assign_deck{deck}")), Light::None, &format!("MERGE FX on deck {deck}"));
        }
        for (name, label, item, about) in [("SelectNext", "Select Next", "type_next", "Next MERGE FX type"), ("SelectBack", "Select Back", "type_prev", "Previous MERGE FX type"), ("Cancel", "Cancel", "cancel", "Ends MERGE FX without its release")] {
            l.add(&format!("{id}{name}"), &format!("{id} {label}"), Kind::Button, (g, item), Light::None, about);
        }
    }
    l.knob("MFXSampleVolume", "MFX Sample Volume", ("[MergeFx]", "volume"), "Volume of MERGE FX's samples");
    l.at(Tab::Fx, "CFX");
    for ch in 1..=4 {
        l.knob(&format!("CFXParameterCH{ch}"), &format!("CFX ParameterCH{ch}"), (&format!("[QuickEffectRack1_[Channel{ch}]]"), "super1"), "Sound Color FX");
    }
    l.at(Tab::Fx, "STEMS");
    for (item, control) in crate::surface::drum_controls() {
        let (id, name) = match control {
            Drum::Roll(k) => ("DrumRoll", ("ROLL", k)),
            Drum::Trans(k) => ("DrumTrans", ("TRANS", k)),
            _ => continue,
        };
        let beat = rekordcraft_engine::fx::BEAT_LABELS[usize::from(name.1)];
        l.button(&format!("{id}{}", beat.replace('/', "_")), &format!("DRUM {} {beat} On", name.0), &item, &format!("{item}_lit"), &format!("{} on the drums while held", name.0));
    }
    drum(l, "DrumReleaseFx", "DRUM RELEASE FX On", "release_fx", "DRUM RELEASE FX while held");
    l.button("DrumReleaseFxSelect", "DRUM RELEASE FX Select", "rekordcraft_drum_release_fx_next", "", "Next DRUM RELEASE FX");
}

fn sampler_functions(l: &mut List) {
    l.at(Tab::Sampler, "Sampler");
    l.mode("Sampler", 15.0, "SAMPLER");
    for (suffix, name, item) in [("", "Play", "start_play"), ("+Shift", "Stop", "stop")] {
        for k in 1..=16 {
            let g = &format!("[Sampler{k}]");
            l.add(&format!("PAD{k}_Sampler{suffix}"), &format!("Sampler{k} {name}"), Kind::Pad, (g, item), on(g, "play"), &format!("Sample slot {k}"));
        }
    }
    l.at(Tab::Sampler, "Sequence");
    l.button("SequenceLoad", "SequenceLoad", "rekordcraft_sequence_load", "", "Load the sequence to Deck");
    l.mode("SequenceCall", 8.0, "SEQUENCE CALL");
    for (suffix, name, item) in [("", "Play", "call"), ("+Shift", "Stop", "stop")] {
        for k in 1..=8 {
            l.pad(format!("PAD{k}_SequenceCall{suffix}"), format!("SequenceCall{k} {name}"), format!("rekordcraft_seq_{item}_pad_{k}"), None, String::new());
        }
    }
}

fn mixer_functions(l: &mut List) {
    l.at(Tab::Mixer, "");
    let eq = "[EqualizerRack1_[Channel#]_Effect1]";
    l.knob("Gain", "Gain", (DECK, "pregain"), "TRIM");
    l.knob("EQHigh", "EQ High", (eq, "parameter3"), "EQ HIGH");
    l.knob("EQMid", "EQ Mid", (eq, "parameter2"), "EQ MID");
    l.knob("EQLow", "EQ Low", (eq, "parameter1"), "EQ LOW");
    l.button("HeadphoneCue", "HeadphoneCue", "pfl", "pfl", "Headphone CUE On/Off");
    l.knob("ChannelFader", "ChannelFader", (DECK, "volume"), "Channel fader");
    l.knob("HeadphonesMix", "HeadphonesMix", ("[Master]", "headMix"), "Headphones MIX");
    l.knob("HeadphonesVolume", "HeadphonesVolume", ("[Master]", "headGain"), "Headphones LEVEL");
    l.knob("CrossFader", "CrossFader", ("[Master]", "crossfader"), "Crossfader");
    for (id, label, v) in [("A", "CrossfaderAssignA", 0.0), ("B", "CrossfaderAssignB", 2.0), ("Thru", "CrossfaderAssignThru", 1.0)] {
        let light = Light::Is(DECK.into(), "orientation".into(), v);
        l.add(&format!("CrossfaderAssign.{id}"), label, Kind::Button, (DECK, "orientation"), light, &format!("Crossfader assign {}", id.to_uppercase())).act = Act::Value(v);
    }
    l.knob("MasterLevel", "MasterLevel", ("[Master]", "gain"), "Master level");
    l.at(Tab::Mixer, "STEMS");
    l.button("PartIsolator", "StemISO Mode", "stem_iso", "stem_iso", "STEM ISO On/Off");
    l.knob("PartIsolatorInst", "StemISO Inst/Bass", (DECK, "stem_iso_inst"), "STEM ISO INST/BASS");
    l.knob("PartIsolatorVocal", "StemISO Vocal", (DECK, "stem_iso_vocal"), "STEM ISO VOCAL");
    l.knob("PartIsolatorDrums", "StemISO Drums", (DECK, "stem_iso_drums"), "STEM ISO DRUMS");
}
