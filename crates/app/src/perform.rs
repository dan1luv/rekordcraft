//! Performance mode: two or four decks with a mixer between them, all drawn from the audio
//! engine's controls (Mixxx's names), so the screen, the keyboard and a DJ controller work the
//! same deck. Hot cues and the cue point a deck sets go back to the library.
//!
//! Export mode keeps its own players: switching modes unloads the other mode's decks and
//! loads this mode's tracks again.

mod padfx;
mod sampler;

use crate::audio::{self, CueChange, Player};
use crate::waveform::{self, DetailInput};
use crate::{theme, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_core::anlz::Cue;
use rekordcraft_engine::control::{Behavior, ButtonMode, Control};
use rekordcraft_engine::deck::{DeckControls, BEAT_SIZES};
use std::sync::Arc;

/// rekordbox's mode switch.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    #[default]
    Export,
    Performance,
}

/// Hot cues the library keeps (rekordbox's A–P); higher ones live in the engine only.
const LIBRARY_HOT_CUES: u8 = 16;
/// Colours measured on rekordbox's Performance screen.
const DECK_BG: Color32 = Color32::from_rgb(0x23, 0x23, 0x23);
const SIDE_BG: Color32 = Color32::from_rgb(0x16, 0x16, 0x16);
const PAD_BG: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
const BTN: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x2e);
const BTN_HOVER: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);
const ARTIST: Color32 = Color32::from_rgb(0x8c, 0x8c, 0x8c);
const DIM_TEXT: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
const CUE_ON: Color32 = Color32::from_rgb(0xe8, 0xa6, 0x32);
const CUE_DIM: Color32 = Color32::from_rgb(0x6e, 0x55, 0x2a);
const PLAY_DIM: Color32 = Color32::from_rgb(0x2f, 0x6a, 0x32);
const RANGE: Color32 = Color32::from_rgb(0x4c, 0xc0, 0x5a);
const LOOP: Color32 = Color32::from_rgb(0xf0, 0x8c, 0x1e);
const RED: Color32 = Color32::from_rgb(0xe0, 0x30, 0x30);

/// The tempo range's colour under the BPM, as rekordbox's: ±6 green, ±10 and WIDE red, ±16 grey.
fn range_color(range: f64) -> Color32 {
    if range < 0.09 {
        // ±6, and Mixxx's ±8 a deck starts with.
        RANGE
    } else if (range - 0.16).abs() < 1e-3 {
        Color32::from_gray(0xc8)
    } else {
        RED
    }
}

pub struct PerfDeck {
    pub player: Player,
    /// The track of this deck, loaded again when Performance mode is entered.
    pub track: Option<u32>,
    /// The cue point (seconds), as the library and the engine know it.
    cue_point: f64,
    /// Seconds visible in the enlarged waveform.
    visible_s: f32,
    /// Scrubbing the enlarged waveform; holds whether it was playing.
    scrub: Option<bool>,
    /// The jog's speed while held (track seconds per second), smoothed.
    jog_vel: f64,
    /// Instant double: the deck (index) whose position and play state this one takes once
    /// its copy of the track is loaded.
    pub clone_from: Option<usize>,
    /// The jog let go while turning: it spins on at this speed and the motor brings it back
    /// to the track's speed (a backspin), as a turntable.
    coast: Option<f64>,
    played_s: f64,
    recorded: bool,
    /// The pads' sideways scroll, in columns of four (0 shows A–H, 2 shows I–P).
    pad_scroll: f32,
    /// PAD FX: bank 1 or 2.
    padfx_bank: u8,
    slicer: Slicer,
    censor: Censor,
    pad_mode: PadMode,
    /// KEYBOARD: the hot cue (0–15) the pads play at their keys.
    key_cue: Option<usize>,
    /// KEYBOARD: the first key column shown (of `KEY_COLS`), and the Edit button's state
    /// (the pads pick or set the hot cue).
    key_scroll: f32,
    key_edit: bool,
    /// MEMORY CUE: the first memory cue shown, and the comment being written (its cue's time).
    mem_top: usize,
    mem_edit: Option<(u32, String)>,
    /// The BPM typed after a double-click on the header's BPM.
    bpm_edit: Option<String>,
    /// A refused BPM: the message, shown over the jog until the time given.
    bpm_notice: Option<(String, f64)>,
    /// KEY SYNC: the key follows the tempo leader's (or the other playing deck's).
    key_sync: bool,
    /// The loop block in manual mode (IN, OUT, RELOOP) rather than auto beat loops.
    manual_loop: bool,
    /// The side tab: pads, or GRID EDIT / PHRASE EDIT.
    grid_tab: bool,
    /// GRID EDIT's state, as Export mode's deck keeps it.
    grid: GridState,
}

/// What GRID EDIT keeps per deck: "grid from here", TAP times, undo / redo and the metronome.
#[derive(Default)]
pub(crate) struct GridState {
    marker: Option<f64>,
    taps: Vec<f64>,
    undo: Vec<Vec<rekordcraft_core::analysis::Beat>>,
    redo: Vec<Vec<rekordcraft_core::analysis::Beat>>,
    metronome: bool,
    metro_sig: Option<(u32, usize, u64)>,
}

impl PerfDeck {
    fn new(n: u8) -> Self {
        PerfDeck { player: Player::deck(n), track: None, cue_point: 0.0, visible_s: 8.0, scrub: None, jog_vel: 0.0, coast: None, clone_from: None, played_s: 0.0, recorded: false, pad_scroll: 0.0, pad_mode: PadMode::HotCue, padfx_bank: 1, slicer: Slicer::default(), censor: Censor::default(), key_cue: None, key_scroll: 0.0, key_edit: false, mem_top: 0, mem_edit: None, bpm_edit: None, bpm_notice: None, key_sync: false, manual_loop: false, grid_tab: false, grid: GridState::default() }
    }

    pub(crate) fn c(&self) -> &'static DeckControls {
        self.player.controls()
    }
}

/// One key of the keyboard mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyBind {
    pub key: egui::Key,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub group: String,
    pub item: String,
}

pub struct Perf {
    pub decks: Vec<PerfDeck>,
    /// The deck a double-click in the browser loads into (1–4).
    pub focus: u8,
    pub keys: Vec<KeyBind>,
    /// Keys held down, with what they hold, to let go when the key comes up.
    held: Vec<(egui::Key, Arc<Control>)>,
    pub recorder: Option<audio::Recorder>,
    pub sampler: sampler::Sampler,
}

/// The built-in keyboard mapping (see the file's header).
const DEFAULT_KEYS: &str = include_str!("../../../assets/keyboard.cfg");

impl Default for Perf {
    fn default() -> Self {
        let user = rekordcraft_core::library::Library::default_root().join("keyboard.cfg");
        let text = std::fs::read_to_string(user).unwrap_or_else(|_| DEFAULT_KEYS.to_string());
        Perf { decks: (1..=4).map(PerfDeck::new).collect(), focus: 1, keys: parse_keys(&text), held: Vec::new(), recorder: None, sampler: sampler::Sampler::default() }
    }
}

/// Parse a keyboard mapping in Mixxx's `.kbd.cfg` format.
pub fn parse_keys(text: &str) -> Vec<KeyBind> {
    let mut group = String::new();
    let mut out = Vec::new();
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
        if let Some(b) = parse_combo(spec) {
            out.push(KeyBind { group: group.clone(), item: item.to_string(), ..b });
        }
    }
    out
}

