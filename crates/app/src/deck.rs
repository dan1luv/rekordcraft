//! The deck at the top: track info, waveforms, transport, hot cues, memory cues, loops, grid.

use crate::waveform::{self, hot_cue_letter, DetailInput};
use crate::cue_menu::CueEdit;
use crate::{format_bpm, theme, App};
use eframe::egui::{self, Color32, RichText, Vec2};
use rekordcraft_core::analysis::{self as an, Analysis, Beat, GridSection};
use rekordcraft_core::anlz::Cue;
use rekordcraft_core::phrase::{Kind, Mood, Phrase, Phrases};
use std::sync::Arc;

pub mod keys;
pub(crate) mod dual;
mod two;
pub use two::deck_letter;
use two::CueListStyle;

/// What the lower deck row shows, like rekordbox's CUE/LOOP and GRID tabs.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum DeckMode {
    #[default]
    CueLoop,
    Grid,
}

/// A button being held down on the deck.
#[derive(Clone, Copy, PartialEq)]
pub enum Hold {
    /// CUE held at the cue point: plays while held, returns to the cue point on release
    /// unless PLAY was pressed meanwhile (`resume`).
    Cue { resume: bool },
    /// A hot cue held while paused: same preview behaviour, from the hot cue.
    HotCue { start: f64, resume: bool },
}

pub struct Deck {
    pub track_id: Option<u32>,
    /// Main cue point (seconds).
    pub cue_point: f64,
    /// Seconds visible in the detail waveform.
    pub visible_s: f32,
    pub quantize: bool,
    /// Loop length in beats for the LOOP button.
    pub loop_beats: f32,
    pub hold: Option<Hold>,
    /// Scrubbing the detail waveform; holds whether playback was running before.
    pub scrub: Option<bool>,
    /// Seconds played since loading, for the history.
    pub played_s: f64,
    pub recorded: bool,
    pub mode: DeckMode,
    pub metronome: bool,
    /// "Grid from here": grid edits apply from this beat (seconds) on.
    pub grid_marker: Option<f64>,
    /// TAP times (seconds of UI time).
    pub taps: Vec<f64>,
    /// Grid undo/redo for the loaded track.
    pub undo: Vec<Vec<Beat>>,
    pub redo: Vec<Vec<Beat>>,
    /// Shift-dragging the grid on the waveform (in memory until released).
    pub grid_drag: bool,
    /// What the metronome was last set up from.
    pub(crate) metro_sig: Option<(u32, usize, u64)>,
    /// Beat jump size in beats.
    pub jump_beats: f32,
    /// Playhead at the previous frame, to see playback cross the active loop's start.
    last_pos: f64,
    /// Loop mode: manual (IN/OUT) instead of auto beat loop.
    pub loop_manual: bool,
    /// Manual loop: IN point set, waiting for OUT.
    pub loop_in: Option<f64>,
    pub side_tab: SideTab,
    /// Playback speed set by the tempo controls (1 = the track's own BPM).
    pub tempo: f64,
    /// The BPM being typed in (a double-click on the BPM field opens it).
    pub bpm_edit: Option<String>,
    /// Pitch bend while a bend button is held (1 = none).
    pub bend: f64,
    /// BEAT SYNC: follow the tempo of the MASTER deck.
    pub sync: bool,
    /// MASTER: the deck the other one syncs to.
    pub tempo_master: bool,
    /// MT (master tempo) toggle.
    pub master_tempo: bool,
    /// The track loaded before this one (Undo Track Load).
    pub previous: Option<u32>,
    /// The last loop left, for Reloop.
    pub last_loop: Option<(f64, f64)>,
    /// `hold` comes from a key (CUE, hot cue): it ends when the key is let go, not the mouse.
    pub key_hold: bool,
    /// A cue of a hot cue bank list to play from as soon as its track is loaded.
    pub call: Option<Cue>,
    /// DUAL PLAYER: the track and auto gain (dB) the volume was last set from.
    gain_set: Option<(u32, f32)>,
    /// DUAL PLAYER: A-GAIN is being turned; saved when it is let go.
    gain_unsaved: bool,
    /// DUAL PLAYER: the track whose auto gain is being measured (or could not be).
    gain_asked: Option<u32>,
    /// DUAL PLAYER: KEY SYNC (one switch: the same on both players).
    key_sync: bool,
}

/// Tabs of the panel right of the deck.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum SideTab {
    #[default]
    Memory,
    HotCue,
    Info,
}

impl Default for Deck {
    fn default() -> Self {
        Deck {
            track_id: None,
            cue_point: 0.0,
            visible_s: 8.0,
            quantize: true,
            loop_beats: 4.0,
            last_pos: 0.0,
            hold: None,
            scrub: None,
            played_s: 0.0,
            recorded: false,
            mode: DeckMode::CueLoop,
            metronome: false,
            grid_marker: None,
            taps: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            grid_drag: false,
            metro_sig: None,
            jump_beats: 128.0,
            loop_manual: false,
            loop_in: None,
            side_tab: SideTab::Memory,
            tempo: 1.0,
            bpm_edit: None,
            bend: 1.0,
            sync: false,
            tempo_master: false,
            master_tempo: false,
            previous: None,
            last_loop: None,
            key_hold: false,
            call: None,
            gain_set: None,
            gain_unsaved: false,
            gain_asked: None,
            key_sync: false,
        }
    }
}

/// The player layouts of rekordbox's layout menu.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
pub enum PlayerLayout {
    #[default]
    One,
    Two,
    Dual,
    Simple,
    FullBrowser,
}

impl PlayerLayout {
    /// Both players are on screen (2 PLAYER, DUAL PLAYER).
    pub fn two(self) -> bool {
        matches!(self, PlayerLayout::Two | PlayerLayout::Dual)
    }

    fn label(self) -> &'static str {
        match self {
            PlayerLayout::One => "1 PLAYER",
            PlayerLayout::Two => "2 PLAYER",
            PlayerLayout::Dual => "DUAL PLAYER",
            PlayerLayout::Simple => "SIMPLE PLAYER",
            PlayerLayout::FullBrowser => "FULL BROWSER",
        }
    }
}

/// The small picture of a layout: decks as boxes with their waveform bar.
fn layout_icon(p: &egui::Painter, c: egui::Pos2, l: PlayerLayout, color: Color32) {
    let st = egui::Stroke::new(1.5, color);
    let boxed = |r: egui::Rect, bar: bool| {
        p.rect_stroke(r, 0.0, st, egui::StrokeKind::Middle);
        if bar {
            let b = egui::Rect::from_min_size(r.min + Vec2::new(4.0, r.height() / 2.0 - 1.5), Vec2::new(5.0, 3.0));
            p.rect_filled(b, 0.0, color);
        }
    };
    match l {
        PlayerLayout::One => boxed(egui::Rect::from_center_size(c, Vec2::new(18.0, 10.0)), true),
        PlayerLayout::Two => {
            boxed(egui::Rect::from_center_size(c - Vec2::new(0.0, 4.0), Vec2::new(18.0, 7.0)), true);
            boxed(egui::Rect::from_center_size(c + Vec2::new(0.0, 4.5), Vec2::new(18.0, 7.0)), true);
        }
        // Two players, one half over the other.
        PlayerLayout::Dual => {
            let back = egui::Rect::from_min_size(c + Vec2::new(-9.0, -6.5), Vec2::new(13.0, 9.0));
            let front = egui::Rect::from_min_size(c + Vec2::new(-4.0, -2.5), Vec2::new(13.0, 9.0));
            p.line(vec![egui::pos2(front.left(), back.bottom()), back.left_bottom(), back.left_top(), back.right_top(), egui::pos2(back.right(), front.top())], st);
            boxed(front, false);
        }
        PlayerLayout::Simple => boxed(egui::Rect::from_center_size(c, Vec2::new(18.0, 8.0)), false),
        PlayerLayout::FullBrowser => {
            let r = egui::Rect::from_center_size(c, Vec2::new(18.0, 13.0));
            boxed(r, false);
            p.line_segment([egui::pos2(r.left(), r.top() + 3.5), egui::pos2(r.right(), r.top() + 3.5)], st);
        }
    }
}

/// rekordbox's player layout button (the current layout's picture and ▾) and its menu.
/// Returns the layout picked.
pub fn player_layout_menu(ui: &mut egui::Ui, current: PlayerLayout) -> Option<PlayerLayout> {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(46.0, 20.0), egui::Sense::click());
    let c = if resp.hovered() { Color32::WHITE } else { theme::TEXT };
    layout_icon(ui.painter(), egui::pos2(rect.left() + 12.0, rect.center().y), current, c);
    // A thin ⌄ chevron, as rekordbox draws it.
    let o = egui::pos2(rect.right() - 7.0, rect.center().y);
    let st = egui::Stroke::new(1.3, c);
    ui.painter().line_segment([o + Vec2::new(-4.0, -2.0), o + Vec2::new(0.0, 2.0)], st);
    ui.painter().line_segment([o + Vec2::new(0.0, 2.0), o + Vec2::new(4.0, -2.0)], st);
    let mut picked = None;
    egui::Popup::menu(&resp)
        .gap(6.0)
        .frame(egui::Frame::new().fill(Color32::from_gray(0x1e)).stroke(egui::Stroke::new(1.0, Color32::from_gray(0x80))).inner_margin(egui::Margin::symmetric(0, 4)))
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for l in [PlayerLayout::One, PlayerLayout::Two, PlayerLayout::Dual, PlayerLayout::Simple, PlayerLayout::FullBrowser] {
                let (r, row) = ui.allocate_exact_size(Vec2::new(207.0, 26.0), egui::Sense::click());
                let p = ui.painter();
                let selected = l == current;
                // The selected row is lit, as is the one under the pointer.
                if row.hovered() || selected {
                    p.rect_filled(r, 0.0, Color32::from_gray(if row.hovered() { 0x34 } else { 0x2a }));
                }
                let color = if selected { theme::ACCENT } else { Color32::WHITE };
                if selected {
                    // A check mark.
                    let o = egui::pos2(r.left() + 14.0, r.center().y);
                    p.line_segment([o + Vec2::new(-4.0, 0.0), o + Vec2::new(-1.0, 3.5)], egui::Stroke::new(1.6, theme::ACCENT));
                    p.line_segment([o + Vec2::new(-1.0, 3.5), o + Vec2::new(5.0, -4.0)], egui::Stroke::new(1.6, theme::ACCENT));
                }
                layout_icon(p, egui::pos2(r.left() + 53.0, r.center().y), l, color);
                p.text(egui::pos2(r.left() + 74.0, r.center().y), egui::Align2::LEFT_CENTER, l.label(), egui::FontId::proportional(13.0), color);
                if row.clicked() {
                    picked = Some(l);
                    ui.close();
                }
            }
        });
    resp.on_hover_text("Player layout");
    picked.filter(|l| *l != current)
}

/// Seconds of playback in EXPORT after which a track goes into the history. PERFORMANCE has its
/// own setting, `Settings::played_time`.
const HISTORY_AFTER_S: f64 = 60.0;
/// Seconds of playback in EXPORT after which the track list shows a track as played.
const PLAYED_AFTER_S: f64 = 5.0;

/// A deck's time, `mm:ss.t`. rekordbox cuts the tenths off, it does not round them: 74 ms
/// shows as 00:00.0, and 28.989 s as 28.9.
fn fmt_clock(s: f64) -> String {
    // The small share keeps a whole tenth that is stored a hair low, such as 0.29999…, in place.
    let t = (s.max(0.0) * 10.0 + 1e-6) as u64;
    format!("{:02}:{:02}.{}", t / 600, t / 10 % 60, t % 10)
}

/// A tap at `now`: the tempo from the last taps (at least four, less than two seconds apart).
pub(crate) fn tap_tempo(taps: &mut Vec<f64>, now: f64) -> Option<f64> {
    if taps.last().is_some_and(|t| now - t > 2.0) {
        taps.clear();
    }
    taps.push(now);
    if taps.len() > 8 {
        taps.remove(0);
    }
    let n = taps.len();
    let long = now - taps[0];
    (n >= 4 && long > 0.0).then(|| 60.0 * (n - 1) as f64 / long)
}

impl App {
    /// Over the deck's artwork while a track is loaded: an eject button that takes the track
    /// out of the player (while it is paused).
    fn eject_button(&mut self, ui: &mut egui::Ui, art: egui::Rect, v: &View) {
        if v.track.is_none() || !ui.rect_contains_pointer(art) {
            return;
        }
        let resp = ui.interact(art, ui.scope_id().with("eject"), egui::Sense::click());
        let resp = if v.playing { resp.on_hover_text("Pause to eject the track") } else { resp.on_hover_text("Eject the track").on_hover_cursor(egui::CursorIcon::PointingHand) };
        let rad = (art.width() * 0.32).min(16.0);
        crate::theme::art_icon(ui.painter(), art.center(), rad, crate::theme::ArtIcon::Eject, resp.hovered() && !v.playing);
        if resp.clicked() && !v.playing {
            self.eject_deck();
        }
    }

    /// Take the track out of the deck; the deck's own settings (zoom, tempo, Q …) stay.
    pub(crate) fn eject_deck(&mut self) {
        self.player.unload();
        self.deck.previous = self.deck.track_id.take();
        self.deck.call = None;
        self.deck.last_loop = None;
        self.deck.hold = None;
        self.deck.scrub = None;
        self.deck.played_s = 0.0;
        self.deck.recorded = false;
        self.deck.grid_marker = None;
        self.deck.taps.clear();
        self.deck.undo.clear();
        self.deck.redo.clear();
        self.deck.grid_drag = false;
        self.deck.metro_sig = None;
        self.deck.loop_in = None;
        self.deck.cue_point = 0.0;
    }

    /// The decks a track's "Load" menu offers, as rekordbox: Deck 1–2 (or 1–4) in
    /// Performance, Player A and B in 2 PLAYER and DUAL PLAYER, else Player A. `None`: the focused deck.
    pub fn load_targets(&self) -> Vec<(Option<u8>, String)> {
        if self.performance() {
            let last = if self.perf_four() { 4u8 } else { 2 };
            (1..=last).map(|n| (Some(n), format!("Deck {n}"))).collect()
        } else if self.prefs.player_layout.two() {
            [1u8, 2].into_iter().map(|n| (Some(n), format!("Player {}", deck_letter(n)))).collect()
        } else {
            vec![(None, "Player A".to_string())]
        }
    }

    /// Load a collection track into deck `n`, or the focused deck with `None`.
    pub fn load_to(&mut self, n: Option<u8>, id: u32) {
        match n {
            None => self.load_into_deck(id),
            Some(n) if self.performance() => {
                self.perf_load(n, id);
            }
            Some(n) => self.with_deck(n, |s| s.load_into_deck(id)),
        }
    }

