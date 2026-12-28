//! Performance mode's keyboard: the key mappings (rekordbox's Preferences › Keyboard), what the
//! keys do, and the page that changes them.
//!
//! A key is put on a control by its Mixxx name, `[group]item`. Items named `rekordcraft_…` on a
//! deck, and those of `[App]` and `[Sequencer]`, are the app's own and are run here.

use super::*;
use egui::{Key, Modifiers};
use rekordcraft_control::surface::Drum;
use rekordcraft_core::analysis as an;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

const MAC: bool = cfg!(target_os = "macos");

/// A key with the modifiers held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub key: Key,
    pub shift: bool,
    /// The Control key.
    pub ctrl: bool,
    pub alt: bool,
    /// Cmd, on a Mac only.
    pub cmd: bool,
}

impl Combo {
    pub fn new(key: Key, m: Modifiers) -> Combo {
        // Off a Mac `command` is the Control key.
        let cmd = MAC && (m.mac_cmd || (m.command && !m.ctrl));
        Combo { key, shift: m.shift, ctrl: m.ctrl || (!MAC && m.command), alt: m.alt, cmd }
    }

    /// As in a mapping's text.
    fn spec(&self) -> String {
        let mods = [(self.ctrl, "Control+"), (self.cmd, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")];
        let mut s: String = mods.iter().filter(|m| m.0).map(|m| m.1).collect();
        s.push_str(self.key.name());
        s
    }

    /// As on a key cap.
    pub fn label(&self) -> String {
        let mods = if MAC {
            [(self.ctrl, "⌃"), (self.alt, "⌥"), (self.shift, "⇧"), (self.cmd, "⌘")]
        } else {
            [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+"), (self.cmd, "")]
        };
        let mut s: String = mods.iter().filter(|m| m.0).map(|m| m.1).collect();
        s.push_str(match self.key {
            Key::Enter => "Return",
            Key::Quote => "'",
            Key::Backtick => "`",
            k => k.symbol_or_name(),
        });
        s
    }

    /// Keys the lists use for themselves cannot be taken without a modifier.
    fn allowed(&self) -> bool {
        self.ctrl || self.alt || self.cmd || !matches!(self.key, Key::Escape | Key::Tab | Key::Enter | Key::Delete | Key::Backspace | Key::ArrowUp | Key::ArrowDown)
    }
}

/// One key of a mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyBind {
    pub combo: Combo,
    pub group: String,
    pub item: String,
}

/// Parse a keyboard mapping in Mixxx's `.kbd.cfg` format.
pub fn parse_keys(text: &str) -> Vec<KeyBind> {
    let mut group = String::new();
    let mut out: Vec<KeyBind> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            group = line.to_string();
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(item), Some(spec)) = (parts.next(), parts.next()) else { continue };
        if let Some(combo) = parse_combo(spec) {
            out.push(KeyBind { combo, group: group.clone(), item: item.to_string() });
        }
    }
    out
}

fn to_text(keys: &[KeyBind]) -> String {
    let mut s = String::new();
    let mut group = "";
    for k in keys {
        if k.group != group {
            group = &k.group;
            s.push_str(&format!("{}{group}\n", if s.is_empty() { "" } else { "\n" }));
        }
        s.push_str(&format!("{} {}\n", k.item, k.combo.spec()));
    }
    s
}

/// `Shift+d`, `Ctrl+Shift+O`, `F1`, `Shift+!` (a US keyboard's Shift+1).
fn parse_combo(spec: &str) -> Option<Combo> {
    let (mods, name) = match spec.rfind('+') {
        // "+" alone, or a combo ending in "++".
        Some(i) if i + 1 == spec.len() => (&spec[..spec.len().saturating_sub(2)], "+"),
        Some(i) => (&spec[..i], &spec[i + 1..]),
        None => ("", spec),
    };
    let mut b = Combo { key: Key::A, shift: false, ctrl: false, alt: false, cmd: false };
    for m in mods.split('+').filter(|m| !m.is_empty()) {
        match m.to_ascii_lowercase().as_str() {
            "shift" => b.shift = true,
            "control" => b.ctrl = true,
            "ctrl" | "meta" | "cmd" if MAC => b.cmd = true,
            "ctrl" | "meta" | "cmd" => b.ctrl = true,
            "alt" => b.alt = true,
            _ => return None,
        }
    }
    use egui::Key as K;
    let mut chars = name.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) => {
            // Symbols typed with Shift on a US keyboard are their unshifted key with Shift.
            const SHIFTED: &[(char, K)] = &[
                ('!', K::Num1), ('@', K::Num2), ('#', K::Num3), ('$', K::Num4), ('%', K::Num5), ('^', K::Num6), ('&', K::Num7),
                ('*', K::Num8), ('(', K::Num9), (')', K::Num0), ('_', K::Minus), ('+', K::Equals), (':', K::Semicolon),
                ('"', K::Quote), ('<', K::Comma), ('>', K::Period), ('?', K::Slash), ('~', K::Backtick), ('{', K::OpenBracket),
                ('}', K::CloseBracket), ('|', K::Backslash),
            ];
            const PLAIN: &[(char, K)] = &[
                (';', K::Semicolon), (',', K::Comma), ('.', K::Period), ('/', K::Slash), ('`', K::Backtick), ('-', K::Minus),
                ('=', K::Equals), ('[', K::OpenBracket), (']', K::CloseBracket), ('\'', K::Quote), ('\\', K::Backslash),
            ];
            if let Some((_, k)) = SHIFTED.iter().find(|(s, _)| *s == c) {
                b.shift = true;
                *k
            } else if let Some((_, k)) = PLAIN.iter().find(|(s, _)| *s == c) {
                *k
            } else if c.is_ascii_alphanumeric() {
                K::from_name(&c.to_ascii_uppercase().to_string())?
            } else {
                return None;
            }
        }
        _ => match name.to_ascii_lowercase().as_str() {
            "left" => K::ArrowLeft,
            "right" => K::ArrowRight,
            "up" => K::ArrowUp,
            "down" => K::ArrowDown,
            "return" | "enter" => K::Enter,
            "esc" | "escape" => K::Escape,
            "pgup" | "pageup" => K::PageUp,
            "pgdown" | "pagedown" => K::PageDown,
            _ => K::from_name(name)?,
        },
    };
    b.key = key;
    Some(b)
}

/// A mapping by its name, as text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyMap {
    pub name: String,
    pub keys: String,
}

/// The mapping in use, the user's own ones and the presets the user changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyMaps {
    /// Empty: the default one.
    current: String,
    own: Vec<KeyMap>,
}

/// The mappings that are always there, the default one first.
static PRESETS: LazyLock<Vec<KeyMap>> = LazyLock::new(|| {
    let map = |name: &str, keys: &str| KeyMap { name: name.into(), keys: keys.into() };
    #[allow(unused_mut)]
    let mut all = vec![
        map("Performance 1 (Preset)", include_str!("../../../../assets/keyboard-performance1.cfg")),
        map("Performance 2 (Preset)", include_str!("../../../../assets/keyboard-performance2.cfg")),
        map("Mixxx (Preset)", include_str!("../../../../assets/keyboard.cfg")),
        map("None (Preset)", ""),
    ];
    // The mapping written by hand before Preferences could change one stays in use.
    #[cfg(not(test))]
    if let Ok(text) = std::fs::read_to_string(rekordcraft_core::library::Library::default_root().join("keyboard.cfg")) {
        all.insert(0, map("keyboard.cfg", &text));
    }
    all
});

fn preset(name: &str) -> Option<&'static KeyMap> {
    PRESETS.iter().find(|p| p.name == name)
}

impl KeyMaps {
    fn names(&self) -> Vec<String> {
        PRESETS.iter().map(|p| &p.name).chain(self.own.iter().map(|m| &m.name).filter(|n| preset(n).is_none())).cloned().collect()
    }

    fn has(&self, name: &str) -> bool {
        self.names().iter().any(|n| n == name)
    }

    pub fn current(&self) -> &str {
        if self.has(&self.current) { &self.current } else { &PRESETS[0].name }
    }

    fn text(&self) -> &str {
        let name = self.current();
        self.own.iter().find(|m| m.name == name).or(preset(name)).map_or("", |m| &m.keys)
    }

    fn set_text(&mut self, keys: String) {
        let name = self.current().to_string();
        match self.own.iter_mut().find(|m| m.name == name) {
            Some(m) => m.keys = keys,
            None => self.own.push(KeyMap { name, keys }),
        }
    }

    /// Put `combo` on a control, in place of `old` if given; what had it loses it.
    fn assign(&mut self, group: &str, item: &str, old: Option<Combo>, combo: Combo) {
        let mut keys = parse_keys(self.text());
        let new = KeyBind { combo, group: group.into(), item: item.into() };
        let at = keys.iter().position(|b| Some(b.combo) == old && b.group == group && b.item == item);
        if let Some(at) = at {
            keys[at] = new.clone();
        } else {
            // Next to its group's others, for the text to stay in order.
            let end = keys.iter().rposition(|b| b.group == group).map_or(keys.len(), |i| i + 1);
            keys.insert(end, new.clone());
        }
        keys.retain(|b| b.combo != combo || *b == new);
        keys.dedup();
        self.set_text(to_text(&keys));
    }

    fn remove(&mut self, bind: &KeyBind) {
        let mut keys = parse_keys(self.text());
        keys.retain(|b| b != bind);
        self.set_text(to_text(&keys));
    }

    /// A new mapping, in use from now on. False when there is one of that name.
    fn add(&mut self, name: &str, keys: String) -> bool {
        let name = name.trim();
        if name.is_empty() || self.has(name) {
            return false;
        }
        self.own.push(KeyMap { name: name.into(), keys });
        self.current = name.into();
        true
    }

    fn rename(&mut self, to: &str) -> bool {
        let (from, to) = (self.current().to_string(), to.trim());
        if to == from {
            return true;
        }
        if to.is_empty() || self.has(to) || preset(&from).is_some() {
            return false;
        }
        for m in self.own.iter_mut().filter(|m| m.name == from) {
            m.name = to.into();
        }
        self.current = to.into();
        true
    }

    fn delete(&mut self) {
        let name = self.current().to_string();
        if preset(&name).is_none() {
            self.own.retain(|m| m.name != name);
            self.current.clear();
        }
    }

    /// The preset in use as it came; with one of the user's in use, back to the default one.
    pub fn reset(&mut self) {
        let name = self.current().to_string();
        if preset(&name).is_some() {
            self.own.retain(|m| m.name != name);
        } else {
            self.current.clear();
        }
    }
}

/// What a held key lets go of when it comes up.
pub(super) enum Held {
    Control(Arc<Control>),
    /// A deck's pad.
    Pad(u8, u8),
    /// A sampler slot in gate mode.
    Slot(usize),
}

