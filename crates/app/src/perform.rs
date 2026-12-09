//! Performance mode: two or four decks with a mixer between them, all drawn from the audio
//! engine's controls (Mixxx's names), so the screen, the keyboard and a DJ controller work the
//! same deck. Hot cues and the cue point a deck sets go back to the library.
//!
//! Export mode keeps its own players: switching modes unloads the other mode's decks and
//! loads this mode's tracks again.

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
/// Pads shown per deck.
const PADS: usize = 8;

const PANEL: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
const BOX: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
const OFF: Color32 = Color32::from_rgb(0x34, 0x34, 0x34);
const LABEL: Color32 = Color32::from_rgb(0xa0, 0xa0, 0xa0);
const SYNC: Color32 = Color32::from_rgb(0x2e, 0x9b, 0xf0);
const LOOP: Color32 = Color32::from_rgb(0xf0, 0x8c, 0x1e);
const RED: Color32 = Color32::from_rgb(0xe0, 0x30, 0x30);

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
    played_s: f64,
    recorded: bool,
    /// Pads show hot cues 1–8 or 9–16.
    bank: u8,
}

impl PerfDeck {
    fn new(n: u8) -> Self {
        PerfDeck { player: Player::deck(n), track: None, cue_point: 0.0, visible_s: 8.0, scrub: None, played_s: 0.0, recorded: false, bank: 0 }
    }

    fn c(&self) -> &'static DeckControls {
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
}

/// The built-in keyboard mapping (see the file's header).
const DEFAULT_KEYS: &str = include_str!("../../../assets/keyboard.cfg");