    pub fn load_into_deck(&mut self, id: u32) {
        // The keyboard goes back to the players, as in rekordbox: CUE (C) right after a
        // double-click in the list cues the track instead of starting an Alphabet Search.
        self.list_focus = false;
        if self.performance() {
            let n = self.perf.focus;
            self.perf_load(n, id);
            return;
        }
        if self.lib.track(id).is_none() {
            return;
        }
        // Preferences › Advanced › Tag List: a loaded track leaves the Tag List.
        if self.prefs.settings.tag_list_remove_on_load && self.prefs.tag_list.contains(&id) {
            self.prefs.tag_list.retain(|x| *x != id);
            self.save_prefs();
        }
        let Some(t) = self.lib.track(id) else { return };
        let path = t.path.clone();
        let path_for_bands = path.clone();
        self.player.load(id, path, self.ctx.clone());
        if self.deck.track_id != Some(id) {
            self.deck.previous = self.deck.track_id;
        }
        self.deck.track_id = Some(id);
        self.deck.call = None;
        self.deck.last_loop = None;
        self.deck.hold = None;
        self.deck.scrub = None;
        self.deck.played_s = 0.0;
        self.deck.recorded = false;
        self.deck.grid_marker = None;
        self.deck.taps.clear();
        self.deck.undo.clear();
        self.deck.redo.clear();
        self.deck.grid_drag = false;
        self.deck.metro_sig = None;
        self.deck.loop_in = None;
        let a = self.analysis_for(id);
        self.deck.cue_point = self.auto_cue_point(self.deck_in_hand, id, a.as_deref());
        if a.is_none() && !self.lib.track(id).is_some_and(|t| t.analyzed) {
            self.analyze(vec![id]);
        } else if a.as_ref().is_some_and(|a| a.three_band.is_empty() || a.wave < rekordcraft_core::analysis::WAVE) {
            self.jobs.three_band(id, path_for_bands);
        }
    }

    /// Position snapped to the beat grid when quantize is on.
    pub(crate) fn quantized(&mut self, t: f64) -> f64 {
        match (self.deck.quantize, self.deck.track_id.and_then(|id| self.analysis_for(id))) {
            (true, Some(a)) => a.snap_to_beat(t * 1000.0) / 1000.0,
            _ => t,
        }
    }

    fn beat_period(&mut self) -> f64 {
        let bpm = self.deck.track_id.and_then(|id| self.analysis_for(id)).map(|a| a.bpm).unwrap_or(120.0);
        60.0 / f64::from(bpm.max(1.0))
    }

    /// Where the loaded player's cue comments are written.
    fn player_place(&self) -> egui::Id {
        egui::Id::unique(("player-cues", self.deck_in_hand))
    }

    fn deck_cues_mut(&mut self) -> Option<&mut Vec<Cue>> {
        let id = self.deck.track_id?;
        self.lib.track_mut(id).map(|t| &mut t.cues)
    }

    fn set_hot_cue(&mut self, n: u32) {
        let pos = self.quantized(self.player.position_s());
        let looping = self.player.looping();
        if let Some(cues) = self.deck_cues_mut() {
            cues.retain(|c| c.hot_cue != n);
            let mut c = Cue::point(n, (pos * 1000.0).round() as u32);
            if let Some((a, b)) = looping {
                c.time_ms = (a * 1000.0).round() as u32;
                c.loop_end_ms = Some((b * 1000.0).round() as u32);
            }
            cues.push(c);
            cues.sort_by_key(|c| (c.hot_cue == 0, c.hot_cue, c.time_ms));
        }
        self.save();
    }

    fn trigger_cue(&mut self, c: &Cue) {
        let t = f64::from(c.time_ms) / 1000.0;
        self.player.seek(t);
        match c.loop_end_ms {
            Some(e) => self.player.set_loop(Some((t, f64::from(e) / 1000.0))),
            None => self.player.set_loop(None),
        }
    }

    fn add_memory_cue(&mut self) {
        let pos = self.quantized(self.player.position_s());
        let looping = self.player.looping();
        if let Some(cues) = self.deck_cues_mut() {
            let mut c = Cue::point(0, (pos * 1000.0).round() as u32);
            if let Some((a, b)) = looping {
                c.time_ms = (a * 1000.0).round() as u32;
                c.loop_end_ms = Some((b * 1000.0).round() as u32);
            }
            if !cues.iter().any(|x| x.hot_cue == 0 && x.time_ms == c.time_ms) {
                cues.push(c);
                cues.sort_by_key(|c| (c.hot_cue == 0, c.hot_cue, c.time_ms));
            }
        }
        self.save();
    }

    /// PLAY/PAUSE. While CUE or a hot cue is held, PLAY makes playback continue after release.
    pub fn toggle_play(&mut self) {
        match &mut self.deck.hold {
            Some(Hold::Cue { resume }) | Some(Hold::HotCue { resume, .. }) => *resume = true,
            None => {
                let p = self.player.is_playing();
                self.player.set_playing(!p);
            }
        }
    }

    /// CUE pressed (CDJ behaviour).
    fn cue_pressed(&mut self, pos: f64, playing: bool) {
        if playing {
            // Back to the cue point and stop.
            self.player.set_playing(false);
            self.player.seek(self.deck.cue_point);
        } else if (pos - self.deck.cue_point).abs() < 0.03 {
            // At the cue point: play while held.
            self.player.set_playing(true);
            self.deck.hold = Some(Hold::Cue { resume: false });
        } else {
            // Paused elsewhere: this becomes the new cue point.
            self.deck.cue_point = self.quantized(pos);
            self.player.seek(self.deck.cue_point);
        }
    }

    /// A hot cue called, as rekordbox's: on a stopped deck it plays on, or with Gate Cue only
    /// while held (back to the cue when let go); with Smart Cue it becomes the cue point.
    fn hot_cue_pressed(&mut self, c: &Cue, playing: bool) {
        self.trigger_cue(c);
        let start = f64::from(c.time_ms) / 1000.0;
        if self.prefs.settings.smart_cue {
            self.deck.cue_point = start;
        }
        if !playing {
            self.player.set_playing(true);
            if self.prefs.settings.gate_cue {
                self.deck.hold = Some(Hold::HotCue { start, resume: false });
            }
        }
    }

    /// A held CUE / hot cue was let go.
    fn hold_released(&mut self) {
        self.deck.key_hold = false;
        match self.deck.hold.take() {
            Some(Hold::Cue { resume: false }) => {
                self.player.set_playing(false);
                self.player.seek(self.deck.cue_point);
            }
            Some(Hold::HotCue { start, resume: false }) => {
                self.player.set_playing(false);
                self.player.seek(start);
            }
            _ => {}
        }
    }

    pub(crate) fn grid_locked(&self) -> bool {
        self.deck.track_id.and_then(|id| self.lib.track(id)).is_some_and(|t| t.grid_locked)
    }

    /// Apply an edit to the loaded track's beat grid. With `undo` the grid before goes on the
    /// undo stack; with `persist` the analysis is written to disk.
    fn apply_grid(&mut self, f: impl FnOnce(&mut Analysis), undo: bool, persist: bool) {
        if self.grid_locked() {
            self.status = "The beat grid is locked (🔒 in GRID)".into();
            return;
        }
        let Some(id) = self.deck.track_id else { return };
        let Some(a) = self.analysis_for(id) else { return };
        let mut a = (*a).clone();
        if undo {
            self.deck.undo.push(a.beats.clone());
            if self.deck.undo.len() > 100 {
                self.deck.undo.remove(0);
            }
            self.deck.redo.clear();
        }
        f(&mut a);
        self.waveform_cache.insert(id, Arc::new(a));
        if persist {
            self.persist_grid();
        }
    }

    fn edit_grid(&mut self, f: impl FnOnce(&mut Analysis)) {
        self.apply_grid(f, true, true);
    }

    /// Write the loaded track's grid to disk and the collection.
    fn persist_grid(&mut self) {
        let Some(id) = self.deck.track_id else { return };
        let Some(a) = self.analysis_for(id) else { return };
        if let Err(e) = self.lib.store_analysis(id, &a) {
            self.status = format!("Could not store grid: {e:#}");
        }
        if let Some(t) = self.lib.track_mut(id) {
            t.bpm = a.bpm;
        }
        self.save();
    }

    /// A grid edit on tempo sections: the section is the one from the "grid from here" marker
    /// if set, else the one under the playhead. `op` gets the sections, that index and the
    /// playhead in ms.
    pub(crate) fn grid_op(&mut self, pos: f64, op: impl FnOnce(&mut Vec<GridSection>, usize, f64)) {
        let marker = self.deck.grid_marker;
        self.edit_grid(|a| {
            a.edit_sections(|s| {
                let t = pos * 1000.0;
                let k = match marker {
                    Some(m) => an::section_from(s, m * 1000.0),
                    None => an::section_at(s, t),
                };
                op(s, k, t);
            })
        });
    }

    pub(crate) fn grid_undo(&mut self, redo: bool) {
        let Some(id) = self.deck.track_id else { return };
        let Some(a) = self.analysis_for(id) else { return };
        let (from, to) = if redo { (&mut self.deck.redo, &mut self.deck.undo) } else { (&mut self.deck.undo, &mut self.deck.redo) };
        let Some(beats) = from.pop() else { return };
        to.push(a.beats.clone());
        let mut a = (*a).clone();
        a.bpm = beats.first().map_or(a.bpm, |b| f32::from(b.tempo) / 100.0);
        a.beats = beats;
        self.waveform_cache.insert(id, Arc::new(a));
        self.persist_grid();
    }

    /// TAP.
    pub(crate) fn tap(&mut self, now: f64, pos: f64) {
        if let Some(bpm) = tap_tempo(&mut self.deck.taps, now) {
            self.grid_op(pos, |s, k, t| an::set_section_bpm(s, k, t, bpm as f32));
        }
    }

    /// Keep the engine's hot cues and cue point (what controllers use) in step with the track,
    /// and keep the changes a controller made there.
    fn sync_engine_cues(&mut self, cues: &[Cue]) {
        let mut changed = false;
        while let Some(ch) = self.player.take_cue_change() {
            match ch {
                crate::audio::CueChange::HotCue { n, at } => {
                    if let Some(list) = self.deck_cues_mut() {
                        list.retain(|c| c.hot_cue != n);
                        if let Some((a, b)) = at {
                            let mut c = Cue::point(n, (a * 1000.0).round() as u32);
                            c.loop_end_ms = b.map(|b| (b * 1000.0).round() as u32);
                            list.push(c);
                            list.sort_by_key(|c| (c.hot_cue == 0, c.hot_cue, c.time_ms));
                        }
                        changed = true;
                    }
                }
                crate::audio::CueChange::CuePoint(t) => self.deck.cue_point = t,
            }
        }
        if changed {
            self.save();
            return;
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in cues.iter().filter(|c| c.hot_cue > 0) {
            (c.hot_cue, c.time_ms, c.loop_end_ms).hash(&mut h);
        }
        self.deck.cue_point.to_bits().hash(&mut h);
        let sig = h.finish();
        let cue_point = self.deck.cue_point;
        self.player.set_cues(sig, cue_point, || {
            cues.iter().filter(|c| c.hot_cue > 0).map(|c| (c.hot_cue, f64::from(c.time_ms) / 1000.0, c.loop_end_ms.map(|e| f64::from(e) / 1000.0))).collect()
        });
    }

    /// Keep the metronome's click times in step with the grid.
    fn sync_metronome(&mut self, a: Option<&Analysis>) {
        // The engine keeps the grid too: beat loops, beat jumps and quantize from a controller.
        if let Some(a) = a.filter(|_| self.player.is_ready()) {
            let sig = (a.beats.len(), a.beats.iter().map(|b| u64::from(b.time_ms) * 8 + u64::from(b.number)).sum());
            self.player.set_grid(sig, a.grid_bpm(), || a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect());
        }
        let sig = match (self.deck.metronome && self.player.is_ready(), self.deck.track_id, a) {
            (true, Some(id), Some(a)) => Some((id, a.beats.len(), a.beats.iter().map(|b| u64::from(b.time_ms) * u64::from(b.number)).sum())),
            _ => None,
        };
        if sig != self.deck.metro_sig {
            let beats: Vec<(f64, bool)> = match (sig, a) {
                (Some(_), Some(a)) => a.beats.iter().map(|b| (f64::from(b.time_ms) / 1000.0, b.number == 1)).collect(),
                _ => Vec::new(),
            };
            self.player.set_metronome(&beats);
            self.deck.metro_sig = sig;
        }
    }

    /// The state of the deck in `self.deck` / `self.player` for this frame, after the per-frame
    /// bookkeeping (errors, metronome, held buttons, history).
    fn deck_view(&mut self, ui: &mut egui::Ui) -> View {
        if let Some(e) = self.player.poll() {
            self.status = format!("Could not play track: {e}");
        }
        let id = self.deck.track_id;
        let track = id.and_then(|id| self.lib.track(id).cloned());
        let analysis = id.and_then(|id| self.analysis_for(id));
        // While scrubbing, show where the hand is, not where the audio has got to.
        let pos = self.player.scrub_target().unwrap_or_else(|| self.player.position_s());
        let dur = analysis.as_ref().map(|a| a.duration_s).filter(|d| *d > 0.0).unwrap_or(self.player.duration_s());
        let v = View {
            cues: track.as_ref().map(|t| t.cues.clone()).unwrap_or_default(),
            loaded: track.is_some() && self.player.is_ready(),
            track,
            analysis,
            pos,
            dur,
            looping: self.player.looping(),
            loop_marks: self.player.loop_marks(),
            playing: self.player.is_playing(),
        };
        self.sync_metronome(v.analysis.as_deref());
        self.sync_engine_cues(&v.cues);
        if self.player.is_ready() {
            if let Some(c) = self.deck.call.take() {
                self.trigger_cue(&c);
                self.player.set_playing(true);
            }
        }
        self.deck.apply_tempo(&self.player);
        self.active_loop(&v);

        // A held button is released wherever the pointer is (a held key, when the key is let go).
        // A key let go while the window was in the background never arrives: let go then too.
        let key_gone = self.deck.key_hold && !ui.input(|i| i.focused);
        if self.deck.hold.is_some() && (key_gone || (!self.deck.key_hold && !ui.input(|i| i.pointer.any_down()))) {
            self.hold_released();
        }

        // A track counts as played after a few seconds of real playback, and goes into the
        // history after a minute.
        if v.playing && self.deck.hold.is_none() {
            self.deck.played_s += f64::from(ui.input(|i| i.stable_dt).min(0.1));
            if let Some(id) = id.filter(|_| self.deck.played_s >= PLAYED_AFTER_S) {
                self.played.insert(id);
                if !self.deck.recorded && self.deck.played_s >= HISTORY_AFTER_S {
                    self.lib.record_play(id);
                    self.deck.recorded = true;
                    self.save();
                }
            }
        }
        if v.playing {
            ui.ctx().request_repaint();
        }
        v
    }

    pub fn deck_ui(&mut self, ui: &mut egui::Ui) {
        let v = self.deck_view(ui);
        let deck_h = self.deck_h();
        let full = ui.available_width();
        let center_w = (full - LEFT_W - SIDE_W).max(300.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            column(ui, LEFT_W, deck_h, Color32::from_rgb(0x1e, 0x1e, 0x1e), |ui| self.deck_left(ui, &v));
            column(ui, center_w, deck_h, theme::DECK, |ui| self.deck_center(ui, &v));
            column(ui, SIDE_W, deck_h, Color32::from_rgb(0x1e, 0x1e, 0x1e), |ui| self.deck_side(ui, &v));
        });
    }