/// The keys in use, those held, and what the Preferences page is asking.
#[derive(Default)]
pub(crate) struct Keys {
    binds: Vec<KeyBind>,
    /// The mappings `binds` was read from.
    from: Option<KeyMaps>,
    held: Vec<(Key, Held)>,
    ask: Option<Ask>,
}

/// A question open on the Keyboard page.
enum Ask {
    /// A key for the control, in place of the one given; then the taken key it was.
    Key { group: String, item: String, old: Option<Combo>, taken: Option<(Combo, String)>, refused: bool },
    /// A name for a copy of the mapping in use, or a new one for it.
    Name { copy: bool, text: String, refused: bool },
    Delete,
}

impl Keys {
    /// The page waits for a key or a name: Escape is its own.
    pub(crate) fn asking(&self) -> bool {
        self.ask.is_some()
    }

    pub(crate) fn ask_no_more(&mut self) {
        self.ask = None;
    }
}

/// A function a key can be put on.
struct Function {
    name: String,
    group: String,
    item: String,
}

/// The functions by category, named as in rekordbox where it has them.
static FUNCTIONS: LazyLock<Vec<(String, Vec<Function>)>> = LazyLock::new(functions);

const PAD_MODES: [(&str, u8); 14] = [
    ("Hot Cue", 1), ("Pad FX 1", 2), ("Pad FX 2", 12), ("Slicer", 3), ("Slicer Loop", 13), ("Beat Jump", 4), ("Beat Loop", 5),
    ("Keyboard", 6), ("Key Shift", 7), ("Sequence Call", 8), ("Active Censor", 9), ("Stems", 10), ("Memory Cue", 11), ("Sample Scratch", 14),
];

/// A beat count as rekordbox writes it.
fn beats_name(b: f64) -> String {
    if b < 1.0 { format!("1/{}", 1.0 / b) } else { b.to_string() }
}

fn functions() -> Vec<(String, Vec<Function>)> {
    let mut all: Vec<(String, Vec<Function>)> = Vec::new();
    let list = |group: &str, items: &[(&str, &str)]| -> Vec<Function> {
        items.iter().map(|(name, item)| Function { name: name.to_string(), group: group.into(), item: item.to_string() }).collect()
    };
    all.push(("All Decks".into(), list("[App]", &[
        ("Zoom In", "zoom_in"), ("Zoom Out", "zoom_out"), ("Reset Zoom", "zoom_reset"),
        ("Toggle the layout (decks and browse screen)", "toggle_layout"), ("Show Split Screen", "split_screen"),
        ("Enable/disable Ableton Link", "link"), ("Ableton Link BPM Control(TAP)", "link_tap"), ("Ableton Link BPM Control(+)", "link_up"), ("Ableton Link BPM Control(-)", "link_down"),
        ("2 Deck Horizontal", "layout_2h"), ("4 Deck Horizontal", "layout_4h"), ("2 Deck Vertical", "layout_2v"), ("4 Deck Vertical", "layout_4v"),
        ("Browse", "layout_browse"), ("Show / Hide Pad and Platter", "hide_pads"), ("Full screen", "full_screen"),
        ("Auto Analysis On", "auto_analysis_on"), ("Auto Analysis Off", "auto_analysis_off"),
    ])));
    for n in 1..=4 {
        all.push((format!("Deck {n}"), deck_functions(n)));
    }
    let mut fx = Vec::new();
    for u in 1..=2 {
        for k in 1..=3 {
            fx.extend(list(&format!("[EffectRack1_EffectUnit{u}_Effect{k}]"), &[(&format!("FX{u}-{k} On/Off"), "enabled"), (&format!("FX{u}-{k} Next Effect"), "next_effect"), (&format!("FX{u}-{k} Previous Effect"), "prev_effect"),
                (&format!("FX{u}: Increase Parameter {k}"), "meta_up_small"), (&format!("FX{u}: Decrease Parameter {k}"), "meta_down_small"),
                (&format!("FX{u}-{k} Double the number of beats"), "beats_up"), (&format!("FX{u}-{k} Halve the number of beats"), "beats_down"),
            ]));
        }
        let unit = format!("[EffectRack1_EffectUnit{u}]");
        for d in 1..=4 {
            fx.extend(list(&unit, &[(&format!("FX{u} Assign Deck {d}"), &format!("group_[Channel{d}]_enable"))]));
        }
        fx.extend(list(&unit, &[
            (&format!("FX{u} Assign Sampler"), "group_[Sampler]_enable"), (&format!("FX{u} Assign Master"), "group_[Master]_enable"),
            (&format!("FX{u} Single/Multi"), "rekordcraft_single"),
            (&format!("FX{u} Select Release FX"), "rekordcraft_release_next"), (&format!("FX{u} Release FX ON/OFF"), "rekordcraft_release_fire"),
            (&format!("FX{u} Release FX/Double the number of beats"), "rekordcraft_release_up"), (&format!("FX{u} Release FX/Halve the number of beats"), "rekordcraft_release_down"),
        ]));
    }
    fx.extend(list("[App]", &[("STEM FX: Active Stem INST", "stem_fx_2"), ("STEM FX: Active Stem VOCAL", "stem_fx_1"), ("STEM FX: Active Stem DRUMS", "stem_fx_4"), ("STEM FX: Active Stem BASS(4Stems)", "stem_fx_3")]));
    for n in 1..=4 {
        fx.extend(list("[App]", &[(&format!("CFX{n}"), &format!("cfx_{n}"))]));
    }
    all.push(("FX".into(), fx));
    let mut mixer = Vec::new();
    for n in 1..=4 {
        mixer.extend(list(&format!("[Channel{n}]"), &[
            (&format!("Headphone CUE {n}"), "pfl"),
            (&format!("Increase Trim value {n} (small)"), "rekordcraft_trim_up_small"), (&format!("Increase Trim value {n} (large)"), "rekordcraft_trim_up_large"),
            (&format!("Decrease Trim value {n} (small)"), "rekordcraft_trim_down_small"), (&format!("Decrease Trim value {n} (large)"), "rekordcraft_trim_down_large"),
            (&format!("Raise Ch Fader {n} (small)"), "rekordcraft_fader_up_small"), (&format!("Raise Ch Fader {n} (medium)"), "rekordcraft_fader_up_medium"), (&format!("Raise Ch Fader {n} (large)"), "rekordcraft_fader_up_large"),
            (&format!("Lower Ch Fader {n} (small)"), "rekordcraft_fader_down_small"), (&format!("Lower Ch Fader {n} (medium)"), "rekordcraft_fader_down_medium"), (&format!("Lower Ch Fader {n} (large)"), "rekordcraft_fader_down_large"),
            (&format!("Increase Auto Gain value {n} (small)"), "rekordcraft_auto_gain_up_small"), (&format!("Increase Auto Gain value {n} (large)"), "rekordcraft_auto_gain_up_large"),
            (&format!("Decrease Auto Gain value {n} (small)"), "rekordcraft_auto_gain_down_small"), (&format!("Decrease Auto Gain value {n} (large)"), "rekordcraft_auto_gain_down_large"),
        ]));
        mixer.extend(list(&format!("[EqualizerRack1_[Channel{n}]_Effect1]"), &[
            (&format!("EQ LOW Kill {n}"), "button_parameter1"), (&format!("EQ MID Kill {n}"), "button_parameter2"), (&format!("EQ HIGH Kill {n}"), "button_parameter3"),
        ]));
        mixer.extend(list(&format!("[QuickEffectRack1_[Channel{n}]]"), &[(&format!("Sound Color FX {n} On/Off"), "enabled")]));
    }
    mixer.extend(list("[Master]", &[
        ("Crossfader Left", "crossfader_down"), ("Crossfader Right", "crossfader_up"),
        ("Crossfader Left (small)", "crossfader_down_small"), ("Crossfader Right (small)", "crossfader_up_small"),
        ("Crossfader Left (large)", "crossfader_down_large"), ("Crossfader Right (large)", "crossfader_up_large"),
    ]));
    all.push(("Mixer".into(), mixer));
    let mut sampler = Vec::new();
    for (name, item) in [("Playback slot", "rekordcraft_play"), ("Pause slot", "rekordcraft_stop")] {
        for k in 1..=16 {
            sampler.extend(list(&format!("[Sampler{k}]"), &[(&format!("{name} {k}"), item)]));
        }
    }
    for b in 1..=4 {
        sampler.extend(list("[App]", &[(&format!("Select Sampler Bank {b}"), &format!("sampler_bank_{b}"))]));
    }
    sampler.extend(list("[App]", &[("Sampler Quantize", "sampler_quantize"), ("Sampler Sync", "sampler_sync"), ("Sampler Sync Master", "sampler_master")]));
    sampler.extend(list("[Sequencer]", &[
        ("Play Sequence", "play"), ("Previous Sequence", "previous"), ("Next Sequence", "next"), ("REC Sequence", "record"), ("Save Sequence", "save"),
        ("Delete Sequence", "delete"), ("Sequence Mute mode", "mute"), ("Sequence Erase mode", "erase"),
    ]));
    for n in 1..=4 {
        sampler.extend(list(&format!("[Channel{n}]"), &[(&format!("Sequence Load (Deck{n})"), "rekordcraft_sequence_load")]));
    }
    all.push(("Sampler".into(), sampler));
    all.push(("MIX POINT LINK".into(), list("[App]", &[
        ("Show/Hide MIX POINT LINK panel", "mpl_panel"), ("Toggle Mix In and Mix Out", "mpl_toggle"),
        ("Select Next Cue Point (Mix Point Setting)", "mpl_next"), ("Select Back Cue Point (Mix Point Setting)", "mpl_back"),
        ("Silent On/Off", "mpl_silent"), ("Silent Edit On/Off", "mpl_silent_edit"), ("Set MIX POINT LINK", "mpl_link"),
        ("Delete Mix Point (Mix In)", "mpl_clear_in"), ("Delete Mix Point (Mix Out)", "mpl_clear_out"),
    ])));
    all.push(("Recording".into(), list("[Recording]", &[("Start/Stop Recording", "toggle_recording"), ("Start REC", "start"), ("Pause REC", "pause")])));
    let mut browse = list("[App]", &[("Search for tracks in Collections", "search_collection"), ("Search for tracks in the track list", "search_list"), ("Search playlists/folders", "search_playlists")]);
    for n in 1..=4 {
        browse.extend(list(&format!("[Channel{n}]"), &[(&format!("Load track to Deck {n}"), "LoadSelectedTrack")]));
    }
    for n in 1..=4 {
        browse.extend(list(&format!("[Channel{n}]"), &[(&format!("Instant Doubles Deck {n}"), "rekordcraft_instant_double")]));
    }
    browse.extend(list("[App]", &[
        ("Undo track load", "undo_load"), ("Find the last loaded track", "find_loaded"), ("Create New Playlist", "new_playlist"),
        ("Switch to Tag List", "tag_list"), ("Information Window", "information"), ("Display in bold", "bold"),
        ("Show in Finder", "show_in_finder"),
        ("Renumber Track Order", "renumber"), ("Show/Hide Category Filter", "category_filter"), ("Show/Hide Track Filter", "track_filter"),
        ("Add selected tracks to Tag List", "tag_list_add"),
        ("Switch to Request Catalog", "request_catalog"), ("Add selected tracks to Request Catalog", "request_catalog_add"),
        ("Select \"Related tracks\" in Media Browser", "related"), ("Select \"Track Suggestion\" in Media Browser", "suggestion"), ("\"Track Suggestion\" on Subpanel", "suggestion_panel"),
    ]));
    for k in 1..=3 {
        browse.extend(list("[App]", &[(&format!("Select palette bank {k}"), &format!("palette_bank_{k}"))]));
    }
    browse.extend(list("[App]", &[("Open/close shortcuts", "shortcuts")]));
    for (name, item) in [("Open shortcut", "shortcut_open"), ("Add selected tracks to shortcut", "shortcut_add")] {
        for k in 1..=8 {
            browse.extend(list("[App]", &[(&format!("{name} {k}"), &format!("{item}_{k}"))]));
        }
    }
    for (name, item) in [("Open palette playlist", "palette_open"), ("Add selected tracks to palette playlist", "palette_add")] {
        for k in 1..=4 {
            browse.extend(list("[App]", &[(&format!("{name} {k}"), &format!("{item}_{k}"))]));
        }
    }
    browse.extend(list("[PreviewDeck1]", &[("Preview: Play", "LoadSelectedTrackAndPlay"), ("Preview: Play/Stop", "start_stop"), ("Preview: Forward", "fwd"), ("Preview: Back", "back")]));
    all.push(("Browse".into(), browse));
    all
}

