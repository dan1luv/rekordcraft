//! The 2 PLAYER layout as rekordbox draws it: player A on top (title, overview, controls),
//! one enlarged waveform in the middle with A above the centre line and B below it, player B
//! at the bottom (controls, overview, title). CUE / PLAY of both players and a vertical
//! crossfader on the left, each player's cue list on the right. DUAL PLAYER is the same with
//! more on the left and in the titles (see `dual`).
//!
//! Places are measured from rekordbox screenshots (points from the panel's corners).

use super::*;
use crate::waveform::{GridView, Half};

/// Panel height, left column, right column, zoom column.
const H: f32 = 410.0;
pub(super) const LW: f32 = 76.0;
const SW: f32 = 208.0;
const OV_H: f32 = 33.0;
const ROW_H: f32 = 25.0;
/// The shared enlarged waveform, top and bottom.
const DETAIL: (f32, f32) = (135.0, 275.0);

const PANEL: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
pub(super) const BOX: Color32 = Color32::from_rgb(0x28, 0x28, 0x28);
pub(super) const BLUE: Color32 = Color32::from_rgb(0x14, 0x73, 0xe9);

/// Where one player's parts sit (y from the panel top).
pub(super) struct Place {
    pub(super) art_y: f32,
    pub(super) title_y: f32,
    pub(super) info_y: f32,
    pub(super) sync_y: f32,
    pub(super) master_y: f32,
    pub(super) ov_y: f32,
    pub(super) row_y: f32,
    pub(super) cue_y: f32,
    pub(super) play_y: f32,
    /// The cue list on the right: first row top, tabs centre.
    pub(super) list_y: f32,
    pub(super) tabs_y: f32,
}

pub(super) const PLACE_A: Place = Place {
    art_y: 6.0,
    title_y: 15.0,
    info_y: 34.0,
    sync_y: 13.5,
    master_y: 34.0,
    ov_y: 48.0,
    row_y: 102.0,
    cue_y: 73.0,
    play_y: 123.0,
    list_y: 6.0,
    tabs_y: 186.0,
};

pub(super) const PLACE_B: Place = Place {
    art_y: 362.0,
    title_y: 375.0,
    info_y: 394.0,
    sync_y: 373.0,
    master_y: 394.0,
    ov_y: 311.0,
    row_y: 282.0,
    cue_y: 289.0,
    play_y: 338.0,
    list_y: 212.0,
    tabs_y: 390.0,
};

/// Sizes of a cue list (1 PLAYER and 2 PLAYER differ).
pub(super) struct CueListStyle {
    pub row_h: f32,
    pub tab_h: f32,
    pub font: f32,
    pub margin: f32,
    /// Fill of the tabs that are not selected.
    pub tab_fill: Color32,
}

/// rekordbox names the players A and B.
pub fn deck_letter(n: u8) -> char {
    if n == 2 {
        'B'
    } else {
        'A'
    }
}

/// Icons of the 2 PLAYER control row.
#[derive(Clone, Copy)]
enum RowIcon {
    JumpBack,
    JumpFwd,
    CueMark,
    Minus,
    Plus,
    BendDown,
    BendUp,
}

fn draw_row_icon(p: &egui::Painter, r: egui::Rect, icon: RowIcon, c: Color32) {
    let o = r.center();
    let v = |x: f32, y: f32| o + Vec2::new(x, y);
    let st = egui::Stroke::new(1.5, c);
    let bars = |x0: f32| {
        for i in 0..3 {
            let x = x0 + i as f32 * 3.0;
            p.rect_filled(egui::Rect::from_min_size(v(x, -5.0), Vec2::new(1.6, 10.0)), 0.0, c);
        }
    };
    match icon {
        RowIcon::JumpBack => {
            p.add(egui::Shape::convex_polygon(vec![v(-7.0, 0.0), v(-4.0, -2.5), v(-4.0, 2.5)], c, egui::Stroke::NONE));
            bars(-2.5);
        }
        RowIcon::JumpFwd => {
            bars(-5.5);
            p.add(egui::Shape::convex_polygon(vec![v(7.0, 0.0), v(4.0, -2.5), v(4.0, 2.5)], c, egui::Stroke::NONE));
        }
        RowIcon::CueMark => {
            p.rect_filled(egui::Rect::from_center_size(o, Vec2::new(2.0, 10.0)), 0.0, Color32::from_rgb(0xe8, 0x20, 0x20));
            p.rect_filled(egui::Rect::from_center_size(v(0.0, 4.0), Vec2::new(2.0, 2.0)), 0.0, Color32::WHITE);
        }
        RowIcon::Minus => {
            p.line_segment([v(-5.0, 0.0), v(5.0, 0.0)], egui::Stroke::new(2.0, c));
        }
        RowIcon::Plus => {
            p.line_segment([v(-5.0, 0.0), v(5.0, 0.0)], egui::Stroke::new(2.0, c));
            p.line_segment([v(0.0, -5.0), v(0.0, 5.0)], egui::Stroke::new(2.0, c));
        }
        RowIcon::BendDown | RowIcon::BendUp => {
            // A flat line with a slanted end: slow down (left end up) / speed up (right end up).
            let s = if matches!(icon, RowIcon::BendDown) { -1.0 } else { 1.0 };
            p.line_segment([v(-8.0, 2.0), v(8.0, 2.0)], egui::Stroke::new(2.0, c));
            p.line_segment([v(4.0 * s, 2.0), v(8.0 * s, -2.0)], st);
        }
    }
}

/// A dark box button of the control row with a text label.
pub(super) fn text_box(ui: &mut egui::Ui, rect: egui::Rect, id: &str, label: &str, fill: Color32, enabled: bool) -> egui::Response {
    let r = row_box(ui, rect, id, fill, enabled);
    let c = if enabled { Color32::WHITE } else { Color32::from_gray(0x60) };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::bold(9.5), c);
    r
}

fn icon_box(ui: &mut egui::Ui, rect: egui::Rect, id: &str, icon: RowIcon, fill: Option<Color32>, enabled: bool) -> egui::Response {
    let r = match fill {
        Some(f) => row_box(ui, rect, id, f, enabled),
        None => ui.interact(rect, ui.scope_id().with(id), if enabled { egui::Sense::click() } else { egui::Sense::hover() }),
    };
    let c = if !enabled {
        Color32::from_gray(0x60)
    } else if r.hovered() {
        Color32::WHITE
    } else {
        Color32::from_gray(0xe0)
    };
    draw_row_icon(ui.painter(), rect, icon, c);
    r
}

impl App {
    /// The engine's crossfader follows the one on screen (2 PLAYER and DUAL PLAYER
    /// only; centred otherwise, so one deck plays at full level). Deck 1 is on its left, deck 2 on its right.
    pub fn apply_gains(&self) {
        let two = self.prefs.player_layout.two();
        crate::audio::set_crossfader(if two { self.xfader } else { 0.5 });
    }