    /// Deck height: smaller in the 2 PLAYER layout, where the detail waveform is lower.
    fn deck_h(&self) -> f32 {
        DECK_H
    }

    fn detail_h(&self) -> f32 {
        DETAIL_H
    }

    /// Controller › Deck › Auto Cue: on for deck `n`, and the level's index (8 = MEMORY);
    /// rekordbox's own setting until one is chosen here (else on, at −60 dB).
    pub(crate) fn auto_cue_setting(&self, n: u8) -> (bool, u8) {
        let rb = rekordcraft_core::rbbrowse::auto_cue();
        let on = self.prefs.settings.auto_cue.or(rb.map(|r| r.0)).unwrap_or([true; 4]);
        let level = self.prefs.settings.auto_cue_level.or(rb.map(|r| r.1)).unwrap_or(4);
        (on[usize::from(n.clamp(1, 4) - 1)], level)
    }

    /// Where a track loaded on deck `n` is cued, as rekordbox does: with Auto Cue off, the
    /// start of the track; on at MEMORY, the memory cue nearest the start (else the start);
    /// on at a level, where the sound first gets louder than it.
    pub(crate) fn auto_cue_point(&self, n: u8, id: u32, a: Option<&rekordcraft_core::analysis::Analysis>) -> f64 {
        // Load Setting goes before Auto Cue.
        if self.performance() && self.prefs.settings.controller.load_first_cue {
            if let Some(ms) = self.lib.track(id).and_then(|t| t.cues.iter().map(|c| c.time_ms).min()) {
                return f64::from(ms) / 1000.0;
            }
        }
        let (on, level) = self.auto_cue_setting(n);
        if !on {
            // EXPORT opens imported beat grids at the first beat, even if it is
            // not a downbeat. The controller setting still governs Performance.
            if !self.performance() && self.lib.track(id).is_some_and(|t| t.rekordbox_grid) {
                return a.and_then(|grid| grid.beats.first()).map_or(0.0, |b| f64::from(b.time_ms) / 1000.0);
            }
            return 0.0;
        }
        if level >= rekordcraft_core::rbbrowse::AUTO_CUE_MEMORY {
            let first = self.lib.track(id).and_then(|t| t.cues.iter().filter(|c| c.hot_cue == 0).map(|c| c.time_ms).min());
            return first.map_or(0.0, |ms| f64::from(ms) / 1000.0);
        }
        let db = f32::from(rekordcraft_core::rbbrowse::AUTO_CUE_LEVELS[usize::from(level)]);
        a.and_then(|a| rekordcraft_core::analysis::first_sound_s(a, db)).unwrap_or(0.0)
    }

    /// Run `f` with deck `n` (1 or 2) in `self.deck` / `self.player`.
    pub fn with_deck<R>(&mut self, n: u8, f: impl FnOnce(&mut Self) -> R) -> R {
        if n == self.active_no {
            return f(self);
        }
        self.swap_decks();
        self.deck_in_hand = n;
        let r = f(self);
        self.deck_in_hand = self.active_no;
        self.swap_decks();
        r
    }

    fn swap_decks(&mut self) {
        std::mem::swap(&mut self.deck, &mut self.other_deck);
        std::mem::swap(&mut self.player, &mut self.other_player);
    }

    /// Make deck `n` the one double-click, Space and the key match go to.
    pub fn activate_deck(&mut self, n: u8) {
        if n != self.active_no {
            self.swap_decks();
            self.active_no = n;
        }
        self.deck_in_hand = n;
    }

    pub fn set_player_layout(&mut self, l: PlayerLayout) {
        if l != self.prefs.player_layout {
            self.dual_neutral();
        }
        if !l.two() {
            // One deck on screen: deck 1, and deck 2 stops.
            self.activate_deck(1);
            self.other_player.set_playing(false);
        }
        self.prefs.player_layout = l;
    }

    /// The deck panel for the chosen layout.
    pub fn decks(&mut self, ui: &mut egui::Ui) {
        match self.prefs.player_layout {
            PlayerLayout::Two | PlayerLayout::Dual => self.two_player(ui),
            PlayerLayout::Simple => {
                let rect = ui.push_id(("deck", 1u8), |ui| self.simple_deck(ui)).response.rect;
                self.deck_drop(ui, rect, 1);
            }
            _ => {
                let rect = ui.push_id(("deck", 1u8), |ui| self.deck_ui(ui)).response.rect;
                self.deck_drop(ui, rect, 1);
            }
        }
    }

