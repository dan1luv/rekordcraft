//! rekordcraft's audio engine.
//!
//! - [`control`]: the registry of named controls (Mixxx's names), shared by the GUI, controller
//!   mappings and the audio thread.
//! - [`Engine`]: the handle the app keeps. It owns the registry, sends commands to the audio
//!   thread and runs the output stream.
//! - [`Core`]: the audio-thread half. It renders every channel and the mix. It never locks or
//!   allocates: values come in through atomics and lock-free queues, and memory it lets go of is
//!   handed back to be freed elsewhere.

// Interleaved stereo reads clearest as `chunks_exact(2)`.
#![allow(clippy::chunks_exact_to_as_chunks)]

pub mod cfx;
pub mod control;
pub mod deck;
pub mod dsp;
pub mod fx;
pub mod link;
pub mod merge;
pub mod external;
pub mod linein;
pub mod mic;
mod output;
pub mod perform;
pub mod quantize;
pub mod seq;
pub mod single;
pub mod stems;
pub mod swap;

use control::{Behavior, ButtonMode, Control, ConfigKey, Registry};
use crossbeam_queue::ArrayQueue;
use deck::{Deck, DeckCmd, DeckControls, Garbage, Kind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub use deck::BEAT_SIZES;

/// Decks, preview decks and samplers the engine creates.
pub const NUM_DECKS: usize = 4;
pub const NUM_PREVIEW: usize = 1;
pub const NUM_SAMPLERS: usize = 16;
/// No output pair (headphones not routed).
pub const NO_PAIR: u8 = u8::MAX;
/// The longest buffer the engine renders in one go; longer device buffers are split.
const MAX_FRAMES: usize = 4096;

/// Metronome sound (0–2) and level (0 small, 1 middle, 2 large), as in rekordbox's Audio
/// preferences.
pub static CLICK_SOUND: AtomicU8 = AtomicU8::new(0);
pub static CLICK_LEVEL: AtomicU8 = AtomicU8::new(1);

/// A channel by its place: deck `n` (1-based), the preview deck, sampler `n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    Deck(u8),
    Preview,
    Sampler(u8),
}

impl Channel {
    pub fn group(self) -> String {
        match self {
            Channel::Deck(n) => format!("[Channel{n}]"),
            Channel::Preview => "[PreviewDeck1]".into(),
            Channel::Sampler(n) => format!("[Sampler{n}]"),
        }
    }

    fn index(self) -> usize {
        match self {
            Channel::Deck(n) => n as usize - 1,
            Channel::Preview => NUM_DECKS,
            Channel::Sampler(n) => NUM_DECKS + NUM_PREVIEW + n as usize - 1,
        }
    }
}

/// The master section's controls.
pub struct MasterControls {
    pub crossfader: Arc<Control>,
    pub gain: Arc<Control>,
    pub balance: Arc<Control>,
    pub head_mix: Arc<Control>,
    pub head_gain: Arc<Control>,
    pub head_split: Arc<Control>,
    pub booth_gain: Arc<Control>,
    /// The recording level of an input ([`linein`]).
    pub record_gain: Arc<Control>,
    /// Whether the booth has an output.
    pub booth_enabled: Arc<Control>,
    pub vu_meter: Arc<Control>,
    pub vu_meter_left: Arc<Control>,
    pub vu_meter_right: Arc<Control>,
    pub peak_indicator: Arc<Control>,
    pub xfader_mode: Arc<Control>,
    pub xfader_curve: Arc<Control>,
    pub xfader_calibration: Arc<Control>,
    pub xfader_reverse: Arc<Control>,
    pub samplerate: Arc<Control>,
    pub latency_usage: Arc<Control>,
    /// Whether the headphones have an output.
    pub head_enabled: Arc<Control>,
    /// Whether the master limiter is reducing gain now.
    pub limiter_active: Arc<Control>,
    /// STEM FX: the parts every deck's effects are for, in the order of [`stems`] (rekordcraft's
    /// own names, `[Master],stem_fx_vocal`).
    pub stem_fx: Vec<Arc<Control>>,
    /// The effects are for every part for now, whatever `stem_fx` says (ACTIVE CENSOR).
    pub stem_fx_all: Arc<Control>,
    /// The decks' channel fader curve: their volume to this power (1 = as it is).
    pub fader_curve: Arc<Control>,
    /// Output Level: the gain of every deck after its fader.
    pub deck_level: Arc<Control>,
    /// Sync Type BPM: synced decks take the leader's tempo, not its beat.
    pub bpm_sync: Arc<Control>,
    /// Synced decks may play at half or double the leader's tempo when that is closer to theirs.
    pub sync_multiples: Arc<Control>,
    /// How many slots the sampler has, 16 or 8: with 8, a controller's slots 9–16 are 1–8.
    pub sampler_slots: Arc<Control>,
    /// STEM ISO's knobs from the top are INST, VOCAL, DRUMS instead of VOCAL, INST, DRUMS.
    pub stem_iso_inst_first: Arc<Control>,
    pub quantize: quantize::QuantizeControls,
}

impl MasterControls {
    fn new(r: &Registry) -> Self {
        let m = "[Master]";
        let p = "[Mixer Profile]";
        let ev = |g: &str, item: &str, b: Behavior, d: f64| r.add(g, item, b, d, true);
        let out = |g: &str, item: &str| r.add(g, item, Behavior::Plain, 0.0, false);
        let c = MasterControls {
            crossfader: ev(m, "crossfader", Behavior::pot(-1.0, 1.0), 0.0),
            gain: ev(m, "gain", Behavior::AudioTaper { min_db: -14.0, max_db: 14.0, neutral: 0.5 }, 1.0),
            balance: ev(m, "balance", Behavior::pot(-1.0, 1.0), 0.0),
            head_mix: ev(m, "headMix", Behavior::pot(-1.0, 1.0), -1.0),
            head_gain: ev(m, "headGain", Behavior::AudioTaper { min_db: -14.0, max_db: 14.0, neutral: 0.5 }, 1.0),
            head_split: ev(m, "headSplit", Behavior::TOGGLE, 0.0),
            booth_gain: ev(m, "booth_gain", Behavior::AudioTaper { min_db: -14.0, max_db: 14.0, neutral: 0.5 }, 1.0),
            record_gain: r.add("[Recording]", "rekordcraft_level", Behavior::AudioTaper { min_db: -20.0, max_db: 20.0, neutral: 0.5 }, 1.0, false),
            booth_enabled: out(m, "booth_enabled"),
            vu_meter: out(m, "vu_meter"),
            vu_meter_left: out(m, "vu_meter_left"),
            vu_meter_right: out(m, "vu_meter_right"),
            peak_indicator: out(m, "peak_indicator"),
            xfader_mode: ev(p, "xFaderMode", Behavior::Button { mode: ButtonMode::Toggle, states: 2 }, 0.0),
            xfader_curve: ev(p, "xFaderCurve", Behavior::pot(XFADE_TRANSFORM_MIN, XFADE_TRANSFORM_MAX), 1.0),
            xfader_calibration: ev(p, "xFaderCalibration", Behavior::pot(-2.0, 2.0), xfade_power_calibration(1.0)),
            xfader_reverse: ev(p, "xFaderReverse", Behavior::TOGGLE, 0.0),
            samplerate: out("[App]", "samplerate"),
            head_enabled: out(m, "headEnabled"),
            stem_fx: ["vocal", "inst", "bass", "drums"].iter().map(|k| ev(m, &format!("stem_fx_{k}"), Behavior::TOGGLE, 1.0)).collect(),
            stem_fx_all: ev(m, "stem_fx_all", Behavior::TOGGLE, 0.0),
            fader_curve: r.add(m, "rekordcraft_fader_curve", Behavior::Plain, 1.0, false),
            deck_level: r.add(m, "rekordcraft_deck_level", Behavior::Plain, 1.0, false),
            bpm_sync: r.add(m, "rekordcraft_bpm_sync", Behavior::Plain, 0.0, false),
            sync_multiples: r.add(m, "rekordcraft_sync_multiples", Behavior::Plain, 1.0, false),
            sampler_slots: r.add(m, "rekordcraft_sampler_slots", Behavior::Plain, 16.0, false),
            stem_iso_inst_first: r.add(m, "rekordcraft_stem_iso_inst_first", Behavior::Plain, 0.0, false),
            quantize: quantize::QuantizeControls::new(r),
            limiter_active: out(m, "limiter_active"),
            latency_usage: out("[App]", "audio_latency_usage"),
        };
        // Mixxx 2.4 renamed [Master] to [Main]; mappings use both.
        for item in ["crossfader", "gain", "balance", "headMix", "headGain", "headSplit", "vu_meter", "vu_meter_left", "vu_meter_right", "peak_indicator"] {
            r.alias(ConfigKey::new("[Main]", item), ConfigKey::new(m, item));
        }
        for (item, target) in [("volume", "gain"), ("headVolume", "headGain")] {
            r.alias(ConfigKey::new(m, item), ConfigKey::new(m, target));
            r.alias(ConfigKey::new("[Main]", item), ConfigKey::new(m, target));
        }
        c
    }
}

