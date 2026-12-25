//! Performance features of a deck, on Mixxx's controls: hot cues, sync, scratching and jog,
//! slip mode, beat-loop rolls and reverse roll.

use crate::control::{Behavior, ConfigKey, Control, ControlId, Registry};
use crate::quantize::Wait;
use crate::deck::{size_name, Deck, BEAT_SIZES};
use std::sync::Arc;

/// Hot cues per deck (Mixxx offers 36 on controllers' banks).
pub const NUM_HOTCUES: usize = 36;
/// How far one jog tick moves a loop point being adjusted (LOOP IN / OUT pressed during a loop), in seconds.
const LOOP_ADJUST_S_PER_TICK: f64 = 0.002;

/// The controls of hot cue `n`: `hotcue_N_…`.
pub struct Hotcue {
    pub activate: Arc<Control>,
    pub activate_preview: Arc<Control>,
    pub set: Arc<Control>,
    pub clear: Arc<Control>,
    pub goto: Arc<Control>,
    pub gotoandplay: Arc<Control>,
    pub gotoandstop: Arc<Control>,
    /// In samples (frames × 2), -1 when not set.
    pub position: Arc<Control>,
    pub endposition: Arc<Control>,
    /// 0 not set, 1 set, 2 playing from it (held).
    pub enabled: Arc<Control>,
    pub color: Arc<Control>,
    /// Mixxx's cue type: 1 hot cue, 4 saved loop.
    pub kind: Arc<Control>,
}

pub struct PerfControls {
    pub hotcues: Vec<Hotcue>,
    /// rekordbox's Gate Cue (Preferences › Advanced › Other › HOT CUE): a hot cue on a stopped
    /// deck plays only while held and goes back to it when let go. Off (rekordbox's default)
    /// the deck plays on.
    pub gate_cue: Arc<Control>,
    /// rekordbox's Smart Cue: calling a hot cue makes it the cue point.
    pub smart_cue: Arc<Control>,
    pub sync_enabled: Arc<Control>,
    /// 0 not the leader, 1 leader picked automatically, 2 leader chosen by the user.
    pub sync_leader: Arc<Control>,
    /// 0 off, 1 follower, 2 implicit leader, 3 explicit leader.
    pub sync_mode: Arc<Control>,
    /// SYNC RATE: 1 follows the leader at the closest of half, same or double its tempo; 2 or
    /// 0.5 (rekordbox's ×2, ×½) at double or half of it.
    pub sync_rate: Arc<Control>,
    pub beatsync: Arc<Control>,
    pub beatsync_tempo: Arc<Control>,
    pub beatsync_phase: Arc<Control>,
    pub scratch2: Arc<Control>,
    pub scratch2_enable: Arc<Control>,
    /// The jog turned on a stopped deck and let go: back to the cue point (on at first).
    pub jog_return: Arc<Control>,
    /// JOG Rotation Speed: a turn is one of a record at 45 rpm, not 33⅓.
    pub jog_45: Arc<Control>,
    /// Accumulated jog wheel movement; the engine reads and clears it each buffer.
    pub jog: Arc<Control>,
    pub wheel: Arc<Control>,
    pub slip_enabled: Arc<Control>,
    pub reverseroll: Arc<Control>,
    pub play_stutter: Arc<Control>,
    /// Position inside the current beat, 0..1.
    pub beat_distance: Arc<Control>,
    /// `beatlooproll_N_activate`, per [`BEAT_SIZES`].
    pub rolls: Vec<Arc<Control>>,
    pub beatlooproll_activate: Arc<Control>,
    /// Move the active loop by this many beats (position follows).
    pub loop_move: Arc<Control>,
    /// Key shift in semitones, kept whatever the tempo.
    pub pitch_adjust: Arc<Control>,
    /// rekordcraft's SLICER: a frame to roll from with slip on, as a slice pad held; −1 lets go
    /// and the track goes on where it would have been.
    pub slice: Arc<Control>,
    /// The slice roll's length in beats.
    pub slice_size: Arc<Control>,
}