    /// Tracks dragged from the list load into the deck they are dropped on.
    fn deck_drop(&mut self, ui: &mut egui::Ui, rect: egui::Rect, n: u8) {
        if !crate::dragging_loadable(ui.ctx()) {
            return;
        }
        let over = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| rect.contains(p)));
        if !over {
            return;
        }
        ui.painter().rect_stroke(rect.shrink(1.0), 0.0, egui::Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
        if ui.input(|i| i.pointer.any_released()) {
            if let Some(id) = self.take_loadable(ui.ctx()) {
                self.with_deck(n, |s| s.load_into_deck(id));
            }
        }
    }

    /// SIMPLE PLAYER as rekordbox draws it: one low row with PLAY on the left, the artwork,
    /// the title with the overview under it, times / key / BPM on the right of the title, and
    /// the track's rating in a box at the right. Places are measured from rekordbox (points
    /// from the row's corners).
    fn simple_deck(&mut self, ui: &mut egui::Ui) {
        let v = self.deck_view(ui);
        let w = ui.available_width();
        let (outer, _) = ui.allocate_exact_size(Vec2::new(w, 60.0), egui::Sense::hover());
        let rect = egui::Rect::from_min_max(outer.min + Vec2::new(0.0, 2.0), outer.max - Vec2::new(0.0, 1.0));
        let (l, r, top) = (rect.left(), rect.right(), rect.top());
        {
            let p = ui.painter();
            p.rect_filled(outer, 0.0, Color32::BLACK);
            p.rect_filled(egui::Rect::from_min_max(rect.min, egui::pos2(l + 58.0, rect.bottom())), 0.0, Color32::from_gray(0x1e));
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(r - 210.0, top), rect.max), 0.0, Color32::from_gray(0x1e));
        }

        // PLAY (the only transport button here).
        let held_cue = matches!(self.deck.hold, Some(Hold::Cue { .. }));
        let playing = v.playing && !held_cue;
        let play_rect = egui::Rect::from_center_size(egui::pos2(l + 29.0, top + 29.0), Vec2::new(58.0, 40.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(play_rect));
        if round_button_sized(&mut c, 40.0, v.loaded, theme::PLAY, playing, RoundLabel::PlayPause(playing)).on_hover_text("Play / pause (Space)").clicked() && v.loaded {
            self.toggle_play();
        }

        // Artwork, or a record when there is none.
        let art = egui::Rect::from_min_size(egui::pos2(l + 66.0, top + 4.5), Vec2::splat(48.0));
        match v.track.as_ref().and_then(|t| self.artwork_texture(ui.ctx(), t.id)) {
            Some(tex) => {
                ui.painter().image(tex.id(), art, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => {
                let p = ui.painter();
                p.rect_filled(art, 0.0, Color32::from_gray(0x1e));
                p.circle_filled(art.center(), 21.0, Color32::from_gray(0x2a));
                p.circle_filled(art.center(), 5.0, Color32::from_gray(0x1a));
            }
        }
        self.eject_button(ui, art, &v);

        // Title, and times / key / BPM on its line at the right.
        let ty = top + 14.0;
        let p = ui.painter();
        if let Some(t) = &v.track {
            let clip = egui::Rect::from_min_max(egui::pos2(l + 120.0, ty - 11.0), egui::pos2(r - 880.0, ty + 11.0));
            p.with_clip_rect(clip).text(egui::pos2(l + 120.0, ty), egui::Align2::LEFT_CENTER, t.display_title(), theme::bold(15.0), Color32::WHITE);
        }
        for off in [872.0, 501.0, 343.0, 288.0] {
            p.rect_filled(egui::Rect::from_center_size(egui::pos2(r - off, ty), Vec2::new(1.0, 16.0)), 0.0, Color32::from_gray(0x49));
        }
        // Times with the tenths smaller, as in rekordbox.
        let clock = |p: &egui::Painter, cx: f32, s: f64, prefix: &str, c: Color32| {
                let full = format!("{prefix}{}", fmt_clock(s));
                let (main, tenth) = full.split_at(full.len() - 1);
                let big = egui::FontId::proportional(15.0);
                let small = egui::FontId::proportional(11.0);
                let wm = p.layout_no_wrap(main.to_string(), big.clone(), c).size().x;
                let wt = p.layout_no_wrap(tenth.to_string(), small.clone(), c).size().x;
                let x0 = cx - (wm + wt) / 2.0;
                p.text(egui::pos2(x0, ty), egui::Align2::LEFT_CENTER, main, big, c);
                p.text(egui::pos2(x0 + wm, ty + 2.0), egui::Align2::LEFT_CENTER, tenth, small, c);
        };
        if v.track.is_none() {
            // An empty deck shows its clocks at zero, dimmed.
            clock(p, r - 452.0, 0.0, "-", Color32::from_gray(0x50));
            clock(p, r - 387.0, 0.0, "", Color32::from_gray(0x50));
        }
        if v.track.is_some() {
            let bpm = v.analysis.as_ref().map(|a| a.bpm_at(v.pos * 1000.0)).or(v.track.as_ref().map(|t| t.bpm)).unwrap_or(0.0) * self.deck.tempo as f32;
            let key = v.track.as_ref().map(|t| self.key_display(&t.key)).unwrap_or_default();
            clock(p, r - 452.0, v.dur - v.pos, "-", Color32::WHITE);
            clock(p, r - 387.0, v.pos, "", Color32::from_gray(0x70));
            p.text(egui::pos2(r - 316.0, ty), egui::Align2::CENTER_CENTER, if key.is_empty() { "-".to_string() } else { key }, egui::FontId::proportional(13.0), Color32::WHITE);
            p.text(egui::pos2(r - 250.0, ty), egui::Align2::CENTER_CENTER, format_bpm(bpm), egui::FontId::proportional(13.0), Color32::WHITE);
        }
        if self.player.is_loading() {
            p.text(egui::pos2(r - 560.0, ty), egui::Align2::CENTER_CENTER, "Loading…", egui::FontId::proportional(11.0), theme::DIM);
        }

        // Overview under the title.
        let ov = egui::Rect::from_min_max(egui::pos2(l + 120.0, top + 27.0), egui::pos2(r - 223.0, top + 55.0));
        // Where the vocals are, over it (Preferences › View › Layout › Vocal).
        let ov = match v.analysis.as_deref().filter(|a| self.prefs.settings.vocal_overview && waveform::has_vocal(Some(a))) {
            Some(a) => {
                let (strip, rest) = ov.split_top_bottom_at_y(ov.top() + waveform::VOCAL_H);
                waveform::vocal_strip(ui.painter(), strip, a, 0.0, a.duration_s);
                rest
            }
            None => ov,
        };
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(ov));
        let wave = self.player.wave.clone().filter(|_| self.player.track_id == self.deck.track_id);
        if let Some(t) = waveform::overview(&mut c, ov.size(), v.analysis.as_deref(), v.pos, &v.cues, v.loop_marks, self.prefs.wave_color(), wave.as_deref()) {
            self.overview_clicked(t);
        }

        // Rating of the loaded track, in a dark box at the right; click a star to set it.
        let bx = egui::Rect::from_min_max(egui::pos2(r - 202.0, top + 3.0), egui::pos2(r - 14.0, rect.bottom() - 4.0));
        let p = ui.painter();
        p.rect_filled(bx, 0.0, Color32::from_gray(0x0f));
        p.line_segment([egui::pos2(bx.left() + 14.0, top + 36.0), egui::pos2(bx.right() - 14.0, top + 36.0)], egui::Stroke::new(1.0, Color32::from_gray(0x2a)));
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(r - 12.0, top + 4.0), egui::pos2(r - 8.0, top + 20.0)), 2.0, Color32::from_gray(0x50));
        if let Some(t) = v.track.as_ref() {
            let id = t.id;
            let rating = t.rating;
            let mut set = None;
            for n in 1..=5u8 {
                let c = egui::pos2(bx.left() + 16.0 + f32::from(n - 1) * 16.0, top + 20.0);
                let hit = egui::Rect::from_center_size(c, Vec2::splat(15.0));
                let resp = ui.interact(hit, ui.scope_id().with(("simple-star", n)), egui::Sense::click());
                let on = n <= rating;
                let col = if on || resp.hovered() { Color32::WHITE } else { Color32::from_gray(0x80) };
                ui.painter().text(c, egui::Align2::CENTER_CENTER, if on { "★" } else { "☆" }, egui::FontId::proportional(14.0), col);
                if resp.clicked() {
                    set = Some(if n == rating { 0 } else { n });
                }
            }
            if let Some(n) = set.filter(|_| !self.protected()) {
                if let Some(t) = self.lib.track_mut(id) {
                    t.rating = n;
                }
                self.save();
            }
        }
    }

    /// Left strip, placed as in rekordbox: previous / next track, beat jump back / forward and
    /// its size in grey boxes, then the round CUE and PLAY.
    fn deck_left(&mut self, ui: &mut egui::Ui, v: &View) {
        let o = ui.max_rect().min;
        let at = |x: f32, y: f32, w: f32, h: f32| egui::Rect::from_min_size(o + Vec2::new(x, y), Vec2::new(w, h));
        let boxed = |ui: &mut egui::Ui, r: egui::Rect, id: &str, icon: Icon, enabled: bool| -> egui::Response {
            let resp = row_box(ui, r, id, Color32::from_gray(0x28), enabled);
            let c = if !enabled {
                Color32::from_gray(0x50)
            } else if resp.hovered() {
                Color32::WHITE
            } else {
                Color32::from_gray(0xe6)
            };
            draw_icon(ui.painter(), r, icon, c);
            resp
        };
        if boxed(ui, at(11.0, 21.0, 26.0, 26.0), "prev-track", Icon::PrevTrack, true).on_hover_text("Track Search (back):\nPlays from the start of the current track. Press twice in a row to go to the start of the previous track.").clicked() {
            if v.loaded && v.pos > 1.0 {
                self.player.seek(0.0);
            } else {
                self.step_track(-1);
            }
        }
        if boxed(ui, at(42.0, 21.0, 26.0, 26.0), "next-track", Icon::NextTrack, true).on_hover_text("Track Search (forward):\nGoes to the start of the next track.").clicked() {
            self.step_track(1);
        }
        let jump = self.beat_period() * f64::from(self.deck.jump_beats);
        if boxed(ui, at(11.0, 67.0, 26.0, 26.0), "jump-back", Icon::Back, v.loaded).on_hover_text("Jump back").clicked() {
            self.player.seek((v.pos - jump).max(0.0));
        }
        if boxed(ui, at(42.0, 67.0, 26.0, 26.0), "jump-fwd", Icon::Forward, v.loaded).on_hover_text("Jump forward").clicked() {
            self.player.seek((v.pos + jump).min(v.dur));
        }
        // Beat jump size: the size with a ⌄ under it; a menu of sizes.
        let size_r = at(11.0, 97.0, 57.0, 26.0);
        self.jump_size(ui, size_r);

        // CUE (CDJ behaviour) and PLAY as round buttons.
        let held_cue = matches!(self.deck.hold, Some(Hold::Cue { .. }));
        let at_cue = (v.pos - self.deck.cue_point).abs() < 0.03;
        let lit = v.loaded && (!v.playing && at_cue || held_cue);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(at(0.0, 142.0, LEFT_W, 40.0)));
        let r = round_button_sized(&mut c, 40.0, v.loaded, theme::CUE, lit, RoundLabel::Text("CUE")).on_hover_text(
            "Playing: back to the cue point and stop.\nPaused at the cue point: plays while held.\nPaused elsewhere: sets the cue point here.",
        );
        if v.loaded && pressed(ui, &r) && self.deck.hold.is_none() {
            self.cue_pressed(v.pos, v.playing);
        }
        let playing = v.playing && !held_cue;
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(at(0.0, 192.0, LEFT_W, 40.0)));
        let r = round_button_sized(&mut c, 40.0, v.loaded, theme::PLAY, playing, RoundLabel::PlayPause(playing)).on_hover_text("Play / pause (Space)");
        if v.loaded && r.clicked() {
            self.toggle_play();
        }
    }

    /// The beat jump size in a box; a click opens the menu of sizes.
    fn jump_size(&mut self, ui: &mut egui::Ui, size_r: egui::Rect) {
        let resp = row_box(ui, size_r, "jump-size", Color32::from_gray(0x28), true).on_hover_text("Change the number of beats to jump");
        let p = ui.painter();
        p.text(size_r.center() - Vec2::new(0.0, 5.0), egui::Align2::CENTER_CENTER, fmt_jump(self.deck.jump_beats), theme::bold(9.0), Color32::WHITE);
        p.text(size_r.center() + Vec2::new(0.0, 6.0), egui::Align2::CENTER_CENTER, "⌄", egui::FontId::proportional(11.0), Color32::WHITE);
        egui::Popup::menu(&resp).show(|ui| {
            for b in [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0] {
                if ui.selectable_label(self.deck.jump_beats == b, fmt_jump(b)).clicked() {
                    self.deck.jump_beats = b;
                    ui.close();
                }
            }
        });
    }

    /// Previous / next track of the list into the deck.
    fn step_track(&mut self, dir: i32) {
        let rows = self.visible_tracks();
        let next = match self.deck.track_id.and_then(|id| rows.iter().position(|r| *r == id)) {
            Some(i) => rows.get((i as i64 + i64::from(dir)).max(0) as usize).copied(),
            None => rows.first().copied(),
        };
        if let Some(n) = next.filter(|n| Some(*n) != self.deck.track_id) {
            self.load_into_deck(n);
            self.selection = [n].into_iter().collect();
        }
    }

    /// Middle: header with the overview, the detail waveform and the CUE/LOOP or GRID row.
    fn deck_center(&mut self, ui: &mut egui::Ui, v: &View) {
        let w = ui.available_width();
        // --- Header, placed as in rekordbox (points from the column's corner): artwork at the
        // left, title, times / key / BPM at the right of the title line, overview under it.
        let (hdr, _) = ui.allocate_exact_size(Vec2::new(w, HEADER_H), egui::Sense::hover());
        let (cl, cr, top) = (hdr.left(), hdr.right(), hdr.top());
        let art = egui::Rect::from_min_size(egui::pos2(cl + 15.0, top + 10.0), Vec2::splat(48.0));
        match v.track.as_ref().and_then(|t| self.artwork_texture(ui.ctx(), t.id)) {
            Some(tex) => {
                ui.painter().image(tex.id(), art, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => {
                let p = ui.painter();
                p.rect_filled(art, 0.0, Color32::from_gray(0x1e));
                p.circle_filled(art.center(), 21.0, Color32::from_gray(0x2a));
                p.circle_filled(art.center(), 5.0, Color32::from_gray(0x1a));
            }
        }
        self.eject_button(ui, art, v);
        let ty = top + 12.0;
        let iy = top + 10.0;
        {
            let p = ui.painter();
            if let Some(t) = &v.track {
                let artist_width = ((w - 740.0) * 0.4).clamp(0.0, 278.0);
                let split = cr - 288.0 - artist_width;
                if artist_width > 48.0 && !self.player.is_loading() && self.player.error.is_none() {
                    let artist = egui::Rect::from_min_max(egui::pos2(split, top), egui::pos2(cr - 298.0, top + 20.0));
                    p.vline(split, top + 1.0..=top + 18.0, egui::Stroke::new(1.0, theme::DIM));
                    p.with_clip_rect(artist).text(egui::pos2(split + 16.0, iy), egui::Align2::LEFT_CENTER, &t.artist, egui::FontId::proportional(12.5), theme::DIM);
                }
                let clip = egui::Rect::from_min_max(egui::pos2(cl + 78.0, top), egui::pos2(split - 10.0, top + 24.0));
                p.with_clip_rect(clip).text(egui::pos2(cl + 78.0, ty), egui::Align2::LEFT_CENTER, t.display_title(), theme::bold(15.0), Color32::WHITE);
            }
            for off in [288.0, 133.0, 77.0] {
                p.rect_filled(egui::Rect::from_center_size(egui::pos2(cr - off, iy), Vec2::new(1.0, 15.0)), 0.0, Color32::from_gray(0x49));
            }
            if v.track.is_some() {
                let bpm = v.analysis.as_ref().map(|a| a.bpm_at(v.pos * 1000.0)).or(v.track.as_ref().map(|t| t.bpm)).unwrap_or(0.0) * self.deck.tempo as f32;
                let key = v.track.as_ref().map(|t| self.key_display(&t.key)).unwrap_or_default();
                clock_text(p, cr - 244.0, iy, v.dur - v.pos, "-", Color32::WHITE);
                clock_text(p, cr - 180.0, iy, v.pos, "", Color32::from_gray(0x70));
                p.text(egui::pos2(cr - 106.0, iy), egui::Align2::CENTER_CENTER, if key.is_empty() { "-".to_string() } else { key }, egui::FontId::proportional(12.5), Color32::WHITE);
                p.text(egui::pos2(cr - 40.0, iy), egui::Align2::CENTER_CENTER, format_bpm(bpm), egui::FontId::proportional(12.5), Color32::WHITE);
            }
            if self.player.is_loading() {
                p.text(egui::pos2(cr - 330.0, iy), egui::Align2::RIGHT_CENTER, "Loading…", egui::FontId::proportional(11.0), theme::DIM);
            }
            if let Some(e) = &self.player.error {
                p.text(egui::pos2(cr - 330.0, iy), egui::Align2::RIGHT_CENTER, format!("No audio output: {e}"), egui::FontId::proportional(11.0), Color32::LIGHT_RED);
            }
        }
        let ov = egui::Rect::from_min_max(egui::pos2(cl + 83.0, top + 21.0), egui::pos2(cr - 14.0, top + 57.0));
        // Where the vocals are, over it (Preferences › View › Layout › Vocal).
        let ov = match v.analysis.as_deref().filter(|a| self.prefs.settings.vocal_overview && waveform::has_vocal(Some(a))) {
            Some(a) => {
                let (strip, rest) = ov.split_top_bottom_at_y(ov.top() + waveform::VOCAL_H);
                waveform::vocal_strip(ui.painter(), strip, a, 0.0, a.duration_s);
                rest
            }
            None => ov,
        };
        let mut ov_ui = ui.new_child(egui::UiBuilder::new().max_rect(ov));
        let wave = self.player.wave.clone().filter(|_| self.player.track_id == self.deck.track_id);
        if let Some(t) = waveform::overview(&mut ov_ui, ov.size(), v.analysis.as_deref(), v.pos, &v.cues, v.loop_marks, self.prefs.wave_color(), wave.as_deref()) {
            self.overview_clicked(t);
        }
        // Phrases under the overview (Preferences › View › Layout › Phrase on the full waveform).
        if let Some(a) = v.analysis.as_deref().filter(|_| self.prefs.settings.phrase_overview) {
            let strip = egui::Rect::from_min_max(egui::pos2(ov.left(), ov.bottom() + 3.0), egui::pos2(ov.right(), ov.bottom() + 14.0));
            waveform::phrase_strip(&ui.painter().with_clip_rect(strip), strip, a);
        }

        // --- Zoom buttons and the detail waveform -----------------------------------------
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ZOOM_W);
                ui.add_space(35.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if icon_button(ui, Vec2::splat(18.0), Icon::ZoomIn).on_hover_text("Zoom in (or the mouse wheel)").clicked() {
                        self.deck.visible_s = (self.deck.visible_s * 0.75).max(1.0);
                    }
                });
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    if ui.add(egui::Label::new(RichText::new("RST").size(10.0).color(theme::DIM)).sense(egui::Sense::click())).on_hover_text("Reset zoom").clicked() {
                        self.deck.visible_s = 8.0;
                    }
                });
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if icon_button(ui, Vec2::splat(18.0), Icon::ZoomOut).on_hover_text("Zoom out").clicked() {
                        self.deck.visible_s = (self.deck.visible_s / 0.75).min(64.0);
                    }
                });
            });
            let mut size = Vec2::new(w - ZOOM_W, self.detail_h());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if let Some(a) = v.analysis.as_deref().filter(|a| self.prefs.settings.vocal_enlarged && waveform::has_vocal(Some(a))) {
                    let (strip, _) = ui.allocate_exact_size(Vec2::new(size.x, waveform::VOCAL_H), egui::Sense::hover());
                    let half = f64::from(self.deck.visible_s) / 2.0;
                    waveform::vocal_strip(ui.painter(), strip, a, v.pos - half, v.pos + half);
                    size.y -= waveform::VOCAL_H;
                }
                let input = waveform::detail(
                    ui,
                    size,
                    v.analysis.as_deref(),
                    v.pos,
                    self.deck.visible_s,
                    &v.cues,
                    v.track.as_ref().map(|_| self.deck.cue_point),
                    v.loop_marks,
                    self.prefs.wave_color(),
                    &waveform::GridView { editing: self.deck.mode == DeckMode::Grid, marker: self.deck.grid_marker, area: None, count: self.prefs.beat_count, phrases: self.prefs.settings.phrase_enlarged, perf: false, at: 0.5, still: None, no_beats: false, clicks: self.prefs.click_wave_cue },
                    self.player.wave.clone().filter(|_| self.player.track_id == self.deck.track_id).as_deref(),
                );
                self.detail_input(input, v);
            });
        });

        // --- CUE/LOOP or GRID ------------------------------------------------------------
        // The edit row sits on the grey of the panels, under the black waveforms.
        let band = ui.available_rect_before_wrap().expand2(Vec2::new(4.0, 0.0));
        ui.painter().rect_filled(egui::Rect::from_min_max(band.min, egui::pos2(band.right(), ui.clip_rect().bottom())), 0.0, Color32::from_rgb(0x1e, 0x1e, 0x1e));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(TAB_W);
                ui.spacing_mut().item_spacing.y = 0.0;
                for (mode, label) in [(DeckMode::CueLoop, "CUE/LOOP"), (DeckMode::Grid, "GRID")] {
                    if tab(ui, Vec2::new(TAB_W, TAB_H), label, self.deck.mode == mode).clicked() {
                        self.deck.mode = mode;
                    }
                }
            });
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.set_width(w - TAB_W - 10.0);
                match self.deck.mode {
                    DeckMode::CueLoop => self.cue_loop_row(ui, v),
                    DeckMode::Grid => self.grid_panel(ui, v),
                }
            });
        });
    }

    fn detail_input(&mut self, input: DetailInput, v: &View) {
        let pos = v.pos;
        match input {
            DetailInput::GridDragStart if v.analysis.is_some() && !self.grid_locked() => {
                // Remember the grid for undo; the drag itself stays in memory until release.
                self.apply_grid(|_| {}, true, false);
                self.deck.grid_drag = true;
            }
            DetailInput::ScrubBy(d) if self.deck.grid_drag => {
                // The grid follows the hand.
                let marker = self.deck.grid_marker;
                self.apply_grid(
                    |a| {
                        a.edit_sections(|s| {
                            let k = match marker {
                                Some(m) => an::section_from(s, m * 1000.0),
                                None => an::section_at(s, pos * 1000.0),
                            };
                            an::shift_sections(s, k, -d * 1000.0);
                        })
                    },
                    false,
                    false,
                );
            }
            DetailInput::ScrubEnd if self.deck.grid_drag => {
                self.deck.grid_drag = false;
                self.persist_grid();
            }
            DetailInput::ScrubStart if self.player.is_ready() && self.deck.hold.is_none() => {
                self.deck.scrub = Some(v.playing);
                self.player.begin_scrub();
            }
            DetailInput::ScrubBy(d) if self.deck.scrub.is_some() => {
                let from = self.player.scrub_target().unwrap_or(pos);
                self.player.scrub_to((from + d).clamp(0.0, v.dur));
            }
            DetailInput::ScrubEnd => {
                if let Some(was_playing) = self.deck.scrub.take() {
                    self.player.end_scrub(was_playing);
                }
            }
            DetailInput::Click if v.loaded => self.toggle_play(),
            DetailInput::RightPressed if v.loaded && self.deck.hold.is_none() => self.cue_pressed(pos, v.playing),
            DetailInput::Zoom(f) => {
                self.deck.visible_s = (self.deck.visible_s * f).clamp(1.0, 64.0);
                // One set of zoom buttons serves both waveforms, and so does the wheel.
                if self.prefs.player_layout.two() {
                    self.other_deck.visible_s = self.deck.visible_s;
                }
            }
            _ => {}
        }
    }

    /// Hot cue pads, memory, loop and the Q / menu buttons.
    fn cue_loop_row(&mut self, ui: &mut egui::Ui, v: &View) {
        let pos = v.pos;
        // Places as in rekordbox's row, measured as shares of the waveform's width from its
        // left edge (the row starts after the CUE/LOOP | GRID tabs).
        let band = ui.max_rect();
        let left = band.left() - (TAB_W + 10.0);
        let width = band.right() - left;
        let cy = band.top() + TAB_H;
        let row = RowPlacer::new(left, width, cy, band.left());
        let at = |frac: f32, w: f32, h: f32| row.at(frac, w, h);
        let dark = Color32::from_gray(0x2a);
        let enabled = v.loaded;
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(egui::pos2(left, band.top()), egui::pos2(band.right(), cy + 26.0))));
        let ui = &mut ui;

        // Hot cue pads A–H: a dark box; set cues light up green with a black letter. Hover a set
        // pad for its × (top right) to delete it.
        let mut delete_hot: Option<u32> = None;
        // The eight pads are placed as one block, so what follows starts after the last.
        let pads = at(0.313, 7.0 * 32.0 + 25.0, 25.0);
        for n in 1..=8u32 {
            let existing = v.cues.iter().find(|c| c.hot_cue == n).cloned();
            let outer = egui::Rect::from_min_size(pads.min, Vec2::splat(25.0)).translate(Vec2::new((n - 1) as f32 * 32.0, 0.0));
            let r = ui.interact(outer, ui.scope_id().with(("hot-pad", n)), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
            let p = ui.painter();
            p.rect_filled(outer, 2.0, Color32::from_gray(0x0c));
            let letter = hot_cue_letter(n).to_string();
            if let Some(cue) = &existing {
                let col = waveform::cue_color(cue);
                let inner = outer.shrink(4.5);
                let fill = if r.hovered() { col.lerp_to_gamma(Color32::WHITE, 0.15) } else { col };
                p.rect_filled(inner, 1.0, fill);
                p.text(inner.center(), egui::Align2::CENTER_CENTER, letter, theme::bold(13.0), Color32::from_gray(0x10));
            } else {
                let c = if r.hovered() && enabled { Color32::from_gray(0x90) } else { Color32::from_gray(0x50) };
                p.text(outer.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::proportional(12.5), c);
            }
            // × to delete, shown while the pointer is over a set pad.
            let x_rect = egui::Rect::from_center_size(outer.right_top() + Vec2::new(-2.0, 2.0), Vec2::splat(11.0));
            let x_resp = ui.interact(x_rect, ui.scope_id().with(("hot-x", n)), egui::Sense::click());
            let show_x = existing.is_some() && enabled && (r.hovered() || x_resp.hovered());
            if show_x {
                let p = ui.painter();
                p.circle_filled(x_rect.center(), 5.5, if x_resp.hovered() { Color32::from_rgb(0xe0, 0x40, 0x30) } else { Color32::from_gray(0x30) });
                draw_icon(p, egui::Rect::from_center_size(x_rect.center(), Vec2::splat(6.0)), Icon::SmallCross, Color32::WHITE);
            }
            if show_x && x_resp.clicked() {
                delete_hot = Some(n);
                continue;
            }
            let hint = match &existing {
                Some(c) => format!("Hot cue {} at {} — click to jump, right-click for its colour and comment, × to delete", hot_cue_letter(n), fmt_clock(f64::from(c.time_ms) / 1000.0)),
                None => format!("Set hot cue {} here", hot_cue_letter(n)),
            };
            let r = r.on_hover_text(hint);
            if let Some(cue) = &existing {
                let mut edit = None;
                r.context_menu(|ui| edit = crate::cue_menu::hot_menu(ui, cue));
                if let Some(edit) = edit {
                    // The row has no place for the text: the list beside the waveform does.
                    if edit == CueEdit::Comment {
                        self.deck.side_tab = SideTab::HotCue;
                    }
                    self.edit_cue(self.player_place(), self.deck.track_id, cue, edit);
                }
            }
            if !x_resp.hovered() && pressed(ui, &r) && self.deck.hold.is_none() {
                match &existing {
                    Some(c) => self.hot_cue_pressed(c, v.playing),
                    None => self.set_hot_cue(n),
                }
            }
        }
        if let Some(n) = delete_hot {
            if let Some(cues) = self.deck_cues_mut() {
                cues.retain(|c| c.hot_cue != n);
            }
            self.save();
        }

        // Memory cues: MEMORY adds one; ◀ ▶ go to the previous / next; × deletes the one at
        // the playhead.
        let mem = at(0.503, 56.0, 22.0);
        if row_box(ui, mem, "mem-add", dark, enabled).on_hover_text("Add a memory cue (or memory loop) here").clicked() {
            self.add_memory_cue();
        }
        ui.painter().text(mem.center(), egui::Align2::CENTER_CENTER, "MEMORY", theme::bold(10.5), Color32::WHITE);
        let memories: Vec<f64> = v.cues.iter().filter(|c| c.hot_cue == 0).map(|c| f64::from(c.time_ms) / 1000.0).collect();
        let prev = at(0.546, 18.0, 22.0);
        let r = row_box(ui, prev, "mem-prev", dark, enabled).on_hover_text("Previous memory cue");
        draw_icon(ui.painter(), prev, Icon::TriLeft, if enabled { Color32::WHITE } else { Color32::from_gray(0x60) });
        if r.clicked() {
            if let Some(t) = memories.iter().rev().find(|t| **t < pos - 0.05) {
                self.player.seek(*t);
                self.deck.cue_point = *t;
            }
        }
        let next = at(0.5635, 18.0, 22.0);
        let r = row_box(ui, next, "mem-next", dark, enabled).on_hover_text("Next memory cue");
        draw_icon(ui.painter(), next, Icon::TriRight, if enabled { Color32::WHITE } else { Color32::from_gray(0x60) });
        if r.clicked() {
            if let Some(t) = memories.iter().find(|t| **t > pos + 0.05) {
                self.player.seek(*t);
                self.deck.cue_point = *t;
            }
        }
        let del = at(0.579, 18.0, 22.0);
        let r = ui.interact(del, ui.scope_id().with("mem-del"), egui::Sense::click()).on_hover_text("Delete the memory cue at the playhead");
        draw_icon(ui.painter(), del, Icon::Cross, if !enabled { Color32::from_gray(0x60) } else if r.hovered() { Color32::WHITE } else { Color32::from_gray(0xd0) });
        if enabled && r.clicked() {
            let at_ms = (pos * 1000.0) as i64;
            if let Some(cues) = self.deck_cues_mut() {
                cues.retain(|c| c.hot_cue != 0 || (i64::from(c.time_ms) - at_ms).abs() > 60);
            }
            self.save();
        }

        // Loops: AU (auto beat loop) | MA (manual: IN, then OUT), then the length.
        let manual = self.deck.loop_manual;
        let au = at(0.6115, 36.0, 19.0);
        let ma = at(0.6375, 35.0, 19.0);
        let r = ui.interact(au, ui.scope_id().with("au"), egui::Sense::click()).on_hover_text("Auto beat loop");
        let r2 = ui.interact(ma, ui.scope_id().with("ma"), egui::Sense::click()).on_hover_text("Manual loop: IN, then OUT");
        for (rect, on, label) in [(au, !manual, "AU"), (ma, manual, "MA")] {
            let p = ui.painter();
            if on {
                p.rect_filled(rect, 1.0, Color32::from_rgb(0x1e, 0x6e, 0xf0));
            } else {
                p.rect_filled(rect, 1.0, Color32::from_gray(0x16));
                p.rect_stroke(rect, 1.0, egui::Stroke::new(1.0, Color32::from_gray(0xc0)), egui::StrokeKind::Inside);
            }
            p.text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::bold(10.5), Color32::WHITE);
        }
        if enabled && r.clicked() {
            self.deck.loop_manual = false;
            self.deck.loop_in = None;
        }
        if enabled && r2.clicked() {
            self.deck.loop_manual = true;
        }
        let back = at(0.6675, 13.0, 22.0);
        let field = at(0.68, 66.0, 22.0);
        let fwd = at(0.729, 13.0, 22.0);
        if manual {
            self.manual_loop_buttons(ui, back.union(fwd), v, enabled);
        } else {
            let c = if enabled { Color32::WHITE } else { Color32::from_gray(0x60) };
            let r = ui.interact(back, ui.scope_id().with("loop-half"), egui::Sense::click()).on_hover_text("Halve loop length");
            draw_icon(ui.painter(), back, Icon::Back, c);
            if enabled && r.clicked() {
                self.deck.loop_beats = (self.deck.loop_beats / 2.0).max(0.125);
                self.resize_loop(v.looping);
            }
            let lit = v.looping.is_some();
            let r = row_box(ui, field, "loop-len", if lit { theme::CUE } else { Color32::from_gray(0x24) }, enabled)
                .on_hover_text("Loop this many beats from here (click again to leave)");
            ui.painter().text(field.center(), egui::Align2::CENTER_CENTER, fmt_beats(self.deck.loop_beats), egui::FontId::proportional(13.0), if lit { Color32::BLACK } else { c });
            if r.clicked() {
                if lit {
                    self.player.set_loop(None);
                } else {
                    let start = self.quantized(pos);
                    let len = self.beat_period() * f64::from(self.deck.loop_beats);
                    self.player.set_loop(Some((start, start + len)));
                }
            }
            let r = ui.interact(fwd, ui.scope_id().with("loop-double"), egui::Sense::click()).on_hover_text("Double loop length");
            draw_icon(ui.painter(), fwd, Icon::Forward, c);
            if enabled && r.clicked() {
                self.deck.loop_beats = (self.deck.loop_beats * 2.0).min(128.0);
                self.resize_loop(v.looping);
            }
        }

        // Q and the waveform menu at the right; these work without a track.
        self.q_and_menu(ui, band.right(), cy);
    }

    fn manual_loop_buttons(&mut self, ui: &mut egui::Ui, rect: egui::Rect, v: &View, enabled: bool) {
        use keys::DeckCmd;
        let active = v.looping.is_some();
        let controls = [
            ("IN", DeckCmd::LoopIn, active || self.deck.loop_in.is_some()),
            ("OUT", DeckCmd::LoopOut, active),
            (if active { "EXIT" } else { "RELOOP" }, DeckCmd::Reloop, active || self.deck.last_loop.is_some()),
        ];
        let edges = [0.0, 0.26, 0.56, 1.0];
        let x = |i: usize| rect.left() + rect.width() * edges[i];
        for (i, (name, command, lit)) in controls.into_iter().enumerate() {
            let button = egui::Rect::from_x_y_ranges(x(i)..=x(i + 1) - 2.0, rect.y_range());
            let r = row_box(ui, button, name, Color32::from_gray(0x24), enabled);
            let color = if !enabled { theme::DIM } else if lit { theme::CUE } else { Color32::WHITE };
            ui.painter().text(button.center(), egui::Align2::CENTER_CENTER, name, theme::bold(9.0), color);
            if enabled && r.clicked() {
                self.manual_loop_command(command, v.pos, v.looping);
            }
        }
    }

    fn resize_loop(&mut self, looping: Option<(f64, f64)>) {
        if let Some((a, _)) = looping {
            let len = self.beat_period() * f64::from(self.deck.loop_beats);
            self.player.set_loop(Some((a, a + len)));
        }
    }

    /// Right panel: the memory cue list, hot cue list or track info, with tabs below
    /// (rekordbox's sizes: 23-point rows, 21-point tabs).
    fn deck_side(&mut self, ui: &mut egui::Ui, v: &View) {
        let side = ui.max_rect();
        self.cue_list(ui, side, side.top() + 5.0, side.bottom() - 17.0, v, &CueListStyle { row_h: 22.0, tab_h: 18.0, font: 11.0, margin: 9.0, tab_fill: Color32::from_gray(0x1e) });
    }
}