const XFADE_TRANSFORM_MIN: f64 = 0.6;
const XFADE_TRANSFORM_MAX: f64 = 1000.0;

fn xfade_power_calibration(transform: f64) -> f64 {
    0.5f64.powf(1.0 / transform)
}

/// Left and right gains of the crossfader (Mixxx's `EngineXfader::getXfadeGains`).
/// `constant_power` is xFaderMode 1.
pub fn xfade_gains(pos: f64, transform: f64, calibration: f64, constant_power: bool, reverse: bool) -> (f32, f32) {
    let (mut l_pos, mut r_pos) = (pos, pos);
    if constant_power {
        let p = pos * calibration;
        l_pos = p - calibration;
        r_pos = p + calibration;
    }
    let mut g2 = if l_pos < 0.0 { 1.0 - (-l_pos).powf(transform) } else { 1.0 };
    let mut g1 = if r_pos > 0.0 { 1.0 - r_pos.powf(transform) } else { 1.0 };
    g1 = g1.max(0.0);
    g2 = g2.max(0.0);
    if constant_power {
        if g1 > g2 {
            g2 = 1.0 - g1;
        } else {
            g1 = 1.0 - g2;
        }
        let g = (g1 * g1 + g2 * g2).sqrt();
        g1 /= g;
        g2 /= g;
    }
    if reverse {
        std::mem::swap(&mut g1, &mut g2);
    }
    (g1 as f32, g2 as f32)
}

/// What the audio thread and the handle share besides controls.
struct Shared {
    cmds: ArrayQueue<(usize, DeckCmd)>,
    seq_cmds: ArrayQueue<seq::SeqCmd>,
    /// MERGE FX's clips: which MERGE FX, its part, the sound.
    clips: ArrayQueue<(usize, usize, Option<merge::Clip>)>,
    trash: ArrayQueue<Garbage>,
    /// Share of each buffer's time spent rendering it (f32 bits, smoothed).
    load: AtomicU32,
    /// Output pair (0 = channels 1–2) of the master and of the headphones (NO_PAIR: none).
    main_pair: AtomicU8,
    head_pair: AtomicU8,
    /// The master once more, at a level of its own.
    booth_pair: AtomicU8,
    external: external::Routing,
    voices: ArrayQueue<Box<fx::Voices>>,
    /// What each channel changed that the app should keep (hot cues, cue point).
    notices: Vec<Arc<ArrayQueue<perform::Notice>>>,
    pending_tracks: Vec<AtomicU32>,
    /// Output peak per channel (post-fader) and of the master, f32 bits, held until read.
    peaks: Vec<[AtomicU32; 2]>,
    /// Recording: the master as heard, for the writer thread; on while `recording` is set.
    record: ArrayQueue<[f32; 2]>,
    recording: AtomicBool,
    /// What is recorded (rekordbox's Recording source): 0 the master, 1–4 a deck's channel
    /// after its fader, 5 the sampler.
    record_source: AtomicU8,
    /// Frames the writer was too slow to take.
    record_lost: AtomicU64,
    /// PC MASTER OUT: the master again, for a second output (the computer's speakers);
    /// filled while `mirroring` is set.
    mirror: Arc<ArrayQueue<[f32; 2]>>,
    mirroring: AtomicBool,
    /// The rate the master is rendered at, for the second output's resampling.
    rate: AtomicU32,
}

/// Frames the recording queue holds: 4 s at 48 kHz.
const RECORD_FRAMES: usize = 4 * 48_000;

/// The audio-thread half.
pub struct Core {
    reg: Arc<Registry>,
    shared: Arc<Shared>,
    decks: Vec<Deck>,
    master: Arc<MasterControls>,
    buf: Vec<f32>,
    /// A deck's parts past the effects (STEM FX), all decks' of them, and a deck's whole sound.
    past: Vec<f32>,
    past_mix: Vec<f32>,
    whole: Vec<f32>,
    /// The recording source when it is not the master.
    rec_buf: Vec<f32>,
    mix: Vec<f32>,
    pfl: Vec<f32>,
    head: Vec<f32>,
    head_mix_now: [f32; 2],
    head_gain_now: f32,
    limiter: dsp::Limiter,
    master_gain_now: f32,
    master_vu: [f32; 2],
    master_peak_hold: u32,
    /// The deck sync follows.
    leader: Option<usize>,
    fx: fx::FxCore,
    cfx: cfx::CfxCore,
    merge: merge::MergeCore,
    mic: mic::MicCore,
    outs: external::Outs,
    booth: Vec<f32>,
    booth_gain_now: f32,
    booth_limiter: dsp::Limiter,
    /// The sampler players not routed to an effect unit, summed for the sampler's CFX.
    sampler_bus: Vec<f32>,
    seq: seq::SeqCore,
    clicker: seq::Clicker,
    /// Ableton Link, and the session's tempo and beat for this buffer while it is on.
    link: link::LinkCore,
    link_now: Option<(f64, f64)>,
    /// Sampler slots pressed with the sampler's Q on, waiting for the next beat (bit per slot).
    q_pending: u32,
}

/// What a deck sounds like: `buf`, with the parts past the effects if there are any.
fn sum<'a>(to: &'a mut [f32], buf: &'a [f32], past: Option<&[f32]>) -> &'a [f32] {
    let Some(past) = past else { return buf };
    let to = &mut to[..buf.len()];
    for ((o, a), b) in to.iter_mut().zip(buf).zip(past) {
        *o = a + b;
    }
    to
}

impl Core {
    /// How long after a buffer is rendered it is heard (for Ableton Link).
    pub(crate) fn set_latency(&mut self, t: std::time::Duration) {
        self.link.latency_us = t.as_secs_f64() * 1e6;
    }