fn deck_functions(n: u8) -> Vec<Function> {
    let group = format!("[Channel{n}]");
    let mut out = Vec::new();
    let mut add = |name: String, item: String| out.push(Function { name, group: group.clone(), item });
    let some = |add: &mut dyn FnMut(String, String), items: &[(&str, &str)]| {
        for (name, item) in items {
            add(name.to_string(), item.to_string());
        }
    };
    some(&mut add, &[
        ("Play / Pause", "play"), ("Cue", "cue_default"), ("Set the cue point", "cue_set"), ("Return to the cue point and pause", "cue_gotoandstop"),
        ("Return to the beginning of the track", "start"), ("Forward", "fwd"), ("Backward", "back"),
        ("Next Track", "rekordcraft_next_track"), ("Previous Track", "rekordcraft_prev_track"), ("Eject", "eject"),
        ("Quantize", "quantize"), ("Slip", "slip_enabled"), ("Slip Reverse", "reverseroll"), ("Reverse", "reverse"),
        ("Beat Sync", "sync_enabled"), ("Beat Sync Master", "rekordcraft_sync_master"), ("Master Tempo", "keylock"),
        ("Tempo Reset", "rate_set_zero"), ("Tempo Range", "rekordcraft_tempo_range"),
        ("Increase Tempo (small)", "rate_perm_up_small"), ("Increase Tempo (medium)", "rate_perm_up"),
        ("Decrease Tempo (small)", "rate_perm_down_small"), ("Decrease Tempo (medium)", "rate_perm_down"),
        ("Increase Tempo (large)", "rekordcraft_tempo_up_large"), ("Decrease Tempo (large)", "rekordcraft_tempo_down_large"),
        ("Pitch Bend +", "rate_temp_up"), ("Pitch Bend -", "rate_temp_down"), ("Pitch Bend + (small)", "rate_temp_up_small"), ("Pitch Bend - (small)", "rate_temp_down_small"),
        ("Semitone Up", "rekordcraft_key_up"), ("Semitone Down", "rekordcraft_key_down"), ("Key Reset", "rekordcraft_key_reset"), ("Key Sync", "rekordcraft_key_sync"),
        ("Set Memory Cue", "rekordcraft_memory_3"), ("Delete Memory Cue", "rekordcraft_memory_4"),
        ("Call Next Memory Cue", "rekordcraft_memory_1"), ("Call Previous Memory Cue", "rekordcraft_memory_2"),
    ]);
    for k in 1..=10 {
        add(format!("Memory Cue {k}"), format!("rekordcraft_memory_call_{k}"));
    }
    for k in 1..=10 {
        add(format!("Delete Memory Cue {k}"), format!("rekordcraft_memory_delete_{k}"));
    }
    some(&mut add, &[("Show Memory Cue Panel", "rekordcraft_memory_panel"), ("Auto Cue", "rekordcraft_auto_cue")]);
    for k in 1..=10 {
        add(format!("Memory Loop {k} Active On/Off"), format!("rekordcraft_memory_loop_{k}"));
    }
    for (name, item) in [("Set", "activate"), ("Clear", "clear")] {
        for k in 1..=16u8 {
            add(format!("{name} Hot Cue {}", char::from(b'A' + k - 1)), format!("hotcue_{k}_{item}"));
        }
    }
    for k in 1..=16u8 {
        add(format!("Hot Cue Loop {} Active On/Off", char::from(b'A' + k - 1)), format!("rekordcraft_hotcue_loop_{k}"));
    }
    some(&mut add, &[
        ("Loop In", "loop_in"), ("Loop Out", "loop_out"), ("Reloop / Exit", "reloop_toggle"), ("Return to the loop and pause", "reloop_andstop"),
        ("Go to Loop In", "loop_in_goto"), ("Go to Loop Out", "loop_out_goto"), ("Loop /2", "loop_halve"), ("Loop x2", "loop_double"),
        ("Auto Beat Loop ON/OFF", "beatloop_toggle"), ("Auto Beat Loop", "beatloop_activate"), ("Auto Beat Loop while held (Slip)", "beatlooproll_activate"),
    ]);
    for b in BEAT_SIZES {
        add(format!("{} Beat Loop", beats_name(b)), format!("beatloop_{b}_toggle"));
    }
    for (name, side) in [("Forward", "forward"), ("Backward", "backward")] {
        for b in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0] {
            add(format!("{name} {} beat{}", beats_name(b), if b > 1.0 { "s" } else { "" }), format!("beatjump_{b}_{side}"));
        }
        add(format!("{name} 8 bars"), format!("beatjump_32_{side}"));
        add(format!("{name} by the Beat Jump size"), format!("beatjump_{side}"));
    }
    some(&mut add, &[
        ("Metronome", "rekordcraft_metronome"), ("Metronome Volume", "rekordcraft_metronome_volume"),
        ("Shift Beatgrid to the center", "rekordcraft_grid_center"), ("Fine Shift Beatgrid right", "rekordcraft_grid_right"), ("Fine Shift Beatgrid left", "rekordcraft_grid_left"),
        ("Expand beat intervals", "rekordcraft_grid_widen"), ("Shrink beat intervals", "rekordcraft_grid_narrow"),
        ("Shift Beatgrid right", "rekordcraft_grid_right_large"), ("Shift Beatgrid left", "rekordcraft_grid_left_large"),
        ("Large expand beat intervals", "rekordcraft_grid_widen_large"), ("Large shrink beat intervals", "rekordcraft_grid_narrow_large"),
        ("Make an adjustment on the whole track", "rekordcraft_grid_whole"), ("Make an adjustment from the current position", "rekordcraft_grid_from"),
        ("TAP", "rekordcraft_grid_tap"), ("Undo", "rekordcraft_grid_undo"), ("Redo", "rekordcraft_grid_redo"), ("Enable/Disable Track Analysis, Key Analysis, and Beatgrid Adjustment", "rekordcraft_grid_lock"),
        ("Halve the BPM value", "rekordcraft_grid_halve"), ("Double the BPM value", "rekordcraft_grid_double"),
        ("Show GRID Panel", "rekordcraft_grid_panel"), ("Show PAD Panel", "rekordcraft_pad_panel"),
        ("Slicer Capture", "rekordcraft_slicer_capture"),
    ]);
    for (name, mode) in PAD_MODES {
        add(format!("Pad mode - {name}"), format!("rekordcraft_pad_mode_{mode}"));
    }
    for k in 1..=8u8 {
        add(format!("Pad {}", char::from(b'A' + k - 1)), format!("rekordcraft_pad_{k}"));
    }
    some(&mut add, &[("Parameter 1 <-", "rekordcraft_page_back"), ("Parameter 1 ->", "rekordcraft_page_next")]);
    for (name, k) in [("INST", 2), ("VOCAL", 1), ("DRUMS", 4), ("BASS(4Stems)", 3)] {
        add(format!("Active Stem {name}"), format!("rekordcraft_active_part_{k}"));
    }
    some(&mut add, &[("DRUM LOOP BANK A switching", "rekordcraft_drum_bank_a"), ("DRUM LOOP BANK B switching", "rekordcraft_drum_bank_b")]);
    for k in 1..=4 {
        add(format!("DRUM SWAP Slot {k} Play/Stop"), format!("rekordcraft_drum_swap_{k}"));
    }
    out
}

fn name_of(group: &str, item: &str) -> String {
    FUNCTIONS
        .iter()
        .find_map(|(cat, all)| all.iter().find(|f| f.group == group && f.item == item).map(|f| if cat.starts_with("Deck") { format!("{cat}: {}", f.name) } else { f.name.clone() }))
        .unwrap_or_else(|| format!("{group} {item}"))
}

/// Number `k` of an item named `prefix` and a number.
fn numbered(item: &str, prefix: &str) -> Option<u8> {
    item.strip_prefix(prefix)?.parse().ok()
}

impl App {
    fn read_keys(&mut self) {
        let maps = &self.prefs.settings.perf_keys;
        if self.perf.keys.from.as_ref() != Some(maps) {
            self.perf.keys.binds = parse_keys(maps.text());
            self.perf.keys.from = Some(maps.clone());
        }
    }

