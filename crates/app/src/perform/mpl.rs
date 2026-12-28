//! MIX POINT LINK, as rekordbox's (`MixPointLinkComp`, `DjPlayerMixPointLink`): a MIX OUT
//! point on the playing deck and a MIX IN point on a paused one, both taken from their hot or
//! memory cues; MIX POINT LINK then starts the MIX IN deck by itself, beat-synced, so that its
//! point arrives together with the MIX OUT point. With SILENT on, the MIX IN deck is muted
//! up to its Silent end point, which SILENT EDIT moves (at first it is the MIX IN point).
//!
//! Up to four links wait or run at once, A to D after their MIX OUT decks: the MIX IN deck of
//! one can be the MIX OUT deck of the next, so deck 1 leads into 2 and that into 3.
//!
//! The panel takes the enlarged waveforms' place: the toolbar (MIX IN / MIX OUT, MIX POINT
//! SELECT < >, SILENT and its EDIT, ↔ and MIX POINT LINK), the tracks as lines with a frame
//! round the part shown, a lane per deck with its [ ] marks and its waveform lined up on the mix
//! point, and the points and the time left under them. Its settings are Preferences ›
//! Controller › MIX POINT LINK (rekordbox's manual, p. 237).

use super::{e, flat, Look, BTN, DIM_TEXT};
use crate::{theme, waveform, App};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

/// The zoom steps: seconds shown across a lane, as rekordbox's, and between the ruler's labels.
const ZOOMS: [(f32, f64); 10] = [(8.0, 2.0), (16.0, 4.0), (48.0, 8.0), (84.0, 14.0), (120.0, 20.0), (240.0, 40.0), (480.0, 80.0), (720.0, 120.0), (1260.0, 210.0), (1800.0, 300.0)];
/// "Display only when waveform is enlarged": the grid shows up to this step.
const GRID_ZOOMS: usize = 5;
const POINT: Color32 = Color32::from_rgb(0x3d, 0x8b, 0xff);
/// A point without a link.
const SET: Color32 = Color32::from_gray(0x9a);

/// Preferences › Controller › MIX POINT LINK.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MplSettings {
    /// Enable MIX POINT LINK Function.
    pub enable: bool,
    /// Default MIX POINT Setting: MIX IN, else MIX OUT.
    pub default_in: bool,
    /// Automatically switches between MIX IN/MIX OUT.
    pub auto_switch: bool,
    pub time: bool,
    pub grid: bool,
    /// Display only when waveform is enlarged.
    pub grid_near: bool,
    /// Automatically changes the BEAT/BPM SYNC setting.
    pub bpm_sync: bool,
    /// Automatically limits the zoom out range.
    pub zoom_limit: bool,
}

impl Default for MplSettings {
    fn default() -> Self {
        MplSettings { enable: true, default_in: false, auto_switch: true, time: true, grid: true, grid_near: true, bpm_sync: false, zoom_limit: true }
    }
}

/// A MIX OUT and a MIX IN point, and the link between them.
#[derive(Clone, Default)]
pub struct Pair {
    /// (deck, seconds) of the MIX OUT and MIX IN points.
    pub out: Option<(usize, f64)>,
    pub inn: Option<(usize, f64)>,
    pub silent: bool,
    /// SILENT EDIT: a click on the MIX IN deck's lane moves the Silent end point.
    silent_edit: bool,
    /// The Silent end point (seconds), when it is not the MIX IN point.
    silent_end: Option<f64>,
    /// The tracks the points were set on, MIX IN first: another one on the deck clears its point.
    tracks: [Option<u32>; 2],
    /// MIX POINT LINK is set: the MIX IN deck waits to start, or plays toward its point.
    pub linked: bool,
    started: bool,
    muted: Option<usize>,
}

impl Pair {
    /// Its name, after its MIX OUT deck.
    fn letter(&self) -> &'static str {
        self.out.map_or("", |(d, _)| ["A", "B", "C", "D"][d.min(3)])
    }

    /// The seconds of its MIX IN (true) or MIX OUT point, if that is on deck `i`.
    fn on(&self, inn: bool, i: usize) -> Option<f64> {
        if inn { self.inn } else { self.out }.filter(|(d, _)| *d == i).map(|(_, t)| t)
    }
}

#[derive(Default)]
pub struct Mpl {
    /// The toolbar's MIX IN (true) or MIX OUT: which point MIX POINT SELECT and a click on a
    /// cue set.
    pub mode_in: bool,
    /// The points the toolbar works on.
    pub cur: Pair,
    /// The other links, all set.
    rest: Vec<Pair>,
    /// Where the lanes' still view starts, in the first lane's track (seconds): set by dragging
    /// the overview frame, back to the start when another track is loaded there.
    start: f64,
    start_track: Option<u32>,
    /// The wheel's turn towards the next zoom step.
    wheel: f32,
    /// The Default MIX POINT Setting has been taken over (or changed since).
    default_in: Option<bool>,
}

impl Mpl {
    fn pairs(&self) -> impl Iterator<Item = &Pair> {
        std::iter::once(&self.cur).chain(&self.rest)
    }

    /// The set link with deck `i` as its MIX IN (true) or MIX OUT deck.
    fn link_on(&self, inn: bool, i: usize) -> Option<&Pair> {
        self.pairs().find(|p| p.linked && p.on(inn, i).is_some())
    }

    /// The toolbar turns to the set link with deck `i` as its MIX IN (true) or MIX OUT deck,
    /// unless points not linked yet would be lost; false if it did not.
    fn select(&mut self, inn: bool, i: usize) -> bool {
        if self.cur.on(inn, i).is_some() {
            return true;
        }
        let Some(k) = self.rest.iter().position(|p| p.on(inn, i).is_some()) else { return false };
        if !self.cur.linked && self.cur.inn.or(self.cur.out).is_some() {
            return false;
        }
        let was = std::mem::replace(&mut self.cur, self.rest.remove(k));
        if was.linked {
            self.rest.push(was);
        }
        true
    }

    /// The toolbar's link is over: on to the one that follows it, or another.
    fn next(&mut self) {
        let deck = std::mem::take(&mut self.cur).inn.map(|(d, _)| d);
        if !self.rest.is_empty() {
            let k = self.rest.iter().position(|p| deck.is_some_and(|d| p.on(false, d).is_some())).unwrap_or(0);
            self.cur = self.rest.remove(k);
        }
    }
}