    pub fn two_player(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, H), egui::Sense::hover());
        let dual = self.prefs.player_layout == PlayerLayout::Dual;
        let left = if dual { LW + dual::MIXER_W } else { LW };
        let center = egui::Rect::from_min_max(egui::pos2(rect.left() + left, rect.top()), egui::pos2(rect.right() - SW, rect.bottom()));
        {
            let p = ui.painter();
            p.rect_filled(rect, 0.0, Color32::BLACK);
            p.rect_filled(egui::Rect::from_min_max(rect.min, egui::pos2(center.left(), rect.bottom())), 0.0, PANEL);
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(center.right(), rect.top()), rect.max), 0.0, PANEL);
            // The seam between the two cue lists.
            let y = rect.top() + 205.0;
            p.line_segment([egui::pos2(center.right(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(2.0, Color32::from_gray(0x0a)));
            if dual {
                let x = rect.left() + LW;
                p.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], egui::Stroke::new(2.0, Color32::BLACK));
            }
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let ui = &mut child;
        for n in [1u8, 2] {
            let place = match (dual, n) {
                (false, 1) => &PLACE_A,
                (false, _) => &PLACE_B,
                (true, 1) => &dual::PLACE_A,
                (true, _) => &dual::PLACE_B,
            };
            let press = ui.push_id(("two", n), |ui| self.with_deck(n, |s| s.two_deck(ui, rect, center, n, place))).inner;
            if let Some(press) = press {
                self.player_pressed(n, press);
            }
        }
        if dual {
            self.dual_key_sync();
            self.dual_control_button(ui, rect);
        }
        self.two_zoom(ui, rect, center);
        self.crossfader(ui, rect);
        let mid = rect.top() + DETAIL.0 + (DETAIL.1 - DETAIL.0) / 2.0;
        self.deck_drop(ui, egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), mid)), 1);
        self.deck_drop(ui, egui::Rect::from_min_max(egui::pos2(rect.left(), mid), rect.max), 2);
    }

    /// Zoom in / RST / zoom out, for both players' waveforms.
    fn two_zoom(&mut self, ui: &mut egui::Ui, rect: egui::Rect, center: egui::Rect) {
        let x = center.left() + 14.0;
        let zin = egui::Rect::from_center_size(egui::pos2(x, rect.top() + 176.0), Vec2::splat(18.0));
        let rst = egui::Rect::from_center_size(egui::pos2(x, rect.top() + 203.0), Vec2::new(24.0, 14.0));
        let zout = egui::Rect::from_center_size(egui::pos2(x, rect.top() + 228.0), Vec2::splat(18.0));
        let mut zoom = None;
        let r = ui.interact(zin, ui.scope_id().with("two-zin"), egui::Sense::click()).on_hover_text("Zoom in");
        draw_icon(ui.painter(), zin, Icon::ZoomIn, if r.hovered() { Color32::WHITE } else { Color32::from_gray(0xc8) });
        if r.clicked() {
            zoom = Some(self.deck.visible_s * 0.75);
        }
        let r = ui.interact(rst, ui.scope_id().with("two-rst"), egui::Sense::click()).on_hover_text("Reset zoom");
        ui.painter().text(rst.center(), egui::Align2::CENTER_CENTER, "RST", egui::FontId::proportional(9.0), if r.hovered() { Color32::WHITE } else { Color32::from_gray(0xc8) });
        if r.clicked() {
            zoom = Some(4.0);
        }
        let r = ui.interact(zout, ui.scope_id().with("two-zout"), egui::Sense::click()).on_hover_text("Zoom out");
        draw_icon(ui.painter(), zout, Icon::ZoomOut, if r.hovered() { Color32::WHITE } else { Color32::from_gray(0xc8) });
        if r.clicked() {
            zoom = Some(self.deck.visible_s / 0.75);
        }
        if let Some(z) = zoom {
            let z = z.clamp(1.0, 64.0);
            self.deck.visible_s = z;
            self.other_deck.visible_s = z;
        }
        // rekordbox's chain at the right, between the two waveforms; dark behind, to show over them.
        let link = egui::pos2(center.right() - 16.0, rect.top() + 203.0);
        ui.painter().circle_filled(link, 9.0, Color32::from_black_alpha(0xc8));
        ui.painter().circle_stroke(link, 9.0, egui::Stroke::new(1.0, Color32::from_gray(0x50)));
        self.matching_button(ui, link, 1.0);
    }

    /// The vertical crossfader between A (top) and B (bottom); double-click centres it.
    fn crossfader(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let x = if self.prefs.player_layout == PlayerLayout::Dual { rect.left() + LW + dual::MIXER_W / 2.0 } else { rect.left() + 38.0 };
        let (top, bottom) = (rect.top() + 180.0, rect.top() + 234.0);
        let p = ui.painter();
        p.text(egui::pos2(x, rect.top() + 166.0), egui::Align2::CENTER_CENTER, "A", egui::FontId::proportional(9.0), Color32::from_gray(0xb0));
        p.text(egui::pos2(x, rect.top() + 247.0), egui::Align2::CENTER_CENTER, "B", egui::FontId::proportional(9.0), Color32::from_gray(0xb0));
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(x - 1.0, top), egui::pos2(x + 1.0, bottom)), 0.0, Color32::from_gray(0x32));
        let area = egui::Rect::from_min_max(egui::pos2(x - 16.0, top - 4.0), egui::pos2(x + 16.0, bottom + 4.0));
        let r = ui.interact(area, ui.scope_id().with("xfader"), egui::Sense::click_and_drag());
        if r.dragged() {
            if let Some(pos) = r.interact_pointer_pos() {
                self.xfader = ((pos.y - top) / (bottom - top)).clamp(0.0, 1.0);
            }
        }
        if r.double_clicked() {
            self.xfader = 0.5;
        }
        let y = top + self.xfader * (bottom - top);
        let c = if r.hovered() || r.dragged() { Color32::from_gray(0x80) } else { Color32::from_gray(0x66) };
        ui.painter().rect_filled(egui::Rect::from_center_size(egui::pos2(x, y), Vec2::new(29.0, 4.0)), 0.0, c);
        r.on_hover_text("Crossfader: drag towards A or B, double-click to centre");
    }

    /// One player of the 2 PLAYER or DUAL PLAYER layout (the one in `self.deck` /
    /// `self.player`). Returns the button pressed on its left: with DUAL CONTROL it is for
    /// both players.
    fn two_deck(&mut self, ui: &mut egui::Ui, rect: egui::Rect, center: egui::Rect, n: u8, pl: &Place) -> Option<dual::Press> {
        let dual = self.prefs.player_layout == PlayerLayout::Dual;
        let mut press = None;
        let round = if dual { 34.0 } else { 40.0 };
        // BEAT SYNC: follow the MASTER player's tempo.
        if self.deck.sync && !self.deck.tempo_master && self.other_deck.tempo_master {
            let own = self.deck.track_id.and_then(|id| self.lib.track(id)).map(|t| f64::from(t.bpm)).unwrap_or(0.0);
            let other = self.other_deck.track_id.and_then(|id| self.lib.track(id)).map(|t| f64::from(t.bpm)).unwrap_or(0.0);
            if own > 0.0 && other > 0.0 {
                self.deck.tempo = other * self.other_deck.tempo / own;
            }
        }
        let v = self.deck_view(ui);
        // The first player to play becomes MASTER when there is none.
        if v.playing && !self.deck.tempo_master && !self.other_deck.tempo_master {
            self.deck.tempo_master = true;
        }
        let top = rect.top();
        let enabled = v.loaded;

        // --- Left: CUE and PLAY -------------------------------------------------------------
        let held_cue = matches!(self.deck.hold, Some(Hold::Cue { .. }));
        let at_cue = (v.pos - self.deck.cue_point).abs() < 0.03;
        let lit = v.loaded && (!v.playing && at_cue || held_cue);
        let cue_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + LW / 2.0, top + pl.cue_y), Vec2::new(LW, round));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(cue_rect));
        let r = round_button_sized(&mut c, round, v.loaded, theme::CUE, lit, RoundLabel::Text("CUE"));
        if v.loaded && pressed(ui, &r) && self.deck.hold.is_none() {
            press = Some(dual::Press::Cue);
        }
        let playing = v.playing && !held_cue;
        let play_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + LW / 2.0, top + pl.play_y), Vec2::new(LW, round));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(play_rect));
        let r = round_button_sized(&mut c, round, v.loaded, theme::PLAY, playing, RoundLabel::PlayPause(playing));
        if v.loaded && r.clicked() {
            press = Some(dual::Press::Play);
        }
        if dual {
            press = self.dual_left(ui, rect, n, &v).or(press);
        }

        // --- Header: artwork, title, times, key, BPM, BEAT SYNC / MASTER ---------------------
        let cl = center.left();
        let cr = center.right();
        let art = egui::Rect::from_min_size(egui::pos2(cl + 7.0, top + pl.art_y), Vec2::splat(36.0));
        match v.track.as_ref().and_then(|t| self.artwork_texture(ui.ctx(), t.id)) {
            Some(tex) => {
                ui.painter().image(tex.id(), art, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => {
                ui.painter().rect_filled(art, 0.0, Color32::from_gray(0x1a));
                ui.painter().circle_filled(art.center(), 13.0, Color32::from_gray(0x24));
                ui.painter().circle_filled(art.center(), 3.0, Color32::from_gray(0x1a));
            }
        }
        self.eject_button(ui, art, &v);
        if dual {
            self.dual_title(ui, center, top + pl.title_y, top + pl.info_y, &v);
        } else if let Some(t) = &v.track {
            let clip = egui::Rect::from_min_max(egui::pos2(cl + 52.0, top + pl.title_y - 12.0), egui::pos2(cr - 90.0, top + pl.title_y + 12.0));
            ui.painter().with_clip_rect(clip).text(egui::pos2(cl + 52.0, top + pl.title_y), egui::Align2::LEFT_CENTER, t.display_title(), theme::bold(16.0), Color32::WHITE);
        }
        let iy = top + pl.info_y;
        let p = ui.painter();
        for off in [376.0, 237.0, 180.0].into_iter().filter(|_| !dual) {
            p.rect_filled(egui::Rect::from_center_size(egui::pos2(cr - off, iy), Vec2::new(1.0, 15.0)), 0.0, Color32::from_gray(0x62));
        }
        if dual {
        } else if v.track.is_some() {
            let bpm = v.analysis.as_ref().map(|a| a.bpm_at(v.pos * 1000.0)).or(v.track.as_ref().map(|t| t.bpm)).unwrap_or(0.0) * self.deck.tempo as f32;
            let key = v.track.as_ref().map(|t| self.key_display(&t.key)).unwrap_or_default();
            let f = egui::FontId::proportional(13.0);
            p.text(egui::pos2(cr - 329.0, iy), egui::Align2::CENTER_CENTER, format!("-{}", fmt_clock(v.dur - v.pos)), f.clone(), Color32::WHITE);
            p.text(egui::pos2(cr - 275.0, iy), egui::Align2::CENTER_CENTER, fmt_clock(v.pos), f.clone(), Color32::from_gray(0x70));
            p.text(egui::pos2(cr - 207.0, iy), egui::Align2::CENTER_CENTER, if key.is_empty() { "-".to_string() } else { key }, f.clone(), Color32::WHITE);
            p.text(egui::pos2(cr - 140.0, iy), egui::Align2::CENTER_CENTER, format_bpm(bpm), f, Color32::WHITE);
        } else {
            // An empty deck shows its clocks at zero, dimmed.
            let f = egui::FontId::proportional(13.0);
            p.text(egui::pos2(cr - 329.0, iy), egui::Align2::CENTER_CENTER, format!("-{}", fmt_clock(0.0)), f.clone(), Color32::from_gray(0x50));
            p.text(egui::pos2(cr - 275.0, iy), egui::Align2::CENTER_CENTER, fmt_clock(0.0), f, Color32::from_gray(0x50));
        }
        if self.player.is_loading() {
            p.text(egui::pos2(cl + 52.0, top + pl.info_y), egui::Align2::LEFT_CENTER, "Loading…", egui::FontId::proportional(11.0), theme::DIM);
        }
        let sync = egui::Rect::from_center_size(egui::pos2(cr - 43.0, top + pl.sync_y), Vec2::new(66.0, 15.0));
        let r = text_box(ui, sync, "beat-sync", "BEAT SYNC", if self.deck.sync { BLUE } else { BOX }, true)
            .on_hover_text("Follow the MASTER player's tempo (and line up the beats)");
        if r.clicked() {
            self.deck.sync = !self.deck.sync;
            if self.deck.sync {
                self.align_to_other();
            }
        }
        let master = egui::Rect::from_center_size(egui::pos2(cr - 43.0, top + pl.master_y), Vec2::new(66.0, 15.0));
        let r = ui.interact(master, ui.scope_id().with("tempo-master"), egui::Sense::click()).on_hover_text("Make this player the tempo MASTER");
        let on = self.deck.tempo_master;
        let p = ui.painter();
        p.rect_filled(master, 2.0, Color32::BLACK);
        let edge = if on { Color32::from_rgb(0x6a, 0x9c, 0xf0) } else if r.hovered() { Color32::from_gray(0xa0) } else { Color32::from_gray(0x70) };
        p.rect_stroke(master, 2.0, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        p.text(master.center(), egui::Align2::CENTER_CENTER, "MASTER", theme::bold(9.5), if on { Color32::WHITE } else { Color32::from_gray(0xc0) });
        if r.clicked() {
            self.deck.tempo_master = true;
            self.other_deck.tempo_master = false;
            self.deck.sync = false;
        }

        // --- Overview ----------------------------------------------------------------------
        let ov = egui::Rect::from_min_max(egui::pos2(cl + 6.0, top + pl.ov_y), egui::pos2(cr - 10.0, top + pl.ov_y + OV_H));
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
        // Phrases under the overview, as in 1 PLAYER (both players have room there).
        if let Some(a) = v.analysis.as_deref().filter(|_| self.prefs.settings.phrase_overview) {
            let strip = egui::Rect::from_min_max(egui::pos2(ov.left(), ov.bottom() + 3.0), egui::pos2(ov.right(), ov.bottom() + 13.0));
            waveform::phrase_strip(&ui.painter().with_clip_rect(strip), strip, a);
        }

        // --- Enlarged waveform: A above the centre line, B below -------------------------------
        // As rekordbox, the waveform runs under the zoom buttons, so the playhead sits at the
        // centre of the deck.
        let detail = egui::Rect::from_min_max(egui::pos2(cl + 6.0, top + DETAIL.0), egui::pos2(cr, top + DETAIL.1));
        let half = if n == 1 { Half::Top } else { Half::Bottom };
        // The vocals, at the outer edge of each player's half.
        let vocals = self.prefs.settings.vocal_enlarged && {
            let other = self.other_deck.track_id.and_then(|id| self.analysis_for(id));
            waveform::has_vocal(v.analysis.as_deref()) || waveform::has_vocal(other.as_deref())
        };
        let detail = if vocals {
            if let Some(a) = v.analysis.as_deref().filter(|a| waveform::has_vocal(Some(a))) {
                let y = if n == 1 { detail.top() } else { detail.bottom() - waveform::VOCAL_H };
                let strip = egui::Rect::from_min_size(egui::pos2(detail.left(), y), Vec2::new(detail.width(), waveform::VOCAL_H));
                let half = f64::from(self.deck.visible_s) / 2.0;
                waveform::vocal_strip(ui.painter(), strip, a, v.pos - half, v.pos + half);
            }
            detail.shrink2(Vec2::new(0.0, waveform::VOCAL_H))
        } else {
            detail
        };
        let input = waveform::detail(
            ui,
            detail.size(),
            v.analysis.as_deref(),
            v.pos,
            self.deck.visible_s,
            &v.cues,
            v.track.as_ref().map(|_| self.deck.cue_point),
            v.loop_marks,
            self.prefs.wave_color(),
            &GridView { editing: false, marker: None, area: Some((detail, half)), count: self.prefs.beat_count, phrases: self.prefs.settings.phrase_enlarged, perf: false, at: 0.5, still: None, no_beats: false, clicks: self.prefs.click_wave_cue },
            wave.as_deref(),
        );
        self.detail_input(input, &v);

        // --- Control row ---------------------------------------------------------------------
        self.two_row(ui, center, top + pl.row_y, &v, enabled);

        // --- Cue list --------------------------------------------------------------------------
        self.cue_list(
            ui,
            egui::Rect::from_min_max(egui::pos2(center.right(), top), rect.max),
            top + pl.list_y,
            top + pl.tabs_y,
            &v,
            &CueListStyle { row_h: 16.0, tab_h: 16.0, font: 11.0, margin: 7.0, tab_fill: Color32::BLACK },
        );
        press
    }

    /// Seek so this player's beat phase matches the other player's (BEAT SYNC on).
    pub(super) fn align_to_other(&mut self) {
        let (Some(a), Some(b)) = (
            self.deck.track_id.and_then(|id| self.analysis_for(id)),
            self.other_deck.track_id.and_then(|id| self.analysis_for(id)),
        ) else {
            return;
        };
        let phase = |an: &Analysis, t: f64| -> Option<(usize, f64)> {
            let ms = t * 1000.0;
            let i = an.beats.partition_point(|x| f64::from(x.time_ms) <= ms);
            if i == 0 || i >= an.beats.len() {
                return None;
            }
            let (b0, b1) = (f64::from(an.beats[i - 1].time_ms), f64::from(an.beats[i].time_ms));
            Some((i - 1, (ms - b0) / (b1 - b0)))
        };
        let Some((_, frac)) = phase(&b, self.other_player.position_s()) else { return };
        let Some((i, _)) = phase(&a, self.player.position_s()) else { return };
        let (b0, b1) = (f64::from(a.beats[i].time_ms), f64::from(a.beats[i + 1].time_ms));
        self.player.seek((b0 + frac * (b1 - b0)) / 1000.0);
    }

    /// The control row: beat jump and cue (DUAL PLAYER: the beat grid), MEMORY, loops, tempo,
    /// pitch bend, MT / RST / Q.
    fn two_row(&mut self, ui: &mut egui::Ui, center: egui::Rect, y: f32, v: &View, enabled: bool) {
        let cl = center.left();
        let cr = center.right();
        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(cl, y), egui::pos2(cr, y + ROW_H)), 0.0, PANEL);
        let cy = y + ROW_H / 2.0;
        let at = |x0: f32, x1: f32| egui::Rect::from_min_max(egui::pos2(cl + x0, cy - 8.5), egui::pos2(cl + x1, cy + 8.5));
        let atr = |x0: f32, x1: f32| egui::Rect::from_min_max(egui::pos2(cr - x0, cy - 8.5), egui::pos2(cr - x1, cy + 8.5));
        let pos = v.pos;

        let dual = self.prefs.player_layout == PlayerLayout::Dual;
        if dual {
            // The beat grid; the beat jump is on the left.
            let can_edit = enabled && !self.grid_locked();
            if icon_box(ui, at(8.0, 47.0), "grid-left", RowIcon::JumpBack, Some(BOX), can_edit).on_hover_text("Shift the beat grid to the left").clicked() {
                self.grid_op(pos, |s, k, _| an::shift_sections(s, k, -5.0));
            }
            if icon_box(ui, at(51.0, 81.0), "grid-down", RowIcon::CueMark, Some(BOX), can_edit).on_hover_text("Move the first beat of the grid to the current position").clicked() {
                self.grid_op(pos, |s, k, t| an::set_downbeat(s, k, t));
            }
            if icon_box(ui, at(85.5, 125.0), "grid-right", RowIcon::JumpFwd, Some(BOX), can_edit).on_hover_text("Shift the beat grid to the right").clicked() {
                self.grid_op(pos, |s, k, _| an::shift_sections(s, k, 5.0));
            }
        } else {
            self.jump_buttons(ui, &at, v, enabled);
        }
        if text_box(ui, at(149.0, 219.0), "two-mem", "MEMORY", BOX, enabled).on_hover_text("Add a memory cue (or memory loop) here").clicked() {
            self.add_memory_cue();
        }

        // Loops: AU | MA, then < length > (or IN / OUT / EXIT in MA).
        let manual = self.deck.loop_manual;
        let (au, ma) = (at(243.0, 283.0), at(288.0, 327.0));
        let r = ui.interact(au, ui.scope_id().with("two-au"), egui::Sense::click()).on_hover_text("Auto beat loop");
        let r2 = ui.interact(ma, ui.scope_id().with("two-ma"), egui::Sense::click()).on_hover_text("Manual loop: IN, then OUT");
        for (rect, on, label) in [(au, !manual, "AU"), (ma, manual, "MA")] {
            let p = ui.painter();
            if on {
                p.rect_filled(rect, 2.0, BLUE);
            } else {
                p.rect_filled(rect, 2.0, Color32::from_gray(0x1d));
                p.rect_stroke(rect, 2.0, egui::Stroke::new(1.0, Color32::from_gray(0xc0)), egui::StrokeKind::Inside);
            }
            p.text(rect.center(), egui::Align2::CENTER_CENTER, label, theme::bold(9.5), Color32::WHITE);
        }
        if enabled && r.clicked() {
            self.deck.loop_manual = false;
            self.deck.loop_in = None;
        }
        if enabled && r2.clicked() {
            self.deck.loop_manual = true;
        }
        let (back, field, fwd) = (at(337.0, 357.0), at(362.0, 427.0), at(431.0, 451.0));
        let ic = if enabled { Color32::WHITE } else { Color32::from_gray(0x60) };
        if manual {
            self.manual_loop_buttons(ui, back.union(fwd), v, enabled);
        } else {
            let r = ui.interact(back, ui.scope_id().with("two-loop-half"), egui::Sense::click()).on_hover_text("Halve loop length");
            draw_icon(ui.painter(), back, Icon::Back, ic);
            if enabled && r.clicked() {
                self.deck.loop_beats = (self.deck.loop_beats / 2.0).max(0.125);
                self.resize_loop(v.looping);
            }
            let lit = v.looping.is_some();
            let r = row_box(ui, field, "two-loop-len", if lit { theme::CUE } else { BOX }, enabled)
                .on_hover_text("Loop this many beats from here (click again to leave)");
            ui.painter().text(field.center(), egui::Align2::CENTER_CENTER, fmt_beats(self.deck.loop_beats), egui::FontId::proportional(12.0), if lit { Color32::BLACK } else { ic });
            if r.clicked() {
                if lit {
                    self.player.set_loop(None);
                } else {
                    let start = self.quantized(pos);
                    let len = self.beat_period() * f64::from(self.deck.loop_beats);
                    self.player.set_loop(Some((start, start + len)));
                }
            }
            let r = ui.interact(fwd, ui.scope_id().with("two-loop-double"), egui::Sense::click()).on_hover_text("Double loop length");
            draw_icon(ui.painter(), fwd, Icon::Forward, ic);
            if enabled && r.clicked() {
                self.deck.loop_beats = (self.deck.loop_beats * 2.0).min(128.0);
                self.resize_loop(v.looping);
            }
        }

        // Tempo: − BPM + as rekordbox's: − / + step the tempo by 0.02 % (held: repeating
        // clicks), a double-click on the BPM types one in; dragging it sideways fine-tunes.
        let base = v.track.as_ref().map(|t| f64::from(t.bpm)).filter(|b| *b > 0.0);
        let step_pct = |s: &mut Self, steps: f64| {
            s.deck.tempo = step_tempo(s.deck.tempo, steps);
            s.deck.sync = false;
        };
        if icon_box(ui, at(475.0, 505.0), "tempo-down", RowIcon::Minus, Some(BOX), enabled).on_hover_text("Decrease tempo").clicked() && base.is_some() {
            step_pct(self, -1.0);
        }
        let bf = at(509.0, 573.0);
        let shown = base.map(|b| b * self.deck.tempo).unwrap_or(0.0);
        if let Some(mut text) = self.deck.bpm_edit.take() {
            // rekordbox's field: the BPM selected, Return sets it, Esc or a click away cancels.
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(bf));
            let te = cu.add(egui::TextEdit::singleline(&mut text).desired_width(bf.width()).font(egui::FontId::proportional(12.0)).align(egui::Align2::CENTER_CENTER).background_color(BLUE));
            if !te.has_focus() && !te.lost_focus() {
                te.request_focus();
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), te.id) {
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                    st.store(ui.ctx(), te.id);
                }
                self.deck.bpm_edit = Some(text);
            } else if te.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let (Some(b), Ok(want)) = (base, text.trim().replace(',', ".").parse::<f64>()) {
                        if want > 0.0 {
                            self.deck.tempo = (want / b).clamp(0.5, 2.0);
                            self.deck.sync = false;
                        }
                    }
                }
            } else {
                self.deck.bpm_edit = Some(text);
            }
        } else {
            let r = ui.interact(bf, ui.scope_id().with("tempo-field"), if enabled { egui::Sense::click_and_drag() } else { egui::Sense::hover() });
            ui.painter().rect_filled(bf, 2.0, BOX);
            let tc = if enabled { Color32::WHITE } else { Color32::from_gray(0x60) };
            ui.painter().text(bf.center(), egui::Align2::CENTER_CENTER, format!("{shown:.2}"), egui::FontId::proportional(12.0), tc);
            if r.dragged() {
                if let Some(b) = base {
                    self.deck.tempo = ((b * self.deck.tempo + f64::from(r.drag_delta().x) * 0.01) / b).clamp(0.5, 2.0);
                    self.deck.sync = false;
                }
            }
            if r.double_clicked() && base.is_some() {
                self.deck.bpm_edit = Some(format!("{shown:.2}"));
            }
            r.on_hover_text("Tempo: double-click to type the BPM, drag sideways to fine-tune it");
        }
        if icon_box(ui, at(578.0, 608.0), "tempo-up", RowIcon::Plus, Some(BOX), enabled).on_hover_text("Increase tempo").clicked() && base.is_some() {
            step_pct(self, 1.0);
        }
        let down = icon_box(ui, at(634.0, 671.0), "bend-down", RowIcon::BendDown, Some(BOX), enabled).on_hover_text("Pitch bend: slow down while held");
        let up = icon_box(ui, at(677.0, 716.0), "bend-up", RowIcon::BendUp, Some(BOX), enabled).on_hover_text("Pitch bend: speed up while held");
        self.deck.bend = if down.is_pointer_button_down_on() {
            0.96
        } else if up.is_pointer_button_down_on() {
            1.04
        } else {
            1.0
        };

        // MT, RST (tempo back to the track's own), Q.
        let mt = atr(196.0, 136.0);
        if dual && self.dual_shift() != 0 {
            // With the key shifted, KEY RESET takes MT's place, as in Performance.
            if text_box(ui, mt, "key-reset", "KEY RESET", BOX, true).on_hover_text("Back to the track's own key").clicked() {
                self.dual_shift_key(None);
            }
        } else if text_box(ui, mt, "two-mt", "MT", if self.deck.master_tempo { BLUE } else { BOX }, true).on_hover_text("Master Tempo").clicked() {
            self.deck.master_tempo = !self.deck.master_tempo;
        }
        if text_box(ui, atr(132.0, 72.0), "tempo-rst", "RST", BOX, true).on_hover_text("Tempo back to the track's own BPM").clicked() {
            self.deck.tempo = 1.0;
            self.deck.sync = false;
        }
        let q = atr(48.0, 9.0);
        if text_box(ui, q, "two-q", "Q", if self.deck.quantize { BLUE } else { BOX }, true).on_hover_text("Quantize").clicked() {
            self.deck.quantize = !self.deck.quantize;
        }
    }

    /// 2 PLAYER's first buttons: beat jump by the jump size, and back to the cue point.
    fn jump_buttons(&mut self, ui: &mut egui::Ui, at: &dyn Fn(f32, f32) -> egui::Rect, v: &View, enabled: bool) {
        let pos = v.pos;
        let jump = self.beat_period() * f64::from(self.deck.jump_beats);
        if icon_box(ui, at(8.0, 47.0), "jb-back", RowIcon::JumpBack, Some(BOX), enabled)
            .on_hover_text(format!("Beat jump back {}", fmt_jump(self.deck.jump_beats)))
            .clicked()
        {
            self.player.seek((pos - jump).max(0.0));
        }
        if icon_box(ui, at(51.0, 81.0), "to-cue", RowIcon::CueMark, Some(BOX), enabled).on_hover_text("Back to the cue point").clicked() {
            self.player.seek(self.deck.cue_point);
        }
        if icon_box(ui, at(85.5, 125.0), "jb-fwd", RowIcon::JumpFwd, Some(BOX), enabled)
            .on_hover_text(format!("Beat jump forward {}", fmt_jump(self.deck.jump_beats)))
            .clicked()
        {
            self.player.seek((pos + jump).min(v.dur));
        }
    }

    /// The cue list of a player: ten memory cues or the hot cue slots, then MEMORY / HOT CUE /
    /// INFO tabs.
    pub(super) fn cue_list(&mut self, ui: &mut egui::Ui, side: egui::Rect, list_y: f32, tabs_y: f32, v: &View, st: &CueListStyle) {
        let row_h = st.row_h;
        let x0 = side.left() + st.margin;
        let x1 = side.right() - st.margin - 1.0;
        let mut delete: Option<Cue> = None;
        let mut edit: Option<u32> = None;
        let mut active: Option<Cue> = None;
        let track = self.deck.track_id;
        let place = self.player_place();
        match self.deck.side_tab {
            SideTab::Memory | SideTab::HotCue => {
                let hot = self.deck.side_tab == SideTab::HotCue;
                let rows = cue_side_rows(&v.cues, hot);
                let height = rows.len() as f32 * row_h;
                let scrolls = rows.len() > 10;
                let draw = |ui: &mut egui::Ui, top: f32, right: f32| {
                    for (i, cue) in rows.into_iter().enumerate() {
                        let row = egui::Rect::from_min_size(egui::pos2(x0, top + i as f32 * row_h), Vec2::new(right - x0, row_h - 2.0));
                        // Dark rows with a lighter seam between them.
                        ui.painter().rect_filled(row.expand2(Vec2::new(0.0, 1.0)), 0.0, Color32::from_gray(0x16));
                        ui.painter().rect_filled(row, 0.0, Color32::from_gray(0x0f));
                        let xr = egui::Rect::from_center_size(egui::pos2(row.right() - 9.0, row.center().y), Vec2::splat(12.0));
                        let Some(c) = cue else {
                            if hot {
                                let label = egui::pos2(row.left() + 15.0, row.center().y);
                                ui.painter().text(label, egui::Align2::CENTER_CENTER, hot_cue_letter(i as u32 + 1), egui::FontId::proportional(9.0), Color32::from_gray(0x50));
                            } else {
                                draw_icon(ui.painter(), xr, Icon::SmallCross, Color32::from_gray(0x40));
                            }
                            continue;
                        };
                        let resp = ui.interact(row, ui.scope_id().with(("two-cue", i)), egui::Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(row, 0.0, Color32::from_gray(0x2a));
                        }
                        let mut change = None;
                        if hot {
                            resp.context_menu(|ui| change = crate::cue_menu::hot_menu(ui, c));
                        } else {
                            change = crate::cue_menu::memory_ball(ui, egui::pos2(row.left() + 6.0, row.center().y), 3.5, ("two-ball", i), c.color);
                            if resp.secondary_clicked() {
                                change = Some(CueEdit::Comment);
                            }
                        }
                        let mut x = row.left() + 13.0;
                        if hot {
                            let r = egui::Rect::from_center_size(egui::pos2(x + 2.0, row.center().y), Vec2::new(11.0, 11.0));
                            ui.painter().rect_filled(r, 1.0, waveform::cue_color(c));
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, hot_cue_letter(c.hot_cue), egui::FontId::proportional(9.0), Color32::BLACK);
                            x += 12.0;
                        }
                        let f = egui::FontId::proportional(st.font);
                        let tr = ui.painter().text(egui::pos2(x, row.center().y), egui::Align2::LEFT_CENTER, fmt_cue_time(c.time_ms), f.clone(), Color32::WHITE);
                        let mut name_x = x + 56.0;
                        // A loop: rekordbox's loop icon, orange, red for the active loop; a click on
                        // it sets or clears that.
                        let mut icon_clicked = false;
                        if c.loop_end_ms.is_some() {
                            let ir = egui::Rect::from_center_size(egui::pos2(tr.right() + 9.0, row.center().y), Vec2::new(14.0, row_h - 2.0));
                            let iresp = ui.interact(ir, ui.scope_id().with(("two-cue-active", i)), egui::Sense::click()).on_hover_text("Set Active Loop");
                            crate::perform::loop_icon(ui.painter(), ir.center(), 5.0, if c.active_loop { crate::perform::RED } else { crate::perform::LOOP });
                            icon_clicked = iresp.clicked();
                            name_x = name_x.max(ir.right() + 4.0);
                        }
                        let name = if c.loop_end_ms.is_some() && c.comment.is_empty() { "Loop".to_string() } else { c.comment.clone() };
                        if self.writing_cue(place, track, c) {
                            self.cue_comment(ui, egui::Rect::from_min_max(egui::pos2(name_x - 4.0, row.top()), egui::pos2(xr.left(), row.bottom())));
                        } else {
                            ui.painter().text(egui::pos2(name_x, row.center().y), egui::Align2::LEFT_CENTER, name, f, Color32::WHITE);
                        }
                        let xresp = ui.interact(xr, ui.scope_id().with(("two-cue-del", i)), egui::Sense::click());
                        draw_icon(ui.painter(), xr, Icon::SmallCross, if xresp.hovered() { Color32::WHITE } else { Color32::from_gray(0xc0) });
                        if let Some(e) = change {
                            self.edit_cue(place, track, c, e);
                        } else if icon_clicked {
                            active = Some(c.clone());
                        } else if xresp.clicked() {
                            delete = Some(c.clone());
                        } else if resp.clicked() {
                            self.trigger_cue(c);
                            if !hot {
                                self.deck.cue_point = f64::from(c.time_ms) / 1000.0;
                            }
                        }
                    }
                };
                if scrolls {
                    let area = egui::Rect::from_min_max(egui::pos2(x0, list_y), egui::pos2(x1, (tabs_y - st.tab_h / 2.0 - 2.0).max(list_y)));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
                    child.set_clip_rect(area.intersect(ui.clip_rect()));
                    egui::ScrollArea::vertical().id_salt("deck-hot-cues").max_height(area.height()).auto_shrink([false, false]).show(&mut child, |ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
                        // Clear of the scroll bar.
                        draw(ui, r.top(), x1 - 10.0);
                    });
                } else {
                    draw(ui, list_y, x1);
                }
            }
            SideTab::Info => {
                if let Some(t) = &v.track {
                    let key = self.key_display(&t.key);
                    let tags = t.tags.iter().filter_map(|id| self.lib.tag_name(*id)).collect::<Vec<_>>().join(", ");
                    let lines = deck_info_lines(t, key, tags);
                    let rect = egui::Rect::from_min_max(
                        egui::pos2(x0, list_y),
                        egui::pos2(x1, (tabs_y - st.tab_h / 2.0 - 2.0).max(list_y)),
                    );
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
                    child.set_clip_rect(rect.intersect(ui.clip_rect()));
                    egui::ScrollArea::vertical().id_salt("deck-info").max_height(rect.height()).auto_shrink([false, false]).show(&mut child, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (k, val) in lines {
                            let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::hover());
                            let y = row.center().y;
                            let label_x = row.left() + 4.0;
                            let value_x = row.left() + 68.0;
                            ui.painter().text(egui::pos2(label_x, y), egui::Align2::LEFT_CENTER, k, egui::FontId::proportional(10.0), theme::DIM);
                            let clip = egui::Rect::from_min_max(egui::pos2(value_x, row.top()), row.right_bottom());
                            ui.painter().with_clip_rect(clip).text(egui::pos2(value_x, y), egui::Align2::LEFT_CENTER, val, egui::FontId::proportional(11.0), Color32::WHITE);
                        }
                        // Edit opens Track Information for the loaded track.
                        ui.add_space(4.0);
                        if ui.add_sized(egui::vec2(60.0, row_h.max(16.0)), egui::Button::new(RichText::new("Edit…").size(11.0))).on_hover_text("Track Information: tags, rating, colour, My Tag").clicked() {
                            edit = Some(t.id);
                        }
                    });
                }
            }
        }
        if let Some(id) = edit {
            self.open_editor(vec![id]);
        }
        if let Some(d) = delete {
            if let Some(cues) = self.deck_cues_mut() {
                cues.retain(|c| *c != d);
            }
            self.save();
        }
        if let Some(a) = active {
            if let Some(cues) = self.deck_cues_mut() {
                rekordcraft_core::anlz::toggle_active_loop(cues, a.hot_cue, a.time_ms);
            }
            self.save();
        }
        let bw = (x1 - x0 - 8.0) / 3.0;
        let tab_h = st.tab_h;
        for (i, (t, label)) in [(SideTab::Memory, "MEMORY"), (SideTab::HotCue, "HOT CUE"), (SideTab::Info, "INFO")].into_iter().enumerate() {
            let r = egui::Rect::from_center_size(egui::pos2(x0 + bw / 2.0 + i as f32 * (bw + 4.0), tabs_y), Vec2::new(bw, tab_h));
            let sel = self.deck.side_tab == t;
            let resp = ui.interact(r, ui.scope_id().with(("two-tab", i)), egui::Sense::click());
            let p = ui.painter();
            if sel {
                p.rect_filled(r, 2.0, BLUE);
            } else {
                p.rect_filled(r, 2.0, st.tab_fill);
                p.rect_stroke(r, 2.0, egui::Stroke::new(1.0, Color32::from_gray(if resp.hovered() { 0xa0 } else { 0x7a })), egui::StrokeKind::Inside);
            }
            p.text(r.center(), egui::Align2::CENTER_CENTER, label, theme::bold(9.0), Color32::WHITE);
            if resp.clicked() {
                self.deck.side_tab = t;
            }
        }
    }

    /// "PLAYER A ▾" above the list: which player double-clicked tracks and Space go to.
    /// The deck holding player `n` (1 = A, 2 = B).
    fn deck_no(&self, n: u8) -> &Deck {
        if n == self.active_no {
            &self.deck
        } else {
            &self.other_deck
        }
    }

    /// The master player: in 2 PLAYER the one marked MASTER (A when neither is), else A.
    pub fn master_no(&self) -> u8 {
        if self.prefs.player_layout.two() && self.deck_no(2).tempo_master && !self.deck_no(1).tempo_master {
            2
        } else {
            1
        }
    }

    /// The track that Traffic Light compares keys with: the master player's or the chosen
    /// player's.
    pub fn traffic_track(&self) -> Option<&rekordcraft_core::library::Track> {
        if self.performance() {
            return self.perf_traffic_deck().and_then(|k| self.perf.decks[k].track).and_then(|id| self.lib.track(id));
        }
        let n = match self.prefs.traffic {
            0 => self.master_no(),
            2 if self.prefs.player_layout.two() => 2,
            _ => 1,
        };
        self.deck_no(n).track_id.and_then(|id| self.lib.track(id))
    }

    /// The master player's BPM at its current tempo, for the Track Filter.
    pub fn master_bpm(&self) -> Option<f32> {
        let d = self.deck_no(self.master_no());
        let t = d.track_id.and_then(|id| self.lib.track(id))?;
        (t.bpm > 0.0).then_some(t.bpm * d.tempo as f32)
    }

    /// "PLAYER A ⌄" in the browser header: which player Traffic Light follows (the Key column
    /// lights the keys that mix with that player's track), as in rekordbox.
    pub fn player_target(&mut self, ui: &mut egui::Ui) {
        let perf = self.performance();
        let decks = self.perf.decks.len() as u8;
        let two = self.prefs.player_layout.two();
        let current = if perf {
            if self.prefs.perf_traffic > decks { 0 } else { self.prefs.perf_traffic }
        } else if self.prefs.traffic == 2 && !two {
            1
        } else {
            self.prefs.traffic
        };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(80.0, 18.0), egui::Sense::click());
        let p = ui.painter();
        let box_r = egui::Rect::from_min_size(rect.min, Vec2::new(63.0, 18.0));
        p.rect_filled(box_r, 2.0, Color32::BLACK);
        p.rect_stroke(box_r, 2.0, egui::Stroke::new(1.0, BLUE), egui::StrokeKind::Inside);
        let label = match current {
            0 => "MASTER".to_string(),
            n if perf => format!("DECK {n}"),
            n => format!("PLAYER {}", deck_letter(n)),
        };
        p.text(box_r.center(), egui::Align2::CENTER_CENTER, label, theme::bold(10.0), Color32::WHITE);
        let o = egui::pos2(rect.right() - 8.0, rect.center().y);
        let st = egui::Stroke::new(1.3, theme::TEXT);
        p.line_segment([o + Vec2::new(-4.0, -2.0), o + Vec2::new(0.0, 2.0)], st);
        p.line_segment([o + Vec2::new(0.0, 2.0), o + Vec2::new(4.0, -2.0)], st);
        let mut pick = None;
        egui::Popup::menu(&resp)
            .frame(egui::Frame::new().fill(Color32::from_gray(0x1e)).stroke(egui::Stroke::new(1.0, Color32::from_gray(0x80))).inner_margin(egui::Margin::symmetric(0, 3)))
            .show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut options = vec![(0u8, "MASTER DECK - Traffic Light".to_string())];
                if perf {
                    options.extend((1..=decks).map(|n| (n, format!("DECK {n} - Traffic Light"))));
                } else {
                    options.push((1, "PLAYER A - Traffic Light".to_string()));
                    if two {
                        options.push((2, "PLAYER B - Traffic Light".to_string()));
                    }
                }
                for (n, text) in options {
                    let (r, row) = ui.allocate_exact_size(Vec2::new(222.0, 24.0), egui::Sense::click());
                    let p = ui.painter();
                    if row.hovered() {
                        p.rect_filled(r, 0.0, Color32::from_gray(0x34));
                    }
                    if n == current {
                        let o = egui::pos2(r.left() + 12.0, r.center().y);
                        let st = egui::Stroke::new(1.3, Color32::WHITE);
                        p.line_segment([o + Vec2::new(-3.5, 0.0), o + Vec2::new(-1.0, 3.0)], st);
                        p.line_segment([o + Vec2::new(-1.0, 3.0), o + Vec2::new(4.0, -3.5)], st);
                    }
                    p.text(egui::pos2(r.left() + 27.0, r.center().y), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(13.0), Color32::WHITE);
                    if row.clicked() {
                        pick = Some(n);
                        ui.close();
                    }
                }
            });
        resp.on_hover_text("Traffic Light: the Key column lights the keys that mix with this player's track");
        if let Some(n) = pick {
            if perf {
                self.prefs.perf_traffic = n;
            } else {
                self.prefs.traffic = n;
            }
            self.save_prefs();
        }
    }

    /// The Performance deck Traffic Light follows: the chosen one, or the MASTER deck (the
    /// tempo leader; else a playing deck; else the first with a track).
    pub(crate) fn perf_traffic_deck(&self) -> Option<usize> {
        let decks = &self.perf.decks;
        let n = usize::from(self.prefs.perf_traffic);
        if (1..=decks.len()).contains(&n) {
            return Some(n - 1);
        }
        let loaded = |k: &usize| decks[*k].track.is_some();
        (0..decks.len())
            .filter(loaded)
            .find(|&k| decks[k].c().p.sync_mode.get() >= 2.0)
            .or_else(|| (0..decks.len()).filter(loaded).find(|&k| decks[k].player.is_playing()))
            .or_else(|| (0..decks.len()).find(loaded))
    }
}