    /// Render `out` (interleaved, `channels` per frame) at `rate`.
    pub fn process(&mut self, out: &mut [f32], channels: usize, rate: u32) {
        let t0 = std::time::Instant::now();
        self.master.samplerate.publish(f64::from(rate));
        self.shared.rate.store(rate, Relaxed);
        self.drain();
        let channels = channels.max(1);
        self.link_now = self.link.begin(out.len() / channels, rate);
        self.sync();
        // Output pairs: master on its pair, headphones on theirs when the device has it.
        let main_at = 2 * self.shared.main_pair.load(Relaxed) as usize;
        let head = self.shared.head_pair.load(Relaxed);
        let external = self.shared.external.on();
        let head_at = (!external && head != NO_PAIR && 2 * head as usize + 1 < channels).then_some(2 * head as usize);
        let main_at = if main_at + 1 < channels { main_at } else { 0 };
        // Keep the master audible even if a device change forced it onto the cue pair.
        let head_at = head_at.filter(|&h| h != main_at);
        let booth = 2 * usize::from(self.shared.booth_pair.load(Relaxed));
        let booth_at = Some(booth).filter(|&b| !external && b + 1 < channels && b != main_at && Some(b) != head_at);
        self.master.booth_enabled.publish(booth_at.is_some() as u8 as f64);
        self.master.head_enabled.publish(head_at.is_some() as u8 as f64);
        let total = out.len() / channels;
        self.mic.block = total;
        let mut done = 0;
        while done < total {
            // A block ends where the sequencer's next hit is, or the beat a quantized slot
            // waits for, so it starts on its frame; a deck's quantized jump likewise.
            let q = if self.q_pending != 0 { self.q_frames(rate).map(|f| (f.floor() as usize).max(1)) } else { None };
            let n = (total - done).min(MAX_FRAMES).min(self.seq.frames_to_next(rate).unwrap_or(usize::MAX)).min(q.unwrap_or(usize::MAX));
            let jump = self.decks.iter().filter_map(|d| d.frames_to_beat(rate)).fold(f64::INFINITY, f64::min);
            let n = n.min((jump as usize).max(1));
            self.render(n, rate, head_at.is_some());
            if external && channels > 1 {
                self.outs.write(&self.shared.external, &mut out[done * channels..(done + n) * channels], channels, rate);
                done += n;
                continue;
            }
            for (f, fr) in out[done * channels..(done + n) * channels].chunks_exact_mut(channels).enumerate() {
                let (l, r) = (self.mix[f * 2], self.mix[f * 2 + 1]);
                if channels == 1 {
                    fr[0] = 0.5 * (l + r);
                    continue;
                }
                fr.fill(0.0);
                fr[main_at] = l;
                fr[main_at + 1] = r;
                if let Some(h) = head_at {
                    fr[h] = self.head[f * 2];
                    fr[h + 1] = self.head[f * 2 + 1];
                }
                if let Some(b) = booth_at {
                    fr[b..b + 2].copy_from_slice(&self.booth[f * 2..f * 2 + 2]);
                }
            }
            done += n;
        }
        let dur = total as f32 / rate.max(1) as f32;
        let load = t0.elapsed().as_secs_f32() / dur.max(1e-6);
        let old = f32::from_bits(self.shared.load.load(Relaxed));
        let new = 0.9 * old + 0.1 * load;
        self.shared.load.store(new.to_bits(), Relaxed);
        self.master.latency_usage.publish(f64::from(new));
    }

    /// Sync lock (Mixxx's model): synced decks follow one leader's tempo, at half or double
    /// speed when that is closer to their own, and keep their beats in phase with it.
    fn sync(&mut self) {
        let n = NUM_DECKS.min(self.decks.len());
        let (bpm_only, multiples) = (self.master.bpm_sync.get_bool(), self.master.sync_multiples.get_bool());
        let tempo_multiple = |d: &Deck, bpm: f64| tempo_multiple(d, bpm, multiples);
        let follow_tempo = |d: &Deck, bpm: f64| follow_tempo(d, bpm, multiples);
        let synced = |d: &Deck| d.c.p.sync_enabled.get_bool() && d.bpm_now().is_some();
        // The leader: chosen by the user, else the current one while it plays, else the first
        // synced deck that plays, else the first synced one.
        let explicit = (0..n).find(|&i| self.decks[i].perf.sync.explicit_leader && synced(&self.decks[i]));
        let keep = self.leader.filter(|&i| i < n && synced(&self.decks[i]) && self.decks[i].is_playing());
        let leader = explicit
            .or(keep)
            .or_else(|| (0..n).find(|&i| synced(&self.decks[i]) && self.decks[i].is_playing()))
            .or_else(|| (0..n).find(|&i| synced(&self.decks[i])));
        self.leader = leader;
        if let Some(now) = self.link_now {
            self.sync_to_link(now, bpm_only, multiples);
            return;
        }
        for (i, d) in self.decks.iter().enumerate().take(n) {
            let on = d.c.p.sync_enabled.get_bool();
            let (lead, mode) = match (Some(i) == leader, on) {
                (true, _) if explicit.is_some() => (2.0, 3.0),
                (true, _) => (1.0, 2.0),
                (false, true) => (0.0, 1.0),
                (false, false) => (0.0, 0.0),
            };
            d.c.p.sync_leader.publish(lead);
            d.c.p.sync_mode.publish(mode);
        }
        // One-shot beatsync: to the leader, else to another playing deck, else another loaded one.
        for i in 0..n {
            let req = std::mem::take(&mut self.decks[i].perf.sync.request);
            if req == perform::SyncRequest::None {
                continue;
            }
            let other = leader
                .filter(|&l| l != i)
                .or_else(|| (0..n).find(|&j| j != i && self.decks[j].is_playing() && self.decks[j].bpm_now().is_some()))
                .or_else(|| (0..n).find(|&j| j != i && self.decks[j].bpm_now().is_some()));
            if let Some(j) = other {
                let (bpm, beat, offset) = (self.decks[j].bpm_now(), self.decks[j].beat_now(), self.decks[j].perf.sync.offset);
                let d = &mut self.decks[i];
                if req != perform::SyncRequest::Phase {
                    follow_tempo(d, bpm.unwrap_or(0.0));
                }
                if req == perform::SyncRequest::Phase || (req == perform::SyncRequest::Both && !bpm_only) {
                    if let (Some(b), Some(m)) = (beat, tempo_multiple(d, bpm.unwrap_or(0.0))) {
                        d.snap_phase((b * m).rem_euclid(1.0));
                        d.perf.sync.offset = offset * m;
                    }
                }
            }
        }
        // MASTER on the sampler deck: synced decks follow its tempo, and its beat while the
        // sequencer plays.
        if self.seq.c.master.get_bool() {
            let (sbpm, sbeat) = (self.seq.c.bpm.get(), self.seq.beat());
            for d in self.decks.iter_mut().take(n) {
                d.c.p.sync_leader.publish(0.0);
                if !synced(d) {
                    d.perf.sync.nudge = 1.0;
                    continue;
                }
                d.c.p.sync_mode.publish(1.0);
                follow_tempo(d, sbpm);
                let (Some(lb), Some(m), Some(own)) = (sbeat.filter(|_| !bpm_only), tempo_multiple(d, sbpm), d.beat_now()) else {
                    d.perf.sync.nudge = 1.0;
                    continue;
                };
                if std::mem::take(&mut d.perf.sync.realign) || d.perf.sync.snap {
                    d.perf.sync.offset = 0.0;
                }
                let mut e = (lb * m + d.perf.sync.offset).rem_euclid(1.0) - own.rem_euclid(1.0);
                if e > 0.5 {
                    e -= 1.0;
                } else if e < -0.5 {
                    e += 1.0;
                }
                d.perf.sync.nudge = if d.is_playing() && !d.perf.turned { 1.0 + (e * 0.5).clamp(-0.03, 0.03) } else { 1.0 };
            }
            return;
        }
        let Some(l) = leader else {
            for d in &mut self.decks[..n] {
                d.perf.sync.nudge = 1.0;
                d.perf.sync.snap = false;
            }
            return;
        };
        let (lbpm, lbeat, lplay) = (self.decks[l].bpm_now().unwrap_or(0.0), self.decks[l].beat_now(), self.decks[l].is_playing());
        let (loffset, lturned) = (self.decks[l].perf.sync.offset, self.decks[l].perf.turned);
        for (i, d) in self.decks.iter_mut().enumerate().take(n) {
            if i == l || !synced(d) {
                d.perf.sync.nudge = 1.0;
                d.perf.sync.snap = false;
                d.perf.sync.realign = false;
                continue;
            }
            follow_tempo(d, lbpm);
            if bpm_only {
                d.perf.sync.nudge = 1.0;
                d.perf.sync.snap = false;
                continue;
            }
            let (Some(lb), Some(m), Some(own)) = (lbeat, tempo_multiple(d, lbpm), d.beat_now()) else { continue };
            if std::mem::take(&mut d.perf.sync.snap) && (lplay || !d.is_playing()) {
                d.snap_phase((lb * m).rem_euclid(1.0));
                d.perf.sync.offset = loffset * m;
                d.perf.sync.nudge = 1.0;
                continue;
            }
            if std::mem::take(&mut d.perf.sync.realign) {
                d.perf.sync.offset = loffset * m;
            }
            // Keep in phase while both play: a small speed correction, at most ±3 %.
            let target = ((lb - loffset) * m + d.perf.sync.offset).rem_euclid(1.0);
            let mut e = target - own.rem_euclid(1.0);
            if e > 0.5 {
                e -= 1.0;
            } else if e < -0.5 {
                e += 1.0;
            }
            // Not while one of them plays backwards: there is no phase to keep.
            d.perf.sync.nudge = if lplay && d.is_playing() && !lturned && !d.perf.turned { 1.0 + (e * 0.5).clamp(-0.03, 0.03) } else { 1.0 };
        }
    }