impl Default for Perf {
    fn default() -> Self {
        let user = rekordcraft_core::library::Library::default_root().join("keyboard.cfg");
        let text = std::fs::read_to_string(user).unwrap_or_else(|_| DEFAULT_KEYS.to_string());
        Perf { decks: (1..=4).map(PerfDeck::new).collect(), focus: 1, keys: parse_keys(&text), held: Vec::new(), recorder: None }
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
        // Loading over a playing deck is refused, as on a CDJ.
        if d.player.is_playing() {
            self.status = format!("Deck {n} is playing");
            return;
        }
        d.player.load(id, path.clone(), ctx);
        d.track = Some(id);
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
                d.player.set_grid(sig, || a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect());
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
    fn selected_track(&self) -> Option<u32> {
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

    /// The Performance panel: enlarged waveforms on top, decks either side of the mixer.
    pub fn perf_panel(&mut self, ui: &mut egui::Ui) {
        self.perf_tick(ui);
        let four = self.perf_four();
        let order: &[u8] = if four { &[1, 2, 3, 4] } else { &[1, 2] };
        let w = ui.available_width();
        let wave_h = if four { 44.0 } else { 74.0 };
        let deck_h = if four { 168.0 } else { 236.0 };
        let rows = if four { 2.0 } else { 1.0 };
        let total = wave_h * order.len() as f32 + deck_h * rows + 2.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, total), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        // Enlarged waveforms, one row per deck.
        for (k, n) in order.iter().enumerate() {
            let r = Rect::from_min_size(rect.min + Vec2::new(0.0, wave_h * k as f32), Vec2::new(w, wave_h - 1.0));
            self.perf_wave(ui, r, *n);
        }
        // Decks and the mixer.
        let top = rect.top() + wave_h * order.len() as f32 + 2.0;
        let mixer_w = if four { 470.0 } else { 300.0 };
        let side = ((w - mixer_w) / 2.0).max(200.0);
        let mixer = Rect::from_min_size(Pos2::new(rect.left() + side, top), Vec2::new(mixer_w, deck_h * rows));
        let place = |n: u8| {
            let left = n % 2 == 1;
            let row = if n >= 3 { 1.0 } else { 0.0 };
            let x = if left { rect.left() } else { mixer.right() };
            Rect::from_min_size(Pos2::new(x, top + deck_h * row), Vec2::new(side, deck_h))
        };
        for &n in order {
            let r = place(n).shrink2(Vec2::new(2.0, 1.0));
            ui.push_id(("perf-deck", n), |ui| self.perf_deck(ui, r, n));
        }
        ui.push_id("perf-mixer", |ui| self.perf_mixer(ui, mixer.shrink2(Vec2::new(0.0, 1.0)), order));
        for d in &self.perf.decks {
            if d.player.is_playing() || d.player.is_loading() {
                ui.ctx().request_repaint();
                break;
            }
        }
    }

    fn perf_wave(&mut self, ui: &mut egui::Ui, r: Rect, n: u8) {
        let i = usize::from(n - 1);
        let label = Rect::from_min_size(r.min, Vec2::new(22.0, r.height()));
        let p = ui.painter();
        p.rect_filled(label, 0.0, if self.perf.focus == n { theme::ACCENT_DARK } else { PANEL });
        p.text(label.center(), egui::Align2::CENTER_CENTER, n.to_string(), theme::bold(13.0), theme::TEXT);
        let area = Rect::from_min_max(Pos2::new(label.right() + 1.0, r.top()), r.max);
        let id = self.perf.decks[i].track;
        let a = id.and_then(|id| self.analysis_for(id));
        let cues = id.and_then(|id| self.lib.track(id)).map(|t| t.cues.clone()).unwrap_or_default();
        let color = self.prefs.wave_color();
        let count = self.prefs.beat_count;
        let d = &mut self.perf.decks[i];
        let pos = d.player.scrub_target().unwrap_or_else(|| d.player.position_s());
        let looping = d.player.looping();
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
            &waveform::GridView { editing: false, marker: None, area: None, count, phrases: false },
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

    /// One deck: title and tempo, overview, transport, pads, loops, tempo slider.
    fn perf_deck(&mut self, ui: &mut egui::Ui, r: Rect, n: u8) {
        let i = usize::from(n - 1);
        let four = self.perf_four();
        let focus = self.perf.focus == n;
        let id = self.perf.decks[i].track;
        let track = id.and_then(|id| self.lib.track(id)).cloned();
        let a = id.and_then(|id| self.analysis_for(id));
        let key = track.as_ref().map(|t| self.key_display(&t.key)).unwrap_or_default();
        let color = self.prefs.wave_color();
        let d = &self.perf.decks[i];
        let c = d.c();
        let loaded = d.player.is_ready();
        let pos = d.player.scrub_target().unwrap_or_else(|| d.player.position_s());
        let dur = d.player.duration_s();
        {
            let p = ui.painter();
            p.rect_filled(r, 3.0, PANEL);
            if focus {
                p.rect_stroke(r, 3.0, Stroke::new(1.0, theme::ACCENT_DARK), egui::StrokeKind::Inside);
            }
        }
        // Clicking anywhere on the deck makes it the one to load into.
        let bg = ui.interact(r, ui.scope_id().with("bg"), Sense::click());
        if bg.clicked() {
            self.perf.focus = n;
        }
        // Tracks dropped on the deck load into it (after drawing).
        let mut dropped = None;
        if egui::DragAndDrop::has_payload_of_type::<crate::DragTracks>(ui.ctx()) && ui.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p))) {
            ui.painter().rect_stroke(r.shrink(1.0), 3.0, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(id) = egui::DragAndDrop::take_payload::<crate::DragTracks>(ui.ctx()).and_then(|p| p.0.first().copied()) {
                    self.perf.focus = n;
                    dropped = Some(id);
                }
            }
        }