fn deck_info_lines(t: &rekordcraft_core::library::Track, key: String, tags: String) -> Vec<(&'static str, String)> {
    vec![
        ("Title", t.display_title()),
        ("Artist", t.artist.clone()),
        ("Album", t.album.clone()),
        ("Genre", t.genre.clone()),
        ("BPM", format_bpm(t.bpm)),
        ("Key", key),
        ("Time", crate::format_time(t.duration_s)),
        ("Format", rekordcraft_core::library::extension(&t.path).to_uppercase()),
        ("Size", format!("{:.1} MB", t.file_size as f64 / 1_048_576.0)),
        ("Sample Rate", format!("{} Hz", t.sample_rate)),
        ("Bitrate", format!("{} kbps", t.bitrate)),
        ("Rating", "★".repeat(t.rating as usize)),
        ("Comment", t.comment.clone()),
        ("My Tag", tags),
    ]
}

/// The rows of the cue list: hot cue slots A–H, up to P when the track has cues there
/// (Performance sets sixteen), or the first ten memory cues.
fn cue_side_rows(cues: &[Cue], hot: bool) -> Vec<Option<&Cue>> {
    if hot {
        let slots = if cues.iter().any(|c| c.hot_cue > 8) { 16 } else { 8 };
        (1..=slots).map(|slot| cues.iter().find(|c| c.hot_cue == slot)).collect()
    } else {
        let mut list: Vec<_> = cues.iter().filter(|c| c.hot_cue == 0).take(10).map(Some).collect();
        list.resize(10, None);
        list
    }
}