/// A track without a constant BPM: its tempo changes on the way.
fn tempo_varies(a: &rekordcraft_core::analysis::Analysis) -> bool {
    a.sections().windows(2).any(|w| (w[0].bpm - w[1].bpm).abs() > 0.005)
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

    /// The seconds until `p`'s points meet. A MIX OUT deck that itself waits for its link gets
    /// there after that one's.
    fn mpl_left(&self, p: &Pair) -> Option<f64> {
        let (mut left, mut at) = (0.0, p.out?);
        // Four decks: no chain is longer.
        for _ in 0..4 {
            let (d, t) = at;
            let player = &self.perf.decks[d].player;
            let before = self.perf.mpl.link_on(true, d).filter(|q| !q.started && !player.is_playing());
            match before.and_then(|q| q.out.zip(q.inn)) {
                Some((out, (_, ip))) => {
                    left += (t - ip) / speed(player.controls());
                    at = out;
                }
                None => return Some(left + (t - player.position_s()) / speed(player.controls())),
            }
        }
        None
    }

    /// Where `p`'s MIX IN deck would be now, lined up with its MIX OUT deck: its point less the
    /// time left to the MIX OUT point at its own speed.
    fn mpl_virtual_in(&self, p: &Pair) -> Option<f64> {
        let (id, ip) = p.inn?;
        Some(ip - self.mpl_left(p)? * speed(self.perf.decks[id].c()))
    }

    /// Where lane `i`'s still view starts in its track: the first lane's start, the same real
    /// time on the other decks; decks with points set are lined up so the points meet.
    fn mpl_lane_start(&self, i: usize, order: &[u8]) -> f64 {
        let m = &self.perf.mpl;
        let mut starts = [None; 4];
        let Some(&n0) = order.first() else { return m.start };
        starts[usize::from(n0 - 1)] = Some(m.start);
        // From one deck to the next along the links.
        for _ in 1..starts.len() {
            for (o, n) in m.pairs().filter_map(|p| p.out.zip(p.inn)) {
                for ((a, ta), (b, tb)) in [(o, n), (n, o)] {
                    if let (Some(from), None) = (starts[a], starts[b]) {
                        starts[b] = Some(tb + (from - ta) / speed(self.perf.decks[a].c()) * speed(self.perf.decks[b].c()));
                    }
                }
            }
        }
        starts[i].unwrap_or(m.start)
    }

    /// The start and the end of deck `i`'s track and its position, in the first lane's time.
    fn mpl_line(&self, i: usize, order: &[u8]) -> Option<[f64; 3]> {
        let d = &self.perf.decks[i];
        let dur = d.player.wave.as_ref().filter(|_| d.track.is_some()).map(|w| w.duration_s()).filter(|d| *d > 0.0)?;
        let first = speed(self.perf.decks[usize::from(order.first()? - 1)].c());
        let (start, own) = (self.mpl_lane_start(i, order), speed(d.c()));
        Some([0.0, dur, d.player.position_s()].map(|t| self.perf.mpl.start + (t - start) / own * first))
    }

    /// A turn of the wheel over the tracks' lines: one step nearer (up) or further, about the
    /// middle of the view. With the limit on, not beyond the longest (`total` seconds).
    fn mpl_zoom(&mut self, turned: f32, total: f64) {
        let m = &mut self.perf.mpl;
        m.wheel += turned;
        if m.wheel.abs() < 40.0 {
            return;
        }
        let nearer = std::mem::take(&mut m.wheel) > 0.0;
        let k = usize::from(self.prefs.perf_mpl_zoom).min(ZOOMS.len() - 1);
        let to = if nearer { k.saturating_sub(1) } else { (k + 1).min(ZOOMS.len() - 1) };
        if to == k || (!nearer && self.prefs.settings.mpl.zoom_limit && f64::from(ZOOMS[k].0) >= total) {
            return;
        }
        self.perf.mpl.start += f64::from(ZOOMS[k].0 - ZOOMS[to].0) / 2.0;
        self.prefs.perf_mpl_zoom = to as u8;
        self.save_prefs();
    }

    /// Both points set: the view goes to where they meet, if that is out of it.
    fn mpl_reveal(&mut self, order: &[u8], visible: f64) {
        let (Some((od, op)), Some(_), Some(&n0)) = (self.perf.mpl.cur.out, self.perf.mpl.cur.inn, order.first()) else { return };
        let first = speed(self.perf.decks[usize::from(n0 - 1)].c());
        let start = self.perf.mpl.start;
        let at = start + (op - self.mpl_lane_start(od, order)) / speed(self.perf.decks[od].c()) * first;
        let span = visible * first;
        if !(start..start + span).contains(&at) {
            self.perf.mpl.start = at - span / 2.0;
        }
    }

    /// Set a point on deck `i` at `t`, with rekordbox's checks; false (and the message) if not.
    /// With the toolbar's link set, it is the first point of another one.
    fn mpl_set(&mut self, i: usize, t: f64) -> bool {
        let m = &mut self.perf.mpl;
        let inn = m.mode_in;
        let after = m.link_on(true, i).and_then(|p| p.on(true, i));
        let refuse = if m.link_on(inn, i).is_some() {
            // The toolbar goes to that link, to switch it off.
            m.select(inn, i);
            Some("Invalid operation. Cannot operate since MIX POINT is set.")
        } else if inn && m.pairs().any(|p| p.on(false, i).is_some()) {
            Some("Invalid operation. MIX POINT (MIX IN) cannot be set on a deck with a MIX POINT (MIX OUT).")
        } else if inn && self.perf.decks[i].player.is_playing() {
            Some("Invalid operation. MIX POINT SELECT cannot be used with deck currently being played. Use a deck currently being paused.")
        } else if !inn && !m.cur.linked && m.cur.on(true, i).is_some() {
            Some("Invalid operation. When changing the deck for a MIX POINT, first clear the current MIX POINT (MIX IN).")
        } else if !inn && !m.cur.linked && m.cur.out.is_some_and(|(d, _)| d != i) {
            Some("Invalid operation. When changing the deck for a MIX POINT, first clear the current MIX POINT (MIX OUT).")
        } else if inn && !m.cur.linked && m.cur.inn.is_some_and(|(d, _)| d != i) {
            Some("Invalid operation. When changing the deck for a MIX POINT, first clear the current MIX POINT (MIX IN).")
        } else if !inn && after.is_some_and(|ip| t <= ip) {
            Some("Invalid operation. Set MIX POINT (MIX OUT) after MIX POINT (MIX IN).")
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
        let track = self.perf.decks[i].track;
        let m = &mut self.perf.mpl;
        if m.cur.linked {
            let set = std::mem::take(&mut m.cur);
            m.rest.push(set);
        }
        if inn {
            m.cur.inn = Some((i, t));
            m.cur.tracks[0] = track;
            m.cur.silent_end = None;
        } else {
            m.cur.out = Some((i, t));
            m.cur.tracks[1] = track;
        }
        true
    }

    /// Clear the toolbar's MIX IN (true) or MIX OUT point, and the link with it.
    fn mpl_clear(&mut self, inn: bool) {
        self.mpl_unlink();
        let p = &mut self.perf.mpl.cur;
        if inn {
            (p.inn, p.silent_end, p.silent_edit) = (None, None, false);
        } else {
            p.out = None;
        }
    }

    /// Clear deck `i`'s MIX IN (true) or MIX OUT point, whichever link it is of.
    fn mpl_clear_on(&mut self, inn: bool, i: usize) {
        if self.perf.mpl.select(inn, i) {
            self.mpl_clear(inn);
        } else if let Some(k) = self.perf.mpl.rest.iter().position(|p| p.on(inn, i).is_some()) {
            self.mpl_drop(k);
        }
    }

    /// The toolbar's link is off, its points stay.
    fn mpl_unlink(&mut self) {
        let mut p = std::mem::take(&mut self.perf.mpl.cur);
        let was = std::mem::take(&mut p.linked);
        self.mpl_unmute(&mut p);
        let next = p.inn.map(|(d, _)| d).filter(|_| was);
        self.perf.mpl.cur = p;
        self.mpl_unfollow(next);
    }

    /// One of the other links goes, points and all.
    fn mpl_drop(&mut self, k: usize) {
        let mut p = self.perf.mpl.rest.remove(k);
        self.mpl_unmute(&mut p);
        self.mpl_unfollow(p.inn.map(|(d, _)| d));
    }

    /// Deck `i` is not started by a link any more: the one that goes on from there goes too,
    /// unless the deck plays already.
    fn mpl_unfollow(&mut self, i: Option<usize>) {
        let Some(i) = i.filter(|i| !self.perf.decks[*i].player.is_playing()) else { return };
        if self.perf.mpl.cur.linked && self.perf.mpl.cur.on(false, i).is_some() {
            self.mpl_unlink();
        } else if let Some(k) = self.perf.mpl.rest.iter().position(|p| p.on(false, i).is_some()) {
            self.mpl_drop(k);
        } else {
            return;
        }
        self.status = "MIX POINT LINK setting has been disabled.".into();
    }

    /// Every link is off; the toolbar's points stay.
    fn mpl_unlink_all(&mut self) {
        while !self.perf.mpl.rest.is_empty() {
            self.mpl_drop(0);
        }
        self.mpl_unlink();
    }

    /// Whether the panel is there: the function can be switched off.
    pub(super) fn mpl_shown(&self) -> bool {
        self.prefs.perf_show_mpl && self.prefs.settings.mpl.enable && !self.perf_slim()
    }

    /// The link and the panel go when something starts that they do not go together with.
    pub(super) fn mpl_close(&mut self) {
        self.mpl_unlink_all();
        if std::mem::take(&mut self.prefs.perf_show_mpl) {
            self.save_prefs();
        }
    }

    /// Show or hide the panel (its icon in the top bar, or a key).
    pub(super) fn mpl_show(&mut self) {
        if self.perf.automix.running() {
            self.status = "Invalid operation. MIX POINT LINK panel cannot be displayed while Automix is operating.".into();
        } else if self.link_on() {
            self.status = "Invalid operation. MIX POINT LINK panel cannot be displayed while Ableton Link is operating.".into();
        } else if self.prefs.settings.mpl.enable && !self.perf_slim() {
            self.prefs.perf_show_mpl ^= true;
        }
    }

    /// Where a click at `t` on deck `i`'s lane puts a point: with the deck's Q on, on the beat.
    fn mpl_snap(&mut self, i: usize, t: f64) -> f64 {
        let snap = self.prefs.settings.controller.quantize.snap;
        let a = self.perf.decks[i].track.and_then(|id| self.analysis_for(id));
        let Some(a) = a.filter(|_| snap.on && self.perf.decks[i].c().quantize.get_bool()) else { return t };
        let at = |k: usize| f64::from(a.beats[k].time_ms) / 1000.0;
        let k = a.beats.partition_point(|b| f64::from(b.time_ms) / 1000.0 <= t).saturating_sub(1);
        if k + 1 >= a.beats.len() {
            return t;
        }
        let (from, to) = (at(k), at(k + 1));
        let parts = f64::from(snap.part.max(1));
        from + ((t - from) / (to - from) * parts).round().max(0.0) / parts * (to - from)
    }

    /// A click on deck `i`'s lane: on the cue marker at `cue`, or at `t`.
    fn mpl_click(&mut self, i: usize, t: f64, cue: Option<f64>) {
        let to = match cue {
            Some(t) => t,
            None => self.mpl_snap(i, t).clamp(0.0, self.perf.decks[i].player.duration_s()),
        };
        if let Some((_, ip)) = self.perf.mpl.cur.inn.filter(|(d, _)| self.perf.mpl.cur.silent_edit && *d == i) {
            self.perf.mpl.cur.silent_end = Some(to.min(ip));
            return;
        }
        if self.mpl_set(i, to) && self.prefs.settings.mpl.auto_switch {
            self.perf.mpl.mode_in ^= true;
        }
    }

    fn mpl_silent(&mut self) {
        self.perf.mpl.cur.silent ^= true;
        if !self.perf.mpl.cur.silent {
            let mut p = std::mem::take(&mut self.perf.mpl.cur);
            p.silent_edit = false;
            self.mpl_unmute(&mut p);
            self.perf.mpl.cur = p;
        }
    }

    fn mpl_silent_edit(&mut self) {
        let m = &mut self.perf.mpl.cur;
        if m.linked {
            self.status = "Invalid operation. Cannot turn on SILENT EDIT because the track is set to start playing automatically.".into();
        } else if m.silent && m.inn.is_some() {
            m.silent_edit ^= true;
        } else {
            self.status = "Invalid operation. Specify a deck with MIX POINT (MIX IN).".into();
        }
    }

    /// A key of Preferences › Keyboard.
    pub(super) fn mpl_key(&mut self, what: &str) {
        let order: Vec<u8> = if self.perf_four() { vec![1, 2, 3, 4] } else { vec![1, 2] };
        match what {
            "panel" => {
                self.mpl_show();
                self.save_prefs();
            }
            _ if !self.mpl_shown() => {}
            "toggle" => self.perf.mpl.mode_in ^= true,
            "next" => self.mpl_select(true, &order),
            "back" => self.mpl_select(false, &order),
            "silent" => self.mpl_silent(),
            "silent_edit" => self.mpl_silent_edit(),
            "link" => self.mpl_link(),
            "clear_in" => self.mpl_clear(true),
            "clear_out" => self.mpl_clear(false),
            _ => {}
        }
    }

    /// A controller's button on deck `n`: of the link that deck is the MIX IN deck of, or else
    /// as on screen.
    pub(crate) fn mpl_control(&mut self, n: u8, what: &str) {
        let i = usize::from(n) - 1;
        if matches!(what, "link" | "silent") && self.mpl_shown() && self.perf.mpl.link_on(true, i).is_some() && !self.perf.mpl.select(true, i) {
            // Other points are being set, and stay: that link can only go.
            match what {
                "link" => self.mpl_clear_on(true, i),
                _ => self.status = "Invalid operation. Cannot operate since MIX POINT is set.".into(),
            }
            return;
        }
        self.mpl_key(what);
    }

    /// Whether deck `i`'s MIX POINT LINK and SILENT lights are on.
    pub(super) fn mpl_lit(&self, i: usize) -> [bool; 2] {
        let set = self.perf.mpl.pairs().find(|p| p.on(true, i).is_some());
        [set.is_some_and(|p| p.linked), set.is_some_and(|p| p.silent)]
    }

    /// MIX POINT SELECT < or >: the deck's previous or next cue as the point being set.
    fn mpl_select(&mut self, next: bool, order: &[u8]) {
        let m = &self.perf.mpl;
        let decks: Vec<usize> = order.iter().map(|n| usize::from(n - 1)).filter(|&i| self.perf.decks[i].player.is_ready()).collect();
        // With the toolbar's link set, the next one: on from a deck a link starts, or a playing one.
        let held = if m.cur.linked { None } else if m.mode_in { m.cur.inn } else { m.cur.out };
        let deck = held.map(|(d, _)| d).or_else(|| {
            let mut free = decks.iter().copied().filter(|&i| m.link_on(m.mode_in, i).is_none());
            if m.mode_in {
                free.find(|&i| !self.perf.decks[i].player.is_playing() && m.pairs().all(|p| p.on(false, i).is_none()))
            } else {
                let last = m.cur.inn.map(|(d, _)| d).filter(|_| m.cur.linked);
                let can: Vec<usize> = free.filter(|&i| self.perf.decks[i].player.is_playing() || m.link_on(true, i).is_some()).collect();
                last.filter(|i| can.contains(i)).or(can.first().copied())
            }
        });
        let Some(i) = deck else {
            self.status = if m.cur.linked {
                "Invalid operation. Cannot operate since MIX POINT is set.".into()
            } else if m.mode_in {
                "Invalid operation. MIX POINT SELECT cannot be used with deck currently being played. Use a deck currently being paused.".into()
            } else {
                "Invalid operation. MIX POINT SELECT can be used while tracks on another decks are playing.".into()
            };
            return;
        };
        let cues = self.mpl_cues(i);
        let started = m.link_on(true, i).filter(|_| !m.mode_in).and_then(|p| p.on(true, i));
        let from = held.map(|(_, t)| t).or(started).unwrap_or_else(|| self.perf.decks[i].player.position_s());
        let pick = if next { cues.iter().copied().find(|t| *t > from + 0.01) } else { cues.iter().rev().copied().find(|t| *t < from - 0.01) };
        match pick.or(if held.is_none() && started.is_none() { cues.first().copied() } else { None }) {
            Some(t) => {
                self.mpl_set(i, t);
            }
            None if cues.is_empty() => self.status = "Select Hot Cues/Memory Cues in order as MIX POINT.".into(),
            None => {}
        }
    }

    fn mpl_unmute(&self, p: &mut Pair) {
        if let Some(i) = p.muted.take() {
            e().set(&self.perf.decks[i].c().mute, 0.0);
        }
    }

    fn mpl_link(&mut self) {
        if self.perf.mpl.cur.linked {
            // Again to edit: the link is off, the points stay.
            self.mpl_unlink();
            return;
        }
        if self.link_on() {
            self.status = "Invalid operation. MIX POINT LINK function is not available while Ableton Link is operating.".into();
            return;
        }
        let (Some((od, _)), Some((id, _))) = (self.perf.mpl.cur.out, self.perf.mpl.cur.inn) else {
            self.status = "Invalid operation. Specify a deck currently being played or a deck with MIX POINT (MIX IN).".into();
            return;
        };
        if self.perf.decks[id].player.is_playing() {
            self.status = "Invalid operation. MIX POINT SELECT cannot be used with deck currently being played. Use a deck currently being paused.".into();
            return;
        }
        // With BEAT SYNC on (as in rekordbox it is not switched on here) it follows the MIX OUT
        // deck. The beats of a track without a constant BPM do not stay together: BPM SYNC then,
        // if set so.
        let (o, i) = (self.perf.decks[od].c(), self.perf.decks[id].c());
        if i.p.sync_enabled.get_bool() {
            // A MIX OUT deck that waits for its own link leads once it plays.
            if self.perf.mpl.link_on(true, od).is_none() {
                e().set(&o.p.sync_leader, 1.0);
            }
            if self.prefs.settings.mpl.bpm_sync && !self.prefs.settings.controller.bpm_sync {
                let varies = [od, id].into_iter().any(|k| self.perf.decks[k].track.and_then(|t| self.analysis_for(t)).is_some_and(|a| tempo_varies(&a)));
                if varies {
                    self.prefs.settings.controller.bpm_sync = true;
                    self.save_prefs();
                }
            }
        }
        let m = &mut self.perf.mpl.cur;
        m.linked = true;
        m.started = false;
        m.silent_edit = false;
    }

    /// Per frame: the MIX IN deck of a link starts when its point is due, muted until its point
    /// with SILENT; the link ends there.
    pub(super) fn mpl_tick(&mut self, ctx: &egui::Context) {
        let s = &self.prefs.settings.mpl;
        if self.perf.mpl.default_in != Some(s.default_in) {
            self.perf.mpl.default_in = Some(s.default_in);
            self.perf.mpl.mode_in = s.default_in;
        }
        if !s.enable && self.perf.mpl.pairs().any(|p| p.inn.or(p.out).is_some()) {
            self.mpl_unlink_all();
            self.mpl_clear(true);
            self.mpl_clear(false);
        }
        // Another track on a deck.
        let changed = |app: &App, p: &Pair, inn: bool| {
            let (point, track) = if inn { (p.inn, p.tracks[0]) } else { (p.out, p.tracks[1]) };
            point.is_some_and(|(d, _)| app.perf.decks[d].track != track)
        };
        for inn in [true, false] {
            if changed(self, &self.perf.mpl.cur, inn) {
                self.mpl_clear(inn);
            }
        }
        while let Some(k) = self.perf.mpl.rest.iter().position(|p| changed(self, p, true) || changed(self, p, false)) {
            self.mpl_drop(k);
        }
        if !self.perf.mpl.pairs().any(|p| p.linked) {
            return;
        }
        ctx.request_repaint();
        let mut k = 0;
        while k < self.perf.mpl.rest.len() {
            let mut p = self.perf.mpl.rest[k].clone();
            self.mpl_run(&mut p);
            if p.linked {
                self.perf.mpl.rest[k] = p;
                k += 1;
            } else {
                self.perf.mpl.rest.remove(k);
            }
        }
        if self.perf.mpl.cur.linked {
            let mut p = self.perf.mpl.cur.clone();
            let reached = self.mpl_run(&mut p);
            self.perf.mpl.cur = p;
            if reached {
                self.perf.mpl.next();
            }
        }
    }

    /// Link `p`'s part of a frame; true when it reached its point.
    fn mpl_run(&mut self, p: &mut Pair) -> bool {
        let (Some((od, _)), Some((id, ip))) = (p.out, p.inn) else {
            p.linked = false;
            return false;
        };
        let d = &self.perf.decks[id];
        if !p.started {
            let at = self.mpl_virtual_in(p).unwrap_or(-1.0);
            if self.perf.decks[od].player.is_playing() && at >= 0.0 {
                if d.c().p.sync_enabled.get_bool() {
                    e().set(&self.perf.decks[od].c().p.sync_leader, 1.0);
                }
                d.player.seek(at);
                e().set(&d.c().play, 1.0);
                if p.silent && at < p.silent_end.unwrap_or(ip) {
                    e().set(&d.c().mute, 1.0);
                    p.muted = Some(id);
                }
                p.started = true;
            }
            return false;
        }
        let at = d.player.position_s();
        if p.muted.is_some() && at >= p.silent_end.unwrap_or(ip) {
            self.mpl_unmute(p);
        }
        // At its point the link is done; stopped before, only its points stay.
        let reached = at >= ip;
        if reached || !d.player.is_playing() {
            self.mpl_unmute(p);
            p.linked = false;
        }
        reached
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
        let silent = self.perf.mpl.cur.silent;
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
            self.mpl_silent();
        }
        let er = at(186.0, 34.0);
        let can = silent && self.perf.mpl.cur.inn.is_some() && !self.perf.mpl.cur.linked;
        let resp = ui.interact(er, ui.scope_id().with("mpl-edit"), Sense::click()).on_hover_text("SILENT EDIT on/off:\nWhen turned on, the Silent end point can be changed: click the MIX IN deck's waveform between the start of the track and the MIX POINT.");
        let col = if self.perf.mpl.cur.silent_edit { POINT } else if !can { Color32::from_gray(0x60) } else if resp.hovered() { Color32::WHITE } else { DIM_TEXT };
        p.text(er.center(), egui::Align2::CENTER_CENTER, "– EDIT", egui::FontId::proportional(size), col);
        if resp.clicked() {
            self.mpl_silent_edit();
        }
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
        let ready = self.perf.mpl.cur.out.is_some() && self.perf.mpl.cur.inn.is_some();
        let linked = self.perf.mpl.cur.linked;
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

        // As rekordbox's, under the toolbar: the tracks as lines with a frame round the part the
        // lanes show, then a time ruler; both in the first lane's time.
        let settings = self.prefs.settings.mpl.clone();
        let wave_left = r.left() + 76.0 * u;
        let wave_w = r.right() - wave_left;
        let mut visible = ZOOMS[usize::from(self.prefs.perf_mpl_zoom).min(ZOOMS.len() - 1)].0;
        if let Some(&n0) = order.first() {
            let i = usize::from(n0 - 1);
            let track = self.perf.decks[i].track;
            if self.perf.mpl.start_track != track {
                self.perf.mpl.start_track = track;
                self.perf.mpl.start = 0.0;
            }
            let own_speed = speed(self.perf.decks[i].c());
            // The start and the end of each deck's track, and where it is now.
            let lines: Vec<Option<[f64; 3]>> = order.iter().map(|n| self.mpl_line(usize::from(n - 1), order)).collect();
            let lo = lines.iter().flatten().map(|l| l[0]).fold(f64::INFINITY, f64::min);
            let hi = lines.iter().flatten().map(|l| l[1]).fold(f64::NEG_INFINITY, f64::max);
            let strip = Rect::from_min_max(Pos2::new(wave_left, bar.bottom() + 4.0 * u), Pos2::new(r.right() - 2.0 * u, bar.bottom() + 16.0 * u));
            if hi > lo {
                let resp = ui.interact(strip, ui.scope_id().with("mpl-strip"), Sense::hover());
                let turned = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
                if turned != 0.0 {
                    self.mpl_zoom(turned, (hi - lo) / own_speed);
                    visible = ZOOMS[usize::from(self.prefs.perf_mpl_zoom).min(ZOOMS.len() - 1)].0;
                }
                let span = f64::from(visible) * own_speed;
                // The view stands still while the decks play; only the frame moves it, and the
                // frame stops at the ends of the tracks.
                let clamp = |t: f64| t.clamp(lo, (hi - span).max(lo));
                let mut start = clamp(self.perf.mpl.start);
                let total = (hi - lo).max(span);
                let sx = |t: f64| strip.left() + ((t - lo) / total).clamp(0.0, 1.0) as f32 * strip.width();
                let gap = strip.height() / (lines.len() + 1) as f32;
                for (k, l) in lines.iter().enumerate() {
                    let Some([from, to, now]) = *l else { continue };
                    let y = strip.top() + gap * (k + 1) as f32;
                    p.line_segment([Pos2::new(sx(from), y), Pos2::new(sx(to), y)], Stroke::new(1.0, Color32::from_gray(0xb0)));
                    p.rect_filled(Rect::from_center_size(Pos2::new(sx(now), y), Vec2::splat(2.0 * u)), 0.0, Color32::WHITE);
                }
                let frame = |start: f64| Rect::from_min_max(Pos2::new(sx(start), strip.top()), Pos2::new(sx(start + span).max(sx(start) + 2.0), strip.bottom()));
                // As rekordbox's: the frame drags the lanes' view; the decks do not move.
                let resp = ui.interact(frame(start), ui.scope_id().with("mpl-frame"), Sense::drag());
                if resp.dragged() {
                    start = clamp(start + f64::from(resp.drag_delta().x) * total / f64::from(strip.width()));
                }
                self.perf.mpl.start = start;
                p.rect_stroke(frame(start), 0.0, Stroke::new(1.2, Color32::WHITE), egui::StrokeKind::Inside);
            }
            // The ruler: mm:ss with a tick under it.
            if settings.time {
                let (start, span) = (self.perf.mpl.start, f64::from(visible) * own_speed);
                let every = ZOOMS.iter().find(|z| z.0 == visible).map_or(14.0, |z| z.1);
                let ry = strip.bottom() + 8.0 * u;
                let px_per_s = wave_w / span as f32;
                let mut t = (start.max(0.0) / every).ceil() * every;
                while t <= start + span {
                    let x = wave_left + ((t - start) as f32) * px_per_s;
                    let secs = t.round() as u32;
                    p.text(Pos2::new(x, ry), egui::Align2::CENTER_CENTER, format!("{:02}:{:02}", secs / 60, secs % 60), egui::FontId::proportional(8.0 * u), Color32::from_gray(0xc8));
                    p.line_segment([Pos2::new(x, ry + 5.0 * u), Pos2::new(x, ry + 9.0 * u)], Stroke::new(1.0, Color32::from_gray(0x90)));
                    t += every;
                }
            }
        }
        let zoom = ZOOMS.iter().position(|z| z.0 == visible).unwrap_or(3);
        let no_beats = !settings.grid || (settings.grid_near && zoom >= GRID_ZOOMS);

        // Lanes.
        let foot = 14.0 * u;
        let lanes = Rect::from_min_max(Pos2::new(r.left(), bar.bottom() + if settings.time { 32.0 } else { 19.0 } * u), Pos2::new(r.right(), r.bottom() - foot));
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
            // Named after the MIX OUT deck: A for deck 1 … D for deck 4. Grey: set; blue: linked.
            let sets = [true, false].map(|inn| self.perf.mpl.pairs().find(|p| p.on(inn, i).is_some()).cloned());
            for (j, set) in sets.iter().enumerate() {
                let letter = set.as_ref().map_or("", Pair::letter);
                let glyph = if j == 0 { format!("{letter}[") } else { format!("]{letter}") };
                let br = Rect::from_center_size(Pos2::new(pill.center().x + (j as f32 - 0.5) * 20.0 * u, pill.center().y), Vec2::new(18.0 * u, 16.0 * u));
                let resp = ui.interact(br, ui.scope_id().with(("mpl-mark", i, j)), Sense::click()).on_hover_text(
                    "Displays that the MIX POINT has been set.\nThe MIX POINT setting can be canceled by clicking this button after the MIX POINT has been set.",
                );
                if let Some(set) = set {
                    p.rect_filled(br, 8.0 * u, if set.linked { POINT } else { SET });
                }
                p.text(br.center(), egui::Align2::CENTER_CENTER, glyph, theme::bold(9.0 * u), Color32::WHITE);
                if resp.clicked() && set.is_some() {
                    self.mpl_clear_on(j == 0, i);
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
            let span = visible * speed(d.c()) as f32;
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
                &waveform::GridView { editing: false, marker: None, area: None, count, phrases: false, perf: true, at: 0.0, still: Some(own), no_beats, clicks: false },
                wave.as_deref(),
            );
            let x_of = |t: f64| wave_r.left() + ((t - view) / f64::from(span)) as f32 * wave_r.width();
            let dur = self.perf.decks[i].player.duration_s();
            let clip = p.with_clip_rect(wave_r);
            // The part muted by SILENT.
            if let Some((silent, ip)) = sets[0].as_ref().filter(|s| s.silent).and_then(|s| Some((s, s.on(true, i)?))) {
                let end = x_of(silent.silent_end.unwrap_or(ip));
                clip.rect_filled(Rect::from_min_max(Pos2::new(x_of(0.0), wave_r.top()), Pos2::new(end, wave_r.bottom())), 0.0, Color32::from_black_alpha(0xa0));
                let edit = if silent.silent_edit { POINT } else { SET };
                clip.line_segment([Pos2::new(end, wave_r.top()), Pos2::new(end, wave_r.bottom())], Stroke::new(1.0, edit));
            }
            // A frame round what is played: up to the MIX OUT point, from the MIX IN point on. The
            // point has a round mark at the bottom.
            for (set, out) in sets.iter().zip([false, true]) {
                if let Some((set, t)) = set.as_ref().and_then(|s| Some((s, s.on(!out, i)?))) {
                    let (from, to) = if out { (0.0, t) } else { (t, dur) };
                    let frame = Rect::from_min_max(Pos2::new(x_of(from), wave_r.top()), Pos2::new(x_of(to), wave_r.bottom()));
                    clip.rect_stroke(frame, 0.0, Stroke::new(1.5, POINT), egui::StrokeKind::Inside);
                    let c = Pos2::new(x_of(t) + if out { 6.0 } else { -6.0 } * u, wave_r.bottom() - 7.0 * u);
                    clip.circle_filled(c, 5.5 * u, if set.linked { POINT } else { SET });
                    clip.text(c, egui::Align2::CENTER_CENTER, set.letter(), theme::bold(7.5 * u), Color32::WHITE);
                }
            }
            // A click sets the point being chosen: on a cue marker near it, else where it is.
            let resp = ui.interact(wave_r, ui.scope_id().with(("mpl-lane", i)), Sense::click());
            if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
                let near = self.mpl_cues(i).into_iter().map(|t| (t, (x_of(t) - pos.x).abs())).filter(|(_, dx)| *dx < 10.0 * u).min_by(|a, b| a.1.total_cmp(&b.1));
                let t = view + f64::from((pos.x - wave_r.left()) / wave_r.width() * span);
                if self.perf.decks[i].player.is_ready() {
                    self.mpl_click(i, t, near.map(|n| n.0));
                    self.mpl_reveal(order, f64::from(visible));
                }
            }
            resp.on_hover_text(if self.perf.mpl.mode_in {
                "To select a MIX POINT, click a Cue marker or any position on the Enlarged Waveform for a [MIX IN] deck, or click the MIX POINT SELECT button."
            } else {
                "To select a MIX POINT, click a Cue marker or any position on the Enlarged Waveform for a [MIX OUT] deck, or click the MIX POINT SELECT button."
            });
        }

        // The points and, while linked, the time to the mix.
        let fy = r.bottom() - foot / 2.0;
        let clock = |t: f64| format!("{:02}:{:04.1}", (t / 60.0) as u32, t % 60.0);
        let small = egui::FontId::proportional(8.0 * u);
        for (x, name, inn) in [(12.0, "MIX IN", true), (160.0, "MIX OUT", false)] {
            let at = Pos2::new(r.left() + x * u, fy);
            let label = p.text(at, egui::Align2::LEFT_CENTER, format!("{name} :"), small.clone(), DIM_TEXT);
            let Some((d, t)) = (if inn { self.perf.mpl.cur.inn } else { self.perf.mpl.cur.out }) else { continue };
            let secs = t as u32;
            let text = p.text(Pos2::new(label.right() + 6.0 * u, fy), egui::Align2::LEFT_CENTER, format!("DECK{}  {}:{:02}", d + 1, secs / 60, secs % 60), small.clone(), Color32::WHITE);
            let x = Rect::from_center_size(Pos2::new(text.right() + 10.0 * u, fy), Vec2::splat(10.0 * u));
            let resp = ui.interact(x, ui.scope_id().with(("mpl-clear", inn)), Sense::click()).on_hover_text(format!("Clear the MIX POINT on the {name} deck."));
            let col = if resp.hovered() { Color32::WHITE } else { DIM_TEXT };
            for s in [-1.0, 1.0] {
                p.line_segment([x.center() + Vec2::new(-2.5, -2.5 * s) * u, x.center() + Vec2::new(2.5, 2.5 * s) * u], Stroke::new(1.0, col));
            }
            if resp.clicked() {
                self.mpl_clear(inn);
            }
        }
        if let Some(left) = self.mpl_left(&self.perf.mpl.cur).filter(|_| self.perf.mpl.cur.linked) {
            let left = left.max(0.0);
            p.text(Pos2::new(r.left() + 320.0 * u, fy), egui::Align2::LEFT_CENTER, format!("MIX POINT LINK:  -{}", clock(left)), small, POINT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::analysis::{Analysis, GridSection};
    use rekordcraft_core::anlz::Cue;
    use rekordcraft_core::library::{Library, Track};
    use std::path::Path;

    const RATE: u32 = 8_000;
    const PANEL: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1383.0, 188.0) };
    const LEN: f64 = 200.0;

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            app.mpl_tick(ui.ctx());
            app.mpl_panel(ui, PANEL, 1.0, &[1, 2]);
        });
        out.textures_delta.clear();
        out
    }

    fn click(app: &mut App, ctx: &egui::Context, pos: Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        frame(app, ctx, vec![button(true)]);
        frame(app, ctx, vec![button(false)]);
        frame(app, ctx, vec![]);
    }

    fn shows(out: &egui::FullOutput, text: &str) -> bool {
        out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text))
    }

    /// Two silent tracks of 200 s at 120 BPM on decks 1 and 2, the second one's tempo changing
    /// if `varies`; deck 1 has a memory cue at 20 s.
    fn app(dir: &Path, varies: bool) -> (App, egui::Context) {
        app_with(dir, varies, 2)
    }

    /// The same with `decks` decks.
    fn app_with(dir: &Path, varies: bool, decks: u8) -> (App, egui::Context) {
        let mut app = App::test_app();
        app.lib = Library::open(&dir.join("lib")).unwrap();
        app.prefs.settings.auto_cue = Some([false; 4]);
        let samples = vec![0.0; (LEN * f64::from(RATE)) as usize * 2];
        for n in 1..=decks {
            let path = crate::audio::write_wav(dir, &format!("{n}.wav"), RATE, &samples).unwrap();
            let id = app.lib.add_track(Track { path, title: format!("Track {n}"), bpm: 120.0, duration_s: LEN as f32, analyzed: true, ..Default::default() });
            let mut a = Analysis { bpm: 120.0, duration_s: LEN, three_band: vec![1; 3600], color_detail: vec![Default::default(); 30_000], wave: rekordcraft_core::analysis::WAVE, ..Default::default() };
            let mut grid = vec![GridSection { start_ms: 0.0, bpm: 120.0, number: 1 }];
            if varies && n == 2 {
                grid.push(GridSection { start_ms: 100_000.0, bpm: 124.0, number: 1 });
            }
            a.set_sections(&grid);
            app.lib.store_analysis(id, &a).unwrap();
            if n == 1 {
                app.lib.track_mut(id).unwrap().cues = vec![Cue::point(0, 20_000)];
            }
            app.perf_load(n, id);
        }
        let ctx = egui::Context::default();
        for _ in 0..800 {
            let ui_ctx = ctx.clone();
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
            ui_ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.perf_tick(ui)).textures_delta.clear();
            if app.perf.decks[..usize::from(decks)].iter().all(|d| d.player.is_ready()) {
                for d in &app.perf.decks[..usize::from(decks)] {
                    let c = d.c();
                    c.file_bpm.publish(120.0);
                    c.bpm.publish(120.0);
                    c.quantize.publish(1.0);
                    c.p.sync_enabled.publish(0.0);
                    c.play.publish(0.0);
                    c.playposition.publish(0.0);
                }
                return (app, ctx);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never loaded: {}", app.status);
    }

    fn done(mut app: App) {
        for d in &mut app.perf.decks {
            let c = d.c();
            for x in [&c.play, &c.mute, &c.p.sync_enabled, &c.p.sync_leader, &c.playposition] {
                x.publish(0.0);
            }
            d.player.unload();
        }
    }

    /// The place of `t` on lane `k` at 84 s across, from the start of the tracks.
    fn lane(k: usize, t: f64) -> Pos2 {
        let left = 76.0;
        Pos2::new(left + (t / 84.0) as f32 * (PANEL.width() - left), 18.0 + 32.0 + 62.0 * (k as f32 + 0.5))
    }

    #[test]
    fn clicks_set_both_points_on_the_beat_and_clear_them() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app(dir.path(), false);
        frame(&mut app, &ctx, vec![]);
        assert!(!app.perf.mpl.mode_in, "MIX OUT at first");
        // By the memory cue it is the cue; anywhere else the nearest beat, half a second apart.
        click(&mut app, &ctx, lane(0, 20.2));
        assert_eq!(app.perf.mpl.cur.out, Some((0, 20.0)));
        assert!(app.perf.mpl.mode_in, "the other point is next");
        click(&mut app, &ctx, lane(1, 10.1));
        let (d, t) = app.perf.mpl.cur.inn.expect("MIX IN");
        assert!(d == 1 && (t - 10.0).abs() < 1e-6, "{t}");
        assert!(!app.perf.mpl.mode_in);
        // Deck 2's lane is moved so that the points meet: its 40.3 s are 50.3 s along.
        app.perf.mpl.mode_in = true;
        app.prefs.settings.mpl.auto_switch = false;
        app.perf.decks[1].c().quantize.publish(0.0);
        click(&mut app, &ctx, lane(1, 50.3));
        let (_, t) = app.perf.mpl.cur.inn.unwrap();
        assert!((t - 40.3).abs() < 0.05, "Q off: where it was clicked, {t}");
        assert!(app.perf.mpl.mode_in, "it stays without the setting");
        let out = frame(&mut app, &ctx, vec![]);
        assert!(shows(&out, "DECK1  0:20") && shows(&out, "DECK2  0:40") && shows(&out, "A["));
        app.prefs.perf_show_mpl = true;
        app.mpl_key("clear_in");
        assert!(app.perf.mpl.cur.inn.is_none());
        // Another track on the deck: its point goes.
        app.perf.decks[0].track = None;
        frame(&mut app, &ctx, vec![]);
        assert!(app.perf.mpl.cur.out.is_none());
        done(app);
    }

    #[test]
    fn silent_edit_moves_where_the_sound_comes_in() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app(dir.path(), false);
        app.perf.mpl.cur.out = Some((0, 20.0));
        app.perf.mpl.cur.inn = Some((1, 20.0));
        app.perf.mpl.cur.tracks = [app.perf.decks[1].track, app.perf.decks[0].track];
        app.mpl_silent_edit();
        assert!(!app.perf.mpl.cur.silent_edit, "SILENT is off");
        app.mpl_silent();
        app.mpl_silent_edit();
        click(&mut app, &ctx, lane(1, 12.1));
        assert!((app.perf.mpl.cur.silent_end.unwrap() - 12.0).abs() < 1e-6);
        assert_eq!(app.perf.mpl.cur.inn, Some((1, 20.0)), "the point stays");
        click(&mut app, &ctx, lane(1, 60.0));
        assert_eq!(app.perf.mpl.cur.silent_end, Some(20.0), "up to the point");
        click(&mut app, &ctx, lane(1, 12.1));
        let (o, i) = (app.perf.decks[0].c(), app.perf.decks[1].c());
        app.mpl_link();
        assert!(app.perf.mpl.cur.linked && !app.perf.mpl.cur.silent_edit);
        assert!(!i.p.sync_enabled.get_bool(), "SYNC is the user's");
        o.play.publish(1.0);
        o.playposition.publish(5.0 / LEN);
        app.mpl_tick(&ctx);
        assert!(app.perf.mpl.cur.started && app.perf.mpl.cur.muted == Some(1));
        i.play.publish(1.0);
        i.playposition.publish(11.0 / LEN);
        app.mpl_tick(&ctx);
        assert!(app.perf.mpl.cur.muted.is_some());
        i.playposition.publish(12.5 / LEN);
        app.mpl_tick(&ctx);
        assert!(app.perf.mpl.cur.muted.is_none() && app.perf.mpl.cur.linked, "heard, still on its way to the point");
        i.playposition.publish(20.5 / LEN);
        app.mpl_tick(&ctx);
        assert!(!app.perf.mpl.cur.linked);
        done(app);
    }

    /// Decks 1 → 2 and 2 → 3 linked: 1 at 20 s meets 2 at 10 s, 2 at 30 s meets 3 at 5 s.
    fn chain(app: &mut App) {
        for (inn, i, t) in [(false, 0, 20.0), (true, 1, 10.0), (false, 1, 30.0), (true, 2, 5.0)] {
            app.perf.mpl.mode_in = inn;
            assert!(app.mpl_set(i, t), "{}", app.status);
            if inn {
                app.mpl_link();
                assert!(app.perf.mpl.cur.linked, "{}", app.status);
            }
        }
    }

    #[test]
    fn one_link_leads_into_the_next() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app_with(dir.path(), false, 3);
        chain(&mut app);
        assert_eq!(app.perf.mpl.rest.len(), 1);
        assert_eq!((0..4).map(|i| app.mpl_lit(i)[0]).collect::<Vec<_>>(), [false, true, true, false]);
        // Both are named and lined up: deck 2 starts 10 s after deck 1, deck 3 35 s after it.
        let out = frame(&mut app, &ctx, vec![]);
        assert!(shows(&out, "]A") && shows(&out, "A[") && shows(&out, "]B"));
        let order = [1, 2, 3];
        assert!((app.mpl_lane_start(1, &order) + 10.0).abs() < 1e-6 && (app.mpl_lane_start(2, &order) + 35.0).abs() < 1e-6);
        // The second mix is 20 s after the first, 20 s away.
        assert!((app.mpl_left(&app.perf.mpl.cur).unwrap() - 40.0).abs() < 1e-6);
        let c: Vec<_> = app.perf.decks[..3].iter().map(|d| d.c()).collect();
        let at = |k: usize, t: f64| c[k].playposition.publish(t / LEN);
        c[0].play.publish(1.0);
        at(0, 15.0);
        app.mpl_tick(&ctx);
        assert!(c[1].play.get_bool() && !c[2].play.get_bool(), "only the first is due");
        assert!((c[1].playposition.get() * LEN - 5.0).abs() < 0.1);
        c[1].play.publish(1.0);
        at(1, 10.5);
        app.mpl_tick(&ctx);
        assert!(app.perf.mpl.rest.is_empty() && app.perf.mpl.cur.linked, "the first is done");
        at(1, 24.0);
        app.mpl_tick(&ctx);
        assert!(!c[2].play.get_bool());
        at(1, 26.0);
        app.mpl_tick(&ctx);
        assert!(c[2].play.get_bool(), "4 s before the point, 1 s into the track");
        c[2].play.publish(1.0);
        at(2, 5.5);
        app.mpl_tick(&ctx);
        assert!(!app.perf.mpl.cur.linked && app.perf.mpl.cur.out.is_none(), "free for the next points");
        done(app);
    }

    #[test]
    fn a_chain_is_kept_in_order_and_taken_apart() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = app_with(dir.path(), false, 3);
        chain(&mut app);
        // The first link's MIX OUT deck: the toolbar goes to it instead of a new point.
        app.perf.mpl.mode_in = false;
        assert!(!app.mpl_set(0, 50.0) && app.perf.mpl.cur.out == Some((0, 20.0)));
        app.perf.mpl.mode_in = true;
        assert!(!app.mpl_set(0, 50.0) && app.status.contains("with a MIX POINT (MIX OUT)"), "{}", app.status);
        assert_eq!(app.perf.mpl.rest.len(), 1);
        // Off with the first, and what goes on from its deck goes too; its own points stay.
        app.mpl_link();
        assert!(app.perf.mpl.rest.is_empty() && !app.perf.mpl.cur.linked && app.perf.mpl.cur.inn == Some((1, 10.0)));
        // A deck leaves after it has come in.
        app.mpl_link();
        app.perf.mpl.mode_in = false;
        assert!(!app.mpl_set(1, 8.0) && app.status.contains("after MIX POINT (MIX IN)"), "{}", app.status);
        assert!(app.mpl_set(1, 30.0));
        // The other link's mark clears that one while new points are being set.
        app.mpl_clear_on(true, 1);
        assert!(app.perf.mpl.rest.is_empty() && app.perf.mpl.cur.out == Some((1, 30.0)));
        app.mpl_clear(false);
        // A controller's button switches its own deck's link.
        app.prefs.perf_show_mpl = true;
        app.prefs.settings.mpl.enable = true;
        chain(&mut app);
        app.mpl_control(3, "link");
        assert_eq!([1, 2].map(|i| app.mpl_lit(i)[0]), [true, false]);
        app.mpl_control(2, "link");
        assert!(!app.mpl_lit(1)[0]);
        // Another track on a deck of the chain: nothing stays waiting for it.
        app.mpl_clear(true);
        app.mpl_clear(false);
        chain(&mut app);
        app.perf.decks[1].track = None;
        app.mpl_tick(&egui::Context::default());
        assert!(!app.perf.mpl.pairs().any(|p| p.linked));
        done(app);
    }

    #[test]
    fn a_varying_tempo_takes_bpm_sync_when_set_so() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = app(dir.path(), true);
        app.perf.mpl.cur.out = Some((0, 20.0));
        app.perf.mpl.cur.inn = Some((1, 20.0));
        app.perf.decks[1].c().p.sync_enabled.publish(1.0);
        app.mpl_link();
        assert!(app.perf.mpl.cur.linked && !app.prefs.settings.controller.bpm_sync, "off at first");
        app.mpl_link();
        app.prefs.settings.mpl.bpm_sync = true;
        app.mpl_link();
        assert!(app.prefs.settings.controller.bpm_sync);
        done(app);
    }

    #[test]
    fn the_wheel_zooms_up_to_the_whole_tracks_and_the_settings_show() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = app(dir.path(), false);
        assert!(shows(&frame(&mut app, &ctx, vec![]), "00:14"));
        app.mpl_zoom(50.0, LEN);
        assert_eq!(app.prefs.perf_mpl_zoom, 2);
        // The middle, 42 s, stays: 18 to 66 s, a label every 8.
        assert!(shows(&frame(&mut app, &ctx, vec![]), "00:24"));
        // 200 s: 240 s across is the last step, without the limit half an hour.
        (0..9).for_each(|_| app.mpl_zoom(-50.0, LEN));
        assert_eq!(app.prefs.perf_mpl_zoom, 5);
        app.prefs.settings.mpl.zoom_limit = false;
        (0..9).for_each(|_| app.mpl_zoom(-50.0, LEN));
        assert_eq!(app.prefs.perf_mpl_zoom, 9);
        app.prefs.perf_mpl_zoom = 3;
        app.prefs.settings.mpl.time = false;
        assert!(!shows(&frame(&mut app, &ctx, vec![]), "00:14"));
        let bars = |app: &mut App| frame(app, &ctx, vec![]).shapes.len();
        let with = bars(&mut app);
        app.prefs.settings.mpl.grid = false;
        assert!(bars(&mut app) + 50 < with, "the grid is still there");
        // Switched off, the function takes its panel and its points along.
        app.prefs.perf_show_mpl = true;
        app.perf.mpl.cur.out = Some((0, 20.0));
        app.prefs.settings.mpl.enable = false;
        app.mpl_tick(&ctx);
        assert!(!app.mpl_shown() && app.perf.mpl.cur.out.is_none());
        done(app);
    }

    #[test]
    fn the_default_point_is_taken_over() {
        let mut app = App::test_app();
        app.prefs.settings.mpl.default_in = true;
        app.mpl_tick(&egui::Context::default());
        assert!(app.perf.mpl.mode_in);
    }
}
