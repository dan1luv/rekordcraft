//! Automix (rekordbox's manual, p. 166): plays a list of its own on decks 1 and 2, one track
//! faded into the next with the crossfader. The window is a panel of the browser's right strip.
//!
//! The rules are rekordbox 7's: the fade starts where the last phrase does, or 30 s before the
//! end of a track without phrases. It takes 16 beats, or 8 when the genres differ, at the
//! outgoing track's tempo (at 120 BPM when the tempos are more than 8 % apart or something is
//! not known), never longer than the phrase or 24 s. The incoming track starts at its first
//! phrase, in sync when its tempo is within 8 %, and then goes back to its own tempo.

use super::e;
use crate::browser::Side;
use crate::{theme, App, DragNode, DragTracks};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use rekordcraft_core::analysis::Analysis;
use std::collections::{BTreeSet, HashSet};
#[cfg(not(test))]
use std::{sync::OnceLock, time::Instant};

/// How far apart two tempos can be to be mixed in sync.
const NEAR: f64 = 0.08;
const DEFAULT_BPM: f64 = 120.0;
const SAME_GENRE_BEATS: f64 = 16.0;
const OTHER_GENRE_BEATS: f64 = 8.0;
const MAX_FADE_S: f64 = 24.0;
/// Where the fade starts in a track without phrases, from its end.
const BEFORE_END_S: f64 = 30.0;
/// Going back to a track's own tempo: this many beats for each whole of difference, at most.
const RAMP_BEATS: f64 = 400.0;
const MAX_RAMP_S: f64 = 16.0;

const NAME: &str = "Untitled Automix playlist";
const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 26.0;

/// "Auto crossfade manual start".
#[derive(Clone, Copy, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ManualStart {
    #[default]
    Load,
    Play,
    Off,
}

/// The list and the "Automix settings".
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AutomixPrefs {
    pub tracks: Vec<u32>,
    pub repeat: bool,
    pub random: bool,
    pub remove_played: bool,
    pub double_click: bool,
    pub manual: ManualStart,
}

impl Default for AutomixPrefs {
    fn default() -> Self {
        AutomixPrefs { tracks: Vec::new(), repeat: true, random: false, remove_played: false, double_click: false, manual: ManualStart::Load }
    }
}

struct Fade {
    /// The crossfader's place at the start, and the decks' (seconds).
    from: f64,
    at: [f64; 2],
    start: f64,
    len: f64,
}

struct Ramp {
    /// The tempo slider's place at the start; it goes to 0.
    from: f64,
    start: f64,
    len: f64,
}

/// Automix at work.
struct Run {
    /// The deck (0 or 1) that plays, or is to play first.
    active: usize,
    /// The other deck is on air: Automix starts when it no longer is.
    waiting: bool,
    /// The playing deck has been started.
    started: bool,
    /// The other deck has the next track; `placed` once it stands at its first phrase.
    standby: bool,
    placed: bool,
    /// What the two decks hold, to notice tracks loaded or taken off by hand.
    tracks: [Option<u32>; 2],
    /// The place in the list of the track loaded last.
    at: usize,
    /// Tracks in a row that did not open.
    failed: usize,
    fade: Option<Fade>,
    /// Fade as soon as the track loaded by hand is read.
    fade_on_load: bool,
    ramp: Option<Ramp>,
    /// What Automix changes and puts back: the decks' crossfader sides and sync, and the curve.
    sides: [f64; 2],
    sync: [f64; 2],
    curve: f64,
}

enum Ask {
    Clear,
    Replace(Vec<u32>),
}

#[derive(Default)]
pub struct Automix {
    run: Option<Run>,
    played: HashSet<u32>,
    selection: BTreeSet<u32>,
    anchor: Option<u32>,
    settings: bool,
    ask: Option<Ask>,
}

impl Automix {
    pub(super) fn running(&self) -> bool {
        self.run.is_some()
    }
}