    /// Performance mode's keys. Returns whether a key was used.
    pub fn perf_keys(&mut self, key: Key, m: Modifiers, pressed: bool, repeat: bool) -> bool {
        if !pressed {
            // The modifiers may already be up.
            let held = std::mem::take(&mut self.perf.keys.held);
            let (up, still): (Vec<_>, Vec<_>) = held.into_iter().partition(|(k, _)| *k == key);
            self.perf.keys.held = still;
            let used = !up.is_empty();
            for (_, h) in up {
                match h {
                    Held::Control(c) => press(&c, false),
                    Held::Pad(n, k) => self.controller_pad(n, PadKind::Screen, k, false),
                    Held::Slot(k) => self.slot_press(k, true),
                }
            }
            return used;
        }
        self.read_keys();
        let combo = Combo::new(key, m);
        let Some(b) = self.perf.keys.binds.iter().find(|b| b.combo == combo).cloned() else { return false };
        if !repeat {
            if let Some(h) = self.run_key(&b.group, &b.item) {
                self.perf.keys.held.push((key, h));
            }
        }
        true
    }

    /// Run a function; what is to be let go with the key comes back.
    pub(super) fn run_key(&mut self, group: &str, item: &str) -> Option<Held> {
        let deck = channel_no(group);
        // Decks 3 and 4 off the screen do nothing.
        if deck.is_some_and(|n| n > 2 && !self.perf_four()) {
            return None;
        }
        match (item, deck) {
            ("LoadSelectedTrack" | "LoadSelectedTrackAndPlay", Some(n)) => {
                if let Some(id) = self.selected_track() {
                    self.controller_load(n, id, item == "LoadSelectedTrackAndPlay");
                }
                return None;
            }
            ("LoadSelectedTrack" | "LoadSelectedTrackAndPlay", None) if group == "[PreviewDeck1]" => {
                if let Some(id) = self.selected_track() {
                    self.load_preview(id, item == "LoadSelectedTrackAndPlay");
                }
                return None;
            }
            ("toggle_recording", _) if group == "[Recording]" => {
                self.toggle_recording();
                return None;
            }
            ("start" | "pause", _) if group == "[Recording]" => {
                self.recording_key(item == "start");
                return None;
            }
            (_, Some(n)) if item.starts_with("rekordcraft_") => return self.run_deck_key(n, item),
            _ => {}
        }
        if let Some(k) = group.strip_prefix("[Sampler").and_then(|g| g.strip_suffix(']')).and_then(|k| k.parse::<usize>().ok()).filter(|k| (1..=16).contains(k)) {
            match item {
                "rekordcraft_play" => {
                    self.slot_press(k - 1, false);
                    return self.slot_gate(k - 1).then_some(Held::Slot(k - 1));
                }
                "rekordcraft_stop" => {
                    self.slot_press(k - 1, true);
                    return None;
                }
                _ => {}
            }
        }
        let unit = group.strip_prefix("[EffectRack1_EffectUnit").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=2).contains(n));
        if unit.is_some_and(|n| self.fx_unit_key(n - 1, item)) || (group == "[Master]" && self.crossfader_key(item)) {
            return None;
        }
        match group {
            "[App]" => self.run_app_key(item),
            "[Sequencer]" => self.sequencer_key(item),
            _ => {
                // A knob's steps first: a controller's surface has controls of those names, which
                // only controllers work.
                let pot = pot_action(group, item).filter(|(c, _)| matches!(c.behavior, Behavior::Pot { .. } | Behavior::AudioTaper { .. }));
                if let Some((c, f)) = pot {
                    f(&c);
                } else if let Some(c) = e().controls.find(group, item) {
                    press(&c, true);
                    return Some(Held::Control(c));
                } else if let Some((c, f)) = pot_action(group, item) {
                    f(&c);
                }
            }
        }
        None
    }

    fn run_app_key(&mut self, item: &str) {
        if self.more_app_keys(item) {
            return;
        }
        match item {
            "zoom_in" => self.zoom_waves(0.5),
            "zoom_out" => self.zoom_waves(2.0),
            "zoom_reset" => self.zoom_waves(0.0),
            // One function of rekordbox's for both.
            "toggle_layout" if self.is_split() => self.switch_window(),
            "toggle_layout" => {
                self.prefs.perf_browse = !self.prefs.perf_browse;
                self.save_prefs();
            }
            "link" => self.link_toggle(),
            "link_tap" => self.link_tap(),
            "link_up" => self.link_step(1),
            "link_down" => self.link_step(-1),
            "layout_2h" => self.set_perf_layout(false, false),
            "layout_4h" => self.set_perf_layout(true, false),
            "layout_2v" => self.set_perf_layout(false, true),
            "layout_4v" => self.set_perf_layout(true, true),
            "search_collection" => {
                self.set_view(crate::View::Collection);
                self.focus_search = true;
            }
            "search_list" => self.focus_search = true,
            "search_playlists" => self.search_playlists(),
            "split_screen" => self.toggle_split(),
            "show_in_finder" => {
                let ctx = self.ctx.clone();
                self.run_menu(&ctx, crate::menubar::Cmd::ShowInFinder);
            }
            "undo_load" => {
                if let Some((n, id)) = self.perf.replaced {
                    self.perf_load(n, id);
                }
            }
            "find_loaded" => {
                if let Some(id) = self.perf.last_loaded {
                    self.show_in_list(id);
                }
            }
            "new_playlist" => {
                let parent = self.open_folder();
                let ctx = self.ctx.clone();
                self.sidebar_action(&ctx, crate::sidebar::Action::NewNode { parent, folder: false });
            }
            "tag_list" => self.set_view(crate::View::TagList),
            "information" => self.toggle_side(Some(crate::browser::Side::Info)),
            "bold" => {
                self.prefs.settings.list_bold = !self.prefs.settings.list_bold;
                self.prefs.settings.apply(&self.ctx);
                self.save_prefs();
            }
            _ => {
                if let Some(what) = item.strip_prefix("mpl_") {
                    self.mpl_key(what);
                } else if let Some(b) = numbered(item, "sampler_bank_").filter(|b| (1..=4).contains(b)) {
                    self.prefs.perf_sampler_bank = b - 1;
                    self.save_prefs();
                }
            }
        }
    }

    /// Select track `id` in the list, in the collection if the open list lacks it.
    fn show_in_list(&mut self, id: u32) {
        if !self.visible_tracks().contains(&id) {
            self.set_view(crate::View::Collection);
        }
        self.list_scroll = self.visible_tracks().iter().position(|r| *r == id);
        self.selection = [id].into_iter().collect();
        self.anchor = Some(id);
    }

    fn run_deck_key(&mut self, n: u8, item: &str) -> Option<Held> {
        let i = usize::from(n - 1);
        if self.more_deck_keys(i, item) {
            return None;
        }
        let c = self.perf.decks[i].c();
        match item {
            "rekordcraft_sequence_load" => self.sequence_load(n),
            "rekordcraft_slicer_capture" => self.slicer_capture(n),
            "rekordcraft_next_track" | "rekordcraft_prev_track" => {
                let rows = self.visible_tracks();
                let to = match self.perf.decks[i].track.and_then(|id| rows.iter().position(|r| *r == id)) {
                    Some(k) if item == "rekordcraft_next_track" => rows.get(k + 1),
                    Some(k) => k.checked_sub(1).and_then(|k| rows.get(k)),
                    None => rows.first(),
                };
                if let Some(id) = to.copied().filter(|id| self.perf_load(n, *id)) {
                    self.selection = [id].into_iter().collect();
                    self.anchor = Some(id);
                }
            }
            "rekordcraft_instant_double" => {
                // The sync master's track if it can be, else that of a deck that plays.
                let decks = if self.perf_four() { 4 } else { 2 };
                let mut from: Vec<u8> = (1..=decks).filter(|d| *d != n && self.perf.decks[usize::from(*d) - 1].player.is_ready()).collect();
                let rank = |d: &u8| {
                    let d = &self.perf.decks[usize::from(*d) - 1];
                    (!d.c().p.sync_leader.get_bool(), !d.player.is_playing())
                };
                from.sort_by_key(rank);
                if let Some(from) = from.first() {
                    self.instant_double(n, *from);
                }
            }
            "rekordcraft_sync_master" => e().set(&c.p.sync_leader, if c.p.sync_leader.get_bool() { 0.0 } else { 1.0 }),
            "rekordcraft_tempo_range" => next_range(c),
            "rekordcraft_key_up" => self.key_pad(i, KeyPad::Up),
            "rekordcraft_key_down" => self.key_pad(i, KeyPad::Down),
            "rekordcraft_key_reset" => self.key_pad(i, KeyPad::Reset),
            "rekordcraft_key_sync" => self.key_pad(i, KeyPad::Sync),
            "rekordcraft_metronome" => self.perf.decks[i].grid.metronome ^= true,
            "rekordcraft_metronome_volume" => {
                let s = &mut self.prefs.settings;
                s.click_level = (s.click_level.min(2) + 1) % 3;
                audio::CLICK_LEVEL.store(s.click_level, std::sync::atomic::Ordering::Relaxed);
                self.save_prefs();
            }
            "rekordcraft_grid_center" => self.key_grid(i, |s, k, t| an::set_downbeat(s, k, t)),
            "rekordcraft_grid_right" => self.key_grid(i, |s, k, _| an::shift_sections(s, k, 5.0)),
            "rekordcraft_grid_left" => self.key_grid(i, |s, k, _| an::shift_sections(s, k, -5.0)),
            "rekordcraft_grid_widen" | "rekordcraft_grid_narrow" => {
                let by = if item.ends_with("widen") { -0.01 } else { 0.01 };
                self.key_grid(i, |s, k, t| {
                    let bpm = s[k].bpm + by;
                    an::set_section_bpm(s, k, t, bpm)
                });
            }
            "rekordcraft_grid_halve" | "rekordcraft_grid_double" => {
                let by = if item.ends_with("halve") { 0.5 } else { 2.0 };
                self.key_grid(i, |s, k, t| {
                    let bpm = s[k].bpm * by;
                    an::set_section_bpm(s, k, t, bpm)
                });
            }
            "rekordcraft_drum_bank_a" => self.drum_control(n, Drum::Bank(false), true),
            "rekordcraft_drum_bank_b" => self.drum_control(n, Drum::Bank(true), true),
            "rekordcraft_grid_panel" => self.perf.decks[i].grid_tab = true,
            "rekordcraft_pad_panel" => self.perf.decks[i].grid_tab = false,
            "rekordcraft_page_next" | "rekordcraft_page_back" => {
                let next = item.ends_with("next");
                let d = &self.perf.decks[i];
                match (d.pad_mode, d.padfx_bank) {
                    (PadMode::PadFx, bank) => self.padfx_beat(i, bank, next),
                    (mode, _) => self.pad_page(i, mode, next),
                }
            }
            _ => {
                if let Some(mode) = numbered(item, "rekordcraft_pad_mode_") {
                    self.controller_pad_mode(n, mode);
                } else if let Some(k) = numbered(item, "rekordcraft_pad_").filter(|k| (1..=8).contains(k)) {
                    self.controller_pad(n, PadKind::Screen, k - 1, true);
                    return Some(Held::Pad(n, k - 1));
                } else if let Some(k) = numbered(item, "rekordcraft_memory_call_").filter(|k| *k > 0) {
                    if let Some(cue) = self.memory_cues(i).get(usize::from(k) - 1).cloned().filter(|_| self.perf.decks[i].player.is_ready()) {
                        self.call_memory_cue(i, &cue);
                    }
                } else if let Some(k) = numbered(item, "rekordcraft_memory_").filter(|k| (1..=4).contains(k)) {
                    self.memory_pad(i, k - 1);
                } else if let Some(k) = numbered(item, "rekordcraft_drum_swap_").filter(|k| (1..=4).contains(k)) {
                    self.drum_control(n, Drum::Swap(k - 1), true);
                } else if let Some(k) = numbered(item, "rekordcraft_active_part_").filter(|k| (1..=4).contains(k)) {
                    self.stem_part(i, usize::from(k) - 1);
                }
            }
        }
        None
    }

    /// An edit of deck `i`'s beat grid, as GRID EDIT's buttons make it.
    pub(super) fn key_grid(&mut self, i: usize, op: impl FnOnce(&mut Vec<an::GridSection>, usize, f64)) {
        let d = &self.perf.decks[i];
        let pos = d.player.position_s();
        if !d.player.is_ready() || d.track.is_none_or(|id| self.analysis_for(id).is_none()) {
            return;
        }
        self.swap_grid_state(i);
        if !self.grid_locked() {
            self.grid_op(pos, op);
        }
        self.swap_grid_state(i);
    }

    /// Preferences › Keyboard in PERFORMANCE mode: the mapping in use and its keys.
    pub(crate) fn page_perf_keys(&mut self, ui: &mut egui::Ui) {
        self.take_key(ui);
        self.key_map_row(ui);
        self.read_keys();
        let binds = self.perf.keys.binds.clone();
        egui::Frame::new().fill(Color32::from_gray(0x10)).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (cat, functions) in FUNCTIONS.iter() {
                egui::CollapsingHeader::new(egui::RichText::new(cat).strong().color(Color32::WHITE)).id_salt(("key-category", cat)).show(ui, |ui| {
                    for f in functions {
                        self.key_row(ui, f, &binds);
                    }
                });
            }
        });
    }

    /// The key pressed while the page asks for one.
    fn take_key(&mut self, ui: &egui::Ui) {
        let Some(Ask::Key { group, item, old, taken, refused }) = &mut self.perf.keys.ask else { return };
        let Some((key, m)) = ui.input(|i| {
            i.events.iter().find_map(|ev| match ev {
                egui::Event::Key { key, physical_key, modifiers, pressed: true, repeat: false } => Some((physical_key.unwrap_or(*key), *modifiers)),
                _ => None,
            })
        }) else {
            return;
        };
        let combo = Combo::new(key, m);
        if key == Key::Escape && m.is_none() {
            self.perf.keys.ask = None;
            return;
        }
        *refused = !combo.allowed();
        *taken = None;
        if *refused {
            return;
        }
        let maps = &mut self.prefs.settings.perf_keys;
        match parse_keys(maps.text()).iter().find(|b| b.combo == combo && !(b.group == *group && b.item == *item)) {
            Some(b) => *taken = Some((combo, name_of(&b.group, &b.item))),
            None => {
                maps.assign(group, item, *old, combo);
                self.perf.keys.ask = None;
            }
        }
    }

    /// A function with its keys: a click on one changes or removes it, + adds one.
    fn key_row(&mut self, ui: &mut egui::Ui, f: &Function, binds: &[KeyBind]) {
        let mut ask = None;
        ui.push_id((&f.group, &f.item), |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&f.name).color(Color32::from_gray(0xd0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("+").on_hover_text("Adds a new key-mapping").clicked() {
                        ask = Some(None);
                    }
                    for b in binds.iter().rev().filter(|b| b.group == f.group && b.item == f.item) {
                        ui.menu_button(egui::RichText::new(b.combo.label()).color(Color32::WHITE), |ui| {
                            if ui.button("Change this key-mapping").clicked() {
                                ask = Some(Some(b.combo));
                                ui.close();
                            }
                            if ui.button("Remove this key-mapping").clicked() {
                                self.prefs.settings.perf_keys.remove(b);
                                ui.close();
                            }
                        });
                    }
                });
            });
        });
        if let Some(old) = ask {
            self.perf.keys.ask = Some(Ask::Key { group: f.group.clone(), item: f.item.clone(), old, taken: None, refused: false });
        }
        let Some(Ask::Key { group, item, old, taken, refused }) = &self.perf.keys.ask else { return };
        if *group != f.group || *item != f.item {
            return;
        }
        let (mut close, mut assign) = (false, None);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            let text = match taken {
                Some((combo, name)) => format!("{} is already assigned to \"{name}\". Re-assign it?", combo.label()),
                None if *refused => "This key needs ⌘, Ctrl or Alt with it. Press another one, or Esc to cancel.".into(),
                None => "Please press a key combination now… (Esc: cancel)".to_string(),
            };
            ui.label(egui::RichText::new(text).color(theme::ACCENT));
            if let Some((combo, _)) = taken {
                if ui.button("Re-assign").clicked() {
                    assign = Some((group.clone(), item.clone(), *old, *combo));
                }
            }
            close = ui.button("Cancel").clicked();
        });
        if let Some((group, item, old, combo)) = assign {
            self.prefs.settings.perf_keys.assign(&group, &item, old, combo);
            close = true;
        }
        if close {
            self.perf.keys.ask = None;
        }
    }

    /// The mapping in use, and what can be done with it: the presets can be changed and copied,
    /// but not renamed or deleted.
    fn key_map_row(&mut self, ui: &mut egui::Ui) {
        let maps = &mut self.prefs.settings.perf_keys;
        let now = maps.current().to_string();
        let own = preset(&now).is_none();
        ui.horizontal(|ui| {
            ui.label("Key Mappings");
            egui::ComboBox::from_id_salt("key-mapping").width(220.0).selected_text(&now).show_ui(ui, |ui| {
                for name in maps.names() {
                    if ui.selectable_label(name == now, &name).clicked() {
                        maps.current = name;
                        self.perf.keys.ask = None;
                    }
                }
            });
            if ui.button("Copy").on_hover_text("Copy Key Mapping").clicked() {
                self.perf.keys.ask = Some(Ask::Name { copy: true, text: now.replace(" (Preset)", " (Copy)"), refused: false });
            }
            if ui.add_enabled(own, egui::Button::new("Rename")).on_hover_text("Rename Key Mapping").clicked() {
                self.perf.keys.ask = Some(Ask::Name { copy: false, text: now.clone(), refused: false });
            }
            if ui.add_enabled(own, egui::Button::new("Delete")).on_hover_text("Delete Key Mapping").clicked() {
                self.perf.keys.ask = Some(Ask::Delete);
            }
            if ui.button("Import").on_hover_text("Import Key Mapping").clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter("Key mapping", &["mappings", "cfg"]).pick_file() {
                    self.status = import(maps, &f);
                }
            }
            if ui.button("Export").on_hover_text("Export Key Mapping").clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter("Key mapping", &["cfg"]).set_file_name(format!("{now}.cfg")).save_file() {
                    self.status = match std::fs::write(&f, maps.text()) {
                        Ok(()) => format!("Key mapping saved to {}", f.display()),
                        Err(err) => format!("Export Key Mapping failed: {err}"),
                    };
                }
            }
        });
        let mut done = false;
        match &mut self.perf.keys.ask {
            Some(Ask::Name { copy, text, refused }) => {
                ui.horizontal(|ui| {
                    ui.label(if *copy { "New Key Mapping Name:" } else { "Enter new key mapping name." });
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(220.0));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                        done = true;
                    } else if ui.button("OK").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                        done = if *copy {
                            let keys = maps.text().to_string();
                            maps.add(text, keys)
                        } else {
                            maps.rename(text)
                        };
                        *refused = !done;
                    }
                    done |= ui.button("Cancel").clicked();
                    if *refused {
                        ui.colored_label(Color32::LIGHT_RED, "Another name is needed: this one is empty or taken.");
                    }
                });
            }
            Some(Ask::Delete) => {
                ui.horizontal(|ui| {
                    ui.label(format!("Are you sure you want to delete the [{now}]?"));
                    if ui.button("Delete").clicked() {
                        maps.delete();
                        done = true;
                    }
                    done |= ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
                });
            }
            _ => {}
        }
        if done {
            self.perf.keys.ask = None;
        }
    }
}