/// The tempo − / + step of the 2 PLAYER layout, in percent (rekordbox's at ±6: 130.00 → 130.03).
const TEMPO_STEP_PCT: f64 = 0.02;

/// The tempo `steps` steps of [`TEMPO_STEP_PCT`] on, from the nearest step to `tempo`.
fn step_tempo(tempo: f64, steps: f64) -> f64 {
    let pct = ((tempo - 1.0) * 100.0 / TEMPO_STEP_PCT).round() + steps;
    (1.0 + pct * TEMPO_STEP_PCT / 100.0).clamp(0.5, 2.0)
}

#[cfg(test)]
mod tempo_tests {
    use super::step_tempo;

    #[test]
    fn plus_steps_the_tempo_by_two_hundredths_of_a_percent_as_rekordbox() {
        // rekordbox: 131.00 BPM, + → 131.03 (131 × 1.0002 = 131.0262).
        let t = step_tempo(1.0, 1.0);
        assert!((131.0 * t - 131.0262).abs() < 1e-9);
        assert!((step_tempo(t, -1.0) - 1.0).abs() < 1e-12);
        assert_eq!(step_tempo(2.0, 1.0), 2.0);
    }
}

#[cfg(test)]
mod info_tests {
    use super::*;

    #[test]
    fn deck_info_has_technical_fields() {
        let t = rekordcraft_core::library::Track {
            path: "test.flac".into(),
            file_size: 10 * 1_048_576,
            sample_rate: 48_000,
            bitrate: 320,
            ..Default::default()
        };
        let lines = deck_info_lines(&t, String::new(), String::new());
        assert!(lines.contains(&("Format", "FLAC".into())));
        assert!(lines.contains(&("Size", "10.0 MB".into())));
        assert!(lines.contains(&("Sample Rate", "48000 Hz".into())));
        assert!(lines.contains(&("Bitrate", "320 kbps".into())));
    }
}