    /// Ableton Link leads: synced decks take the session's tempo and beat, and with Start Stop
    /// Sync start and stop with it.
    fn sync_to_link(&mut self, (bpm, beat): (f64, f64), bpm_only: bool, multiples: bool) {
        let n = NUM_DECKS.min(self.decks.len());
        let follows = |d: &Deck| d.c.p.sync_enabled.get_bool() && d.bpm_now().is_some();
        let mut decks: [Option<bool>; link::PLAYERS] = std::array::from_fn(|i| self.decks.get(i).filter(|d| i < n && follows(d) && !d.ended()).map(|d| d.is_playing() && !d.previewing()));
        decks[NUM_DECKS] = self.seq.c.link.get_bool().then(|| self.seq.playing());
        if let Some(on) = self.link.start_stop(decks) {
            for (d, _) in self.decks.iter_mut().take(n).zip(decks).filter(|(_, follows)| follows.is_some()) {
                if d.is_playing() != on {
                    d.set_playing(on);
                    d.perf.sync.snap = on;
                }
            }
            if decks[NUM_DECKS].is_some() {
                self.seq.c.play.publish(u8::from(on).into());
            }
        }
        for d in &mut self.decks[..n] {
            // The one-shot sync is to the session too.
            let req = std::mem::take(&mut d.perf.sync.request);
            let once = req != perform::SyncRequest::None;
            let on = follows(d);
            d.c.p.sync_leader.publish(0.0);
            d.c.p.sync_mode.publish(u8::from(on).into());
            let snap = std::mem::take(&mut d.perf.sync.snap) && on;
            d.perf.sync.nudge = 1.0;
            if on || (once && req != perform::SyncRequest::Phase) {
                follow_tempo(d, bpm, multiples);
            }
            let phase = match req {
                perform::SyncRequest::None => on,
                perform::SyncRequest::Tempo => false,
                _ => true,
            };
            if bpm_only && req != perform::SyncRequest::Phase || !phase {
                continue;
            }
            let (Some(m), Some(own)) = (tempo_multiple(d, bpm, multiples), d.beat_now()) else { continue };
            // Stopped, there is no beat to be on; it is found when the deck starts.
            if !d.is_playing() {
                continue;
            }
            if std::mem::take(&mut d.perf.sync.realign) || snap || once {
                d.perf.sync.offset = 0.0;
            }
            if snap || once {
                d.snap_phase((beat * m).rem_euclid(1.0));
                continue;
            }
            let mut e = (beat * m + d.perf.sync.offset).rem_euclid(1.0) - own.rem_euclid(1.0);
            if e > 0.5 {
                e -= 1.0;
            } else if e < -0.5 {
                e += 1.0;
            }
            d.perf.sync.nudge = if d.perf.turned { 1.0 } else { 1.0 + (e * 0.5).clamp(-0.03, 0.03) };
        }
    }

    /// Apply queued commands and control events.
    fn drain(&mut self) {
        let shared = self.shared.clone();
        let mut trash = |g: Garbage| {
            // A full trash queue would mean the app stopped collecting; leak rather than free here.
            if let Err(g) = shared.trash.push(g) {
                std::mem::forget(g);
            }
        };
        while let Some((i, cmd)) = self.shared.cmds.pop() {
            if let Some(d) = self.decks.get_mut(i) {
                let switching = matches!(cmd, DeckCmd::Load { .. } | DeckCmd::Unload);
                d.command(cmd, &mut trash);
                if switching {
                    self.merge.deck_moved(i, true);
                    while shared.notices[i].pop().is_some() {}
                    shared.pending_tracks[i].fetch_sub(1, std::sync::atomic::Ordering::Release);
                }
            }
        }
        while let Some(cmd) = self.shared.seq_cmds.pop() {
            self.seq.command(cmd, &mut |p| trash(Garbage::Pattern(p)));
        }
        while let Some(v) = self.shared.voices.pop() {
            if let Some(old) = self.fx.set_voices(v) {
                trash(Garbage::Voices(old));
            }
        }
        while let Some((t, part, clip)) = self.shared.clips.pop() {
            if let Some((s, _)) = self.merge.clip(t, part, clip) {
                trash(Garbage::Samples(s));
            }
        }
        let sampler0 = NUM_DECKS + NUM_PREVIEW;
        while let Some((id, v)) = self.reg.pop_event() {
            if v > 0.0 && self.decks.iter().take(NUM_DECKS).any(|d| d.c.p.sync_leader.id == id) {
                for d in self.decks.iter_mut().take(NUM_DECKS) {
                    d.perf.sync.explicit_leader = false;
                }
            }
            let beat = q_beat(&self.seq, &self.decks, self.leader);
            if let Some((i, d)) = self.decks.iter_mut().enumerate().find(|(_, d)| d.c.owns(id)) {
                // A sampler slot played by hand: the sequencer may record it, a One Shot slot
                // only, as rekordbox's.
                let looping = d.c.repeat.get_bool();
                if i >= sampler0 && id == d.c.start_play.id && v > 0.5 && !looping {
                    self.seq.played((i - sampler0) as u8);
                }
                // The sampler's Q: a Loop slot starts in time, if anything keeps a beat
                // (rekordbox quantizes Loop slots only): at once, that far into it, or on the
                // next beat.
                let unit = self.master.quantize.looping.get();
                if let (Some((b, bpm)), true) = (beat, i >= sampler0 && id == d.c.start_play.id && v > 0.5 && looping && self.seq.c.quantize.get_bool() && unit > 0.0) {
                    if self.master.quantize.wait.get_bool() {
                        self.q_pending |= 1 << (i - sampler0);
                    } else {
                        d.event(id, v);
                        d.start_in_time(b, bpm, unit);
                    }
                    continue;
                }
                if i >= sampler0 && id == d.c.stop.id && v > 0.5 {
                    self.q_pending &= !(1 << (i - sampler0));
                }
                if i < NUM_DECKS && v > 0.5 && d.plays_hotcue(id) {
                    self.merge.deck_moved(i, false);
                }
                d.event(id, v);
            } else if self.fx.owns(id) {
                self.fx.event(id, v);
            } else if id == self.master.xfader_curve.id {
                self.master.xfader_calibration.publish(xfade_power_calibration(v));
            } else {
                self.merge.event(id, v);
            }
        }
    }