/// Take in a mapping file; what to tell the user comes back.
fn import(maps: &mut KeyMaps, file: &std::path::Path) -> String {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(err) => return format!("Import Key Mapping failed: {err}"),
    };
    let mut stem = file.file_stem().map_or("Key mapping".into(), |s| s.to_string_lossy().trim().to_string());
    let mut lacking = 0;
    let keys = match rekordcraft_core::rbkeys::parse(&text) {
        Some(m) if m.keys.is_empty() => return format!("Import Key Mapping failed: rekordbox writes no keys into \"{}\", as nobody changed them.", m.name),
        Some(m) => {
            let keys = from_rekordbox(&m.keys);
            lacking = m.keys.len() - keys.len();
            // A preset's name stays the preset's.
            let name = m.name.trim().replace(" (Preset)", " (rekordbox)");
            if !name.is_empty() {
                stem = name;
            }
            keys
        }
        None => parse_keys(&text),
    };
    if keys.is_empty() {
        return "Import Key Mapping failed: there are no keys in the file.".into();
    }
    let name = (1..).map(|k| if k == 1 { stem.clone() } else { format!("{stem} {k}") }).find(|n| !maps.has(n) && !n.is_empty()).unwrap_or_default();
    maps.add(&name, to_text(&keys));
    let left_out = if lacking > 0 { format!(", {lacking} left out (functions rekordcraft lacks)") } else { String::new() };
    format!("Key mapping \"{name}\" imported: {} keys{left_out}", keys.len())
}

/// The keys of one of rekordbox's mappings that are for functions rekordcraft has.
fn from_rekordbox(keys: &[(u32, String)]) -> Vec<KeyBind> {
    let mut out: Vec<KeyBind> = Vec::new();
    for (id, key) in keys {
        let (Some((group, item)), Some(combo)) = (rekordbox_command(*id), rekordbox_key(key)) else { continue };
        let listed = FUNCTIONS.iter().any(|c| c.1.iter().any(|f| f.group == group && f.item == item));
        if listed && combo.allowed() && !out.iter().any(|b| b.combo == combo) {
            out.push(KeyBind { combo, group, item });
        }
    }
    // One group after another, as a mapping's text has them.
    let mut groups: Vec<String> = Vec::new();
    for b in &out {
        if !groups.contains(&b.group) {
            groups.push(b.group.clone());
        }
    }
    out.sort_by_key(|b| groups.iter().position(|g| *g == b.group));
    out
}