#[cfg(test)]
mod cue_side_tests {
    use super::*;

    #[test]
    fn hot_cue_p_can_be_scrolled_to() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.deck.side_tab = SideTab::HotCue;
        let v = View { track: None, analysis: None, cues: vec![Cue::point(1, 100), Cue::point(16, 900)], pos: 0.0, dur: 10.0, looping: None, loop_marks: None, playing: false, loaded: true };
        let side = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(240.0, 255.0));
        let st = CueListStyle { row_h: 22.0, tab_h: 18.0, font: 11.0, margin: 9.0, tab_fill: Color32::BLACK };
        let ctx = egui::Context::default();
        let mut p_shown = |events| {
            let input = egui::RawInput { screen_rect: Some(side), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| app.cue_list(ui, side, 5.0, 238.0, &v, &st));
            out.textures_delta.clear();
            out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "P" && s.clip_rect.contains(t.pos)))
        };
        assert!(!p_shown(vec![]));
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -400.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Default::default() };
        p_shown(vec![egui::Event::PointerMoved(egui::pos2(100.0, 100.0))]);
        p_shown(vec![wheel]);
        assert!((0..60).any(|_| p_shown(vec![])), "slot P is reached by scrolling");
    }

    #[test]
    fn hot_cue_side_rows_preserve_letter_slots_and_memory_order() {
        let cues = [Cue::point(8, 800), Cue::point(0, 100), Cue::point(3, 300), Cue::point(0, 200)];
        let hot = cue_side_rows(&cues, true);
        assert_eq!(hot, vec![None, None, Some(&cues[2]), None, None, None, None, Some(&cues[0])]);
        assert_eq!(cue_side_rows(&[], true), vec![None; 8]);
        let far = [Cue::point(1, 100), Cue::point(16, 900)];
        let hot = cue_side_rows(&far, true);
        assert_eq!((hot.len(), hot[0], hot[15]), (16, Some(&far[0]), Some(&far[1])), "cues I–P set in Performance");
        let memory = cue_side_rows(&cues, false);
        assert_eq!(memory.len(), 10);
        assert_eq!(&memory[..2], &[Some(&cues[1]), Some(&cues[3])]);
        assert!(memory[2..].iter().all(Option::is_none));
    }
}