/// `Shift+d`, `Ctrl+Shift+O`, `F1`, `Shift+!` (a US keyboard's Shift+1).
fn parse_combo(spec: &str) -> Option<KeyBind> {
    let (mods, name) = match spec.rfind('+') {
        // "+" alone, or a combo ending in "++".
        Some(i) if i + 1 == spec.len() => (&spec[..spec.len().saturating_sub(2)], "+"),
        Some(i) => (&spec[..i], &spec[i + 1..]),
        None => ("", spec),
    };
    let mut b = KeyBind { key: egui::Key::A, shift: false, ctrl: false, alt: false, group: String::new(), item: String::new() };
    for m in mods.split('+').filter(|m| !m.is_empty()) {
        match m.to_ascii_lowercase().as_str() {
            "shift" => b.shift = true,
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

fn e() -> &'static rekordcraft_engine::Engine {
    audio::engine()
}

/// A press (`down`) or release on a control, as a key or a held pad gives it.
fn press(c: &Control, down: bool) {
    match c.behavior {
        Behavior::Button { mode: ButtonMode::Toggle, states } => {
            if down {
                e().set(c, f64::from((c.get().round() as u8 + 1) % states.max(2)));
            }
        }
        Behavior::Button { mode: ButtonMode::Trigger, .. } => {
            if down {
                e().set(c, 1.0);
            }
        }
        Behavior::Button { .. } => e().set(c, down as u8 as f64),
        _ => {
            if down {
                e().set(c, 1.0);
            }
        }
    }
}

/// Mixxx's knob actions by name: `crossfader_up`, `volume_down_small`, `rate_set_default`…
/// A control and what to do to it.
type PotAction = (Arc<Control>, Box<dyn Fn(&Control)>);

fn pot_action(group: &str, item: &str) -> Option<PotAction> {
    const SUFFIXES: &[(&str, f64)] = &[("_up_small", 0.01), ("_down_small", -0.01), ("_up", 0.1), ("_down", -0.1)];
    for (s, step) in SUFFIXES {
        if let Some(base) = item.strip_suffix(s) {
            let c = e().controls.find(group, base)?;
            let step = *step;
            return Some((c, Box::new(move |c: &Control| e().controls.set_param(c, (c.get_param() + step).clamp(0.0, 1.0)))));
        }
    }
    for (s, v) in [("_set_default", f64::NAN), ("_set_zero", 0.0), ("_set_one", 1.0), ("_set_minus_one", -1.0)] {
        if let Some(base) = item.strip_suffix(s) {
            let c = e().controls.find(group, base)?;
            return Some((c, Box::new(move |c: &Control| if v.is_nan() { e().controls.reset(c) } else { e().set(c, v) })));
        }
    }
    if let Some(base) = item.strip_suffix("_toggle") {
        let c = e().controls.find(group, base)?;
        return Some((c, Box::new(|c: &Control| e().set(c, if c.get() != 0.0 { 0.0 } else { 1.0 }))));
    }
    None
}

/// Deck number of `[ChannelN]`.
fn channel_no(group: &str) -> Option<u8> {
    group.strip_prefix("[Channel")?.strip_suffix(']')?.parse().ok().filter(|n| (1..=4).contains(n))
}

impl App {
    pub fn performance(&self) -> bool {
        self.prefs.mode == Mode::Performance
    }

    pub fn perf_four(&self) -> bool {
        self.prefs.perf_four
    }

    /// Switch between Export and Performance: the leaving mode's decks stop and unload, the
    /// entering mode's tracks load again.
    pub fn set_mode(&mut self, m: Mode) {
        if m == self.prefs.mode {
            return;
        }
        self.prefs.mode = m;
        self.save_prefs();
        match m {
            Mode::Performance => {
                self.player.unload();
                self.other_player.unload();
                for i in 0..4 {
                    if let Some(id) = self.perf.decks[i].track {
                        self.perf_load(i as u8 + 1, id);
                    }
                }
            }
            Mode::Export => {
                for d in &mut self.perf.decks {
                    d.player.unload();
                }
                // Back to Export's own mixer settings.
                for n in 1..=4u8 {
                    let c = e().deck(rekordcraft_engine::Channel::Deck(n));
                    for k in c.eq.iter().chain([&c.filter, &c.pregain, &c.volume]) {
                        e().controls.reset(k);
                    }
                    e().set(&c.pfl, 0.0);
                    e().set(&c.keylock, 0.0);
                    e().set(&c.p.sync_enabled, 0.0);
                    e().set(&c.p.slip_enabled, 0.0);
                    e().controls.reset(&c.rate);
                }
                for n in [1u8, 2] {
                    self.with_deck(n, |s| {
                        if let Some(id) = s.deck.track_id {
                            s.load_into_deck(id);
                        }
                    });
                }
            }
        }
    }

    /// KEYBOARD's keys, +12 … −12 in columns of four, two columns wide and scrolled smoothly
    /// sideways (the wheel or a swipe over them). A key sets the deck's key and starts the
    /// track from the chosen hot cue; it plays on when let go, as in rekordbox.
    fn keyboard_keys(&mut self, ui: &mut egui::Ui, low: &Grid, i: usize, (x0, x1): (f32, f32)) {
        let ls = low.s();
        let c = self.perf.decks[i].c();
        let col_w = (x1 - x0 - 4.0) / 2.0;
        let step = col_w + 4.0;
        let area = low.r(x0, 20.0, x1, 150.0);
        let max = (KEY_COLS - 2) as f32;
        // The wheel or a swipe, in pixels, moves the columns by as much.
        if ui.rect_contains_pointer(area) {
            let d = ui.input(|inp| inp.smooth_scroll_delta);
            let px = -(d.x + d.y);
            if px != 0.0 {
                let step_px = low.r(0.0, 0.0, step, 1.0).width();
                let s = &mut self.perf.decks[i].key_scroll;
                *s = (*s + px / step_px).clamp(0.0, max);
            }
        }
        let scroll = self.perf.decks[i].key_scroll;
        let cue = keyboard_cue(self.perf.decks[i].key_cue, c);
        let fill = cue.map_or(theme::ACCENT, |h| waveform::hot_cue_color(h as u32 + 1));
        let p = ui.painter().with_clip_rect(area);
        let first = scroll.floor() as usize;
        for col in first..(first + 3).min(KEY_COLS) {
            let cx = x0 + (col as f32 - scroll) * step;
            for row in 0..4 {
                let Some(&semis) = KEY_VALUES.get(col * 4 + row) else { continue };
                let y0 = 20.0 + row as f32 * 35.0;
                let b = low.r(cx, y0, cx + col_w, y0 + 30.0);
                let hit = b.intersect(area);
                if hit.width() < 1.0 {
                    continue;
                }
                let tip = match semis {
                    0.0 => "Set the key to the original key",
                    s if s > 0.0 => "Raise the key in a unit of semitone",
                    _ => "Lower the key in a unit of semitone",
                };
                let resp = ui.interact(hit, ui.scope_id().with(("key", col * 4 + row)), Sense::click()).on_hover_text(tip);
                let down = resp.is_pointer_button_down_on();
                if let Some(h) = cue {
                    if resp.hovered() && ui.input(|inp| inp.pointer.primary_pressed()) {
                        self.perf.decks[i].key_sync = false;
                        e().set(&c.p.pitch_adjust, semis);
                        press(&c.p.hotcues[h].gotoandplay, true);
                        press(&c.p.hotcues[h].gotoandplay, false);
                    }
                }
                let lit = cue.is_some() && down;
                p.rect_filled(b, 1.5, if lit { fill } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                let label = if semis == 0.0 { "0".to_string() } else { format!("{semis:+}") };
                p.text(b.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(15.0 * ls), if lit { Color32::BLACK } else { Color32::WHITE });
            }
        }
    }

    /// The memory cues (and memory loops) of deck `i`'s track, by time.
    fn memory_cues(&self, i: usize) -> Vec<Cue> {
        let mut v: Vec<Cue> = self.perf.decks[i].track.and_then(|id| self.lib.track(id)).map(|t| t.cues.iter().filter(|c| c.hot_cue == 0).cloned().collect()).unwrap_or_default();
        v.sort_by_key(|c| c.time_ms);
        v
    }

    /// MEMORY: a memory cue at the position (on the beat with quantize), or a memory loop of
    /// the loop that plays.
    fn set_memory_cue(&mut self, i: usize) {
        let d = &self.perf.decks[i];
        let (Some(id), true) = (d.track, d.player.is_ready()) else { return };
        let c = d.c();
        let mut at = d.player.position_s();
        if c.quantize.get_bool() {
            if let Some(a) = self.analysis_for(id) {
                at = a.snap_to_beat(at * 1000.0) / 1000.0;
            }
        }
        let mut cue = Cue::point(0, (at * 1000.0).round() as u32);
        if let Some((a, b, true)) = self.perf.decks[i].player.loop_marks() {
            cue.time_ms = (a * 1000.0).round() as u32;
            cue.loop_end_ms = Some((b * 1000.0).round() as u32);
        }
        if let Some(t) = self.lib.track_mut(id) {
            if t.cues.iter().any(|x| x.hot_cue == 0 && x.time_ms == cue.time_ms) {
                return;
            }
            t.cues.push(cue);
            t.cues.sort_by_key(|c| (c.hot_cue == 0, c.hot_cue, c.time_ms));
        }
        self.save();
    }

    /// CALL: the memory cue becomes the cue point and the deck goes there; a memory loop is
    /// set and plays.
    fn call_memory_cue(&mut self, i: usize, cue: &Cue) {
        let d = &mut self.perf.decks[i];
        let t = f64::from(cue.time_ms) / 1000.0;
        d.cue_point = t;
        d.player.seek(t);
        if let Some(e) = cue.loop_end_ms {
            d.player.set_loop(Some((t, f64::from(e) / 1000.0)));
        }
    }

    /// CALL ‹ / ›: the memory cue before or after the position.
    fn call_memory_step(&mut self, i: usize, forward: bool) {
        let pos = self.perf.decks[i].player.position_s() * 1000.0;
        let cues = self.memory_cues(i);
        let pick = if forward {
            cues.iter().find(|c| f64::from(c.time_ms) > pos + 50.0)
        } else {
            cues.iter().rev().find(|c| f64::from(c.time_ms) < pos - 50.0)
        };
        if let Some(c) = pick.cloned() {
            self.call_memory_cue(i, &c);
            // Keep the called one in view.
            if let Some(k) = cues.iter().position(|x| x.time_ms == c.time_ms) {
                let d = &mut self.perf.decks[i];
                if k < d.mem_top {
                    d.mem_top = k;
                } else if k >= d.mem_top + MEM_ROWS {
                    d.mem_top = k + 1 - MEM_ROWS;
                }
            }
        }
    }

    fn edit_memory_cue(&mut self, i: usize, f: impl FnOnce(&mut Vec<Cue>)) {
        let Some(id) = self.perf.decks[i].track else { return };
        if let Some(t) = self.lib.track_mut(id) {
            f(&mut t.cues);
        }
        self.save();
    }

    /// rekordbox's MEMORY CUE panel in place of the pads: the track's memory cues and loops,
    /// four rows at a time, each with its time, comment, CALL and delete; MEMORY and CALL ‹ ›
    /// beside the pad mode.
    fn memory_panel(&mut self, ui: &mut egui::Ui, low: &Grid, i: usize, (x0, x1): (f32, f32), right: bool) {
        let ls = low.s();
        let cues = self.memory_cues(i);
        let n = cues.len();
        let top = self.perf.decks[i].mem_top.min(n.saturating_sub(MEM_ROWS));
        self.perf.decks[i].mem_top = top;
        let cue_point = self.perf.decks[i].cue_point;
        let list = low.r(x0, 20.0, x1, 150.0);
        // The wheel scrolls the list.
        if ui.rect_contains_pointer(list) {
            let dy: f32 = ui.input(|inp| inp.raw.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum());
            if dy != 0.0 {
                let d = &mut self.perf.decks[i];
                d.mem_top = if dy < 0.0 { (d.mem_top + 1).min(n.saturating_sub(MEM_ROWS)) } else { d.mem_top.saturating_sub(1) };
            }
        }
        if n == 0 {
            ui.painter().text(list.center(), egui::Align2::CENTER_CENTER, "No memory cues. MEMORY sets one at the position.", egui::FontId::proportional(13.0 * ls), Color32::from_gray(0x70));
        }
        let mut call = None;
        let mut delete = None;
        let mut comment: Option<(u32, String)> = None;
        for (row, cue) in cues.iter().enumerate().skip(top).take(MEM_ROWS) {
            let y0 = 20.0 + (row - top) as f32 * 35.0;
            let b = low.r(x0, y0, x1, y0 + 30.0);
            let current = (f64::from(cue.time_ms) / 1000.0 - cue_point).abs() < 0.005;
            let is_loop = cue.loop_end_ms.is_some();
            let col = if is_loop { LOOP } else { RED };
            let p = ui.painter();
            p.rect_filled(b, 1.5, if current { Color32::from_gray(0x2c) } else { PAD_BG });
            if current {
                p.rect_stroke(b, 1.5, Stroke::new(1.0, col), egui::StrokeKind::Inside);
            }
            // The marker: ▼ for a cue, a bar for a loop.
            let m = Pos2::new(b.left() + 14.0 * ls, b.center().y);
            if is_loop {
                p.rect_filled(Rect::from_center_size(m, Vec2::new(12.0 * ls, 8.0 * ls)), 1.0, col);
            } else {
                p.add(egui::Shape::convex_polygon(vec![m + Vec2::new(-6.0, -4.5) * ls, m + Vec2::new(6.0, -4.5) * ls, m + Vec2::new(0.0, 5.0) * ls], col, Stroke::NONE));
            }
            let fmt = |ms: u32| format!("{:02}:{:02}.{}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10);
            let time = match cue.loop_end_ms {
                Some(e) => format!("{} – {}", fmt(cue.time_ms), fmt(e)),
                None => fmt(cue.time_ms),
            };
            let tc = if current { Color32::WHITE } else { Color32::from_gray(0xc8) };
            p.text(Pos2::new(b.left() + 30.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, time, egui::FontId::monospace(13.0 * ls), tc);
            // The buttons at the right: CALL and ✕.
            let del = Rect::from_min_max(Pos2::new(b.right() - 30.0 * ls, b.top() + 3.0), Pos2::new(b.right() - 4.0, b.bottom() - 3.0));
            let callr = Rect::from_min_max(Pos2::new(del.left() - 64.0 * ls, del.top()), Pos2::new(del.left() - 4.0, del.bottom()));
            let tip = if is_loop { "Call Memory Cue(Loop)" } else { "Call Memory Cue" };
            if flat(ui, callr, ui.scope_id().with(("mem-call", cue.time_ms)), &["CALL"], false, Look::Outline(col), 11.0 * ls).on_hover_text(tip).clicked() {
                call = Some(cue.clone());
            }
            let dresp = flat(ui, del, ui.scope_id().with(("mem-del", cue.time_ms)), &[""], false, Look::Fill, 12.0 * ls).on_hover_text("Delete Memory Cue(Loop)");
            let (o, k) = (del.center(), 4.0 * ls);
            let st = Stroke::new(1.5, if dresp.hovered() { Color32::WHITE } else { Color32::from_gray(0xa0) });
            ui.painter().line_segment([o + Vec2::new(-k, -k), o + Vec2::new(k, k)], st);
            ui.painter().line_segment([o + Vec2::new(-k, k), o + Vec2::new(k, -k)], st);
            if dresp.clicked() {
                delete = Some(cue.time_ms);
            }
            // The comment: a click writes it.
            let cr = Rect::from_min_max(Pos2::new(b.left() + (if is_loop { 190.0 } else { 110.0 }) * ls, b.top() + 3.0), Pos2::new(callr.left() - 8.0, b.bottom() - 3.0));
            let editing = self.perf.decks[i].mem_edit.as_ref().is_some_and(|(t, _)| *t == cue.time_ms);
            if editing {
                let mut text = self.perf.decks[i].mem_edit.as_ref().map(|(_, s)| s.clone()).unwrap_or_default();
                let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(cr));
                let resp = cu.add(egui::TextEdit::singleline(&mut text).desired_width(cr.width()).hint_text("Add comments").background_color(Color32::BLACK));
                resp.request_focus();
                if resp.lost_focus() {
                    if !ui.input(|inp| inp.key_pressed(egui::Key::Escape)) {
                        comment = Some((cue.time_ms, text.trim().to_string()));
                    }
                    self.perf.decks[i].mem_edit = None;
                } else if let Some(e) = self.perf.decks[i].mem_edit.as_mut() {
                    e.1 = text;
                }
            } else {
                let resp = ui.interact(cr, ui.scope_id().with(("mem-comment", cue.time_ms)), Sense::click()).on_hover_text("Add comments to the memory cue (loop)");
                let (txt, tcol) = if cue.comment.is_empty() {
                    ("Add comments".to_string(), if resp.hovered() { Color32::from_gray(0x90) } else { Color32::TRANSPARENT })
                } else {
                    (cue.comment.clone(), Color32::WHITE)
                };
                ui.painter().with_clip_rect(cr).text(Pos2::new(cr.left(), cr.center().y), egui::Align2::LEFT_CENTER, txt, egui::FontId::proportional(13.0 * ls), tcol);
                if resp.clicked() {
                    self.perf.decks[i].mem_edit = Some((cue.time_ms, cue.comment.clone()));
                }
            }
        }
        // The scroll bar, where the pads have their page bar.
        {
            let bar = low.r(x0, 158.0, x1, 162.0);
            let p = ui.painter();
            p.rect_filled(bar, 0.0, Color32::from_gray(0x30));
            if n > MEM_ROWS {
                let w = bar.width() * MEM_ROWS as f32 / n as f32;
                let x = bar.left() + (bar.width() - w) * top as f32 / (n - MEM_ROWS) as f32;
                p.rect_filled(Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(w, bar.height())), 0.0, Color32::from_gray(0x70));
            }
        }
        // MEMORY and CALL ‹ ›, beside the pad mode.
        let (bx0, bx1) = if right { (x0, x1 - 162.0) } else { (x0 + 162.0, x1) };
        let bw = ((bx1 - bx0) - 2.0 * 6.0) / 3.0;
        let btn = |k: f32| low.r(bx0 + k * (bw + 6.0), 176.0, bx0 + k * (bw + 6.0) + bw, 200.0);
        if flat(ui, btn(0.0), ui.scope_id().with("mem-set"), &["MEMORY"], false, Look::Outline(RED), 12.0 * ls).on_hover_text("Set Memory Cue(Loop)").clicked() {
            self.set_memory_cue(i);
        }
        if flat(ui, btn(1.0), ui.scope_id().with("mem-prev"), &["‹  CALL"], false, Look::Outline(RED), 12.0 * ls).on_hover_text("Call Previous Memory Cue").clicked() {
            self.call_memory_step(i, false);
        }
        if flat(ui, btn(2.0), ui.scope_id().with("mem-next"), &["CALL  ›"], false, Look::Outline(RED), 12.0 * ls).on_hover_text("Call Next Memory Cue").clicked() {
            self.call_memory_step(i, true);
        }
        if let Some(c) = call {
            self.call_memory_cue(i, &c);
        }
        if let Some(t) = delete {
            self.edit_memory_cue(i, |cues| cues.retain(|c| !(c.hot_cue == 0 && c.time_ms == t)));
        }
        if let Some((t, text)) = comment {
            self.edit_memory_cue(i, |cues| {
                if let Some(c) = cues.iter_mut().find(|c| c.hot_cue == 0 && c.time_ms == t) {
                    c.comment = text;
                }
            });
        }
    }

    /// Load a track into Performance deck `n` (1–4).
    pub fn perf_load(&mut self, n: u8, id: u32) {
        let Some(t) = self.lib.track(id) else { return };
        let path = t.path.clone();
        let first_memory = t.cues.iter().filter(|c| c.hot_cue == 0).map(|c| c.time_ms).min();
        let analyzed = t.analyzed;
        let i = usize::from(n.clamp(1, 4) - 1);
        let ctx = self.ctx.clone();
        let a = self.analysis_for(id);
        let d = &mut self.perf.decks[i];
        // Loading over a playing deck replaces its track, as in rekordbox.
        d.coast = None;
        d.scrub = None;
        d.player.load(id, path.clone(), ctx);
        d.track = Some(id);
        d.key_cue = None;
        d.key_edit = false;
        d.mem_top = 0;
        d.mem_edit = None;
        d.scrub = None;
        d.played_s = 0.0;
        d.recorded = false;
        d.cue_point = match (first_memory, a.as_ref().and_then(|a| a.beats.first())) {
            (Some(ms), _) => f64::from(ms) / 1000.0,
            (None, Some(b)) => f64::from(b.time_ms) / 1000.0,
            _ => 0.0,
        };
        if a.is_none() && !analyzed {
            self.analyze(vec![id]);
        } else if a.as_ref().is_some_and(|a| a.three_band.is_empty() || a.wave < rekordcraft_core::analysis::WAVE) {
            self.jobs.three_band(id, path);
        }
    }

    /// Track ids on the Performance decks (kept in the waveform cache).
    pub fn perf_tracks(&self) -> Vec<u32> {
        self.perf.decks.iter().filter_map(|d| d.track).collect()
    }

    /// Per frame, for each deck: finished loads, the grid and cues to the engine, cue
    /// changes back to the library, play history.
    fn perf_tick(&mut self, ui: &egui::Ui) {
        self.sampler_tick(ui.ctx());
        let dt = f64::from(ui.input(|i| i.stable_dt).min(0.1));
        for i in 0..4 {
            if let Some(err) = self.perf.decks[i].player.poll() {
                self.status = format!("Could not play track: {err}");
            }
            let Some(id) = self.perf.decks[i].track else { continue };
            let a = self.analysis_for(id);
            let d = &mut self.perf.decks[i];
            if let Some(a) = a.as_ref().filter(|_| d.player.is_ready()) {
                let sig = (a.beats.len(), a.beats.iter().map(|b| u64::from(b.time_ms) * 8 + u64::from(b.number)).sum());
                d.player.set_grid(sig, a.grid_bpm(), || a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect());
            }
            // GRID EDIT's metronome clicks on this deck's beats.
            let msig = match (d.grid.metronome && d.player.is_ready(), a.as_ref()) {
                (true, Some(a)) => Some((id, a.beats.len(), a.beats.iter().map(|b| u64::from(b.time_ms) * u64::from(b.number)).sum())),
                _ => None,
            };
            if msig != d.grid.metro_sig {
                let beats: Vec<(f64, bool)> = match (msig, a.as_ref()) {
                    (Some(_), Some(a)) => a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect(),
                    _ => Vec::new(),
                };
                d.player.set_metronome(&beats);
                d.grid.metro_sig = msig;
            }
            // What the engine changed: into the library.
            let mut changed = false;
            while let Some(ch) = self.perf.decks[i].player.take_cue_change() {
                match ch {
                    CueChange::HotCue { n, at } if n <= u32::from(LIBRARY_HOT_CUES) => {
                        if let Some(t) = self.lib.track_mut(id) {
                            t.cues.retain(|c| c.hot_cue != n);
                            if let Some((a, b)) = at {
                                let mut c = Cue::point(n, (a * 1000.0).round() as u32);
                                c.loop_end_ms = b.map(|b| (b * 1000.0).round() as u32);
                                t.cues.push(c);
                                t.cues.sort_by_key(|c| (c.hot_cue == 0, c.hot_cue, c.time_ms));
                            }
                            changed = true;
                        }
                    }
                    CueChange::HotCue { .. } => {}
                    CueChange::CuePoint(t) => self.perf.decks[i].cue_point = t,
                }
            }
            if changed {
                self.save();
            }
            let cues: Vec<(u32, f64, Option<f64>)> = self
                .lib
                .track(id)
                .map(|t| t.cues.iter().filter(|c| c.hot_cue > 0).map(|c| (c.hot_cue, f64::from(c.time_ms) / 1000.0, c.loop_end_ms.map(|e| f64::from(e) / 1000.0))).collect())
                .unwrap_or_default();
            let d = &mut self.perf.decks[i];
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (n, a, b) in &cues {
                (n, a.to_bits(), b.map(f64::to_bits)).hash(&mut h);
            }
            d.cue_point.to_bits().hash(&mut h);
            let cue_point = d.cue_point;
            d.player.set_cues(h.finish(), cue_point, || cues);
            // History: played for a while.
            if d.player.is_playing() {
                d.played_s += dt;
                if !d.recorded && d.played_s >= crate::deck::HISTORY_AFTER_S {
                    d.recorded = true;
                    self.lib.record_play(id);
                    self.played.insert(id);
                    self.save();
                }
            }
        }
        // Instant doubles that are loaded take their source's place, now, so they play in step.
        for i in 0..4 {
            let Some(src) = self.perf.decks[i].clone_from else { continue };
            if !self.perf.decks[i].player.is_ready() {
                continue;
            }
            self.perf.decks[i].clone_from = None;
            if self.perf.decks[src].track != self.perf.decks[i].track {
                continue;
            }
            let (at, playing) = (self.perf.decks[src].player.position_s(), self.perf.decks[src].player.is_playing());
            let d = &self.perf.decks[i];
            d.player.seek(at);
            d.player.set_playing(playing);
        }
        // A controller (or key) asking to record.
        let rec = e().controls.find("[Recording]", "toggle_recording");
        if let Some(c) = rec.filter(|c| c.get() != 0.0) {
            c.publish(0.0);
            self.toggle_recording();
        }
        if let Some(s) = e().controls.find("[Recording]", "status") {
            s.publish(if self.perf.recorder.is_some() { 2.0 } else { 0.0 });
        }
    }

    pub fn toggle_recording(&mut self) {
        match self.perf.recorder.take() {
            Some(r) => match r.stop() {
                Ok(p) => self.status = format!("Recorded {}", p.display()),
                Err(err) => self.status = format!("Recording failed: {err}"),
            },
            None => match audio::Recorder::start() {
                Ok(r) => {
                    self.status = format!("Recording to {}", r.path.display());
                    self.perf.recorder = Some(r);
                }
                Err(err) => self.status = format!("Could not record: {err}"),
            },
        }
    }

    /// The selected track in the browser, if any.
    pub(crate) fn selected_track(&self) -> Option<u32> {
        self.anchor.filter(|a| self.selection.contains(a)).or_else(|| self.selection.iter().next().copied())
    }

    /// Performance mode's keys (see `assets/keyboard.cfg`). Returns whether a key was used.
    pub fn perf_keys(&mut self, key: egui::Key, m: egui::Modifiers, pressed: bool, repeat: bool) -> bool {
        if !pressed {
            let mut used = false;
            self.perf.held.retain(|(k, c)| {
                if *k == key {
                    press(c, false);
                    used = true;
                    false
                } else {
                    true
                }
            });
            return used;
        }
        let Some(b) = self.perf.keys.iter().find(|b| b.key == key && b.shift == m.shift && b.ctrl == m.command && b.alt == m.alt).cloned() else {
            return false;
        };
        if repeat {
            return true;
        }
        match (b.item.as_str(), channel_no(&b.group), b.group.as_str()) {
            ("LoadSelectedTrack" | "LoadSelectedTrackAndPlay", Some(n), _) => {
                if let Some(id) = self.selected_track() {
                    self.perf_load(n, id);
                }
            }
            ("LoadSelectedTrack" | "LoadSelectedTrackAndPlay", None, "[PreviewDeck1]") => {
                if let Some(id) = self.selected_track() {
                    self.preview_track(id, None);
                }
            }
            ("toggle_recording", _, "[Recording]") => self.toggle_recording(),
            (item, _, group) => {
                if let Some(c) = e().controls.find(group, item) {
                    press(&c, true);
                    self.perf.held.push((key, c));
                } else if let Some((c, f)) = pot_action(group, item) {
                    f(&c);
                }
            }
        }
        true
    }

    /// The Performance panel, laid out as rekordbox's 2Deck / 4Deck Horizontal: the CFX row,
    /// the enlarged waveforms, decks either side of the mixer and the headphones / crossfader /
    /// master row. Sizes were measured on rekordbox's screen and scale with the window width.
    pub fn perf_panel(&mut self, ui: &mut egui::Ui) {
        self.perf_tick(ui);
        self.key_sync();
        let four = self.perf_four();
        let order: &[u8] = if four { &[1, 2, 3, 4] } else { &[1, 2] };
        let w = ui.available_width();
        let u = w / 1383.0;
        let sz = self.perf_sizes(w);
        let (fx_h, cfx_h, wave_h, bottom_h, mixer_w, deck_w, deck_h) = (sz.fx_h, sz.cfx_h, sz.wave_h, sz.bottom_h, sz.mixer_w, sz.deck_w, sz.deck_h);
        let rows = if four { 2.0 } else { 1.0 };
        let sampler_h = sz.sampler_h;
        let total = fx_h + cfx_h + wave_h + deck_h * rows + bottom_h + sampler_h;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, total), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);

        let fx = Rect::from_min_size(rect.min, Vec2::new(w, fx_h));
        if fx_h > 0.0 {
            ui.push_id("perf-fx", |ui| fx_rows(ui, fx, u));
        }
        let cfx = Rect::from_min_size(Pos2::new(rect.left(), fx.bottom()), Vec2::new(w, cfx_h));
        ui.push_id("perf-cfx", |ui| cfx_bar(ui, cfx, u, four));

        // Enlarged waveforms, one lane per deck, with the zoom tools on the left.
        let waves = Rect::from_min_size(Pos2::new(rect.left(), cfx.bottom()), Vec2::new(w, wave_h));
        let tools = Rect::from_min_size(waves.min, Vec2::new(24.0 * u, wave_h));
        self.wave_tools(ui, tools, u);
        let lane_h = wave_h / order.len() as f32;
        for (k, n) in order.iter().enumerate() {
            let r = Rect::from_min_max(Pos2::new(tools.right(), waves.top() + lane_h * k as f32), Pos2::new(waves.right(), waves.top() + lane_h * (k + 1) as f32 - 1.0));
            ui.push_id(("perf-wave", *n), |ui| self.perf_wave(ui, r, *n));
        }

        // Decks and the mixer: 1 | mixer | 2, with 3 under 1 and 4 under 2.
        let top = waves.bottom();
        let mixer = Rect::from_min_size(Pos2::new(rect.left() + deck_w, top), Vec2::new(mixer_w, deck_h * rows));
        for &n in order {
            let x = if n % 2 == 1 { rect.left() } else { mixer.right() };
            let y = top + if n >= 3 { deck_h } else { 0.0 };
            let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(deck_w, deck_h));
            ui.push_id(("perf-deck", n), |ui| self.perf_deck(ui, r, n));
        }
        let show_mixer = mixer_w > 0.0;
        if show_mixer {
            ui.push_id("perf-mixer", |ui| perf_mixer(ui, mixer, four));
        }
        let bottom = Rect::from_min_size(Pos2::new(rect.left(), mixer.bottom()), Vec2::new(w, bottom_h));
        if sampler_h > 0.0 {
            let sr = Rect::from_min_max(Pos2::new(rect.left(), bottom.bottom()), rect.max);
            ui.push_id("perf-sampler", |ui| self.sampler_panel(ui, sr, u));
        }
        let rec = !self.prefs.perf_hide_rec;
        ui.push_id("perf-bottom", |ui| self.bottom_bar(ui, bottom, show_mixer.then_some(mixer), rec, u));
        for d in &self.perf.decks {
            if d.player.is_playing() || d.player.is_loading() {
                ui.ctx().request_repaint();
                break;
            }
        }
    }

    /// The Performance panel's height for a window width (rekordbox's window is 1383 units wide
    /// in these measurements).
    pub fn perf_height(&self, w: f32) -> f32 {
        let s = self.perf_sizes(w);
        let rows = if self.perf_four() { 2.0 } else { 1.0 };
        s.fx_h + s.cfx_h + s.wave_h + s.deck_h * rows + s.bottom_h + s.sampler_h
    }

    /// The Performance panel's parts for a window width; hidden panels take no room, and the
    /// decks widen into the mixer's place.
    fn perf_sizes(&self, w: f32) -> PerfSizes {
        let four = self.perf_four();
        let u = w / 1383.0;
        let mixer_w = if self.prefs.perf_hide_mixer { 0.0 } else if four { 141.0 * u } else { 85.0 * u };
        let deck_w = (w - mixer_w) / 2.0;
        // The deck keeps the height it has beside the mixer.
        let full_w = (w - if four { 141.0 } else { 85.0 } * u) / 2.0;
        let deck_h = if four { full_w * 297.0 / 1258.0 } else { full_w * 383.0 / 1430.0 };
        PerfSizes {
            fx_h: if self.prefs.perf_hide_fx { 0.0 } else { 40.0 * u },
            cfx_h: 18.0 * u,
            wave_h: if four { 106.0 } else { 110.0 } * u,
            bottom_h: 30.0 * u,
            sampler_h: if self.prefs.perf_show_sampler { sampler::HEIGHT * u } else { 0.0 },
            mixer_w,
            deck_w,
            deck_h,
        }
    }

    /// Zoom in, reset and zoom out for all enlarged waveforms.
    fn wave_tools(&mut self, ui: &mut egui::Ui, r: Rect, u: f32) {
        let p = ui.painter();
        p.rect_filled(r, 0.0, Color32::BLACK);
        let cx = r.center().x;
        // rekordbox's ^ and v at the ends and < by RST.
        for (y, up) in [(8.0, true), (r.height() / u - 8.0, false)] {
            let c = Pos2::new(cx, r.top() + y * u);
            let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(14.0 * u)), ui.scope_id().with(("wave-arrow", up)), Sense::hover());
            let col = if resp.hovered() { Color32::WHITE } else { DIM_TEXT };
            let h = 3.0 * u;
            let d = if up { -1.0 } else { 1.0 };
            ui.painter().line_segment([c + Vec2::new(-h, -d * h * 0.5), c + Vec2::new(0.0, d * h * 0.5)], Stroke::new(1.2, col));
            ui.painter().line_segment([c + Vec2::new(0.0, d * h * 0.5), c + Vec2::new(h, -d * h * 0.5)], Stroke::new(1.2, col));
            resp.on_hover_text("Not ready yet");
        }
        {
            let c = Pos2::new(r.right() - 3.0 * u, r.top() + 52.0 * u);
            let b = Rect::from_center_size(c, Vec2::new(5.5 * u, 12.0 * u));
            let resp = ui.interact(b, ui.scope_id().with("wave-side"), Sense::hover());
            ui.painter().rect_filled(b, 1.0, Color32::from_gray(0x2a));
            chevron(ui.painter(), c, 2.5 * u, false, if resp.hovered() { Color32::WHITE } else { DIM_TEXT });
            resp.on_hover_text("Not ready yet");
        }
        let items: [(f32, &str, f32); 3] = [(30.0, "+", 0.5), (52.0, "RST", 0.0), (75.0, "-", 2.0)];
        for (y, label, factor) in items {
            let c = Pos2::new(cx, r.top() + y * u);
            let hit = Rect::from_center_size(c, Vec2::splat(18.0 * u));
            let resp = ui.interact(hit, ui.scope_id().with(("zoom", label)), Sense::click());
            let col = if resp.hovered() { Color32::WHITE } else { DIM_TEXT };
            if label == "RST" {
                ui.painter().text(c - Vec2::new(4.0 * u, 0.0), egui::Align2::CENTER_CENTER, label, theme::bold(6.5 * u), col);
            } else {
                // A magnifier with + or −.
                let p = ui.painter();
                let rr = 5.0 * u;
                p.circle_stroke(c, rr, Stroke::new(1.2, col));
                p.line_segment([c + Vec2::splat(rr * 0.7), c + Vec2::splat(rr * 1.5)], Stroke::new(1.5, col));
                p.line_segment([c - Vec2::new(rr * 0.5, 0.0), c + Vec2::new(rr * 0.5, 0.0)], Stroke::new(1.2, col));
                if label == "+" {
                    p.line_segment([c - Vec2::new(0.0, rr * 0.5), c + Vec2::new(0.0, rr * 0.5)], Stroke::new(1.2, col));
                }
            }
            if resp.clicked() {
                for d in &mut self.perf.decks {
                    d.visible_s = if factor == 0.0 { 8.0 } else { (d.visible_s * factor).clamp(1.0, 64.0) };
                }
            }
        }
    }

    fn perf_wave(&mut self, ui: &mut egui::Ui, area: Rect, n: u8) {
        let i = usize::from(n - 1);
        let id = self.perf.decks[i].track;
        let a = id.and_then(|id| self.analysis_for(id));
        let cues = id.and_then(|id| self.lib.track(id)).map(|t| t.cues.clone()).unwrap_or_default();
        let color = self.prefs.wave_color();
        let count = self.prefs.beat_count;
        let d = &mut self.perf.decks[i];
        let pos = d.player.scrub_target().unwrap_or_else(|| d.player.position_s());
        let looping = d.player.loop_marks();
        let cue_point = id.map(|_| d.cue_point);
        let wave = d.player.wave.clone().filter(|_| d.player.track_id == id);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let input = waveform::detail(
            &mut c,
            area.size(),
            a.as_deref(),
            pos,
            d.visible_s,
            &cues,
            cue_point,
            looping,
            color,
            &waveform::GridView { editing: false, marker: None, area: None, count, phrases: false, perf: true },
            wave.as_deref(),
        );
        let dur = d.player.duration_s();
        match input {
            DetailInput::ScrubStart if d.player.is_ready() => {
                d.scrub = Some(d.player.is_playing());
                d.player.begin_scrub();
            }
            DetailInput::ScrubBy(dt) if d.scrub.is_some() => {
                let from = d.player.scrub_target().unwrap_or(pos);
                d.player.scrub_to((from + dt).clamp(0.0, dur));
            }
            DetailInput::ScrubEnd => {
                if let Some(was) = d.scrub.take() {
                    d.player.end_scrub(was);
                }
            }
            DetailInput::Zoom(f) => {
                let v = (d.visible_s * f).clamp(1.0, 64.0);
                // Zoom all decks together, so their beats line up on screen.
                for d in &mut self.perf.decks {
                    d.visible_s = v;
                }
            }
            _ => {}
        }
    }

    /// One deck, as rekordbox draws it: the header (artwork, title, artist, BPM, key, times,
    /// KEY SYNC, BEAT SYNC, MASTER), the overview, then pads, the loop block, CUE and PLAY, the
    /// jog and SLIP / Q / MT. The right-hand decks have the pads and loop block on the outside.
    fn perf_deck(&mut self, ui: &mut egui::Ui, r: Rect, n: u8) {
        let i = usize::from(n - 1);
        let four = self.perf_four();
        let right = n.is_multiple_of(2);
        let focus = self.perf.focus == n;
        let id = self.perf.decks[i].track;
        let track = id.and_then(|id| self.lib.track(id)).cloned();
        let a = id.and_then(|id| self.analysis_for(id));
        let color = self.prefs.wave_color();
        let art = track.as_ref().and_then(|t| self.artwork_texture(ui.ctx(), t.id));
        let shift = self.perf.decks[i].c().p.pitch_adjust.get().round() as i32;
        let key = track.as_ref().map(|t| self.shifted_key(&t.key, shift)).unwrap_or_default();
        let d = &self.perf.decks[i];
        let c = d.c();
        let loaded = d.player.is_ready();
        let pos = d.player.scrub_target().unwrap_or_else(|| d.player.position_s());
        let dur = d.player.duration_s();

        // Unit grids: x in 1430 units across the deck; the header, overview and the lower part
        // have their own heights (rekordbox's 4Deck layout is flatter).
        let (head_u, ov_u, low_u) = if four { (65.0, 50.0, 182.0) } else { (90.0, 73.0, 220.0) };
        let sum = head_u + ov_u + low_u;
        let sx = r.width() / 1430.0;
        let hy = r.height() * head_u / sum;
        let oy = r.height() * ov_u / sum;
        let ly = r.height() * low_u / sum;
        let head = Grid { o: r.min, sx, sy: hy / 90.0 };
        let ov = Rect::from_min_size(Pos2::new(r.left() + 4.0 * sx, r.top() + hy), Vec2::new(r.width() - 8.0 * sx, oy - 2.0 * sx));
        let low = Grid { o: Pos2::new(r.left(), r.top() + hy + oy), sx, sy: ly / 220.0 };
        let hs = head.s();
        let ls = low.s();
        {
            let p = ui.painter();
            p.rect_filled(r, 0.0, DECK_BG);
            p.rect_filled(Rect::from_min_max(Pos2::new(r.left(), ov.top()), Pos2::new(r.right(), ov.bottom())), 0.0, Color32::BLACK);
            // A thin black frame between decks and the mixer.
            p.rect_stroke(r, 0.0, Stroke::new(2.0 * sx.max(0.5), Color32::BLACK), egui::StrokeKind::Inside);
        }
        // Clicking anywhere on the deck makes it the one to load into.
        if ui.interact(r, ui.scope_id().with("bg"), Sense::click()).clicked() {
            self.perf.focus = n;
        }
        // Tracks dropped on the deck load into it (after drawing).
        let mut dropped = None;
        if egui::DragAndDrop::has_payload_of_type::<crate::DragTracks>(ui.ctx()) && ui.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p))) {
            ui.painter().rect_stroke(r.shrink(1.0), 0.0, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(id) = egui::DragAndDrop::take_payload::<crate::DragTracks>(ui.ctx()).and_then(|p| p.0.first().copied()) {
                    self.perf.focus = n;
                    dropped = Some(id);
                }
            }
        }

        // ---- header
        {
            let p = ui.painter().clone();
            p.text(head.p(14.0, 8.0), egui::Align2::LEFT_TOP, n.to_string(), theme::bold(20.0 * hs), if focus { theme::ACCENT } else { Color32::WHITE });
            let art_r = head.r(42.0, 14.0, 100.0, 72.0);
            match &art {
                Some(tex) => {
                    p.image(tex.id(), art_r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    p.rect_filled(art_r, 0.0, Color32::from_gray(0x2a));
                    p.circle_stroke(art_r.center(), art_r.width() * 0.36, Stroke::new(art_r.width() * 0.1, Color32::from_gray(0x1c)));
                    p.circle_filled(art_r.center(), art_r.width() * 0.07, Color32::from_gray(0x1c));
                }
            }
            let tx = 112.0;
            let title_clip = head.r(tx, 0.0, 1010.0, 50.0);
            let tp = p.with_clip_rect(title_clip);
            match &track {
                Some(t) => {
                    tp.text(head.p(tx, 16.0), egui::Align2::LEFT_TOP, t.display_title(), theme::bold(27.0 * hs), Color32::WHITE);
                    let line = 66.0;
                    p.with_clip_rect(head.r(tx, 50.0, 310.0, 90.0)).text(head.p(tx, line), egui::Align2::LEFT_CENTER, &t.artist, egui::FontId::proportional(19.0 * hs), ARTIST);
                    let bpm = c.bpm.get();
                    let bpm_text = if loaded && bpm > 0.0 { format!("{bpm:.2}") } else { format!("{:.2}", t.bpm) };
                    let b = p.text(head.p(318.0, line), egui::Align2::LEFT_CENTER, bpm_text, egui::FontId::proportional(19.0 * hs), Color32::WHITE);
                    p.text(Pos2::new(b.right() + 8.0 * hs, b.center().y), egui::Align2::LEFT_CENTER, &key, egui::FontId::proportional(19.0 * hs), Color32::WHITE);
                }
                None => {
                    let text = if d.player.is_loading() { "Loading…" } else { "Not Loaded." };
                    tp.text(head.p(tx, 18.0), egui::Align2::LEFT_TOP, text, theme::bold(27.0 * hs), Color32::from_gray(0x44));
                }
            }
            // Remaining and elapsed time, tenths shown.
            let left = (dur - pos).max(0.0);
            let warn = loaded && left < 30.0 && dur > 0.0;
            let dim = Color32::from_gray(if loaded { 0x80 } else { 0x44 });
            let main = if !loaded { dim } else if warn { RED } else { Color32::WHITE };
            p.text(head.p(1020.0, 62.0), egui::Align2::RIGHT_CENTER, format!("-{}", clock_t(left)), egui::FontId::proportional(24.0 * hs), main);
            p.text(head.p(1030.0, 62.0), egui::Align2::LEFT_CENTER, clock_t(pos), egui::FontId::proportional(24.0 * hs), dim);
        }
        // KEY SYNC and the key shift under it.
        let key_on = self.perf.decks[i].key_sync;
        if flat(ui, head.r(1158.0, 21.0, 1276.0, 43.0), ui.scope_id().with("keysync"), &["KEY SYNC"], key_on, Look::Fill, 14.0 * hs).clicked() {
            self.perf.decks[i].key_sync = !key_on;
            if key_on {
                e().set(&c.p.pitch_adjust, 0.0);
            }
        }
        {
            let y = 67.0;
            let col = if loaded { Color32::WHITE } else { Color32::from_gray(0x55) };
            for (x, step) in [(1168.0, -1.0), (1268.0, 1.0)] {
                let hit = head.r(x - 12.0, y - 11.0, x + 12.0, y + 11.0);
                let resp = ui.interact(hit, ui.scope_id().with(("keyshift", x as i32)), Sense::click());
                chevron(ui.painter(), hit.center(), 5.0 * hs, step > 0.0, if resp.hovered() { theme::ACCENT } else { col });
                if resp.clicked() {
                    self.perf.decks[i].key_sync = false;
                    e().set(&c.p.pitch_adjust, (c.p.pitch_adjust.get() + step).clamp(-12.0, 12.0));
                }
            }
            if loaded {
                let p = ui.painter();
                p.text(head.p(1205.0, y), egui::Align2::CENTER_CENTER, &key, theme::bold(17.0 * hs), Color32::WHITE);
                p.text(head.p(1243.0, y), egui::Align2::CENTER_CENTER, if shift == 0 { "±0".to_string() } else { format!("{shift:+}") }, theme::bold(17.0 * hs), Color32::WHITE);
            }
        }
        if flat(ui, head.r(1300.0, 14.0, 1374.0, 53.0), ui.scope_id().with("beatsync"), &["BEAT", "SYNC"], c.p.sync_enabled.get_bool(), Look::Fill, 14.0 * hs).clicked() {
            press(&c.p.sync_enabled, true);
        }
        let leader = c.p.sync_mode.get() >= 2.0;
        if flat(ui, head.r(1300.0, 58.0, 1418.0, 80.0), ui.scope_id().with("master"), &["MASTER"], leader, Look::Outline(CUE_ON), 14.0 * hs).clicked() {
            e().set(&c.p.sync_leader, if leader { 0.0 } else { 1.0 });
        }

        // ---- overview
        {
            let d = &self.perf.decks[i];
            let cues = track.as_ref().map(|t| t.cues.clone()).unwrap_or_default();
            let looping = d.player.loop_marks();
            let wave = d.player.wave.clone().filter(|_| d.player.track_id == id);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(ov));
            if let Some(t) = waveform::overview(&mut cu, ov.size(), a.as_deref(), pos, &cues, looping, color, wave.as_deref()) {
                // Seeking a playing deck by hand is a jump, as on a CDJ's touch strip.
                d.player.seek(t);
            }
        }

        // ---- lower part. Positions for the left-hand decks; right-hand decks mirror the pads,
        // the loop block and the side column.
        let mx = |x0: f32, x1: f32| if right { (1430.0 - x1, 1430.0 - x0) } else { (x0, x1) };
        // Side column, as rekordbox's: two tabs, the pads (and the deck's controls) and GRID
        // EDIT / PHRASE EDIT. The tempo is changed with − / + on the jog.
        {
            let (x0, x1) = if right { (1384.0, 1430.0) } else { (0.0, 46.0) };
            let side = low.r(x0, 0.0, x1, 220.0);
            ui.painter().rect_filled(side, 0.0, SIDE_BG);
            let grid_tab = self.perf.decks[i].grid_tab;
            for (k, tip) in [(0, "Pads"), (1, "Grid edit / phrase edit")] {
                let t = low.r(x0, 70.0 * k as f32, x1, 70.0 * (k + 1) as f32);
                let on = grid_tab == (k == 1);
                let resp = ui.interact(t, ui.scope_id().with(("side-tab", k)), Sense::click()).on_hover_text(tip);
                if resp.clicked() {
                    self.perf.decks[i].grid_tab = k == 1;
                }
                let p = ui.painter();
                p.rect_filled(t, 0.0, if on { Color32::from_gray(0x1e) } else { SIDE_BG });
                let col = if on || resp.hovered() { Color32::WHITE } else { Color32::from_gray(0x80) };
                let ic = t.center();
                if k == 0 {
                    let s = 4.5 * ls;
                    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                        p.rect_filled(Rect::from_center_size(ic + Vec2::new(dx, dy) * s * 0.65, Vec2::splat(s)), 1.0, col);
                    }
                } else {
                    // Beat lines, the second one thicker, as rekordbox's icon.
                    for (dx, w) in [(-6.0, 1.2), (-2.5, 2.6), (1.5, 1.2), (4.5, 1.2), (7.5, 2.6)] {
                        p.line_segment([ic + Vec2::new(dx * ls, -8.0 * ls), ic + Vec2::new(dx * ls, 8.0 * ls)], Stroke::new(w * ls, col));
                    }
                }
            }
        }
        if self.perf.decks[i].grid_tab {
            self.perf_grid(ui, &low, right, i, pos, dur, loaded, track.as_ref(), a.clone());
            if let Some(id) = dropped {
                self.perf_load(n, id);
            }
            return;
        }
        // ACTIVE CENSOR runs whatever the pads show: from an IN, for as long as the section
        // lasts at the deck's speed, the effect plays over the track.
        {
            let sections = id.and_then(|t| self.prefs.perf_censors.get(&t)).cloned().unwrap_or_default();
            let now = ui.input(|inp| inp.time);
            let cs = self.perf.decks[i].censor;
            let playing = self.perf.decks[i].player.is_playing();
            let fx_pad = &padfx::CENSOR[cs.fx];
            match cs.until {
                Some(t) if !cs.on || !playing || now >= t => {
                    padfx::set(i, c, fx_pad, false);
                    self.perf.decks[i].censor.until = None;
                }
                Some(_) => ui.ctx().request_repaint(),
                None if cs.on && playing && loaded => {
                    if let Some((_, b)) = sections.iter().find(|(a, b)| pos >= *a && pos < *b) {
                        let speed = (c.bpm.get() / c.file_bpm.get()).clamp(0.1, 4.0);
                        let speed = if speed.is_finite() { speed } else { 1.0 };
                        padfx::set(i, c, fx_pad, true);
                        self.perf.decks[i].censor.until = Some(now + (b - pos) / speed);
                    }
                }
                None => {}
            }
        }
        // Pads.
        let (pads_x0, pads_x1) = if right { (506.0, 1366.0) } else { (64.0, 925.0) };
        let mode = self.perf.decks[i].pad_mode;
        let shift_key = ui.input(|i| i.modifiers.shift);
        let col_w = (pads_x1 - pads_x0 - 4.0) / 2.0;
        if mode == PadMode::MemoryCue {
            self.memory_panel(ui, &low, i, (pads_x0, pads_x1), right);
        }
        // MEMORY CUE has its list in place of the pads.
        let keys = mode == PadMode::Keyboard && !self.perf.decks[i].key_edit;
        if keys {
            self.keyboard_keys(ui, &low, i, (pads_x0, pads_x1));
        }
        // The 16 pads, A–P in four columns, two shown; they scroll sideways smoothly (the wheel,
        // a swipe or the bar under them), as rekordbox's.
        let area = low.r(pads_x0, 20.0, pads_x1, 150.0);
        let pad_mode = mode != PadMode::MemoryCue && !keys;
        if pad_mode && ui.rect_contains_pointer(area) {
            let d = ui.input(|inp| inp.smooth_scroll_delta);
            let px = -(d.x + d.y);
            if px != 0.0 {
                let step_px = low.r(0.0, 0.0, col_w + 4.0, 1.0).width();
                let sc = &mut self.perf.decks[i].pad_scroll;
                *sc = (*sc + px / step_px).clamp(0.0, 2.0);
            }
        }
        let scroll = if matches!(mode, PadMode::Slicer | PadMode::SeqCall | PadMode::Censor) { 0.0 } else { self.perf.decks[i].pad_scroll };
        let first = scroll.floor() as usize;
        // SLICER: the beats in seconds, the range's first beat (it follows the playhead from one
        // range to the next) and the slice playing now.
        let beat_s: Vec<f64> = if mode == PadMode::Slicer { a.as_ref().map(|a| a.beats.iter().map(|b| f64::from(b.time_ms) / 1000.0).collect()).unwrap_or_default() } else { Vec::new() };
        let slicer_now = if mode == PadMode::Slicer && loaded && beat_s.len() > 8 {
            let sl = &mut self.perf.decks[i].slicer;
            let at = beat_s.partition_point(|b| *b <= pos).saturating_sub(1);
            let held = ui.data(|d| d.get_temp::<bool>(ui.scope_id().with("slice-held"))).unwrap_or(false);
            match sl.start {
                Some(st) if held || (st..st + sl.beats).contains(&at) => {}
                _ => sl.start = Some(at / sl.beats * sl.beats),
            }
            let st = sl.start.unwrap_or(0);
            let per = sl.beats / 8;
            Some((st, per, (at >= st).then(|| (at - st) / per).filter(|k| *k < 8)))
        } else {
            None
        };
        // Hot cue names (their comments), for HOT CUE's pads.
        let names: Vec<String> = (1..=16u32).map(|n| track.as_ref().and_then(|t| t.cues.iter().find(|c| c.hot_cue == n)).map(|c| c.comment.clone()).unwrap_or_default()).collect();
        let visible: Vec<usize> = if matches!(mode, PadMode::Slicer | PadMode::SeqCall | PadMode::Censor) { (0..8).collect() } else if pad_mode { (first..(first + 3).min(4)).flat_map(|col| (0..4).map(move |row| col * 4 + row)).collect() } else { Vec::new() };
        for k in visible {
            let (col, row) = ((k / 4) as f32, (k % 4) as f32);
            let x0 = pads_x0 + (col - scroll) * (col_w + 4.0);
            let y0 = 20.0 + row * 35.0;
            let b = low.r(x0, y0, x0 + col_w, y0 + 30.0);
            let hit = b.intersect(area);
            if hit.width() < 1.0 {
                continue;
            }
            let pid = ui.scope_id().with(("pad", k));
            let resp = ui.interact(hit, pid, Sense::click_and_drag());
            let (label, lit, fill) = 'pad: {
                match mode {
                PadMode::MemoryCue => break 'pad (String::new(), false, PAD_BG),
                PadMode::HotCue => {
                    let h = &c.p.hotcues[k];
                    let num = (k + 1) as u32;
                    let set = h.enabled.get() > 0.0;
                    // A click on the screen pad plays from the hot cue and goes on playing, as
                    // rekordbox's (a controller's pad keeps the CDJ's play-while-held); an
                    // empty pad sets it. The ✕ shown on a set pad under the pointer clears it.
                    let over_x = set && resp.hover_pos().is_some_and(|pt| pad_clear_rect(b, ls).contains(pt));
                    let down = resp.is_pointer_button_down_on();
                    let was = ui.data(|d| d.get_temp::<bool>(pid)).unwrap_or(false);
                    if (resp.clicked() && shift_key) || resp.secondary_clicked() {
                        press(&h.clear, true);
                        press(&h.clear, false);
                    } else if !shift_key && down != was {
                        ui.data_mut(|d| d.insert_temp(pid, down));
                        if down {
                            let ctrl = if over_x { &h.clear } else if set { &h.gotoandplay } else { &h.activate };
                            press(ctrl, true);
                            press(ctrl, false);
                        }
                    }
                    if over_x {
                        resp.clone().on_hover_text(format!("Delete Hot Cue {}", (b'A' + k as u8) as char));
                    }
                    let col = if h.kind.get() == 4.0 { LOOP } else { waveform::hot_cue_color(num) };
                    let letter = (b'A' + (k) as u8) as char;
                    (letter.to_string(), set, col)
                }
                PadMode::BeatLoop => {
                    let size = PAD_LOOPS[k];
                    let lc = BEAT_SIZES.iter().position(|s| (*s - size).abs() < 1e-9).map(|j| &c.beatloops[j]);
                    let lit = lc.is_some_and(|a| a[2].get_bool());
                    if let Some(a) = lc {
                        held(ui, &resp, pid, &a[0]);
                    }
                    (beats_label(size), lit, LOOP)
                }
                PadMode::BeatJump => {
                    let jump = PAD_JUMPS[k];
                    let (size, fwd) = (jump.abs(), jump > 0.0);
                    if let Some(a) = BEAT_SIZES.iter().position(|s| (*s - size).abs() < 1e-9).map(|j| &c.beatloops[j]) {
                        held(ui, &resp, pid, &a[if fwd { 3 } else { 4 }]);
                    }
                    let label = if fwd { format!("+{}", beats_label(size)) } else { format!("-{}", beats_label(size)) };
                    (label, resp.is_pointer_button_down_on(), theme::ACCENT)
                }
                PadMode::Keyboard if self.perf.decks[i].key_edit => {
                    // KEYBOARD Edit: the pads are hot cues; a set one is picked, an empty one
                    // is set here and picked.
                    let h = k;
                    let hc = &c.p.hotcues[h];
                    let set = hc.enabled.get() > 0.0;
                    // On the press, and the press is marked held so the key pad that takes this
                    // place does not play it.
                    let pressed = resp.hovered() && ui.input(|inp| inp.pointer.primary_pressed());
                    resp.clone().on_hover_text("Set or select a Hot Cue to use in a KEYBOARD function");
                    if pressed && loaded {
                        ui.data_mut(|d| d.insert_temp(pid, true));
                        if !set {
                            press(&hc.set, true);
                            press(&hc.set, false);
                        }
                        let d = &mut self.perf.decks[i];
                        d.key_cue = Some(h);
                        d.key_edit = false;
                    }
                    let letter = (b'A' + h as u8) as char;
                    (letter.to_string(), set, waveform::hot_cue_color(h as u32 + 1))
                }
                PadMode::Keyboard => break 'pad (String::new(), false, PAD_BG),
                PadMode::PadFx => {
                    // On while held, as rekordbox's.
                    let pf = padfx::pad(self.perf.decks[i].padfx_bank, k);
                    let down = resp.is_pointer_button_down_on();
                    let was = ui.data(|d| d.get_temp::<bool>(pid)).unwrap_or(false);
                    if down != was {
                        ui.data_mut(|d| d.insert_temp(pid, down));
                        padfx::set(i, c, pf, down);
                    }
                    (String::new(), down, pf.color)
                }
                PadMode::Censor => {
                    let cs = self.perf.decks[i].censor;
                    let clicked = resp.clicked() && loaded;
                    if k < 4 {
                        // The effect.
                        if clicked && cs.fx != k {
                            if cs.until.is_some() {
                                padfx::set(i, c, &padfx::CENSOR[cs.fx], false);
                                padfx::set(i, c, &padfx::CENSOR[k], true);
                            }
                            self.perf.decks[i].censor.fx = k;
                        }
                        break 'pad (padfx::CENSOR[k].name.to_string(), cs.fx == k, theme::ACCENT);
                    }
                    let tid = id.unwrap_or(0);
                    match k {
                        4 => {
                            if clicked {
                                self.perf.decks[i].censor.pending = Some(pos);
                            }
                            ("IN".to_string(), cs.pending.is_some(), theme::ACCENT)
                        }
                        5 => {
                            if clicked {
                                if let Some(a) = cs.pending.filter(|a| pos > *a) {
                                    let v = self.prefs.perf_censors.entry(tid).or_default();
                                    v.push((a, pos));
                                    v.sort_by(|x, y| x.0.total_cmp(&y.0));
                                    self.perf.decks[i].censor.pending = None;
                                    self.save_prefs();
                                }
                            }
                            ("OUT".to_string(), false, theme::ACCENT)
                        }
                        6 => {
                            if clicked {
                                // The section the deck is in, else the nearest.
                                if let Some(v) = self.prefs.perf_censors.get_mut(&tid) {
                                    let at = v.iter().position(|(a, b)| pos >= *a && pos < *b).or_else(|| {
                                        (0..v.len()).min_by(|x, y| (v[*x].0 - pos).abs().total_cmp(&(v[*y].0 - pos).abs()))
                                    });
                                    if let Some(at) = at {
                                        v.remove(at);
                                    }
                                    self.perf.decks[i].censor.pending = None;
                                    self.save_prefs();
                                }
                            }
                            ("CLEAR".to_string(), false, theme::ACCENT)
                        }
                        _ => {
                            if clicked {
                                self.perf.decks[i].censor.on = !cs.on;
                            }
                            ("ON/OFF".to_string(), cs.on, theme::ACCENT)
                        }
                    }
                }
                PadMode::SeqCall => {
                    // The sampler's saved sequences: a pad loads its one and plays it; the one
                    // playing stops.
                    let saved = self.prefs.perf_sampler_seqs.get(k).is_some_and(|s| !s.hits.is_empty());
                    let q = &e().seq;
                    let playing = q.play.get_bool() && usize::from(self.prefs.perf_sampler_pattern) == k;
                    if saved {
                        resp.clone().on_hover_text("Call this sequence and play it");
                    }
                    if resp.clicked() && saved {
                        if q.rec.get_bool() {
                            self.status = "Invalid operation. Not available during sequencer playback/recording.".into();
                        } else if playing {
                            e().set(&q.play, 0.0);
                        } else {
                            self.load_pattern(k as u8);
                            e().set(&q.play, 1.0);
                        }
                    }
                    let label = if saved { format!("SEQUENCE {}", k + 1) } else { String::new() };
                    (label, playing, theme::ACCENT)
                }
                PadMode::Slicer => {
                    let Some((st, per, now)) = slicer_now else { break 'pad ((k + 1).to_string(), false, PAD_BG) };
                    let down = resp.is_pointer_button_down_on();
                    let was = ui.data(|d| d.get_temp::<bool>(pid)).unwrap_or(false);
                    if down != was {
                        ui.data_mut(|d| d.insert_temp(pid, down));
                        ui.data_mut(|d| d.insert_temp(ui.scope_id().with("slice-held"), down));
                        if down {
                            let t = beat_s.get(st + k * per).copied().unwrap_or(0.0);
                            let size = per as f64 * self.perf.decks[i].slicer.roll;
                            e().set(&c.p.slice_size, size);
                            e().set(&c.p.slice, t * c.track_samplerate.get());
                        } else {
                            e().set(&c.p.slice, -1.0);
                        }
                    }
                    ((k + 1).to_string(), down || now == Some(k), theme::ACCENT)
                }
                PadMode::KeyShift => {
                    let semis = PAD_KEYS[k];
                    let lit = (c.p.pitch_adjust.get() - semis).abs() < 1e-6;
                    if resp.clicked() {
                        self.perf.decks[i].key_sync = false;
                        e().set(&c.p.pitch_adjust, if lit { 0.0 } else { semis });
                    }
                    (if semis == 0.0 { "0".to_string() } else { format!("{semis:+}") }, lit, theme::ACCENT)
                }
            }
            };
            let p = ui.painter().with_clip_rect(area);
            if mode == PadMode::HotCue || (mode == PadMode::Keyboard && self.perf.decks[i].key_edit) {
                // A hot cue pad as rekordbox's: dark, with the cue's colour chip and letter, then
                // its name; brighter while it plays from it. An empty one shows a grey letter.
                let held_on = c.p.hotcues[k].enabled.get() >= 2.0;
                p.rect_filled(b, 1.5, if held_on { Color32::from_gray(0x34) } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                if lit {
                    let chip = Rect::from_center_size(Pos2::new(b.left() + 17.0 * ls, b.center().y), Vec2::splat(19.0 * ls));
                    p.rect_filled(chip, 1.0, fill);
                    p.text(chip.center(), egui::Align2::CENTER_CENTER, &label, egui::FontId::proportional(16.0 * ls), Color32::BLACK);
                    let name = &names[k];
                    let hovered = resp.hovered() && mode == PadMode::HotCue;
                    let x = pad_clear_rect(b, ls);
                    let text_end = if hovered { x.left() } else { b.right() - 2.0 };
                    let p2 = p.with_clip_rect(Rect::from_min_max(b.min, Pos2::new(text_end, b.bottom())).intersect(area));
                    p2.text(Pos2::new(chip.right() + 8.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(16.0 * ls), Color32::WHITE);
                    if hovered {
                        // The ✕ that clears it (drawn: the font has no such glyph).
                        let (cx, h) = (x.center(), 6.0 * ls);
                        let st = Stroke::new(1.6 * ls, Color32::WHITE);
                        p.line_segment([cx - Vec2::splat(h), cx + Vec2::splat(h)], st);
                        p.line_segment([cx + Vec2::new(-h, h), cx + Vec2::new(h, -h)], st);
                    }
                } else {
                    p.text(Pos2::new(b.left() + 12.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(16.0 * ls), Color32::from_gray(0x5a));
                }
            } else if mode == PadMode::Censor {
                // Left: the effects, the chosen one framed in blue, with its beat on the right.
                // Right: IN, OUT, CLEAR, ON/OFF in the middle, lit when on.
                p.rect_filled(b, 1.5, if resp.hovered() && loaded { Color32::from_gray(0x1e) } else { PAD_BG });
                let font = egui::FontId::proportional(16.0 * ls);
                if k < 4 {
                    let pf = &padfx::CENSOR[k];
                    p.text(Pos2::new(b.left() + 6.0 * ls, b.top() + 10.0 * ls), egui::Align2::LEFT_CENTER, pf.name, font.clone(), Color32::WHITE);
                    p.text(Pos2::new(b.right() - 6.0 * ls, b.bottom() - 9.0 * ls), egui::Align2::RIGHT_CENTER, padfx::value_label(pf), egui::FontId::proportional(13.0 * ls), Color32::WHITE);
                    if lit {
                        p.rect_stroke(b, 1.5, Stroke::new(1.5, fill), egui::StrokeKind::Inside);
                    }
                } else {
                    let col = if !loaded { Color32::from_gray(0x5a) } else if lit { fill } else { Color32::WHITE };
                    p.text(b.center(), egui::Align2::CENTER_CENTER, &label, font, col);
                }
            } else if mode == PadMode::SeqCall {
                // A sequence pad: its name, and its length on the right; lit while it plays.
                p.rect_filled(b, 1.5, if lit { Color32::from_gray(0x34) } else if resp.hovered() && !label.is_empty() { Color32::from_gray(0x1e) } else { PAD_BG });
                if let Some(sq) = self.prefs.perf_sampler_seqs.get(k).filter(|_| !label.is_empty()) {
                    let font = egui::FontId::proportional(16.0 * ls);
                    p.text(Pos2::new(b.left() + 12.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, &label, font.clone(), if lit { fill } else { Color32::WHITE });
                    let bars = if sq.bars <= 1 { "1Bar".to_string() } else { format!("{}Bars", sq.bars) };
                    p.text(Pos2::new(b.right() - 10.0 * ls, b.center().y), egui::Align2::RIGHT_CENTER, bars, font, Color32::from_gray(0xa0));
                }
            } else if mode == PadMode::Slicer {
                // A slice pad: its number in the middle; the slice playing is lit.
                p.rect_filled(b, 1.5, if lit { fill } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                let col = if lit { Color32::WHITE } else if slicer_now.is_some() { Color32::from_gray(0xc8) } else { Color32::from_gray(0x5a) };
                p.text(b.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(16.0 * ls), col);
            } else if mode == PadMode::PadFx {
                // rekordbox's PAD FX pad: the colour chip, a white R box for release FX, the
                // name, and its beat or level on the right; brighter while held.
                let pf = padfx::pad(self.perf.decks[i].padfx_bank, k);
                p.rect_filled(b, 1.5, if lit { Color32::from_gray(0x34) } else if resp.hovered() { Color32::from_gray(0x1e) } else { PAD_BG });
                let chip = Rect::from_center_size(Pos2::new(b.left() + 12.0 * ls, b.center().y), Vec2::splat(11.0 * ls));
                p.rect_filled(chip, 0.0, fill);
                let font = egui::FontId::proportional(16.0 * ls);
                let mut x = chip.right() + 8.0 * ls;
                if pf.release {
                    let rb = Rect::from_min_size(Pos2::new(x, b.center().y - 8.0 * ls), Vec2::splat(16.0 * ls));
                    p.rect_filled(rb, 1.0, Color32::WHITE);
                    p.text(rb.center(), egui::Align2::CENTER_CENTER, "R", theme::bold(13.0 * ls), Color32::BLACK);
                    x = rb.right() + 4.0 * ls;
                }
                p.text(Pos2::new(x, b.center().y), egui::Align2::LEFT_CENTER, pf.name, font.clone(), Color32::WHITE);
                p.text(Pos2::new(b.right() - 10.0 * ls, b.center().y), egui::Align2::RIGHT_CENTER, padfx::value_label(pf), font, Color32::WHITE);
            } else {
                let hover = resp.hovered() && !lit;
                p.rect_filled(b, 1.5, if lit { fill } else if hover { Color32::from_gray(0x1e) } else { PAD_BG });
                let text_col = if lit { Color32::BLACK } else { Color32::from_gray(0x5a) };
                p.text(Pos2::new(b.left() + 9.0 * ls, b.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(17.0 * ls), text_col);
            }
        }
        // The page bar under the pads: A–H or I–P.
        if !matches!(mode, PadMode::MemoryCue | PadMode::Slicer | PadMode::SeqCall | PadMode::Censor) {
            let bar = low.r(pads_x0, 158.0, pads_x1, 162.0);
            let p = ui.painter();
            p.rect_filled(bar, 0.0, Color32::from_gray(0x30));
            if keys {
                // KEYBOARD's scroll bar: a click or a drag moves the keys there.
                let max = (KEY_COLS - 2) as f32;
                let w = bar.width() * 2.0 / KEY_COLS as f32;
                let x = bar.left() + (bar.width() - w) * self.perf.decks[i].key_scroll / max;
                p.rect_filled(Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(w, bar.height())), 0.0, Color32::from_gray(0x70));
                let hit = bar.expand2(Vec2::new(0.0, 4.0 * ls));
                let resp = ui.interact(hit, ui.scope_id().with("key-scroll"), Sense::click_and_drag());
                if let Some(pt) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
                    let f = ((pt.x - bar.left() - w / 2.0) / (bar.width() - w)).clamp(0.0, 1.0);
                    self.perf.decks[i].key_scroll = f * max;
                }
            } else {
                // The pads' scroll bar (A–H … I–P): a click or a drag moves them there.
                let w = bar.width() / 2.0;
                let x = bar.left() + (bar.width() - w) * self.perf.decks[i].pad_scroll / 2.0;
                p.rect_filled(Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(w, bar.height())), 0.0, Color32::from_gray(0x70));
                let hit = bar.expand2(Vec2::new(0.0, 4.0 * ls));
                let resp = ui.interact(hit, ui.scope_id().with("bank"), Sense::click_and_drag()).on_hover_text("Pads A–H / I–P");
                if let Some(pt) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
                    let f = ((pt.x - bar.left() - w / 2.0) / (bar.width() - w)).clamp(0.0, 1.0);
                    self.perf.decks[i].pad_scroll = f * 2.0;
                }
            }
        }
        // Pad mode.
        {
            let (x0, x1) = if right { (pads_x1 - 150.0, pads_x1) } else { (pads_x0, pads_x0 + 150.0) };
            let dd = low.r(x0, 172.0, x1, 204.0);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(dd));
            let mut job = egui::text::LayoutJob::default();
            job.append(mode.label(), 0.0, egui::TextFormat { font_id: theme::bold(14.0 * ls), color: Color32::WHITE, ..Default::default() });
            job.append("⌄", 10.0 * ls, egui::TextFormat { font_id: egui::FontId::proportional(16.0 * ls), color: Color32::WHITE, ..Default::default() });
            let btn = egui::Button::new(job).fill(BTN).corner_radius(2.0).min_size(dd.size());
            let mut pick = None;
            egui::containers::menu::MenuButton::from_button(btn).ui(&mut cu, |ui| {
                ui.set_min_width(130.0);
                theme::rb_menu_style(ui);
                // rekordbox's list; the modes rekordcraft lacks are there, greyed.
                for (label, m) in PAD_MENU {
                    let top = ui.cursor().top();
                    if theme::menu_tick(ui, m == Some(mode), m.is_some(), label) {
                        pick = m;
                        ui.close();
                    }
                    if m.is_none() {
                        let r = Rect::from_min_max(Pos2::new(ui.min_rect().left(), top), Pos2::new(ui.min_rect().right(), ui.cursor().top()));
                        ui.interact(r, ui.scope_id().with(("pad-mode-nr", label)), Sense::hover()).on_hover_text(format!("{label} is not ready yet"));
                    }
                }
            });
            if let Some(m) = pick {
                self.perf.decks[i].pad_mode = m;
            }
        }
        // ACTIVE CENSOR's row: to the previous or next section, and the effect's beat.
        if mode == PadMode::Censor {
            let total = 2.0 * 48.0 + 8.0 + 2.0 * 30.0 + 6.0;
            let mut x = if right { pads_x0 } else { pads_x1 - total };
            let tid = id.unwrap_or(0);
            for n in 0..4 {
                let w = if n < 2 { 48.0 } else { 30.0 };
                let r = low.r(x, 174.0, x + w, 202.0);
                x += w + if n == 1 { 8.0 } else { 3.0 };
                let (label, tip) = match n {
                    0 => ("◀", "Go to the previous censor section"),
                    1 => ("▶", "Go to the next censor section"),
                    2 => ("<", "The censor effect's beat is not ready yet"),
                    _ => (">", "The censor effect's beat is not ready yet"),
                };
                let resp = flat(ui, r, ui.scope_id().with(("censor-row", n)), &[label], false, Look::Fill, 13.0 * ls).on_hover_text(tip);
                if resp.clicked() && n < 2 {
                    let v = self.prefs.perf_censors.get(&tid).cloned().unwrap_or_default();
                    let to = if n == 0 { v.iter().rev().find(|(a, _)| *a < pos - 0.5).map(|(a, _)| *a) } else { v.iter().find(|(a, _)| *a > pos + 0.05).map(|(a, _)| *a) };
                    if let Some(t) = to {
                        self.perf.decks[i].player.seek(t);
                    }
                }
            }
        }
        // SLICER's row at the far end: Slicer Loop, the range back and on, its length in beats
        // and the roll's length.
        if mode == PadMode::Slicer {
            let ws = [34.0, 30.0, 30.0, 96.0, 84.0];
            let total: f32 = ws.iter().sum::<f32>() + 6.0 * (ws.len() - 1) as f32;
            let mut x = if right { pads_x0 } else { pads_x1 - total };
            let sl = self.perf.decks[i].slicer;
            for (n, w) in ws.into_iter().enumerate() {
                let r = low.r(x, 174.0, x + w, 202.0);
                x += w + 6.0;
                let id = ui.scope_id().with(("slicer", n));
                let range = format!("⋯ {} ⋯", sl.beats);
                let roll = format!("{} ⟲", beats_label(sl.roll));
                let (label, tip): (&str, &str) = match n {
                    0 => ("⟲", "Slicer Loop is not ready yet"),
                    1 => ("◀", "Jump back by the slicer range"),
                    2 => ("▶", "Jump on by the slicer range"),
                    3 => (&range, "The slicer range in beats: click for longer, right-click for shorter"),
                    _ => (&roll, "The slice roll's length: click for longer, right-click for shorter"),
                };
                let resp = flat(ui, r, id, &[label], false, Look::Fill, 13.0 * ls).on_hover_text(tip);
                let up = resp.clicked();
                let down = resp.secondary_clicked();
                let d = &mut self.perf.decks[i].slicer;
                match n {
                    // The track jumps by the range, and the range with it.
                    1 | 2 if up => {
                        let at = beat_s.partition_point(|b| *b <= pos).saturating_sub(1);
                        let to = if n == 1 { at.checked_sub(d.beats) } else { Some(at + d.beats).filter(|t| *t < beat_s.len()) };
                        if let (Some(to), Some(from)) = (to, beat_s.get(at)) {
                            d.start = None;
                            self.perf.decks[i].player.seek(beat_s[to] + (pos - from));
                        }
                    }
                    3 if up || down => {
                        let k = SLICER_RANGES.iter().position(|v| *v == d.beats).unwrap_or(0);
                        d.beats = SLICER_RANGES[if up { (k + 1).min(3) } else { k.saturating_sub(1) }];
                        d.start = None;
                    }
                    4 if up || down => {
                        let k = SLICER_ROLLS.iter().position(|v| *v == d.roll).unwrap_or(2);
                        d.roll = SLICER_ROLLS[if up { (k + 1).min(3) } else { k.saturating_sub(1) }];
                    }
                    _ => {}
                }
            }
        }
        // PAD FX: the settings gear beside the pad mode, and the banks 1 and 2 at the far end.
        if mode == PadMode::PadFx {
            let x = if right { pads_x1 - 150.0 - 8.0 - 30.0 } else { pads_x0 + 150.0 + 8.0 };
            let gear = low.r(x, 172.0, x + 30.0, 204.0);
            flat(ui, gear, ui.scope_id().with("padfx-gear"), &[""], false, Look::Fill, 12.0 * ls).on_hover_text("PAD FX settings are not ready yet");
            draw_gear(ui.painter(), gear.center(), 7.0 * ls, Color32::WHITE);
            let x0 = if right { pads_x0 } else { pads_x1 - 2.0 * 54.0 - 4.0 };
            for (n, bank) in [1u8, 2].into_iter().enumerate() {
                let bx = x0 + n as f32 * 58.0;
                let r = low.r(bx, 174.0, bx + 54.0, 202.0);
                let on = self.perf.decks[i].padfx_bank == bank;
                let resp = flat(ui, r, ui.scope_id().with(("padfx-bank", bank)), &[&bank.to_string()], on, Look::Fill, 13.0 * ls).on_hover_text(format!("PAD FX{bank}"));
                if resp.clicked() {
                    self.perf.decks[i].padfx_bank = bank;
                }
            }
        }
        // KEYBOARD: the Edit button (the pads then pick or set the hot cue) and the hot cue the
        // pads play, beside the pad mode, as rekordbox's.
        if mode == PadMode::Keyboard {
            let x = if right { pads_x1 - 150.0 - 8.0 - 30.0 } else { pads_x0 + 150.0 + 8.0 };
            let gear = low.r(x, 172.0, x + 30.0, 204.0);
            let editing = self.perf.decks[i].key_edit;
            let gresp = flat(ui, gear, ui.scope_id().with("key-edit"), &[""], editing, Look::Fill, 12.0 * ls).on_hover_text("KEYBOARD Edit button: Set or select a Hot Cue to use in a KEYBOARD function");
            draw_gear(ui.painter(), gear.center(), 7.0 * ls, if editing { Color32::BLACK } else { Color32::WHITE });
            if gresp.clicked() {
                self.perf.decks[i].key_edit = !editing;
            }
            let x2 = if right { x - 12.0 - 70.0 } else { x + 30.0 + 12.0 };
            let dd = low.r(x2, 172.0, x2 + 70.0, 204.0);
            let cue = keyboard_cue(self.perf.decks[i].key_cue, c);
            let resp = ui.interact(dd, ui.scope_id().with("key-cue"), Sense::click()).on_hover_text("Select a Hot Cue used in a KEYBOARD function");
            let p = ui.painter();
            p.rect_filled(dd, 2.0, if resp.hovered() { Color32::from_gray(0x3a) } else { BTN });
            let chip = Rect::from_center_size(Pos2::new(dd.left() + 22.0 * ls, dd.center().y), Vec2::splat(18.0 * ls));
            match cue {
                Some(h) => {
                    p.rect_filled(chip, 1.5, waveform::hot_cue_color(h as u32 + 1));
                    p.text(chip.center(), egui::Align2::CENTER_CENTER, ((b'A' + h as u8) as char).to_string(), theme::bold(13.0 * ls), Color32::BLACK);
                }
                None => {
                    p.text(chip.center(), egui::Align2::CENTER_CENTER, "–", theme::bold(13.0 * ls), Color32::from_gray(0x90));
                }
            }
            let o = Pos2::new(dd.right() - 18.0 * ls, dd.center().y);
            let st = Stroke::new(1.5, Color32::WHITE);
            p.line_segment([o + Vec2::new(-5.0, -2.5) * ls, o + Vec2::new(0.0, 2.5) * ls], st);
            p.line_segment([o + Vec2::new(0.0, 2.5) * ls, o + Vec2::new(5.0, -2.5) * ls], st);
            let mut pick = None;
            egui::Popup::menu(&resp).show(|ui| {
                theme::rb_menu_style(ui);
                let set: Vec<usize> = (0..16).filter(|&h| c.p.hotcues[h].enabled.get() > 0.0).collect();
                if set.is_empty() {
                    ui.label("If no Hot Cues are displayed, click a KEYBOARD Edit button to set a Hot Cue.");
                }
                for h in set {
                    let letter = ((b'A' + h as u8) as char).to_string();
                    if theme::menu_tick(ui, cue == Some(h), true, &letter) {
                        pick = Some(h);
                        ui.close();
                    }
                }
            });
            if let Some(h) = pick {
                self.perf.decks[i].key_cue = Some(h);
            }
        }
        // Loop block: size (click: loop that many beats), halve / double, AUTO / MANUAL.
        {
            let (lx0, lx1) = mx(944.0, 1059.0);
            let manual = self.perf.decks[i].manual_loop;
            let looping = c.loop_enabled.get_bool();
            let size = c.beatloop_size.get();
            let box_r = low.r(lx0, 20.0, lx1, 72.0);
            let label = if manual { if looping { "EXIT".to_string() } else { "RELOOP".to_string() } } else { beats_label(size) };
            let resp = flat(ui, box_r, ui.scope_id().with("loopsize"), &[&label], looping, Look::Box(LOOP), if manual { 13.0 * ls } else { 19.0 * ls });
            if resp.clicked() {
                let ctrl = if manual { &c.reloop_toggle } else { &c.beatloop_toggle };
                press(ctrl, true);
                press(ctrl, false);
            }
            let half = (lx1 - lx0 - 5.0) / 2.0;
            let a = low.r(lx0, 77.0, lx0 + half, 129.0);
            let b = low.r(lx1 - half, 77.0, lx1, 129.0);
            if manual {
                // Lit while adjusting that point with the jog (pressed during a loop).
                let adjust = c.loop_adjust.get();
                hold(ui, a, &c.loop_in, "IN", adjust == 1.0, LOOP, 13.0 * ls);
                hold(ui, b, &c.loop_out, "OUT", adjust == 2.0, LOOP, 13.0 * ls);
            } else {
                for (rr, ctrl, fwd) in [(a, &c.loop_halve, false), (b, &c.loop_double, true)] {
                    let id = ui.scope_id().with(("hold", ctrl.id));
                    let resp = flat(ui, rr, id, &[""], false, Look::Fill, 1.0);
                    held(ui, &resp, id, ctrl);
                    chevron(ui.painter(), rr.center(), 6.0 * ls, fwd, Color32::WHITE);
                }
            }
            let au = low.r(lx0, 137.0, lx0 + half, 165.0);
            let ma = low.r(lx1 - half, 137.0, lx1, 165.0);
            if flat(ui, au, ui.scope_id().with("au"), &["AU"], !manual, Look::Outline(theme::ACCENT), 13.0 * ls).on_hover_text("Auto beat loop").clicked() {
                self.perf.decks[i].manual_loop = false;
            }
            if flat(ui, ma, ui.scope_id().with("ma"), &["MA"], manual, Look::Outline(theme::ACCENT), 13.0 * ls).on_hover_text("Manual loop: in, out, reloop").clicked() {
                self.perf.decks[i].manual_loop = true;
            }
        }
        // CUE and PLAY.
        let (cue_x, jog_x, slip_x) = if right { (50.0, 194.0, (305.0, 355.0)) } else { (1110.0, 1255.0, (1366.0, 1415.0)) };
        let playing = c.play.get_bool();
        {
            let rr = 30.0 * ls;
            let cue_c = low.p(cue_x, 96.0);
            let resp = ui.interact(Rect::from_center_size(cue_c, Vec2::splat(rr * 2.0)), ui.scope_id().with("cue"), Sense::click_and_drag());
            held(ui, &resp, ui.scope_id().with("cue"), &c.cue_default);
            let p = ui.painter();
            let ring = if !loaded { CUE_DIM } else { CUE_ON };
            // As rekordbox: an orange ring, never filled; pressed, a little lighter inside.
            let down = resp.is_pointer_button_down_on();
            p.circle_filled(cue_c, rr, Color32::from_gray(if down { 0x33 } else { 0x1c }));
            p.circle_stroke(cue_c, rr - 1.0 * ls, Stroke::new(2.5 * ls, ring));
            let tc = if loaded { Color32::WHITE } else { CUE_DIM };
            p.text(cue_c, egui::Align2::CENTER_CENTER, "CUE", theme::bold(13.0 * ls), tc);

            let play_c = low.p(cue_x, 175.0);
            let resp = ui.interact(Rect::from_center_size(play_c, Vec2::splat(rr * 2.0)), ui.scope_id().with("play"), Sense::click());
            if resp.clicked() {
                e().set(&c.play, if playing { 0.0 } else { 1.0 });
            }
            let p = ui.painter();
            p.circle_filled(play_c, rr, Color32::from_gray(0x1c));
            let ring = if playing { theme::PLAY } else if loaded { PLAY_DIM.gamma_multiply(1.4) } else { PLAY_DIM };
            p.circle_stroke(play_c, rr - 1.0 * ls, Stroke::new(2.5 * ls, ring));
            let tri = if playing { theme::PLAY } else { Color32::from_gray(if loaded { 0x90 } else { 0x55 }) };
            let h = 7.0 * ls;
            play_icon(p, play_c, h, playing, tri);
        }
        // INT: the deck's control mode. Only INTERNAL here (no DVS): ABSOLUTE and RELATIVE are
        // locked, as rekordbox shows them without a DVS licence.
        {
            let ir = low.r(cue_x - 37.0, 20.0, cue_x + 37.0, 47.0);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(ir));
            let mut job = egui::text::LayoutJob::default();
            job.append("INT", 0.0, egui::TextFormat { font_id: theme::bold(13.0 * ls), color: Color32::WHITE, ..Default::default() });
            job.append("⌄", 8.0 * ls, egui::TextFormat { font_id: egui::FontId::proportional(15.0 * ls), color: Color32::WHITE, ..Default::default() });
            let btn = egui::Button::new(job).fill(BTN).corner_radius(2.0).min_size(ir.size());
            egui::containers::menu::MenuButton::from_button(btn).ui(&mut cu, |ui| {
                ui.set_min_width(110.0);
                theme::rb_menu_style(ui);
                for label in ["ABSOLUTE", "RELATIVE"] {
                    let top = ui.cursor().top();
                    theme::menu_tick(ui, false, false, label);
                    let r = Rect::from_min_max(Pos2::new(ui.min_rect().left(), top), Pos2::new(ui.min_rect().right(), ui.cursor().top()));
                    ui.interact(r, ui.scope_id().with(("int-nr", label)), Sense::hover()).on_hover_text("DVS is not ready yet");
                }
                if theme::menu_tick(ui, true, true, "INTERNAL") {
                    ui.close();
                }
            });
        }
        // Jog: platter ring with the rotation marker, BPM, tempo and range in the centre.
        self.jog(ui, low.p(jog_x, 112.0), 92.0 * ls, i, loaded, pos, dur, ls);
        // SLIP, Q and MT.
        {
            let (x0, x1) = slip_x;
            // With the key shifted, MT's place holds KEY RESET (rekordbox's VirtualDeckPanel
            // KeyResetButton): plain text; a click takes the key back to the track's.
            let shifted = loaded && c.p.pitch_adjust.get().round() != 0.0;
            if shifted {
                let r = low.r(x0, 168.0, x1, 210.0);
                let resp = ui.interact(r, ui.scope_id().with("key-reset"), Sense::click()).on_hover_text("KEY RESET: back to the track's own key");
                let col = if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xe0) };
                let p = ui.painter();
                p.text(Pos2::new(r.center().x, r.center().y - 8.0 * ls), egui::Align2::CENTER_CENTER, "KEY", egui::FontId::proportional(14.0 * ls), col);
                p.text(Pos2::new(r.center().x, r.center().y + 8.0 * ls), egui::Align2::CENTER_CENTER, "RESET", egui::FontId::proportional(14.0 * ls), col);
                if resp.clicked() {
                    self.perf.decks[i].key_sync = false;
                    e().set(&c.p.pitch_adjust, 0.0);
                }
            }
            let rows: &[(f32, f32, &str, &Control)] = &[(20.0, 47.0, "SLIP", &c.p.slip_enabled), (66.0, 96.0, "Q", &c.quantize), (175.0, 205.0, "MT", &c.keylock)];
            for &(y0, y1, label, ctrl) in rows.iter().filter(|r| !(shifted && r.2 == "MT")) {
                let tip = match label {
                    "SLIP" => "Slip: the track runs on underneath loops, scratches and hot cues",
                    "Q" => "Quantize: cues, loops and jumps snap to the beat",
                    _ => "Master tempo: keep the key when the tempo changes",
                };
                if flat(ui, low.r(x0, y0, x1, y1), ui.scope_id().with(label), &[label], ctrl.get_bool(), Look::Fill, 13.0 * ls).on_hover_text(tip).clicked() {
                    press(ctrl, true);
                }
            }
        }
        if let Some(id) = dropped {
            self.perf_load(n, id);
        }
    }

    /// GRID EDIT and PHRASE EDIT in rekordbox's 3-row block. The controls are Export mode's
    /// (`grid_panel`), run on this deck's track and grid state; the extra ones (the bar count,
    /// coarse shift and interval, PLAY) are here.
    #[allow(clippy::too_many_arguments)]
    fn perf_grid(&mut self, ui: &mut egui::Ui, low: &Grid, right: bool, i: usize, pos: f64, dur: f64, loaded: bool, track: Option<&rekordcraft_core::library::Track>, a: Option<Arc<rekordcraft_core::analysis::Analysis>>) {
        let ls = low.s();
        let x0 = if right { 20.0 } else { 67.0 };
        let cells = crate::deck::GridCells { o: low.p(x0, 42.0), cell: 80.0 * low.sx, row: 45.0 * low.sy, gap: 8.0 * low.sx, font: 13.0 * ls };
        let area = Rect::from_min_max(low.p(x0 - 10.0, 0.0), low.p(x0 + 9.0 * 88.0, 220.0));
        let c = self.perf.decks[i].c();
        let playing = c.play.get_bool();
        // This deck's track and grid state stand in for Export mode's while the panel runs.
        let view = crate::deck::View {
            track: track.cloned(),
            analysis: a.clone(),
            cues: track.map(|t| t.cues.clone()).unwrap_or_default(),
            pos,
            dur,
            looping: self.perf.decks[i].player.looping(),
            loop_marks: self.perf.decks[i].player.loop_marks(),
            playing,
            loaded,
        };
        self.swap_grid_state(i);
        self.grid_cells = Some(cells);
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(area));
        self.grid_panel(&mut cu, &view);
        // Coarse shift and interval, beside the fine ones the panel has.
        let can_edit = a.is_some() && !self.grid_locked();
        let box_fill = Color32::from_gray(0x2a);
        for (col, row, label, tip) in [(2.0, 0.0, "◀◀◀", "Shift the beat grid well to the left"), (5.0, 0.0, "▶▶▶", "Shift the beat grid well to the right"), (2.0, 1.0, "▶▶◀◀", "Narrow the beat interval a lot"), (5.0, 1.0, "◀◀▶▶", "Widen the beat interval a lot")] {
            let rect = cells.rect(col, row, 0);
            let r = crate::deck::row_box(&mut cu, rect, label, box_fill, can_edit);
            let fg = if !can_edit { Color32::from_gray(0x55) } else if r.hovered() { Color32::WHITE } else { Color32::from_gray(0xe0) };
            grid_glyph(cu.painter(), rect, label, fg, ls);
            let hit = can_edit && crate::deck::pressed(&cu, &r);
            r.on_hover_text(tip);
            if hit {
                match label {
                    "◀◀◀" => self.grid_op(pos, |s, k, _| rekordcraft_core::analysis::shift_sections(s, k, -20.0)),
                    "▶▶▶" => self.grid_op(pos, |s, k, _| rekordcraft_core::analysis::shift_sections(s, k, 20.0)),
                    "▶▶◀◀" => self.grid_op(pos, |s, k, t| {
                        let b = s[k].bpm + 0.1;
                        rekordcraft_core::analysis::set_section_bpm(s, k, t, b)
                    }),
                    _ => self.grid_op(pos, |s, k, t| {
                        let b = s[k].bpm - 0.1;
                        rekordcraft_core::analysis::set_section_bpm(s, k, t, b)
                    }),
                }
            }
        }
        self.grid_cells = None;
        self.swap_grid_state(i);
        // The bar and beat at the playhead.
        let bars = a.as_ref().and_then(|a| a.bar_beat_at(pos * 1000.0)).map(|(b, k)| format!("{b}.{k}Bars")).unwrap_or_default();
        let br = cells.rect(0.0, 0.0, 0);
        let p = ui.painter();
        p.rect_filled(br, 2.0, Color32::from_gray(0x2a));
        p.text(br.center(), egui::Align2::CENTER_CENTER, bars, theme::bold(13.0 * ls), Color32::WHITE);
        // rekordbox's knob under it.
        let kr = cells.rect(0.0, 1.0, 0);
        let kc = kr.center();
        let p = ui.painter();
        p.circle_stroke(kc, kr.height() * 0.32, Stroke::new(3.0 * ls, Color32::from_gray(0x33)));
        p.line_segment([kc + Vec2::new(-0.3, -1.0) * kr.height() * 0.22, kc + Vec2::new(-0.3, -1.0) * kr.height() * 0.40], Stroke::new(2.5 * ls, Color32::WHITE));
        ui.interact(kr, ui.scope_id().with("grid-knob"), Sense::hover()).on_hover_text("Not ready yet");
        // PLAY, small, as the panel has it.
        let pc = cells.rect(0.0, 2.0, 0).center();
        let pr = cells.row * 0.42;
        let resp = ui.interact(Rect::from_center_size(pc, Vec2::splat(pr * 2.0)), ui.scope_id().with("grid-play"), Sense::click());
        if resp.clicked() && loaded {
            e().set(&c.play, if playing { 0.0 } else { 1.0 });
        }
        let p = ui.painter();
        let ring = if playing { theme::PLAY } else if loaded { PLAY_DIM.gamma_multiply(1.4) } else { PLAY_DIM };
        p.circle_stroke(pc, pr, Stroke::new(1.8 * ls, ring));
        let h = 5.0 * ls;
        let tri = if playing { theme::PLAY } else { Color32::from_gray(if loaded { 0x90 } else { 0x55 }) };
        play_icon(p, pc, h, playing, tri);
    }

    /// Trade this deck's track and GRID EDIT state with Export mode's deck (twice: back again).
    fn swap_grid_state(&mut self, i: usize) {
        let d = &mut self.perf.decks[i];
        let x = &mut self.deck;
        std::mem::swap(&mut x.track_id, &mut d.track);
        std::mem::swap(&mut x.grid_marker, &mut d.grid.marker);
        std::mem::swap(&mut x.taps, &mut d.grid.taps);
        std::mem::swap(&mut x.undo, &mut d.grid.undo);
        std::mem::swap(&mut x.redo, &mut d.grid.redo);
        std::mem::swap(&mut x.metronome, &mut d.grid.metronome);
        std::mem::swap(&mut x.metro_sig, &mut d.grid.metro_sig);
    }

    /// The jog: drag it to scratch; the ring turns with the track (33⅓ rpm). The centre shows
    /// the BPM, the tempo change and the tempo range (click the range for the next one).
    #[allow(clippy::too_many_arguments)]
    fn jog(&mut self, ui: &mut egui::Ui, c0: Pos2, r: f32, i: usize, loaded: bool, pos: f64, dur: f64, s: f32) {
        let d = &mut self.perf.decks[i];
        let c = d.c();
        let id = ui.scope_id().with("jog");
        let resp = ui.interact(Rect::from_center_size(c0, Vec2::splat(r * 2.0)), id, Sense::click_and_drag());
        if loaded {
            let frame = f64::from(ui.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.1));
            if resp.drag_started() {
                if d.coast.take().is_none() {
                    // Caught while coasting, the scrub (and what it resumes to) goes on.
                    d.scrub = Some(d.player.is_playing());
                    d.player.begin_scrub();
                }
                d.jog_vel = 0.0;
            }
            if resp.dragged() && d.scrub.is_some() {
                // Around the platter: the tangential part of the drag, one turn = 1.8 s.
                let v = resp.drag_delta();
                let at = resp.interact_pointer_pos().unwrap_or(c0) - c0;
                let tangential = if at.length() > 1.0 { (at.x * v.y - at.y * v.x) / at.length() } else { v.x };
                let turn = std::f32::consts::TAU * r * 0.8;
                let dt = f64::from(tangential / turn) * 1.8;
                let from = d.player.scrub_target().unwrap_or(pos);
                d.player.scrub_to((from + dt).clamp(0.0, dur));
            }
            if resp.dragged() || resp.drag_stopped() {
                // The hand's speed around the platter, from the pointer's recent movement (the
                // last frames before letting go often have no movement at all).
                let v = ui.input(|i| i.pointer.velocity());
                let at = resp.interact_pointer_pos().unwrap_or(c0) - c0;
                let tangential = if at.length() > 1.0 { (at.x * v.y - at.y * v.x) / at.length() } else { v.x };
                let turn = std::f32::consts::TAU * r * 0.8;
                d.jog_vel = f64::from(tangential / turn) * 1.8;
            }
            if resp.drag_stopped() {
                if let Some(was) = d.scrub {
                    let goal = if was { c.rate_ratio.get() } else { 0.0 };
                    if (d.jog_vel - goal).abs() > 0.3 {
                        // The engine follows a scrub at up to 8× the normal speed.
                        d.coast = Some(d.jog_vel.clamp(-8.0, 8.0));
                    } else {
                        d.scrub = None;
                        d.player.end_scrub(was);
                    }
                }
            }
            // Coasting: the platter turns on; the motor pulls it to the track's speed (or to a
            // stop when the deck was paused) at a turntable's torque, then the scrub ends.
            if let (Some(v), Some(was)) = (d.coast, d.scrub) {
                let goal = if was { c.rate_ratio.get() } else { 0.0 };
                let v = rekordcraft_control::script::spin_down(v, goal, frame, 0.45);
                let from = d.player.scrub_target().unwrap_or(pos);
                let to = (from + v * frame).clamp(0.0, dur);
                d.player.scrub_to(to);
                let stuck = (to <= 0.0 && v < 0.0) || (to >= dur && v > 0.0);
                if (v - goal).abs() < 1e-9 || stuck {
                    d.coast = None;
                    d.scrub = None;
                    d.player.end_scrub(was);
                } else {
                    d.coast = Some(v);
                    ui.ctx().request_repaint();
                }
            }
        }
        let p = ui.painter();
        p.circle_filled(c0, r, Color32::from_gray(0x16));
        // As rekordbox: the white ring turns at 33⅓ rpm with a gap that marks the position, and a
        // red tick on the ring marks the cue point at the angle the position would have there.
        // Paused on the cue point, the gap starts at the tick.
        let ring_r = r - 3.5 * s;
        let ring_w = 7.0 * s;
        let angle = |t: f64| ((t * 200.0).rem_euclid(360.0) as f32).to_radians();
        if loaded {
            const GAP: f32 = 0.75; // radians, about 43°
            let a0 = angle(pos) + GAP;
            let n = 72;
            let pts: Vec<Pos2> = (0..=n).map(|k| {
                // Clockwise from 3 o'clock, as egui's y points down.
                let a = a0 + (std::f32::consts::TAU - GAP) * k as f32 / n as f32;
                c0 + Vec2::new(a.cos(), a.sin()) * ring_r
            }).collect();
            p.add(egui::Shape::line(pts, Stroke::new(ring_w, Color32::WHITE)));
            let cue = c.cue_point.get();
            let rate = c.track_samplerate.get();
            if cue >= 0.0 && rate > 0.0 {
                let a = angle(cue / 2.0 / rate);
                let dir = Vec2::new(a.cos(), a.sin());
                let tan = Vec2::new(-dir.y, dir.x);
                // A square in the gap between the blue circle and the white ring, as rekordbox's.
                let (inner, outer) = (r * 0.78 + 1.5 * s, ring_r - ring_w / 2.0);
                let m = c0 + dir * (inner + outer) / 2.0;
                let h = (outer - inner) * 0.42;
                p.add(egui::Shape::convex_polygon(
                    vec![m - dir * h - tan * h, m - dir * h + tan * h, m + dir * h + tan * h, m + dir * h - tan * h],
                    RED,
                    Stroke::NONE,
                ));
            }
        } else {
            p.circle_stroke(c0, ring_r, Stroke::new(ring_w, Color32::from_gray(0x33)));
        }
        p.circle_filled(c0, r * 0.78, Color32::from_gray(0x0c));
        p.circle_stroke(c0, r * 0.78, Stroke::new(3.0 * s, Color32::from_rgb(0x1f, 0x5f, 0xd0).gamma_multiply(if loaded { 1.0 } else { 0.6 })));
        // The tempo heard, pitch bend included.
        let bpm = c.visual_bpm.get();
        let dim = Color32::from_gray(0x55);
        let (whole, frac) = if loaded && bpm > 0.0 {
            let b = (bpm * 100.0).round() / 100.0;
            (format!("{}", b.trunc() as i64), format!(".{:02}", ((b.fract()) * 100.0).round() as i64))
        } else {
            ("00".into(), ".00".into())
        };
        let col = if loaded { Color32::WHITE } else { dim };
        let big = theme::bold(30.0 * s);
        let small = theme::bold(19.0 * s);
        let wg = ui.fonts_mut(|f| f.layout_no_wrap(whole.clone(), big.clone(), col).size().x);
        let fg = ui.fonts_mut(|f| f.layout_no_wrap(frac.clone(), small.clone(), col).size().x);
        let x = c0.x - (wg + fg) / 2.0;
        let y = c0.y - 4.0 * s;
        // A double-click on the BPM types a tempo, as rekordbox's: the tempo slider moves there,
        // within its range.
        let bpm_r = Rect::from_min_max(Pos2::new(x - 4.0 * s, y - 32.0 * s), Pos2::new(x + wg + fg + 4.0 * s, y + 2.0 * s));
        let editing = self.perf.decks[i].bpm_edit.is_some();
        if loaded {
            // A second click on the number within half a second (the Mac's own double-click
            // time is longer than egui's). It opens on the release, as the field must not see
            // the press that opened it.
            let resp = ui.interact(bpm_r, egui::Id::unique(("bpm-edit", i)), Sense::click())
                .on_hover_text("Double-click to directly enter the BPM value (a value within the tempo range).");
            if resp.clicked() {
                let now = ui.input(|inp| inp.time);
                let last = egui::Id::unique(("bpm-last-click", i));
                if ui.data(|d| d.get_temp::<f64>(last)).is_some_and(|t| now - t < 0.5) {
                    ui.data_mut(|d| d.remove::<f64>(last));
                    if !editing {
                        // As rekordbox's: the tempo opens selected, so the first key replaces it.
                        self.perf.decks[i].bpm_edit = Some(format!("{:.2}", c.bpm.get()));
                    }
                } else {
                    ui.data_mut(|d| d.insert_temp(last, now));
                }
            }
        } else {
            self.perf.decks[i].bpm_edit = None;
        }
        if let Some(mut text) = self.perf.decks[i].bpm_edit.take() {
            // rekordbox's field: a blue box, the selection light grey under dark text, typed
            // text white from the left.
            let fid = egui::Id::unique(("bpm-field", i));
            // As rekordbox's, the box is as wide as the tempo it opened with, a little margin
            // around it, and keeps that width while typing.
            let font = theme::bold(17.0 * s);
            let value_w = ui.fonts_mut(|fo| fo.layout_no_wrap(format!("{:.2}", c.bpm.get()), font.clone(), Color32::WHITE).size().x);
            let field = Rect::from_center_size(bpm_r.center(), Vec2::new(value_w + 8.0 * s, 24.0 * s));
            let blue = Color32::from_rgb(0x2b, 0x6c, 0xd9);
            // The box goes under the field where the field really stands (egui may make it wider
            // than asked, for the text, and centre it), so the two always line up.
            let under = ui.painter().add(egui::Shape::Noop);
            let out = ui
                .scope(|ui| {
                    let v = &mut ui.style_mut().visuals;
                    v.selection.bg_fill = Color32::from_gray(0xc8);
                    v.selection.stroke.color = Color32::from_gray(0x20);
                    v.text_cursor.stroke.color = Color32::WHITE;
                    let te = egui::TextEdit::singleline(&mut text)
                        .id(fid)
                        .frame(egui::Frame::NONE)
                        .text_color(Color32::WHITE)
                        .font(font)
                        .align(egui::Align2::LEFT_CENTER)
                        .margin(Vec2::new(3.0 * s, 1.0))
                        // The box's own width: wider (egui's default), the field would stand
                        // centred over it and its text start left of the blue.
                        .desired_width(field.width() - 6.0 * s);
                    ui.put(field, te)
                })
                .inner;
            ui.painter().set(under, egui::Shape::rect_filled(out.rect, 1.0, blue));
            if !out.has_focus() && !out.lost_focus() {
                out.request_focus();
            }
            // Opened (or the focus just come): everything selected. egui places the caret at the
            // end when the field takes the focus, so this is set after it.
            if out.gained_focus() {
                if let Some(mut st) = egui::text_edit::TextEditState::load(ui.ctx(), fid) {
                    let all = egui::text_selection::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
                    st.cursor.set_char_range(Some(all));
                    st.store(ui.ctx(), fid);
                    ui.ctx().request_repaint();
                }
            }
            // Enter (or a click away) sets it; Esc cancels. The field has taken the Enter key by
            // the time it lets go of the focus, so only Esc is looked for.
            if out.lost_focus() {
                // The Enter is the field's: the track list drawn after must not load the
                // selected track with it.
                ui.input_mut(|inp| inp.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                if !ui.input(|inp| inp.key_pressed(egui::Key::Escape)) {
                    let res = self.type_bpm(i, &text);
                    if let Some(msg) = res {
                        let until = ui.input(|inp| inp.time) + 4.0;
                        self.status = msg.clone();
                        self.perf.decks[i].bpm_notice = Some((msg, until));
                    }
                }
            } else {
                self.perf.decks[i].bpm_edit = Some(text);
            }
        }
        // A refused BPM, said over the deck for a few seconds.
        if let Some((msg, until)) = self.perf.decks[i].bpm_notice.clone() {
            let now = ui.input(|inp| inp.time);
            if now < until {
                let f = egui::FontId::proportional(12.0 * s);
                let g = ui.fonts_mut(|fo| fo.layout_no_wrap(msg, f, Color32::WHITE));
                let at = Pos2::new(c0.x, c0.y - r - 14.0 * s);
                let br = Rect::from_center_size(at, g.size() + Vec2::new(16.0 * s, 8.0 * s));
                let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("bpm-notice")));
                p.rect_filled(br, 3.0, Color32::from_rgb(0xb0, 0x20, 0x20));
                p.galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(until - now));
            } else {
                self.perf.decks[i].bpm_notice = None;
            }
        }
        let p = ui.painter();
        if !editing {
            p.text(Pos2::new(x, y), egui::Align2::LEFT_BOTTOM, whole, big, col);
            p.text(Pos2::new(x + wg, y - 2.0 * s), egui::Align2::LEFT_BOTTOM, frac, small, col);
        }
        let file = c.file_bpm.get();
        let pct = if file > 0.0 { (bpm / file - 1.0) * 100.0 } else { (c.rate_ratio.get() - 1.0) * 100.0 };
        let range = c.rate_range.get();
        let range_t = if range >= 0.99 { "WIDE".to_string() } else { format!("±{:.0}", range * 100.0) };
        let pct_t = format!("{pct:.1}% ");
        let f = egui::FontId::proportional(13.0 * s);
        let pw = ui.fonts_mut(|fo| fo.layout_no_wrap(pct_t.clone(), f.clone(), col).size().x);
        let rw = ui.fonts_mut(|fo| fo.layout_no_wrap(range_t.clone(), f.clone(), col).size().x);
        let ty = c0.y + 14.0 * s;
        let x = c0.x - (pw + rw) / 2.0;
        p.text(Pos2::new(x, ty), egui::Align2::LEFT_CENTER, pct_t, f.clone(), col);
        let rr = p.text(Pos2::new(x + pw, ty), egui::Align2::LEFT_CENTER, range_t, f, if loaded { range_color(range) } else { dim });
        let hit = rr.expand(4.0 * s);
        if ui.interact(hit, ui.scope_id().with("range"), Sense::click()).on_hover_text("Tempo range").clicked() {
            const RANGES: [f64; 4] = [0.06, 0.10, 0.16, 1.0];
            let k = RANGES.iter().position(|x| (x - range).abs() < 1e-3).map(|k| (k + 1) % RANGES.len()).unwrap_or(0);
            e().set(&c.rate_range, RANGES[k]);
        }
        // With the pointer over it, as rekordbox: the "BPM" label, − / + to change the tempo
        // by 0.1 BPM (held: repeating), and the pitch bend arrows on the ring at the lower left.
        let over = ui.rect_contains_pointer(Rect::from_center_size(c0, Vec2::splat(r * 2.0 + 24.0 * s)));
        let p = ui.painter();
        if over {
            p.text(Pos2::new(c0.x, c0.y - 44.0 * s), egui::Align2::CENTER_CENTER, "BPM", egui::FontId::proportional(12.0 * s), Color32::from_gray(0x9a));
        }
        for (k, (dx, tip, step)) in [(-16.0, "Tempo −0.1 BPM", -0.1), (16.0, "Tempo +0.1 BPM", 0.1)].into_iter().enumerate() {
            let b = Rect::from_center_size(Pos2::new(c0.x + dx * s, c0.y + 38.0 * s), Vec2::splat(22.0 * s));
            let resp = ui.interact(b, ui.scope_id().with(("bpm-step", k)), Sense::click_and_drag());
            // A press steps once; held, it repeats after 0.4 s, every 0.08 s.
            let down = resp.is_pointer_button_down_on();
            let rid = ui.scope_id().with(("bpm-repeat", k));
            let now = ui.input(|i| i.time);
            let fire = if down {
                match ui.data(|d| d.get_temp::<f64>(rid)) {
                    None => {
                        ui.data_mut(|d| d.insert_temp(rid, now + 0.4));
                        true
                    }
                    Some(next) if now >= next => {
                        ui.data_mut(|d| d.insert_temp(rid, now + 0.08));
                        true
                    }
                    Some(_) => false,
                }
            } else {
                ui.data_mut(|d| d.remove::<f64>(rid));
                false
            };
            if down {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(20));
            }
            let file = c.file_bpm.get();
            if fire && loaded && file > 0.0 {
                let range = c.rate_range.get().max(1e-6);
                let bpm = ((c.bpm.get() + step) * 10.0).round() / 10.0;
                let ratio = (bpm / file).clamp(1.0 - range, 1.0 + range);
                e().set(&c.bpm, file * ratio);
            }
            if over {
                let p = ui.painter();
                p.rect_filled(b, 2.0, if down { Color32::from_gray(0x60) } else if resp.hovered() { Color32::from_gray(0x48) } else { Color32::from_gray(0x33) });
                let w = Stroke::new(2.2 * s, Color32::WHITE);
                p.line_segment([b.center() - Vec2::new(6.0 * s, 0.0), b.center() + Vec2::new(6.0 * s, 0.0)], w);
                if k == 1 {
                    p.line_segment([b.center() - Vec2::new(0.0, 6.0 * s), b.center() + Vec2::new(0.0, 6.0 * s)], w);
                }
                resp.on_hover_text(tip);
            }
        }
        // Pitch bend: two small arrows on the ring at the lower left, held. The one turning
        // back (counter-clockwise) slows down, the one turning on speeds up.
        for (k, (deg, ctl, forward)) in [(112.0f32, &c.rate_temp[0], false), (158.0, &c.rate_temp[2], true)].into_iter().enumerate() {
            let a = deg.to_radians();
            let at = c0 + Vec2::new(a.cos(), a.sin()) * (r + 4.0 * s);
            let resp = ui.interact(Rect::from_center_size(at, Vec2::splat(28.0 * s)), ui.scope_id().with(("bend", k)), Sense::click_and_drag());
            held(ui, &resp, ui.scope_id().with(("bend-held", k)), ctl);
            if over || resp.is_pointer_button_down_on() {
                let down = resp.is_pointer_button_down_on();
                let col = if down { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xd0) };
                // An arrowhead along the ring: clockwise is increasing angle on screen.
                let tangent = Vec2::new(-a.sin(), a.cos()) * if forward { 1.0 } else { -1.0 };
                let normal = Vec2::new(a.cos(), a.sin());
                let tip = at + tangent * 10.0 * s;
                let base = at;
                let p = ui.painter();
                p.add(egui::Shape::convex_polygon(vec![tip, base + normal * 8.0 * s, base - normal * 8.0 * s], col, Stroke::NONE));
                p.line_segment([base - tangent * 9.0 * s, base], Stroke::new(3.0 * s, col));
                resp.on_hover_text(if forward { "Pitch bend: faster while held" } else { "Pitch bend: slower while held" });
            }
        }
    }

    /// Under the decks: headphones mix and level left of the mixer, the crossfader under it,
    /// the master level, meters and recording on the right.
    fn bottom_bar(&mut self, ui: &mut egui::Ui, r: Rect, mixer: Option<Rect>, rec: bool, u: f32) {
        let m = &e().master;
        ui.painter().rect_filled(r, 0.0, DECK_BG);
        let cy = r.center().y;
        let kr = 7.5 * u;
        let lab = egui::FontId::proportional(8.5 * u);
        // Headphones and the crossfader belong to the mixer panel.
        if let Some(mixer) = mixer {
        let x = mixer.left();
        let dim = Color32::from_gray(0x80);
        headphones(ui.painter(), Pos2::new(x - 194.0 * u, cy), 6.5 * u, dim);
        ui.painter().text(Pos2::new(x - 180.0 * u, cy), egui::Align2::CENTER_CENTER, "—", lab.clone(), dim);
        knob(ui, Pos2::new(x - 162.0 * u, cy), kr, &m.head_mix, "Headphones: cue / master mix");
        ui.painter().text(Pos2::new(x - 150.0 * u, cy), egui::Align2::LEFT_CENTER, "MIX", lab.clone(), dim);
        ui.painter().text(Pos2::new(x - 126.0 * u, cy), egui::Align2::CENTER_CENTER, "—", lab.clone(), dim);
        knob(ui, Pos2::new(x - 108.0 * u, cy), kr, &m.head_gain, "Headphones level");
        ui.painter().text(Pos2::new(x - 96.0 * u, cy), egui::Align2::LEFT_CENTER, "LEVEL", lab.clone(), dim);
        // Crossfader under the mixer.
        let xf = Rect::from_center_size(Pos2::new(mixer.center().x, cy), Vec2::new(mixer.width().min(160.0 * u) - 8.0 * u, 20.0 * u));
        hfader(ui, xf, &m.crossfader);
        // Crossfader assign, as rekordbox: decks 1–4 to the left of the crossfader, 1–4 to its
        // right; a lit deck is on that side (neither: through, not on the crossfader).
        for (side, x0) in [(0.0, xf.left() - 64.0 * u), (2.0, xf.right() + 6.0 * u)] {
            for n in 1..=4u8 {
                let c = e().deck(rekordcraft_engine::Channel::Deck(n));
                let (col, row) = (f32::from((n - 1) % 2), f32::from((n - 1) / 2));
                let b = Rect::from_min_size(Pos2::new(x0 + col * 29.0 * u, cy - 11.0 * u + row * 11.5 * u), Vec2::new(28.0 * u, 10.5 * u));
                let on = (c.orientation.get() - side).abs() < 0.5;
                let resp = flat(ui, b, ui.scope_id().with(("xf-assign", n, side as u8)), &[&n.to_string()], on, Look::Fill, 7.5 * u);
                if resp.on_hover_text(if side == 0.0 { "Crossfader assign: left" } else { "Crossfader assign: right" }).clicked() {
                    e().set(&c.orientation, if on { 1.0 } else { side });
                }
            }
        }
        }
        // The Rec panel: output, level knob, L/R meters, record button and time.
        if !rec {
            return;
        }
        let rx = r.right();
        // rekordbox shows Master Out only with a controller connected
        // (MasterLevelComp::showMasterOut).
        if self.ctl.manager.as_ref().is_some_and(|m| m.any_open()) {
            let mo = Rect::from_min_max(Pos2::new(rx - 320.0 * u, cy - 9.0 * u), Pos2::new(rx - 226.0 * u, cy + 9.0 * u));
            let resp = ui.interact(mo, ui.scope_id().with("master-out"), Sense::hover());
            let p = ui.painter();
            p.text(Pos2::new(mo.right() - 16.0 * u, cy), egui::Align2::RIGHT_CENTER, "Master Out", theme::bold(9.5 * u), Color32::WHITE);
            chevron_down(p, Pos2::new(mo.right() - 6.0 * u, cy), 3.0 * u, Color32::WHITE);
            resp.on_hover_text("Recording other outputs is not ready yet");
        }
        knob(ui, Pos2::new(rx - 208.0 * u, cy), kr, &m.gain, "Master level");
        let mw = 74.0 * u;
        let m0 = Rect::from_min_size(Pos2::new(rx - 195.0 * u, cy - 4.0 * u), Vec2::new(mw, 2.5 * u));
        hmeter(ui.painter(), m0, m.vu_meter_left.get() as f32);
        hmeter(ui.painter(), m0.translate(Vec2::new(0.0, 5.0 * u)), m.vu_meter_right.get() as f32);
        let rec_c = Pos2::new(rx - 108.0 * u, cy);
        let recording = self.perf.recorder.is_some();
        let hit = Rect::from_center_size(rec_c, Vec2::splat(16.0 * u));
        let resp = ui.interact(hit, ui.scope_id().with("rec"), Sense::click());
        let p = ui.painter();
        p.rect_filled(hit, 2.0, if resp.hovered() { Color32::from_gray(0x3a) } else { Color32::from_gray(0x2a) });
        p.circle_filled(rec_c, 4.0 * u, if recording { RED } else { Color32::from_gray(0xb0) });
        let t = match &self.perf.recorder {
            Some(r) => clock_hms(r.started.elapsed().as_secs_f64()),
            None => "00:00:00".into(),
        };
        // Elapsed / the longest recording rekordbox makes in one file.
        let lim = p.text(Pos2::new(rx - 10.0 * u, cy), egui::Align2::RIGHT_CENTER, "03:00:00", egui::FontId::proportional(9.5 * u), Color32::from_gray(0x70));
        let sl = p.text(Pos2::new(lim.left() - 4.0 * u, cy), egui::Align2::RIGHT_CENTER, "/", egui::FontId::proportional(9.5 * u), Color32::from_gray(0x70));
        p.text(Pos2::new(sl.left() - 4.0 * u, cy), egui::Align2::RIGHT_CENTER, t, egui::FontId::proportional(9.5 * u), if recording { Color32::WHITE } else { Color32::from_gray(0x90) });
        if resp.on_hover_text("Record the mix to a WAV file in Music/rekordcraft/Recordings").clicked() {
            self.toggle_recording();
        }
        if recording {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Set a deck's tempo to a typed BPM, as rekordbox's: 40–499, and within the tempo slider's
    /// range. Returns the message for a refusal.
    fn type_bpm(&mut self, i: usize, text: &str) -> Option<String> {
        let v: f64 = text.trim().replace(',', ".").parse().ok()?;
        if !(40.0..=499.0).contains(&v) {
            return Some("Invalid operation. BPM should be between 40 to 499.".into());
        }
        let c = self.perf.decks[i].c();
        let file = c.file_bpm.get();
        if file <= 0.0 {
            return None;
        }
        if (v / file - 1.0).abs() > c.rate_range.get() + 1e-9 {
            return Some("Invalid Operation. Enter a BPM value within the Tempo Range.".into());
        }
        self.perf.decks[i].key_sync = false;
        e().set(&c.bpm, v);
        None
    }

    /// The deck's key after a key shift, in the library's notation.
    fn shifted_key(&self, key: &str, shift: i32) -> String {
        match rekordcraft_core::key::parse_key(key) {
            Some((pc, minor)) => {
                let pc = (pc as i32 + shift).rem_euclid(12) as usize;
                let major_pc = if minor { (pc + 3) % 12 } else { pc };
                let n = (7 * major_pc + 7) % 12 + 1;
                self.key_display(&format!("{n}{}", if minor { 'A' } else { 'B' }))
            }
            None => self.key_display(key),
        }
    }

    /// KEY SYNC: shift a deck's key (at most a tritone) to the key of the tempo leader, or of
    /// the other playing deck; minor and major keys meet at their relative key.
    fn key_sync(&mut self) {
        let key_of = |app: &App, k: usize| -> Option<(usize, bool)> {
            let d = &app.perf.decks[k];
            let t = d.track.and_then(|id| app.lib.track(id))?;
            let (pc, minor) = rekordcraft_core::key::parse_key(&t.key)?;
            let shift = d.c().p.pitch_adjust.get().round() as i32;
            Some(((pc as i32 + shift).rem_euclid(12) as usize, minor))
        };
        for k in 0..self.perf.decks.len() {
            if !self.perf.decks[k].key_sync || !self.perf.decks[k].player.is_ready() {
                continue;
            }
            let others = (0..self.perf.decks.len()).filter(|&j| j != k && self.perf.decks[j].player.is_ready());
            let target = others
                .map(|j| (self.perf.decks[j].c().p.sync_mode.get() >= 2.0, self.perf.decks[j].player.is_playing(), j))
                .filter(|x| x.0 || x.1)
                .max()
                .map(|x| x.2);
            let (Some(j), Some(own)) = (target, self.perf.decks[k].track.and_then(|id| self.lib.track(id)).and_then(|t| rekordcraft_core::key::parse_key(&t.key))) else {
                continue;
            };
            let Some((tpc, tminor)) = key_of(self, j) else { continue };
            let want = match (own.1, tminor) {
                (a, b) if a == b => tpc,
                (true, false) => (tpc + 9) % 12,
                _ => (tpc + 3) % 12,
            };
            let mut shift = (want as i32 - own.0 as i32).rem_euclid(12);
            if shift > 6 {
                shift -= 12;
            }
            let c = self.perf.decks[k].c();
            if (c.p.pitch_adjust.get() - f64::from(shift)).abs() > 1e-6 {
                e().set(&c.p.pitch_adjust, f64::from(shift));
            }
        }
    }

    /// The top bar's mode switch.
    pub fn mode_menu(&mut self, ui: &mut egui::Ui) {
        let label = if self.performance() { "PERFORMANCE" } else { "EXPORT" };
        let mut job = egui::text::LayoutJob::default();
        job.append(label, 0.0, egui::TextFormat { font_id: theme::bold(10.5), color: theme::TEXT, ..Default::default() });
        job.append("▾", 28.0, egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: theme::TEXT, ..Default::default() });
        let mode = egui::Button::new(job).frame(false);
        let mut pick = None;
        egui::containers::menu::MenuButton::from_button(mode).ui(ui, |ui| {
            ui.set_min_width(140.0);
            theme::rb_menu_style(ui);
            for (m, label, on) in [(Some(Mode::Export), "EXPORT", true), (Some(Mode::Performance), "PERFORMANCE", true), (None, "LIGHTING", false), (None, "EDIT", false)] {
                if theme::menu_tick(ui, m == Some(self.prefs.mode), on, label) {
                    pick = m;
                    ui.close();
                }
            }
        });
        if let Some(m) = pick {
            self.set_mode(m);
        }
    }

    /// The top bar's layout switch in Performance mode, as rekordbox's: 2 or 4 decks.
    pub fn perf_layout_menu(&mut self, ui: &mut egui::Ui) {
        let four = self.perf_four();
        let (resp, painter) = ui.allocate_painter(Vec2::new(34.0, 18.0), Sense::hover());
        let r = resp.rect;
        // Lines for decks, then a chevron.
        let lines = if four { 4 } else { 2 };
        let icon = Rect::from_min_size(r.min + Vec2::new(0.0, 4.0), Vec2::new(16.0, 10.0));
        for k in 0..lines {
            let y = icon.top() + icon.height() * (k as f32 + 0.5) / lines as f32;
            painter.line_segment([Pos2::new(icon.left(), y), Pos2::new(icon.right(), y)], Stroke::new(1.5, theme::TEXT));
        }
        chevron_down(&painter, Pos2::new(r.right() - 8.0, r.center().y), 3.5, theme::TEXT);
        let mut pick = None;
        let b = egui::Button::new("").frame(false).min_size(r.size());
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(r));
        egui::containers::menu::MenuButton::from_button(b).ui(&mut cu, |ui| {
            ui.set_min_width(150.0);
            theme::rb_menu_style(ui);
            for (f, label) in [(false, "2Deck Horizontal"), (true, "4Deck Horizontal")] {
                if theme::menu_tick(ui, f == four, true, label) {
                    pick = Some(f);
                    ui.close();
                }
            }
        });
        if let Some(four) = pick {
            if !four {
                // Decks 3 and 4 leave the screen: they stop.
                for d in &self.perf.decks[2..] {
                    d.player.set_playing(false);
                }
                self.perf.focus = self.perf.focus.min(2);
            }
            self.prefs.perf_four = four;
            self.save_prefs();
        }
    }
}