/// `ctrl + shift + cursor left`, as rekordbox writes a key.
fn rekordbox_key(text: &str) -> Option<Combo> {
    let mut rest = text.trim();
    let mut spec = String::new();
    while let Some((m, after)) = rest.split_once(" + ") {
        spec.push_str(match m {
            "ctrl" => "Control+",
            "command" => "Ctrl+",
            "option" | "alt" => "Alt+",
            "shift" => "Shift+",
            _ => return None,
        });
        rest = after.trim_start();
    }
    spec.push_str(match rest {
        "spacebar" => "Space",
        "cursor left" => "Left",
        "cursor right" => "Right",
        "cursor up" => "Up",
        "cursor down" => "Down",
        "page up" => "PageUp",
        "page down" => "PageDown",
        "return" => "Return",
        "home" => "Home",
        "end" => "End",
        "insert" => "Insert",
        k => k,
    });
    parse_combo(&spec)
}

/// The function rekordbox's command `id` is here; not all of them are in rekordcraft. A deck's
/// commands are 3000 (hexadecimal) up, 100 apart for each deck.
pub(super) fn rekordbox_command(id: u32) -> Option<(String, String)> {
    let at = |group: &str, item: &str| Some((group.to_string(), item.to_string()));
    let app = |item: &str| at("[App]", item);
    // The deck of commands that are repeated for each.
    let deck = (id >> 8 & 0xf) + 1;
    let load = |n: u32, item: &str| at(&format!("[Channel{n}]"), item);
    match id {
        0x3000..=0x33ff => {
            let zoom = match id & 0xff {
                0 => Some("zoom_in"),
                1 => Some("zoom_out"),
                2 => Some("zoom_reset"),
                _ => None,
            };
            zoom.map_or_else(|| load(deck, &rekordbox_deck_command(id & 0xff)?), app)
        }
        0x400d => app("show_in_finder"),
        0x4010 => app("auto_analysis_on"),
        0x4011 => app("auto_analysis_off"),
        0x500e => app("renumber"),
        0x500a => app("new_playlist"),
        0x7000 => app("search_collection"),
        0x7001 => at("[PreviewDeck1]", "start_stop"),
        0x7003 => app("search_list"),
        0x7005 => app("search_playlists"),
        0xb044 => app("layout_2h"),
        0xb045 => app("layout_4h"),
        0xb046 => app("layout_2v"),
        0xb047 => app("layout_4v"),
        0xb048..=0xb049 => app("layout_browse"),
        0xb04a..=0xb04b => app("hide_pads"),
        0xb04c => app("split_screen"),
        0xb04d => app("toggle_layout"),
        0xb04e => app("full_screen"),
        0xb103 => app("information"),
        0xb108 => app("category_filter"),
        0xb109 => app("track_filter"),
        0xb10a => app("shortcuts"),
        0xb10b..=0xb112 => app(&format!("shortcut_open_{}", id - 0xb10a)),
        0xb113..=0xb11a => app(&format!("shortcut_add_{}", id - 0xb112)),
        0xb11b => app("tag_list"),
        0xb11c => app("tag_list_add"),
        0xb11d..=0xb11f => app(&format!("palette_bank_{}", id - 0xb11c)),
        0xb120..=0xb123 => app(&format!("palette_open_{}", id - 0xb11f)),
        0xb124..=0xb127 => app(&format!("palette_add_{}", id - 0xb123)),
        0xb129..=0xb12c => load(id - 0xb128, "LoadSelectedTrack"),
        // Left Deck and Right Deck.
        0xb12d..=0xb12e => load(id - 0xb12c, "LoadSelectedTrack"),
        0xb12f..=0xb132 => load(id - 0xb12e, "rekordcraft_instant_double"),
        0xb133..=0xb134 => load(id - 0xb132, "rekordcraft_instant_double"),
        0xb135 => app("related"),
        0xb137 => app("undo_load"),
        0xb138 => app("bold"),
        0xb139 => app("find_loaded"),
        0xb13a => app("suggestion"),
        0xb13b => app("suggestion_panel"),
        0xb13d => app("request_catalog"),
        0xb13e => app("request_catalog_add"),
        0xcb00 => app("link"),
        0xcb01 => app("link_tap"),
        0xcb02 => app("link_up"),
        0xcb03 => app("link_down"),
        0xd000 => at("[Master]", "crossfader_down_small"),
        0xd001 => at("[Master]", "crossfader_down"),
        0xd003 => at("[Master]", "crossfader_up_small"),
        0xd004 => at("[Master]", "crossfader_up"),
        0xd002 => at("[Master]", "crossfader_down_large"),
        0xd005 => at("[Master]", "crossfader_up_large"),
        0xd010..=0xd01e | 0xd110..=0xd11e | 0xd210..=0xd21e | 0xd310..=0xd31e => load(deck, match id & 0xff {
            0x10 => "rekordcraft_trim_up_small",
            0x11 => "rekordcraft_trim_up_large",
            0x12 => "rekordcraft_trim_down_small",
            0x13 => "rekordcraft_trim_down_large",
            0x14 => "pfl",
            0x15 => "rekordcraft_fader_up_small",
            0x16 => "rekordcraft_fader_up_medium",
            0x17 => "rekordcraft_fader_up_large",
            0x18 => "rekordcraft_fader_down_small",
            0x19 => "rekordcraft_fader_down_medium",
            0x1a => "rekordcraft_fader_down_large",
            0x1b => "rekordcraft_auto_gain_up_small",
            0x1c => "rekordcraft_auto_gain_up_large",
            0x1d => "rekordcraft_auto_gain_down_small",
            _ => "rekordcraft_auto_gain_down_large",
        }),
        0xd0f0 => at("[Recording]", "toggle_recording"),
        0xd0f3 => at("[Recording]", "start"),
        0xd0f4 => at("[Recording]", "pause"),
        0xe000..=0xe028 | 0xe100..=0xe128 => rekordbox_fx_command(deck, id & 0xff),
        0xf000..=0xf00f => at(&format!("[Sampler{}]", id - 0xefff), "rekordcraft_play"),
        0xf010..=0xf01f => at(&format!("[Sampler{}]", id - 0xf00f), "rekordcraft_stop"),
        0xf020..=0xf023 => app(&format!("sampler_bank_{}", id - 0xf01f)),
        0xf028 => app("sampler_quantize"),
        0xf029 => app("sampler_sync"),
        0xf02a => app("sampler_master"),
        0xf03c => at("[Sequencer]", "record"),
        0xf03d => at("[Sequencer]", "play"),
        0xf03e => at("[Sequencer]", "save"),
        0xf03f => at("[Sequencer]", "previous"),
        0xf040 => at("[Sequencer]", "next"),
        0xf042 => at("[Sequencer]", "delete"),
        0xf044 => at("[Sequencer]", "mute"),
        0xf045 => at("[Sequencer]", "erase"),
        0xf046..=0xf049 => load(id - 0xf045, "rekordcraft_sequence_load"),
        _ => None,
    }
}

/// Command `id` of FX unit `unit`.
fn rekordbox_fx_command(unit: u32, id: u32) -> Option<(String, String)> {
    let whole = |item: &str| Some((format!("[EffectRack1_EffectUnit{unit}]"), item.to_string()));
    let slot = |k: u32, item: &str| Some((format!("[EffectRack1_EffectUnit{unit}_Effect{k}]"), item.to_string()));
    match id {
        0x00..=0x03 => whole(&format!("group_[Channel{}]_enable", id + 1)),
        0x04 => whole("group_[Sampler]_enable"),
        0x05 => whole("group_[Master]_enable"),
        0x06 => whole("rekordcraft_single"),
        0x07..=0x09 => slot(id - 6, "next_effect"),
        0x0a..=0x0c => slot(id - 9, "enabled"),
        0x0d..=0x12 => slot((id - 0x0d) / 2 + 1, if id % 2 == 1 { "meta_up_small" } else { "meta_down_small" }),
        0x15 => whole("rekordcraft_release_next"),
        0x16 => whole("rekordcraft_release_fire"),
        0x17 => whole("rekordcraft_release_up"),
        0x18 => whole("rekordcraft_release_down"),
        0x19..=0x1c => Some(("[App]".into(), format!("cfx_{}", id - 0x18))),
        0x1d..=0x22 => slot((id - 0x1d) / 2 + 1, if id % 2 == 1 { "beats_up" } else { "beats_down" }),
        // The single mode's: the first slot's here.
        0x23 => slot(1, "beats_up"),
        0x24 => slot(1, "beats_down"),
        0x25..=0x28 => Some(("[App]".into(), format!("stem_fx_{}", [2, 1, 4, 3][id as usize - 0x25]))),
        _ => None,
    }
}

