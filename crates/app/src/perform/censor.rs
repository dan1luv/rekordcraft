//! ACTIVE CENSOR, as rekordbox's: sections of a track (IN to OUT) where, while it is on, the
//! chosen effect replaces the sound; the track goes on where it would have been after.
//!
//! The sections, the effect and ON are kept with the track ([`TrackCensor`]). TRANS and V.BRAKE
//! have a beat of their own in every section. With the deck inside a section IN and OUT move
//! that end of it: the first press goes there, the end then follows the deck, and the next
//! press leaves it.

use super::padfx;
use crate::App;
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke};
use serde::{Deserialize, Serialize};

/// TRANS's and V.BRAKE's places among [`padfx::CENSOR`].
const TRANS: usize = 1;
const BRAKE: usize = 3;
/// Their beats; rekordbox's V.BRAKE goes on to 32, the engine's to 16.
const TRANS_BEATS: [f64; 2] = [1.0 / 8.0, 1.0 / 4.0];
const BRAKE_BEATS: [f64; 10] = [1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0, 1.0 / 2.0, 3.0 / 4.0, 1.0, 2.0, 4.0, 8.0, 16.0];
/// The shortest section, in seconds.
const SHORTEST: f64 = 0.01;

/// From IN to OUT, in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub start: f64,
    pub end: f64,
    pub trans: f64,
    pub brake: f64,
}

impl Section {
    pub fn new(start: f64, end: f64) -> Self {
        Section { start, end, trans: 0.25, brake: 0.75 }
    }

    fn has(&self, t: f64) -> bool {
        t >= self.start && t < self.end
    }

    fn beat(&self, fx: usize) -> Option<f64> {
        match fx {
            TRANS => Some(self.trans),
            BRAKE => Some(self.brake),
            _ => None,
        }
    }
}

/// What is kept with a track.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackCensor {
    /// In the track's order; they do not overlap.
    pub sections: Vec<Section>,
    /// Which of the four effects.
    #[serde(default)]
    pub fx: usize,
    #[serde(default)]
    pub on: bool,
}

/// The end of a section being moved, and the one that stays.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Adjust {
    In { end: f64 },
    Out { start: f64 },
}

/// A deck's ACTIVE CENSOR between frames.
#[derive(Clone, Copy, Default)]
pub(super) struct Censor {
    /// The track the rest is for.
    track: Option<u32>,
    pub fx: usize,
    pub on: bool,
    /// IN set, OUT not yet.
    pub pending: Option<f64>,
    adjust: Option<Adjust>,
    /// While applied: the section's IN, the pad (its beat) and when it ends on the UI's clock.
    playing: Option<(f64, padfx::Pad, f64)>,
    /// A jump that waits for REV ROLL to end: its end takes the deck to where the track is.
    go: Option<f64>,
}

impl Censor {
    pub fn adjusting_in(&self) -> bool {
        matches!(self.adjust, Some(Adjust::In { .. }))
    }

    pub fn adjusting_out(&self) -> bool {
        matches!(self.adjust, Some(Adjust::Out { .. }))
    }

    /// The sections and their markers over the enlarged waveform: grey, yellow while on.
    pub fn marks(&self, sections: &[Section], p: &egui::Painter, area: Rect, x_of: &dyn Fn(f64) -> f32) {
        let (band, mark) = if self.on { (Color32::from_rgba_unmultiplied(0xe0, 0xb0, 0x00, 0x70), YELLOW) } else { (Color32::from_rgba_unmultiplied(0xc0, 0xc0, 0xc0, 0x48), GREY) };
        let h = area.height() * 0.13;
        for s in sections {
            let r = Rect::from_min_max(Pos2::new(x_of(s.start), area.top() + h), Pos2::new(x_of(s.end), area.bottom() - h));
            if r.right() >= area.left() && r.left() <= area.right() {
                p.rect_filled(r, 0.0, band);
            }
        }
        for t in sections.iter().map(|s| s.start).chain(self.pending) {
            shield(p, Pos2::new(x_of(t), area.top() + 5.0), 4.5, mark);
        }
    }
}

impl App {
    fn censor_sections(&self, i: usize) -> &[Section] {
        self.perf.decks[i].track.and_then(|t| self.prefs.perf_censor.get(&t)).map_or(&[], |c| &c.sections)
    }