impl PerfControls {
    pub fn new(r: &Registry, group: &str) -> Self {
        let ev = |item: &str, b: Behavior, d: f64| r.add(group, item, b, d, true);
        let btn = |item: &str| ev(item, Behavior::BUTTON, 0.0);
        let tog = |item: &str| ev(item, Behavior::TOGGLE, 0.0);
        let out = |item: &str| r.add(group, item, Behavior::Plain, 0.0, false);
        let hotcues = (1..=NUM_HOTCUES)
            .map(|n| {
                let k = |s: &str| format!("hotcue_{n}_{s}");
                let h = Hotcue {
                    activate: btn(&k("activate")),
                    activate_preview: btn(&k("activate_preview")),
                    set: btn(&k("set")),
                    clear: btn(&k("clear")),
                    goto: btn(&k("goto")),
                    gotoandplay: btn(&k("gotoandplay")),
                    gotoandstop: btn(&k("gotoandstop")),
                    position: ev(&k("position"), Behavior::Plain, -1.0),
                    endposition: ev(&k("endposition"), Behavior::Plain, -1.0),
                    enabled: out(&k("enabled")),
                    color: ev(&k("color"), Behavior::Plain, 0.0),
                    kind: out(&k("type")),
                };
                r.alias(ConfigKey::new(group, k("status")), h.enabled.key.clone());
                h
            })
            .collect();
        let p = PerfControls {
            hotcues,
            sync_enabled: tog("sync_enabled"),
            sync_leader: ev("sync_leader", Behavior::Plain, 0.0),
            sync_mode: out("sync_mode"),
            sync_rate: ev("sync_rate", Behavior::Plain, 1.0),
            beatsync: btn("beatsync"),
            beatsync_tempo: btn("beatsync_tempo"),
            beatsync_phase: btn("beatsync_phase"),
            // Mixxx's range for mappings, but a hard spin goes past it: not clamped.
            scratch2: ev("scratch2", Behavior::Pot { min: -3.0, max: 3.0, oob: true }, 0.0),
            scratch2_enable: tog("scratch2_enable"),
            jog_return: r.add(group, "rekordcraft_jog_return", Behavior::Plain, 1.0, false),
            jog_45: r.add(group, "rekordcraft_jog_45", Behavior::Plain, 0.0, false),
            jog: r.add(group, "jog", Behavior::pot(-3.0, 3.0), 0.0, false),
            wheel: r.add(group, "wheel", Behavior::pot(-3.0, 3.0), 0.0, false),
            slip_enabled: tog("slip_enabled"),
            reverseroll: btn("reverseroll"),
            play_stutter: btn("play_stutter"),
            beat_distance: out("beat_distance"),
            rolls: BEAT_SIZES.iter().map(|b| btn(&format!("beatlooproll_{}_activate", size_name(*b)))).collect(),
            beatlooproll_activate: btn("beatlooproll_activate"),
            loop_move: ev("loop_move", Behavior::Plain, 0.0),
            pitch_adjust: r.add(group, "pitch_adjust", Behavior::pot(-12.0, 12.0), 0.0, false),
            slice: ev("rekordcraft_slice", Behavior::Plain, -1.0),
            slice_size: r.add(group, "rekordcraft_slice_size", Behavior::Plain, 0.5, false),
            gate_cue: r.add(group, "rekordcraft_gate_cue", Behavior::Plain, 0.0, false),
            smart_cue: r.add(group, "rekordcraft_smart_cue", Behavior::Plain, 0.0, false),
        };
        // Old names (Mixxx < 2.4).
        r.alias(ConfigKey::new(group, "sync_master"), p.sync_leader.key.clone());
        p
    }
}

/// Something the engine changed that the app keeps: it writes these back to the library.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notice {
    /// Hot cue `n` (1-based) set at a position (frames), with a loop end, or cleared.
    HotCue { n: u8, at: Option<(f64, Option<f64>)> },
    /// The cue point moved (frames).
    CuePoint(f64),
}

/// One-shot sync requests a deck leaves for the mixer, which knows the other decks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SyncRequest {
    #[default]
    None,
    Both,
    Tempo,
    Phase,
}