/// A deck's function by the last two digits of its command.
fn rekordbox_deck_command(id: u32) -> Option<String> {
    let beatloop = |power: i32| Some(format!("beatloop_{}_toggle", 2f64.powi(power)));
    let hotcue = |k: u32, what: &str| format!("hotcue_{k}_{what}");
    let jump = |k: u32, side: &str| format!("beatjump_{}_{side}", ["0.5", "1", "2", "4", "8", "16", "32"][k as usize]);
    let mode = |name: &str| PAD_MODES.iter().find(|m| m.0 == name).map(|m| format!("rekordcraft_pad_mode_{}", m.1));
    let item = match id {
        0x06 => "play",
        0x07 => "cue_default",
        0x08 => "fwd",
        0x09 => "back",
        0x0a => "loop_in",
        0x0b => "loop_out",
        0x0c => "reloop_toggle",
        0x0d..=0x17 => return beatloop(id as i32 - 0x12),
        0xbf => return beatloop(-6),
        0xc0..=0xc3 => return beatloop(id as i32 - 0xba),
        0x18 => "loop_halve",
        0x19 => "loop_double",
        0x1a => "rekordcraft_next_track",
        0x1b => "rekordcraft_prev_track",
        0x1c => "quantize",
        0x1e..=0x20 => return Some(hotcue(id - 0x1d, "activate")),
        0x54 => return Some(hotcue(4, "activate")),
        0x7f..=0x8a => return Some(hotcue(id - 0x7a, "activate")),
        0x21..=0x23 => return Some(hotcue(id - 0x20, "clear")),
        0x55 => return Some(hotcue(4, "clear")),
        0x8b..=0x96 => return Some(hotcue(id - 0x86, "clear")),
        0x24 => "rekordcraft_memory_3",
        0x25..=0x2e => return Some(format!("rekordcraft_memory_call_{}", id - 0x24)),
        0x2f..=0x38 => return Some(format!("rekordcraft_memory_delete_{}", id - 0x2e)),
        0x39 => "rekordcraft_memory_1",
        0x3a => "rekordcraft_memory_2",
        0x3b => "rekordcraft_memory_4",
        0x3f => "rekordcraft_memory_panel",
        0x43 => "rekordcraft_grid_right",
        0x44 => "rekordcraft_grid_left",
        0x45 => "rekordcraft_grid_center",
        0x46 => "rekordcraft_grid_widen",
        0x47 => "rekordcraft_grid_narrow",
        0x48 => "rekordcraft_grid_whole",
        0x49 => "rekordcraft_grid_from",
        0x4a => "rekordcraft_grid_tap",
        0x4b => "sync_enabled",
        0x4c => "rekordcraft_sync_master",
        0x4d => "keylock",
        0x4e => "rate_set_zero",
        0x4f => "rate_temp_up",
        0x50 => "rate_temp_down",
        0x56 => "rekordcraft_grid_lock",
        0x57 => "start",
        0x58 => "slip_enabled",
        0x59 => "rekordcraft_tempo_range",
        0x5a => "rate_perm_up_small",
        0x5b => "rate_perm_up",
        0x5c => "rekordcraft_tempo_up_large",
        0x5d => "rate_perm_down_small",
        0x5e => "rate_perm_down",
        0x5f => "rekordcraft_tempo_down_large",
        0x60 => "reverse",
        0x61 => "reverseroll",
        0x63 => return mode("Hot Cue"),
        0x64 => return mode("Pad FX 1"),
        0x65 => return mode("Pad FX 2"),
        0x66 => return mode("Beat Jump"),
        0x69 => return mode("Slicer"),
        0x6a => return mode("Slicer Loop"),
        0xb7 => return mode("Sequence Call"),
        0xbd => return mode("Keyboard"),
        0xbe => return mode("Beat Loop"),
        0xc7 => return mode("Key Shift"),
        0xe3 => return mode("Sample Scratch"),
        0xf3 => return mode("Stems"),
        0x6b..=0x72 => return Some(format!("rekordcraft_pad_{}", id - 0x6a)),
        0x7b => "rekordcraft_page_back",
        0x7c => "rekordcraft_page_next",
        0x97..=0x9d => return Some(jump(id - 0x97, "forward")),
        0x9e..=0xa4 => return Some(jump(id - 0x9e, "backward")),
        0xa5 => "beatloop_toggle",
        0xa6 => "rekordcraft_metronome",
        0xa7 => "rekordcraft_metronome_volume",
        0xa8 => "rekordcraft_grid_right_large",
        0xa9 => "rekordcraft_grid_left_large",
        0xaa => "rekordcraft_grid_widen_large",
        0xab => "rekordcraft_grid_narrow_large",
        0xac => "rekordcraft_grid_halve",
        0xad => "rekordcraft_grid_double",
        0xae => "rekordcraft_pad_panel",
        0xaf => "rekordcraft_grid_panel",
        0xb8 => "rekordcraft_auto_cue",
        0xb9 => "rekordcraft_key_up",
        0xba => "rekordcraft_key_down",
        0xbb => "rekordcraft_key_reset",
        0xbc => "rekordcraft_key_sync",
        0xc5 => "rekordcraft_grid_undo",
        0xc6 => "rekordcraft_grid_redo",
        0xc8..=0xd1 => return Some(format!("rekordcraft_memory_loop_{}", id - 0xc7)),
        0xd2..=0xe1 => return Some(format!("rekordcraft_hotcue_loop_{}", id - 0xd1)),
        0xe5 => "rekordcraft_active_part_2",
        0xe6 => "rekordcraft_active_part_1",
        0xe7 => "rekordcraft_active_part_4",
        0xf2 => "rekordcraft_active_part_3",
        0xec => "rekordcraft_drum_bank_a",
        0xed => "rekordcraft_drum_bank_b",
        0xee..=0xf1 => return Some(format!("rekordcraft_drum_swap_{}", id - 0xed)),
        _ => return None,
    };
    Some(item.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(preset: usize) -> Vec<KeyBind> {
        parse_keys(&PRESETS[preset].keys)
    }

    fn find(keys: &[KeyBind], group: &str, item: &str) -> Combo {
        keys.iter().find(|b| b.group == group && b.item == item).unwrap_or_else(|| panic!("{group} {item}")).combo
    }

    const PLAIN: Combo = Combo { key: Key::A, shift: false, ctrl: false, alt: false, cmd: false };

    #[test]
    fn the_presets_parse() {
        let k = keys(0);
        assert_eq!(find(&k, "[Channel1]", "play"), Combo { key: Key::Z, ..PLAIN });
        assert_eq!(find(&k, "[Channel2]", "hotcue_3_clear"), Combo { key: Key::Num8, shift: true, ctrl: true, ..PLAIN });
        assert_eq!(find(&k, "[Channel2]", "loop_double"), Combo { key: Key::Semicolon, shift: true, ..PLAIN });
        assert_eq!(find(&k, "[Recording]", "toggle_recording"), Combo { key: Key::Enter, ctrl: true, ..PLAIN });
        assert_eq!(find(&k, "[App]", "zoom_reset"), Combo { key: Key::Equals, shift: true, ..PLAIN });
        let k = keys(1);
        assert_eq!(find(&k, "[Channel1]", "play"), Combo { key: Key::W, ..PLAIN });
        assert_eq!(find(&k, "[Channel2]", "hotcue_5_clear"), Combo { key: Key::Num0, shift: true, cmd: MAC, ctrl: !MAC, ..PLAIN });
        assert_eq!(find(&k, "[Channel2]", "keylock"), Combo { key: Key::F10, ..PLAIN });
        let k = keys(2);
        assert_eq!(find(&k, "[Channel2]", "cue_default"), Combo { key: Key::Semicolon, ..PLAIN });
        // Shift+@ is Shift and the 2 key.
        assert_eq!(find(&k, "[Channel1]", "loop_in_goto"), Combo { key: Key::Num2, shift: true, ..PLAIN });
        assert_eq!(find(&k, "[Recording]", "toggle_recording"), Combo { key: Key::R, cmd: MAC, ctrl: !MAC, ..PLAIN });
        for (p, text) in PRESETS.iter().enumerate() {
            let lines = text.keys.lines().filter(|l| !l.trim().is_empty() && !l.starts_with(['/', '['])).count();
            let k = keys(p);
            assert_eq!(k.len(), lines, "every line of {} is a key", text.name);
            for (i, a) in k.iter().enumerate() {
                assert!(a.combo.allowed(), "{a:?}");
                // Off a Mac, Ctrl and Control are one key.
                assert!(k[i + 1..].iter().all(|b| a.combo != b.combo), "{a:?} is on two functions");
            }
            assert_eq!(parse_keys(&to_text(&k)), k, "written and read back");
        }
    }

    #[test]
    fn every_key_is_written_and_read_back() {
        for key in Key::ALL {
            for (shift, ctrl, alt) in [(false, false, false), (true, true, true)] {
                let c = Combo { key: *key, shift, ctrl, alt, cmd: false };
                assert_eq!(parse_combo(&c.spec()), Some(c), "{}", c.spec());
            }
        }
    }

    #[test]
    fn every_key_and_function_does_something() {
        let (engine, _core) = rekordcraft_engine::Engine::offline();
        let listed: Vec<&Function> = FUNCTIONS.iter().flat_map(|c| &c.1).collect();
        for (i, f) in listed.iter().enumerate() {
            assert!(!listed[i + 1..].iter().any(|g| g.group == f.group && g.item == f.item), "{} {} is listed twice", f.group, f.item);
            let app = f.group == "[App]" || f.group == "[Sequencer]" || f.item.starts_with("rekordcraft_") || f.item.starts_with("LoadSelected") || f.item == "toggle_recording";
            let more = matches!(f.item.as_str(), "start" | "pause") && f.group == "[Recording]" || f.item.starts_with("crossfader_");
            let base = ["_up_small", "_down_small", "_up", "_down", "_set_zero"].iter().find_map(|s| f.item.strip_suffix(s)).unwrap_or(&f.item);
            assert!(app || more || engine.controls.find(&f.group, &f.item).is_some() || engine.controls.find(&f.group, base).is_some(), "{} {}", f.group, f.item);
        }
        for b in (0..PRESETS.len()).flat_map(keys) {
            assert!(listed.iter().any(|f| f.group == b.group && f.item == b.item), "{} {} cannot be changed", b.group, b.item);
        }
    }

    #[test]
    fn mappings_are_changed_copied_renamed_and_deleted() {
        let mut m = KeyMaps::default();
        let z = Combo { key: Key::Z, ..PLAIN };
        let f5 = Combo { key: Key::F5, ..PLAIN };
        let on = |m: &KeyMaps, c: Combo| parse_keys(m.text()).into_iter().filter(|b| b.combo == c).map(|b| b.group + &b.item).collect::<Vec<_>>();
        // Changed, added, and taken from another function.
        m.assign("[Channel1]", "play", Some(z), f5);
        assert_eq!((on(&m, z).len(), on(&m, f5)), (0, vec!["[Channel1]play".to_string()]));
        m.assign("[Channel1]", "play", None, z);
        assert_eq!((on(&m, z).len(), on(&m, f5).len()), (1, 1));
        m.assign("[Channel3]", "play", None, z);
        assert_eq!(on(&m, z), ["[Channel3]play"]);
        // A key put where the function has it already.
        m.assign("[Channel3]", "play", None, z);
        assert_eq!(on(&m, z).len(), 1);
        m.remove(&KeyBind { combo: z, group: "[Channel3]".into(), item: "play".into() });
        assert!(on(&m, z).is_empty());
        // A preset is neither renamed nor deleted, only copied.
        assert!(!m.rename("Mine"));
        m.delete();
        assert_eq!(m.current(), "Performance 1 (Preset)");
        let text = m.text().to_string();
        assert!(!m.add("Mixxx (Preset)", text.clone()) && !m.add("  ", text.clone()) && m.add("Mine", text));
        assert_eq!(m.current(), "Mine");
        assert_eq!(on(&m, f5).len(), 1, "a copy of the changed keys");
        assert!(m.rename("Club") && !m.rename("None (Preset)"));
        assert_eq!(m.current(), "Club");
        // Kept over a restart.
        let back: KeyMaps = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        // Reset leaves the user's mapping, and brings a preset back.
        m.reset();
        assert!(m.has("Club") && m.current() == "Performance 1 (Preset)" && on(&m, f5).len() == 1);
        m.reset();
        assert_eq!(on(&m, z), ["[Channel1]play"]);
        m.current = "Club".into();
        m.delete();
        assert!(!m.has("Club"));
    }

    fn key(key: Key, pressed: bool, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
    }

    fn send(app: &mut App, events: Vec<egui::Event>) -> usize {
        let ctx = egui::Context::default();
        let mut left = 0;
        let out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            app.handle_shortcuts(ui.ctx());
            left = ui.input(|i| i.events.len());
        });
        drop(out);
        left
    }

    #[test]
    fn keys_work_the_deck_and_its_pads() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let mut app = App::test_app();
        app.prefs.mode = Mode::Performance;
        let c = app.perf.decks[0].c();
        for x in [&c.p.sync_leader, &c.pfl, &c.p.slip_enabled] {
            e().set(x, 0.0);
        }
        let none = Modifiers::NONE;
        // CUE is held with the key, and let go though Shift came down meanwhile.
        assert_eq!(send(&mut app, vec![key(Key::A, true, none)]), 0, "nobody else gets the key");
        assert!(c.cue_default.get_bool());
        send(&mut app, vec![key(Key::A, false, Modifiers::SHIFT)]);
        assert!(!c.cue_default.get_bool());
        // A pad mode and a pad, on keys of the user's.
        let maps = &mut app.prefs.settings.perf_keys;
        maps.assign("[Channel1]", "rekordcraft_pad_mode_14", None, Combo { key: Key::F5, ..PLAIN });
        maps.assign("[Channel1]", "rekordcraft_pad_mode_1", None, Combo { key: Key::F6, ..PLAIN });
        maps.assign("[Channel1]", "rekordcraft_pad_2", None, Combo { key: Key::F7, ..PLAIN });
        maps.assign("[Channel3]", "rekordcraft_pad_mode_4", None, Combo { key: Key::F8, ..PLAIN });
        send(&mut app, vec![key(Key::F5, true, none)]);
        assert!(app.perf.decks[0].pad_mode == PadMode::Scratch);
        send(&mut app, vec![key(Key::F6, true, none), key(Key::F7, true, none)]);
        let hot = &c.p.hotcues[1].activate;
        assert!(app.perf.decks[0].pad_mode == PadMode::HotCue && hot.get_bool());
        send(&mut app, vec![key(Key::F7, false, none)]);
        assert!(!hot.get_bool());
        // Deck 3 only while it is on the screen.
        let before = app.perf.decks[2].pad_mode;
        send(&mut app, vec![key(Key::F8, true, none)]);
        assert!(app.perf.decks[2].pad_mode == before);
        app.prefs.perf_four = true;
        send(&mut app, vec![key(Key::F8, true, none)]);
        assert!(app.perf.decks[2].pad_mode == PadMode::BeatJump);
        // The app's own.
        send(&mut app, vec![key(Key::Q, true, Modifiers::SHIFT)]);
        assert!(c.p.sync_leader.get_bool());
        send(&mut app, vec![key(Key::Space, true, none)]);
        assert!(app.perf_browse());
        send(&mut app, vec![key(Key::Space, true, none)]);
        assert!(!app.perf_browse());
        // With no keys, none is used.
        app.prefs.settings.perf_keys.current = "None (Preset)".into();
        assert_eq!(send(&mut app, vec![key(Key::A, true, none)]), 1);
        assert!(!c.cue_default.get_bool());
        e().set(&c.p.sync_leader, 0.0);
    }

    #[test]
    fn a_knob_steps_though_a_controller_surface_has_its_buttons() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let mut app = App::test_app();
        let c = e().controls.find("[Master]", "crossfader").unwrap();
        e().set(&c, 0.0);
        e().controls.add("[Master]", "crossfader_up", Behavior::Button { mode: ButtonMode::Push, states: 2 }, 0.0, false);
        app.run_key("[Master]", "crossfader_up");
        assert!(c.get() > 0.0);
        e().set(&c, 0.0);
    }

    /// rekordbox's `.mappings`: its functions by number, its words for the keys.
    #[test]
    fn a_mapping_of_rekordbox_is_imported() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.mappings");
        let rows = [
            ("3006", "Z"), ("310a", "K"), ("3112", "ctrl + 7"), ("3019", "shift + G"), ("3119", "shift + :"), ("307f", "5"), ("b04d", "spacebar"),
            ("b130", "ctrl + shift + cursor right"), ("f013", "option + V"), ("d0f0", "command + return"), ("30a4", "F9"), ("30bf", "F8"), ("30b3", "F2"),
        ];
        let list: String = rows.iter().map(|(id, k)| format!("<MAPPING commandId=\"{id}\" description=\"\" key=\"{k}\"/>")).collect();
        let write = |name: &str, list: &str| std::fs::write(&file, format!("<PROPERTIES><VALUE name=\"keyMappingName\" val=\"{name}\"/><VALUE name=\"keyMappingXml\"><KEYMAPPINGS>{list}</KEYMAPPINGS></VALUE></PROPERTIES>")).unwrap();
        write("Performance 1 (Preset)", &list);
        let mut m = KeyMaps::default();
        let said = import(&mut m, &file);
        assert!(said.contains("12 keys, 1 left out"), "{said}");
        assert_eq!(m.current(), "Performance 1 (rekordbox)");
        let k = parse_keys(m.text());
        assert_eq!(k.len(), 12);
        assert_eq!(find(&k, "[Channel1]", "play"), Combo { key: Key::Z, ..PLAIN });
        assert_eq!(find(&k, "[Channel2]", "beatloop_1_toggle"), Combo { key: Key::Num7, ctrl: true, ..PLAIN });
        assert_eq!(find(&k, "[Channel2]", "loop_double"), Combo { key: Key::Semicolon, shift: true, ..PLAIN });
        assert_eq!(find(&k, "[Channel1]", "hotcue_5_activate"), Combo { key: Key::Num5, ..PLAIN });
        assert_eq!(find(&k, "[App]", "toggle_layout"), Combo { key: Key::Space, ..PLAIN });
        assert_eq!(find(&k, "[Channel2]", "rekordcraft_instant_double"), Combo { key: Key::ArrowRight, shift: true, ctrl: true, ..PLAIN });
        assert_eq!(find(&k, "[Sampler4]", "rekordcraft_stop"), Combo { key: Key::V, alt: true, ..PLAIN });
        assert_eq!(find(&k, "[Recording]", "toggle_recording"), Combo { key: Key::Enter, cmd: MAC, ctrl: !MAC, ..PLAIN });
        assert_eq!(find(&k, "[Channel1]", "beatjump_32_backward"), Combo { key: Key::F9, ..PLAIN });
        assert_eq!(find(&k, "[Channel1]", "beatloop_0.015625_toggle"), Combo { key: Key::F8, ..PLAIN });
        // A preset nobody changed has no keys in its file.
        write("Performance 2 (Preset)", "");
        assert!(import(&mut m, &file).contains("no keys into"));
        assert_eq!(m.current(), "Performance 1 (rekordbox)");
    }

    /// DRUM LOOP BANK and DRUM SWAP, by their numbers in rekordbox.
    #[test]
    fn keys_switch_the_drum_bank() {
        assert_eq!(rekordbox_command(0x31f1), Some(("[Channel2]".into(), "rekordcraft_drum_swap_4".into())));
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let run = |app: &mut App, id| {
            let (group, item) = rekordbox_command(id).unwrap();
            app.run_key(&group, &item);
        };
        run(&mut app, 0x31ed);
        assert!(!app.prefs.perf_groove.decks[1].bank_b, "GROOVE CIRCUIT is off");
        (app.prefs.settings.stems.enabled, app.prefs.settings.stems.groove) = (true, true);
        run(&mut app, 0x31ed);
        assert!(app.prefs.perf_groove.decks[1].bank_b && !app.prefs.perf_groove.decks[0].bank_b);
        run(&mut app, 0x31ec);
        assert!(!app.prefs.perf_groove.decks[1].bank_b);
    }

    /// Every number leads to a function of the list, or to none.
    #[test]
    fn rekordbox_commands_are_functions_of_the_list() {
        let lacking: Vec<String> = (0x3000..0x10000)
            .filter_map(|id| rekordbox_command(id).map(|f| (id, f)))
            .filter(|(_, (g, i))| !FUNCTIONS.iter().any(|c| c.1.iter().any(|f| f.group == *g && f.item == *i)))
            .map(|(id, (g, i))| format!("{id:x} {g} {i}"))
            .collect();
        assert!(lacking.is_empty(), "{lacking:?}");
    }

    #[test]
    fn keys_open_the_split_screen_and_the_playlist_search() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.prefs.settings.perf_keys.current = "Performance 2 (Preset)".into();
        send(&mut app, vec![key(Key::Backtick, true, Modifiers::NONE)]);
        assert!(app.is_split());
        send(&mut app, vec![key(Key::Backtick, true, Modifiers::NONE)]);
        assert!(!app.is_split());
        app.prefs.tree_search = false;
        send(&mut app, vec![key(Key::F, true, Modifiers { shift: true, ctrl: true, command: !MAC, ..Modifiers::NONE })]);
        assert!(app.prefs.tree_search);
    }

    #[test]
    fn the_page_asks_before_it_takes_a_key_from_another_function() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let ctx = egui::Context::default();
        let frame = |app: &mut App, events| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 900.0))), events, ..Default::default() };
            drop(ctx.run_ui(input, |ui| app.page_perf_keys(ui)));
        };
        let ask = |old| Some(Ask::Key { group: "[Channel1]".into(), item: "play".into(), old, taken: None, refused: false });
        let play = |app: &App| parse_keys(app.prefs.settings.perf_keys.text()).iter().filter(|b| b.group == "[Channel1]" && b.item == "play").map(|b| b.combo.key).collect::<Vec<_>>();
        app.perf.keys.ask = ask(Some(Combo { key: Key::Z, ..PLAIN }));
        frame(&mut app, vec![key(Key::A, true, Modifiers::NONE)]);
        assert!(matches!(&app.perf.keys.ask, Some(Ask::Key { taken: Some((_, name)), .. }) if name == "Deck 1: Cue"));
        frame(&mut app, vec![key(Key::Enter, true, Modifiers::NONE)]);
        assert!(matches!(&app.perf.keys.ask, Some(Ask::Key { taken: None, refused: true, .. })));
        assert_eq!(play(&app), [Key::Z], "nothing changed yet");
        frame(&mut app, vec![key(Key::F5, true, Modifiers::NONE)]);
        assert!(!app.perf.keys.asking());
        assert_eq!(play(&app), [Key::F5]);
        app.perf.keys.ask = ask(None);
        frame(&mut app, vec![key(Key::Escape, true, Modifiers::NONE)]);
        assert!(!app.perf.keys.asking());
        assert_eq!(play(&app), [Key::F5]);
    }
}