        let pad = 6.0;
        let inner = r.shrink(pad);
        let header_h = if four { 30.0 } else { 38.0 };
        let ov_h = if four { 22.0 } else { 30.0 };
        // ---- header
        {
            let p = ui.painter();
            let badge = Rect::from_min_size(inner.min, Vec2::splat(if four { 22.0 } else { 26.0 }));
            p.rect_filled(badge, 3.0, if focus { theme::ACCENT } else { OFF });
            p.text(badge.center(), egui::Align2::CENTER_CENTER, n.to_string(), theme::bold(13.0), Color32::WHITE);
            let tx = badge.right() + 7.0;
            let right_w = 150.0;
            let title_clip = Rect::from_min_max(Pos2::new(tx, inner.top()), Pos2::new(inner.right() - right_w, inner.top() + header_h));
            let tp = ui.painter_at(title_clip);
            match &track {
                Some(t) => {
                    tp.text(Pos2::new(tx, inner.top() + 1.0), egui::Align2::LEFT_TOP, &t.title, theme::bold(if four { 12.0 } else { 13.5 }), theme::TEXT);
                    tp.text(Pos2::new(tx, inner.top() + if four { 16.0 } else { 19.0 }), egui::Align2::LEFT_TOP, &t.artist, egui::FontId::proportional(11.0), LABEL);
                }
                None => {
                    tp.text(Pos2::new(tx, inner.top() + 4.0), egui::Align2::LEFT_TOP, if d.player.is_loading() { "Loading…" } else { "Drop a track here" }, egui::FontId::proportional(12.0), LABEL);
                }
            }
            // Tempo and time on the right.
            let x = inner.right();
            let bpm = c.bpm.get();
            let bpm_text = if loaded && bpm > 0.0 { format!("{bpm:.1}") } else { "--.-".into() };
            p.text(Pos2::new(x, inner.top() - 1.0), egui::Align2::RIGHT_TOP, bpm_text, theme::bold(if four { 16.0 } else { 20.0 }), theme::TEXT);
            let pct = (c.rate_ratio.get() - 1.0) * 100.0;
            let leader = c.p.sync_mode.get() >= 2.0;
            let sub = format!("{}{:+.2}%  {}", if leader { "LEADER  " } else { "" }, pct, key);
            p.text(Pos2::new(x, inner.top() + if four { 17.0 } else { 22.0 }), egui::Align2::RIGHT_TOP, sub, egui::FontId::proportional(10.5), LABEL);
            let left = (dur - pos).max(0.0);
            let t = format!("{}  -{}", clock(pos), clock(left));
            let warn = loaded && left < 30.0 && dur > 0.0;
            p.text(Pos2::new(x - 78.0, inner.top() - 1.0), egui::Align2::RIGHT_TOP, t, egui::FontId::monospace(11.0), if warn { RED } else { theme::TEXT });
        }
        // ---- overview
        let ov = Rect::from_min_size(Pos2::new(inner.left(), inner.top() + header_h), Vec2::new(inner.width(), ov_h));
        {
            let cues = track.as_ref().map(|t| t.cues.clone()).unwrap_or_default();
            let looping = d.player.looping();
            let wave = d.player.wave.clone().filter(|_| d.player.track_id == id);
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(ov));
            if let Some(t) = waveform::overview(&mut cu, ov.size(), a.as_deref(), pos, &cues, looping, color, wave.as_deref()) {
                // Seeking a playing deck by hand is a jump, as on a CDJ's touch strip.
                d.player.seek(t);
            }
        }
        // ---- controls
        let ctl = Rect::from_min_max(Pos2::new(inner.left(), ov.bottom() + 6.0), inner.max);
        let slider_w = 26.0;
        let left_w = if four { 54.0 } else { 64.0 };
        let mid = Rect::from_min_max(Pos2::new(ctl.left() + left_w + 6.0, ctl.top()), Pos2::new(ctl.right() - slider_w - 8.0, ctl.bottom()));
        let row_h = ((ctl.height() - 8.0) / 3.0).min(30.0);
        let row = |k: usize| Rect::from_min_size(Pos2::new(mid.left(), mid.top() + (row_h + 4.0) * k as f32), Vec2::new(mid.width(), row_h));
        // CUE and PLAY.
        let bh = ((ctl.height() - 6.0) / 2.0).min(left_w);
        let cue_r = Rect::from_min_size(ctl.min, Vec2::new(left_w, bh));
        let play_r = Rect::from_min_size(Pos2::new(ctl.left(), ctl.top() + bh + 6.0), Vec2::new(left_w, bh));
        let playing = c.play.get_bool();
        let cue_lit = loaded && !playing && (c.cue_point.get() / 2.0 - pos * c.track_samplerate.get().max(1.0)).abs() < 64.0;
        hold(ui, cue_r, &c.cue_default, "CUE", cue_lit, theme::CUE, 14.0);
        hold_toggle(ui, play_r, &c.play, "", playing, theme::PLAY, 14.0);
        play_pause_icon(ui.painter(), play_r, if playing { Color32::BLACK } else { theme::PLAY });
        // Row 1: sync, leader, key lock, slip, quantize, rate range.
        let r1 = row(0);
        let labels: [(&str, &Arc<Control>, Color32); 5] = [
            ("SYNC", &c.p.sync_enabled, SYNC),
            ("LEADER", &c.p.sync_leader, SYNC),
            ("KEY", &c.keylock, SYNC),
            ("SLIP", &c.p.slip_enabled, LOOP),
            ("Q", &c.quantize, RED),
        ];
        let bw = (r1.width() - 4.0 * 5.0) / 6.0;
        for (k, (label, ctrl, col)) in labels.iter().enumerate() {
            let b = Rect::from_min_size(Pos2::new(r1.left() + (bw + 4.0) * k as f32, r1.top()), Vec2::new(bw, r1.height()));
            let lit = ctrl.get() != 0.0;
            let resp = button(ui, b, ui.scope_id().with(*label), label, lit, *col, 10.0);
            if resp.clicked() {
                if *label == "LEADER" {
                    e().set(ctrl, if ctrl.get() >= 2.0 { 0.0 } else { 1.0 });
                } else {
                    press(ctrl, true);
                }
            }
        }
        {
            // Tempo range: ±6, 10, 16 %, WIDE (100 %).
            let b = Rect::from_min_size(Pos2::new(r1.left() + (bw + 4.0) * 5.0, r1.top()), Vec2::new(bw, r1.height()));
            let range = c.rate_range.get();
            let label = if range >= 0.99 { "WIDE".to_string() } else { format!("±{:.0}", range * 100.0) };
            if button(ui, b, ui.scope_id().with("range"), &label, false, SYNC, 10.0).clicked() {
                const RANGES: [f64; 4] = [0.06, 0.10, 0.16, 1.0];
                let k = RANGES.iter().position(|x| (x - range).abs() < 1e-3).map(|k| (k + 1) % RANGES.len()).unwrap_or(0);
                e().set(&c.rate_range, RANGES[k]);
            }
        }
        // Row 2: hot cue pads (Shift-click or right-click clears; the arrow flips the bank).
        let r2 = row(1);
        let bank_w = 16.0;
        let pw = (r2.width() - bank_w - 4.0 * PADS as f32) / PADS as f32;
        let shift = ui.input(|i| i.modifiers.shift);
        let bank = usize::from(self.perf.decks[i].bank);
        for k in 0..PADS {
            let h = &c.p.hotcues[bank * PADS + k];
            let num = (bank * PADS + k + 1) as u32;
            let b = Rect::from_min_size(Pos2::new(r2.left() + (pw + 4.0) * k as f32, r2.top()), Vec2::new(pw, r2.height()));
            let set = h.enabled.get() > 0.0;
            let col = if h.kind.get() == 4.0 { LOOP } else { waveform::hot_cue_color(num) };
            let pid = ui.scope_id().with(("pad", k));
            let resp = ui.interact(b, pid, Sense::click_and_drag());
            if (resp.clicked() && shift) || resp.secondary_clicked() {
                press(&h.clear, true);
                press(&h.clear, false);
            } else if !shift {
                held(ui, &resp, pid, &h.activate);
            }
            let fill = if set { col.gamma_multiply(if h.enabled.get() >= 2.0 { 1.0 } else { 0.75 }) } else { OFF };
            let p = ui.painter();
            p.rect_filled(b, 3.0, fill);
            let letter = waveform::hot_cue_letter(num);
            p.text(b.center(), egui::Align2::CENTER_CENTER, letter.to_string(), theme::bold(11.0), if set { Color32::BLACK } else { LABEL });
        }
        {
            let b = Rect::from_min_size(Pos2::new(r2.right() - bank_w, r2.top()), Vec2::new(bank_w, r2.height()));
            if button(ui, b, ui.scope_id().with("bank"), if bank == 0 { "›" } else { "‹" }, false, SYNC, 12.0).on_hover_text("Hot cues A–H / I–P").clicked() {
                self.perf.decks[i].bank ^= 1;
            }
        }
        // Row 3: loop in / out / reloop, auto loop with its size, beat jump.
        let r3 = row(2);
        let looping = c.loop_enabled.get_bool();
        let size = c.beatloop_size.get();
        let jump = c.beatjump_size.get();
        let items: [(&str, f32); 10] = [("IN", 1.0), ("OUT", 1.0), (if looping { "EXIT" } else { "RELOOP" }, 1.4), ("½", 0.7), ("", 1.1), ("×2", 0.7), ("LOOP", 1.1), ("◀", 0.7), ("", 0.9), ("▶", 0.7)];
        let units: f32 = items.iter().map(|x| x.1).sum();
        let gap = 3.0;
        let unit = (r3.width() - gap * (items.len() as f32 - 1.0)) / units;
        let mut x = r3.left();
        for (k, (label, wgt)) in items.iter().enumerate() {
            let b = Rect::from_min_size(Pos2::new(x, r3.top()), Vec2::new(unit * wgt, r3.height()));
            x += unit * wgt + gap;
            let id = ui.scope_id().with(("loop", k));
            match k {
                0 => hold(ui, b, &c.loop_in, label, false, LOOP, 10.0),
                1 => hold(ui, b, &c.loop_out, label, false, LOOP, 10.0),
                2 => hold(ui, b, &c.reloop_toggle, label, looping, LOOP, 10.0),
                3 => hold(ui, b, &c.loop_halve, label, false, LOOP, 12.0),
                4 => {
                    ui.painter().rect_filled(b, 3.0, BOX);
                    ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, beats_label(size), theme::bold(12.0), if looping { LOOP } else { theme::TEXT });
                }
                5 => hold(ui, b, &c.loop_double, label, false, LOOP, 11.0),
                6 => {
                    // Auto loop: toggles a loop of the shown size.
                    let lit = looping && (c.loop_end.get() - c.loop_start.get()) > 0.0;
                    if button(ui, b, id, label, lit, LOOP, 10.0).clicked() {
                        press(&c.beatloop_toggle, true);
                        press(&c.beatloop_toggle, false);
                    }
                }
                7 => hold(ui, b, &c.beatjump_backward, label, false, SYNC, 11.0),
                8 => {
                    // The jump size: click for the next size, Shift-click for the previous.
                    let resp = button(ui, b, id, &beats_label(jump), false, SYNC, 11.0);
                    if resp.clicked() {
                        let k = BEAT_SIZES.iter().position(|s| (*s - jump).abs() < 1e-9).unwrap_or(5);
                        let k = if shift { k.saturating_sub(1) } else { (k + 1).min(BEAT_SIZES.len() - 1) };
                        e().set(&c.beatjump_size, BEAT_SIZES[k]);
                    }
                }
                _ => hold(ui, b, &c.beatjump_forward, label, false, SYNC, 11.0),
            }
        }
        // Tempo slider: CDJ-style, up is slower; double-click resets.
        let sl = Rect::from_min_size(Pos2::new(ctl.right() - slider_w, ctl.top()), Vec2::new(slider_w, ctl.height()));
        vfader(ui, sl, &c.rate, false, true);
        if let Some(id) = dropped {
            self.perf_load(n, id);
        }
    }

    /// The mixer: per channel trim, three-band EQ, filter, CUE and fader; crossfader,
    /// headphones and recording below.
    fn perf_mixer(&mut self, ui: &mut egui::Ui, r: Rect, order: &[u8]) {
        let p = ui.painter();
        p.rect_filled(r, 3.0, Color32::from_rgb(0x12, 0x12, 0x12));
        let four = order.len() == 4;
        // Channels in the mixer's order (as on a 4-channel mixer: 3 1 2 4).
        let strips: &[u8] = if four { &[3, 1, 2, 4] } else { &[1, 2] };
        let master_w = 96.0;
        let bottom_h = 40.0;
        let strip_w = (r.width() - master_w) / strips.len() as f32;
        let body = Rect::from_min_max(r.min, Pos2::new(r.right(), r.bottom() - bottom_h));
        for (k, &n) in strips.iter().enumerate() {
            let s = Rect::from_min_size(Pos2::new(r.left() + strip_w * k as f32, r.top()), Vec2::new(strip_w, body.height()));
            ui.push_id(("strip", n), |ui| channel_strip(ui, s, n, four));
        }
        // Master column: headphones mix and level, recording.
        let m = &e().master;
        let mc = Rect::from_min_max(Pos2::new(r.right() - master_w, r.top()), Pos2::new(r.right(), body.bottom()));
        ui.painter().line_segment([Pos2::new(mc.left(), mc.top() + 6.0), Pos2::new(mc.left(), mc.bottom() - 6.0)], Stroke::new(1.0, OFF));
        let kr = if four { 13.0 } else { 12.0 };
        let step = (mc.height() - 30.0) / 4.0;
        let cx = mc.center().x;
        knob(ui, Pos2::new(mc.right() - 22.0, mc.top() + 22.0), kr, &m.gain, true, "MASTER");
        knob(ui, Pos2::new(mc.right() - 22.0, mc.top() + 22.0 + step), kr, &m.head_mix, true, "CUE/MST");
        knob(ui, Pos2::new(mc.right() - 22.0, mc.top() + 22.0 + step * 2.0), kr, &m.head_gain, true, "PHONES");
        // Master level meter.
        let vu = Rect::from_center_size(Pos2::new(cx, mc.top() + 22.0 + step * 3.0 - 8.0), Vec2::new(14.0, step - 10.0));
        meter(ui.painter(), Rect::from_min_size(vu.min, Vec2::new(6.0, vu.height())), m.vu_meter_left.get() as f32);
        meter(ui.painter(), Rect::from_min_size(vu.min + Vec2::new(8.0, 0.0), Vec2::new(6.0, vu.height())), m.vu_meter_right.get() as f32);
        let rec = Rect::from_center_size(Pos2::new(cx, mc.bottom() - 14.0), Vec2::new(master_w - 14.0, 20.0));
        let recording = self.perf.recorder.is_some();
        let label = match &self.perf.recorder {
            Some(r) => format!("● {}", clock(r.started.elapsed().as_secs_f64())),
            None => "● REC".into(),
        };
        if button(ui, rec, ui.scope_id().with("rec"), &label, recording, RED, 10.0).on_hover_text("Record the mix to a WAV file in Music/rekordcraft/Recordings").clicked() {
            self.toggle_recording();
        }
        if recording {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        // Crossfader.
        let xf = Rect::from_center_size(Pos2::new(r.left() + (r.width() - master_w) / 2.0, r.bottom() - bottom_h / 2.0), Vec2::new(((r.width() - master_w) * 0.6).max(120.0), 22.0));
        hfader(ui, xf, &m.crossfader);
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

    /// The top bar's layout switch in Performance mode: 2 or 4 decks.
    pub fn perf_layout_menu(&mut self, ui: &mut egui::Ui) {
        let label = if self.perf_four() { "4 DECK" } else { "2 DECK" };
        let b = egui::Button::new(egui::RichText::new(format!("{label} ▾")).font(theme::bold(10.5)).color(theme::TEXT)).frame(false);
        let mut pick = None;
        egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| {
            ui.set_min_width(120.0);
            theme::rb_menu_style(ui);
            for (four, label) in [(false, "2 DECK"), (true, "4 DECK")] {
                if theme::menu_tick(ui, four == self.perf_four(), true, label) {
                    pick = Some(four);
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

/// One mixer channel: trim, high, mid, low, filter knobs; CUE; VU and fader; crossfader side.
fn channel_strip(ui: &mut egui::Ui, s: Rect, n: u8, four: bool) {
    let c = e().deck(rekordcraft_engine::Channel::Deck(n));
    let p = ui.painter();
    p.text(Pos2::new(s.center().x, s.top() + 4.0), egui::Align2::CENTER_TOP, n.to_string(), theme::bold(11.0), LABEL);
    let knobs_w = s.width() * 0.56;
    let kx = s.left() + knobs_w - 16.0;
    let kr = if four { 11.0 } else { 10.5 };
    let top = s.top() + 30.0;
    let step = ((s.height() - 40.0) / 5.0).max(26.0);
    let controls: [(&Arc<Control>, &str); 5] = [(&c.pregain, "TRIM"), (&c.eq[2], "HI"), (&c.eq[1], "MID"), (&c.eq[0], "LOW"), (&c.filter, "FILTER")];
    for (k, (ctrl, label)) in controls.iter().enumerate() {
        knob(ui, Pos2::new(kx, top + step * k as f32), kr, ctrl, true, label);
    }
    // Right half: CUE, crossfader side, VU and fader.
    let rx = s.left() + knobs_w;
    let rw = s.width() - knobs_w - 6.0;
    let cue = Rect::from_min_size(Pos2::new(rx, s.top() + 20.0), Vec2::new(rw, 18.0));
    if button(ui, cue, ui.scope_id().with("pfl"), "CUE", c.pfl.get_bool(), theme::CUE, 10.0).clicked() {
        press(&c.pfl, true);
    }
    let side = Rect::from_min_size(Pos2::new(rx, cue.bottom() + 4.0), Vec2::new(rw, 16.0));
    let o = c.orientation.get().round() as u8;
    let label = ["A", "THRU", "B"][usize::from(o.min(2))];
    if button(ui, side, ui.scope_id().with("xf"), label, o != 1, OFF, 9.0).on_hover_text("Crossfader side").clicked() {
        press(&c.orientation, true);
    }
    let fader = Rect::from_min_max(Pos2::new(rx + 10.0, side.bottom() + 8.0), Pos2::new(rx + rw, s.bottom() - 4.0));
    let vu = Rect::from_min_max(Pos2::new(rx, fader.top()), Pos2::new(rx + 6.0, fader.bottom()));
    meter(ui.painter(), vu, c.vu_meter.get() as f32);
    vfader(ui, fader, &c.volume, true, false);
}

/// Seconds as m:ss.
fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// 0.25 → "1/4", 4 → "4".
fn beats_label(b: f64) -> String {
    if b >= 1.0 {
        format!("{}", b.round() as i64)
    } else {
        format!("1/{}", (1.0 / b).round() as i64)
    }
}

/// A flat button; returns its response (click, press and hold).
fn button(ui: &mut egui::Ui, r: Rect, id: egui::Id, label: &str, lit: bool, color: Color32, size: f32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let down = resp.is_pointer_button_down_on();
    let fill = if lit {
        color
    } else if down {
        Color32::from_gray(0x48)
    } else if resp.hovered() {
        Color32::from_gray(0x3c)
    } else {
        OFF
    };
    let p = ui.painter();
    p.rect_filled(r, 3.0, fill);
    let text = if lit && color != OFF { Color32::BLACK } else { theme::TEXT };
    p.text(r.center(), egui::Align2::CENTER_CENTER, label, theme::bold(size), text);
    resp
}

/// Press and release a control with the pointer (cue, hot cue, loop in…).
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
    let resp = button(ui, r, id, label, lit, color, size);
    held(ui, &resp, id, c);
}

/// A toggle drawn as a held button (PLAY).
fn hold_toggle(ui: &mut egui::Ui, r: Rect, c: &Control, label: &str, lit: bool, color: Color32, size: f32) {
    let resp = button(ui, r, ui.scope_id().with(("toggle", c.id)), label, lit, color, size);
    if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.any_pressed()) {
        e().set(c, if c.get_bool() { 0.0 } else { 1.0 });
    }
}

/// A knob on a control's 0..1 parameter: drag up or down (Shift: finer), scroll, double-click
/// resets. `bipolar` fills from the centre.
fn knob(ui: &mut egui::Ui, center: Pos2, r: f32, c: &Control, bipolar: bool, label: &str) {
    let rect = Rect::from_center_size(center, Vec2::splat(r * 2.0 + 6.0));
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
    let start = std::f32::consts::PI * (2.0 / 3.0);
    let sweep = std::f32::consts::PI * (5.0 / 3.0);
    let arc = |from: f32, to: f32, color: Color32, w: f32| {
        let n = 24;
        let pts: Vec<Pos2> = (0..=n).map(|i| {
            let a = from + (to - from) * i as f32 / n as f32;
            center + Vec2::new(a.cos(), a.sin()) * r
        }).collect();
        painter.add(egui::Shape::line(pts, Stroke::new(w, color)));
    };
    painter.circle_filled(center, r - 2.0, Color32::from_gray(0x2c));
    arc(start, start + sweep, Color32::from_gray(0x3c), 2.5);
    let at = start + sweep * p as f32;
    let from = if bipolar { start + sweep * 0.5 } else { start };
    if (at - from).abs() > 0.01 {
        arc(from.min(at), from.max(at), SYNC, 2.5);
    }
    painter.line_segment([center + Vec2::new(at.cos(), at.sin()) * (r * 0.3), center + Vec2::new(at.cos(), at.sin()) * (r - 1.0)], Stroke::new(2.0, Color32::WHITE));
    painter.text(Pos2::new(center.x - r - 4.0, center.y), egui::Align2::RIGHT_CENTER, label, egui::FontId::proportional(8.5), LABEL);
    if resp.hovered() || resp.dragged() {
        resp.on_hover_text(format!("{label}: {:.2}", c.get()));
    }
}

/// A vertical fader: up raises the parameter unless `inverted` (the tempo slider, up is
/// slower). `center_mark` draws the zero line.
fn vfader(ui: &mut egui::Ui, r: Rect, c: &Control, up_raises: bool, center_mark: bool) {
    let resp = ui.interact(r, ui.scope_id().with(("vfader", c.id)), Sense::click_and_drag());
    let span = (r.height() - 14.0).max(1.0);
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
    let groove = Rect::from_center_size(r.center(), Vec2::new(4.0, span));
    painter.rect_filled(groove, 2.0, Color32::from_gray(0x08));
    if center_mark {
        painter.line_segment([Pos2::new(r.left() + 2.0, r.center().y), Pos2::new(r.right() - 2.0, r.center().y)], Stroke::new(1.0, Color32::from_gray(0x60)));
    }
    let frac = if up_raises { 1.0 - p as f32 } else { p as f32 };
    let y = groove.top() + span * frac;
    let cap = Rect::from_center_size(Pos2::new(r.center().x, y), Vec2::new(r.width() - 2.0, 12.0));
    painter.rect_filled(cap, 2.0, Color32::from_gray(if resp.dragged() { 0xd0 } else { 0xb0 }));
    painter.line_segment([Pos2::new(cap.left() + 2.0, y), Pos2::new(cap.right() - 2.0, y)], Stroke::new(1.0, Color32::BLACK));
}

/// A horizontal fader (the crossfader): left to right.
fn hfader(ui: &mut egui::Ui, r: Rect, c: &Control) {
    let resp = ui.interact(r, ui.scope_id().with(("hfader", c.id)), Sense::click_and_drag());
    let span = (r.width() - 16.0).max(1.0);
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
    let groove = Rect::from_center_size(r.center(), Vec2::new(span, 4.0));
    painter.rect_filled(groove, 2.0, Color32::from_gray(0x08));
    painter.line_segment([Pos2::new(r.center().x, r.top() + 2.0), Pos2::new(r.center().x, r.bottom() - 2.0)], Stroke::new(1.0, Color32::from_gray(0x50)));
    let x = groove.left() + span * p as f32;
    let cap = Rect::from_center_size(Pos2::new(x, r.center().y), Vec2::new(14.0, r.height() - 2.0));
    painter.rect_filled(cap, 2.0, Color32::from_gray(if resp.dragged() { 0xd0 } else { 0xb0 }));
    painter.line_segment([Pos2::new(x, cap.top() + 2.0), Pos2::new(x, cap.bottom() - 2.0)], Stroke::new(1.0, Color32::BLACK));
}

/// ▶ and ❚❚ side by side.
fn play_pause_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let o = r.center();
    let h = (r.height() * 0.22).min(10.0);
    p.add(egui::Shape::convex_polygon(vec![o + Vec2::new(-h * 1.6, -h), o + Vec2::new(-h * 0.1, 0.0), o + Vec2::new(-h * 1.6, h)], c, Stroke::NONE));
    for x in [h * 0.5, h * 1.25] {
        p.rect_filled(Rect::from_min_size(o + Vec2::new(x, -h), Vec2::new(h * 0.45, h * 2.0)), 0.0, c);
    }
}

/// A level meter, bottom up: green, then orange, red at the top.
fn meter(p: &egui::Painter, r: Rect, v: f32) {
    p.rect_filled(r, 1.0, Color32::from_gray(0x08));
    let n = 16;
    let seg = r.height() / n as f32;
    let lit = (v.clamp(0.0, 1.0) * n as f32).round() as usize;
    for k in 0..lit {
        let y = r.bottom() - seg * (k + 1) as f32;
        let col = if k >= n - 2 {
            RED
        } else if k >= n - 5 {
            LOOP
        } else {
            theme::PLAY
        };
        p.rect_filled(Rect::from_min_size(Pos2::new(r.left(), y + 1.0), Vec2::new(r.width(), seg - 1.5)), 0.0, col);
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