    /// The section deck `i` is in; under REV ROLL, which moves the deck back, the one playing.
    pub(super) fn censor_section(&self, i: usize) -> Option<Section> {
        let d = &self.perf.decks[i];
        let pos = d.player.position_s();
        let list = self.censor_sections(i);
        let playing = d.censor.playing.and_then(|(a, ..)| list.iter().find(|s| s.start == a));
        playing.or_else(|| list.iter().find(|s| s.has(pos))).copied()
    }

    /// The beat on effect `k`'s pad: the section's, or the one a new section gets.
    pub(super) fn censor_beat(&self, i: usize, k: usize) -> Option<f64> {
        self.censor_section(i).unwrap_or(Section::new(0.0, 0.0)).beat(k)
    }

    /// Keep the deck's effect and ON with its track, once it has sections.
    fn keep_censor(&mut self, i: usize) {
        let d = &self.perf.decks[i];
        if let Some(t) = d.track.and_then(|t| self.prefs.perf_censor.get_mut(&t)) {
            (t.fx, t.on) = (d.censor.fx, d.censor.on);
            self.save_prefs();
        }
    }

    /// Once a frame, whatever the pads show, `now` on the UI's clock.
    pub(super) fn censor_tick(&mut self, i: usize, now: f64) {
        let d = &self.perf.decks[i];
        if d.censor.track != d.track {
            // Another track: off, unless it has sections and was left on.
            if d.censor.playing.is_some() {
                self.censor_stop(i);
            }
            if self.perf.decks[i].censor.adjust.is_some() {
                self.save_prefs();
            }
            let d = &mut self.perf.decks[i];
            let kept = d.track.and_then(|t| self.prefs.perf_censor.get(&t));
            d.censor = Censor {
                track: d.track,
                fx: kept.map_or(d.censor.fx, |c| c.fx.min(padfx::CENSOR.len() - 1)),
                on: kept.is_some_and(|c| c.on),
                ..Default::default()
            };
        }
        if self.perf.decks[i].censor.go.is_some() && !c_reversed(&self.perf.decks[i]) {
            let d = &mut self.perf.decks[i];
            if let Some(t) = d.censor.go.take() {
                d.player.seek(t);
            }
        }
        self.censor_follow(i);
        let d = &self.perf.decks[i];
        let (cs, c, pos) = (d.censor, d.c(), d.player.position_s());
        // Not while an end is being moved: it is found by ear.
        let runs = cs.on && cs.adjust.is_none() && d.player.is_ready() && d.player.is_playing();
        if let Some((start, pad, until)) = cs.playing {
            let section = self.censor_sections(i).iter().find(|s| s.start == start).copied();
            // REV ROLL takes the deck back while the track goes on: the clock says when it is
            // over. The others end with the section, loops and tempo changes included.
            let rev = matches!(pad.act, padfx::Act::Reverse);
            let inside = section.is_some_and(|s| if rev { now < until } else { s.has(pos) && !c.reverse.get_bool() });
            if runs && inside {
                return;
            }
            self.censor_stop(i);
        }
        let d = &self.perf.decks[i];
        if !runs || c_reversed(d) {
            return;
        }
        let Some(s) = self.censor_sections(i).iter().find(|s| s.has(pos)).copied() else { return };
        let c = d.c();
        let speed = c.rate_ratio.get().clamp(0.1, 4.0);
        let pad = padfx::Pad { beat: s.beat(cs.fx), ..padfx::CENSOR[cs.fx] };
        padfx::set(i, c, &pad, true);
        self.perf.decks[i].censor.playing = Some((s.start, pad, now + (s.end - pos) / speed));
    }

    /// The effect off, if it is on.
    pub(super) fn censor_stop(&mut self, i: usize) {
        let d = &mut self.perf.decks[i];
        if let Some((_, pad, _)) = d.censor.playing.take() {
            padfx::set(i, d.player.controls(), &pad, false);
        }
    }

    /// The effect off and the deck to `t`.
    fn censor_go(&mut self, i: usize, t: f64) {
        let rolling = matches!(self.perf.decks[i].censor.playing, Some((_, p, _)) if matches!(p.act, padfx::Act::Reverse));
        self.censor_stop(i);
        let d = &mut self.perf.decks[i];
        if rolling {
            d.censor.go = Some(t);
        } else {
            d.player.seek(t);
        }
    }