/// What a deck does that the mixer's sync needs.
#[derive(Default)]
pub struct SyncState {
    /// Chosen as leader by the user.
    pub explicit_leader: bool,
    /// Align the phase to the leader at the next buffer (sync just turned on, play pressed).
    pub snap: bool,
    pub request: SyncRequest,
    /// Speed factor the phase correction applies (1 = none).
    pub nudge: f64,
    /// How far, in beats, quantized jumps by a part of a beat have put the deck off its place in
    /// the beat: sync keeps it there until it is set again.
    pub offset: f64,
    /// A jump that was not quantized: back in the leader's phase.
    pub realign: bool,
}

/// Vinyl Speed Adjust at work: the speed now, whether it is on its way to playing, and where the
/// deck should be at the next buffer.
#[derive(Clone, Copy)]
pub struct Glide {
    pub speed: f64,
    pub playing: bool,
    pub pos: f64,
}

/// What the deck keeps for these features between buffers.
#[derive(Default)]
pub struct PerfState {
    /// The hot cue held while stopped (preview): its index.
    pub hot_held: Option<usize>,
    /// The jog was touched (scratch) with the deck stopped: let go, it goes back to the cue
    /// point, as rekordbox does.
    pub scratch_from_stop: bool,
    /// Slip: where playback would be without the loop / scratch / reverse.
    pub slip_pos: Option<f64>,
    pub was_slipping: bool,
    /// How far normal playback went in the last buffer.
    pub slip_moved: f64,
    /// Slip held on for a roll (beat-loop roll, reverse roll), not by the user's switch.
    pub slip_temp: bool,
    /// Smoothed jog movement.
    pub jog: f64,
    /// Gain while scratching from a stop, so a still platter is silent instead of a DC step.
    pub motion_gain: f32,
    /// A quantized jump that waits for its beat.
    pub(crate) wait: Option<Wait>,
    /// Playing backwards: `reverse`, once its beat has come; and the beat index it turned at.
    pub turned: bool,
    pub turned_at: Option<f64>,
    pub sync: SyncState,
    pub glide: Option<Glide>,
}

/// Hot cue control roles, as indices into [`Hotcue`] fields.
#[derive(Clone, Copy)]
enum Role {
    Activate,
    Preview,
    Set,
    Clear,
    Goto,
    GotoPlay,
    GotoStop,
}

fn find_hotcue(p: &PerfControls, id: ControlId) -> Option<(usize, Role)> {
    p.hotcues.iter().enumerate().find_map(|(i, h)| {
        let role = if id == h.activate.id {
            Role::Activate
        } else if id == h.activate_preview.id {
            Role::Preview
        } else if id == h.set.id {
            Role::Set
        } else if id == h.clear.id {
            Role::Clear
        } else if id == h.goto.id {
            Role::Goto
        } else if id == h.gotoandplay.id {
            Role::GotoPlay
        } else if id == h.gotoandstop.id {
            Role::GotoStop
        } else {
            return None;
        };
        Some((i, role))
    })
}

impl Deck {
    /// A hot cue's position and loop end in frames, if set.
    pub(crate) fn hotcue(&self, i: usize) -> Option<(f64, Option<f64>)> {
        let h = &self.c.p.hotcues[i];
        let a = h.position.get();
        (a >= 0.0).then(|| {
            let b = h.endposition.get();
            (a / 2.0, (b > a).then_some(b / 2.0))
        })
    }

    fn hotcue_set(&mut self, i: usize) {
        let h = &self.c.p.hotcues[i];
        let (a, b) = match self.looping() {
            Some((a, b)) => (a, Some(b)),
            None => (self.quantized(self.pos()), None),
        };
        h.position.publish(a * 2.0);
        h.endposition.publish(b.map(|b| b * 2.0).unwrap_or(-1.0));
        h.enabled.publish(1.0);
        h.kind.publish(if b.is_some() { 4.0 } else { 1.0 });
        self.notify(Notice::HotCue { n: i as u8 + 1, at: Some((a, b)) });
    }

    fn hotcue_clear(&mut self, i: usize) {
        let h = &self.c.p.hotcues[i];
        h.position.publish(-1.0);
        h.endposition.publish(-1.0);
        h.enabled.publish(0.0);
        h.kind.publish(0.0);
        self.notify(Notice::HotCue { n: i as u8 + 1, at: None });
    }