/// Heights and widths of the Performance panel's parts.
struct PerfSizes {
    fx_h: f32,
    cfx_h: f32,
    wave_h: f32,
    bottom_h: f32,
    sampler_h: f32,
    mixer_w: f32,
    deck_w: f32,
    deck_h: f32,
}

impl App {
    /// rekordbox's panel icons after the layout menu: Show/Hide the FX, MIX POINT LINK,
    /// Sampler, Mixer and Rec panels. A lit icon's panel is shown; MIX POINT LINK and the
    /// sampler have no panel yet.
    pub fn perf_panel_icons(&mut self, ui: &mut egui::Ui) {
        let pr = &self.prefs;
        for (k, tip, on) in [
            (0, "Show/Hide FX panel", !pr.perf_hide_fx),
            (1, "Show/Hide MIX POINT LINK panel (not ready yet)", false),
            (2, "Show/Hide Sampler panel", pr.perf_show_sampler),
            (3, "Show/Hide Mixer panel", !pr.perf_hide_mixer),
            (4, "Show/Hide Rec panel", !pr.perf_hide_rec),
        ] {
            let (resp, p) = ui.allocate_painter(Vec2::new(15.0, 15.0), Sense::click());
            let r = resp.rect;
            let fill = if on { theme::ACCENT } else if resp.hovered() { Color32::from_gray(0x3a) } else { Color32::from_gray(0x2a) };
            p.rect_filled(r, 2.0, fill);
            let w = Color32::WHITE;
            let c = r.center();
            match k {
                0 => {
                    p.text(c, egui::Align2::CENTER_CENTER, "FX", theme::bold(7.5), w);
                }
                1 => {
                    for (j, h) in [5.0, 9.0, 7.0, 11.0].iter().enumerate() {
                        let x = r.left() + 3.0 + j as f32 * 3.0;
                        p.line_segment([Pos2::new(x, r.bottom() - 2.0), Pos2::new(x, r.bottom() - 2.0 - h)], Stroke::new(1.5, w));
                    }
                }
                2 => {
                    for j in 0..3 {
                        for i in 0..3 {
                            p.rect_filled(Rect::from_min_size(r.min + Vec2::new(2.5 + i as f32 * 3.6, 2.5 + j as f32 * 3.6), Vec2::splat(2.6)), 0.3, w);
                        }
                    }
                }
                3 => {
                    for (j, y) in [5.0, 9.0, 6.5].iter().enumerate() {
                        let x = r.left() + 4.0 + j as f32 * 3.5;
                        p.line_segment([Pos2::new(x, r.top() + 2.5), Pos2::new(x, r.bottom() - 2.5)], Stroke::new(1.0, w));
                        p.rect_filled(Rect::from_center_size(Pos2::new(x, r.top() + y), Vec2::new(3.0, 1.8)), 0.3, w);
                    }
                }
                _ => {
                    p.circle_stroke(c, 5.0, Stroke::new(1.2, w));
                    p.circle_filled(c, 2.8, w);
                }
            }
            if resp.on_hover_text(tip).clicked() {
                let p = &mut self.prefs;
                match k {
                    0 => p.perf_hide_fx ^= true,
                    3 => p.perf_hide_mixer ^= true,
                    2 => p.perf_show_sampler ^= true,
                    4 => p.perf_hide_rec ^= true,
                    _ => {}
                }
                self.save_prefs();
            }
            ui.add_space(9.0);
        }
        // LINK, as rekordbox: Ableton Link and PRO DJ LINK.
        ui.add_space(20.0);
        ui.label(egui::RichText::new("LINK").font(theme::bold(10.5)).color(theme::TEXT)).on_hover_text("LINK is not ready yet");
    }
}