    fn render(&mut self, frames: usize, rate: u32, headphones: bool) {
        // Slots waiting for the beat start on it (the block was cut to end there).
        let q_sampler0 = NUM_DECKS + NUM_PREVIEW;
        if self.q_pending != 0 && self.q_frames(rate).is_none_or(|f| f < 1.0) {
            let pending = std::mem::take(&mut self.q_pending);
            for k in 0..32 {
                if pending >> k & 1 == 1 {
                    if let Some(d) = self.decks.get_mut(q_sampler0 + k) {
                        let id = d.c.start_play.id;
                        d.event(id, 1.0);
                    }
                }
            }
        }
        for d in &mut self.decks {
            d.quantize_tick(rate);
        }
        let external = self.shared.external.on();
        if external {
            self.outs.begin(frames);
        }
        let mix = &mut self.mix[..frames * 2];
        let pfl = &mut self.pfl[..frames * 2];
        mix.fill(0.0);
        pfl.fill(0.0);
        let m = &self.master;
        let constant_power = m.xfader_mode.get() >= 1.0;
        let (gl, gr) = xfade_gains(m.crossfader.get(), m.xfader_curve.get(), m.xfader_calibration.get(), constant_power, m.xfader_reverse.get_bool());
        let (hi, lo) = match CLICK_SOUND.load(Relaxed) {
            1 => (2_400.0, 1_800.0),
            2 => (1_000.0, 800.0),
            _ => (1_760.0, 1_320.0),
        };
        let click = (hi, lo, [0.25, 0.5, 0.85][CLICK_LEVEL.load(Relaxed).min(2) as usize]);
        self.fx.begin(frames);
        let stem_fx: [bool; 4] = std::array::from_fn(|k| m.stem_fx[k].get_bool() || m.stem_fx_all.get_bool());
        let past_mix = &mut self.past_mix[..frames * 2];
        let mut any_past = false;
        let rec_source = if self.shared.recording.load(Relaxed) { self.shared.record_source.load(Relaxed) } else { 0 };
        if rec_source != 0 {
            self.rec_buf[..frames * 2].fill(0.0);
        }
        let sampler0 = NUM_DECKS + NUM_PREVIEW;
        let sampler_bus = &mut self.sampler_bus[..frames * 2];
        sampler_bus.fill(0.0);
        // The sampler's metronome goes to the master, past the decks' effects.
        let clicks = if !self.seq.c.metronome.get_bool() {
            None
        } else if let Some(b) = self.seq.place() {
            Some((b, self.seq.c.bpm.get(), None))
        } else {
            beat_deck(&self.decks, self.leader).and_then(|d| Some((self.decks[d].beat_now()?, self.decks[d].bpm_now()?, Some(d))))
        };
        // The sequencer starts its slots before they render.
        let decks = &mut self.decks;
        self.seq.advance(frames, rate, self.link_now, |slot| {
            if let Some(d) = decks.get_mut(sampler0 + slot as usize) {
                let id = d.c.start_play.id;
                d.event(id, 1.0);
            }
        });
        // The next part of the buffer is heard later.
        if let Some((bpm, beat)) = &mut self.link_now {
            *beat += frames as f64 / f64::from(rate.max(1)) * *bpm / 60.0;
        }
        for (i, d) in self.decks.iter_mut().enumerate() {
            let buf = &mut self.buf[..frames * 2];
            // STEM FX: the parts the effects are not for go past them.
            let past = &mut self.past[..frames * 2];
            let fx_for = if i < NUM_DECKS { stem_fx } else { [true; 4] };
            let mut past = d.render(buf, past, rate, click, fx_for).then_some(past);
            // Channel strip (pregain, EQ, the decks' CFX), meters, the PFL tap: all before the
            // fader.
            d.strip(buf, past.as_deref_mut(), rate, external && i < NUM_DECKS);
            if i < NUM_DECKS && !external {
                let beat = d.bpm_now().filter(|b| *b > 0.0).map(|b| f64::from(rate) * 60.0 / b);
                self.cfx.run(i, buf, rate, beat);
            }
            let whole = sum(&mut self.whole, buf, past.as_deref());
            d.publish(whole, rate);
            if headphones && d.c.pfl.get_bool() {
                for (o, s) in pfl.chunks_exact_mut(2).zip(whole.chunks_exact(2)) {
                    o[0] += s[0];
                    o[1] += s[1];
                }
            }
            let xf = match d.c.orientation.get() as u8 {
                0 => gl,
                2 => gr,
                _ => 1.0,
            };
            let (xf, curve) = if i < NUM_DECKS { (if external { 1.0 } else { xf } * m.deck_level.get() as f32, if external { 0.0 } else { m.fader_curve.get() as f32 }) } else { (xf, 1.0) };
            d.fader(buf, past.as_deref_mut(), xf, curve, rate);
            // PAD FX, on this deck alone.
            if i < NUM_DECKS {
                let beat = d.bpm_now().filter(|b| *b > 0.0).map(|b| f64::from(rate) * 60.0 / b);
                self.cfx.pad(i, buf, rate, beat);
                self.fx.pad(i, buf, rate, beat);
                let now = merge::DeckNow { beat: d.is_playing().then(|| d.beat_now()).flatten(), beat_frames: beat };
                if !external && self.merge.deck(i, buf, past.as_deref_mut(), now, rate) {
                    d.set_playing(false);
                }
                if external {
                    self.fx.split(i, buf, rate, beat);
                }
            }
            if let Some(past) = past.as_deref() {
                if !std::mem::replace(&mut any_past, true) {
                    past_mix.fill(0.0);
                }
                for (o, s) in past_mix.iter_mut().zip(past) {
                    *o += s;
                }
            }
            // A channel being recorded, as it goes to the mix.
            let whole = sum(&mut self.whole, buf, past.as_deref());
            let sampler = i >= NUM_DECKS + NUM_PREVIEW;
            if (rec_source >= 1 && usize::from(rec_source) == i + 1 && i < NUM_DECKS) || (rec_source == 5 && sampler) {
                for (o, s) in self.rec_buf.iter_mut().zip(whole) {
                    *o += s;
                }
            }
            let (mut pl, mut pr) = (0f32, 0f32);
            if external && !sampler {
                self.outs.add(if i < NUM_DECKS { i } else { external::PREVIEW }, whole);
            }
            // Through an effect unit, or straight to the mix (the sampler's players by way of
            // the sampler's CFX).
            let unit = if external { None } else { self.fx.unit_for_deck(i, frames) };
            let to = match unit {
                Some(u) => &mut self.fx.bus[u][..frames * 2],
                None if sampler => &mut *sampler_bus,
                None => &mut *mix,
            };
            for (o, s) in to.chunks_exact_mut(2).zip(buf.chunks_exact(2)) {
                o[0] += s[0];
                o[1] += s[1];
            }
            for s in whole.chunks_exact(2) {
                pl = pl.max(s[0].abs());
                pr = pr.max(s[1].abs());
            }
            hold_peak(&self.shared.peaks[i], pl, pr);
        }
        // Effect units: the decks' buses, then those on the main mix.
        let beat = |d: &Deck| d.bpm_now().filter(|b| *b > 0.0).map(|b| f64::from(rate) * 60.0 / b);
        let decks = &self.decks;
        self.fx.mix_buses(mix, rate, |n| decks.get(n).and_then(beat));
        let lead = self.leader.or_else(|| (0..NUM_DECKS).find(|&i| self.decks[i].is_playing())).and_then(|i| beat(&self.decks[i]));
        let sampler_bus = &mut self.sampler_bus[..frames * 2];
        if external {
            self.fx.split(external::SAMPLER, sampler_bus, rate, lead);
        } else {
            self.cfx.run(cfx::SAMPLER, sampler_bus, rate, lead);
        }
        for (o, s) in mix.iter_mut().zip(sampler_bus.iter()) {
            *o += s;
        }
        if !external {
            self.merge.mix(mix, rate);
        }
        let click_deck = clicks.and_then(|c| c.2);
        // Outside, the metronome goes with the sampler.
        let clicked = if external { &mut *sampler_bus } else { &mut *mix };
        self.clicker.run(clicked, rate, clicks.map(|c| (c.0, c.1)), |b| click_deck.map_or(b as i64 % 4 == 0, |d| b >= 0.0 && decks[d].downbeat(b as usize)), click);
        if external {
            self.outs.add(external::SAMPLER, sampler_bus);
        } else {
            self.fx.master(mix, rate, lead);
            self.cfx.run(cfx::MASTER, mix, rate, lead);
        }
        if any_past {
            for (o, s) in mix.iter_mut().zip(&self.past_mix) {
                *o += s;
            }
        }
        if !external {
            self.mic.run(mix, rate, lead);
        }
        // Master: balance and gain (eased).
        let bal = m.balance.get() as f32;
        let (bl, br) = (if bal > 0.0 { 1.0 - bal } else { 1.0 }, if bal < 0.0 { 1.0 + bal } else { 1.0 });
        let target = m.gain.get() as f32;
        let ease = 1.0 - (-1.0 / (rate as f32 * 0.01)).exp();
        // The booth: the same sound before the master level, with a level of its own.
        let booth = &mut self.booth[..frames * 2];
        let booth_gain = m.booth_gain.get() as f32;
        for (o, s) in booth.chunks_exact_mut(2).zip(mix.chunks_exact(2)) {
            self.booth_gain_now += (booth_gain - self.booth_gain_now) * ease;
            o[0] = s[0] * self.booth_gain_now * bl;
            o[1] = s[1] * self.booth_gain_now * br;
        }
        self.booth_limiter.set_rate(f64::from(rate));
        self.booth_limiter.process(booth);
        let (mut pl, mut pr) = (0f32, 0f32);
        for fr in mix.chunks_exact_mut(2) {
            self.master_gain_now += (target - self.master_gain_now) * ease;
            fr[0] *= self.master_gain_now * bl;
            fr[1] *= self.master_gain_now * br;
            pl = pl.max(fr[0].abs());
            pr = pr.max(fr[1].abs());
        }
        // Headphones (Mixxx's EngineMixer): headMix -1 is cue only, +1 the master only; split
        // puts the cue (mono) left and the master (mono) right; then headGain.
        if headphones {
            let hm = m.head_mix.get() as f32;
            let (cue_g, main_g) = (0.5 * (1.0 - hm), 0.5 * (1.0 + hm));
            let split = m.head_split.get_bool();
            let hg = m.head_gain.get() as f32;
            let head = &mut self.head[..frames * 2];
            for ((h, c), x) in head.chunks_exact_mut(2).zip(pfl.chunks_exact(2)).zip(mix.chunks_exact(2)) {
                self.head_mix_now[0] += (cue_g - self.head_mix_now[0]) * ease;
                self.head_mix_now[1] += (main_g - self.head_mix_now[1]) * ease;
                self.head_gain_now += (hg - self.head_gain_now) * ease;
                let (l, r) = (c[0] * self.head_mix_now[0] + x[0] * self.head_mix_now[1], c[1] * self.head_mix_now[0] + x[1] * self.head_mix_now[1]);
                let (l, r) = if split { (0.5 * (c[0] + c[1]), 0.5 * (x[0] + x[1])) } else { (l, r) };
                h[0] = (l * self.head_gain_now).clamp(-1.0, 1.0);
                h[1] = (r * self.head_gain_now).clamp(-1.0, 1.0);
            }
        }
        // The limiter keeps a hot master under full scale instead of clipping it.
        self.limiter.set_rate(f64::from(rate));
        self.limiter.process(mix);
        if self.shared.mirroring.load(Relaxed) {
            for f in mix.chunks_exact(2) {
                // A full queue means the second output stalled: newest frames win.
                let _ = self.shared.mirror.force_push([f[0], f[1]]);
            }
        }
        if self.shared.recording.load(Relaxed) {
            let src: &[f32] = if rec_source == 0 { mix } else { &self.rec_buf[..mix.len()] };
            for f in src.chunks_exact(2) {
                if self.shared.record.push([f[0], f[1]]).is_err() {
                    self.shared.record_lost.fetch_add(1, Relaxed);
                }
            }
        }
        let last = self.shared.peaks.len() - 1;
        hold_peak(&self.shared.peaks[last], pl, pr);
        let fall = (frames as f32 / rate as f32 * 4.0).min(1.0);
        for (v, p) in self.master_vu.iter_mut().zip([pl, pr]) {
            *v = if p > *v { p } else { *v - (*v - p) * fall };
        }
        m.vu_meter_left.publish(f64::from(self.master_vu[0].min(1.0)));
        m.vu_meter_right.publish(f64::from(self.master_vu[1].min(1.0)));
        m.vu_meter.publish(f64::from(self.master_vu[0].max(self.master_vu[1]).min(1.0)));
        if pl.max(pr) > 1.0 {
            self.master_peak_hold = rate;
        }
        self.master_peak_hold = self.master_peak_hold.saturating_sub(frames as u32);
        m.peak_indicator.publish((self.master_peak_hold > 0) as u8 as f64);
        m.limiter_active.publish(self.limiter.active() as u8 as f64);
    }
}