#[cfg(test)]
thread_local! {
    static CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Seconds of a clock that only goes forward; tests set theirs.
fn now() -> f64 {
    #[cfg(test)]
    return CLOCK.get();
    #[cfg(not(test))]
    {
        static T0: OnceLock<Instant> = OnceLock::new();
        T0.get_or_init(Instant::now).elapsed().as_secs_f64()
    }
}

fn near(a: f64, b: f64) -> bool {
    a > 0.0 && b > 0.0 && (a / b - 1.0).abs() <= NEAR + 1e-9
}

/// The first and the last phrase (seconds); the last one reaches to the end of the track. A track
/// that is one phrase from end to end has neither: it would fade out from its start.
fn phrases(a: &Analysis, dur: f64) -> Option<((f64, f64), (f64, f64))> {
    let spans: Vec<_> = a.phrases.as_ref()?.spans(a).map(|(_, s, e)| (s / 1000.0, e / 1000.0)).collect();
    let (first, last) = (spans.first()?, spans.last()?);
    (spans.len() > 1 && first.0 < first.1 && first.1 <= dur && last.0 < dur).then_some((*first, (last.0, dur)))
}

/// What the fade's length depends on.
struct MixSide {
    bpm: f64,
    genre: String,
    phrases: Option<((f64, f64), (f64, f64))>,
    dur: f64,
}

impl MixSide {
    /// Where the track fades out, at the latest from and to.
    fn outro(&self) -> (f64, f64) {
        self.phrases.map_or(((self.dur - BEFORE_END_S).max(0.0), self.dur), |p| p.1)
    }
}

/// How long the fade from `a` to `b` takes, in seconds.
fn fade_len(a: &MixSide, b: &MixSide) -> f64 {
    let known = a.bpm > 0.0 && b.bpm > 0.0 && !a.genre.is_empty() && !b.genre.is_empty() && a.phrases.is_some() && b.phrases.is_some();
    let bpm = if known && near(b.bpm, a.bpm) { a.bpm } else { DEFAULT_BPM };
    let beats = if known && a.genre != b.genre { OTHER_GENRE_BEATS } else { SAME_GENRE_BEATS };
    let (from, to) = a.outro();
    (beats * 60.0 / bpm).min(MAX_FADE_S).min(to - from).max(0.0)
}

/// A number below `n`, different from call to call.
fn random(n: usize) -> usize {
    use std::hash::{BuildHasher, Hasher};
    (std::collections::hash_map::RandomState::new().build_hasher().finish() % n.max(1) as u64) as usize
}

impl App {
    pub(crate) fn automix_on(&self) -> bool {
        self.perf.automix.run.is_some()
    }

    fn automix_playable(&self, id: u32) -> bool {
        self.lib.track(id).is_some() && !self.missing.contains(&id)
    }

    /// The track after `current` (or the first one), and its place; `None` after the last.
    fn automix_next(&mut self, current: Option<u32>, at: usize) -> Option<(usize, u32)> {
        let list = self.prefs.automix.tracks.clone();
        let (repeat, shuffle) = (self.prefs.automix.repeat, self.prefs.automix.random);
        let ok = |s: &Self, id: u32| s.automix_playable(id);
        if shuffle {
            let mut left: Vec<usize> = (0..list.len()).filter(|&k| Some(list[k]) != current && !self.perf.automix.played.contains(&list[k]) && ok(self, list[k])).collect();
            if left.is_empty() && repeat {
                self.perf.automix.played.clear();
                left = (0..list.len()).filter(|&k| ok(self, list[k])).collect();
                if left.len() > 1 {
                    left.retain(|&k| Some(list[k]) != current);
                }
            }
            return (!left.is_empty()).then(|| left[random(left.len())]).map(|k| (k, list[k]));
        }
        // A track that has left the list: the one now in its place is next.
        let from = match current {
            None => 0,
            Some(id) => list.iter().position(|x| *x == id).map_or(at.min(list.len()), |k| k + 1),
        };
        let wrapped = if repeat { 0..from } else { 0..0 };
        (from..list.len()).chain(wrapped).find(|&k| ok(self, list[k])).map(|k| (k, list[k]))
    }

    /// The deck plays and is heard.
    fn on_air(&self, i: usize) -> bool {
        let d = &self.perf.decks[i];
        let c = d.c();
        let x = e().master.crossfader.get();
        let cut = (c.orientation.get() == 0.0 && x >= 1.0) || (c.orientation.get() == 2.0 && x <= -1.0);
        d.player.is_ready() && d.player.is_playing() && c.volume.get() > 0.0 && !cut
    }

    fn automix_load(&mut self, run: &mut Run, i: usize, (at, id): (usize, u32)) {
        // Loading is not browsing: the keyboard stays where it is.
        let focus = self.list_focus;
        self.perf.decks[i].player.set_playing(false);
        self.perf_load(i as u8 + 1, id);
        self.list_focus = focus;
        run.tracks[i] = self.perf.decks[i].track;
        run.at = at;
        self.perf.automix.played.insert(id);
    }

    /// The next track on the deck that does not play; none after the last one.
    fn automix_standby(&mut self, run: &mut Run) {
        let next = self.automix_next(run.tracks[run.active], run.at);
        run.standby = next.is_some();
        run.placed = false;
        if let Some(next) = next {
            self.automix_load(run, 1 - run.active, next);
        }
    }

    pub(crate) fn automix_start(&mut self) {
        if self.automix_on() || !self.performance() {
            return;
        }
        if self.external_mixer() {
            self.status = "Automix can't start during External Mixer mode.".into();
            return;
        }
        self.perf.automix.played.clear();
        let Some(first) = self.automix_next(None, 0) else {
            self.status = "No playable files.".into();
            return;
        };
        let air = [self.on_air(0), self.on_air(1)];
        if air == [true; 2] {
            self.status = "Unable to start Automix when deck 1/2 are on-air and playing.".into();
            return;
        }
        if self.link_on() {
            self.perf.link.ask = Some(super::link::Ask::Automix);
            return;
        }
        let active = usize::from(air[0]);
        // The two do not go together, as in rekordbox.
        self.mpl_close();
        self.preview.set_playing(false);
        let c = [0, 1].map(|i| self.perf.decks[i].c());
        let mut run = Run {
            active,
            waiting: air[1 - active],
            started: false,
            standby: false,
            placed: false,
            tracks: [0, 1].map(|i| self.perf.decks[i].track),
            at: 0,
            failed: 0,
            fade: None,
            fade_on_load: false,
            ramp: None,
            sides: c.map(|c| c.orientation.get()),
            sync: c.map(|c| c.p.sync_enabled.get()),
            curve: e().master.xfader_curve.get(),
        };
        self.automix_load(&mut run, active, first);
        if run.waiting {
            self.status = format!("Automix starts when deck {} stops or is no longer heard.", 2 - active);
        } else {
            self.automix_go(&mut run);
        }
        self.perf.automix.run = Some(run);
    }

    /// Both decks are Automix's: the first track plays, the second one gets ready.
    fn automix_go(&mut self, run: &mut Run) {
        run.waiting = false;
        for (i, d) in self.perf.decks.iter().enumerate().take(2) {
            let c = d.c();
            e().set(&c.orientation, i as f64 * 2.0);
            e().set(&c.p.sync_enabled, 0.0);
        }
        e().set(&e().master.xfader_curve, 1.0);
        e().set(&e().master.crossfader, crossfader(run.active));
        self.automix_standby(run);
    }

    /// Automix ends; the track that is coming in, or else the playing one, plays on.
    pub(crate) fn automix_stop(&mut self) {
        let Some(mut run) = self.perf.automix.run.take() else { return };
        self.status = "Automix stopped.".into();
        if run.waiting {
            return;
        }
        if run.fade.take().is_some() {
            e().set(&e().master.crossfader, crossfader(1 - run.active));
            self.perf.decks[run.active].player.set_playing(false);
        }
        for i in 0..2 {
            let c = self.perf.decks[i].c();
            e().set(&c.orientation, run.sides[i]);
            e().set(&c.p.sync_enabled, run.sync[i]);
        }
        e().set(&e().master.xfader_curve, run.curve);
    }

    pub(crate) fn automix_toggle(&mut self) {
        if self.automix_on() {
            self.automix_stop();
        } else {
            self.prefs.side = Some(Side::Automix);
            self.automix_start();
        }
    }

    fn automix_side(&mut self, i: usize) -> MixSide {
        let id = self.perf.decks[i].track;
        let a = id.and_then(|id| self.analysis_for(id));
        let t = id.and_then(|id| self.lib.track(id));
        let dur = self.perf.decks[i].player.duration_s();
        MixSide { bpm: t.map_or(0.0, |t| f64::from(t.bpm)), genre: t.map(|t| t.genre.trim().to_lowercase()).unwrap_or_default(), phrases: a.and_then(|a| phrases(&a, dur)), dur }
    }

    /// Put a stopped deck at its first phrase, which is also its cue point.
    fn automix_place(&mut self, i: usize) {
        let start = self.automix_side(i).phrases.map(|p| p.0 .0);
        let d = &mut self.perf.decks[i];
        e().set(&d.c().p.sync_enabled, 0.0);
        e().set(&d.c().keylock, 1.0);
        e().set(&d.c().rate, 0.0);
        if let Some(t) = start {
            d.cue_point = t;
            d.player.seek(t);
        }
    }

    /// The fade out of the playing deck, and the fade in of the other: `(from, to)` in seconds
    /// of the deck's track, while the next track is ready.
    pub(super) fn automix_range(&mut self, i: usize) -> Option<(f64, f64)> {
        let run = self.perf.automix.run.as_ref()?;
        if i > 1 || run.waiting || !run.standby || !run.started || !self.perf.decks[1 - run.active].player.is_ready() {
            return None;
        }
        let active = run.active;
        if let Some(f) = &run.fade {
            let c = self.perf.decks[i].c();
            return Some((f.at[i], f.at[i] + f.len * c.rate_ratio.get()));
        }
        let (a, b) = (self.automix_side(active), self.automix_side(1 - active));
        let len = fade_len(&a, &b) * self.perf.decks[active].c().rate_ratio.get();
        let from = if i == active { a.outro().0 } else { b.phrases.map_or(self.perf.decks[i].cue_point, |p| p.0 .0) };
        Some((from, (from + len).min(self.perf.decks[i].player.duration_s())))
    }

    /// Start fading into the other deck. `by_hand`: it plays already, or it was loaded by hand.
    fn automix_fade(&mut self, run: &mut Run, now: f64, len: f64, by_hand: bool) {
        let (from, to) = (run.active, 1 - run.active);
        let (a, b) = (self.automix_side(from), self.automix_side(to));
        let c = [self.perf.decks[from].c(), self.perf.decks[to].c()];
        // In step with the outgoing track, at the tempo it has now.
        let synced = len > 0.0 && near(b.bpm, a.bpm * c[0].rate_ratio.get());
        if synced {
            e().set(&c[0].p.sync_leader, 1.0);
        }
        e().set(&c[1].p.sync_enabled, f64::from(u8::from(synced)));
        let d = &mut self.perf.decks[to];
        if !d.player.is_playing() {
            if let Some(((t, _), _)) = b.phrases.filter(|_| !by_hand) {
                d.player.seek(t);
            }
            d.player.set_playing(true);
        }
        run.ramp = None;
        let at = [0, 1].map(|i| self.perf.decks[i].player.position_s());
        run.fade = Some(Fade { from: e().master.crossfader.get(), at, start: now, len });
    }

    /// The other deck has taken over.
    fn automix_faded(&mut self, run: &mut Run, now: f64) {
        let old = run.active;
        run.fade = None;
        run.active = 1 - old;
        e().set(&e().master.crossfader, crossfader(run.active));
        self.perf.decks[old].player.set_playing(false);
        e().set(&self.perf.decks[old].c().p.sync_enabled, 0.0);
        let c = self.perf.decks[run.active].c();
        e().set(&c.p.sync_enabled, 0.0);
        let (rate, off) = (c.rate.get(), (c.rate_ratio.get() - 1.0).abs());
        if off > 1e-4 {
            let bpm = Some(c.bpm.get()).filter(|b| *b > 0.0).unwrap_or(DEFAULT_BPM);
            run.ramp = Some(Ramp { from: rate, start: now, len: (RAMP_BEATS * off * 60.0 / bpm).min(MAX_RAMP_S) });
        }
        if let Some(id) = run.tracks[old].filter(|id| self.prefs.automix.remove_played && Some(*id) != run.tracks[run.active]) {
            self.automix_remove(&[id]);
        }
        self.automix_standby(run);
    }

    /// Each time the decks are looked after, also with the window hidden.
    pub(super) fn automix_tick(&mut self) {
        self.automix_step(now());
    }

    fn automix_step(&mut self, now: f64) {
        let Some(mut run) = self.perf.automix.run.take() else { return };
        if self.automix_run(&mut run, now) {
            self.perf.automix.run = Some(run);
        } else {
            // Its clean-up needs what it was doing.
            self.perf.automix.run = Some(run);
            self.automix_stop();
        }
    }

    /// False when Automix is over.
    fn automix_run(&mut self, run: &mut Run, now: f64) -> bool {
        let other = 1 - run.active;
        for i in 0..2 {
            let track = self.perf.decks[i].track;
            let changed = track != run.tracks[i];
            // Taken off its deck.
            if track.is_none() && run.tracks[i].is_some() && (i == run.active || run.standby) {
                return false;
            }
            if !changed || run.waiting && i == other {
                run.tracks[i] = track;
                continue;
            }
            // Another track loaded by hand: it takes the place of the one there.
            run.tracks[i] = track;
            if run.fade.is_some() {
                return false;
            }
            if i == run.active {
                run.started = false;
                run.ramp = None;
            } else {
                run.standby = true;
                run.placed = false;
                run.fade_on_load = run.started && self.prefs.automix.manual == ManualStart::Load;
            }
        }
        // A file that does not open is passed over.
        for i in 0..2 {
            let p = &self.perf.decks[i].player;
            if p.is_ready() || p.is_loading() || !(i == run.active && !run.started || i == other && run.standby) {
                continue;
            }
            run.failed += 1;
            let next = if run.failed <= self.prefs.automix.tracks.len() { self.automix_next(run.tracks[i], run.at) } else { None };
            match next {
                Some(next) => self.automix_load(run, i, next),
                None if i == run.active => return false,
                None => run.standby = false,
            }
        }
        if run.waiting {
            if !self.on_air(other) {
                self.automix_go(run);
            }
            return true;
        }
        if !run.started {
            if !self.perf.decks[run.active].player.is_ready() {
                return true;
            }
            self.automix_place(run.active);
            self.perf.decks[run.active].player.set_playing(true);
            run.started = true;
            run.failed = 0;
            return true;
        }
        let ready = run.standby && self.perf.decks[other].player.is_ready();
        if ready && !run.placed && run.fade.is_none() {
            // Loaded by hand and started already: it plays from where it is.
            if !self.perf.decks[other].player.is_playing() {
                self.automix_place(other);
            }
            run.placed = true;
            run.failed = 0;
        }
        if let Some(r) = &run.ramp {
            let k = ((now - r.start) / r.len.max(1e-3)).clamp(0.0, 1.0);
            e().set(&self.perf.decks[run.active].c().rate, r.from * (1.0 - k));
            if k >= 1.0 {
                run.ramp = None;
            }
        }
        if let Some(f) = &run.fade {
            let k = if f.len > 0.0 { ((now - f.start) / f.len).clamp(0.0, 1.0) } else { 1.0 };
            e().set(&e().master.crossfader, f.from + (crossfader(other) - f.from) * k);
            if k >= 1.0 {
                self.automix_faded(run, now);
            }
            return true;
        }
        let d = &self.perf.decks[run.active];
        let ended = !d.player.is_playing() && d.c().end_of_track.get_bool();
        if !ready {
            // The last track is over; or the next one is still being read.
            return !ended || run.standby;
        }
        if ended {
            self.automix_fade(run, now, 0.0, false);
            return true;
        }
        let by_hand = self.prefs.automix.manual == ManualStart::Play && self.perf.decks[other].player.is_playing();
        let (pos, playing) = (d.player.position_s(), d.player.is_playing());
        let (a, b) = (self.automix_side(run.active), self.automix_side(other));
        if std::mem::take(&mut run.fade_on_load) || by_hand || (playing && pos >= a.outro().0) {
            // Not past the end of the outgoing track.
            let speed = self.perf.decks[run.active].c().rate_ratio.get().max(0.1);
            let len = fade_len(&a, &b).min((a.dur - pos).max(0.0) / speed);
            self.automix_fade(run, now, len, by_hand);
        }
        true
    }
}

/// The crossfader's end for deck 1 or 2 (0 or 1).
fn crossfader(i: usize) -> f64 {
    i as f64 * 2.0 - 1.0
}

// ---- the list and the window ----

impl App {
    fn automix_remove(&mut self, ids: &[u32]) {
        self.prefs.automix.tracks.retain(|t| !ids.contains(t));
        self.perf.automix.selection.retain(|t| !ids.contains(t));
        self.save_prefs();
    }

    /// Put tracks before `before`, or at the end; those already there move.
    pub(crate) fn automix_add(&mut self, ids: &[u32], before: Option<u32>) {
        let mut add: Vec<u32> = Vec::new();
        for id in ids {
            if self.lib.track(*id).is_some() && !add.contains(id) {
                add.push(*id);
            }
        }
        let list = &mut self.prefs.automix.tracks;
        let mut at = before.and_then(|b| list.iter().position(|x| *x == b)).unwrap_or(list.len());
        at -= list[..at].iter().filter(|x| add.contains(x)).count();
        list.retain(|x| !add.contains(x));
        list.splice(at..at, add);
        self.save_prefs();
    }

    fn automix_replace(&mut self, ids: &[u32]) {
        self.prefs.automix.tracks.clear();
        self.perf.automix.selection.clear();
        self.perf.automix.played.clear();
        self.automix_add(ids, None);
    }

    /// A playlist becomes the Automix playlist; one that is there is asked about first.
    pub(crate) fn automix_take_playlist(&mut self, id: u32) {
        // A folder gives the tracks of all its playlists.
        let ids: Vec<u32> = self.lib.playlists_under(id).into_iter().filter_map(|p| self.lib.playlists.iter().find(|x| x.id == p)).flat_map(|p| p.track_ids.clone()).collect();
        if ids.is_empty() {
            return;
        }
        self.prefs.side = Some(Side::Automix);
        if self.prefs.automix.tracks.is_empty() {
            self.automix_replace(&ids);
        } else {
            self.perf.automix.ask = Some(Ask::Replace(ids));
        }
    }

    fn automix_save(&mut self) {
        if self.protected() {
            return;
        }
        let id = self.lib.new_node(NAME, 0, false);
        let tracks = self.prefs.automix.tracks.clone();
        if let Some(p) = self.lib.playlist_mut(id) {
            p.track_ids = tracks;
        }
        self.save();
        self.status = format!("Saved as the playlist \"{NAME}\".");
        self.renaming = Some((id, NAME.into()));
        self.rename_needs_focus = true;
    }

    /// A double-click on a row: while Automix works, the track goes to the deck that waits.
    fn automix_double_click(&mut self, id: u32, alt: bool) {
        match &self.perf.automix.run {
            None => self.load_into_deck(id),
            Some(_) if !alt && !self.prefs.automix.double_click => {
                self.status = "Automix is on: double-click with Alt (Option) to load, or allow it in Automix settings.".into();
            }
            Some(run) if run.waiting || run.fade.is_some() => {}
            Some(run) => {
                let n = 2 - run.active as u8;
                self.perf_load(n, id);
            }
        }
    }

    pub(crate) fn automix_side_panel(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap();
        let p = ui.painter().clone();
        let head = Rect::from_min_size(full.min, Vec2::new(full.width(), HEAD_H));
        p.rect_filled(full, 0.0, Color32::BLACK);
        p.rect_filled(head, 0.0, theme::ROW_ODD);
        // Tracks taken out of the collection are gone from here too.
        let lib = &self.lib;
        self.prefs.automix.tracks.retain(|id| lib.track(*id).is_some());
        let list = self.prefs.automix.tracks.clone();
        let title = format!("Automix ({} Track{})", list.len(), if list.len() > 1 { "s" } else { "" });
        p.with_clip_rect(Rect::from_min_max(head.min, Pos2::new(head.right() - 150.0, head.bottom()))).text(head.left_center() + Vec2::new(10.0, 0.0), egui::Align2::LEFT_CENTER, title, theme::bold(12.5), theme::TEXT);
        for (k, tip) in ["Change Automix settings", "Save Automix playlist", "Clear Automix playlist", "Start or stop Automix"].into_iter().enumerate() {
            let c = Pos2::new(head.right() - 20.0 - 30.0 * k as f32 - if k == 3 { 10.0 } else { 0.0 }, head.center().y);
            let on = k == 0 || !list.is_empty() || self.automix_on();
            let r = ui.interact(Rect::from_center_size(c, Vec2::splat(26.0)), egui::Id::unique(("automix-head", k)), if on { Sense::click() } else { Sense::hover() });
            let col = if !on { theme::DIM.gamma_multiply(0.6) } else if r.hovered() { Color32::WHITE } else { theme::TEXT };
            head_icon(&p, c, k, if k == 3 && self.automix_on() { theme::ACCENT } else { col });
            if r.on_hover_text(tip).clicked() {
                match k {
                    0 => self.perf.automix.settings ^= true,
                    1 => self.automix_save(),
                    2 if self.protected() => {}
                    2 => self.perf.automix.ask = Some(Ask::Clear),
                    _ => self.automix_toggle(),
                }
            }
        }
        // rekordbox's columns: the marks, the number, the artwork, then these three share the rest.
        let x = |d: f32| full.left() + d;
        let right = full.right() - 12.0;
        let part = |k: f32| x(104.0) + (right - x(104.0)).max(0.0) * k;
        let cols = [(x(48.0), "#"), (x(76.0), ""), (part(0.0), "Track Title"), (part(0.45), "Artist"), (part(0.75), "Album")];
        let names = Rect::from_min_size(head.left_bottom(), Vec2::new(full.width(), 18.0));
        p.rect_filled(names, 0.0, Color32::from_gray(0x1c));
        for (x, name) in cols {
            p.text(Pos2::new(x, names.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(11.0), theme::DIM);
        }
        let area = Rect::from_min_max(names.left_bottom(), full.max);
        let drop = ui.interact(area, egui::Id::unique("automix-drop"), Sense::click());
        if drop.clicked() {
            self.perf.automix.selection.clear();
        }
        let mut before = None;
        let mut double = None;
        let mut remove = false;
        let mut load = None;
        let mut l = ui.new_child(egui::UiBuilder::new().max_rect(area));
        l.set_clip_rect(area);
        l.spacing_mut().item_spacing.y = 0.0;
        l.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(&mut l, ROW_H, list.len(), |ui, range| {
            for k in range {
                let id = list[k];
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover());
                let resp = ui.interact(r, egui::Id::unique(("automix-row", id)), Sense::click_and_drag());
                let cover = self.artwork_texture(ui.ctx(), id);
                let deck = (0..2).find(|&i| self.perf.decks[i].track == Some(id));
                let playable = self.automix_playable(id);
                let Some(t) = self.lib.track(id) else { continue };
                let p = ui.painter().with_clip_rect(r.intersect(area));
                let chosen = self.perf.automix.selection.contains(&id);
                let bg = if chosen { theme::ROW_SELECTED } else if resp.hovered() { Color32::from_gray(0x2a) } else if k % 2 == 0 { theme::ROW_EVEN } else { theme::ROW_ODD };
                p.rect_filled(r, 0.0, bg);
                let y = r.center().y;
                let color = if !playable { theme::DIM } else { theme::TEXT };
                if let Some(i) = deck {
                    let on = self.perf.decks[i].player.is_playing();
                    p.text(Pos2::new(x(8.0), y), egui::Align2::LEFT_CENTER, format!("▶{}", i + 1), theme::bold(11.0), if on { theme::ACCENT } else { theme::DIM });
                }
                if self.perf.automix.played.contains(&id) && self.automix_on() && deck.is_none() {
                    // Played: a tick.
                    p.add(egui::Shape::line([(-4.0, 0.0), (-1.0, 3.5), (5.0, -4.0)].map(|(a, b)| Pos2::new(x(34.0) + a, y + b)).to_vec(), Stroke::new(1.6, theme::DIM)));
                }
                let art = Rect::from_center_size(Pos2::new(x(88.0), y), Vec2::splat(ROW_H - 4.0));
                match cover {
                    Some(tex) => {
                        p.image(tex.id(), art, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    None => {
                        p.rect_filled(art, 0.0, Color32::from_gray(0x26));
                    }
                }
                let cells = [(k + 1).to_string(), String::new(), t.display_title(), t.artist.clone(), t.album.clone()];
                for (c, text) in cells.iter().enumerate() {
                    let end = cols.get(c + 1).map_or(right + 6.0, |n| n.0 - 6.0);
                    let cell = Rect::from_min_max(Pos2::new(cols[c].0, r.top()), Pos2::new(end, r.bottom()));
                    p.with_clip_rect(cell.intersect(p.clip_rect())).text(Pos2::new(cols[c].0, y), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(12.5), color);
                }
                // Dropped tracks go above the row they are let go on.
                if egui::DragAndDrop::has_payload_of_type::<DragTracks>(ui.ctx()) && ui.input(|i| i.pointer.interact_pos().is_some_and(|q| r.contains(q) && area.contains(q))) {
                    before = Some(id);
                    p.line_segment([r.left_top(), r.right_top()], Stroke::new(2.0, theme::ACCENT));
                }
                let held = crate::hold_menu::held(&resp);
                if resp.drag_started() && !held {
                    let ids = if chosen { list.iter().filter(|t| self.perf.automix.selection.contains(t)).copied().collect() } else { vec![id] };
                    resp.dnd_set_drag_payload(DragTracks(ids));
                }
                if resp.double_clicked() {
                    double = Some((id, ui.input(|i| i.modifiers.alt)));
                } else if resp.clicked() {
                    self.automix_select(id, &list, ui.input(|i| i.modifiers));
                } else if (resp.secondary_clicked() || held) && !chosen {
                    self.automix_select(id, &list, Default::default());
                }
                crate::hold_menu::track_menu(&resp, held, |ui| {
                    theme::rb_menu_style(ui);
                    for n in 1..=2u8 {
                        if ui.button(format!("Load to Deck {n}")).clicked() {
                            load = Some((n, id));
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Delete tracks from the playlist").clicked() {
                        remove = true;
                        ui.close();
                    }
                });
            }
        });
        if list.is_empty() {
            p.text(area.center(), egui::Align2::CENTER_CENTER, "Drag and drop the playlist from Tree View", egui::FontId::proportional(13.0), theme::DIM);
        }
        // What is let go anywhere in the window; the rows lie over `drop`, so by the pointer.
        let over = ui.input(|i| i.pointer.interact_pos().is_some_and(|q| full.contains(q)));
        let ctx = ui.ctx().clone();
        if over && (egui::DragAndDrop::has_payload_of_type::<DragTracks>(&ctx) || egui::DragAndDrop::has_payload_of_type::<DragNode>(&ctx)) {
            p.rect_stroke(full.shrink(1.0), 0.0, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(n) = egui::DragAndDrop::has_payload_of_type::<DragNode>(&ctx).then(|| egui::DragAndDrop::take_payload::<DragNode>(&ctx)).flatten() {
                    self.automix_take_playlist(n.0);
                } else if let Some(t) = egui::DragAndDrop::take_payload::<DragTracks>(&ctx) {
                    // Rows let go on one of themselves stay.
                    if before.is_none_or(|b| !t.0.contains(&b)) {
                        self.automix_add(&t.0, before);
                    }
                }
            }
        }
        if remove {
            let ids: Vec<u32> = self.perf.automix.selection.iter().copied().collect();
            self.automix_remove(&ids);
        }
        if let Some((n, id)) = load {
            self.perf_load(n, id);
        }
        if let Some((id, alt)) = double {
            self.automix_double_click(id, alt);
        }
    }

    fn automix_select(&mut self, id: u32, list: &[u32], m: egui::Modifiers) {
        let a = &mut self.perf.automix;
        let at = |id| list.iter().position(|x| *x == id);
        if let (true, Some(from), Some(to)) = (m.shift, a.anchor.and_then(at), at(id)) {
            a.selection = list[from.min(to)..=from.max(to)].iter().copied().collect();
            return;
        }
        if !m.command {
            a.selection.clear();
            a.selection.insert(id);
        } else if !a.selection.remove(&id) {
            a.selection.insert(id);
        }
        a.anchor = Some(id);
    }

    /// "Automix settings", and the questions before the list is cleared or replaced.
    pub(crate) fn automix_windows(&mut self, ctx: &egui::Context) {
        if self.perf.automix.settings {
            let mut open = true;
            let mut s = self.prefs.automix.clone();
            egui::Window::new("Automix settings").open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.checkbox(&mut s.repeat, "Repeat playback");
                ui.checkbox(&mut s.random, "Random playback");
                ui.checkbox(&mut s.remove_played, "Delete played tracks from the playlist.");
                ui.checkbox(&mut s.double_click, "Double click to load on deck (Automix playlist only)");
                ui.add_space(8.0);
                ui.label(RichText::new("Auto crossfade manual start").strong());
                ui.radio_value(&mut s.manual, ManualStart::Load, "Start auto crossfade when loading a track to a standby deck.");
                ui.radio_value(&mut s.manual, ManualStart::Play, "Start auto crossfade when starting a track on a standby deck.");
                ui.radio_value(&mut s.manual, ManualStart::Off, "Disable auto crossfade manual start");
            });
            if s != self.prefs.automix {
                self.prefs.automix = s;
                self.save_prefs();
            }
            self.perf.automix.settings = open;
        }
        let Some(ask) = &self.perf.automix.ask else { return };
        let text = match ask {
            Ask::Clear => "The current Automix playlist will be cleared.",
            Ask::Replace(_) => "The current Automix playlist will be overwritten.",
        };
        let mut answer = None;
        egui::Window::new("Automix").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(text);
            ui.label("Do you want to save the current Automix playlist as a playlist?");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (k, label) in ["Save", "Don't Save", "Cancel"].into_iter().enumerate() {
                    if ui.button(label).clicked() {
                        answer = Some(k);
                    }
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(2);
        }
        let Some(answer) = answer else { return };
        let ask = self.perf.automix.ask.take();
        if answer == 0 {
            // The list is not thrown away when it could not be saved.
            if self.protected() {
                return;
            }
            self.automix_save();
        }
        if answer < 2 {
            self.automix_replace(match &ask {
                Some(Ask::Replace(ids)) => ids,
                _ => &[],
            });
        }
    }
}

/// Where a track fades in or out, over its waveform.
pub(super) fn band(p: &egui::Painter, r: Rect) {
    if r.is_positive() {
        p.rect_filled(r, 0.0, theme::ACCENT.gamma_multiply(0.3));
    }
}

/// Two linked rings, for the strip.
pub(crate) fn rings(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    for x in [-0.62, 0.62] {
        p.circle_stroke(c + Vec2::new(x * r, 0.0), r, Stroke::new(1.5, col));
    }
}

fn head_icon(p: &egui::Painter, c: Pos2, k: usize, col: Color32) {
    let st = Stroke::new(1.4, col);
    let at = |x: f32, y: f32| c + Vec2::new(x, y);
    match k {
        0 => super::draw_gear(p, c, 6.5, col),
        1 => {
            // A disk.
            p.add(egui::Shape::closed_line(vec![at(-6.0, -6.0), at(4.0, -6.0), at(6.0, -4.0), at(6.0, 6.0), at(-6.0, 6.0)], st));
            p.rect_filled(Rect::from_min_max(at(-3.0, -6.0), at(2.5, -2.0)), 0.0, col);
            p.rect_stroke(Rect::from_min_max(at(-3.5, 1.0), at(3.5, 6.0)), 0.0, st, egui::StrokeKind::Inside);
        }
        2 => {
            // A list with a cross.
            for y in [-5.0, -1.0, 3.0] {
                p.line_segment([at(-7.0, y), at(if y < 0.0 { 5.0 } else { -1.0 }, y)], st);
            }
            p.line_segment([at(1.5, 1.5), at(7.0, 7.0)], st);
            p.line_segment([at(7.0, 1.5), at(1.5, 7.0)], st);
        }
        _ => {
            // An arrow from one ring into the next.
            p.circle_stroke(c, 10.5, st);
            p.circle_stroke(at(-3.0, 0.0), 3.0, st);
            p.line_segment([at(0.0, 0.0), at(7.0, 0.0)], st);
            p.add(egui::Shape::line(vec![at(4.0, -3.0), at(7.0, 0.0), at(4.0, 3.0)], st));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::analysis::GridSection;
    use rekordcraft_core::library::{Library, Track};
    use rekordcraft_core::phrase::{Kind, Mood, Phrase, Phrases};
    use std::path::Path;

    const RATE: u32 = 8_000;
    const LEN: f64 = 60.0;

    /// Three silent minute-long tracks of one genre at 120, 126 and 160 BPM. The first two have
    /// phrases: the first one from beat 4 (2 s at 120), the last one from beat 80.
    fn app(dir: &Path) -> (App, Vec<u32>) {
        let mut app = App::test_app();
        app.lib = Library::open(&dir.join("lib")).unwrap();
        app.prefs.settings.auto_cue = Some([false; 4]);
        let samples = vec![0.0; (LEN * f64::from(RATE)) as usize * 2];
        let ids: Vec<u32> = [120.0, 126.0, 160.0]
            .iter()
            .enumerate()
            .map(|(k, bpm)| {
                let path = crate::audio::write_wav(dir, &format!("{k}.wav"), RATE, &samples).unwrap();
                let id = app.lib.add_track(Track { path, title: format!("Track {k}"), genre: "House".into(), bpm: *bpm, duration_s: LEN as f32, analyzed: true, ..Default::default() });
                let mut a = Analysis { bpm: *bpm, duration_s: LEN, three_band: vec![1; 3600], color_detail: vec![Default::default(); 9000], wave: rekordcraft_core::analysis::WAVE, ..Default::default() };
                a.set_sections(&[GridSection { start_ms: 0.0, bpm: *bpm, number: 1 }]);
                if k < 2 {
                    let phrase = |beat, kind| Phrase { beat, kind, variant: 1 };
                    a.phrases = Some(Phrases { mood: Mood::High, phrases: vec![phrase(4, Kind::Intro), phrase(20, Kind::Chorus), phrase(80, Kind::Outro)], end_beat: 110 });
                }
                app.lib.store_analysis(id, &a).unwrap();
                id
            })
            .collect();
        app.prefs.settings.analyze_phrase = false;
        app.prefs.automix = AutomixPrefs { tracks: ids.clone(), ..Default::default() };
        for d in &app.perf.decks[..2] {
            let c = d.c();
            e().controls.reset(&c.volume);
            c.volume.publish(1.0);
            c.orientation.publish(1.0);
            c.play.publish(0.0);
            c.end_of_track.publish(0.0);
            c.rate_ratio.publish(1.0);
            c.rate.publish(0.0);
            c.p.sync_enabled.publish(0.0);
        }
        e().master.crossfader.publish(0.0);
        CLOCK.set(100.0);
        (app, ids)
    }

    fn step(app: &mut App) {
        app.perf_decks_tick(0.0);
    }

    /// Until both decks have read what they were given.
    fn settle(app: &mut App) {
        for _ in 0..800 {
            step(app);
            if (0..2).all(|i| !app.perf.decks[i].player.is_loading()) {
                step(app);
                step(app);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("never read: {}", app.status);
    }

    fn at(app: &App, i: usize) -> f64 {
        app.perf.decks[i].c().playposition.get() * LEN
    }

    fn put(app: &mut App, i: usize, t: f64) {
        app.perf.decks[i].player.seek(t);
        step(app);
    }

    fn wait(app: &mut App, s: f64) {
        CLOCK.set(CLOCK.get() + s);
        step(app);
    }

    fn playing(app: &App) -> [bool; 2] {
        [0, 1].map(|i| app.perf.decks[i].player.is_playing())
    }

    fn xf() -> f64 {
        e().master.crossfader.get()
    }

    fn done(mut app: App) {
        app.automix_stop();
        for d in &mut app.perf.decks[..2] {
            let c = d.c();
            for k in [&c.volume, &c.orientation, &c.rate, &c.rate_ratio, &c.keylock, &c.p.sync_enabled, &c.end_of_track] {
                k.publish(k.default);
            }
            d.player.unload();
        }
        e().master.crossfader.publish(0.0);
        e().master.xfader_curve.publish(e().master.xfader_curve.default);
    }

    #[test]
    fn a_track_fades_into_the_next_in_sync_and_goes_back_to_its_tempo() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ids) = app(dir.path());
        app.automix_toggle();
        settle(&mut app);
        assert_eq!([0, 1].map(|i| app.perf.decks[i].track), [Some(ids[0]), Some(ids[1])]);
        assert_eq!((playing(&app), xf()), ([true, false], -1.0));
        assert_eq!([0, 1].map(|i| app.perf.decks[i].c().orientation.get()), [0.0, 2.0]);
        // Each at its first phrase: beat 4 at 120 and at 126 BPM.
        assert!((at(&app, 0) - 2.0).abs() < 0.01 && (at(&app, 1) - 1.905).abs() < 0.01, "{} {}", at(&app, 0), at(&app, 1));
        put(&mut app, 0, 39.9);
        assert_eq!(playing(&app), [true, false]);
        // The last phrase, beat 80. 16 beats at 120 BPM: 8 s.
        let r = app.automix_range(0).unwrap();
        assert!((r.0 - 40.0).abs() < 0.01 && (r.1 - 48.0).abs() < 0.01, "{r:?}");
        put(&mut app, 0, 40.0);
        assert_eq!(playing(&app), [true, true]);
        let c = app.perf.decks[1].c();
        assert_eq!((c.p.sync_enabled.get(), c.keylock.get()), (1.0, 1.0));
        wait(&mut app, 4.0);
        assert!(xf().abs() < 1e-6, "{}", xf());
        // Without a controller the screen locks the crossfader, but not under Automix.
        let _ = egui::Context::default().run_ui(Default::default(), |ui| app.bottom_bar(ui, PANEL, Some(PANEL), false, 1.0));
        wait(&mut app, 0.0);
        assert!((xf(), app.perf.decks[0].c().orientation.get()) == (0.0, 0.0));
        wait(&mut app, 1.0);
        let _ = egui::Context::default().run_ui(Default::default(), |ui| app.bottom_bar(ui, PANEL, Some(PANEL), false, 1.0));
        assert!((xf() - 0.25).abs() < 1e-6, "{}", xf());
        // What the engine makes of the sync.
        c.rate_ratio.publish(120.0 / 126.0);
        c.rate.publish(-0.5);
        c.bpm.publish(120.0);
        wait(&mut app, 3.0);
        assert_eq!((playing(&app), xf(), c.p.sync_enabled.get()), ([false, true], 1.0, 0.0));
        assert_eq!(app.perf.decks[0].track, Some(ids[2]), "the next one is loaded");
        // 400 beats for each whole of the 4.76 % it is off: 19 beats, 9.5 s.
        let len = 400.0 * (1.0 - 120.0 / 126.0) * 0.5;
        wait(&mut app, len / 2.0);
        assert!((c.rate.get() + 0.25).abs() < 1e-6, "{}", c.rate.get());
        wait(&mut app, len);
        assert_eq!(c.rate.get(), 0.0);
        c.rate_ratio.publish(1.0);
        settle(&mut app);
        // 160 BPM is too far from 126 for sync.
        put(&mut app, 1, 50.0);
        assert_eq!((playing(&app), app.perf.decks[0].c().p.sync_enabled.get()), ([true, true], 0.0));
        // Stopped in the middle: the one coming in plays on, the crossfader sides are as before.
        app.automix_toggle();
        assert!(!app.automix_on());
        assert_eq!((playing(&app), xf()), ([true, false], -1.0));
        assert_eq!([0, 1].map(|i| app.perf.decks[i].c().orientation.get()), [1.0, 1.0]);
        done(app);
    }

    #[test]
    fn the_last_track_plays_to_its_end_and_played_ones_can_leave_the_list() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ids) = app(dir.path());
        // A file that does not open is passed over.
        std::fs::write(&app.lib.track(ids[1]).unwrap().path, b"no sound").unwrap();
        app.prefs.automix.repeat = false;
        app.prefs.automix.remove_played = true;
        app.automix_start();
        settle(&mut app);
        settle(&mut app);
        assert_eq!([0, 1].map(|i| app.perf.decks[i].track), [Some(ids[0]), Some(ids[2])]);
        put(&mut app, 0, 41.0);
        wait(&mut app, 30.0);
        assert_eq!((playing(&app), app.prefs.automix.tracks.clone()), ([false, true], vec![ids[1], ids[2]]));
        // Nothing after it: no fade, and Automix ends with the track.
        put(&mut app, 1, 55.0);
        assert!(app.automix_on() && xf() == 1.0 && playing(&app) == [false, true]);
        let c = app.perf.decks[1].c();
        c.play.publish(0.0);
        c.end_of_track.publish(1.0);
        step(&mut app);
        assert!(!app.automix_on());
        done(app);
    }

    #[test]
    fn a_track_loaded_or_started_by_hand_fades_in_at_once_and_unloading_ends_it() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ids) = app(dir.path());
        app.automix_start();
        settle(&mut app);
        put(&mut app, 0, 10.0);
        app.automix_double_click(ids[2], false);
        assert_eq!(app.perf.decks[1].track, Some(ids[1]), "not allowed in the settings");
        app.automix_double_click(ids[2], true);
        settle(&mut app);
        assert_eq!((app.perf.decks[1].track, playing(&app)), (Some(ids[2]), [true, true]));
        wait(&mut app, 30.0);
        settle(&mut app);
        assert_eq!((playing(&app), app.perf.decks[0].track), ([false, true], Some(ids[0])), "round again");
        // Started by hand: only with that setting.
        app.prefs.automix.manual = ManualStart::Play;
        app.perf_load(1, ids[1]);
        settle(&mut app);
        assert_eq!(playing(&app), [false, true]);
        app.perf.decks[0].player.seek(20.0);
        app.perf.decks[0].player.set_playing(true);
        step(&mut app);
        assert!((at(&app, 0) - 20.0).abs() < 0.01, "from where it was started");
        wait(&mut app, 30.0);
        assert_eq!(playing(&app), [true, false]);
        settle(&mut app);
        app.perf.decks[0].player.unload();
        app.perf.decks[0].track = None;
        step(&mut app);
        assert!(!app.automix_on());
        done(app);
    }

    #[test]
    fn it_waits_for_a_deck_on_air_and_does_not_start_over_two() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ids) = app(dir.path());
        for n in [1, 2] {
            app.perf_load(n, ids[2]);
        }
        settle(&mut app);
        let c = [0, 1].map(|i| app.perf.decks[i].c());
        c.iter().for_each(|c| c.play.publish(1.0));
        app.automix_start();
        assert!(!app.automix_on() && app.status.starts_with("Unable to start"), "{}", app.status);
        c[1].play.publish(0.0);
        app.automix_start();
        settle(&mut app);
        assert!(app.automix_on());
        assert_eq!(([0, 1].map(|i| app.perf.decks[i].track), playing(&app)), ([Some(ids[2]), Some(ids[0])], [true, false]));
        c[0].volume.publish(0.0);
        step(&mut app);
        settle(&mut app);
        assert_eq!(([0, 1].map(|i| app.perf.decks[i].track), playing(&app), xf()), ([Some(ids[1]), Some(ids[0])], [false, true], 1.0));
        done(app);
    }

    #[test]
    fn fade_lengths() {
        let side = |bpm: f64, genre: &str, outro: f64| MixSide { bpm, genre: genre.into(), phrases: (outro > 0.0).then_some(((0.0, 8.0), (200.0 - outro, 200.0))), dur: 200.0 };
        let len = |a, b| fade_len(&a, &b);
        assert_eq!(len(side(96.0, "house", 30.0), side(100.0, "house", 30.0)), 10.0);
        assert_eq!(len(side(96.0, "house", 30.0), side(100.0, "techno", 30.0)), 5.0);
        assert_eq!(len(side(96.0, "house", 30.0), side(140.0, "house", 30.0)), 8.0, "too far apart: at 120 BPM");
        assert_eq!(len(side(96.0, "house", 30.0), side(100.0, "", 30.0)), 8.0, "no genre");
        assert_eq!(len(side(96.0, "house", 0.0), side(100.0, "techno", 30.0)), 8.0, "no phrases");
        assert_eq!(len(side(96.0, "house", 4.0), side(100.0, "house", 30.0)), 4.0, "a short last phrase");
    }

    #[test]
    fn a_track_of_one_phrase_counts_as_one_without() {
        let mut a = Analysis { bpm: 120.0, duration_s: LEN, ..Default::default() };
        a.set_sections(&[GridSection { start_ms: 0.0, bpm: 120.0, number: 1 }]);
        a.phrases = Some(Phrases { mood: Mood::High, phrases: vec![Phrase { beat: 0, kind: Kind::Intro, variant: 1 }], end_beat: 110 });
        assert!(phrases(&a, LEN).is_none());
        a.phrases.as_mut().unwrap().phrases.push(Phrase { beat: 64, kind: Kind::Outro, variant: 1 });
        assert_eq!(phrases(&a, LEN).unwrap(), ((0.0, 32.0), (32.0, LEN)));
    }

    #[test]
    fn random_playback_repeats_nothing_until_all_have_played() {
        let mut app = App::test_app();
        for id in 1..=6 {
            app.lib.tracks.push(Track { id, ..Default::default() });
        }
        app.prefs.automix = AutomixPrefs { tracks: (1..=6).collect(), random: true, repeat: false, ..Default::default() };
        let mut order = Vec::new();
        while let Some((k, id)) = app.automix_next(order.last().copied(), 0) {
            assert_eq!(app.prefs.automix.tracks[k], id);
            app.perf.automix.played.insert(id);
            order.push(id);
        }
        order.sort_unstable();
        assert_eq!(order, [1, 2, 3, 4, 5, 6]);
        app.prefs.automix.repeat = true;
        for _ in 0..20 {
            app.perf.automix.played.extend(1..=6);
            assert_ne!(app.automix_next(Some(3), 0).unwrap().1, 3);
        }
    }

    const PANEL: Rect = Rect { min: Pos2::new(400.0, 100.0), max: Pos2::new(860.0, 500.0) };

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            // Something to drag from, in place of the tree and the track list.
            for (y, k) in [(20.0, 0), (60.0, 1)] {
                let r = ui.interact(Rect::from_min_size(Pos2::new(20.0, y), Vec2::splat(30.0)), egui::Id::unique(("src", k)), Sense::drag());
                if k == 0 {
                    r.dnd_set_drag_payload(DragNode(9));
                } else {
                    r.dnd_set_drag_payload(DragTracks(vec![5, 2]));
                }
            }
            let mut p = ui.new_child(egui::UiBuilder::new().max_rect(PANEL));
            app.automix_side_panel(&mut p);
            app.automix_windows(ui.ctx());
        });
        out.textures_delta.clear();
        out
    }

    fn drag(app: &mut App, ctx: &egui::Context, from: Pos2, to: Pos2) {
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, ctx, vec![egui::Event::PointerMoved(from)]);
        frame(app, ctx, vec![button(from, true)]);
        frame(app, ctx, vec![egui::Event::PointerMoved(from + Vec2::new(12.0, 12.0))]);
        frame(app, ctx, vec![egui::Event::PointerMoved(to)]);
        frame(app, ctx, vec![button(to, false)]);
        frame(app, ctx, vec![]);
    }

    fn click(app: &mut App, ctx: &egui::Context, label: &str) {
        frame(app, ctx, vec![]);
        let out = frame(app, ctx, vec![]);
        let at = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() / 2.0),
            _ => None,
        });
        let pos = at.unwrap_or_else(|| panic!("no {label}"));
        for pressed in [true, false] {
            let button = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(app, ctx, vec![egui::Event::PointerMoved(pos), button]);
        }
    }

    #[test]
    fn playlists_and_tracks_are_dropped_into_the_window_and_rows_reordered() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        crate::audio::init_offline();
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::test_app();
        app.lib = Library::open(dir.path()).unwrap();
        for id in 1..=5 {
            app.lib.tracks.push(Track { id, title: format!("T{id}"), ..Default::default() });
        }
        app.lib.playlists.push(rekordcraft_core::library::Playlist { id: 9, name: "Set".into(), track_ids: vec![1, 2, 3, 2, 77], ..Default::default() });
        let ctx = egui::Context::default();
        let row = |k: usize| Pos2::new(560.0, PANEL.top() + HEAD_H + 18.0 + ROW_H * (k as f32 + 0.5));
        drag(&mut app, &ctx, Pos2::new(30.0, 30.0), row(4));
        assert_eq!(app.prefs.automix.tracks, [1, 2, 3]);
        // Tracks from a list go in where they are dropped; those there move.
        drag(&mut app, &ctx, Pos2::new(30.0, 70.0), row(0));
        assert_eq!(app.prefs.automix.tracks, [5, 2, 1, 3]);
        drag(&mut app, &ctx, row(3), row(1));
        assert_eq!(app.prefs.automix.tracks, [5, 3, 2, 1]);
        // Another playlist: asked first, and the list there can be kept as a playlist.
        drag(&mut app, &ctx, Pos2::new(30.0, 30.0), row(6));
        assert_eq!(app.prefs.automix.tracks, [5, 3, 2, 1]);
        click(&mut app, &ctx, "Save");
        assert_eq!(app.prefs.automix.tracks, [1, 2, 3]);
        assert_eq!(app.lib.playlists.iter().find(|p| p.name == NAME).map(|p| p.track_ids.clone()), Some(vec![5, 3, 2, 1]));
        app.perf.automix.ask = Some(Ask::Clear);
        click(&mut app, &ctx, "Cancel");
        assert_eq!(app.prefs.automix.tracks.len(), 3);
    }
}