/// Maps positions measured in fixed units on rekordbox's screen onto a rect.
#[derive(Clone, Copy)]
struct Grid {
    o: Pos2,
    sx: f32,
    sy: f32,
}

impl Grid {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.o.x + x * self.sx, self.o.y + y * self.sy)
    }

    fn r(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.p(x0, y0), self.p(x1, y1))
    }

    /// Scale for sizes that must stay round (text, circles).
    fn s(&self) -> f32 {
        self.sx.min(self.sy)
    }
}

/// What the eight pads do, as rekordbox's pad modes.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum PadMode {
    #[default]
    HotCue,
    BeatLoop,
    BeatJump,
    KeyShift,
    Keyboard,
    MemoryCue,
    PadFx,
    Slicer,
    SeqCall,
    Censor,
}

/// rekordbox's pad mode menu, in its order; `None` for the modes rekordcraft lacks.
const PAD_MENU: [(&str, Option<PadMode>); 11] = [
    ("HOT CUE", Some(PadMode::HotCue)),
    ("PAD FX", Some(PadMode::PadFx)),
    ("SLICER", Some(PadMode::Slicer)),
    ("BEAT JUMP", Some(PadMode::BeatJump)),
    ("BEAT LOOP", Some(PadMode::BeatLoop)),
    ("KEYBOARD", Some(PadMode::Keyboard)),
    ("KEY SHIFT", Some(PadMode::KeyShift)),
    ("SEQ. CALL", Some(PadMode::SeqCall)),
    ("ACT. CENSR", Some(PadMode::Censor)),
    ("STEMS", None),
    ("MEMORY CUE", Some(PadMode::MemoryCue)),
];