    /// The end being moved goes where the deck is, short of the other end and its neighbours.
    fn censor_follow(&mut self, i: usize) {
        let d = &self.perf.decks[i];
        let (Some(adjust), Some(id), None) = (d.censor.adjust, d.track, d.censor.go) else { return };
        let pos = d.player.position_s();
        let Some(list) = self.prefs.perf_censor.get_mut(&id).map(|c| &mut c.sections) else { return };
        let at = list.iter().position(|s| match adjust {
            Adjust::In { end } => s.end == end,
            Adjust::Out { start } => s.start == start,
        });
        let Some(k) = at else {
            self.perf.decks[i].censor.adjust = None;
            return;
        };
        match adjust {
            Adjust::In { end } => {
                if pos >= if k > 0 { list[k - 1].end } else { 0.0 } && pos <= end - SHORTEST {
                    list[k].start = pos;
                }
            }
            Adjust::Out { start } => {
                if pos >= start + SHORTEST && list.get(k + 1).is_none_or(|n| pos <= n.start) {
                    list[k].end = pos;
                }
            }
        }
    }

    /// Pad `k` of deck `i`: the four effects, then IN, OUT, CLEAR, ON/OFF.
    pub(super) fn censor_pad(&mut self, i: usize, k: usize) {
        let d = &self.perf.decks[i];
        let Some(id) = d.track else { return };
        let cs = d.censor;
        match k {
            0..4 => {
                if cs.fx != k {
                    // In a section the next frame starts the new one.
                    self.censor_stop(i);
                    self.perf.decks[i].censor.fx = k;
                    self.keep_censor(i);
                }
            }
            4 | 5 => {
                // The end moved until now stays where the deck is.
                self.censor_follow(i);
                self.perf.decks[i].censor.adjust = None;
                let same = if k == 4 { cs.adjusting_in() } else { cs.adjusting_out() };
                if cs.adjust.is_some() {
                    self.save_prefs();
                }
                if same {
                    return;
                }
                // The section whose other end was just moved, or the one the deck is in.
                let section = match cs.adjust {
                    Some(Adjust::In { end }) => self.censor_sections(i).iter().find(|s| s.end == end).copied(),
                    Some(Adjust::Out { start }) => self.censor_sections(i).iter().find(|s| s.start == start).copied(),
                    None => self.censor_section(i),
                };
                if let Some(s) = section {
                    let (adjust, to) = if k == 4 { (Adjust::In { end: s.end }, s.start) } else { (Adjust::Out { start: s.start }, s.end) };
                    let c = &mut self.perf.decks[i].censor;
                    c.pending = None;
                    c.adjust = Some(adjust);
                    self.censor_go(i, to);
                    return;
                }
                let at = self.censor_here(i, id);
                if k == 4 {
                    self.perf.decks[i].censor.pending = Some(at.0);
                    return;
                }
                let Some(start) = cs.pending else { return };
                // On IN's own beat with quantize: to the next one.
                let end = if at.0 > start { at.0 } else { at.1 };
                let list = self.censor_sections(i);
                if self.perf.decks[i].player.position_s() <= start || end < start + SHORTEST || list.iter().any(|s| start < s.end && end > s.start) {
                    return;
                }
                let sections = &mut self.prefs.perf_censor.entry(id).or_default().sections;
                sections.push(Section::new(start, end));
                sections.sort_by(|x, y| x.start.total_cmp(&y.start));
                self.perf.decks[i].censor.pending = None;
                self.keep_censor(i);
            }
            6 => {
                // The section the deck is in.
                let (None, Some(s)) = (cs.adjust, self.censor_section(i)) else { return };
                self.censor_stop(i);
                if let Some(c) = self.prefs.perf_censor.get_mut(&id) {
                    c.sections.retain(|x| x.start != s.start);
                    if c.sections.is_empty() {
                        self.prefs.perf_censor.remove(&id);
                    }
                }
                self.save_prefs();
            }
            _ => {
                self.perf.decks[i].censor.on = !cs.on;
                self.keep_censor(i);
            }
        }
    }