/// What the deck shows this frame.
pub(crate) struct View {
    pub(crate) track: Option<rekordcraft_core::library::Track>,
    pub(crate) analysis: Option<Arc<Analysis>>,
    pub(crate) cues: Vec<Cue>,
    pub(crate) pos: f64,
    pub(crate) dur: f64,
    pub(crate) looping: Option<(f64, f64)>,
    /// The loop's points and whether it plays, for the waveforms.
    pub(crate) loop_marks: Option<(f64, f64, bool)>,
    pub(crate) playing: bool,
    pub(crate) loaded: bool,
}

/// Where the GRID EDIT / PHRASE EDIT controls go in Performance mode: rekordbox's 3-row block
/// rather than Export mode's one row. Cells are `cell` wide and `row` high, columns from `o`.
#[derive(Clone, Copy)]
pub(crate) struct GridCells {
    pub(crate) o: egui::Pos2,
    pub(crate) cell: f32,
    pub(crate) row: f32,
    pub(crate) gap: f32,
    pub(crate) font: f32,
}

impl GridCells {
    /// A cell's rect: column, row, and which half (0 whole, 1 left, 2 right).
    pub(crate) fn rect(&self, col: f32, row: f32, half: u8) -> egui::Rect {
        let x = self.o.x + col * (self.cell + self.gap);
        let y = self.o.y + row * (self.row + self.gap);
        let r = egui::Rect::from_min_size(egui::pos2(x, y), Vec2::new(self.cell, self.row));
        match half {
            1 => egui::Rect::from_min_max(r.min, egui::pos2(r.center().x - self.gap / 2.0, r.max.y)),
            2 => egui::Rect::from_min_max(egui::pos2(r.center().x + self.gap / 2.0, r.min.y), r.max),
            _ => r,
        }
    }

    /// The Export mode row's controls, by their place on that row, to their Performance cells.
    fn place(&self, frac: f32) -> egui::Rect {
        let (c, r, h) = match (frac * 10_000.0).round() as i32 {
            569 => (1.0, 0.0, 0),   // beat 1 here
            800 => (1.0, 1.0, 0),   // BPM
            1170 => (1.0, 2.0, 0),  // TAP
            1378 => (3.0, 0.0, 0),  // shift left
            1584 => (4.0, 0.0, 0),  // shift right
            1790 => (4.0, 1.0, 0),  // wider
            1988 => (3.0, 1.0, 0),  // narrower
            2219 => (2.0, 2.0, 0),  // x2
            2409 => (3.0, 2.0, 0),  // x½
            2640 => (4.0, 2.0, 0),  // from here
            2847 => (5.0, 2.0, 0),  // remove after
            3094 => (6.0, 0.0, 1),  // undo
            3276 => (6.0, 0.0, 2),  // redo
            3440 => (6.0, 2.0, 1),  // metronome
            3639 => (6.0, 2.0, 2),  // metronome volume
            3837 => (6.0, 1.0, 0),  // lock
            6230 => (7.3, 0.0, 0),  // CUT
            6600 => (7.3, 1.0, 0),  // phrase kind
            _ => (7.3, 2.0, 0),     // CLEAR
        };
        let rect = self.rect(c, r, h);
        // PHRASE EDIT's column is wider: the phrase kind's menu holds names like "Verse 2b".
        if c > 7.0 {
            egui::Rect::from_min_size(rect.min, Vec2::new(self.cell * 1.4, rect.height()))
        } else {
            rect
        }
    }
}

const LEFT_W: f32 = 80.0;
const SIDE_W: f32 = 208.0;
/// Title, times and overview above the detail waveform.
const HEADER_H: f32 = 72.0;
/// Places the controls of the CUE/LOOP and GRID rows: each at its share of the row's width,
/// as in rekordbox, but never left of the end of the one before it. On a narrow window
/// (a small screen, or Windows scaling at 125% or more) the shares shrink while the controls
/// keep their size, and they would otherwise overlap each other and the tabs.
struct RowPlacer {
    left: f32,
    width: f32,
    cy: f32,
    next: std::cell::Cell<f32>,
}

impl RowPlacer {
    /// Least space between two controls pushed together.
    const GAP: f32 = 5.0;

    fn new(left: f32, width: f32, cy: f32, start: f32) -> Self {
        Self { left, width, cy, next: std::cell::Cell::new(start) }
    }

    /// Where a control at `frac` would start, without placing it.
    fn x(&self, frac: f32) -> f32 {
        (self.left + frac * self.width).max(self.next.get())
    }

    /// Place the next control, `w` by `h`, centred on the row; call in left-to-right order.
    fn at(&self, frac: f32, w: f32, h: f32) -> egui::Rect {
        let x = self.x(frac);
        self.next.set(x + w + Self::GAP);
        egui::Rect::from_min_size(egui::pos2(x, self.cy - h / 2.0), Vec2::new(w, h))
    }
}