/// Of half, same or double the leader's tempo, the multiple closest to the deck's own tempo;
/// SYNC RATE ×2 or ×½ picks double or half. Without `multiples` it is the leader's own.
fn tempo_multiple(d: &Deck, leader_bpm: f64, multiples: bool) -> Option<f64> {
    let file = d.c.file_bpm.get();
    if file <= 0.0 || leader_bpm <= 0.0 {
        return None;
    }
    let rate = d.c.p.sync_rate.get();
    if rate == 2.0 || rate == 0.5 {
        return Some(rate);
    }
    if !multiples {
        return Some(1.0);
    }
    [0.5, 1.0, 2.0].into_iter().min_by(|a, b| ((leader_bpm * a / file).ln().abs()).total_cmp(&(leader_bpm * b / file).ln().abs()))
}

/// Set a deck's tempo to the leader's (or a multiple of it); the rate slider follows.
fn follow_tempo(d: &Deck, leader_bpm: f64, multiples: bool) {
    let Some(m) = tempo_multiple(d, leader_bpm, multiples) else { return };
    let ratio = leader_bpm * m / d.c.file_bpm.get();
    d.c.rate_ratio.publish(ratio);
    let range = d.c.rate_range.get().max(1e-6);
    d.c.rate.publish(d.c.rate_dir.get() * (ratio - 1.0) / range);
}

/// The playing deck whose beat the sampler takes: the sync leader, else the first with a grid.
fn beat_deck(decks: &[Deck], leader: Option<usize>) -> Option<usize> {
    let n = NUM_DECKS.min(decks.len());
    leader.filter(|&l| l < n && decks[l].is_playing()).or_else(|| (0..n).find(|&i| decks[i].is_playing() && decks[i].bpm_now().is_some()))
}

/// The beat the sampler's Q waits for: the sequencer's while it plays, else the sync leader's
/// (or a playing deck's) while it plays: (beat index, BPM).
fn q_beat(seq: &seq::SeqCore, decks: &[Deck], leader: Option<usize>) -> Option<(f64, f64)> {
    if let Some(b) = seq.beat() {
        return Some((b, seq.c.bpm.get()));
    }
    let d = beat_deck(decks, leader)?;
    Some((decks[d].beat_now()?, decks[d].bpm_now()?))
}

impl Core {
    /// Frames to the next beat the sampler's Q waits for; None when there is no beat to wait for.
    fn q_frames(&self, rate: u32) -> Option<f64> {
        let (b, bpm) = q_beat(&self.seq, &self.decks, self.leader)?;
        let unit = Some(self.master.quantize.looping.get()).filter(|u| *u > 0.0)?;
        let mut left = (b / unit).ceil() * unit - b;
        // At a beat now (within a frame's worth): that is the one.
        let frame_beats = bpm / 60.0 / f64::from(rate.max(1));
        if left > unit - frame_beats * 0.5 {
            left = 0.0;
        }
        Some(left * 60.0 / bpm.max(1.0) * f64::from(rate))
    }
}

fn hold_peak(p: &[AtomicU32; 2], l: f32, r: f32) {
    for (a, v) in p.iter().zip([l, r]) {
        let old = f32::from_bits(a.load(Relaxed));
        if v > old {
            a.store(v.to_bits(), Relaxed);
        }
    }
}

/// The handle the app keeps.
pub struct Engine {
    pub controls: Arc<Registry>,
    pub master: Arc<MasterControls>,
    /// The effect units.
    pub fx: Arc<fx::FxControls>,
    /// SOUND COLOR FX: each channel's effect and knob, and PARAM.
    pub cfx: Arc<cfx::CfxControls>,
    /// MERGE FX: its two units and what MERGE FX1–4 are made of.
    pub merge: Arc<merge::MergeControls>,
    /// The microphone.
    pub mic: Arc<mic::MicControls>,
    mic_input: Arc<mic::Input>,
    mic_stream: Mutex<Option<output::Capture>>,
    /// Why the microphone's stream did not open, or stopped.
    mic_error: Arc<Mutex<Option<String>>>,
    /// The sampler deck's sequencer.
    pub seq: Arc<seq::SeqControls>,
    /// Ableton Link.
    pub link: link::Link,
    seq_recorded: Arc<ArrayQueue<(u8, f64)>>,
    decks: Vec<Arc<DeckControls>>,
    shared: Arc<Shared>,
    output: Mutex<Option<output::Output>>,
    /// PC MASTER OUT's stream, while on.
    mirror_out: Mutex<Option<output::Mirror>>,
    /// The audio-thread half, kept here so the output can be opened again on another device.
    core: Mutex<Option<Arc<Mutex<Core>>>>,
    error: Mutex<Option<String>>,
    /// Channels given a keylock stretcher. One is made when a track is first loaded into
    /// the channel, not at start: each holds about 1.5 MB, and most of the 21 channels (the
    /// sampler's 16, the preview, decks 3–4) often never play.
    stretched: Vec<AtomicBool>,
    /// The effect units' sounds for Mixer Mode External are made the first time it is on.
    has_voices: AtomicBool,
}