impl PadMode {

    fn label(self) -> &'static str {
        match self {
            PadMode::HotCue => "HOT CUE",
            PadMode::BeatLoop => "BEAT LOOP",
            PadMode::BeatJump => "BEAT JUMP",
            PadMode::KeyShift => "KEY SHIFT",
            PadMode::Keyboard => "KEYBOARD",
            PadMode::MemoryCue => "MEMORY CUE",
            PadMode::PadFx => "PAD FX",
            PadMode::Slicer => "SLICER",
            PadMode::SeqCall => "SEQ. CALL",
            PadMode::Censor => "ACT. CENSR",
        }
    }
}

/// SLICER, as rekordbox's: the beats from `start` (a beat of the grid) split into eight slices;
/// a pad held rolls its slice with slip on.
#[derive(Clone, Copy)]
struct Slicer {
    /// The first beat of the range, once the deck plays in it.
    start: Option<usize>,
    /// The range in beats: 8, 16, 32 or 64.
    beats: usize,
    /// The roll's length, a part of a slice.
    roll: f64,
}

impl Default for Slicer {
    fn default() -> Self {
        Slicer { start: None, beats: 8, roll: 0.5 }
    }
}

/// ACTIVE CENSOR, as rekordbox's: sections of the track (IN to OUT) where, while it is on, the
/// chosen effect replaces the sound; the track goes on where it would have been after.
#[derive(Clone, Copy, Default)]
struct Censor {
    /// Which of the four effects ([`padfx::CENSOR`]).
    fx: usize,
    on: bool,
    /// IN set, OUT not yet.
    pending: Option<f64>,
    /// While applied: when it ends (the UI's clock, seconds).
    until: Option<f64>,
}

