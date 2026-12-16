//! MIX POINT LINK, as rekordbox's (`MixPointLinkComp`, `DjPlayerMixPointLink`): a MIX OUT
//! point on the playing deck and a MIX IN point on a paused one, both taken from their hot or
//! memory cues; MIX POINT LINK then starts the MIX IN deck by itself, beat-synced, so that its
//! point arrives together with the MIX OUT point. With SILENT on, the MIX IN deck is muted
//! until its point.
//!
//! The panel takes the enlarged waveforms' place: the toolbar (MIX IN / MIX OUT, MIX POINT
//! SELECT < >, SILENT, ↔ and MIX POINT LINK), a lane per deck with its [ ] marks and its
//! waveform lined up on the mix point, and the points and the time left under them.

use super::{e, flat, Look, BTN, DIM_TEXT};
use crate::{theme, waveform, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

/// Seconds shown across a lane: rekordbox's panel shows about 84 s (a mark every 14 s).
const VISIBLE_S: f32 = 84.0;
/// Seconds between the time ruler's labels.
const RULER_S: f64 = 14.0;
/// The play position's place across a lane: near the left, the track ahead of it, as rekordbox's.
const POINT: Color32 = Color32::from_rgb(0x3d, 0x8b, 0xff);

#[derive(Default)]
pub struct Mpl {
    /// The toolbar's MIX IN (true) or MIX OUT: which point MIX POINT SELECT and a click on a
    /// cue set.
    pub mode_in: bool,
    /// (deck, seconds) of the MIX OUT and MIX IN points.
    pub out: Option<(usize, f64)>,
    pub inn: Option<(usize, f64)>,
    pub silent: bool,
    /// MIX POINT LINK is set: the MIX IN deck waits to start, or plays toward its point.
    pub linked: bool,
    started: bool,
    muted: Option<usize>,
    /// Where the lanes' still view starts, in the first lane's track (seconds): set by dragging
    /// the overview frame, back to the start when another track is loaded there.
    start: f64,
    start_track: Option<u32>,
}

/// A deck's speed against its file: its tempo over the file's.
fn speed(c: &rekordcraft_engine::deck::DeckControls) -> f64 {
    let s = c.bpm.get() / c.file_bpm.get();
    if s.is_finite() && s > 0.0 { s } else { 1.0 }
}

impl App {
    fn mpl_cues(&self, i: usize) -> Vec<f64> {
        let mut v: Vec<f64> = self.perf.decks[i].track.and_then(|id| self.lib.track(id)).map(|t| t.cues.iter().map(|c| f64::from(c.time_ms) / 1000.0).collect()).unwrap_or_default();
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        v
    }

    fn has_grid(&mut self, i: usize) -> bool {
        self.perf.decks[i].track.and_then(|id| self.analysis_for(id)).is_some_and(|a| !a.beats.is_empty())
    }

    /// Where the MIX IN deck would be now, lined up with the MIX OUT deck: its point less the
    /// time left to the MIX OUT point at its own speed.
    fn mpl_virtual_in(&self) -> Option<f64> {
        let (od, op) = self.perf.mpl.out?;
        let (id, ip) = self.perf.mpl.inn?;
        let o = &self.perf.decks[od];
        let left = (op - o.player.position_s()) / speed(o.c());
        Some(ip - left * speed(self.perf.decks[id].c()))
    }

    /// Where lane `i`'s still view starts in its track: the first lane's start, the same real
    /// time on the other decks; with both points set, the MIX IN and MIX OUT decks lined up so
    /// the points meet.
    fn mpl_lane_start(&self, i: usize, order: &[u8]) -> f64 {
        let m = &self.perf.mpl;
        let Some(&n0) = order.first() else { return m.start };
        let f = usize::from(n0 - 1);
        if i == f {
            return m.start;
        }
        if let (Some((od, op)), Some((id, ip))) = (m.out, m.inn) {
            let pair = |a: usize, b: usize| (a == od && b == id) || (a == id && b == od);
            if pair(f, i) {
                let (pf, pi) = if f == od { (op, ip) } else { (ip, op) };
                let (sf, si) = (speed(self.perf.decks[f].c()), speed(self.perf.decks[i].c()));
                return pi + (m.start - pf) / sf * si;
            }
        }
        m.start
    }

    /// Set a point on deck `i` at `t`, with rekordbox's checks; false (and the message) if not.
    fn mpl_set(&mut self, i: usize, t: f64) -> bool {
        let m = &self.perf.mpl;
        let refuse = if m.linked {
            Some("Invalid operation. Cannot operate since MIX POINT is set.")
        } else if m.mode_in && m.out.is_some_and(|(d, _)| d == i) {
            Some("Invalid operation. MIX POINT (MIX IN) cannot be set on a deck with a MIX POINT (MIX OUT).")
        } else if m.mode_in && self.perf.decks[i].player.is_playing() {
            Some("Invalid operation. MIX POINT SELECT cannot be used with deck currently being played. Use a deck currently being paused.")
        } else if !m.mode_in && m.inn.is_some_and(|(d, _)| d == i) {
            Some("Invalid operation. When changing the deck for a MIX POINT, first clear the current MIX POINT (MIX IN).")
        } else if !m.mode_in && m.out.is_some_and(|(d, _)| d != i) {
            Some("Invalid operation. When changing the deck for a MIX POINT, first clear the current MIX POINT (MIX OUT).")
        } else if m.mode_in && m.inn.is_some_and(|(d, _)| d != i) {
            Some("Invalid operation. When changing the deck for a MIX POINT, first clear the current MIX POINT (MIX IN).")
        } else {
            None
        };
        if let Some(msg) = refuse {
            self.status = msg.into();
            return false;
        }
        if !self.has_grid(i) {
            self.status = "MIX POINT LINK function is not available because the track has no beat grid information.".into();
            return false;
        }
        let m = &mut self.perf.mpl;
        if m.mode_in {
            m.inn = Some((i, t));
        } else {
            m.out = Some((i, t));
        }
        true
    }

    /// MIX POINT SELECT < or >: the deck's previous or next cue as the point being set.
    fn mpl_select(&mut self, next: bool, order: &[u8]) {
        let m = &self.perf.mpl;
        let decks: Vec<usize> = order.iter().map(|n| usize::from(n - 1)).filter(|&i| self.perf.decks[i].player.is_ready()).collect();
        let held = if m.mode_in { m.inn } else { m.out };
        let deck = held.map(|(d, _)| d).or_else(|| {
            if m.mode_in {
                decks.iter().copied().find(|&i| !self.perf.decks[i].player.is_playing() && m.out.is_none_or(|(d, _)| d != i))
            } else {
                decks.iter().copied().find(|&i| self.perf.decks[i].player.is_playing())
            }
        });
        let Some(i) = deck else {
            self.status = if m.mode_in {
                "Invalid operation. MIX POINT SELECT cannot be used with deck currently being played. Use a deck currently being paused.".into()
            } else {
                "Invalid operation. MIX POINT SELECT can be used while tracks on another decks are playing.".into()
            };
            return;
        };
        let cues = self.mpl_cues(i);
        let from = held.map_or(self.perf.decks[i].player.position_s(), |(_, t)| t);
        let pick = if next { cues.iter().copied().find(|t| *t > from + 0.01) } else { cues.iter().rev().copied().find(|t| *t < from - 0.01) };
        match pick.or(if held.is_none() { cues.first().copied() } else { None }) {
            Some(t) => {
                self.mpl_set(i, t);
            }
            None if cues.is_empty() => self.status = "Select Hot Cues/Memory Cues in order as MIX POINT.".into(),
            None => {}
        }
    }

    fn mpl_unmute(&mut self) {
        if let Some(i) = self.perf.mpl.muted.take() {
            e().set(&self.perf.decks[i].c().mute, 0.0);
        }
    }

    fn mpl_link(&mut self) {
        if self.perf.mpl.linked {
            // Again to edit: the link is off, the points stay.
            self.perf.mpl.linked = false;
            self.mpl_unmute();
            return;
        }
        let (Some((od, _)), Some((id, _))) = (self.perf.mpl.out, self.perf.mpl.inn) else {
            self.status = "Invalid operation. Specify a deck currently being played or a deck with MIX POINT (MIX IN).".into();
            return;
        };
        if self.perf.decks[id].player.is_playing() {
            self.status = "Invalid operation. MIX POINT SELECT cannot be used with deck currently being played. Use a deck currently being paused.".into();
            return;
        }
        // Beat-synced to the MIX OUT deck, as rekordbox's.
        let (o, i) = (self.perf.decks[od].c(), self.perf.decks[id].c());
        if o.p.sync_enabled.get() == 0.0 {
            e().set(&o.p.sync_enabled, 1.0);
        }
        e().set(&i.p.sync_enabled, 1.0);
        let m = &mut self.perf.mpl;
        m.linked = true;
        m.started = false;
    }

    /// Per frame: a linked MIX IN deck starts when its point is due, muted until its point with
    /// SILENT; the link ends there.
    pub(super) fn mpl_tick(&mut self, ctx: &egui::Context) {
        if !self.perf.mpl.linked {
            return;
        }
        let (Some((od, _)), Some((id, ip))) = (self.perf.mpl.out, self.perf.mpl.inn) else {
            self.perf.mpl.linked = false;
            return;
        };
        ctx.request_repaint();
        let at = self.mpl_virtual_in().unwrap_or(0.0);
        let playing_out = self.perf.decks[od].player.is_playing();
        let d = &self.perf.decks[id];
        if !self.perf.mpl.started {
            if playing_out && at >= 0.0 {
                d.player.seek(at);
                e().set(&d.c().play, 1.0);
                if self.perf.mpl.silent {
                    e().set(&d.c().mute, 1.0);
                    self.perf.mpl.muted = Some(id);
                }
                self.perf.mpl.started = true;
            }
            return;
        }
        // At its point: the sound comes in and the link is done.
        if d.player.position_s() >= ip || !d.player.is_playing() {
            self.mpl_unmute();
            self.perf.mpl.linked = false;
        }
    }

    /// The panel in `r` (the enlarged waveforms' place).
    pub(super) fn mpl_panel(&mut self, ui: &mut egui::Ui, r: Rect, u: f32, order: &[u8]) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, Color32::BLACK);
        // Toolbar.
        let bar = Rect::from_min_size(r.min, Vec2::new(r.width(), 18.0 * u));
        p.rect_filled(bar, 0.0, Color32::from_gray(0x1a));
        let y0 = bar.top() + 2.0 * u;
        let y1 = bar.bottom() - 2.0 * u;
        let at = |x: f32, w: f32| Rect::from_min_max(Pos2::new(r.left() + x * u, y0), Pos2::new(r.left() + (x + w) * u, y1));
        let size = 8.0 * u;
        let mode_in = self.perf.mpl.mode_in;
        if flat(ui, at(14.0, 34.0), ui.scope_id().with("mpl-in"), &["MIX IN"], mode_in, Look::Fill, size).on_hover_text("A MIX POINT can be selected for the end of mixing.").clicked() {
            self.perf.mpl.mode_in = true;
        }
        if flat(ui, at(48.0, 38.0), ui.scope_id().with("mpl-out"), &["MIX OUT"], !mode_in, Look::Fill, size).on_hover_text("A MIX POINT can be selected for the start of mixing.").clicked() {
            self.perf.mpl.mode_in = false;
        }
        for (k, (x, label, tip)) in [(100.0, "<", "Select Back Cue Point (Mix Point Setting)"), (126.0, ">", "Select Next Cue Point (Mix Point Setting)")].into_iter().enumerate() {
            if flat(ui, at(x, 20.0), ui.scope_id().with(("mpl-sel", k)), &[label], false, Look::Fill, size).on_hover_text(tip).clicked() {
                self.mpl_select(k == 1, order);
            }
        }
        let sep = |x: f32| p.line_segment([Pos2::new(r.left() + x * u, y0 + 2.0 * u), Pos2::new(r.left() + x * u, y1 - 2.0 * u)], Stroke::new(1.0, Color32::from_gray(0x40)));
        sep(158.0);
        // SILENT, and its end point's EDIT.
        let silent = self.perf.mpl.silent;
        let sr = at(166.0, 16.0);
        let resp = ui.interact(sr, ui.scope_id().with("mpl-silent"), Sense::click()).on_hover_text("When turned on, the tracks in the MIX IN deck are muted from the start of a track to the Silent end point.");
        let col = if silent { POINT } else if resp.hovered() { Color32::WHITE } else { DIM_TEXT };
        p.circle_stroke(sr.center(), 6.0 * u, Stroke::new(1.0, col));
        for k in -2..=2 {
            let x = sr.center().x + k as f32 * 2.0 * u;
            let h = [2.0, 3.5, 4.5, 3.5, 2.0][(k + 2) as usize] * u;
            p.line_segment([Pos2::new(x, sr.center().y - h), Pos2::new(x, sr.center().y + h)], Stroke::new(0.8, col));
        }
        if !silent {
            p.line_segment([sr.center() + Vec2::new(-4.5, -4.5) * u, sr.center() + Vec2::new(4.5, 4.5) * u], Stroke::new(1.0, col));
        }
        if resp.clicked() {
            self.perf.mpl.silent = !silent;
        }
        let er = at(186.0, 34.0);
        p.text(er.center(), egui::Align2::CENTER_CENTER, "– EDIT", egui::FontId::proportional(size), Color32::from_gray(0x60));
        ui.interact(er, ui.scope_id().with("mpl-edit"), Sense::hover()).on_hover_text("Moving the Silent end point is not ready yet");
        sep(228.0);
        let tr = at(236.0, 26.0);
        let resp = ui.interact(tr, ui.scope_id().with("mpl-toggle"), Sense::click()).on_hover_text("Toggle Mix In and Mix Out");
        let col = if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xc8) };
        let c = tr.center();
        p.line_segment([c - Vec2::new(8.0 * u, 0.0), c + Vec2::new(8.0 * u, 0.0)], Stroke::new(1.2, col));
        for d in [-1.0f32, 1.0] {
            let tip = c + Vec2::new(8.0 * u * d, 0.0);
            p.line_segment([tip, tip + Vec2::new(-3.0 * u * d, -3.0 * u)], Stroke::new(1.2, col));
            p.line_segment([tip, tip + Vec2::new(-3.0 * u * d, 3.0 * u)], Stroke::new(1.2, col));
        }
        if resp.clicked() {
            self.perf.mpl.mode_in = !mode_in;
        }
        sep(270.0);
        let ready = self.perf.mpl.out.is_some() && self.perf.mpl.inn.is_some();
        let linked = self.perf.mpl.linked;
        let lr = at(278.0, 80.0);
        let resp = ui.interact(lr, ui.scope_id().with("mpl-link"), Sense::click()).on_hover_text(if linked {
            "If the MIX POINT is not in the correct place after the track has begun playing automatically, click this again to edit."
        } else {
            "After the MIX POINT is set, click this to set the specific point for the track to start playing automatically."
        });
        let (fill, text) = if linked { (POINT, Color32::WHITE) } else if ready { (if resp.hovered() { Color32::from_gray(0x3a) } else { BTN }, Color32::WHITE) } else { (Color32::from_gray(0x1a), Color32::from_gray(0x60)) };
        p.rect_filled(lr, 2.0, fill);
        p.rect_stroke(lr, 2.0, Stroke::new(1.0, Color32::from_gray(if ready { 0x8c } else { 0x50 })), egui::StrokeKind::Inside);
        p.text(lr.center(), egui::Align2::CENTER_CENTER, "MIX POINT LINK", egui::FontId::proportional(size), text);
        if resp.clicked() {
            self.mpl_link();
        }

        // As rekordbox's, under the toolbar: the whole track as a line with a frame round the
        // part the lanes show, then a time ruler; both follow the first lane's deck.
        let wave_left = r.left() + 76.0 * u;
        let wave_w = r.right() - wave_left;
        if let Some(&n0) = order.first() {
            let i = usize::from(n0 - 1);
            let d = &self.perf.decks[i];
            let span = f64::from(VISIBLE_S) * speed(d.c());
            if self.perf.mpl.start_track != d.track {
                self.perf.mpl.start_track = d.track;
                self.perf.mpl.start = 0.0;
            }
            let dur = d.player.wave.as_ref().filter(|_| d.track.is_some()).map_or(0.0, |w| w.duration_s());
            // As rekordbox's: the view stands still while the decks play; only the frame moves
            // it, and the frame stops at the track's ends.
            let clamp = |t: f64| t.clamp(0.0, (dur - span).max(0.0));
            let mut start = clamp(self.perf.mpl.start);
            let strip = Rect::from_min_max(Pos2::new(wave_left, bar.bottom() + 4.0 * u), Pos2::new(r.right() - 2.0 * u, bar.bottom() + 16.0 * u));
            if dur > 0.0 {
                let total = dur.max(span);
                let sx = |t: f64| strip.left() + (t / total).clamp(0.0, 1.0) as f32 * strip.width();
                let cy = strip.center().y;
                p.line_segment([Pos2::new(sx(0.0), cy - 1.0 * u), Pos2::new(sx(dur), cy - 1.0 * u)], Stroke::new(1.0, Color32::from_gray(0xb0)));
                p.line_segment([Pos2::new(sx(0.0), cy + 1.0 * u), Pos2::new(sx(dur), cy + 1.0 * u)], Stroke::new(1.0, Color32::from_gray(0xb0)));
                let frame = Rect::from_min_max(Pos2::new(sx(start), strip.top()), Pos2::new(sx(start + span).max(sx(start) + 2.0), strip.bottom()));
                // As rekordbox's: the frame drags the lanes' view; the decks do not move.
                let resp = ui.interact(frame, ui.scope_id().with("mpl-frame"), Sense::drag());
                if resp.dragged() {
                    start = clamp(start + f64::from(resp.drag_delta().x) * total / f64::from(strip.width()));
                    self.perf.mpl.start = start;
                }
                let frame = Rect::from_min_max(Pos2::new(sx(start), strip.top()), Pos2::new(sx(start + span).max(sx(start) + 2.0), strip.bottom()));
                p.rect_stroke(frame, 0.0, Stroke::new(1.2, Color32::WHITE), egui::StrokeKind::Inside);
                p.rect_filled(Rect::from_center_size(Pos2::new(sx(d.player.position_s()), cy), Vec2::splat(2.0 * u)), 0.0, Color32::WHITE);
            }
            // The ruler: mm:ss every 14 s with a tick under it.
            let ry = strip.bottom() + 8.0 * u;
            let px_per_s = wave_w / span as f32;
            let mut t = (start.max(0.0) / RULER_S).ceil() * RULER_S;
            while t <= start + span {
                let x = wave_left + ((t - start) as f32) * px_per_s;
                let secs = t.round() as u32;
                p.text(Pos2::new(x, ry), egui::Align2::CENTER_CENTER, format!("{:02}:{:02}", secs / 60, secs % 60), egui::FontId::proportional(8.0 * u), Color32::from_gray(0xc8));
                p.line_segment([Pos2::new(x, ry + 5.0 * u), Pos2::new(x, ry + 9.0 * u)], Stroke::new(1.0, Color32::from_gray(0x90)));
                t += RULER_S;
            }
        }

        // Lanes.
        let foot = 14.0 * u;
        let lanes = Rect::from_min_max(Pos2::new(r.left(), bar.bottom() + 32.0 * u), Pos2::new(r.right(), r.bottom() - foot));
        let lane_h = lanes.height() / order.len() as f32;
        let color = self.prefs.wave_color();
        let count = self.prefs.beat_count;
        for (k, n) in order.iter().enumerate() {
            let i = usize::from(n - 1);
            let lane = Rect::from_min_max(Pos2::new(lanes.left(), lanes.top() + lane_h * k as f32), Pos2::new(lanes.right(), lanes.top() + lane_h * (k + 1) as f32 - 3.0 * u));
            let tag = Rect::from_min_max(lane.min, Pos2::new(lane.left() + 74.0 * u, lane.bottom()));
            p.rect_filled(tag, 0.0, Color32::from_gray(0x1a));
            p.text(Pos2::new(tag.left() + 7.0 * u, tag.center().y + 2.0 * u), egui::Align2::LEFT_CENTER, n.to_string(), theme::bold(8.0 * u), DIM_TEXT);
            // [ ] : this deck's MIX IN and MIX OUT; a lit one clears it.
            let pill = Rect::from_center_size(Pos2::new(tag.left() + 44.0 * u, tag.center().y), Vec2::new(46.0 * u, 18.0 * u));
            p.rect_filled(pill, 9.0 * u, Color32::from_gray(0x24));
            let is_in = self.perf.mpl.inn.is_some_and(|(d, _)| d == i);
            let is_out = self.perf.mpl.out.is_some_and(|(d, _)| d == i);
            for (j, (glyph, lit)) in [("[", is_in), ("]", is_out)].into_iter().enumerate() {
                let br = Rect::from_center_size(Pos2::new(pill.center().x + (j as f32 - 0.5) * 20.0 * u, pill.center().y), Vec2::new(18.0 * u, 16.0 * u));
                let resp = ui.interact(br, ui.scope_id().with(("mpl-mark", i, j)), Sense::click()).on_hover_text(
                    "Displays that the MIX POINT has been set.\nThe MIX POINT setting can be canceled by clicking this button after the MIX POINT has been set.",
                );
                if lit {
                    p.rect_filled(br, 2.0, POINT);
                }
                p.text(br.center(), egui::Align2::CENTER_CENTER, glyph, theme::bold(9.0 * u), Color32::WHITE);
                if resp.clicked() && lit {
                    if j == 0 {
                        self.perf.mpl.inn = None;
                    } else {
                        self.perf.mpl.out = None;
                    }
                    self.perf.mpl.linked = false;
                    self.mpl_unmute();
                }
            }
            // The waveform, lined up: the MIX IN deck where it would be against the MIX OUT one.
            let wave_r = Rect::from_min_max(Pos2::new(tag.right() + 2.0 * u, lane.top()), lane.max);
            let id = self.perf.decks[i].track;
            let a = id.and_then(|id| self.analysis_for(id));
            let cues = id.and_then(|id| self.lib.track(id)).map(|t| t.cues.clone()).unwrap_or_default();
            let d = &self.perf.decks[i];
            let own = d.player.position_s();
            let view = self.mpl_lane_start(i, order);
            let wave = d.player.wave.clone().filter(|_| d.player.track_id == id);
            // Real time across the lane: a faster deck shows more of its track.
            let span = VISIBLE_S * speed(d.c()) as f32;
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(wave_r));
            let _ = waveform::detail(
                &mut child,
                wave_r.size(),
                a.as_deref(),
                view,
                span,
                &cues,
                None,
                None,
                color,
                &waveform::GridView { editing: false, marker: None, area: None, count, phrases: false, perf: true, at: 0.0, still: Some(own) },
                wave.as_deref(),
            );
            let x_of = |t: f64| wave_r.left() + ((t - view) / f64::from(span)) as f32 * wave_r.width();
            for (pt, glyph) in [(self.perf.mpl.inn.filter(|(d, _)| *d == i), "["), (self.perf.mpl.out.filter(|(d, _)| *d == i), "]")] {
                if let Some((_, t)) = pt {
                    let x = x_of(t);
                    if wave_r.x_range().contains(x) {
                        p.line_segment([Pos2::new(x, wave_r.top()), Pos2::new(x, wave_r.bottom())], Stroke::new(1.5, POINT));
                        let lab = Rect::from_min_size(Pos2::new(x - 6.0 * u, wave_r.top()), Vec2::new(12.0 * u, 11.0 * u));
                        p.rect_filled(lab, 1.0, POINT);
                        p.text(lab.center(), egui::Align2::CENTER_CENTER, glyph, theme::bold(8.0 * u), Color32::WHITE);
                    }
                }
            }
            // A click by a cue marker sets the point being chosen there.
            let resp = ui.interact(wave_r, ui.scope_id().with(("mpl-lane", i)), Sense::click());
            if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
                let near = self.mpl_cues(i).into_iter().map(|t| (t, (x_of(t) - pos.x).abs())).filter(|(_, dx)| *dx < 10.0 * u).min_by(|a, b| a.1.total_cmp(&b.1));
                match near {
                    Some((t, _)) => {
                        self.mpl_set(i, t);
                    }
                    None => {
                        self.status = "Invalid operation. MIX POINT was not moved. MIX POINT can be moved by clicking a Cue marker/waveform/MIX POINT SELECT button.".into();
                    }
                }
            }
            resp.on_hover_text(if self.perf.mpl.mode_in {
                "To select a MIX POINT, click a Cue marker on the Enlarged Waveform for a [MIX IN] deck or click the MIX POINT SELECT button."
            } else {
                "To select a MIX POINT, click a Cue marker on the Enlarged Waveform for a [MIX OUT] deck or click the MIX POINT SELECT button."
            });
        }

        // The points and, while linked, the time to the mix.
        let fy = r.bottom() - foot / 2.0;
        let clock = |t: f64| format!("{:02}:{:04.1}", (t / 60.0) as u32, t % 60.0);
        let point = |m: Option<(usize, f64)>| m.map(|(d, t)| format!("DECK {}  {}", d + 1, clock(t))).unwrap_or_default();
        let small = egui::FontId::proportional(8.0 * u);
        p.text(Pos2::new(r.left() + 12.0 * u, fy), egui::Align2::LEFT_CENTER, format!("MIX IN :  {}", point(self.perf.mpl.inn)), small.clone(), DIM_TEXT);
        p.text(Pos2::new(r.left() + 160.0 * u, fy), egui::Align2::LEFT_CENTER, format!("MIX OUT :  {}", point(self.perf.mpl.out)), small.clone(), DIM_TEXT);
        if let (true, Some((od, op))) = (self.perf.mpl.linked, self.perf.mpl.out) {
            let o = &self.perf.decks[od];
            let left = ((op - o.player.position_s()) / speed(o.c())).max(0.0);
            p.text(Pos2::new(r.left() + 320.0 * u, fy), egui::Align2::LEFT_CENTER, format!("MIX POINT LINK:  -{}", clock(left)), small, POINT);
        }
    }
}