impl Engine {
    /// The stretcher for deck `i`'s parts past the effects (STEM FX); only the decks have any.
    fn stretch_past(&self, i: usize, rate: u32) {
        if i < NUM_DECKS {
            let _ = self.shared.cmds.push((i, DeckCmd::StretchPast(signalsmith_stretch::Stretch::preset_default(2, rate))));
        }
    }

    /// Build the engine and its audio-thread half, without opening an output (tests, or to
    /// drive [`Core::process`] yourself).
    pub fn offline() -> (Engine, Core) {
        let reg = Arc::new(Registry::new());
        let master = Arc::new(MasterControls::new(&reg));
        let mut channels = Vec::new();
        for n in 1..=NUM_DECKS as u8 {
            // Odd decks on the crossfader's left, even ones on its right, as in Mixxx.
            channels.push((Channel::Deck(n), Kind::Deck, if n % 2 == 1 { 0.0 } else { 2.0 }));
        }
        channels.push((Channel::Preview, Kind::Preview, 1.0));
        for n in 1..=NUM_SAMPLERS as u8 {
            channels.push((Channel::Sampler(n), Kind::Sampler, 1.0));
        }
        let mut decks = Vec::new();
        let mut cores = Vec::new();
        let mut notices = Vec::new();
        for (ch, kind, orient) in channels {
            let dc = Arc::new(DeckControls::new(&reg, &ch.group(), kind, orient));
            decks.push(dc.clone());
            let q = Arc::new(ArrayQueue::new(256));
            notices.push(q.clone());
            cores.push(Deck::new(dc, q, None));
        }
        for (item, v) in [("num_decks", NUM_DECKS), ("num_samplers", NUM_SAMPLERS), ("num_preview_decks", NUM_PREVIEW)] {
            let c = reg.add("[App]", item, Behavior::Plain, v as f64, false);
            // The name before Mixxx 2.4.
            reg.alias(ConfigKey::new("[Master]", item), c.key.clone());
        }
        let fxc = Arc::new(fx::FxControls::new(&reg));
        let cfxc = Arc::new(cfx::CfxControls::new(&reg, &decks[..NUM_DECKS]));
        let mergec = Arc::new(merge::MergeControls::new(&reg));
        let micc = Arc::new(mic::MicControls::new(&reg));
        let mic_input = Arc::new(mic::Input::new());
        let seqc = Arc::new(seq::SeqControls::new(&reg));
        let seq_recorded = Arc::new(ArrayQueue::new(seq::MAX_HITS));
        let shared = Arc::new(Shared {
            cmds: ArrayQueue::new(1024),
            seq_cmds: ArrayQueue::new(64),
            clips: ArrayQueue::new(64),
            trash: ArrayQueue::new(1024),
            load: AtomicU32::new(0),
            main_pair: AtomicU8::new(0),
            head_pair: AtomicU8::new(NO_PAIR),
            booth_pair: AtomicU8::new(NO_PAIR),
            external: external::Routing::new(),
            voices: ArrayQueue::new(1),
            peaks: (0..=cores.len()).map(|_| [AtomicU32::new(0), AtomicU32::new(0)]).collect(),
            pending_tracks: notices.iter().map(|_| AtomicU32::new(0)).collect(),
            notices,
            record: ArrayQueue::new(RECORD_FRAMES),
            recording: AtomicBool::new(false),
            record_source: AtomicU8::new(0),
            record_lost: AtomicU64::new(0),
            mirror: Arc::new(ArrayQueue::new(output::MIRROR_FRAMES)),
            mirroring: AtomicBool::new(false),
            rate: AtomicU32::new(48_000),
        });
        let (link, link_core) = link::Link::new();
        let core = Core {
            link: link_core,
            link_now: None,
            reg: reg.clone(),
            shared: shared.clone(),
            decks: cores,
            master: master.clone(),
            buf: vec![0.0; MAX_FRAMES * 2],
            past: vec![0.0; MAX_FRAMES * 2],
            past_mix: vec![0.0; MAX_FRAMES * 2],
            whole: vec![0.0; MAX_FRAMES * 2],
            rec_buf: vec![0.0; MAX_FRAMES * 2],
            mix: vec![0.0; MAX_FRAMES * 2],
            pfl: vec![0.0; MAX_FRAMES * 2],
            head: vec![0.0; MAX_FRAMES * 2],
            head_mix_now: [1.0, 0.0],
            head_gain_now: 1.0,
            limiter: dsp::Limiter::new(48_000.0),
            master_gain_now: 1.0,
            master_vu: [0.0; 2],
            master_peak_hold: 0,
            leader: None,
            q_pending: 0,
            fx: fx::FxCore::new(fxc.clone()),
            cfx: cfx::CfxCore::new(cfxc.clone()),
            merge: merge::MergeCore::new(mergec.clone()),
            mic: mic::MicCore::new(micc.clone(), mic_input.clone()),
            outs: external::Outs::new(),
            booth: vec![0.0; MAX_FRAMES * 2],
            booth_gain_now: 1.0,
            booth_limiter: dsp::Limiter::new(48_000.0),
            sampler_bus: vec![0.0; MAX_FRAMES * 2],
            seq: seq::SeqCore::new(seqc.clone(), seq_recorded.clone()),
            clicker: seq::Clicker::default(),
        };
        let stretched = decks.iter().map(|_| AtomicBool::new(false)).collect();
        let engine = Engine { controls: reg, master, decks, fx: fxc, cfx: cfxc, merge: mergec, mic: micc, mic_input, mic_stream: Mutex::new(None), mic_error: Default::default(), seq: seqc, link, seq_recorded, shared, output: Mutex::new(None), mirror_out: Mutex::new(None), core: Mutex::new(None), error: Mutex::new(None), stretched, has_voices: AtomicBool::new(false) };
        (engine, core)
    }

    /// Build the engine and start playing as `cfg` says. A failed output is reported by
    /// [`Engine::error`]; the engine still works, silently.
    pub fn start(cfg: &OutputConfig) -> Engine {
        let (engine, core) = Engine::offline();
        *engine.core.lock().unwrap() = Some(Arc::new(Mutex::new(core)));
        engine.reopen(cfg);
        engine
    }

    /// Open the output again as `cfg` says (another device, buffer or routing), without
    /// stopping the decks: the old stream closes, the same engine plays on the new one.
    /// A failed output is reported by [`Engine::error`].
    pub fn reopen(&self, cfg: &OutputConfig) {
        let Some(core) = self.core.lock().unwrap().clone() else { return };
        let old_rate = self.output.lock().unwrap().take().map_or(48_000, |o| o.rate);
        self.set_routing(cfg.main_pair, cfg.head_pair);
        self.set_booth(cfg.booth_pair);
        let top = [cfg.head_pair, cfg.booth_pair].into_iter().chain(cfg.external).flatten().fold(cfg.main_pair, u8::max);
        match output::Output::open(cfg.device.as_deref(), cfg.buffer, 2 * u16::from(top) + 2, core) {
            Ok(o) => {
                // Keylock stretchers are made for one output rate; remake them for another.
                if o.rate != old_rate {
                    for i in (0..self.decks.len()).filter(|&i| self.stretched[i].load(Relaxed)) {
                        let st = signalsmith_stretch::Stretch::preset_default(2, o.rate);
                        let _ = self.shared.cmds.push((i, DeckCmd::Stretch(st)));
                        self.stretch_past(i, o.rate);
                    }
                }
                *self.output.lock().unwrap() = Some(o);
                *self.error.lock().unwrap() = None;
            }
            Err(e) => *self.error.lock().unwrap() = Some(e),
        }
    }