/// The CUE/LOOP | GRID tabs.
const TAB_W: f32 = 80.0;
const TAB_H: f32 = 24.0;
const ZOOM_W: f32 = 30.0;
const DETAIL_H: f32 = 135.0;
const DECK_H: f32 = HEADER_H + DETAIL_H + 2.0 * TAB_H;

/// A time as rekordbox shows it, the tenths smaller, centred on `cx`.
fn clock_text(p: &egui::Painter, cx: f32, y: f32, s: f64, prefix: &str, c: Color32) {
    let full = format!("{prefix}{}", fmt_clock(s));
    let (main, tenth) = full.split_at(full.len() - 1);
    let big = egui::FontId::proportional(14.5);
    let small = egui::FontId::proportional(11.0);
    let wm = p.layout_no_wrap(main.to_string(), big.clone(), c).size().x;
    let wt = p.layout_no_wrap(tenth.to_string(), small.clone(), c).size().x;
    let x0 = cx - (wm + wt) / 2.0;
    p.text(egui::pos2(x0, y), egui::Align2::LEFT_CENTER, main, big, c);
    p.text(egui::pos2(x0 + wm, y + 2.0), egui::Align2::LEFT_CENTER, tenth, small, c);
}

/// A fixed-size column with its own background.
fn column(ui: &mut egui::Ui, w: f32, h: f32, fill: Color32, add: impl FnOnce(&mut egui::Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, fill);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(rect);
    add(&mut child);
}


/// A tab like rekordbox's CUE/LOOP | GRID.
fn tab(ui: &mut egui::Ui, size: Vec2, label: &str, selected: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    // The open tab takes the grey of its row; the other one stays black (rekordbox).
    let fill = if selected { Color32::from_gray(0x1e) } else { Color32::from_gray(0x08) };
    ui.painter().rect_filled(rect, 0.0, fill);
    let c = if selected || r.hovered() { Color32::WHITE } else { Color32::from_gray(0xd8) };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::bold(11.0), c);
    r
}

enum RoundLabel {
    Text(&'static str),
    PlayPause(bool),
}

/// The big round CUE / PLAY buttons.
fn round_button_sized(ui: &mut egui::Ui, d: f32, enabled: bool, color: Color32, lit: bool, label: RoundLabel) -> egui::Response {
    let k = d / 44.0;
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), d), egui::Sense::hover());
    let rect = egui::Rect::from_center_size(row.center(), Vec2::splat(d));
    let r = ui.interact(rect, ui.scope_id().with(("round", color.to_array())), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let p = ui.painter();
    let c = if enabled { color } else { color.gamma_multiply(0.4) };
    // Unlit as in rekordbox: CUE keeps its orange ring with a white label; PLAY dims to a dark
    // green ring with a grey triangle.
    let is_play = matches!(label, RoundLabel::PlayPause(_));
    let ring = if !lit && is_play { c.gamma_multiply(0.5) } else { c };
    if lit {
        p.circle_filled(rect.center(), d / 2.0, c);
    } else {
        p.circle_filled(rect.center(), d / 2.0, Color32::from_gray(0x14));
        p.circle_stroke(rect.center(), d / 2.0 - 1.0, egui::Stroke::new(1.5, ring));
    }
    let fg = if lit {
        Color32::BLACK
    } else if !enabled {
        c
    } else if is_play {
        Color32::from_gray(0x90)
    } else {
        Color32::WHITE
    };
    match label {
        RoundLabel::Text(t) => {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional(12.0 * k), fg);
        }
        RoundLabel::PlayPause(playing) => {
            let ctr = rect.center();
            if playing {
                for dx in [-4.0, 4.0] {
                    p.rect_filled(egui::Rect::from_center_size(ctr + Vec2::new(dx * k, 0.0), Vec2::new(4.0 * k, 13.0 * k)), 0.0, fg);
                }
            } else {
                p.add(egui::Shape::convex_polygon(
                    vec![ctr + Vec2::new(-4.0, -7.0) * k, ctr + Vec2::new(7.0, 0.0) * k, ctr + Vec2::new(-4.0, 7.0) * k],
                    fg,
                    egui::Stroke::NONE,
                ));
            }
        }
    }
    r
}

#[derive(Clone, Copy)]
enum Icon {
    PrevTrack,
    NextTrack,
    Back,
    Forward,
    TriLeft,
    TriRight,
    Cross,
    SmallCross,
    ZoomIn,
    ZoomOut,
}

/// A flat button with a drawn icon (the default fonts lack most of rekordbox's symbols).
fn icon_button(ui: &mut egui::Ui, size: Vec2, icon: Icon) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let enabled = ui.is_enabled();
    let c = if !enabled {
        Color32::from_gray(0x50)
    } else if r.hovered() {
        Color32::WHITE
    } else {
        Color32::from_gray(0xc8)
    };
    draw_icon(ui.painter(), rect, icon, c);
    r
}

fn draw_icon(p: &egui::Painter, rect: egui::Rect, icon: Icon, c: Color32) {
    let o = rect.center();
    let st = egui::Stroke::new(1.5, c);
    let v = |x: f32, y: f32| o + Vec2::new(x, y);
    match icon {
        Icon::PrevTrack | Icon::NextTrack => {
            let s = if matches!(icon, Icon::PrevTrack) { -1.0 } else { 1.0 };
            p.line_segment([v(-6.0 * s, -5.0), v(-6.0 * s, 5.0)], st);
            p.line_segment([v(-5.0 * s, 0.0), v(6.0 * s, 0.0)], st);
            p.line_segment([v(6.0 * s, 0.0), v(2.0 * s, -4.0)], st);
            p.line_segment([v(6.0 * s, 0.0), v(2.0 * s, 4.0)], st);
        }
        Icon::Back | Icon::Forward => {
            let s = if matches!(icon, Icon::Back) { -1.0 } else { 1.0 };
            p.line_segment([v(-3.0 * s, -6.0), v(3.0 * s, 0.0)], st);
            p.line_segment([v(3.0 * s, 0.0), v(-3.0 * s, 6.0)], st);
        }
        Icon::TriLeft | Icon::TriRight => {
            let s = if matches!(icon, Icon::TriLeft) { -1.0 } else { 1.0 };
            p.add(egui::Shape::convex_polygon(vec![v(-3.0 * s, -5.0), v(4.0 * s, 0.0), v(-3.0 * s, 5.0)], c, egui::Stroke::NONE));
        }
        Icon::Cross => {
            p.line_segment([v(-5.0, -5.0), v(5.0, 5.0)], st);
            p.line_segment([v(-5.0, 5.0), v(5.0, -5.0)], st);
        }
        Icon::SmallCross => {
            let st = egui::Stroke::new(1.2, c);
            p.line_segment([v(-2.5, -2.5), v(2.5, 2.5)], st);
            p.line_segment([v(-2.5, 2.5), v(2.5, -2.5)], st);
        }
        Icon::ZoomIn | Icon::ZoomOut => {
            p.circle_stroke(v(-1.0, -1.0), 5.0, st);
            p.line_segment([v(2.5, 2.5), v(6.0, 6.0)], st);
            p.line_segment([v(-3.5, -1.0), v(1.5, -1.0)], egui::Stroke::new(1.2, c));
            if matches!(icon, Icon::ZoomIn) {
                p.line_segment([v(-1.0, -3.5), v(-1.0, 1.5)], egui::Stroke::new(1.2, c));
            }
        }
    }
}

/// A clickable box at a fixed place of the CUE/LOOP row: dark grey, lighter on hover.
pub(crate) fn row_box(ui: &mut egui::Ui, rect: egui::Rect, id: &str, fill: Color32, enabled: bool) -> egui::Response {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let r = ui.interact(rect, ui.scope_id().with(id), sense);
    let f = if r.hovered() && enabled { fill.lerp_to_gamma(Color32::WHITE, 0.08) } else { fill };
    ui.painter().rect_filled(rect, 2.0, f);
    r
}

fn fmt_jump(beats: f32) -> String {
    match beats {
        b if b < 2.0 => "1Beat".into(),
        b if b < 4.0 => format!("{}Beats", b as u32),
        b if b < 8.0 => "1Bar".into(),
        b => format!("{}Bars", (b / 4.0) as u32),
    }
}

/// Cue time as rekordbox lists it: minutes, seconds, milliseconds.
fn fmt_cue_time(ms: u32) -> String {
    format!("{:02}:{:02}:{:03}", ms / 60_000, (ms / 1000) % 60, ms % 1000)
}


/// Icons of the GRID EDIT row, drawn: the fonts lack rekordbox's symbols.
#[derive(Clone, Copy)]
pub(crate) enum GridIcon {
    Downbeat,
    ShiftLeft,
    ShiftRight,
    Wider,
    Narrower,
    Double,
    Half,
    FromHere,
    RemoveAfter,
    Undo,
    Redo,
    /// Metronome on/off: a crossed box, as rekordbox's.
    Metronome,
    /// Metronome volume: a blue level bar (0–2) by a white block.
    MetronomeVolume(u8),
    Lock(bool),
}

pub(crate) fn draw_grid_icon(p: &egui::Painter, rect: egui::Rect, icon: GridIcon, c: Color32) {
    let o = rect.center();
    let v = |x: f32, y: f32| o + Vec2::new(x, y);
    let st = egui::Stroke::new(1.2, c);
    // Three thin beat lines centred at dx.
    let bars = |dx: f32, n: usize| {
        let w = (n as f32 - 1.0) * 2.5;
        for i in 0..n {
            let x = dx - w / 2.0 + i as f32 * 2.5;
            p.line_segment([v(x, -5.0), v(x, 5.0)], egui::Stroke::new(1.0, c));
        }
    };
    let tri = |dx: f32, right: bool| {
        let s = if right { 1.0 } else { -1.0 };
        p.add(egui::Shape::convex_polygon(vec![v(dx - 2.5 * s, -3.5), v(dx + 2.5 * s, 0.0), v(dx - 2.5 * s, 3.5)], c, egui::Stroke::NONE));
    };
    match icon {
        GridIcon::Downbeat => {
            p.line_segment([v(0.0, -7.0), v(0.0, 7.0)], egui::Stroke::new(2.0, Color32::from_rgb(0xe8, 0x30, 0x30)));
            p.rect_filled(egui::Rect::from_center_size(v(0.0, -6.0), Vec2::new(4.0, 3.0)), 0.0, Color32::WHITE);
        }
        GridIcon::ShiftLeft => {
            tri(-4.0, false);
            bars(3.0, 3);
        }
        GridIcon::ShiftRight => {
            bars(-3.0, 3);
            tri(4.0, true);
        }
        GridIcon::Wider => {
            tri(-6.5, false);
            bars(0.0, 3);
            tri(6.5, true);
        }
        GridIcon::Narrower => {
            tri(-6.5, true);
            bars(0.0, 3);
            tri(6.5, false);
        }
        GridIcon::Double | GridIcon::Half => {
            bars(-6.0, 3);
            p.text(v(-2.0, 0.5), egui::Align2::LEFT_CENTER, "x", theme::bold(10.5), c);
            if matches!(icon, GridIcon::Double) {
                p.text(v(4.5, 0.5), egui::Align2::LEFT_CENTER, "2", theme::bold(10.5), c);
            } else {
                p.text(v(7.0, -3.5), egui::Align2::CENTER_CENTER, "1", theme::bold(7.0), c);
                p.line_segment([v(5.0, 0.0), v(9.0, 0.0)], egui::Stroke::new(0.8, c));
                p.text(v(7.0, 4.0), egui::Align2::CENTER_CENTER, "2", theme::bold(7.0), c);
            }
        }
        GridIcon::FromHere => bars(0.0, 5),
        GridIcon::RemoveAfter => {
            bars(-4.5, 2);
            p.rect_filled(egui::Rect::from_center_size(v(0.5, 0.0), Vec2::new(3.0, 10.0)), 0.0, c);
            bars(5.5, 2);
        }
        GridIcon::Undo | GridIcon::Redo => {
            let s = if matches!(icon, GridIcon::Undo) { -1.0 } else { 1.0 };
            let pts: Vec<egui::Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.1 - 1.2 * i as f32 / 12.0);
                    v(s * -a.cos() * 4.5, -a.sin() * 4.5 + 1.5)
                })
                .collect();
            let end = pts[0];
            p.add(egui::Shape::line(pts, st));
            p.add(egui::Shape::convex_polygon(vec![end + Vec2::new(-2.5, -1.0), end + Vec2::new(2.5, -1.0), end + Vec2::new(0.0, 3.0)], c, egui::Stroke::NONE));
        }
        GridIcon::Metronome => {
            let r = egui::Rect::from_center_size(o, Vec2::new(10.0, 12.0));
            p.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            p.line_segment([v(-6.0, -7.0), v(6.0, 7.0)], egui::Stroke::new(1.6, c));
        }
        GridIcon::MetronomeVolume(level) => {
            let h = [5.0, 8.0, 11.0][level.min(2) as usize];
            p.rect_filled(egui::Rect::from_min_size(v(-4.0, 6.0 - h), Vec2::new(1.8, h)), 0.0, Color32::from_rgb(0x2e, 0x86, 0xff));
            p.rect_filled(egui::Rect::from_center_size(v(2.0, 0.0), Vec2::new(4.0, 12.0)), 0.0, c);
        }
        GridIcon::Lock(locked) => {
            let body = egui::Rect::from_center_size(v(0.0, 2.5), Vec2::new(11.0, 8.0));
            p.rect_filled(body, 1.0, c);
            let lift = if locked { 0.0 } else { -3.0 };
            let pts: Vec<egui::Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 12.0;
                    v(-a.cos() * 3.5, -1.5 + lift - a.sin() * 4.0)
                })
                .collect();
            p.add(egui::Shape::line(pts, egui::Stroke::new(2.0, c)));
            p.line_segment([v(-3.5, -1.5 + lift), v(-3.5, -1.5)], egui::Stroke::new(2.0, c));
            p.line_segment([v(3.5, -1.5 + lift), v(3.5, -1.5)], egui::Stroke::new(2.0, c));
            p.rect_filled(egui::Rect::from_center_size(v(0.0, 2.5), Vec2::new(2.0, 3.5)), 0.0, Color32::from_gray(0x1e));
        }
    }
}

impl App {
    /// Q and the waveform ☰ menu at the right end of the deck's lower row.
    fn q_and_menu(&mut self, ui: &mut egui::Ui, right: f32, cy: f32) {
        let q_rect = egui::Rect::from_min_size(egui::pos2(right - 86.0, cy - 9.5), Vec2::new(33.0, 19.0));
        let q = self.deck.quantize;
        let r = ui.interact(q_rect, ui.scope_id().with("q"), egui::Sense::click()).on_hover_text("Quantize cues and loops to the beat grid");
        ui.painter().rect_filled(q_rect, 1.0, if q { Color32::from_rgb(0x1e, 0x6e, 0xf0) } else { Color32::from_gray(0x2a) });
        ui.painter().text(q_rect.center(), egui::Align2::CENTER_CENTER, "Q", theme::bold(10.5), if q { Color32::WHITE } else { theme::DIM });
        if r.clicked() {
            self.deck.quantize = !q;
        }
        let menu_rect = egui::Rect::from_min_size(egui::pos2(right - 42.0, cy - 11.0), Vec2::new(22.0, 22.0));
        let mut menu_ui = ui.new_child(egui::UiBuilder::new().max_rect(menu_rect));
        let burger = egui::Button::new(RichText::new("☰").size(18.0).color(Color32::WHITE)).frame(false);
        egui::containers::menu::MenuButton::from_button(burger).ui(&mut menu_ui, |ui| self.deck_menu(ui));
    }