const SLICER_RANGES: [usize; 4] = [8, 16, 32, 64];
const SLICER_ROLLS: [f64; 4] = [0.125, 0.25, 0.5, 1.0];

/// Loop sizes (beats) of pads A–H in BEAT LOOP mode.
// The pads of each mode, A to P (two banks of eight), as rekordbox's pad tables
// (Resources/pad/*.pad.csv).
/// BEAT LOOP: loop sizes in beats.
const PAD_LOOPS: [f64; 16] = [1.0 / 64.0, 1.0 / 32.0, 1.0 / 16.0, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0];
/// BEAT JUMP: beats, negative backwards.
const PAD_JUMPS: [f64; 16] = [-1.0, 1.0, -2.0, 2.0, -4.0, 4.0, -8.0, 8.0, -16.0, 16.0, -32.0, 32.0, -64.0, 64.0, -128.0, 128.0];
/// KEYBOARD's keys on screen: +12 down to −12 in columns of four (rekordbox's KeyboardView),
/// two columns shown at a time.
const KEY_VALUES: [f64; 25] = [12.0, 11.0, 10.0, 9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0, -1.0, -2.0, -3.0, -4.0, -5.0, -6.0, -7.0, -8.0, -9.0, -10.0, -11.0, -12.0];
const KEY_COLS: usize = KEY_VALUES.len().div_ceil(4);