    /// Whether event `id` jumps to a hot cue that is set.
    pub(crate) fn plays_hotcue(&self, id: ControlId) -> bool {
        matches!(find_hotcue(&self.c.p, id), Some((i, role)) if !matches!(role, Role::Set | Role::Clear) && self.hotcue(i).is_some())
    }

    /// Jump to a hot cue (playing with Q on, in time); a saved loop becomes the active loop.
    fn hotcue_goto(&mut self, i: usize) -> bool {
        if self.hotcue(i).is_none() {
            return false;
        }
        self.launch(Wait::HotCue(i));
        true
    }

    /// Smart Cue on: hot cue `i`, just called, becomes the cue point.
    fn smart_cue(&mut self, i: usize) {
        if !self.c.p.smart_cue.get_bool() {
            return;
        }
        if let Some((a, _)) = self.hotcue(i) {
            self.c.cue_point.publish(a * 2.0);
            self.notify(Notice::CuePoint(a));
        }
    }

    /// Handle the controls of this module. Returns whether `id` was one of them.
    pub(crate) fn perf_event(&mut self, id: ControlId, v: f64) -> bool {
        let c = self.c.clone();
        let p = &c.p;
        let on = v != 0.0;
        if let Some((i, role)) = find_hotcue(p, id) {
            match role {
                Role::Activate | Role::Preview if on => {
                    if self.hotcue(i).is_none() {
                        if matches!(role, Role::Activate) {
                            self.hotcue_set(i);
                        }
                    } else if self.is_playing() {
                        self.hotcue_goto(i);
                        self.smart_cue(i);
                    } else if self.hotcue_goto(i) {
                        self.smart_cue(i);
                        self.set_playing(true);
                        // Stopped: with Gate Cue (or Mixxx's preview) it plays from the cue
                        // while held; otherwise it plays on, as rekordbox's default.
                        if matches!(role, Role::Preview) || p.gate_cue.get_bool() {
                            self.perf.hot_held = Some(i);
                            p.hotcues[i].enabled.publish(2.0);
                        }
                    }
                }
                Role::Activate | Role::Preview => {
                    if self.perf.hot_held == Some(i) {
                        self.perf.hot_held = None;
                        p.hotcues[i].enabled.publish(1.0);
                        self.set_playing(false);
                        if let Some((a, _)) = self.hotcue(i) {
                            self.jump(a);
                        }
                    }
                }
                Role::Set if on => self.hotcue_set(i),
                Role::Clear if on => self.hotcue_clear(i),
                Role::Goto if on => {
                    self.hotcue_goto(i);
                }
                Role::GotoPlay | Role::GotoStop if on && self.hotcue_goto(i) => {
                    self.set_playing(matches!(role, Role::GotoPlay));
                }
                _ => {}
            }
            return true;
        }
        if id == p.sync_enabled.id {
            if on {
                self.perf.sync.snap = true;
            } else {
                self.perf.sync.explicit_leader = false;
                p.sync_leader.publish(0.0);
            }
        } else if id == p.sync_leader.id {
            self.perf.sync.explicit_leader = on;
            if on {
                p.sync_enabled.publish(1.0);
                p.sync_leader.publish(2.0);
            }
        } else if (id == p.beatsync.id || id == p.beatsync_tempo.id || id == p.beatsync_phase.id) && on {
            self.perf.sync.request = if id == p.beatsync.id {
                SyncRequest::Both
            } else if id == p.beatsync_tempo.id {
                SyncRequest::Tempo
            } else {
                SyncRequest::Phase
            };
        } else if id == p.scratch2_enable.id {
            // Read each buffer; a scratch on a stopped deck returns to the cue point when it ends.
            if on {
                self.perf.scratch_from_stop = !self.playing;
            } else if std::mem::take(&mut self.perf.scratch_from_stop) && !self.playing && p.jog_return.get_bool() {
                let cue = self.c.cue_point.get();
                if cue >= 0.0 {
                    self.jump(cue / 2.0);
                }
            }
        } else if id == p.scratch2.id || id == p.slip_enabled.id {
            // Read each buffer.
        } else if id == p.reverseroll.id {
            self.perf.slip_temp = on;
            self.c.reverse.publish(v);
        } else if id == p.play_stutter.id && on {
            let cue = self.c.cue_point.get();
            if cue >= 0.0 {
                self.jump(cue / 2.0);
            }
            self.set_playing(true);
        } else if let Some(i) = p.rolls.iter().position(|x| x.id == id) {
            self.roll(BEAT_SIZES[i], on);
        } else if id == p.slice.id {
            if v >= 0.0 {
                // The shadow keeps going from here, not from the slice.
                if self.perf.slip_pos.is_none() {
                    self.perf.slip_pos = Some(self.pos());
                    self.perf.slip_moved = 0.0;
                }
                self.perf.slip_temp = true;
                self.jump(v);
                self.beatloop_pub(p.slice_size.get());
            } else {
                self.set_loop_pub(None);
                self.perf.slip_temp = false;
            }
        } else if id == p.loop_move.id {
            if on && self.looping().is_some() {
                self.beatjump(v);
            }
            p.loop_move.publish(0.0);
        } else if id == p.beatlooproll_activate.id {
            self.roll(self.c.beatloop_size.get(), on);
        } else {
            return false;
        }
        true
    }