    /// Where deck `i` is, on the beat with quantize, and the beat after.
    fn censor_here(&mut self, i: usize, id: u32) -> (f64, f64) {
        let d = &self.perf.decks[i];
        let pos = d.player.position_s();
        if !d.c().quantize.get_bool() {
            return (pos, pos);
        }
        let Some(a) = self.analysis_for(id) else { return (pos, pos) };
        let at = a.snap_to_beat(pos * 1000.0);
        let next = a.beats.iter().map(|b| f64::from(b.time_ms)).find(|t| *t > at + 1.0).unwrap_or(at);
        (at / 1000.0, next / 1000.0)
    }

    /// The section's beat for TRANS or V.BRAKE a step shorter or longer.
    pub(super) fn censor_step(&mut self, i: usize, up: bool) {
        let (Some(s), Some(id)) = (self.censor_section(i), self.perf.decks[i].track) else { return };
        let fx = self.perf.decks[i].censor.fx;
        let list: &[f64] = match fx {
            TRANS => &TRANS_BEATS,
            BRAKE => &BRAKE_BEATS,
            _ => return,
        };
        let at = list.iter().position(|b| Some(*b) == s.beat(fx)).unwrap_or(0);
        let to = list[if up { (at + 1).min(list.len() - 1) } else { at.saturating_sub(1) }];
        let Some(x) = self.prefs.perf_censor.get_mut(&id).and_then(|c| c.sections.iter_mut().find(|x| x.start == s.start)) else { return };
        let beat = if fx == TRANS { &mut x.trans } else { &mut x.brake };
        if *beat != to {
            *beat = to;
            // Heard from the next frame on, if it plays.
            self.censor_stop(i);
            self.save_prefs();
        }
    }

    /// To the IN before or after the deck.
    pub(super) fn censor_jump(&mut self, i: usize, next: bool) {
        // REV ROLL has taken the deck back from its section.
        let pos = self.perf.decks[i].player.position_s().max(self.perf.decks[i].censor.playing.map_or(0.0, |p| p.0));
        let list = self.censor_sections(i);
        // While it plays the one just jumped to is behind already: half a second to go on back.
        let slack = if self.perf.decks[i].player.is_playing() { 0.5 } else { 1e-3 };
        let to = if next { list.iter().find(|s| s.start > pos + 1e-3) } else { list.iter().rev().find(|s| s.start < pos - slack) };
        if let Some(t) = to.map(|s| s.start) {
            self.censor_go(i, t);
        }
    }
}

fn c_reversed(d: &super::PerfDeck) -> bool {
    d.c().reverse.get_bool()
}

const GREY: Color32 = Color32::from_rgb(0xa8, 0xa8, 0xa8);
const YELLOW: Color32 = Color32::from_rgb(0xf0, 0xc0, 0x20);

/// The mark of ACTIVE CENSOR, `h` half its height: on the waveform and in the track list.
fn shield(p: &egui::Painter, at: Pos2, h: f32, color: Color32) {
    let w = h * 0.85;
    let pt = |x: f32, y: f32| Pos2::new(at.x + x * w, at.y + y * h);
    p.add(Shape::convex_polygon(vec![pt(-1.0, -1.0), pt(1.0, -1.0), pt(1.0, 0.25), pt(0.0, 1.0), pt(-1.0, 0.25)], color, Stroke::new(1.0, Color32::from_black_alpha(160))));
}