/// The hot cue KEYBOARD plays: the one picked if it is set, else the first set one.
fn keyboard_cue(picked: Option<usize>, c: &DeckControls) -> Option<usize> {
    let set = |h: usize| c.p.hotcues.get(h).is_some_and(|x| x.enabled.get() > 0.0);
    picked.filter(|&h| set(h)).or_else(|| (0..16).find(|&h| set(h)))
}

/// A gear (settings) icon.
fn draw_gear(p: &egui::Painter, o: Pos2, r: f32, col: Color32) {
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0;
        let d = Vec2::new(a.cos(), a.sin());
        p.line_segment([o + d * r * 0.7, o + d * r * 1.05], Stroke::new(r * 0.38, col));
    }
    p.circle_stroke(o, r * 0.62, Stroke::new(r * 0.3, col));
}

/// MEMORY CUE: rows of the memory cue list shown at once (rekordbox's MemoryCuePanel1–4).
const MEM_ROWS: usize = 4;
/// KEY SHIFT and KEYBOARD: semitones.
const PAD_KEYS: [f64; 16] = [4.0, 5.0, 6.0, 7.0, 0.0, 1.0, 2.0, 3.0, -4.0, -3.0, -2.0, -1.0, -8.0, -7.0, -6.0, -5.0];

/// An FX unit as drawn: x offset, name, assigned channel, three effects with their beat value.
/// rekordbox's FX1 and FX2 units, on the engine's effect units 1 and 2: channel assign, three
/// effects each with its level knob (the slot's meta) and beat value, then the release FX and
/// AUTO / TAP. A click on an effect's name turns it on; its arrow picks the effect.
fn fx_rows(ui: &mut egui::Ui, r: Rect, u: f32) {
    let p = ui.painter().clone();
    p.rect_filled(r, 0.0, DECK_BG);
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
    let g = Grid { o: r.min, sx: u, sy: u };
    let y1 = 10.0;
    let y2 = 29.0;
    let small = theme::bold(7.0 * u);
    let fx = &e().fx;
    for (n, ox, name) in [(0usize, 0.0, "FX1"), (1, 692.0, "FX2")] {
        let unit = &fx.units[n];
        if ox > 0.0 {
            p.line_segment([g.p(ox - 2.0, 0.0), g.p(ox - 2.0, 40.0)], Stroke::new(1.0, Color32::BLACK));
        }
        p.text(g.p(ox + 8.0, y1), egui::Align2::LEFT_CENTER, name, theme::bold(8.5 * u), Color32::from_gray(0x80));
        // Channel assign: 1 2 S over 3 4 M, one at a time as on rekordbox.
        for (k, (label, route)) in [("1", Some(0)), ("2", Some(1)), ("S", None), ("3", Some(2)), ("4", Some(3)), ("M", Some(4))].into_iter().enumerate() {
            let x = ox + 72.0 + 14.0 * (k % 3) as f32;
            let y = if k < 3 { y1 } else { y2 };
            let b = g.r(x, y - 6.5, x + 12.0, y + 6.5);
            let resp = ui.interact(b, ui.scope_id().with(("fx-assign", n, k)), Sense::click());
            let lit = route.is_some_and(|i: usize| unit.routes[i].get_bool());
            match route {
                None => {
                    resp.on_hover_text("The sampler is not ready yet");
                }
                Some(i) => {
                    if resp.clicked() {
                        for (j, c) in unit.routes.iter().enumerate().take(5) {
                            e().set(c, (j == i && !lit) as u8 as f64);
                        }
                    }
                    let tip = if i == 4 { "The master output".to_string() } else { format!("Deck {}", i + 1) };
                    resp.on_hover_text(tip);
                }
            }
            let fill = if lit { theme::ACCENT } else { DECK_BG };
            p.rect_filled(b, 1.0, fill);
            let col = if route.is_none() { Color32::from_gray(0x60) } else { Color32::WHITE };
            p.text(b.center(), egui::Align2::CENTER_CENTER, label, small.clone(), col);
        }
        // Multi / single FX mode.
        let m = g.r(ox + 144.0, y1 - 7.0, ox + 166.0, y1 + 7.0);
        p.rect_filled(m, 2.0, theme::ACCENT);
        p.text(m.center(), egui::Align2::CENTER_CENTER, "•••", small.clone(), Color32::WHITE);
        ui.interact(m, ui.scope_id().with(("fx-multi", n)), Sense::hover()).on_hover_text("Multi mode: three effects");
        let one = g.r(ox + 144.0, y2 - 7.0, ox + 166.0, y2 + 7.0);
        p.rect_stroke(one, 2.0, Stroke::new(1.0, Color32::from_gray(0x8c)), egui::StrokeKind::Inside);
        p.text(one.center(), egui::Align2::CENTER_CENTER, "•", small.clone(), Color32::WHITE);
        ui.interact(one, ui.scope_id().with(("fx-single", n)), Sense::hover()).on_hover_text("Single mode is not ready yet");
        // Three effects: name (on / off) with its menu; level knob, ‹ beat ›.
        for (k, sc) in unit.slots.iter().enumerate() {
            let x = ox + 176.0 + 103.0 * k as f32;
            let loaded = rekordcraft_engine::fx::effect(sc.loaded_effect.get());
            let on = sc.enabled.get_bool();
            let name_r = g.r(x, y1 - 7.0, x + 92.0, y1 + 7.0);
            let toggle_r = Rect::from_min_max(name_r.min, Pos2::new(name_r.right() - 14.0 * u, name_r.bottom()));
            let resp = ui.interact(toggle_r, ui.scope_id().with(("fx-on", n, k)), Sense::click());
            if resp.clicked() && loaded.is_some() {
                e().set(&sc.enabled, (!on) as u8 as f64);
            }
            let fill = if on && loaded.is_some() { theme::ACCENT } else if resp.hovered() { BTN_HOVER } else { BTN };
            p.rect_filled(name_r, 1.5, fill);
            let label = loaded.map(|m| m.name.to_uppercase()).unwrap_or_else(|| "—".into());
            p.text(name_r.center() - Vec2::new(6.0 * u, 0.0), egui::Align2::CENTER_CENTER, label, small.clone(), Color32::WHITE);
            if let Some(m) = loaded {
                resp.on_hover_text(m.description);
            }
            // The effect menu, on the arrow.
            let arrow_r = Rect::from_min_max(Pos2::new(toggle_r.right(), name_r.top()), name_r.max);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(arrow_r));
            let btn = egui::Button::new("").fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(arrow_r.size());
            let mut pick = None;
            egui::containers::menu::MenuButton::from_button(btn).ui(&mut cu, |ui| {
                ui.set_min_width(170.0);
                theme::rb_menu_style(ui);
                if theme::menu_tick(ui, loaded.is_none(), true, "None") {
                    pick = Some(0);
                    ui.close();
                }
                for (i, m) in rekordcraft_engine::fx::EFFECTS.iter().enumerate() {
                    if theme::menu_tick(ui, loaded.is_some_and(|l| l.id == m.id), true, m.name) {
                        pick = Some(i + 1);
                        ui.close();
                    }
                }
            });
            if let Some(i) = pick {
                fx.load(&e().controls, n, k, i);
            }
            chevron_down(&p, Pos2::new(name_r.right() - 7.0 * u, name_r.center().y), 2.5 * u, Color32::WHITE);
            ui.push_id(("fx-knob", n, k), |ui| knob(ui, g.p(x + 10.0, y2), 5.0 * u, &sc.meta, "LEVEL/DEPTH"));
            // The beat value, for effects that keep time.
            let beat = loaded.and_then(|m| m.beat_param());
            let steps = rekordcraft_engine::fx::BEATS.len();
            let idx = beat.map(|b| (sc.params[b].get() * (steps - 1) as f64).round().clamp(0.0, (steps - 1) as f64) as usize);
            // Effects that don't keep time show their level in percent, as rekordbox's REVERB.
            let pct = loaded.is_some() && beat.is_none();
            let col = if beat.is_some() || pct { Color32::WHITE } else { Color32::from_gray(0x60) };
            for (dx, right, by) in [(34.0, false, -1i64), (82.0, true, 1)] {
                let c = g.p(x + dx, y2);
                let ar = Rect::from_center_size(c, Vec2::splat(12.0 * u));
                let resp = ui.interact(ar, ui.scope_id().with(("fx-beat", n, k, right)), Sense::click());
                if let (true, Some(b), Some(i)) = (resp.clicked(), beat, idx) {
                    let to = (i as i64 + by).clamp(0, steps as i64 - 1) as f64;
                    e().set(&sc.params[b], to / (steps - 1) as f64);
                } else if resp.clicked() && pct {
                    let v = ((sc.meta.get() * 10.0).round() + by as f64).clamp(0.0, 10.0) / 10.0;
                    e().set(&sc.meta, v);
                }
                chevron(&p, c, 3.0 * u, right, if resp.hovered() && (beat.is_some() || pct) { theme::ACCENT } else { col });
            }
            let level = format!("{:.0}%", sc.meta.get() * 100.0);
            let text = match idx {
                Some(i) => rekordcraft_engine::fx::BEAT_LABELS[i],
                None if pct => level.as_str(),
                None => "-",
            };
            p.text(g.p(x + 61.0, y2), egui::Align2::CENTER_CENTER, text, small.clone(), col);
        }
        // Release FX, AUTO and TAP.
        let bx = ox + 492.0;
        let bfx = g.r(bx, y1 - 7.0, bx + 76.0, y1 + 7.0);
        p.rect_stroke(bfx, 1.5, Stroke::new(1.0, Color32::from_gray(0x8c)), egui::StrokeKind::Inside);
        p.text(bfx.center(), egui::Align2::CENTER_CENTER, "VINYL BRAKE", small.clone(), Color32::WHITE);
        chevron_down(&p, Pos2::new(bfx.right() + 8.0 * u, bfx.center().y), 2.5 * u, Color32::WHITE);
        chevron(&p, g.p(bx + 14.0, y2), 3.0 * u, false, Color32::WHITE);
        p.text(g.p(bx + 38.0, y2), egui::Align2::CENTER_CENTER, "3/4", small.clone(), Color32::WHITE);
        chevron(&p, g.p(bx + 62.0, y2), 3.0 * u, true, Color32::WHITE);
        ui.interact(g.r(bx, y1 - 7.0, bx + 90.0, y2 + 7.0), ui.scope_id().with(("fx-release", n)), Sense::hover())
            .on_hover_text("Release FX are not ready yet");
        let auto = g.r(ox + 588.0, y1 - 7.0, ox + 685.0, y1 + 7.0);
        p.rect_filled(auto, 1.5, theme::ACCENT);
        p.text(auto.center(), egui::Align2::CENTER_CENTER, "AUTO", small.clone(), Color32::WHITE);
        ui.interact(auto, ui.scope_id().with(("fx-auto", n)), Sense::hover()).on_hover_text("Beat values follow the tempo of the assigned deck");
        let tap = g.r(ox + 588.0, y2 - 7.0, ox + 685.0, y2 + 7.0);
        p.rect_stroke(tap, 1.5, Stroke::new(1.0, Color32::from_gray(0x8c)), egui::StrokeKind::Inside);
        p.text(tap.center(), egui::Align2::CENTER_CENTER, "TAP", small.clone(), Color32::WHITE);
        ui.interact(tap, ui.scope_id().with(("fx-tap", n)), Sense::hover()).on_hover_text("Tap tempo is not ready yet");
    }
}

/// The CFX row: the filter, and one filter knob per channel in the mixer's order.
fn cfx_bar(ui: &mut egui::Ui, r: Rect, u: f32, _four: bool) {
    let p = ui.painter();
    p.rect_filled(r, 0.0, DECK_BG);
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
    let cy = r.center().y;
    let x = |v: f32| r.left() + v * u;
    let row = |x0: f32, x1: f32| Rect::from_min_max(Pos2::new(x(x0), r.top() + 3.0 * u), Pos2::new(x(x1), r.bottom() - 3.0 * u));
    p.text(Pos2::new(x(8.0), cy), egui::Align2::LEFT_CENTER, "CFX", theme::bold(8.5 * u), Color32::from_gray(0x80));
    // As rekordbox: the settings (•••) and the CFX mode (•), the DEFAULT / USER banks, the
    // effect, its PARAM, then a knob per channel: sampler, 3, 1, 2, 4, master. rekordcraft has
    // the filter of the DEFAULT bank, on decks 1–4.
    let more = row(76.0, 95.0);
    flat(ui, more, ui.scope_id().with("cfx-more"), &["•••"], false, Look::Fill, 7.0 * u).on_hover_text("CFX settings are not ready yet");
    let mode = row(100.0, 117.0);
    flat(ui, mode, ui.scope_id().with("cfx-mode"), &["•"], true, Look::Fill, 8.0 * u).on_hover_text("Single CFX mode");
    flat(ui, row(164.0, 237.0), ui.scope_id().with("cfx-default"), &["DEFAULT"], true, Look::Fill, 7.0 * u).on_hover_text("CFX bank: default");
    flat(ui, row(240.0, 310.0), ui.scope_id().with("cfx-user"), &["USER"], false, Look::Outline(Color32::from_gray(0x60)), 7.0 * u).on_hover_text("The USER bank is not ready yet");
    let decks: [u8; 4] = [3, 1, 2, 4];
    // The filter on or off for every channel at once.
    let on = decks.iter().all(|&n| e().deck(rekordcraft_engine::Channel::Deck(n)).filter_enabled.get_bool());
    if flat(ui, row(351.0, 412.0), ui.scope_id().with("filter"), &["FILTER"], on, Look::Outline(theme::ACCENT), 7.0 * u).on_hover_text("Filter on the channels").clicked() {
        for &n in &decks {
            e().set(&e().deck(rekordcraft_engine::Channel::Deck(n)).filter_enabled, if on { 0.0 } else { 1.0 });
        }
    }
    let painter = ui.painter().clone();
    let label = |t: &str, at: f32, lit: bool| {
        painter.text(Pos2::new(x(at), cy), egui::Align2::RIGHT_CENTER, t, theme::bold(8.0 * u), Color32::from_gray(if lit { 0xff } else { 0x70 }));
    };
    // PARAM, sampler and master: drawn, not ready.
    let dummy = |ui: &mut egui::Ui, at: f32, tip: &str| {
        let c = Pos2::new(x(at + 14.0), cy);
        let rr = 5.5 * u;
        let p = ui.painter();
        p.circle_filled(c, rr, Color32::from_gray(0x1a));
        p.circle_stroke(c, rr - 1.0, Stroke::new((rr * 0.16).max(1.2), Color32::from_gray(0x33)));
        ui.interact(Rect::from_center_size(c, Vec2::splat(rr * 2.0 + 4.0)), ui.scope_id().with(("cfx-dummy", tip)), Sense::hover()).on_hover_text(tip.to_string());
    };
    label("PARAM", 515.0, true);
    dummy(ui, 520.0, "The CFX parameter is not ready yet");
    label("S", 595.0, true);
    dummy(ui, 595.0, "The sampler is not ready yet");
    // rekordbox's positions for channels 3, 1, 2, 4.
    for &n in &decks {
        let at = [0.0, 765.0, 851.0, 678.0, 938.0][usize::from(n)];
        let c = e().deck(rekordcraft_engine::Channel::Deck(n));
        label(&n.to_string(), at, true);
        knob(ui, Pos2::new(x(at + 14.0), cy), 5.5 * u, &c.filter, "Filter (left: low pass, right: high pass)");
    }
    label("M", 1028.0, true);
    dummy(ui, 1028.0, "CFX on the master is not ready yet");
}