    /// The waveform ☰ menu, with rekordbox's items.
    fn deck_menu(&mut self, ui: &mut egui::Ui) {
        let id = self.deck.track_id;
        theme::rb_menu_style(ui);
        ui.menu_button("Change waveform color", |ui| {
            theme::rb_menu_style(ui);
            for c in waveform::WaveColor::ALL {
                let label = if c == waveform::WaveColor::Blue { "Blue" } else { c.label() };
                if theme::menu_tick(ui, self.prefs.wave_color() == c, true, label) {
                    self.prefs.set_wave_color(c);
                    self.save_prefs();
                    ui.close();
                }
            }
        });
        if ui.add_enabled(id.is_some() && !self.jobs.busy(), egui::Button::new("Analyze Track")).on_hover_text("New BPM, grid, key and waveforms for the loaded track. Grids from rekordbox and locked grids are kept.").clicked() {
            self.analyze(id.into_iter().collect());
            ui.close();
        }
        ui.separator();
        ui.menu_button("Beat Count Display", |ui| {
            theme::rb_menu_style(ui);
            for c in waveform::BeatCount::ALL {
                if theme::menu_tick(ui, self.prefs.beat_count == c, true, c.label()) {
                    self.prefs.beat_count = c;
                    self.save_prefs();
                    ui.close();
                }
            }
        });
        ui.separator();
        let devices = self.devices.clone();
        ui.add_enabled_ui(id.is_some() && devices.iter().any(|d| self.can_export(d)), |ui| {
            ui.menu_button("Export Track", |ui| {
                theme::rb_menu_style(ui);
                for d in devices {
                    let name = self.device_label(&d);
                    if ui.add_enabled(self.can_export(&d), egui::Button::new(name)).clicked() {
                        let req = rekordcraft_core::export::ExportRequest { track_ids: id.into_iter().collect(), ..Default::default() };
                        self.export_to(d, req);
                        ui.close();
                    }
                }
            });
        });
        ui.separator();
        let looping = self.player.looping().filter(|_| self.player.wave.is_some() && self.player.track_id == id);
        if ui.add_enabled(looping.is_some(), egui::Button::new("Export Loop As WAV")).clicked() {
            if let Some(l) = looping {
                self.export_loop_wav(l);
            }
            ui.close();
        }
        ui.separator();
        ui.menu_button("Active Loop Playback", |ui| {
            theme::rb_menu_style(ui);
            for (on, label) in [(true, "Enable"), (false, "Disable")] {
                if theme::menu_tick(ui, self.prefs.active_loop == on, true, label) {
                    self.prefs.active_loop = on;
                    self.save_prefs();
                    ui.close();
                }
            }
        });
        ui.separator();
        ui.menu_button("Click on the waveform for PLAY and CUE", |ui| {
            theme::rb_menu_style(ui);
            for (on, label) in [(true, "Enable"), (false, "Disable")] {
                if theme::menu_tick(ui, self.prefs.click_wave_cue == on, true, label) {
                    self.prefs.click_wave_cue = on;
                    self.save_prefs();
                    ui.close();
                }
            }
        });
    }

    /// A click or drag on the full waveform: play on from there.
    fn overview_clicked(&mut self, t: f64) {
        if self.deck.scrub.is_some() || self.deck.hold.is_some() {
            return;
        }
        self.player.seek(t);
    }

    /// Active Loop Playback: engage the track's active loop (the red loop icon) when playback
    /// runs into it.
    fn active_loop(&mut self, v: &View) {
        let prev = std::mem::replace(&mut self.deck.last_pos, v.pos);
        if !self.prefs.active_loop || !v.playing || v.looping.is_some() || self.deck.scrub.is_some() {
            return;
        }
        let Some((a, b)) = v.cues.iter().filter(|c| c.active_loop).find_map(|c| c.loop_end_ms.map(|e| (c.time_ms, e))) else {
            return;
        };
        let (a, b) = (f64::from(a) / 1000.0, f64::from(b) / 1000.0);
        // Crossed the loop's start in normal playback (not a jump).
        if prev < a && v.pos >= a && v.pos - prev < 0.5 {
            self.player.set_loop(Some((a, b)));
        }
    }

    /// Save the playing loop as a 16-bit stereo WAV file at the rate chosen in Preferences, and
    /// add it to the collection under the file's name.
    fn export_loop_wav(&mut self, range: (f64, f64)) {
        let Some(wave) = self.player.wave.clone() else { return };
        let title = self.deck.track_id.and_then(|id| self.lib.track(id)).map(|t| t.display_title()).unwrap_or_default();
        let name = format!("{} loop.wav", title.replace(['/', ':'], " ").trim());
        let Some(path) = rfd::FileDialog::new().add_filter("WAV", &["wav"]).set_file_name(&name).save_file() else { return };
        let out = loop_wav(&wave.samples, wave.rate, range, self.prefs.settings.loop_wav_rate);
        match std::fs::write(&path, out) {
            Ok(()) => self.loop_saved(&path),
            Err(e) => self.status = format!("Could not save the loop: {e}"),
        }
    }

    fn loop_saved(&mut self, path: &std::path::Path) {
        let mut added = self.lib.import_paths(&[path.to_path_buf()]);
        if let Some(t) = added.first().and_then(|id| self.lib.track_mut(*id)) {
            t.title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        } else {
            // Saved over a loop of the collection: it is analysed again.
            let file = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            added.extend(self.lib.track_by_path(&file));
        }
        for id in &added {
            self.waveform_cache.remove(id);
        }
        self.status = format!("Saved the loop to {}", path.display());
        self.save();
        if self.prefs.settings.auto_analyze {
            self.analyze(added);
        }
    }

    /// The GRID tab's row, laid out as rekordbox's: GRID EDIT (beat 1 here, BPM, TAP, shift,
    /// interval, ×2 / ½, grid from here, remove after, undo / redo, undo all, metronome, lock)
    /// and PHRASE EDIT (CUT, the phrase kind, CLEAR), each control at the same share of the
    /// waveform's width.
    pub(crate) fn grid_panel(&mut self, ui: &mut egui::Ui, v: &View) {
        let a = v.analysis.as_deref();
        let pos = v.pos;
        let band = ui.max_rect();
        let left = band.left() - (TAB_W + 10.0);
        let width = band.right() - left;
        let cy = band.top() + TAB_H;
        let row = RowPlacer::new(left, width, cy, band.left());
        let cells = self.grid_cells;
        let at = |frac: f32, w: f32, h: f32| match cells {
            Some(c) => c.place(frac),
            None => row.at(frac, w, h),
        };
        let child_rect = if cells.is_some() { band } else { egui::Rect::from_min_max(egui::pos2(left, band.top()), egui::pos2(band.right(), cy + 26.0)) };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(child_rect));
        let ui = &mut child;
        let has = a.is_some();
        let locked = self.grid_locked();
        let can_edit = has && !locked;
        let fine = ui.input(|i| i.modifiers.shift);
        let box_fill = Color32::from_gray(0x2a);
        let caption = |ui: &egui::Ui, frac: f32, text: &str| {
            // Over the control that follows it, wherever that control is pushed to.
            match cells {
                Some(c) => {
                    let col = if frac > 0.5 { 7.3 } else { 0.0 };
                    let x = c.rect(col, 0.0, 0).left();
                    let col_c = if frac > 0.5 { Color32::from_gray(0x80) } else { Color32::from_gray(0xd8) };
                    ui.painter().text(egui::pos2(x, c.o.y - c.row * 0.55), egui::Align2::LEFT_CENTER, text, theme::bold(c.font), col_c);
                }
                None => {
                    ui.painter().text(egui::pos2(row.x(frac), cy - 18.0), egui::Align2::LEFT_CENTER, text, theme::bold(9.5), Color32::from_gray(0xd8));
                }
            }
        };
        caption(ui, 0.0569, "GRID EDIT");
        let icon_color = |enabled: bool, hovered: bool| {
            if !enabled {
                Color32::from_gray(0x55)
            } else if hovered {
                Color32::WHITE
            } else {
                Color32::from_gray(0xe0)
            }
        };
        // One boxed icon button; returns true when clicked.
        let button = |ui: &mut egui::Ui, frac: f32, w: f32, icon: GridIcon, enabled: bool, boxed: bool, tip: &str, id: &str| -> bool {
            let rect = at(frac, w, 22.0);
            let r = if boxed {
                row_box(ui, rect, id, box_fill, enabled)
            } else {
                ui.interact(rect, ui.scope_id().with(id), if enabled { egui::Sense::click() } else { egui::Sense::hover() })
            };
            draw_grid_icon(ui.painter(), rect, icon, icon_color(enabled, r.hovered()));
            let clicked = enabled && pressed(ui, &r);
            r.on_hover_text(tip);
            clicked
        };

        if button(ui, 0.0569, 24.0, GridIcon::Downbeat, can_edit, true, "Move the first beat of the grid to the current position", "g-down") {
            self.grid_op(pos, |s, k, t| an::set_downbeat(s, k, t));
        }

        // BPM of the section being edited: drag or type.
        let section_bpm = a.map(|a| {
            let secs = a.sections();
            let k = match self.deck.grid_marker {
                Some(m) => secs.iter().position(|s| (s.start_ms - m * 1000.0).abs() < s.period_ms() * 0.5),
                None => None,
            }
            .unwrap_or_else(|| an::section_at(&secs, pos * 1000.0));
            secs.get(k).map_or(a.bpm, |s| s.bpm)
        });
        let bpm_rect = at(0.080, 50.0, 22.0);
        ui.painter().rect_filled(bpm_rect, 1.0, Color32::from_gray(0x10));
        let mut bpm = section_bpm.unwrap_or(0.0);
        let mut bpm_ui = ui.new_child(egui::UiBuilder::new().max_rect(bpm_rect));
        {
            let vis = bpm_ui.visuals_mut();
            for w in [&mut vis.widgets.inactive, &mut vis.widgets.hovered, &mut vis.widgets.active] {
                w.weak_bg_fill = Color32::TRANSPARENT;
                w.bg_fill = Color32::TRANSPARENT;
                w.bg_stroke = egui::Stroke::NONE;
            }
        }
        bpm_ui.add_enabled_ui(can_edit, |ui| {
            let r = ui
                .add_sized(bpm_rect.size(), egui::DragValue::new(&mut bpm).range(40.0..=300.0).speed(0.01).fixed_decimals(2))
                .on_hover_text("BPM of the grid here: drag or type");
            if r.changed() && section_bpm.is_some_and(|b| (b - bpm).abs() >= 0.005) {
                self.grid_op(pos, |s, k, t| an::set_section_bpm(s, k, t, bpm));
            }
        });

        // TAP: plain text, no box.
        let tap_rect = at(0.117, 24.0, 22.0);
        let tap = ui.interact(tap_rect, ui.scope_id().with("g-tap"), if can_edit { egui::Sense::click() } else { egui::Sense::hover() });
        ui.painter().text(tap_rect.center(), egui::Align2::CENTER_CENTER, "TAP", theme::bold(9.5), if tap.hovered() && can_edit { Color32::WHITE } else { Color32::from_gray(0x6a) });
        let now = ui.input(|i| i.time);
        if can_edit && pressed(ui, &tap) {
            self.tap(now, pos);
        }
        tap.on_hover_text("Set the BPM by tap interval");

        let step = if fine { 1.0 } else { 5.0 };
        if button(ui, 0.1378, 25.0, GridIcon::ShiftLeft, can_edit, true, "Shift the beat grid to the left", "g-sl") {
            self.grid_op(pos, |s, k, _| an::shift_sections(s, k, -step));
        }
        if button(ui, 0.1584, 25.0, GridIcon::ShiftRight, can_edit, true, "Shift the beat grid to the right", "g-sr") {
            self.grid_op(pos, |s, k, _| an::shift_sections(s, k, step));
        }
        let d = if fine { 0.1 } else { 0.01 };
        if button(ui, 0.179, 25.0, GridIcon::Wider, can_edit, true, "Widen the beat interval", "g-wide") {
            self.grid_op(pos, |s, k, t| {
                let b = s[k].bpm - d;
                an::set_section_bpm(s, k, t, b)
            });
        }
        if button(ui, 0.1988, 25.0, GridIcon::Narrower, can_edit, true, "Narrow the beat interval", "g-narrow") {
            self.grid_op(pos, |s, k, t| {
                let b = s[k].bpm + d;
                an::set_section_bpm(s, k, t, b)
            });
        }
        if button(ui, 0.2219, 25.0, GridIcon::Double, can_edit, true, "Double the BPM value", "g-x2") {
            self.grid_op(pos, |s, k, t| {
                let b = s[k].bpm * 2.0;
                an::set_section_bpm(s, k, t, b)
            });
        }
        if button(ui, 0.2409, 25.0, GridIcon::Half, can_edit, true, "Halve the BPM value", "g-half") {
            self.grid_op(pos, |s, k, t| {
                let b = s[k].bpm / 2.0;
                an::set_section_bpm(s, k, t, b)
            });
        }
        // Grid from here: lit yellow while it is set.
        let marking = self.deck.grid_marker.is_some();
        let fh = at(0.264, 25.0, 22.0);
        let r = row_box(ui, fh, "g-from", if marking { Color32::from_rgb(0xe0, 0xc0, 0x30) } else { box_fill }, can_edit);
        draw_grid_icon(ui.painter(), fh, GridIcon::FromHere, if marking { Color32::BLACK } else { icon_color(can_edit, r.hovered()) });
        if can_edit && r.clicked() {
            self.deck.grid_marker = if marking { None } else { a.map(|a| a.snap_to_beat(pos * 1000.0) / 1000.0) };
        }
        r.on_hover_text(if marking { "Adjust from the current position (click: whole track)" } else { "Adjust from the current position" });
        let sections = a.map_or(0, |a| a.sections().len());
        if button(ui, 0.2847, 21.0, GridIcon::RemoveAfter, can_edit && sections > 1, true, "Adjust over the whole track (remove the tempo changes after the playhead)", "g-after") {
            self.deck.grid_marker = None;
            self.grid_op(pos, |s, _, t| an::remove_sections_after(s, t));
        }
        if button(ui, 0.3094, 16.0, GridIcon::Undo, !locked && !self.deck.undo.is_empty(), false, "Undo", "g-undo") {
            self.grid_undo(false);
        }
        if button(ui, 0.3276, 16.0, GridIcon::Redo, !locked && !self.deck.redo.is_empty(), false, "Redo", "g-redo") {
            self.grid_undo(true);
        }
        // rekordbox's pair: the metronome on/off box, then its volume.
        let on = self.deck.metronome;
        let can = v.loaded && has;
        let mr = at(0.344, 22.0, 22.0);
        let r = row_box(ui, mr, "g-metro", if on && can { theme::ACCENT } else { box_fill }, can);
        draw_grid_icon(ui.painter(), mr, GridIcon::Metronome, if on && can { Color32::WHITE } else { icon_color(can, r.hovered()) });
        if can && r.clicked() {
            self.deck.metronome = !on;
        }
        r.on_hover_text("Metronome on/off");
        let level = self.prefs.settings.click_level.min(2);
        let vr = at(0.3639, 22.0, 22.0);
        let r = row_box(ui, vr, "g-metro-vol", box_fill, true);
        draw_grid_icon(ui.painter(), vr, GridIcon::MetronomeVolume(level), icon_color(true, r.hovered()));
        if r.clicked() {
            self.prefs.settings.click_level = (level + 1) % 3;
            crate::audio::CLICK_LEVEL.store(self.prefs.settings.click_level, std::sync::atomic::Ordering::Relaxed);
            self.save_prefs();
        }
        r.on_hover_text(format!("Metronome volume: {}", ["Small", "Middle", "Large"][level as usize]));
        // Lock.
        let lr = at(0.3837, 22.0, 22.0);
        let r = row_box(ui, lr, "g-lock", if locked { theme::ACCENT } else { box_fill }, has);
        draw_grid_icon(ui.painter(), lr, GridIcon::Lock(locked), icon_color(has, r.hovered()));
        if has && r.clicked() {
            if let Some(t) = self.deck.track_id.and_then(|id| self.lib.track_mut(id)) {
                t.grid_locked = !t.grid_locked;
            }
            self.save();
        }
        r.on_hover_text("Enable/disable functions (lock the beat grid)");

