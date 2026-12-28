//! One playback channel: a deck, the preview deck or a sampler. Its controls carry Mixxx's
//! names; the audio-thread half renders the track with the tempo, loops and cue logic.

use crate::quantize::Wait;
use crate::control::{Behavior, ButtonMode, ConfigKey, Control, ControlId, Registry};
use crate::dsp::{ChannelEq, EqMode};
use crate::perform::{Glide, Notice, PerfControls, PerfState, SyncState};
use crate::stems::{StemMix, Stems};
use crate::swap::{Loop, SwapMix, SLOTS};
use crossbeam_queue::ArrayQueue;
use signalsmith_stretch::Stretch;
use std::sync::Arc;

/// Beat-loop and beat-jump sizes Mixxx offers as controls (`beatloop_4_toggle`).
pub const BEAT_SIZES: [f64; 16] = [0.015625, 0.03125, 0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0];

/// Rate change of the temp (pitch bend) and perm buttons, in percent: coarse, fine.
const RATE_TEMP: (f64, f64) = (4.0, 2.0);
const RATE_PERM: (f64, f64) = (0.5, 0.05);
/// Speed of fwd/back search.
const SEARCH_SPEED: f64 = 4.0;

pub fn size_name(b: f64) -> String {
    // Mixxx writes 0.5 as "0.5" and 4 as "4".
    if b.fract() == 0.0 {
        format!("{}", b as i64)
    } else {
        format!("{b}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Deck,
    Preview,
    Sampler,
}

/// The controls of one channel.
pub struct DeckControls {
    pub group: String,
    pub kind: Kind,
    pub first: ControlId,
    pub last: ControlId,
    pub play: Arc<Control>,
    pub play_indicator: Arc<Control>,
    pub play_latched: Arc<Control>,
    pub cue_default: Arc<Control>,
    pub cue_point: Arc<Control>,
    pub cue_indicator: Arc<Control>,
    pub cue_set: Arc<Control>,
    pub cue_goto: Arc<Control>,
    pub cue_gotoandplay: Arc<Control>,
    pub cue_gotoandstop: Arc<Control>,
    pub cue_preview: Arc<Control>,
    pub start: Arc<Control>,
    pub end: Arc<Control>,
    pub start_play: Arc<Control>,
    /// Where the start is, in milliseconds into the file (a sampler slot's start point).
    pub start_point: Arc<Control>,
    pub start_stop: Arc<Control>,
    pub stop: Arc<Control>,
    pub eject: Arc<Control>,
    pub playposition: Arc<Control>,
    pub duration: Arc<Control>,
    pub track_loaded: Arc<Control>,
    pub track_samplerate: Arc<Control>,
    pub track_samples: Arc<Control>,
    pub end_of_track: Arc<Control>,
    pub rate: Arc<Control>,
    pub rate_range: Arc<Control>,
    pub rate_dir: Arc<Control>,
    pub rate_ratio: Arc<Control>,
    pub rate_temp: [Arc<Control>; 4],
    pub rate_perm: [Arc<Control>; 4],
    pub reverse: Arc<Control>,
    pub fwd: Arc<Control>,
    pub back: Arc<Control>,
    pub keylock: Arc<Control>,
    /// Play on from the start at the track's end (a sampler slot's Loop mode).
    pub repeat: Arc<Control>,
    pub quantize: Arc<Control>,
    /// What Q does, the same for every deck.
    pub q: crate::quantize::QuantizeControls,
    pub bpm: Arc<Control>,
    /// The tempo heard now: `bpm` with the pitch bend (Mixxx's name).
    pub visual_bpm: Arc<Control>,
    pub file_bpm: Arc<Control>,
    pub beat_active: Arc<Control>,
    pub loop_in: Arc<Control>,
    pub loop_out: Arc<Control>,
    pub loop_start: Arc<Control>,
    pub loop_end: Arc<Control>,
    pub loop_enabled: Arc<Control>,
    /// rekordcraft's: LOOP IN / OUT pressed during a loop adjusts that point with the jog,
    /// as on a CDJ (0 none, 1 in, 2 out).
    pub loop_adjust: Arc<Control>,
    pub reloop_toggle: Arc<Control>,
    pub reloop_exit: Arc<Control>,
    pub reloop_andstop: Arc<Control>,
    /// Jump to the loop's in / out point (rekordbox's RE-TRIGGER is the first).
    pub loop_in_goto: Arc<Control>,
    pub loop_out_goto: Arc<Control>,
    pub loop_halve: Arc<Control>,
    pub loop_double: Arc<Control>,
    pub beatloop_size: Arc<Control>,
    pub beatloop_activate: Arc<Control>,
    pub beatloop_toggle: Arc<Control>,
    pub beatjump_size: Arc<Control>,
    pub beatjump_forward: Arc<Control>,
    pub beatjump_backward: Arc<Control>,
    /// Per size: `beatloop_N_toggle`, `beatloop_N_activate`, `beatloop_N_enabled`,
    /// `beatjump_N_forward`, `beatjump_N_backward`.
    pub beatloops: Vec<[Arc<Control>; 5]>,
    pub pregain: Arc<Control>,
    /// The loaded track's Auto Gain, before the trim (`pregain`).
    pub auto_gain: Arc<Control>,
    /// Needle Lock: controllers do not move the position while the deck plays.
    pub needle_lock: Arc<Control>,
    /// Vinyl Speed Adjust: how long (ms) the deck takes to stop from its normal speed and to get
    /// up to it, by PLAY/PAUSE and the jog; 0 at once.
    pub vinyl_brake: Arc<Control>,
    pub vinyl_start: Arc<Control>,
    /// (Read only) the deck is stopping or starting so, and its speed now.
    pub gliding: Arc<Control>,
    pub glide_speed: Arc<Control>,
    /// The controller's AUTO BEAT LOOP button: its length in beats, 0 as `beatloop_size`; and the
    /// loop on, or on and off.
    pub auto_loop_beats: Arc<Control>,
    pub auto_loop_activate: Arc<Control>,
    pub auto_loop_toggle: Arc<Control>,
    pub volume: Arc<Control>,
    pub mute: Arc<Control>,
    pub orientation: Arc<Control>,
    pub pfl: Arc<Control>,
    pub vu_meter: Arc<Control>,
    pub vu_meter_left: Arc<Control>,
    pub vu_meter_right: Arc<Control>,
    pub peak_indicator: Arc<Control>,
    /// `[EqualizerRack1_[ChannelN]_Effect1]`: parameter1–3 (low, mid, high), button_parameter1–3
    /// (kills), enabled.
    pub eq: [Arc<Control>; 3],
    pub eq_kill: [Arc<Control>; 3],
    pub eq_enabled: Arc<Control>,
    /// What the three knobs do, the same for every deck: 0 the isolator, 1 the EQ of the
    /// DJM-900NXS, 2 that of the DJM-900NXS2 ([`EqMode`]).
    pub eq_mode: Arc<Control>,
    /// `[QuickEffectRack1_[ChannelN]]`: super1 (the filter knob), enabled.
    pub filter: Arc<Control>,
    pub filter_enabled: Arc<Control>,
    /// STEMS (decks only): each part's mute, in the order of [`crate::stems`]. The names are
    /// Mixxx's, `[ChannelN_StemM],mute`, in the order of a stem file: drums, bass, other, vocals.
    pub stem_mute: Vec<Arc<Control>>,
    /// STEM ISO (decks only): the vocal's, the instruments' (with the bass) and the drums' volume
    /// knobs, 0..1 with the part's own level in the middle ([`crate::stems::iso_gain`]).
    pub stem_iso: Vec<Arc<Control>>,
    /// STEM ISO mode: the mixer's HIGH, MID and LOW knobs are the parts' volumes. The volumes
    /// themselves, like the EQ, count either way.
    pub stem_iso_mode: Arc<Control>,
    /// GROOVE CIRCUIT (decks only), a drum loop per slot, bank A's four and bank B's: play, volume
    /// and (read only) where it is, 0..1, or -1 while it does not sound. See [`crate::swap`].
    pub swap: Vec<[Arc<Control>; 3]>,
    /// DRUM SWAP GAIN, all eight slots'.
    pub swap_gain: Arc<Control>,
    /// DRUM SWAP MULTI: loops play along with the track's drums, several at once.
    pub swap_multi: Arc<Control>,
    /// DRUM RELEASE FX is on: in MULTI the loops go past the effects.
    pub drum_fx: Arc<Control>,
    /// How many parts the loaded track has, 0 without (Mixxx's name).
    pub stem_count: Arc<Control>,
    /// Hot cues, sync, scratch, slip: see [`crate::perform`].
    pub p: PerfControls,
}

impl DeckControls {
    pub fn new(r: &Registry, group: &str, kind: Kind, orientation: f64) -> Self {
        let first = r.len() as ControlId;
        let ev = |item: &str, b: Behavior, d: f64| r.add(group, item, b, d, true);
        let out = |item: &str| r.add(group, item, Behavior::Plain, 0.0, false);
        let btn = |item: &str| ev(item, Behavior::BUTTON, 0.0);
        let tog = |item: &str| ev(item, Behavior::TOGGLE, 0.0);
        let eq_group = format!("[EqualizerRack1_{group}_Effect1]");
        let qfx_group = format!("[QuickEffectRack1_{group}]");
        // Mixxx's EQ parameters, for its controller scripts. The sound goes by the knob's place:
        // see `dsp::ChannelEq`.
        let eq_knob = Behavior::AudioTaper { min_db: -12.0, max_db: crate::control::ratio2db(4.0), neutral: 0.5 };
        let mut beatloops = Vec::new();
        for b in BEAT_SIZES {
            let n = size_name(b);
            beatloops.push([
                btn(&format!("beatloop_{n}_toggle")),
                btn(&format!("beatloop_{n}_activate")),
                out(&format!("beatloop_{n}_enabled")),
                btn(&format!("beatjump_{n}_forward")),
                btn(&format!("beatjump_{n}_backward")),
            ]);
        }
        let c = DeckControls {
            group: group.to_string(),
            kind,
            first,
            last: first,
            play: tog("play"),
            play_indicator: out("play_indicator"),
            play_latched: out("play_latched"),
            cue_default: btn("cue_default"),
            cue_point: ev("cue_point", Behavior::Plain, -1.0),
            cue_indicator: out("cue_indicator"),
            cue_set: btn("cue_set"),
            cue_goto: btn("cue_goto"),
            cue_gotoandplay: btn("cue_gotoandplay"),
            cue_gotoandstop: btn("cue_gotoandstop"),
            cue_preview: btn("cue_preview"),
            start: btn("start"),
            end: btn("end"),
            start_play: btn("start_play"),
            start_point: ev("rekordcraft_start_point", Behavior::Plain, 0.0),
            start_stop: btn("start_stop"),
            stop: btn("stop"),
            eject: btn("eject"),
            playposition: ev("playposition", Behavior::Pot { min: 0.0, max: 1.0, oob: true }, 0.0),
            duration: out("duration"),
            track_loaded: out("track_loaded"),
            track_samplerate: out("track_samplerate"),
            track_samples: out("track_samples"),
            end_of_track: out("end_of_track"),
            rate: ev("rate", Behavior::Pot { min: -1.0, max: 1.0, oob: true }, 0.0),
            rate_range: ev("rateRange", Behavior::pot(0.01, 4.0), 0.06),
            // As a CDJ and rekordbox (and Mixxx by default): the tempo fader up (rate +1, as
            // the controller scripts send it) is slower, down faster.
            rate_dir: ev("rate_dir", Behavior::Plain, -1.0),
            rate_ratio: ev("rate_ratio", Behavior::Plain, 1.0),
            rate_temp: [btn("rate_temp_down"), btn("rate_temp_down_small"), btn("rate_temp_up"), btn("rate_temp_up_small")],
            rate_perm: [btn("rate_perm_down"), btn("rate_perm_down_small"), btn("rate_perm_up"), btn("rate_perm_up_small")],
            reverse: btn("reverse"),
            fwd: btn("fwd"),
            back: btn("back"),
            keylock: tog("keylock"),
            repeat: tog("repeat"),
            // On from the start, as rekordbox.
            quantize: ev("quantize", Behavior::TOGGLE, 1.0),
            q: crate::quantize::QuantizeControls::new(r),
            bpm: ev("bpm", Behavior::pot(0.0, 300.0), 0.0),
            visual_bpm: out("visual_bpm"),
            file_bpm: out("file_bpm"),
            beat_active: out("beat_active"),
            loop_in: btn("loop_in"),
            loop_out: btn("loop_out"),
            loop_start: ev("loop_start_position", Behavior::Plain, -1.0),
            loop_end: ev("loop_end_position", Behavior::Plain, -1.0),
            loop_enabled: tog("loop_enabled"),
            loop_adjust: out("loop_adjust"),
            reloop_toggle: btn("reloop_toggle"),
            reloop_exit: btn("reloop_exit"),
            reloop_andstop: btn("reloop_andstop"),
            loop_in_goto: btn("loop_in_goto"),
            loop_out_goto: btn("loop_out_goto"),
            loop_halve: btn("loop_halve"),
            loop_double: btn("loop_double"),
            beatloop_size: ev("beatloop_size", Behavior::pot(BEAT_SIZES[0], 512.0), 4.0),
            beatloop_activate: btn("beatloop_activate"),
            beatloop_toggle: btn("beatloop_toggle"),
            beatjump_size: ev("beatjump_size", Behavior::pot(BEAT_SIZES[0], 512.0), 4.0),
            beatjump_forward: btn("beatjump_forward"),
            beatjump_backward: btn("beatjump_backward"),
            beatloops,
            pregain: ev("pregain", Behavior::AudioTaper { min_db: -12.0, max_db: 12.0, neutral: 0.5 }, 1.0),
            auto_gain: r.add(group, "rekordcraft_auto_gain", Behavior::AudioTaper { min_db: -12.0, max_db: 12.0, neutral: 0.5 }, 1.0, false),
            needle_lock: r.add(group, "rekordcraft_needle_lock", Behavior::Plain, 0.0, false),
            vinyl_brake: r.add(group, "rekordcraft_vinyl_brake", Behavior::Plain, 0.0, false),
            vinyl_start: r.add(group, "rekordcraft_vinyl_start", Behavior::Plain, 0.0, false),
            gliding: out("rekordcraft_gliding"),
            glide_speed: out("rekordcraft_glide_speed"),
            auto_loop_beats: r.add(group, "rekordcraft_auto_loop_beats", Behavior::Plain, 0.0, false),
            auto_loop_activate: btn("rekordcraft_auto_loop_activate"),
            auto_loop_toggle: btn("rekordcraft_auto_loop_toggle"),
            volume: ev("volume", Behavior::AudioTaper { min_db: -20.0, max_db: 0.0, neutral: 1.0 }, 1.0),
            mute: ev("mute", Behavior::Button { mode: ButtonMode::PowerWindow, states: 2 }, 0.0),
            orientation: ev("orientation", Behavior::Button { mode: ButtonMode::Toggle, states: 3 }, orientation),
            pfl: tog("pfl"),
            vu_meter: out("vu_meter"),
            vu_meter_left: out("vu_meter_left"),
            vu_meter_right: out("vu_meter_right"),
            peak_indicator: out("peak_indicator"),
            eq: [1, 2, 3].map(|k| r.add(&eq_group, &format!("parameter{k}"), eq_knob, 1.0, false)),
            eq_kill: [1, 2, 3].map(|k| r.add(&eq_group, &format!("button_parameter{k}"), Behavior::TOGGLE, 0.0, false)),
            eq_enabled: r.add(&eq_group, "enabled", Behavior::TOGGLE, 1.0, false),
            eq_mode: r.add("[Master]", "rekordcraft_eq_mode", Behavior::Plain, 0.0, false),
            filter: r.add(&qfx_group, "super1", Behavior::pot(0.0, 1.0), 0.5, false),
            filter_enabled: r.add(&qfx_group, "enabled", Behavior::TOGGLE, 1.0, false),
            stem_mute: if kind == Kind::Deck {
                let stem = |n: usize| r.add(&format!("{}_Stem{n}]", group.trim_end_matches(']')), "mute", Behavior::TOGGLE, 0.0, true);
                vec![stem(4), stem(3), stem(2), stem(1)]
            } else {
                Vec::new()
            },
            stem_iso: if kind == Kind::Deck {
                ["vocal", "inst", "drums"].iter().map(|k| r.add(group, &format!("stem_iso_{k}"), Behavior::pot(0.0, 1.0), 0.5, true)).collect()
            } else {
                Vec::new()
            },
            stem_iso_mode: tog("stem_iso"),
            swap: if kind == Kind::Deck {
                (1..=SLOTS).map(|n| [tog(&format!("drum_swap_{n}_play")), ev(&format!("drum_swap_{n}_gain"), SWAP_GAIN, 1.0), r.add(group, &format!("drum_swap_{n}_position"), Behavior::Plain, -1.0, false)]).collect()
            } else {
                Vec::new()
            },
            swap_gain: ev("drum_swap_gain", SWAP_GAIN, 1.0),
            swap_multi: tog("drum_swap_multi"),
            drum_fx: out("drum_fx"),
            stem_count: out("stem_count"),
            p: PerfControls::new(r, group),
        };
        // Names from before effect racks (Mixxx 1.x), still used by many mappings.
        for (k, item) in ["filterLow", "filterMid", "filterHigh"].iter().enumerate() {
            r.alias(ConfigKey::new(group, *item), c.eq[k].key.clone());
            r.alias(ConfigKey::new(group, format!("{item}Kill")), c.eq_kill[k].key.clone());
        }
        r.alias(ConfigKey::new(group, "filterMed"), c.eq[1].key.clone());
        r.alias(ConfigKey::new(format!("[QuickEffectRack1_{group}_Effect1]"), "enabled"), c.filter_enabled.key.clone());
        DeckControls { last: r.len() as ControlId - 1, ..c }
    }

    pub fn owns(&self, id: ControlId) -> bool {
        (self.first..=self.last).contains(&id)
    }
}

#[derive(Default, Clone, Copy)]
pub struct Scrub {
    pub target: f64,
    vel: f64,
    gain: f32,
}

/// DRUM SWAP's volume knobs: the loop's own level in the middle, up to +9 dB (rekordbox's top was not read out).
const SWAP_GAIN: Behavior = Behavior::AudioTaper { min_db: -20.0, max_db: 9.0, neutral: 0.5 };

/// Commands from the app that are not single control values.
pub enum DeckCmd {
    Load { samples: Arc<Vec<f32>>, rate: u32 },
    Unload,
    /// Seek to a position in source frames.
    Seek(f64),
    /// The cue point in source frames: a command, so that it lands after a `Load` sent before.
    CuePoint(f64),
    BeginScrub,
    ScrubTo(f64),
    EndScrub { play: bool },
    /// Beat positions in source frames (the beat grid), and which are downbeats.
    Beats(Arc<Vec<(f64, bool)>>),
    /// Metronome on beats in source frames; empty turns it off.
    Metronome(Arc<Vec<(f64, bool)>>),
    /// A loop in source frames, or none.
    Loop(Option<(f64, f64)>),
    /// SLICER's loop mode: the range the deck stays in, or none. It is no loop of the track: the
    /// loop controls do not show it, and a loop inside it comes first.
    Range(Option<(f64, f64)>),
    /// A keylock stretcher for a new output sample rate.
    Stretch(Stretch),
    /// The same for the parts that go past the effects.
    StretchPast(Stretch),
    /// The loaded track's parts (they may still be filling), or none.
    Stems(Option<Arc<Stems>>),
    /// A drum loop, made ready for the loaded track, for a DRUM SWAP slot; or none.
    Swap(usize, Option<Loop>),
}

/// Longest input the keylock reads for one buffer: 4096 frames at up to 4× speed, plus some.
const KEYLOCK_MAX_IN: usize = 4096 * 5;

/// Memory the audio thread lets go of; dropped on another thread.
pub enum Garbage {
    Stretch(Stretch),
    Samples(Arc<Vec<f32>>),
    Beats(Arc<Vec<(f64, bool)>>),
    Pattern(Arc<Vec<(u8, f64)>>),
    Stems(Arc<Stems>),
    Voices(Box<crate::fx::Voices>),
}

/// The audio-thread state of a channel.
pub struct Deck {
    pub c: Arc<DeckControls>,
    samples: Arc<Vec<f32>>,
    pub(crate) rate: u32,
    pos: f64,
    pub(crate) playing: bool,
    looping: Option<(f64, f64)>,
    /// See [`DeckCmd::Range`].
    range: Option<(f64, f64)>,
    scrub: Option<Scrub>,
    beats: Arc<Vec<(f64, bool)>>,
    clicks: Arc<Vec<(f64, bool)>>,
    click: Option<(f32, f32, f32)>,
    /// Held cue: playing from the cue point while the button is down.
    cue_held: bool,
    /// Pitch bend of the temp buttons, as a speed offset.
    bend: f64,
    /// fwd/back search speed, 0 when off.
    search: f64,
    /// Gain applied now, eased towards the target so knob moves do not click.
    pregain_now: f32,
    fader_now: f32,
    eq: ChannelEq,
    vu: [f32; 2],
    peak_hold: u32,
    pub(crate) perf: PerfState,
    notices: Arc<ArrayQueue<Notice>>,
    keylock: Keylock,
    stem_mix: StemMix,
    swap: SwapMix,
    /// The drums were muted for a loop (SINGLE) and come back after it.
    swap_cut: bool,
    /// The loops go past the effects now.
    swap_past: bool,
    /// The last buffer had sound past the effects.
    past_used: bool,
    past_eq: ChannelEq,
}

/// Keylock: the track is read at its own speed and stretched in time to the tempo, so the
/// key stays. The deck's position is what is heard; the stretcher reads ahead of it (`read`) by
/// its two latencies (`ahead`, source frames).
struct Keylock {
    stretch: Option<Stretch>,
    /// Interleaved input gathered for one buffer.
    input: Vec<f32>,
    /// What the stretcher gives before it reaches the place to start from.
    skipped: Vec<f32>,
    active: bool,
    read: f64,
    ahead: f64,
    /// Where the deck should be at the next buffer; anything else was a jump.
    expect: f64,
    /// Fractional input frames carried to the next buffer.
    carry: f64,
    /// Transposition now set on the stretcher, semitones.
    key: f32,
    /// The parts past the effects (STEM FX) go through a stretcher of their own, while there
    /// are any and until it has let go of the last of them (`past_tail` frames).
    past: Option<Stretch>,
    past_input: Vec<f32>,
    past_on: bool,
    past_tail: usize,
}

/// A loop in set this recently (seconds of the track) is that of the LOOP IN button held now.
const HOLD_S: f64 = 2.0;

/// Multiply `buf`, and `past` alike, by a gain eased from `now` towards `target`.
fn ramp(buf: &mut [f32], past: Option<&mut [f32]>, now: &mut f32, target: f32, ease: f32) {
    let from = *now;
    for b in [Some(buf), past].into_iter().flatten() {
        *now = from;
        for fr in b.chunks_exact_mut(2) {
            *now += (target - *now) * ease;
            fr[0] *= *now;
            fr[1] *= *now;
        }
    }
}

impl Deck {
    /// `stretch`: the keylock stretcher for the output's sample rate (made off the audio thread).
    pub fn new(c: Arc<DeckControls>, notices: Arc<ArrayQueue<Notice>>, stretch: Option<Stretch>) -> Self {
        // Only the decks have STEMS.
        let past_input = vec![0.0; if c.stem_mute.is_empty() { 0 } else { KEYLOCK_MAX_IN * 2 }];
        Deck {
            c,
            samples: Arc::new(Vec::new()),
            rate: 0,
            pos: 0.0,
            playing: false,
            looping: None,
            range: None,
            scrub: None,
            beats: Arc::new(Vec::new()),
            clicks: Arc::new(Vec::new()),
            click: None,
            cue_held: false,
            bend: 0.0,
            search: 0.0,
            pregain_now: 1.0,
            fader_now: 1.0,
            eq: ChannelEq::new(48_000.0),
            vu: [0.0; 2],
            peak_hold: 0,
            perf: PerfState { sync: SyncState { nudge: 1.0, ..SyncState::default() }, ..PerfState::default() },
            notices,
            keylock: Keylock { stretch, input: vec![0.0; KEYLOCK_MAX_IN * 2], skipped: vec![0.0; KEYLOCK_MAX_IN * 2], active: false, read: 0.0, ahead: 0.0, expect: 0.0, carry: 0.0, key: 0.0, past: None, past_input, past_on: false, past_tail: 0 },
            stem_mix: StemMix::default(),
            swap: SwapMix::default(),
            swap_cut: false,
            swap_past: false,
            past_used: false,
            past_eq: ChannelEq::new(48_000.0),
        }
    }

    // ---- for the performance features and the mixer's sync ----

    pub(crate) fn pos(&self) -> f64 {
        self.pos
    }

    pub(crate) fn looping(&self) -> Option<(f64, f64)> {
        self.looping
    }

    pub(crate) fn jump(&mut self, f: f64) {
        self.pos = f.clamp(0.0, self.frames() as f64);
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.playing
    }

    /// Playing for as long as CUE or a hot cue is held.
    pub(crate) fn previewing(&self) -> bool {
        self.cue_held || self.perf.hot_held.is_some()
    }

    /// Stopped at the track's end.
    pub(crate) fn ended(&self) -> bool {
        !self.playing && self.pos >= self.frames() as f64 - 1.0
    }

    pub(crate) fn set_playing(&mut self, on: bool) {
        self.playing = on && self.loaded();
        self.c.play.publish(self.playing as u8 as f64);
    }

    pub(crate) fn set_loop_pub(&mut self, l: Option<(f64, f64)>) {
        self.set_loop(l, l.is_some());
    }

    pub(crate) fn beatloop_pub(&mut self, beats: f64) {
        self.beatloop(beats, false);
    }

    pub(crate) fn notify(&self, n: Notice) {
        let _ = self.notices.push(n);
    }

    /// Tempo now (BPM), if the track has a grid.
    pub(crate) fn bpm_now(&self) -> Option<f64> {
        let file = self.c.file_bpm.get();
        (self.loaded() && file > 0.0 && self.beats.len() >= 2).then(|| file * self.c.rate_ratio.get())
    }

    /// Whether beat `i` of the grid is a bar's first.
    pub(crate) fn downbeat(&self, i: usize) -> bool {
        self.beats.get(i).is_some_and(|b| b.1)
    }

    /// The position as a fractional beat index.
    pub(crate) fn beat_now(&self) -> Option<f64> {
        self.beat_index(self.pos)
    }

    /// Move so the beat index's fraction becomes `frac`, by the shortest way.
    pub(crate) fn snap_phase(&mut self, frac: f64) {
        let Some(i) = self.beat_index(self.pos) else { return };
        let mut e = frac - i.rem_euclid(1.0);
        if e > 0.5 {
            e -= 1.0;
        } else if e < -0.5 {
            e += 1.0;
        }
        if let Some(p) = self.beat_pos(i + e) {
            self.jump(p);
            if let Some(s) = self.perf.slip_pos.as_mut() {
                *s = p;
            }
        }
    }

    fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    fn loaded(&self) -> bool {
        self.frames() >= 4 && self.rate > 0
    }

    /// Mixxx counts positions in samples of an interleaved stereo stream: frames × 2.
    fn to_samples(f: f64) -> f64 {
        f * 2.0
    }

    pub fn command(&mut self, cmd: DeckCmd, trash: &mut dyn FnMut(Garbage)) {
        match cmd {
            DeckCmd::Load { samples, rate } => {
                self.perf.wait = None;
                self.perf.glide = None;
                self.clear_swaps(trash);
                self.set_stems(None, trash);
                trash(Garbage::Samples(std::mem::replace(&mut self.samples, samples)));
                self.rate = rate;
                self.pos = 0.0;
                self.playing = false;
                self.set_loop(None, false);
                self.scrub = None;
                self.cue_held = false;
                self.c.cue_point.publish(-1.0);
                self.c.loop_start.publish(-1.0);
                self.c.loop_end.publish(-1.0);
                let loaded = self.loaded();
                self.c.track_loaded.publish(loaded as u8 as f64);
                self.c.track_samplerate.publish(f64::from(rate));
                self.c.track_samples.publish(self.samples.len() as f64);
                self.c.duration.publish(if loaded { self.frames() as f64 / f64::from(rate) } else { 0.0 });
            }
            DeckCmd::Unload => {
                self.perf.wait = None;
                self.clear_swaps(trash);
                self.set_stems(None, trash);
                trash(Garbage::Samples(std::mem::take(&mut self.samples)));
                trash(Garbage::Beats(std::mem::take(&mut self.beats)));
                trash(Garbage::Beats(std::mem::take(&mut self.clicks)));
                self.rate = 0;
                self.pos = 0.0;
                self.playing = false;
                self.set_loop(None, false);
                self.scrub = None;
                for c in [&self.c.track_loaded, &self.c.duration, &self.c.track_samplerate, &self.c.track_samples, &self.c.file_bpm, &self.c.bpm] {
                    c.publish(0.0);
                }
                self.c.cue_point.publish(-1.0);
                self.c.loop_start.publish(-1.0);
                self.c.loop_end.publish(-1.0);
            }
            DeckCmd::Seek(f) => {
                self.perf.wait = None;
                self.pos = f.clamp(0.0, self.frames() as f64);
                self.leave_loop_if_outside();
            }
            DeckCmd::CuePoint(f) => self.c.cue_point.publish(if f >= 0.0 { Self::to_samples(f) } else { -1.0 }),
            DeckCmd::BeginScrub => self.scrub = Some(Scrub { target: self.pos, vel: 0.0, gain: 0.0 }),
            DeckCmd::ScrubTo(f) => {
                let max = self.frames() as f64;
                if let Some(s) = self.scrub.as_mut() {
                    s.target = f.clamp(0.0, max);
                }
            }
            DeckCmd::EndScrub { play } => {
                if let Some(s) = self.scrub.take() {
                    self.pos = s.target;
                }
                self.playing = play && self.loaded();
            }
            DeckCmd::Beats(b) => trash(Garbage::Beats(std::mem::replace(&mut self.beats, b))),
            DeckCmd::Metronome(b) => {
                trash(Garbage::Beats(std::mem::replace(&mut self.clicks, b)));
                self.click = None;
            }
            DeckCmd::Loop(l) => self.set_loop(l, l.is_some()),
            DeckCmd::Range(r) => self.range = r.filter(|(a, b)| *b > *a + 1.0),
            // Parts of another track are of no use.
            DeckCmd::Stems(Some(st)) if st.frames() != self.frames() => trash(Garbage::Stems(st)),
            DeckCmd::Stems(st) => self.set_stems(st, trash),
            DeckCmd::StretchPast(st) => {
                self.keylock.past_on = false;
                if let Some(old) = self.keylock.past.replace(st) {
                    trash(Garbage::Stretch(old));
                }
            }
            DeckCmd::Swap(k, audio) if k < SLOTS && !self.c.swap.is_empty() => {
                self.c.swap[k][0].publish(0.0);
                if let Some(old) = self.swap.set(k, audio) {
                    trash(Garbage::Samples(old.samples));
                }
            }
            DeckCmd::Swap(_, audio) => {
                if let Some(a) = audio {
                    trash(Garbage::Samples(a.samples));
                }
            }
            DeckCmd::Stretch(st) => {
                self.keylock.active = false;
                if let Some(old) = self.keylock.stretch.replace(st) {
                    trash(Garbage::Stretch(old));
                }
            }
        }
    }

    fn set_stems(&mut self, st: Option<Arc<Stems>>, trash: &mut dyn FnMut(Garbage)) {
        self.c.stem_count.publish(st.as_ref().map_or(0.0, |s| s.parts() as f64 + 1.0));
        if let Some(old) = std::mem::replace(&mut self.stem_mix.stems, st) {
            trash(Garbage::Stems(old));
        }
    }

    /// Whether the deck has its keylock stretcher.
    #[cfg(test)]
    pub(crate) fn keylock_ready(&self) -> bool {
        self.keylock.stretch.is_some()
    }

    // ---- beat grid ----

    /// The position as a fractional beat index into the grid, extrapolating past its ends.
    pub(crate) fn beat_index(&self, pos: f64) -> Option<f64> {
        let b = &self.beats;
        if b.len() < 2 {
            return None;
        }
        let i = b.partition_point(|(f, _)| *f <= pos).clamp(1, b.len() - 1);
        let (a, z) = (b[i - 1].0, b[i].0);
        Some((i - 1) as f64 + (pos - a) / (z - a).max(1e-9))
    }

    pub(crate) fn beat_pos(&self, idx: f64) -> Option<f64> {
        let b = &self.beats;
        if b.len() < 2 {
            return None;
        }
        let i = (idx.floor().max(0.0) as usize).min(b.len() - 2);
        let (a, z) = (b[i].0, b[i + 1].0);
        Some(a + (idx - i as f64) * (z - a))
    }

    fn set_loop(&mut self, l: Option<(f64, f64)>, enable: bool) {
        self.looping = l.filter(|(a, b)| b > a);
        if let Some((a, b)) = self.looping {
            self.c.loop_start.publish(Self::to_samples(a));
            self.c.loop_end.publish(Self::to_samples(b));
        }
        if !enable {
            self.looping = None;
        }
        if self.looping.is_none() {
            self.c.loop_adjust.publish(0.0);
        }
        self.c.loop_enabled.publish(self.looping.is_some() as u8 as f64);
    }

    /// Jumping out of a playing loop ends it (its markers stay for RELOOP), as in rekordbox.
    fn leave_loop_if_outside(&mut self) {
        if let Some((a, b)) = self.looping {
            if self.pos < a - 1.0 || self.pos > b + 1.0 {
                self.set_loop(None, false);
            }
        }
    }

    /// Where playback turns round: the loop, else SLICER's range.
    fn turn(&self) -> Option<(f64, f64)> {
        self.looping.or(self.range)
    }

    /// A position outside SLICER's range, taken into it at the same distance from its edge, as
    /// rekordbox does.
    pub(crate) fn in_range(&self, pos: f64) -> f64 {
        match self.range {
            Some((a, b)) if pos < a - 1.0 || pos >= b => a + (pos - a).rem_euclid(b - a),
            _ => pos,
        }
    }

    /// The loop markers as frames (they stay set while the loop is off).
    pub(crate) fn loop_markers(&self) -> Option<(f64, f64)> {
        let (a, b) = (self.c.loop_start.get(), self.c.loop_end.get());
        (a >= 0.0 && b > a).then_some((a / 2.0, b / 2.0))
    }

    fn beatloop(&mut self, beats: f64, toggle: bool) {
        if toggle && self.looping.is_some() && self.loop_beats().is_some_and(|n| (n - beats).abs() < 1e-6) {
            self.set_loop(None, false);
            return;
        }
        // From the nearest beat, as rekordbox (a stopped deck shows it best).
        self.beatloop_from(self.loop_start_at(self.pos), beats);
    }

    fn beatloop_from(&mut self, start: f64, beats: f64) {
        let end = self.beat_index(start).and_then(|i| self.beat_pos(i + beats));
        let end = end.unwrap_or_else(|| {
            let bpm = self.c.file_bpm.get();
            let len = if bpm > 0.0 { 60.0 / bpm * f64::from(self.rate) * beats } else { f64::from(self.rate) * beats * 0.5 };
            start + len
        });
        self.c.beatloop_size.publish(beats);
        self.set_loop(Some((start, end)), true);
    }

    fn loop_beats(&self) -> Option<f64> {
        let (a, b) = self.looping?;
        Some(self.beat_index(b)? - self.beat_index(a)?)
    }

    pub(crate) fn beatjump(&mut self, beats: f64) {
        let Some(to) = self.beat_index(self.pos).and_then(|i| self.beat_pos(i + beats)) else {
            let bpm = self.c.file_bpm.get();
            if bpm > 0.0 {
                self.pos = (self.pos + beats * 60.0 / bpm * f64::from(self.rate)).clamp(0.0, self.frames() as f64);
            }
            return;
        };
        let d = to - self.pos;
        self.pos = to.clamp(0.0, self.frames() as f64);
        if let Some((a, b)) = self.looping {
            self.set_loop(Some((a + d, b + d)), true);
        }
    }

    pub(crate) fn speed(&self) -> f64 {
        if self.search != 0.0 {
            return self.search;
        }
        let dir = if self.perf.turned { -1.0 } else { 1.0 };
        dir * ((self.c.rate_ratio.get() + self.bend).max(0.0) * self.perf.sync.nudge + self.nudge_speed())
    }

    fn update_rate_ratio(&self) {
        let r = 1.0 + self.c.rate_dir.get() * self.c.rate_range.get() * self.c.rate.get();
        self.c.rate_ratio.publish(r);
    }

    /// React to a control written by the GUI or a controller.
    pub fn event(&mut self, id: ControlId, v: f64) {
        let c = self.c.clone();
        let c = &*c;
        let on = v != 0.0;
        let max = self.frames() as f64;
        if self.perf_event(id, v) {
            self.c.play.publish(self.playing as u8 as f64);
            return;
        }
        if let Some(k) = c.swap.iter().position(|s| s[0].id == id) {
            self.swap_event(k, on);
        } else if id == c.swap_multi.id {
            self.stop_swaps();
        } else if id == c.play.id {
            if on && !self.loaded() {
                c.play.publish(0.0);
            } else {
                if on && !self.playing && c.p.sync_enabled.get_bool() {
                    self.perf.sync.snap = true;
                }
                // PLAY while CUE or a hot cue is held (the deck previews) keeps it playing
                // after the release, as on a CDJ; a toggling PLAY button writes 0 then.
                let previewing = self.cue_held || self.perf.hot_held.is_some();
                let was = self.playing;
                self.playing = on || previewing;
                if self.playing != was {
                    self.glide_from();
                }
                self.cue_held = false;
                if let Some(i) = self.perf.hot_held.take() {
                    c.p.hotcues[i].enabled.publish(1.0);
                }
            }
        } else if id == c.cue_default.id {
            self.cue_cdj(on);
        } else if id == c.cue_set.id && on {
            let at = self.quantized(self.pos);
            c.cue_point.publish(Self::to_samples(at));
            self.notify(Notice::CuePoint(at));
        } else if id == c.cue_point.id {
            // Written directly: nothing more to do.
        } else if (id == c.cue_goto.id || id == c.cue_gotoandplay.id || id == c.cue_gotoandstop.id) && on {
            let cue = c.cue_point.get();
            if cue >= 0.0 {
                self.pos = cue / 2.0;
            }
            if id == c.cue_gotoandplay.id {
                self.playing = self.loaded();
            } else if id == c.cue_gotoandstop.id {
                self.playing = false;
            }
        } else if id == c.cue_preview.id {
            if on && !self.playing {
                self.cue_held = true;
                self.playing = self.loaded();
            } else if !on && self.cue_held {
                self.cue_held = false;
                self.playing = false;
                let cue = c.cue_point.get();
                if cue >= 0.0 {
                    self.pos = cue / 2.0;
                }
            }
        } else if (id == c.start.id || id == c.start_play.id || id == c.start_stop.id) && on {
            self.pos = (c.start_point.get().max(0.0) / 1000.0 * f64::from(self.rate)).min((max - 1.0).max(0.0));
            if id == c.start_play.id {
                self.playing = self.loaded();
            } else if id == c.start_stop.id {
                self.playing = false;
            }
        } else if id == c.end.id && on {
            self.pos = (max - 1.0).max(0.0);
        } else if id == c.stop.id && on {
            self.playing = false;
        } else if id == c.playposition.id {
            if !(self.playing && c.needle_lock.get_bool()) {
                self.perf.wait = None;
                self.pos = (v * max).clamp(0.0, max);
                self.leave_loop_if_outside();
            }
        } else if id == c.rate.id || id == c.rate_range.id || id == c.rate_dir.id {
            self.update_rate_ratio();
        } else if id == c.rate_ratio.id {
            let range = c.rate_range.get().max(1e-6);
            c.rate.publish(c.rate_dir.get() * (v - 1.0) / range);
        } else if let Some(i) = c.rate_temp.iter().position(|x| x.id == id) {
            let pct = if i % 2 == 0 { RATE_TEMP.0 } else { RATE_TEMP.1 };
            let sign = if i < 2 { -1.0 } else { 1.0 };
            self.bend = if on { sign * pct / 100.0 } else { 0.0 };
        } else if let Some(i) = c.rate_perm.iter().position(|x| x.id == id) {
            if on {
                let pct = if i % 2 == 0 { RATE_PERM.0 } else { RATE_PERM.1 };
                let sign = if i < 2 { -1.0 } else { 1.0 };
                let r = c.rate.get() + c.rate_dir.get() * sign * pct / (100.0 * c.rate_range.get().max(1e-6));
                c.rate.publish(r.clamp(-1.0, 1.0));
                self.update_rate_ratio();
            }
        } else if id == c.fwd.id || id == c.back.id {
            self.search = if on { if id == c.fwd.id { SEARCH_SPEED } else { -SEARCH_SPEED } } else { 0.0 };
        } else if id == c.bpm.id {
            let file = c.file_bpm.get();
            if file > 0.0 && v > 0.0 {
                c.rate_ratio.publish(v / file);
                let range = c.rate_range.get().max(1e-6);
                c.rate.publish(c.rate_dir.get() * (v / file - 1.0) / range);
            }
        } else if (id == c.loop_in.id || id == c.loop_out.id) && on && self.looping.is_some() {
            // During a loop: adjust that point with the jog; pressed again, done.
            let which = if id == c.loop_in.id { 1.0 } else { 2.0 };
            c.loop_adjust.publish(if c.loop_adjust.get() == which { 0.0 } else { which });
        } else if id == c.loop_in.id && on {
            // A new loop in; the old loop is gone. It is also the cue point (a CDJ's real-time
            // cue), so CUE goes back to it.
            let a = self.quantized(self.pos);
            c.loop_start.publish(Self::to_samples(a));
            c.loop_end.publish(-1.0);
            self.set_loop(None, false);
            c.cue_point.publish(Self::to_samples(a));
            self.notify(Notice::CuePoint(a));
        } else if id == c.loop_out.id && on {
            let a = c.loop_start.get() / 2.0;
            let b = self.quantized(self.pos);
            if a >= 0.0 && b > a {
                self.set_loop(Some((a, b)), true);
            }
        } else if id == c.loop_start.id || id == c.loop_end.id {
            if self.looping.is_some() {
                self.looping = self.loop_markers();
            }
        } else if id == c.loop_enabled.id {
            let m = self.loop_markers();
            self.set_loop(m, on);
        } else if (id == c.reloop_toggle.id || id == c.reloop_exit.id || id == c.reloop_andstop.id) && on {
            if self.looping.is_some() && id != c.reloop_andstop.id {
                self.set_loop(None, false);
            } else if let Some((a, b)) = self.loop_markers() {
                // Back to the loop in and looping, as a CDJ's RELOOP; playing with Q on, in time.
                if id == c.reloop_andstop.id {
                    self.set_loop(Some((a, b)), true);
                    self.pos = a;
                    self.playing = false;
                } else {
                    self.launch(Wait::Reloop);
                }
            }
        } else if (id == c.loop_in_goto.id || id == c.loop_out_goto.id) && on {
            if id == c.loop_in_goto.id {
                self.launch(Wait::LoopIn);
            } else if let Some((_, b)) = self.loop_markers() {
                self.pos = b;
            }
        } else if (id == c.loop_halve.id || id == c.loop_double.id) && on {
            // Without a playing loop only the size changes; the stored loop stays as it is.
            if let Some((a, b)) = self.looping {
                let n = self.beat_index(b).zip(self.beat_index(a)).map(|(z, s)| z - s);
                let half = id == c.loop_halve.id;
                let end = match n.and_then(|n| self.beat_index(a).and_then(|s| self.beat_pos(s + if half { n / 2.0 } else { n * 2.0 }))) {
                    Some(e) => e,
                    None => a + (b - a) * if half { 0.5 } else { 2.0 },
                };
                if let Some(n) = n {
                    c.beatloop_size.publish(if half { n / 2.0 } else { n * 2.0 });
                } else {
                    c.beatloop_size.publish(c.beatloop_size.get() * if half { 0.5 } else { 2.0 });
                }
                let enable = self.looping.is_some();
                self.set_loop(Some((a, end)), true);
                if !enable {
                    self.set_loop(None, false);
                    c.loop_end.publish(Self::to_samples(end));
                }
            } else {
                let s = c.beatloop_size.get() * if id == c.loop_halve.id { 0.5 } else { 2.0 };
                c.beatloop_size.publish(s.clamp(BEAT_SIZES[0], 512.0));
            }
        } else if (id == c.auto_loop_activate.id || id == c.auto_loop_toggle.id) && on {
            let n = c.auto_loop_beats.get();
            let n = if n > 0.0 { n } else { c.beatloop_size.get() };
            // LOOP IN held down: its press set the loop in, and the controller reports the hold only
            // half a second or so later. The loop starts at that point, not where the deck is now.
            let a = c.loop_start.get() / 2.0;
            let since = (self.pos - a).abs() / f64::from(self.rate.max(1));
            if self.looping.is_none() && a >= 0.0 && c.loop_end.get() < 0.0 && since < HOLD_S {
                self.beatloop_from(a, n);
            } else {
                self.beatloop(n, id == c.auto_loop_toggle.id);
            }
        } else if (id == c.beatloop_activate.id || id == c.beatloop_toggle.id) && on {
            let n = c.beatloop_size.get();
            self.beatloop(n, id == c.beatloop_toggle.id);
        } else if id == c.beatjump_forward.id && on {
            self.beatjump(c.beatjump_size.get());
        } else if id == c.beatjump_backward.id && on {
            self.beatjump(-c.beatjump_size.get());
        } else if let Some((i, k)) = c.beatloops.iter().enumerate().find_map(|(i, a)| a.iter().position(|x| x.id == id).map(|k| (i, k))) {
            let n = BEAT_SIZES[i];
            match k {
                0 if on => self.beatloop(n, true),
                1 if on => self.beatloop(n, false),
                3 if on => self.beatjump(n),
                4 if on => self.beatjump(-n),
                _ => {}
            }
        } else if id == c.eject.id && on {
            // The app owns loading: it sees `eject` and unloads.
            self.playing = false;
        }
        self.c.play.publish(self.playing as u8 as f64);
    }

    /// PLAY/PAUSE was pressed (`playing` is what it is now): Vinyl Speed Adjust stops or starts the
    /// deck like a platter. A deck that follows another in sync starts at once, or it would come
    /// in behind the beat.
    fn glide_from(&mut self) {
        let from = self.perf.glide.take().map(|g| g.speed);
        let p = &self.c.p;
        let follows = p.sync_enabled.get_bool() && !p.sync_leader.get_bool();
        let ms = if self.playing { self.c.vinyl_start.get() } else { self.c.vinyl_brake.get() };
        if ms < 2.0 || self.scrub.is_some() || self.search != 0.0 || p.scratch2_enable.get_bool() || (self.playing && follows) {
            return;
        }
        let speed = from.unwrap_or_else(|| if self.playing { 0.0 } else { self.speed() });
        self.perf.glide = Some(Glide { speed, playing: self.playing, pos: self.pos });
    }

    /// The speeds at the start and the end of a buffer of `ms` while the deck stops or starts, in
    /// a straight line as rekordbox's; None once it is there, or something else moved the deck.
    fn glide_step(&mut self, ms: f64) -> Option<(f64, f64)> {
        let g = self.perf.glide?;
        let target = if self.playing { self.speed() } else { 0.0 };
        let time = if self.playing { self.c.vinyl_start.get() } else { self.c.vinyl_brake.get() };
        // A stopping deck that was put elsewhere (CUE, a jump, a load) stands there.
        let moved = !self.playing && g.pos != self.pos;
        if g.playing != self.playing || moved || g.speed == target || time < 2.0 || self.scrub.is_some() || self.search != 0.0 {
            self.perf.glide = None;
            return None;
        }
        let by = ms / time;
        let to = g.speed + (target - g.speed).clamp(-by, by);
        self.perf.glide = Some(Glide { speed: to, ..g });
        Some((g.speed, to))
    }

    /// CUE as on a CDJ: while playing, back to the cue point and stop; stopped on the cue
    /// point, play while held; stopped elsewhere, set the cue point here.
    fn cue_cdj(&mut self, pressed: bool) {
        self.perf.glide = None;
        let cue = self.c.cue_point.get() / 2.0;
        if pressed {
            if !self.loaded() {
                return;
            }
            // The jog holds the track (vinyl mode): it stands under the hand, so CUE sets the
            // cue point there and the deck stays paused when let go, as on a CDJ.
            let held = self.playing && !self.cue_held && self.c.p.scratch2_enable.get_bool();
            if held {
                self.playing = false;
                let at = self.quantized(self.pos);
                self.c.cue_point.publish(Self::to_samples(at));
                self.notify(Notice::CuePoint(at));
                self.pos = at;
            } else if self.playing && !self.cue_held {
                self.playing = false;
                if cue >= 0.0 {
                    self.pos = cue;
                }
            } else if cue >= 0.0 && (self.pos - cue).abs() < f64::from(self.rate) * 0.01 {
                self.cue_held = true;
                self.playing = true;
            } else {
                let at = self.quantized(self.pos);
                self.c.cue_point.publish(Self::to_samples(at));
                self.notify(Notice::CuePoint(at));
                self.pos = at;
            }
        } else if self.cue_held {
            self.cue_held = false;
            // Play was pressed while holding: keep playing.
            if self.c.play_latched.get_bool() {
                self.c.play_latched.publish(0.0);
            } else {
                self.playing = false;
                if cue >= 0.0 {
                    self.pos = cue;
                }
            }
        }
    }

    /// Render `out.len() / 2` stereo frames at `out_rate` (pre-fader): what goes through the
    /// effects into `out`, the parts that go past them (those not in `fx`, STEM FX) into `past`.
    /// Whether `past` holds anything.
    pub fn render(&mut self, out: &mut [f32], past: &mut [f32], out_rate: u32, click: (f32, f32, f32), fx: [bool; 4]) -> bool {
        out.fill(0.0);
        self.begin_swaps(out.len() / 2, out_rate);
        self.begin_stems(fx, out_rate);
        // The sound left in the stretcher still has to come out.
        let used = self.loaded() && (self.stem_mix.split() || self.keylock.past_on);
        let was = std::mem::replace(&mut self.past_used, used);
        if self.past_used {
            past.fill(0.0);
            if !was {
                self.past_eq = self.eq.silent();
            }
        }
        if self.loaded() {
            self.render_track(out, past, out_rate, click);
        }
        self.past_used
    }

    /// DRUM SWAP before a buffer: loops start and stop, and the track's drums with them.
    fn begin_swaps(&mut self, frames: usize, out_rate: u32) {
        if self.c.swap.is_empty() {
            return;
        }
        if !self.playing {
            // Nothing left to fade in when it plays again.
            if self.swap.any_active() {
                self.stop_swaps();
            }
            self.swap.silence();
        }
        let drums = &self.c.stem_mute[crate::stems::DRUMS];
        if self.swap_cut && !drums.get_bool() {
            // Turned on again by hand: they take over from the loop.
            self.swap_cut = false;
            self.stop_swaps();
        }
        if self.swap.any_active() {
            let turning = self.perf.turned || self.search < 0.0;
            // A loop set by hand off the beat (Q off): there is no beat to keep to.
            let odd = self.loop_beats().is_some_and(|n| (n * 32.0 - (n * 32.0).round()).abs() > 0.05);
            if turning || (odd && !self.c.quantize.get_bool()) {
                self.stop_swaps();
            }
        }
        let own = self.c.swap_gain.get() * f64::from(crate::stems::iso_gain(self.c.stem_iso[2].get()));
        let gains = std::array::from_fn(|k| (own * self.c.swap[k][1].get()) as f32);
        // During a loop of a part of a beat it runs on by itself.
        let short = self.loop_beats().is_some_and(|n| (n - n.round()).abs() > 0.01 || n < 0.99);
        // The loops go in with the track where it is read.
        let phase = self.beat_index(self.read_pos()).filter(|_| !short && self.scrub.is_none()).map(|i| i.rem_euclid(1.0));
        let step = f64::from(self.rate) / f64::from(out_rate) * self.speed();
        if let Some(k) = self.swap.begin(gains, phase, frames as f64 * step, self.rate, out_rate) {
            if !self.c.swap_multi.get_bool() {
                for j in (0..SLOTS).filter(|j| *j != k) {
                    if self.swap.position(j) < 0.0 {
                        continue;
                    }
                    self.swap.stop(j);
                    self.c.swap[j][0].publish(0.0);
                }
                let drums = &self.c.stem_mute[crate::stems::DRUMS];
                if !drums.get_bool() {
                    drums.publish(1.0);
                    self.swap_cut = true;
                }
            }
        }
        if self.swap_cut && !self.swap.any_active() {
            self.c.stem_mute[crate::stems::DRUMS].publish(0.0);
            self.swap_cut = false;
        }
    }

    /// Every DRUM SWAP loop off, and the track's drums back.
    fn stop_swaps(&mut self) {
        if self.playing {
            (0..self.c.swap.len()).for_each(|k| self.swap.stop(k));
        } else {
            self.swap.silence();
        }
        for s in &self.c.swap {
            s[0].publish(0.0);
        }
        if std::mem::take(&mut self.swap_cut) {
            self.c.stem_mute[crate::stems::DRUMS].publish(0.0);
        }
    }

    /// Another track (or none): the loops were made ready for the old one.
    fn clear_swaps(&mut self, trash: &mut dyn FnMut(Garbage)) {
        self.stop_swaps();
        self.swap.silence();
        for old in (0..SLOTS).filter_map(|k| self.swap.set(k, None)) {
            trash(Garbage::Samples(old.samples));
        }
    }

    /// A DRUM SWAP slot's play control.
    fn swap_event(&mut self, k: usize, on: bool) {
        if !on {
            self.swap.stop(k);
            return;
        }
        let phase = self.beat_index(self.read_pos()).filter(|_| self.playing && !self.perf.turned).map(|i| i.rem_euclid(1.0));
        if !phase.is_some_and(|p| self.swap.start(k, p)) {
            self.c.swap[k][0].publish(0.0);
            return;
        }
        self.c.swap[k][0].publish(1.0);
        if self.c.swap_multi.get_bool() {
            // A slot plays in one bank at a time.
            let other = (k + SLOTS / 2) % SLOTS;
            self.swap.stop(other);
            self.c.swap[other][0].publish(0.0);
        } else {
            // Another one still waiting for the beat gives way.
            for j in (0..SLOTS).filter(|j| *j != k) {
                if !self.swap.active(j) || self.swap.position(j) >= 0.0 {
                    continue;
                }
                self.swap.stop(j);
                self.c.swap[j][0].publish(0.0);
            }
        }
    }

    /// The deck's sound where it is, about to move on by `step` track frames: what goes through
    /// the effects and what goes past them.
    #[inline]
    fn frame(&mut self, samples: &[f32], step: f64) -> [(f32, f32); 2] {
        let [mut fx, mut past] = self.stem_mix.apply(interp(samples, self.pos), self.pos);
        let (l, r) = self.swap.next(step);
        if (l, r) != (0.0, 0.0) {
            let share = if self.swap_past { 0.0 } else { self.stem_mix.drums_fx() };
            fx = (fx.0 + l * share, fx.1 + r * share);
            past = (past.0 + l * (1.0 - share), past.1 + r * (1.0 - share));
        }
        [fx, past]
    }

    fn begin_stems(&mut self, fx: [bool; 4], out_rate: u32) {
        let gains = std::array::from_fn(|k| {
            let knob = [0, 1, 1, 2][k];
            match (self.c.stem_mute.get(k), self.c.stem_iso.get(knob)) {
                (Some(m), Some(v)) if !m.get_bool() => crate::stems::iso_gain(v.get()),
                (Some(_), _) => 0.0,
                _ => 1.0,
            }
        });
        self.stem_mix.begin(gains, fx, out_rate);
        self.swap_past = self.stem_mix.split() && self.c.drum_fx.get_bool() && self.c.swap_multi.get_bool();
    }

    fn render_track(&mut self, out: &mut [f32], past: &mut [f32], out_rate: u32, click: (f32, f32, f32)) {
        let frames = self.frames();
        let step = f64::from(self.rate) / f64::from(out_rate);
        let samples_arc = self.samples.clone();
        let samples = &*samples_arc;
        if let Some(mut sc) = self.scrub {
            // Follow the target like a platter under a hand: the speed eases towards the
            // one that would reach the target in ~25 ms.
            let lag = f64::from(out_rate) * 0.025;
            let ease = 1.0 - (-1.0 / (f64::from(out_rate) * 0.008)).exp();
            for (o, q) in out.chunks_exact_mut(2).zip(past.chunks_exact_mut(2)) {
                let want = ((sc.target - self.pos) / lag).clamp(-8.0 * step, 8.0 * step);
                sc.vel += (want - sc.vel) * ease;
                self.pos = (self.pos + sc.vel).clamp(0.0, (frames - 3) as f64);
                let speed = (sc.vel / step).abs() as f32;
                sc.gain += ((speed * 3.0).min(1.0) - sc.gain) * 0.01;
                let [(l, r), (pl, pr)] = self.frame(samples, sc.vel);
                o[0] = l * sc.gain;
                o[1] = r * sc.gain;
                if self.past_used {
                    q[0] = pl * sc.gain;
                    q[1] = pr * sc.gain;
                }
            }
            self.scrub = Some(sc);
            return;
        }
        let n = out.len() / 2;
        let manual = self.manual_speed(self.playing);
        let normal = if self.playing { step * self.c.rate_ratio.get() * n as f64 } else { 0.0 };
        self.slip_tick(normal);
        if self.looping.is_none() {
            self.pos = self.in_range(self.pos);
        }
        let glide = if manual.is_some() {
            self.perf.glide = None;
            None
        } else {
            self.glide_step(n as f64 * 1000.0 / f64::from(out_rate))
        };
        let speed = match manual.or(glide.map(|g| g.0)) {
            Some(s) => s,
            None if self.playing => self.speed(),
            None => {
                self.perf.motion_gain = 0.0;
                self.keylock_off();
                return;
            }
        };
        let pitch = self.c.p.pitch_adjust.get();
        let stretched = (self.c.keylock.get_bool() && (speed - 1.0).abs() > 1e-4) || pitch != 0.0;
        let keylock = stretched && manual.is_none() && glide.is_none() && self.search == 0.0 && speed > 0.0 && self.keylock.stretch.is_some();
        if keylock {
            if let Some(heard) = self.render_keylock(out, past, step, speed) {
                self.mix_clicks(out, heard, step * speed, out_rate, click);
            }
            return;
        }
        self.keylock_off();
        // While it stops or starts the speed changes from frame to frame.
        let accel = glide.map_or(0.0, |(from, to)| step * (to - from) / n as f64);
        let mut step = step * speed;
        // Moved by hand (scratch, jog on a stopped deck): fade with the platter's speed. Stopping
        // or starting, only close to standing still.
        let motion = manual.map(|s| ((s.abs() * 3.0).min(1.0)) as f32).or(glide.map(|(_, to)| ((to.abs() * 20.0).min(1.0)) as f32));
        if glide.is_some_and(|(from, _)| from.abs() > 0.9) {
            self.perf.motion_gain = 1.0;
        }
        let clicks = self.clicks.clone();
        let mut next_click = clicks.partition_point(|(f, _)| *f < self.pos);
        let (hi, lo, cgain) = click;
        let click_step = std::f32::consts::TAU / out_rate as f32;
        let click_decay = (-1.0 / (out_rate as f32 * 0.012)).exp();
        for (o, q) in out.chunks_exact_mut(2).zip(past.chunks_exact_mut(2)) {
            if let Some((a, b)) = self.turn() {
                if step > 0.0 && self.pos >= b {
                    self.pos = a + (self.pos - b) % (b - a);
                    next_click = clicks.partition_point(|(f0, _)| *f0 < self.pos);
                } else if step < 0.0 && self.pos < a {
                    self.pos = b - (a - self.pos) % (b - a);
                }
            }
            if step > 0.0 && manual.is_none() && self.pos >= (frames - 3) as f64 && self.c.repeat.get_bool() {
                self.pos = 0.0;
                next_click = 0;
            }
            if self.pos >= (frames - 3) as f64 || self.pos < 0.0 {
                if step >= 0.0 && manual.is_none() && self.playing {
                    self.playing = false;
                    self.c.end_of_track.publish(1.0);
                }
                self.pos = self.pos.clamp(0.0, (frames - 3) as f64);
                break;
            }
            let [(mut l, mut r), (mut pl, mut pr)] = self.frame(samples, step);
            if let Some((at, down)) = clicks.get(next_click) {
                if *at < self.pos + step {
                    self.click = Some((0.0, if *down { hi } else { lo }, cgain));
                    next_click += 1;
                }
            }
            if let Some((ph, hz, g)) = self.click {
                let v = ph.sin() * g;
                l += v;
                r += v;
                self.click = (g > 0.002).then_some((ph + hz * click_step, hz, g * click_decay));
            }
            if let Some(m) = motion {
                self.perf.motion_gain += (m - self.perf.motion_gain) * 0.01;
                l *= self.perf.motion_gain;
                r *= self.perf.motion_gain;
                pl *= self.perf.motion_gain;
                pr *= self.perf.motion_gain;
            }
            o[0] = l;
            o[1] = r;
            if self.past_used {
                q[0] = pl;
                q[1] = pr;
            }
            self.pos += step;
            step += accel;
        }
        if let Some(g) = self.perf.glide.as_mut() {
            g.pos = self.pos;
        }
    }

    /// Leave keylock (stopped, or back to plain resampling).
    fn keylock_off(&mut self) {
        self.keylock.past_on = false;
        self.keylock.active = false;
    }

    /// Where the sound is read now: ahead of `pos` while the stretcher runs, unless the deck
    /// has just jumped.
    fn read_pos(&self) -> f64 {
        if self.keylock.active && self.pos == self.keylock.expect {
            self.keylock.read
        } else {
            self.pos
        }
    }

    /// A position played past the loop's end, or the track's when it repeats, is back inside.
    fn wrapped(&self, mut pos: f64) -> f64 {
        if let Some((a, b)) = self.turn() {
            if pos >= b {
                pos = a + (pos - b) % (b - a);
            }
        }
        let end = self.frames() as f64 - 3.0;
        if pos >= end && self.c.repeat.get_bool() {
            pos = (pos - end) % end;
        }
        pos
    }

    /// Whether the stretcher, now reading at `read`, has read just what is to be heard next: no
    /// loop was set, changed or left that it has read past.
    fn read_ahead_holds(&self, read: f64, ahead: f64, step: f64) -> bool {
        let end = self.frames() as f64 - 3.0;
        let off = (self.wrapped(read) - self.wrapped(self.pos + ahead).min(end)).abs();
        let near = |d: f64| d.abs() <= 2.0 * step + 1.0;
        // One of the two may be just before the turn, the other just after.
        near(off) || self.turn().is_some_and(|(a, b)| near(off - (b - a))) || (self.c.repeat.get_bool() && near(off - end))
    }

    /// Read `count` frames of the track into the stretcher's input, looping as playback does,
    /// from `pos` on, which moves along; silence after the end.
    fn gather(&mut self, samples: &[f32], count: usize, step: f64, input: &mut [f32], past: &mut [f32]) {
        let end = self.frames() as f64 - 3.0;
        for i in 0..count {
            self.pos = self.wrapped(self.pos);
            let [(l, r), (pl, pr)] = if self.pos < end { self.frame(samples, step) } else { Default::default() };
            input[i * 2] = l;
            input[i * 2 + 1] = r;
            if !past.is_empty() {
                past[i * 2] = pl;
                past[i * 2 + 1] = pr;
            }
            if self.pos < end {
                self.pos += step;
            }
        }
    }

    /// Render with keylock: read the track at its own speed (`step`: source frames per output
    /// frame at speed 1), `speed` times as many frames as `out` holds, and stretch them to fit.
    /// Returns where in the track the first frame of `out` is heard, or None if nothing was
    /// rendered.
    fn render_keylock(&mut self, out: &mut [f32], past: &mut [f32], step: f64, speed: f64) -> Option<f64> {
        let n = out.len() / 2;
        let samples = self.samples.clone();
        let mut kl = std::mem::replace(&mut self.keylock, Keylock { stretch: None, input: Vec::new(), skipped: Vec::new(), active: false, read: 0.0, ahead: 0.0, expect: 0.0, carry: 0.0, key: 0.0, past: None, past_input: Vec::new(), past_on: false, past_tail: 0 });
        let Some(st) = kl.stretch.as_mut() else {
            self.keylock = kl;
            return None;
        };
        // Key: with keylock the stretcher keeps it; `pitch_adjust` moves it by semitones.
        let pitch = self.c.p.pitch_adjust.get() as f32;
        let key = if self.c.keylock.get_bool() { pitch } else { pitch + 12.0 * speed.log2() as f32 };
        if key != kl.key {
            st.set_transpose_factor_semitones(key, None);
            if let Some(ps) = kl.past.as_mut() {
                ps.set_transpose_factor_semitones(key, None);
            }
            kl.key = key;
        }
        let split = self.stem_mix.split();
        // A frame that goes in is heard after both latencies: the first in frames of the input,
        // the second in frames of the output.
        let (lat_in, lat_out) = (st.input_latency().min(KEYLOCK_MAX_IN), st.output_latency().min(KEYLOCK_MAX_IN));
        let ahead = (lat_in as f64 + lat_out as f64 * speed) * step;
        let follows = kl.active && self.pos == kl.expect;
        self.pos = self.wrapped(self.pos);
        let heard = self.pos;
        if !(follows && self.read_ahead_holds(kl.read, kl.ahead, step)) {
            // Started, or the deck jumped: start the stretcher over, filled with the sound around
            // this place, and pass over what it gives before it gets there.
            st.reset();
            let before = (lat_in * 3 / 2).min(KEYLOCK_MAX_IN - lat_in);
            for i in 0..before {
                let at = heard - (before - i) as f64 * step;
                let [(l, r), (pl, pr)] = if at >= 0.0 { self.stem_mix.apply(interp(&samples, at), at) } else { Default::default() };
                kl.input[i * 2] = l;
                kl.input[i * 2 + 1] = r;
                if !kl.past_input.is_empty() {
                    kl.past_input[i * 2] = pl;
                    kl.past_input[i * 2 + 1] = pr;
                }
            }
            let rest = if kl.past_input.is_empty() { 0 } else { before * 2 };
            self.gather(&samples, lat_in, step, &mut kl.input[before * 2..], &mut kl.past_input[rest..]);
            let filled = before + lat_in;
            st.seek(&kl.input[..filled * 2], speed);
            kl.past_on = false;
            if let Some(ps) = kl.past.as_mut().filter(|_| split) {
                ps.reset();
                ps.set_transpose_factor_semitones(key, None);
                ps.seek(&kl.past_input[..filled * 2], speed);
                kl.past_on = true;
            }
            let m = ((lat_out as f64 * speed).round() as usize).min(KEYLOCK_MAX_IN);
            self.gather(&samples, m, step, &mut kl.input, &mut kl.past_input);
            st.process(&kl.input[..m * 2], &mut kl.skipped[..lat_out * 2]);
            if let Some(ps) = kl.past.as_mut().filter(|_| kl.past_on) {
                ps.process(&kl.past_input[..m * 2], &mut kl.skipped[..lat_out * 2]);
            }
            kl.read = self.pos;
            kl.ahead = ahead;
            kl.active = true;
            kl.carry = 0.0;
        }
        if let Some(ps) = kl.past.as_mut().filter(|_| split && !kl.past_on) {
            // Parts leave the effects while playing: they fade in from silence there.
            let latency = ps.input_latency().min(KEYLOCK_MAX_IN);
            kl.past_input[..latency * 2].fill(0.0);
            ps.reset();
            ps.set_transpose_factor_semitones(key, None);
            ps.seek(&kl.past_input[..latency * 2], speed);
            kl.past_on = true;
        }
        let want = n as f64 * speed + kl.carry;
        let m = (want.floor() as usize).min(KEYLOCK_MAX_IN);
        kl.carry = want - m as f64;
        self.pos = kl.read;
        self.gather(&samples, m, step, &mut kl.input, &mut kl.past_input);
        kl.read = self.pos;
        if split && kl.past.is_none() {
            // No stretcher for them yet: everything through the effects rather than lost.
            for (o, p) in kl.input[..m * 2].iter_mut().zip(&kl.past_input) {
                *o += p;
            }
        }
        st.process(&kl.input[..m * 2], &mut *out);
        if let Some(ps) = kl.past.as_mut().filter(|_| kl.past_on) {
            ps.process(&kl.past_input[..m * 2], &mut *past);
            kl.past_tail = if split { ps.input_latency() + ps.output_latency() } else { kl.past_tail.saturating_sub(n) };
            kl.past_on = kl.past_tail > 0;
        }
        // A new speed is heard after the output latency: the distance changes over that time.
        let change = (ahead - kl.ahead) * (n as f64 / lat_out.max(1) as f64).min(1.0);
        kl.ahead += change;
        self.pos = self.wrapped(heard + (n as f64 * speed * step - change).max(0.0));
        let end = self.frames() as f64 - 3.0;
        if self.pos >= end {
            self.pos = end;
            self.playing = false;
            self.c.end_of_track.publish(1.0);
            kl.active = false;
        }
        kl.expect = self.pos;
        self.keylock = kl;
        Some(heard)
    }

    /// Add the metronome to stretched (keylock) output: `heard` is the track position of the
    /// first frame of `out`, `step` how far each output frame moves it. Plain playback mixes
    /// the clicks while it reads the track, in [`Deck::render`].
    fn mix_clicks(&mut self, out: &mut [f32], heard: f64, step: f64, out_rate: u32, click: (f32, f32, f32)) {
        let clicks = self.clicks.clone();
        if clicks.is_empty() && self.click.is_none() {
            return;
        }
        let wrap = |pos: f64, looping: Option<(f64, f64)>| match looping {
            Some((a, b)) if b > a && pos >= b => a + (pos - b) % (b - a),
            _ => pos,
        };
        let mut pos = wrap(heard, self.turn());
        let mut next_click = clicks.partition_point(|(f, _)| *f < pos);
        let (hi, lo, cgain) = click;
        let click_step = std::f32::consts::TAU / out_rate as f32;
        let click_decay = (-1.0 / (out_rate as f32 * 0.012)).exp();
        for o in out.chunks_exact_mut(2) {
            let wrapped = wrap(pos, self.turn());
            if wrapped < pos {
                pos = wrapped;
                next_click = clicks.partition_point(|(f, _)| *f < pos);
            }
            if let Some((at, down)) = clicks.get(next_click) {
                if *at < pos + step {
                    self.click = Some((0.0, if *down { hi } else { lo }, cgain));
                    next_click += 1;
                }
            }
            if let Some((ph, hz, g)) = self.click {
                let v = ph.sin() * g;
                o[0] += v;
                o[1] += v;
                self.click = (g > 0.002).then_some((ph + hz * click_step, hz, g * click_decay));
            }
            pos += step;
        }
    }

    /// The channel strip before the fader: pregain and EQ (the decks' CFX follows it, in the
    /// engine). What PFL hears. `flat`: a mixer outside has the knobs; Auto Gain stays.
    pub fn strip(&mut self, buf: &mut [f32], mut past: Option<&mut [f32]>, out_rate: u32, flat: bool) {
        let rate = f64::from(out_rate);
        let ease = 1.0 - (-1.0 / (out_rate as f32 * 0.005)).exp();
        let pregain = (if flat { 1.0 } else { self.c.pregain.get() } * self.c.auto_gain.get()) as f32;
        if pregain != 1.0 || self.pregain_now != 1.0 {
            ramp(buf, past.as_deref_mut(), &mut self.pregain_now, pregain, ease);
            if (self.pregain_now - pregain).abs() < 1e-6 {
                self.pregain_now = pregain;
            }
        }
        let on = self.c.eq_enabled.get_bool() && !flat;
        let knobs = std::array::from_fn(|k| if !on { Some(0.5) } else { (!self.c.eq_kill[k].get_bool()).then(|| self.c.eq[k].get_param()) });
        let mode = EqMode::of(self.c.eq_mode.get());
        self.eq.process(buf, mode, rate, knobs);
        if let Some(past) = past {
            self.past_eq.process(past, mode, rate, knobs);
        }
    }

    /// The fader's gain (volume to the power `curve`, mute) times the crossfader's `xf`, eased
    /// per frame.
    pub fn fader(&mut self, buf: &mut [f32], past: Option<&mut [f32]>, xf: f32, curve: f32, out_rate: u32) {
        let target = if self.c.mute.get_bool() { 0.0 } else { (self.c.volume.get() as f32).powf(curve) * xf };
        let ease = 1.0 - (-1.0 / (out_rate as f32 * 0.005)).exp();
        ramp(buf, past, &mut self.fader_now, target, ease);
    }

    /// Publish position, meters and indicators after a buffer.
    pub fn publish(&mut self, buf: &[f32], out_rate: u32) {
        let c = &self.c;
        let frames = self.frames();
        let pos = self.scrub.map(|s| s.target).unwrap_or(self.pos);
        c.playposition.publish(if frames > 0 { pos / frames as f64 } else { 0.0 });
        c.play.publish(self.playing as u8 as f64);
        c.play_indicator.publish(self.playing as u8 as f64);
        c.gliding.publish(self.perf.glide.is_some() as u8 as f64);
        c.glide_speed.publish(self.perf.glide.map_or(0.0, |g| g.speed));
        let cue = c.cue_point.get();
        c.cue_indicator.publish((cue >= 0.0 && !self.playing && (pos * 2.0 - cue).abs() < f64::from(self.rate) * 0.02) as u8 as f64);
        let file_bpm = c.file_bpm.get();
        c.bpm.publish(file_bpm * c.rate_ratio.get());
        c.visual_bpm.publish(file_bpm * (c.rate_ratio.get() + self.bend).max(0.0));
        let beat = self.beat_index(pos).map(|i| i.rem_euclid(1.0) < 0.2).unwrap_or(false);
        for (k, s) in c.swap.iter().enumerate() {
            s[2].publish(self.swap.position(k));
        }
        c.beat_active.publish((beat && self.loaded()) as u8 as f64);
        c.p.beat_distance.publish(self.beat_index(pos).map(|i| i.rem_euclid(1.0)).unwrap_or(0.0));
        if self.playing {
            c.end_of_track.publish(0.0);
        }
        let lb = self.looping.and_then(|_| self.loop_beats());
        for (i, a) in c.beatloops.iter().enumerate() {
            a[2].publish(lb.is_some_and(|n| (n - BEAT_SIZES[i]).abs() < 1e-6) as u8 as f64);
        }
        // Meters: peak with a fall-off like Mixxx's VU (about 1/4 s to drop), clip lamp held 1 s.
        let (mut pl, mut pr) = (0f32, 0f32);
        for fr in buf.chunks_exact(2) {
            pl = pl.max(fr[0].abs());
            pr = pr.max(fr[1].abs());
        }
        let dur = (buf.len() / 2) as f32 / out_rate as f32;
        let fall = (dur * 4.0).min(1.0);
        for (v, p) in self.vu.iter_mut().zip([pl, pr]) {
            *v = if p > *v { p } else { *v - (*v - p) * fall };
        }
        c.vu_meter_left.publish(f64::from(self.vu[0].min(1.0)));
        c.vu_meter_right.publish(f64::from(self.vu[1].min(1.0)));
        c.vu_meter.publish(f64::from(self.vu[0].max(self.vu[1]).min(1.0)));
        if pl.max(pr) > 1.0 {
            self.peak_hold = out_rate;
        }
        self.peak_hold = self.peak_hold.saturating_sub((buf.len() / 2) as u32);
        c.peak_indicator.publish((self.peak_hold > 0) as u8 as f64);
    }

    pub fn pos_frames(&self) -> f64 {
        self.pos
    }
}

/// Cubic (Catmull-Rom) interpolation of a stereo frame at a fractional position.
#[inline]
fn interp(s: &[f32], pos: f64) -> (f32, f32) {
    let i = pos as usize;
    let t = (pos - i as f64) as f32;
    let n = s.len() / 2;
    let at = |k: isize, ch: usize| -> f32 {
        let k = (i as isize + k).clamp(0, n as isize - 1) as usize;
        s[k * 2 + ch]
    };
    let cr = |ch: usize| {
        catmull_rom(at(-1, ch), at(0, ch), at(1, ch), at(2, ch), t)
    };
    (cr(0), cr(1))
}

/// Between `p1` and `p2` at `t`.
#[inline]
pub(crate) fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    p1 + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)))
}