/// The mixer: per channel TRIM, HIGH, MID, LOW, headphone cue, level meter and fader, in the
/// order of a four-channel mixer (3 1 2 4).
fn perf_mixer(ui: &mut egui::Ui, r: Rect, four: bool) {
    ui.painter().rect_filled(r, 0.0, DECK_BG);
    ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0, Color32::BLACK), egui::StrokeKind::Inside);
    let strips: &[u8] = if four { &[3, 1, 2, 4] } else { &[1, 2] };
    // Unit grids measured on rekordbox: 180 × 383 for two channels, 280 × 594 for four.
    let (uw, uh) = if four { (280.0, 594.0) } else { (180.0, 383.0) };
    let g = Grid { o: r.min, sx: r.width() / uw, sy: r.height() / uh };
    let s = g.s();
    let pitch = uw / strips.len() as f32;
    // Two channels measured again on rekordbox 7 at 1440 points: knobs 29 units across, the
    // labels 17 units high in white, CUE 52 × 26, the fader cap 48 wide.
    let (knobs, cue_y, fader) = if four {
        ([60.0, 120.0, 177.0, 235.0], 296.0, (335.0, 575.0))
    } else {
        ([31.0, 79.0, 128.0, 177.0], 244.0, (272.0, 376.0))
    };
    let label_dy = if four { 21.0 } else { 23.0 };
    // Sizes follow the width: our two-channel mixer is shorter than rekordbox's (the decks are),
    // and with the smaller scale its parts came out too small.
    let s = if four { s } else { g.sx };
    let (knob_r, label_size, cue_size, cue_font, fader_half) = if four { (11.0, 10.5, (34.0, 22.0), 11.0, 16.0) } else { (14.5, 14.0, (52.0, 26.0), 14.0, 24.0) };
    for (k, &n) in strips.iter().enumerate() {
        let c = e().deck(rekordcraft_engine::Channel::Deck(n));
        let cx = pitch * (k as f32 + 0.5);
        if four {
            ui.painter().text(g.p(cx, 20.0), egui::Align2::CENTER_CENTER, n.to_string(), theme::bold(13.0 * s), Color32::WHITE);
        }
        let controls: [(&Arc<Control>, &str); 4] = [(&c.pregain, "TRIM"), (&c.eq[2], "HIGH"), (&c.eq[1], "MID"), (&c.eq[0], "LOW")];
        for (j, (ctrl, label)) in controls.iter().enumerate() {
            let kc = g.p(cx, knobs[j]);
            knob(ui, kc, knob_r * s, ctrl, label);
            let col = if j == 0 || !four { Color32::WHITE } else { Color32::from_gray(0x80) };
            ui.painter().text(g.p(cx, knobs[j] + label_dy), egui::Align2::CENTER_CENTER, *label, theme::bold(label_size * s), col);
        }
        // Level meter along the channel's inner edge.
        let mxp = if four { cx - 28.0 } else if k == 0 { cx + 27.0 } else { cx - 27.0 };
        let vu = g.r(mxp - 1.5, knobs[0] - 9.0, mxp + 1.5, knobs[3] + label_dy + 7.0);
        meter(ui.painter(), vu, c.vu_meter.get() as f32);
        // Headphone cue.
        let cue = Rect::from_center_size(g.p(cx, cue_y), Vec2::new(cue_size.0 * s, cue_size.1 * s));
        let on = c.pfl.get_bool();
        let resp = flat(ui, cue, ui.scope_id().with(("pfl", n)), &["CUE"], on, Look::Fill, cue_font * s);
        if resp.on_hover_text("Headphone cue").clicked() {
            press(&c.pfl, true);
        }
        vfader(ui, g.r(cx - fader_half, fader.0, cx + fader_half, fader.1), &c.volume, true, false);
    }
}

/// Seconds as mm:ss.t, as rekordbox shows deck times.
fn clock_t(s: f64) -> String {
    let t = (s.max(0.0) * 10.0).floor() as u64;
    format!("{:02}:{:02}.{}", t / 600, (t / 10) % 60, t % 10)
}

/// Seconds as hh:mm:ss.
fn clock_hms(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// 0.25 → "1/4", 4 → "4".
fn beats_label(b: f64) -> String {
    if b >= 1.0 {
        format!("{}", b.round() as i64)
    } else {
        format!("1/{}", (1.0 / b).round() as i64)
    }
}

/// How a flat button looks when lit.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// Grey; blue when lit (SYNC, Q, SLIP).
    Fill,
    /// Outlined; filled with the colour when lit (MASTER, AU/MA, FILTER).
    Outline(Color32),
    /// A dark box whose text takes the colour when lit (the loop size).
    Box(Color32),
}

/// A flat button with one or more centred lines of bold text.
fn flat(ui: &mut egui::Ui, r: Rect, id: egui::Id, lines: &[&str], lit: bool, look: Look, size: f32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let down = resp.is_pointer_button_down_on();
    let hover = resp.hovered();
    let p = ui.painter();
    let (fill, stroke, text) = match look {
        Look::Fill if lit => (theme::ACCENT, None, Color32::WHITE),
        Look::Fill => (if down { Color32::from_gray(0x48) } else if hover { BTN_HOVER } else { BTN }, None, Color32::WHITE),
        Look::Outline(c) if lit => (c, None, if c == CUE_ON { Color32::BLACK } else { Color32::WHITE }),
        Look::Outline(_) => (if hover { BTN_HOVER } else { DECK_BG }, Some(Color32::from_gray(0x8c)), Color32::WHITE),
        Look::Box(c) => (if hover { BTN_HOVER } else { BTN }, None, if lit { c } else { Color32::WHITE }),
    };
    p.rect_filled(r, 2.0, fill);
    if let Some(s) = stroke {
        p.rect_stroke(r.shrink(0.5), 2.0, Stroke::new(1.0, s), egui::StrokeKind::Inside);
    }
    let font = theme::bold(size);
    let gap = size * 1.05;
    let top = r.center().y - gap * (lines.len() as f32 - 1.0) / 2.0;
    for (k, line) in lines.iter().enumerate() {
        p.text(Pos2::new(r.center().x, top + gap * k as f32), egui::Align2::CENTER_CENTER, *line, font.clone(), text);
    }
    resp
}

/// Press and release a control with the pointer (cue, hot cue, loop in…).
/// The coarse GRID EDIT icons: triangles and beat lines, as rekordbox's (`◀◀◀|||` and so on).
fn grid_glyph(p: &egui::Painter, r: Rect, which: &str, c: Color32, s: f32) {
    let o = r.center();
    let tri = |x: f32, right: bool| {
        let d = if right { 1.0 } else { -1.0 };
        p.add(egui::Shape::convex_polygon(vec![o + Vec2::new(x - 2.5 * d, -3.5) * s, o + Vec2::new(x + 2.5 * d, 0.0) * s, o + Vec2::new(x - 2.5 * d, 3.5) * s], c, Stroke::NONE));
    };
    let bars = |x: f32| {
        for k in -1..=1 {
            let bx = x + k as f32 * 2.5;
            p.line_segment([o + Vec2::new(bx, -5.0) * s, o + Vec2::new(bx, 5.0) * s], Stroke::new(1.0 * s, c));
        }
    };
    match which {
        "◀◀◀" => {
            for x in [-13.0, -8.0, -3.0] {
                tri(x, false);
            }
            bars(6.0);
        }
        "▶▶▶" => {
            bars(-6.0);
            for x in [3.0, 8.0, 13.0] {
                tri(x, true);
            }
        }
        "▶▶◀◀" => {
            tri(-14.0, true);
            tri(-9.0, true);
            bars(0.0);
            tri(9.0, false);
            tri(14.0, false);
        }
        _ => {
            tri(-14.0, false);
            tri(-9.0, false);
            bars(0.0);
            tri(9.0, true);
            tri(14.0, true);
        }
    }
}

/// PLAY's icon: a triangle, or two bars (pause) while the deck plays, as rekordbox.
fn play_icon(p: &egui::Painter, c: Pos2, h: f32, playing: bool, col: Color32) {
    if playing {
        let w = h * 0.45;
        for dx in [-h * 0.5, h * 0.5] {
            p.rect_filled(Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(w, h * 1.8)), 0.5, col);
        }
    } else {
        p.add(egui::Shape::convex_polygon(vec![c + Vec2::new(-h * 0.6, -h), c + Vec2::new(h, 0.0), c + Vec2::new(-h * 0.6, h)], col, Stroke::NONE));
    }
}

/// The ✕ at a hot cue pad's right end.
fn pad_clear_rect(b: Rect, ls: f32) -> Rect {
    Rect::from_center_size(Pos2::new(b.right() - 18.0 * ls, b.center().y), Vec2::splat(22.0 * ls))
}

fn held(ui: &egui::Ui, resp: &egui::Response, id: egui::Id, c: &Control) {
    let down = resp.is_pointer_button_down_on();
    let was = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if down != was {
        ui.data_mut(|d| d.insert_temp(id, down));
        press(c, down);
    }
}

fn hold(ui: &mut egui::Ui, r: Rect, c: &Control, label: &str, lit: bool, color: Color32, size: f32) {
    let id = ui.scope_id().with(("hold", c.id));
    let resp = flat(ui, r, id, &[label], lit, Look::Box(color), size);
    held(ui, &resp, id, c);
}

/// ‹ or ›.
fn chevron(p: &egui::Painter, c: Pos2, h: f32, right: bool, col: Color32) {
    let d = if right { 1.0 } else { -1.0 };
    p.add(egui::Shape::line(vec![c + Vec2::new(-d * h * 0.5, -h), c + Vec2::new(d * h * 0.5, 0.0), c + Vec2::new(-d * h * 0.5, h)], Stroke::new(1.6, col)));
}

fn chevron_down(p: &egui::Painter, c: Pos2, h: f32, col: Color32) {
    p.add(egui::Shape::line(vec![c + Vec2::new(-h, -h * 0.5), c + Vec2::new(0.0, h * 0.5), c + Vec2::new(h, -h * 0.5)], Stroke::new(1.4, col)));
}

/// A pair of headphones.
fn headphones(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let n = 16;
    let pts: Vec<Pos2> = (0..=n)
        .map(|k| {
            let a = std::f32::consts::PI * (1.0 + k as f32 / n as f32);
            c + Vec2::new(a.cos() * r, a.sin() * r + r * 0.25)
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.4, col)));
    for dx in [-r, r * 0.62] {
        p.rect_filled(Rect::from_min_size(c + Vec2::new(dx, r * 0.15), Vec2::new(r * 0.38, r * 0.8)), 1.0, col);
    }
}

/// A knob on a control's 0..1 parameter, drawn as rekordbox's: a thin ring with a white
/// pointer. Drag up or down (Shift: finer), scroll; double-click resets.
fn knob(ui: &mut egui::Ui, center: Pos2, r: f32, c: &Control, tip: &str) {
    let rect = Rect::from_center_size(center, Vec2::splat(r * 2.0 + 4.0));
    let resp = ui.interact(rect, ui.scope_id().with(("knob", c.id)), Sense::click_and_drag());
    let mut p = c.get_param();
    let fine = ui.input(|i| i.modifiers.shift);
    if resp.dragged() {
        p -= f64::from(resp.drag_delta().y) / if fine { 800.0 } else { 160.0 };
    }
    if resp.hovered() {
        p += f64::from(ui.input(|i| i.smooth_scroll_delta.y)) / 600.0;
    }
    if resp.double_clicked() {
        e().controls.reset(c);
        p = c.get_param();
    }
    let p = p.clamp(0.0, 1.0);
    if (p - c.get_param()).abs() > 1e-9 {
        e().controls.set_param(c, p);
    }
    let painter = ui.painter();
    let changed = (c.get() - c.default).abs() > 1e-6;
    // rekordbox's knob: a wide grey ring round a black centre.
    let ring = Color32::from_gray(if resp.hovered() { 0x5a } else { 0x44 });
    painter.circle_filled(center, r, Color32::from_gray(0x10));
    let ring_w = (r * 0.3).max(1.2);
    painter.circle_stroke(center, r - ring_w / 2.0, Stroke::new(ring_w, ring));
    // rekordbox's value arc: blue, from the default (centre or minimum) to the value.
    let p0 = c.behavior.value_to_param(c.default) as f32;
    if (p as f32 - p0).abs() > 0.005 {
        let (a0, a1) = (p0.min(p as f32), p0.max(p as f32));
        let n = ((a1 - a0) * 40.0).ceil().max(2.0) as usize;
        let pts: Vec<Pos2> = (0..=n)
            .map(|k| {
                let t = a0 + (a1 - a0) * k as f32 / n as f32;
                let a = std::f32::consts::PI * (0.75 + 1.5 * t);
                center + Vec2::new(a.cos(), a.sin()) * (r - 1.0)
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new((r * 0.18).max(1.4), theme::ACCENT)));
    }
    // Pointer: from 7 o'clock (0) round to 5 o'clock (1).
    let a = std::f32::consts::PI * (0.75 + 1.5 * p as f32);
    let dir = Vec2::new(a.cos(), a.sin());
    let col = if changed || tip == "TRIM" { Color32::WHITE } else { Color32::from_gray(0x6a) };
    painter.line_segment([center + dir * (r * 0.35), center + dir * (r - 1.0)], Stroke::new((r * 0.2).max(1.4), col));
    if resp.hovered() || resp.dragged() {
        resp.on_hover_text(format!("{tip}: {:.2}", c.get()));
    }
}

/// A vertical fader: up raises the parameter unless `up_raises` is false (the tempo slider, up
/// is slower). `center_mark` draws the zero line.
fn vfader(ui: &mut egui::Ui, r: Rect, c: &Control, up_raises: bool, center_mark: bool) {
    let resp = ui.interact(r, ui.scope_id().with(("vfader", c.id)), Sense::click_and_drag());
    let cap_h = (r.width() * 0.32).clamp(5.0, 10.0);
    let span = (r.height() - cap_h).max(1.0);
    let mut p = c.get_param();
    let sign = if up_raises { -1.0 } else { 1.0 };
    let fine = ui.input(|i| i.modifiers.shift);
    if resp.dragged() {
        p += sign * f64::from(resp.drag_delta().y) / f64::from(span) * if fine { 0.2 } else { 1.0 };
    }
    if resp.hovered() {
        p -= sign * f64::from(ui.input(|i| i.smooth_scroll_delta.y)) / 1200.0;
    }
    if resp.double_clicked() {
        e().controls.reset(c);
        p = c.get_param();
    }
    let p = p.clamp(0.0, 1.0);
    if (p - c.get_param()).abs() > 1e-9 {
        e().controls.set_param(c, p);
    }
    let painter = ui.painter();
    let x = r.center().x;
    let top = r.top() + cap_h / 2.0;
    let line = Color32::from_gray(0x5a);
    painter.line_segment([Pos2::new(x, top), Pos2::new(x, top + span)], Stroke::new(2.0, Color32::from_gray(0x3c)));
    let tick = r.width() * 0.5;
    for y in [top, top + span] {
        painter.line_segment([Pos2::new(x - tick, y), Pos2::new(x + tick, y)], Stroke::new(1.0, line));
    }
    if center_mark || up_raises {
        let y = top + span / 2.0;
        painter.line_segment([Pos2::new(x - tick, y), Pos2::new(x + tick, y)], Stroke::new(1.0, line));
    }
    let frac = if up_raises { 1.0 - p as f32 } else { p as f32 };
    let y = top + span * frac;
    if up_raises {
        // rekordbox fills a channel fader blue below its cap.
        painter.line_segment([Pos2::new(x, y), Pos2::new(x, top + span)], Stroke::new(3.0, theme::ACCENT));
    }
    let cap = Rect::from_center_size(Pos2::new(x, y), Vec2::new(r.width() * 1.1, 3.0));
    painter.rect_filled(cap, 0.5, Color32::from_gray(if resp.dragged() { 0xff } else if resp.hovered() { 0xe0 } else { 0xc8 }));
}

/// A horizontal fader (the crossfader): left to right.
fn hfader(ui: &mut egui::Ui, r: Rect, c: &Control) {
    let resp = ui.interact(r, ui.scope_id().with(("hfader", c.id)), Sense::click_and_drag());
    let cap_w = (r.height() * 0.45).clamp(5.0, 10.0);
    let span = (r.width() - cap_w).max(1.0);
    let mut p = c.get_param();
    if resp.dragged() {
        p += f64::from(resp.drag_delta().x) / f64::from(span);
    }
    if resp.double_clicked() {
        e().controls.reset(c);
        p = c.get_param();
    }
    let p = p.clamp(0.0, 1.0);
    if (p - c.get_param()).abs() > 1e-9 {
        e().controls.set_param(c, p);
    }
    let painter = ui.painter();
    let y = r.center().y;
    let left = r.left() + cap_w / 2.0;
    let line = Color32::from_gray(0x5a);
    painter.line_segment([Pos2::new(left, y), Pos2::new(left + span, y)], Stroke::new(2.0, Color32::from_gray(0x3c)));
    for x in [left, left + span / 2.0, left + span] {
        painter.line_segment([Pos2::new(x, r.top()), Pos2::new(x, r.bottom())], Stroke::new(1.0, line));
    }
    let x = left + span * p as f32;
    let cap = Rect::from_center_size(Pos2::new(x, y), Vec2::new(3.0, r.height() * 1.1));
    painter.rect_filled(cap, 0.5, Color32::from_gray(if resp.dragged() { 0xff } else if resp.hovered() { 0xe0 } else { 0xc8 }));
}

/// A level meter, bottom up: green, then orange, red at the top.
fn meter(p: &egui::Painter, r: Rect, v: f32) {
    p.rect_filled(r, 0.0, Color32::from_gray(0x10));
    let n = 20;
    let seg = r.height() / n as f32;
    let lit = (v.clamp(0.0, 1.0) * n as f32).round() as usize;
    for k in 0..lit {
        let y = r.bottom() - seg * (k + 1) as f32;
        p.rect_filled(Rect::from_min_size(Pos2::new(r.left(), y + 0.5), Vec2::new(r.width(), (seg - 1.0).max(0.5))), 0.0, meter_color(k, n));
    }
}

/// A horizontal level meter, left to right.
fn hmeter(p: &egui::Painter, r: Rect, v: f32) {
    p.rect_filled(r, 0.0, Color32::from_gray(0x3a));
    let n = 24;
    let seg = r.width() / n as f32;
    let lit = (v.clamp(0.0, 1.0) * n as f32).round() as usize;
    for k in 0..lit {
        let x = r.left() + seg * k as f32;
        p.rect_filled(Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new((seg - 0.5).max(0.5), r.height())), 0.0, meter_color(k, n));
    }
}

fn meter_color(k: usize, n: usize) -> Color32 {
    if k >= n - 2 {
        RED
    } else if k >= n - 5 {
        LOOP
    } else {
        theme::PLAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixxx_keyboard_mapping_parses() {
        let keys = parse_keys(DEFAULT_KEYS);
        let find = |g: &str, i: &str| keys.iter().find(|b| b.group == g && b.item == i).cloned();
        let play = find("[Channel1]", "play").unwrap();
        assert_eq!((play.key, play.shift), (egui::Key::D, false));
        let cue2 = find("[Channel2]", "cue_default").unwrap();
        assert_eq!(cue2.key, egui::Key::Semicolon);
        // Shift+! is Shift and the 1 key.
        let tap = find("[Channel1]", "bpm_tap").unwrap();
        assert_eq!((tap.key, tap.shift), (egui::Key::Num1, true));
        let clear = find("[Channel2]", "hotcue_2_clear").unwrap();
        assert_eq!((clear.key, clear.shift), (egui::Key::Comma, true));
        let load = find("[Channel1]", "LoadSelectedTrack").unwrap();
        assert_eq!((load.key, load.shift), (egui::Key::ArrowLeft, true));
        let rec = find("[Recording]", "toggle_recording").unwrap();
        assert!(rec.ctrl);
        assert!(find("[Master]", "crossfader_up").is_some());
        // No key does two things.
        for (i, a) in keys.iter().enumerate() {
            for b in &keys[i + 1..] {
                assert!(!(a.key == b.key && a.shift == b.shift && a.ctrl == b.ctrl && a.alt == b.alt), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn every_mapped_control_exists() {
        // Each mapped control is one the engine has (or a knob action on one), or one the
        // app handles itself.
        let (engine, _core) = rekordcraft_engine::Engine::offline();
        let app = ["LoadSelectedTrack", "LoadSelectedTrackAndPlay", "toggle_recording", "bpm_tap", "loop_in_goto", "loop_out_goto"];
        for b in parse_keys(DEFAULT_KEYS) {
            if app.contains(&b.item.as_str()) {
                continue;
            }
            let base = ["_up_small", "_down_small", "_up", "_down"].iter().find_map(|s| b.item.strip_suffix(s)).unwrap_or(&b.item);
            let known = engine.controls.find(&b.group, &b.item).is_some() || engine.controls.find(&b.group, base).is_some();
            assert!(known, "{} {}", b.group, b.item);
        }
    }
}