/// The mark in the track list's status column.
pub fn list_mark(p: &egui::Painter, at: Pos2, on: bool) {
    shield(p, at, 4.0, if on { YELLOW } else { GREY });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::ENGINE_TEST;
    use crate::perform::e;
    use rekordcraft_engine::fx;

    /// Deck 1 with ten silent seconds, no grid.
    fn app(dir: &std::path::Path) -> App {
        let path = crate::audio::write_wav(dir, "a.wav", 8000, &vec![0.0; 8000 * 20]).unwrap();
        let mut app = App::test_app();
        let d = &mut app.perf.decks[0];
        d.track = Some(7);
        d.player.load(7, path, egui::Context::default());
        while d.player.is_loading() {
            assert_eq!(d.player.poll(), None);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for c in [&d.c().play, &d.c().quantize, &d.c().reverse] {
            c.publish(0.0);
        }
        d.c().rate_ratio.publish(1.0);
        app.censor_tick(0, 0.0);
        app
    }

    fn at(app: &mut App, t: f64) {
        app.perf.decks[0].player.seek(t);
    }

    fn ends(app: &App) -> Vec<(f64, f64)> {
        app.censor_sections(0).iter().map(|s| ((s.start * 10.0).round() / 10.0, (s.end * 10.0).round() / 10.0)).collect()
    }

    #[test]
    fn sections_are_set_moved_and_cleared() {
        let _guard = ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        // The third would run over the first, the last goes backwards: neither is kept.
        for (a, b) in [(4.0, 6.0), (1.0, 2.0), (3.0, 7.0), (8.0, 7.5)] {
            at(&mut app, a);
            app.censor_pad(0, 4);
            at(&mut app, b);
            app.censor_pad(0, 5);
        }
        assert_eq!(ends(&app), [(1.0, 2.0), (4.0, 6.0)]);
        app.perf.decks[0].censor.pending = None;
        // IN ADJ: to the IN, which follows the deck but not into the section before.
        at(&mut app, 5.0);
        app.censor_pad(0, 4);
        assert!((app.perf.decks[0].player.position_s() - 4.0).abs() < 0.05);
        for t in [3.0, 1.5] {
            at(&mut app, t);
            app.censor_tick(0, 0.0);
        }
        assert_eq!(ends(&app), [(1.0, 2.0), (3.0, 6.0)]);
        // OUT ADJ right after: the other end of the same section.
        app.censor_pad(0, 5);
        at(&mut app, 7.0);
        app.censor_pad(0, 5);
        assert_eq!(ends(&app), [(1.0, 2.0), (3.0, 7.0)]);
        at(&mut app, 8.0);
        app.censor_tick(0, 0.0);
        assert_eq!(ends(&app), [(1.0, 2.0), (3.0, 7.0)], "left there");
        // CLEAR takes the section the deck is in and no other.
        app.censor_pad(0, 6);
        assert_eq!(ends(&app).len(), 2);
        app.censor_jump(0, false);
        app.censor_pad(0, 6);
        assert_eq!(ends(&app), [(1.0, 2.0)]);
        app.perf.decks[0].player.unload();
    }

    #[test]
    fn quantize_puts_the_ends_on_the_beat() {
        use rekordcraft_core::analysis::{Analysis, GridSection};
        use rekordcraft_core::library::{Library, Track};
        let _guard = ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.lib = Library::open(&dir.path().join("lib")).unwrap();
        let id = app.lib.add_track(Track { path: dir.path().join("a.wav"), bpm: 120.0, duration_s: 10.0, analyzed: true, ..Default::default() });
        let mut a = Analysis { bpm: 120.0, duration_s: 10.0, ..Default::default() };
        a.set_sections(&[GridSection { start_ms: 0.0, bpm: 120.0, number: 1 }]);
        app.lib.store_analysis(id, &a).unwrap();
        app.perf.decks[0].track = Some(id);
        app.censor_tick(0, 0.0);
        app.perf.decks[0].c().quantize.publish(1.0);
        // From 1.1 to 2.4, then both on one beat: that one is a beat long.
        for (a, b) in [(1.1, 2.4), (4.05, 4.2)] {
            at(&mut app, a);
            app.censor_pad(0, 4);
            at(&mut app, b);
            app.censor_pad(0, 5);
        }
        assert_eq!(ends(&app), [(1.0, 2.5), (4.0, 4.5)]);
        app.perf.decks[0].c().quantize.publish(0.0);
        app.perf.decks[0].player.unload();
    }

    #[test]
    fn each_section_has_its_beat_and_the_effect_ends_with_it() {
        let _guard = ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.prefs.perf_censor.insert(7, TrackCensor { sections: vec![Section::new(1.0, 2.0), Section::new(4.0, 6.0)], fx: TRANS, on: false });
        // The beat: per section, within the list, and none outside.
        at(&mut app, 3.0);
        app.perf.decks[0].censor.fx = TRANS;
        app.censor_step(0, false);
        at(&mut app, 4.5);
        for up in [false, false, true, true, false] {
            app.censor_step(0, up);
        }
        app.perf.decks[0].censor.fx = BRAKE;
        for _ in 0..20 {
            app.censor_step(0, true);
        }
        let list = app.censor_sections(0).to_vec();
        assert_eq!((list[0].trans, list[0].brake, list[1].trans, list[1].brake), (0.25, 0.75, 0.125, 16.0));
        // On: from IN to OUT, with that beat.
        let slot = &e().fx.units[fx::UNITS].slots[0];
        app.censor_pad(0, TRANS);
        app.censor_pad(0, 7);
        assert_eq!((app.prefs.perf_censor[&7].on, app.prefs.perf_censor[&7].fx), (true, TRANS), "kept with the track");
        app.perf.decks[0].player.set_playing(true);
        app.censor_tick(0, 0.0);
        assert!(slot.enabled.get_bool());
        let k = fx::effect(slot.loaded_effect.get()).and_then(|m| m.beat_param()).unwrap();
        assert_eq!(fx::BEATS[(slot.params[k].get() * (fx::BEATS.len() - 1) as f64).round() as usize], 0.125);
        // Not while an end is moved.
        app.censor_pad(0, 5);
        app.censor_tick(0, 0.0);
        assert!(!slot.enabled.get_bool());
        app.censor_pad(0, 5);
        at(&mut app, 4.5);
        app.censor_tick(0, 0.0);
        assert!(slot.enabled.get_bool());
        at(&mut app, 7.0);
        app.censor_tick(0, 0.0);
        assert!(!slot.enabled.get_bool(), "past OUT");
        // Not in reverse.
        e().set(&app.perf.decks[0].c().reverse, 1.0);
        at(&mut app, 5.0);
        app.censor_tick(0, 0.0);
        assert!(!slot.enabled.get_bool());
        e().set(&app.perf.decks[0].c().reverse, 0.0);
        // REV ROLL goes by the clock; the deck runs back out of the section meanwhile.
        app.censor_pad(0, 0);
        at(&mut app, 4.1);
        app.censor_tick(0, 100.0);
        let roll = app.perf.decks[0].c().p.reverseroll.clone();
        assert!(roll.get_bool());
        app.perf.decks[0].player.seek(3.5);
        app.censor_tick(0, 101.0);
        assert!(roll.get_bool());
        assert_eq!(app.censor_section(0).map(|s| s.start), Some(4.0));
        // The arrows count from that section, not from where the roll has taken the deck.
        app.perf.decks[0].player.set_playing(false);
        app.censor_jump(0, true);
        assert_eq!(app.perf.decks[0].censor.go, None, "none after it");
        app.perf.decks[0].player.set_playing(true);
        app.censor_tick(0, 102.5);
        assert!(!roll.get_bool());
        // A jump out of REV ROLL waits for its end, which moves the deck itself.
        app.censor_tick(0, 110.0);
        at(&mut app, 4.1);
        app.censor_tick(0, 110.0);
        assert!(roll.get_bool());
        app.perf.decks[0].c().reverse.publish(1.0);
        app.censor_pad(0, 4);
        app.censor_tick(0, 110.1);
        assert!(!roll.get_bool());
        assert_eq!(ends(&app)[1].0, 4.0, "not moved meanwhile");
        at(&mut app, 4.2);
        app.perf.decks[0].c().reverse.publish(0.0);
        app.censor_tick(0, 110.2);
        assert!((app.perf.decks[0].player.position_s() - 4.0).abs() < 0.05);
        app.censor_pad(0, 4);
        app.censor_stop(0);
        // Another track: off.
        app.perf.decks[0].track = Some(8);
        app.censor_tick(0, 103.0);
        assert!(!app.perf.decks[0].censor.on);
        app.perf.decks[0].track = Some(7);
        app.censor_tick(0, 103.0);
        assert!(app.perf.decks[0].censor.on, "as it was left");
        app.perf.decks[0].player.unload();
    }

    #[test]
    fn sections_of_the_older_version_are_taken_over() {
        let mut prefs: crate::Prefs = serde_json::from_str(r#"{"perf_censors":{"5":[[1.0,2.0],[1.5,3.0],[4.0,5.0]],"6":[]}}"#).unwrap_or_default();
        assert_eq!(prefs.perf_censors.len(), 2);
        prefs.move_censors();
        assert_eq!(prefs.perf_censor.len(), 1);
        assert_eq!(prefs.perf_censor[&5].sections, [Section::new(1.0, 2.0), Section::new(4.0, 5.0)]);
        let kept = serde_json::to_string(&prefs).unwrap();
        assert!(!kept.contains("perf_censors"));
        assert_eq!(serde_json::from_str::<crate::Prefs>(&kept).unwrap().perf_censor, prefs.perf_censor);
    }
}