    /// Beat-loop roll: loop while held with slip on, back to where the track would be after.
    fn roll(&mut self, beats: f64, on: bool) {
        if on {
            self.perf.slip_temp = true;
            self.beatloop_pub(beats);
        } else {
            self.set_loop_pub(None);
            self.perf.slip_temp = false;
        }
    }

    /// The speed the jog, wheel and scratch controls ask for this buffer, if they take over
    /// (scratching, or moving a stopped deck); else None. `jog` is the smoothed jog value.
    pub(crate) fn manual_speed(&mut self, playing: bool) -> Option<f64> {
        let p = &self.c.p;
        let jog = p.jog.get();
        if jog != 0.0 {
            p.jog.publish(0.0);
        }
        // LOOP IN / OUT adjust (CDJ style): the jog moves that loop point, not the track.
        let adjust = self.c.loop_adjust.get();
        if adjust != 0.0 && jog != 0.0 {
            if let Some((a, b)) = self.looping() {
                let d = jog * f64::from(self.rate) * LOOP_ADJUST_S_PER_TICK;
                let l = if adjust == 1.0 { ((a + d).clamp(0.0, b - 1.0), b) } else { (a, (b + d).max(a + 1.0)) };
                self.set_loop_pub(Some(l));
                return None;
            }
        }
        // Mixxx's jog: a moving average of the wheel's ticks, times 0.1.
        self.perf.jog += (jog - self.perf.jog) * 0.25;
        if self.perf.jog.abs() < 1e-6 {
            self.perf.jog = 0.0;
        }
        let jog = self.perf.jog * 0.1;
        let wheel = p.wheel.get();
        if p.scratch2_enable.get_bool() {
            return Some(p.scratch2.get() + jog + wheel * 40.0);
        }
        if !playing {
            let s = jog * 18.0 + wheel;
            return (s != 0.0).then_some(s);
        }
        None
    }

    /// Extra speed of jog and wheel during normal playback (nudging).
    pub(crate) fn nudge_speed(&self) -> f64 {
        self.perf.jog * 0.1 + self.c.p.wheel.get()
    }

    /// Slip: keep the shadow position (where the track would be at the start of this buffer),
    /// and land on it when the slipping action ends. `moved` is how far normal playback goes
    /// in this buffer.
    pub(crate) fn slip_tick(&mut self, moved: f64) {
        let p = &self.c.p;
        let on = p.slip_enabled.get_bool() || self.perf.slip_temp;
        let slipping = on && (self.looping().is_some() || p.scratch2_enable.get_bool() || self.perf.turned || self.perf.slip_temp);
        let last = std::mem::replace(&mut self.perf.slip_moved, moved);
        let shadow = self.perf.slip_pos.map(|s| self.in_range(s + last));
        self.perf.slip_pos = match (on, shadow) {
            (true, Some(s)) if slipping => Some(s),
            (_, Some(s)) if self.perf.was_slipping => {
                // The action ended (or slip went off during it): back on the timeline.
                self.jump(s);
                on.then_some(s)
            }
            (true, _) => Some(self.pos()),
            (false, _) => None,
        };
        self.perf.was_slipping = slipping;
    }
}