        // --- PHRASE EDIT -------------------------------------------------------------------
        caption(ui, 0.6213, "PHRASE EDIT");
        let beats = a.map_or(&[][..], |a| &a.beats[..]);
        let t_ms = pos * 1000.0;
        let beat = beats.iter().rposition(|b| f64::from(b.time_ms) <= t_ms + 1.0).unwrap_or(0);
        let bar = (0..=beat.min(beats.len().saturating_sub(1))).rev().find(|&i| beats.get(i).is_some_and(|b| b.number == 1)).unwrap_or(beat);
        let phrases = a.and_then(|a| a.phrases.clone());
        let cur = phrases.as_ref().and_then(|p| p.phrases.iter().rposition(|x| x.beat <= beat));
        let mood = phrases.as_ref().map_or(Mood::High, |p| p.mood);
        let text_btn = |ui: &mut egui::Ui, rect: egui::Rect, label: &str, enabled: bool, id: &str| -> egui::Response {
            let r = row_box(ui, rect, id, box_fill, enabled);
            let c = if !enabled { Color32::from_gray(0x55) } else if r.hovered() { Color32::WHITE } else { Color32::from_gray(0xe0) };
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::bold(10.0), c);
            r
        };
        let can_cut = phrases.as_ref().is_some_and(|p| !p.phrases.iter().any(|x| x.beat == bar) && bar < p.end_beat);
        let r = text_btn(ui, at(0.623, 50.0, 22.0), "CUT", can_cut, "p-cut").on_hover_text("Start a new phrase at the bar under the playhead");
        if can_cut && r.clicked() {
            self.edit_phrases(|_, p| {
                if let Some(p) = p {
                    let i = p.phrases.iter().rposition(|x| x.beat < bar).map_or(0, |i| i + 1);
                    let (kind, variant) = p.phrases.get(i.saturating_sub(1)).map_or((Kind::Intro, 1), |x| (x.kind, x.variant));
                    p.phrases.insert(i, Phrase { beat: bar, kind, variant });
                }
            });
        }
        // The kind of the phrase at the playhead; the menu also holds the mood and detection.
        let dd = at(0.660, 80.0, 22.0);
        let cur_phrase = cur.and_then(|i| phrases.as_ref().map(|p| p.phrases[i]));
        ui.painter().rect_filled(dd, 1.0, box_fill);
        let enabled_dd = phrases.is_some() || has;
        let label = cur_phrase.map(|x| x.label(mood)).unwrap_or_default();
        ui.painter().text(egui::pos2(dd.left() + 8.0, dd.center().y), egui::Align2::LEFT_CENTER, label, theme::bold(10.0), Color32::from_gray(0xe0));
        let chev = egui::pos2(dd.right() - 10.0, dd.center().y);
        ui.painter().line_segment([chev + Vec2::new(-3.5, -1.5), chev + Vec2::new(0.0, 2.0)], egui::Stroke::new(1.2, Color32::from_gray(if enabled_dd { 0xc0 } else { 0x55 })));
        ui.painter().line_segment([chev + Vec2::new(0.0, 2.0), chev + Vec2::new(3.5, -1.5)], egui::Stroke::new(1.2, Color32::from_gray(if enabled_dd { 0xc0 } else { 0x55 })));
        let dd_resp = ui.interact(dd, ui.scope_id().with("p-kind"), if enabled_dd { egui::Sense::click() } else { egui::Sense::hover() });
        let mut set_kind: Option<(Kind, u8)> = None;
        let mut set_mood: Option<Mood> = None;
        let mut redetect = false;
        egui::Popup::menu(&dd_resp).show(|ui| {
            ui.set_min_width(140.0);
            if cur.is_some() {
                for k in phrase_kinds(mood) {
                    for v in 1..=k.variants(mood) {
                        let item = Phrase { beat: 0, kind: k, variant: v };
                        let on = cur_phrase.is_some_and(|c| c.kind == k && c.variant.max(1) == v);
                        if ui.selectable_label(on, item.label(mood)).clicked() {
                            set_kind = Some((k, v));
                        }
                    }
                }
                ui.separator();
            }
            ui.label(RichText::new("Mood").color(theme::DIM).size(11.0));
            for (m, name) in [(Mood::High, "High"), (Mood::Mid, "Mid")] {
                if ui.radio(mood == m, name).clicked() && mood != m {
                    set_mood = Some(m);
                }
            }
            ui.separator();
            if ui.button("Detect again").on_hover_text("Throw away the phrase edits and detect the phrases again").clicked() {
                redetect = true;
            }
        });
        if let (Some(i), Some((k, v))) = (cur, set_kind) {
            self.edit_phrases(|_, p| {
                if let Some(p) = p {
                    p.phrases[i].kind = k;
                    p.phrases[i].variant = v;
                }
            });
        }
        if let Some(m) = set_mood {
            self.edit_phrases(|_, p| {
                if let Some(p) = p {
                    p.mood = m;
                    let kinds = phrase_kinds(m);
                    for x in &mut p.phrases {
                        if !kinds.contains(&x.kind) {
                            x.kind = match x.kind {
                                Kind::Verse(n) if n % 2 == 0 => Kind::Down,
                                Kind::Verse(_) => Kind::Up,
                                Kind::Bridge => Kind::Down,
                                Kind::Up => Kind::Verse(1),
                                Kind::Down => Kind::Bridge,
                                k => k,
                            };
                        }
                        x.variant = x.variant.clamp(1, x.kind.variants(m));
                    }
                }
            });
        }
        if redetect {
            self.edit_phrases(|a, p| *p = rekordcraft_core::phrase::detect(a));
        }
        let can_clear = cur.is_some_and(|i| i > 0);
        let r = text_btn(ui, at(0.722, 44.0, 22.0), "CLEAR", can_clear, "p-clear").on_hover_text("Join the phrase at the playhead to the one before");
        if can_clear && r.clicked() {
            let i = cur.unwrap();
            self.edit_phrases(|_, p| {
                if let Some(p) = p {
                    p.phrases.remove(i);
                }
            });
        }

        if cells.is_none() {
            self.q_and_menu(ui, band.right(), cy);
        }
    }
}

/// Phrase kinds offered for a mood, in rekordbox's order.
fn phrase_kinds(mood: Mood) -> Vec<Kind> {
    match mood {
        Mood::High => vec![Kind::Intro, Kind::Up, Kind::Down, Kind::Chorus, Kind::Outro],
        Mood::Mid => {
            let mut v = vec![Kind::Intro];
            v.extend((1..=6).map(Kind::Verse));
            v.extend([Kind::Bridge, Kind::Chorus, Kind::Outro]);
            v
        }
    }
}

impl App {
    /// Change the loaded track's phrases and store them (they go to the device as `PSSI`).
    fn edit_phrases(&mut self, f: impl FnOnce(&Analysis, &mut Option<Phrases>)) {
        let Some(id) = self.deck.track_id else { return };
        let Some(a) = self.analysis_for(id) else { return };
        let mut a = (*a).clone();
        let mut p = a.phrases.take();
        f(&a, &mut p);
        a.phrases = p;
        self.waveform_cache.insert(id, Arc::new(a));
        self.persist_grid();
    }
}

/// True in the frame the primary button goes down on `r` (deck buttons act on press, like
/// hardware, not on release).
pub(crate) fn pressed(ui: &egui::Ui, r: &egui::Response) -> bool {
    let down = r.is_pointer_button_down_on();
    let key = r.id.with("was-down");
    let was = ui.ctx().data_mut(|d| std::mem::replace(d.get_temp_mut_or(key, false), down));
    // A quick tap can press and release within one frame: count the click as a press then.
    (down && !was) || (r.clicked() && !was)
}

fn fmt_beats(b: f32) -> String {
    if b >= 1.0 {
        format!("{}", b as u32)
    } else {
        format!("1/{}", (1.0 / b).round() as u32)
    }
}

impl Deck {
    fn apply_tempo(&self, player: &crate::audio::Player) {
        let keylock = &player.controls().keylock;
        if keylock.get_bool() != self.master_tempo {
            crate::audio::engine().set(keylock, self.master_tempo as u8 as f64);
        }
        player.set_speed(self.tempo * self.bend);
    }
}

#[test]
fn export_master_tempo_controls_keylock() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    crate::audio::init_offline();
    let player = crate::audio::Player::deck(2);
    let mut deck = Deck { master_tempo: true, ..Default::default() };
    deck.apply_tempo(&player);
    assert!(player.controls().keylock.get_bool());
    deck.master_tempo = false;
    deck.apply_tempo(&player);
    assert!(!player.controls().keylock.get_bool());
}

#[test]
fn export_reference_geometry() {
    assert_eq!(DECK_H, 255.0);
    assert_eq!(HEADER_H + DETAIL_H + 2.0 * TAB_H, DECK_H);
}

#[test]
fn audit_manual_out_keeps_loop_for_reloop_and_auto() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    app.deck.loop_manual = true;
    app.deck.loop_in = Some(1.0);
    let v = View {
        track: None, analysis: None, cues: vec![], pos: 65.0, dur: 100.0,
        looping: None, loop_marks: None, playing: false, loaded: true,
    };
    let ctx = egui::Context::default();
    // OUT is in the middle of the manual loop controls.
    let pos = egui::pos2(1088.0, 24.0);
    for pressed in [false, true, false] {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 60.0))),
            events: vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
            }],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.cue_loop_row(ui, &v)).textures_delta.clear();
    }
    assert!(app.deck.loop_in.is_none());
    assert_eq!(app.deck.last_loop, Some((1.0, 65.0)));
    assert_eq!(app.deck.loop_beats, 128.0);
}

#[test]
fn parity_export_load_starts_on_first_grid_beat_with_controller_auto_cue_off() {
    let mut app = App::test_app();
    app.prefs.mode = crate::perform::Mode::Export;
    app.prefs.settings.auto_cue = Some([false; 4]);
    let id = app.lib.add_track(rekordcraft_core::library::Track { path: "test.mp3".into(), rekordbox_grid: true, cues: vec![Cue::point(0, 1800)], ..Default::default() });
    let mut a = Analysis::default();
    assert_eq!(app.auto_cue_point(1, id, Some(&a)), 0.0);
    a.beats.push(Beat { time_ms: 375, number: 2, tempo: 12500 });
    assert_eq!(app.auto_cue_point(1, id, Some(&a)), 0.375);
    app.prefs.mode = crate::perform::Mode::Performance;
    assert_eq!(app.auto_cue_point(1, id, Some(&a)), 0.0);
}

#[test]
fn parity_default_auto_loop_is_four_beats() {
    assert_eq!(Deck::default().loop_beats, 4.0);
}

#[test]
fn deck_clock_cuts_tenths_as_rekordbox() {
    // Read off rekordbox 7: positions 74, 103 and 371 ms, and what is left of a 329.063 s track.
    assert_eq!(fmt_clock(0.074), "00:00.0");
    assert_eq!(fmt_clock(0.103), "00:00.1");
    assert_eq!(fmt_clock(0.371), "00:00.3");
    assert_eq!(fmt_clock(329.063 - 0.074), "05:28.9");
    assert_eq!(fmt_clock(59.97), "00:59.9");
    assert_eq!(fmt_clock(0.1 + 0.2), "00:00.3");
    assert_eq!(fmt_clock(60.0), "01:00.0");
}

/// The seconds `a..b` of stereo `samples` as a 16-bit WAV file at `rate`.
fn loop_wav(samples: &[f32], from: u32, (a, b): (f64, f64), rate: u32) -> Vec<u8> {
    let r = f64::from(rate);
    let end = (samples.len() / 2) as f64 / f64::from(from);
    let frame = |t: f64| (t.clamp(0.0, end) * r).round() as usize;
    let (i0, i1) = (frame(a), frame(b));
    let part = if from == rate { samples[i0 * 2..i1.max(i0) * 2].to_vec() } else { crate::stems::resample(samples, 0, r / f64::from(from), i0..i1) };
    let bytes = part.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for x in part {
        out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

#[test]
fn a_loop_is_saved_at_the_chosen_rate_and_joins_the_collection() {
    let tone = |rate: u32, k: usize| (k as f64 / f64::from(rate) * 1000.0 * std::f64::consts::TAU).sin() * 0.5;
    let samples: Vec<f32> = (0..88_200).flat_map(|k| [tone(44_100, k) as f32, 0.25]).collect();
    for rate in [48_000, 44_100] {
        let wav = loop_wav(&samples, 44_100, (0.5, 1.0), rate);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), rate);
        let pcm: Vec<f64> = wav[44..].chunks(2).map(|b| f64::from(i16::from_le_bytes([b[0], b[1]])) / 32767.0).collect();
        assert_eq!(pcm.len(), rate as usize, "half a second of stereo");
        for (k, s) in pcm.chunks(2).enumerate() {
            let want = tone(rate, k + rate as usize / 2);
            assert!((s[0] - want).abs() < 0.002 && (s[1] - 0.25).abs() < 0.002, "{rate} Hz, frame {k}: {s:?}, not {want}");
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
    app.prefs.settings.auto_analyze = false;
    let path = dir.path().join("Song break.wav");
    std::fs::write(&path, loop_wav(&samples, 44_100, (0.0, 1.5), 48_000)).unwrap();
    app.loop_saved(&path);
    app.loop_saved(&path);
    assert_eq!(app.lib.tracks.len(), 1, "saved over: still one track");
    assert_eq!((app.lib.tracks[0].title.as_str(), app.lib.tracks[0].sample_rate), ("Song break", 48_000));
}