    /// Which output pairs carry the master and the headphones (0 = channels 1–2). Pairs the
    /// open device lacks are ignored: the master falls back to 1–2, the headphones are off.
    pub fn set_routing(&self, main_pair: u8, head_pair: Option<u8>) {
        self.shared.main_pair.store(main_pair, Relaxed);
        self.shared.head_pair.store(head_pair.unwrap_or(NO_PAIR), Relaxed);
    }

    /// The output pair of the booth, if any; not one the master or the headphones have.
    pub fn set_booth(&self, pair: Option<u8>) {
        self.shared.booth_pair.store(pair.unwrap_or(NO_PAIR), Relaxed);
    }

    /// Mixer Mode External: every deck, the sampler and the preview on a pair of its own; None:
    /// Internal. An output whose pair the open device lacks is not heard.
    pub fn set_external(&self, pairs: Option<&external::Pairs>) {
        if pairs.is_some() && !self.has_voices.swap(true, Relaxed) {
            let _ = self.shared.voices.push(fx::Voices::new());
        }
        self.shared.external.set(pairs);
    }

    /// Whether Mixer Mode is External now.
    pub fn is_external(&self) -> bool {
        self.shared.external.on()
    }

    /// PC MASTER OUT: play the master on `device` (None: the system's default) as well, or
    /// stop (`on` false). Returns the error when the second output cannot open.
    pub fn set_pc_master_out(&self, on: bool, device: Option<&str>) -> Result<(), String> {
        let mut m = self.mirror_out.lock().unwrap();
        *m = None;
        self.shared.mirroring.store(false, Relaxed);
        while self.shared.mirror.pop().is_some() {}
        if !on {
            return Ok(());
        }
        let shared = self.shared.clone();
        let o = output::Mirror::open(device, self.shared.mirror.clone(), move || shared.rate.load(Relaxed))?;
        self.shared.mirroring.store(true, Relaxed);
        *m = Some(o);
        Ok(())
    }

    /// Listen to `channel` (from 0) of the input `device` (None: the system's default), or, with
    /// no input, to nothing. This may wait for the system to ask whether the app may use the
    /// microphone, so not on the UI's thread. A failure is told by [`Engine::take_mic_error`].
    pub fn set_mic(&self, input: Option<(Option<&str>, u16)>) {
        let mut stream = self.mic_stream.lock().unwrap();
        *stream = None;
        self.mic_input.begin(0);
        *self.mic_error.lock().unwrap() = None;
        let Some((device, channel)) = input else { return };
        let to = output::Mic { to: self.mic_input.clone(), channel, of: Default::default() };
        match output::Capture::open(device, to, self.mic_error.clone()) {
            Ok(s) => *stream = Some(s),
            Err(e) => *self.mic_error.lock().unwrap() = Some(e),
        }
    }

    /// Why the microphone does not work, told once.
    pub fn take_mic_error(&self) -> Option<String> {
        self.mic_error.lock().unwrap().take()
    }

    #[cfg(test)]
    fn mic_input(&self) -> &mic::Input {
        &self.mic_input
    }

    /// Output channels of the open stream.
    pub fn channels(&self) -> u16 {
        self.output.lock().unwrap().as_ref().map(|o| o.channels).unwrap_or(0)
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    /// The output's sample rate, once it runs.
    pub fn sample_rate(&self) -> Option<u32> {
        self.output.lock().unwrap().as_ref().map(|o| o.rate)
    }

    /// The controls of a channel.
    pub fn deck(&self, ch: Channel) -> &DeckControls {
        &self.decks[ch.index()]
    }

    /// Send a command to a channel.
    pub fn send(&self, ch: Channel, cmd: DeckCmd) {
        self.collect();
        let i = ch.index();
        let switching = matches!(cmd, DeckCmd::Load { .. } | DeckCmd::Unload);
        // The channel's keylock stretcher, made with its first track (here, off the audio thread).
        if matches!(cmd, DeckCmd::Load { .. }) && !self.stretched[i].load(Relaxed) {
            let rate = self.output.lock().unwrap().as_ref().map_or(48_000, |o| o.rate);
            if self.shared.cmds.push((i, DeckCmd::Stretch(signalsmith_stretch::Stretch::preset_default(2, rate)))).is_ok() {
                self.stretched[i].store(true, Relaxed);
                self.stretch_past(i, rate);
            }
        }
        if switching {
            self.shared.pending_tracks[i].fetch_add(1, Relaxed);
        }
        if self.shared.cmds.push((i, cmd)).is_err() && switching {
            self.shared.pending_tracks[i].fetch_sub(1, Relaxed);
        }
    }

    /// The sound MERGE FX `t` (from 0) repeats (part 0, REPEAT SAMPLE) or drops (part 1,
    /// SAMPLER).
    pub fn set_merge_clip(&self, t: usize, part: usize, clip: Option<merge::Clip>) {
        let _ = self.shared.clips.push((t, part, clip));
    }

    /// Tell the sequencer something (a pattern, an erase).
    pub fn send_seq(&self, cmd: seq::SeqCmd) {
        let _ = self.shared.seq_cmds.push(cmd);
    }

    /// A hit the sequencer recorded: (slot, beat).
    pub fn take_seq_hit(&self) -> Option<(u8, f64)> {
        self.seq_recorded.pop()
    }

    /// What to record: 0 the master, 1–4 a deck's channel, 5 the sampler.
    pub fn set_record_source(&self, source: u8) {
        self.shared.record_source.store(source.min(5), Relaxed);
    }

    /// Start or stop handing the recording source to [`Engine::take_recorded`].
    pub fn set_recording(&self, on: bool) {
        self.shared.recording.store(on, Relaxed);
        if on {
            while self.shared.record.pop().is_some() {}
            self.shared.record_lost.store(0, Relaxed);
        }
    }

    /// Move the recorded master frames so far into `out`; returns the frames lost since
    /// recording started (the reader was too slow).
    pub fn take_recorded(&self, out: &mut Vec<[f32; 2]>) -> u64 {
        while let Some(f) = self.shared.record.pop() {
            out.push(f);
        }
        self.shared.record_lost.load(Relaxed)
    }

    /// The next change a channel made that the app should keep, if any.
    pub fn take_notice(&self, ch: Channel) -> Option<perform::Notice> {
        // The UI can switch tracks before the audio thread has consumed the load.
        if self.shared.pending_tracks[ch.index()].load(std::sync::atomic::Ordering::Acquire) != 0 {
            return None;
        }
        self.shared.notices[ch.index()].pop()
    }

    /// Free what the audio thread let go of.
    pub fn collect(&self) {
        while self.shared.trash.pop().is_some() {}
    }

    /// Share of the buffer time spent rendering (0–1).
    pub fn cpu_load(&self) -> f32 {
        f32::from_bits(self.shared.load.load(Relaxed))
    }

    /// Post-fader output peak of a channel since the last call.
    pub fn take_peak(&self, ch: Channel) -> [f32; 2] {
        let p = &self.shared.peaks[ch.index()];
        [f32::from_bits(p[0].swap(0, Relaxed)), f32::from_bits(p[1].swap(0, Relaxed))]
    }

    /// Master output peak since the last call.
    pub fn take_master_peak(&self) -> [f32; 2] {
        let p = self.shared.peaks.last().unwrap();
        [f32::from_bits(p[0].swap(0, Relaxed)), f32::from_bits(p[1].swap(0, Relaxed))]
    }

    pub fn set(&self, c: &Control, v: f64) {
        self.controls.set(c, v);
    }
}

pub use output::{default_output, input_channels, input_devices, output_channels, output_devices, output_info};

/// Where the engine plays.
#[derive(Clone, Debug, Default)]
pub struct OutputConfig {
    /// Device by name; None: the system default.
    pub device: Option<String>,
    /// Buffer in frames; 0: the device's default.
    pub buffer: u32,
    /// Output pair of the master (0 = channels 1–2).
    pub main_pair: u8,
    /// Output pair of the headphones; None: no headphone output.
    pub head_pair: Option<u8>,
    /// Output pair of the booth; None: no booth output.
    pub booth_pair: Option<u8>,
    /// Mixer Mode External's outputs: the device is opened wide enough for them, the mode itself
    /// is [`Engine::set_external`]'s.
    pub external: external::Pairs,
}

#[cfg(test)]
mod tests;
