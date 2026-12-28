//! Track playback on the shared audio engine (`rekordcraft-engine`). A [`Player`] is the app's
//! handle on one engine channel: it decodes a track in the background (with its waveform),
//! then hands the samples to the engine. State lives in the engine's controls, so a DJ
//! controller and the GUI see the same deck.

use crate::recordings::{Listener, RecordingSettings, Take};
use rekordcraft_engine::control::Control;
use rekordcraft_engine::deck::DeckCmd;
use rekordcraft_engine::external::{Pairs, OUTPUTS};
use rekordcraft_engine::{Channel, Engine};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};

pub use rekordcraft_engine::{CLICK_LEVEL, CLICK_SOUND};

/// The output device by name (None: the system's default) and the buffer size in frames
/// (0: the device's default). Read when the engine starts, so at the next start.
pub static OUTPUT_DEVICE: Mutex<Option<String>> = Mutex::new(None);
pub static BUFFER_FRAMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Output pairs of the master and the headphones; changed at once on a running engine.
static ROUTING: Mutex<Routing> = Mutex::new(Routing { main: 0, head: None, booth: None, external: [None; OUTPUTS] });

/// Output pairs (0 = channels 1–2) of the master, the headphones and the booth, and those Mixer
/// Mode External uses (none while it is off).
#[derive(Clone, Copy, PartialEq)]
pub struct Routing {
    pub main: u8,
    pub head: Option<u8>,
    pub booth: Option<u8>,
    pub external: Pairs,
}

impl Routing {
    /// How many channels it takes.
    fn width(&self) -> u16 {
        let top = [self.head, self.booth].into_iter().chain(self.external).flatten().fold(self.main, u8::max);
        2 * u16::from(top) + 2
    }
}

/// Route the outputs. The device is opened again when they take more channels than before.
pub fn set_routing(to: Routing) {
    let was = ROUTING.lock().map(|mut r| std::mem::replace(&mut *r, to)).unwrap_or(to);
    if let Some(e) = ENGINE.get() {
        e.set_routing(to.main, to.head);
        e.set_booth(to.booth);
        if to.width() > was.width() && to.width() > e.channels() {
            reopen_output();
        }
    }
}

fn output_config() -> rekordcraft_engine::OutputConfig {
    let r = ROUTING.lock().map(|r| *r).unwrap_or_else(|e| *e.into_inner());
    rekordcraft_engine::OutputConfig {
        device: OUTPUT_DEVICE.lock().ok().and_then(|g| g.clone()),
        buffer: BUFFER_FRAMES.load(std::sync::atomic::Ordering::Relaxed),
        main_pair: r.main,
        head_pair: r.head,
        booth_pair: r.booth,
        external: r.external,
    }
}

/// The most output channels a device offers.
pub fn output_channels(device: Option<&str>) -> u16 {
    rekordcraft_engine::output_channels(device)
}

static ENGINE: OnceLock<Engine> = OnceLock::new();

#[cfg(test)]
pub(crate) static ENGINE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn init_offline() {
    ENGINE.get_or_init(|| Engine::offline().0);
}

/// Whether the engine has been started.
pub fn engine_running() -> bool {
    ENGINE.get().is_some()
}

/// The engine, started on first use with the output settings.
pub fn engine() -> &'static Engine {
    let e = ENGINE.get_or_init(|| Engine::start(&output_config()));
    if !PC_STARTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let _ = apply_pc_master_out();
    }
    e
}

static PC_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// PC MASTER OUT: the master also on the computer's own output while the main output is
/// another device (a controller's sound card).
pub static PC_MASTER_OUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Open or close PC MASTER OUT as the setting says, if the engine runs. The computer's output
/// is the system's default when that is not the main output, else the first other output
/// that is not an aggregate. None when on: no such output (the error, if one).
pub fn apply_pc_master_out() -> Result<(), String> {
    let Some(e) = ENGINE.get() else { return Ok(()) };
    let on = PC_MASTER_OUT.load(std::sync::atomic::Ordering::Relaxed);
    let main = OUTPUT_DEVICE.lock().ok().and_then(|g| g.clone());
    let pc = main.as_ref().and_then(|main| {
        rekordcraft_engine::default_output().filter(|d| d != main).or_else(|| {
            output_devices().into_iter().find(|d| d != main && !d.to_lowercase().contains("aggregate"))
        })
    });
    match pc {
        Some(pc) if on => e.set_pc_master_out(true, Some(&pc)),
        _ => e.set_pc_master_out(false, None),
    }
}

/// Open the output again with the current settings (device, buffer, routing), if the
/// engine runs; the decks play on.
pub fn reopen_output() {
    let Some(e) = ENGINE.get() else { return };
    e.reopen(&output_config());
    let _ = apply_pc_master_out();
}

/// Names of the audio outputs.
pub fn output_devices() -> Vec<String> {
    rekordcraft_engine::output_devices()
}

/// The output in use (by the setting, else the default): its name and sample rate.
pub fn output_info() -> Option<(String, u32)> {
    let dev = OUTPUT_DEVICE.lock().ok().and_then(|g| g.clone());
    rekordcraft_engine::output_info(dev.as_deref())
}

/// The master level (linear gain; 1 = unchanged).
pub fn set_master(gain: f32) {
    let e = engine();
    set_if_changed(e, &e.master.gain, f64::from(gain.max(0.0)));
}

/// The crossfader, 0 (left: decks 1, 3) to 1 (right: decks 2, 4).
pub fn set_crossfader(x: f32) {
    let e = engine();
    set_if_changed(e, &e.master.crossfader, f64::from(x.clamp(0.0, 1.0)) * 2.0 - 1.0);
}

/// Share of the audio buffer time spent rendering (0–1).
pub fn cpu_load() -> f32 {
    engine().cpu_load()
}

/// Master output peak (left, right) since the last call.
pub fn take_master_peak() -> [f32; 2] {
    engine().take_master_peak()
}

fn set_if_changed(e: &Engine, c: &Control, v: f64) {
    if (c.get() - v).abs() > 1e-9 {
        e.set(c, v);
    }
}

/// A cue the engine changed, for the library.
pub enum CueChange {
    HotCue { n: u32, at: Option<(f64, Option<f64>)> },
    CuePoint(f64),
}

struct PendingLoad {
    id: u32,
    rx: Receiver<Result<crate::wave::WaveData, String>>,
}

pub struct Player {
    ch: Channel,
    pub error: Option<String>,
    pub track_id: Option<u32>,
    loading: Option<PendingLoad>,
    /// High-resolution waveform of the loaded track.
    pub wave: Option<Arc<crate::wave::WaveData>>,
    /// Compute the waveform when loading (off for the browser's preview player).
    waves: bool,
    /// The loaded track's sample rate and length in frames, known as soon as it is handed to
    /// the engine (the engine's own controls follow at its next buffer).
    rate: u32,
    frames: usize,
    scrub: Option<f64>,
    /// The beat grid last sent to the engine.
    grid_sig: Option<(usize, u64)>,
    /// The cues last published to the engine.
    cues_sig: Option<u64>,
    /// The playhead the GUI shows, carried forward between the engine's buffers.
    smooth: std::cell::Cell<Option<Smooth>>,
}

/// The engine publishes the position once per audio buffer. Drawn as is, the waveform moves in
/// steps of a buffer, unevenly against the screen's frames: on Windows (WASAPI, 10–30 ms
/// buffers that arrive in bursts) it visibly jumps. As Mixxx does, the GUI runs its own clock
/// at the playing speed between buffers and pulls it gently toward each new engine position.
#[derive(Clone, Copy)]
struct Smooth {
    /// Shown position (seconds) at `at`.
    shown: f64,
    at: std::time::Instant,
    /// The engine's position last seen.
    raw: f64,
}

impl Smooth {
    /// A gap larger than this is a seek, a loop or a jump: shown at once.
    const SNAP_S: f64 = 0.05;
    /// Share of the gap to the engine's position closed at each of its buffers.
    const PULL: f64 = 0.25;

    /// The playhead the GUI shows at `now`, from the last one and the engine's position `raw`;
    /// `speed` is how fast the deck moves (seconds of track per second), `moving` whether to
    /// carry it forward at all.
    fn step(prev: Option<Smooth>, raw: f64, now: std::time::Instant, speed: f64, moving: bool) -> Smooth {
        let shown = match prev {
            Some(s) if moving => {
                // Never carry forward more than a few buffers, should the engine stall.
                let dt = now.duration_since(s.at).as_secs_f64().min(0.1);
                let ahead = s.shown + dt * speed;
                if raw == s.raw {
                    // Between buffers, but never far from where the engine stands: a stalled
                    // engine (or a held track) is not run past.
                    ahead.clamp(raw - Smooth::SNAP_S, raw + Smooth::SNAP_S)
                } else if (raw - ahead).abs() > Smooth::SNAP_S {
                    raw
                } else {
                    ahead + (raw - ahead) * Smooth::PULL
                }
            }
            _ => raw,
        };
        Smooth { shown, at: now, raw }
    }

    /// The speed the playhead is carried forward at: the tempo, backwards in reverse; while the
    /// jog holds the track (`scratch2_enable`), the jog's own speed, as the engine plays it.
    fn speed(rate_ratio: f64, reverse: bool, scratching: bool, scratch: f64) -> f64 {
        if scratching {
            return scratch;
        }
        (if reverse { -1.0 } else { 1.0 }) * rate_ratio
    }
}

impl Player {
    /// The player on deck `n` (1–4).
    pub fn deck(n: u8) -> Self {
        Self::on(Channel::Deck(n), true)
    }

    /// A player for listening from the browser's Preview column: no waveform analysis, so it
    /// starts sooner.
    pub fn preview() -> Self {
        Self::on(Channel::Preview, false)
    }

    /// The player on sampler slot `n` (1–16).
    pub fn sampler(n: u8) -> Self {
        Self::on(Channel::Sampler(n), false)
    }

    fn on(ch: Channel, waves: bool) -> Self {
        let e = engine();
        Player { ch, error: e.error(), track_id: None, loading: None, wave: None, waves, rate: 0, frames: 0, scrub: None, grid_sig: None, cues_sig: None, smooth: std::cell::Cell::new(None) }
    }

    fn e(&self) -> &'static Engine {
        engine()
    }

    /// The engine's controls of this player's channel.
    pub fn controls(&self) -> &'static rekordcraft_engine::deck::DeckControls {
        self.c()
    }

    fn c(&self) -> &'static rekordcraft_engine::deck::DeckControls {
        engine().deck(self.ch)
    }

    fn send(&self, cmd: DeckCmd) {
        self.e().send(self.ch, cmd);
    }

    /// Start decoding a track in the background; playback position resets to the start.
    pub fn load(&mut self, id: u32, path: PathBuf, ctx: eframe::egui::Context) {
        self.send(DeckCmd::Unload);
        self.rate = 0;
        self.frames = 0;
        self.scrub = None;
        self.grid_sig = None;
        self.cues_sig = None;
        self.track_id = Some(id);
        self.wave = None;
        let (tx, rx) = channel();
        self.loading = Some(PendingLoad { id, rx });
        let waves = self.waves;
        std::thread::spawn(move || {
            let mut out: Vec<f32> = Vec::new();
            let mut rate = 44_100;
            let r = rekordcraft_core::analysis::decode_file(&path, |buf, ch, r| {
                rate = r;
                for f in buf.chunks_exact(ch) {
                    let l = f[0];
                    let rr = if ch > 1 { f[1] } else { l };
                    out.push(l);
                    out.push(rr);
                }
            });
            let wave = |out: Vec<f32>| if waves { crate::wave::compute(Arc::new(out), rate) } else { crate::wave::bare(Arc::new(out), rate) };
            let _ = tx.send(r.map(|_| wave(out)).map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
    }

    /// Install a finished decode. Returns an error message if decoding failed.
    pub fn poll(&mut self) -> Option<String> {
        let PendingLoad { id, rx } = self.loading.as_ref()?;
        let msg = rx.try_recv().ok()?;
        let id = *id;
        self.loading = None;
        if self.track_id != Some(id) {
            return None;
        }
        match msg {
            Ok(w) => {
                self.rate = w.rate;
                self.frames = w.samples.len() / 2;
                self.send(DeckCmd::Load { samples: w.samples.clone(), rate: w.rate });
                self.c().track_loaded.publish(1.0);
                self.c().playposition.publish(0.0);
                self.wave = Some(Arc::new(w));
                None
            }
            Err(e) => Some(e),
        }
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    pub fn is_ready(&self) -> bool {
        self.frames > 0 && self.rate > 0
    }

    pub fn is_playing(&self) -> bool {
        self.c().play.get_bool()
    }

    pub fn set_playing(&self, on: bool) {
        let on = on && self.is_ready();
        if self.is_playing() != on {
            self.e().set(&self.c().play, on as u8 as f64);
        }
    }

    /// Set the channel's volume (a gain), unless it has it.
    pub fn set_volume(&self, gain: f32) {
        let (v, gain) = (&self.c().volume, f64::from(gain));
        if v.get() != gain {
            self.e().set(v, gain);
        }
    }

    /// The playhead as the GUI shows it: the engine's position, moving smoothly between its
    /// buffers while playing (see [`Smooth`]).
    pub fn position_s(&self) -> f64 {
        let raw = self.c().playposition.get() * self.duration_s();
        let now = std::time::Instant::now();
        let c = self.c();
        // Stopping or starting with Vinyl Speed Adjust it moves at the platter's speed.
        let gliding = c.gliding.get_bool();
        let speed = if gliding { c.glide_speed.get() } else { Smooth::speed(c.rate_ratio.get(), c.reverse.get_bool(), c.p.scratch2_enable.get_bool(), c.p.scratch2.get()) };
        let moving = (self.is_playing() || gliding) && self.scrub.is_none() && speed != 0.0;
        let mut s = Smooth::step(self.smooth.get(), raw, now, speed, moving);
        s.shown = s.shown.clamp(0.0, self.duration_s());
        self.smooth.set(Some(s));
        s.shown
    }

    pub fn duration_s(&self) -> f64 {
        if self.rate == 0 {
            0.0
        } else {
            self.frames as f64 / f64::from(self.rate)
        }
    }

    pub fn seek(&self, t: f64) {
        if !self.is_ready() {
            return;
        }
        let f = (t * f64::from(self.rate)).clamp(0.0, self.frames as f64);
        self.send(DeckCmd::Seek(f));
        // Seen at once by the GUI; the engine confirms at its next buffer.
        self.c().playposition.publish(f / self.frames as f64);
    }

    /// Start scrubbing at the current position (normal playback pauses meanwhile).
    pub fn begin_scrub(&mut self) {
        self.scrub = Some(self.position_s());
        self.send(DeckCmd::BeginScrub);
    }

    /// Move the scrub target to `t` seconds.
    pub fn scrub_to(&mut self, t: f64) {
        if self.scrub.is_some() {
            let t = t.clamp(0.0, self.duration_s());
            self.scrub = Some(t);
            self.send(DeckCmd::ScrubTo(t * f64::from(self.rate)));
        }
    }

    /// Where the scrub is heading (seconds), if scrubbing.
    pub fn scrub_target(&self) -> Option<f64> {
        self.scrub
    }

    /// Stop scrubbing: the position lands on the target; playback resumes if `play`.
    pub fn end_scrub(&mut self, play: bool) {
        if let Some(t) = self.scrub.take() {
            if self.frames > 0 {
                self.c().playposition.publish(t * f64::from(self.rate) / self.frames as f64);
            }
        }
        let play = play && self.is_ready();
        self.send(DeckCmd::EndScrub { play });
        self.c().play.publish(play as u8 as f64);
    }

    /// Metronome clicks at these beat times (seconds, `true` = downbeat); empty turns it off.
    pub fn set_metronome(&self, beats_s: &[(f64, bool)]) {
        let r = f64::from(self.rate.max(1));
        self.send(DeckCmd::Metronome(Arc::new(beats_s.iter().map(|(t, d)| (t * r, *d)).collect())));
    }

    /// The beat grid (seconds, `true` = downbeat), for beat loops, beat jumps, quantize and
    /// `beat_active`. Built and sent only when `sig` (a digest of the grid) changed.
    pub fn set_grid(&mut self, sig: (usize, u64), bpm: f64, beats: impl FnOnce() -> Vec<(f64, bool)>) {
        if !self.is_ready() {
            return;
        }
        // The file's tempo: the grid's own (`Analysis::grid_bpm`). Every time, for a file so
        // short that it loads within one audio buffer: the engine clears the tempo as it takes
        // the unloading of the track before, after this was first told.
        if self.c().file_bpm.get() != bpm {
            self.c().file_bpm.publish(bpm);
        }
        if self.grid_sig == Some(sig) {
            return;
        }
        self.grid_sig = Some(sig);
        let beats_s = beats();
        let r = f64::from(self.rate);
        self.send(DeckCmd::Beats(Arc::new(beats_s.iter().map(|(t, d)| (t * r, *d)).collect())));
    }

    /// Publish the track's hot cues (number, start s, loop end s) and the cue point (s) to the
    /// engine, for controllers. Built and written only when `sig` changed.
    pub fn set_cues(&mut self, sig: u64, cue_point_s: f64, hot: impl FnOnce() -> Vec<(u32, f64, Option<f64>)>) {
        if !self.is_ready() || self.cues_sig == Some(sig) {
            return;
        }
        // The first time for a track: it starts on its cue point, as on a CDJ.
        let first = self.cues_sig.is_none();
        self.cues_sig = Some(sig);
        let r = f64::from(self.rate);
        let c = self.c();
        let hot = hot();
        for (i, h) in c.p.hotcues.iter().enumerate() {
            match hot.iter().find(|(n, _, _)| *n as usize == i + 1) {
                Some((_, a, b)) => {
                    h.position.publish(a * r * 2.0);
                    h.endposition.publish(b.map(|b| b * r * 2.0).unwrap_or(-1.0));
                    h.enabled.publish(1.0);
                    h.kind.publish(if b.is_some() { 4.0 } else { 1.0 });
                }
                None => {
                    h.position.publish(-1.0);
                    h.endposition.publish(-1.0);
                    h.enabled.publish(0.0);
                    h.kind.publish(0.0);
                }
            }
        }
        // Through the deck's queue, after the track's Load (which clears the cue point).
        self.send(DeckCmd::CuePoint(cue_point_s * r));
        if first && !self.is_playing() && cue_point_s > 0.0 {
            self.seek(cue_point_s);
        }
    }

    /// The next cue change the engine made (a controller set or cleared a hot cue, moved the
    /// cue point), in seconds.
    pub fn take_cue_change(&self) -> Option<CueChange> {
        if !self.is_ready() {
            return None;
        }
        let r = f64::from(self.rate.max(1));
        Some(match self.e().take_notice(self.ch)? {
            rekordcraft_engine::perform::Notice::HotCue { n, at } => CueChange::HotCue { n: u32::from(n), at: at.map(|(a, b)| (a / r, b.map(|b| b / r))) },
            rekordcraft_engine::perform::Notice::CuePoint(f) => CueChange::CuePoint(f / r),
        })
    }

    /// Keep the deck in a range (Slicer Loop), or let it go on.
    pub fn set_range(&self, range_s: Option<(f64, f64)>) {
        let r = f64::from(self.rate);
        self.send(DeckCmd::Range(range_s.map(|(a, b)| (a * r, b * r))));
    }

    pub fn set_loop(&self, range_s: Option<(f64, f64)>) {
        let r = f64::from(self.rate);
        let l = range_s.filter(|(a, b)| b > a).map(|(a, b)| (a * r, b * r));
        self.send(DeckCmd::Loop(l));
        let c = self.c();
        if let Some((a, b)) = l {
            c.loop_start.publish(a * 2.0);
            c.loop_end.publish(b * 2.0);
        }
        c.loop_enabled.publish(l.is_some() as u8 as f64);
    }

    /// The loop's points in seconds and whether it is playing. An exited loop keeps its
    /// points, drawn grey, for RELOOP.
    pub fn loop_marks(&self) -> Option<(f64, f64, bool)> {
        let c = self.c();
        let r = f64::from(self.rate.max(1));
        let (a, b) = (c.loop_start.get(), c.loop_end.get());
        (a >= 0.0 && b > a).then(|| (a / 2.0 / r, b / 2.0 / r, c.loop_enabled.get_bool()))
    }

    pub fn looping(&self) -> Option<(f64, f64)> {
        let c = self.c();
        let r = f64::from(self.rate.max(1));
        let (a, b) = (c.loop_start.get(), c.loop_end.get());
        (c.loop_enabled.get_bool() && a >= 0.0 && b > a).then(|| (a / 2.0 / r, b / 2.0 / r))
    }

    pub fn unload(&mut self) {
        self.send(DeckCmd::Unload);
        self.c().play.publish(0.0);
        self.c().track_loaded.publish(0.0);
        self.c().loop_enabled.publish(0.0);
        self.c().playposition.publish(0.0);
        self.track_id = None;
        self.loading = None;
        self.wave = None;
        self.rate = 0;
        self.frames = 0;
        self.scrub = None;
        self.grid_sig = None;
        self.cues_sig = None;
    }

    #[allow(dead_code)]
    /// Output peak (left, right) since the last call.
    pub fn take_peak(&self) -> [f32; 2] {
        self.e().take_peak(self.ch)
    }

    /// The loaded track's parts for the engine, or none.
    pub fn set_stems(&self, stems: Option<Arc<rekordcraft_engine::stems::Stems>>) {
        self.send(DeckCmd::Stems(stems));
    }

    /// A drum loop for a DRUM SWAP slot, or none.
    pub fn set_swap(&self, slot: usize, audio: Option<rekordcraft_engine::swap::Loop>) {
        self.send(DeckCmd::Swap(slot, audio));
    }

    /// Set the playback speed (1 = original tempo; the pitch follows).
    pub fn set_speed(&self, speed: f64) {
        set_if_changed(self.e(), &self.c().rate_ratio, speed.clamp(0.25, 4.0));
    }
}

/// Where a recording comes from.
pub enum Tap {
    /// The mix, a deck or the sampler, as the engine's recording source says.
    Engine,
    /// An audio input.
    Line(Arc<rekordcraft_engine::linein::Line>),
}

impl Tap {
    fn rate(&self) -> u32 {
        match self {
            Tap::Engine => engine().sample_rate().unwrap_or(48_000),
            Tap::Line(l) => l.rate(),
        }
    }

    fn set_recording(&self, on: bool) {
        match self {
            Tap::Engine => engine().set_recording(on),
            Tap::Line(l) => l.set_recording(on),
        }
    }

    fn take(&self, out: &mut Vec<[f32; 2]>) -> u64 {
        match self {
            Tap::Engine => engine().take_recorded(out),
            Tap::Line(l) => l.take(out),
        }
    }

    /// There is nothing more to come.
    fn ended(&self) -> bool {
        matches!(self, Tap::Line(l) if l.error().is_some())
    }
}

/// A recording at work: a thread takes the sound from its source and writes a 24-bit WAV.
pub struct Recorder {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<Result<Option<Take>, String>>>,
    pub path: PathBuf,
    /// Seconds in the file, in milliseconds; -1 while waiting for the first sound.
    ms: Arc<std::sync::atomic::AtomicI64>,
}

/// Default recording folder: Music/rekordcraft/Recordings.
pub fn recordings_dir() -> PathBuf {
    dirs::audio_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from(".")).join("rekordcraft").join("Recordings")
}

pub(crate) fn create_recording(dir: &std::path::Path, name: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    let stem = name.strip_suffix(".wav").unwrap_or(name);
    let mut path = dir.join(name);
    for n in 2u64.. {
        match std::fs::File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => path = dir.join(format!("{stem} ({n}).wav")),
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

impl Recorder {
    pub fn is_active(&self) -> bool {
        self.thread.as_ref().is_some_and(|thread| !thread.is_finished())
    }

    /// Waiting for the first sound; nothing is in the file yet.
    pub fn is_waiting(&self) -> bool {
        self.ms.load(std::sync::atomic::Ordering::Relaxed) < 0
    }

    /// The recording's length so far.
    pub fn seconds(&self) -> f64 {
        self.ms.load(std::sync::atomic::Ordering::Relaxed).max(0) as f64 / 1000.0
    }

    /// Start recording `from` into a new file in the chosen folder.
    pub fn start(dir: &std::path::Path, settings: &RecordingSettings, from: Tap) -> Result<Recorder, String> {
        use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let what = if matches!(from, Tap::Engine) { "mix" } else { "input" };
        let name = format!("{what} {}.wav", chrono::Local::now().format("%Y-%m-%d %H-%M-%S"));
        let (path, file) = create_recording(dir, &name).map_err(|e| format!("{}: {e}", dir.display()))?;
        let rate = from.rate();
        let mut file = std::io::BufWriter::new(file);
        use std::io::Write;
        file.write_all(&wav_header(rate, 0)).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let ms = Arc::new(AtomicI64::new(if settings.start_on_sound { -1 } else { 0 }));
        let listener = Listener::new(settings, rate);
        let (stop2, ms2, path2) = (stop.clone(), ms.clone(), path.clone());
        from.set_recording(true);
        let thread = std::thread::spawn(move || -> Result<Option<Take>, String> {
            // A disk error can end the writer before the user presses STOP.
            struct StopCapture(Tap);
            impl Drop for StopCapture {
                fn drop(&mut self) {
                    self.0.set_recording(false);
                }
            }
            let capture = StopCapture(from);
            write_recording(file, path2, rate, listener, &ms2, |new| {
                let last = stop2.load(Relaxed) || capture.0.ended();
                if last {
                    capture.0.set_recording(false);
                }
                (last, capture.0.take(new))
            })
        });
        Ok(Recorder { stop, thread: Some(thread), path, ms })
    }

    /// Stop and finish the file; `None` when no sound came, and there is no file.
    pub fn stop(mut self) -> Result<Option<Take>, String> {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        match self.thread.take().map(|t| t.join()) {
            Some(Ok(r)) => r,
            Some(Err(_)) => Err("the recording thread failed".into()),
            None => Ok(None),
        }
    }
}

/// Write what `next` hands over (whether it is the last, and the frames lost so far) until the
/// recording ends.
fn write_recording(
    mut file: std::io::BufWriter<std::fs::File>,
    path: PathBuf,
    rate: u32,
    mut listener: Listener,
    ms: &std::sync::atomic::AtomicI64,
    mut next: impl FnMut(&mut Vec<[f32; 2]>) -> (bool, u64),
) -> Result<Option<Take>, String> {
    use std::io::{Seek, SeekFrom, Write};
    let mut new = Vec::with_capacity(48_000);
    let mut frames = Vec::with_capacity(48_000);
    let mut out = Vec::with_capacity(48_000 * 6);
    let lost = loop {
        new.clear();
        frames.clear();
        let (last, dropped) = next(&mut new);
        let on = listener.take(&new, &mut frames);
        out.clear();
        for f in &frames {
            for x in f {
                let v = (x.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                out.extend_from_slice(&v.to_le_bytes()[..3]);
            }
        }
        file.write_all(&out).map_err(|e| e.to_string())?;
        if !listener.waiting() {
            ms.store((listener.frames() * 1000 / u64::from(rate)) as i64, std::sync::atomic::Ordering::Relaxed);
        }
        // A WAV file stops at 4 GiB; its tag needs some room too. A pass adds at most
        // the engine's queue of 4 s.
        let full = listener.frames() * 6 > u64::from(u32::MAX) - (8 << 20);
        if last || !on || full {
            break dropped;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    file.flush().map_err(|e| e.to_string())?;
    let mut f = file.into_inner().map_err(|e| e.to_string())?;
    let frames = listener.frames();
    if frames == 0 {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return Ok(None);
    }
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    f.write_all(&wav_header(rate, (frames * 6) as u32)).map_err(|e| e.to_string())?;
    Ok(Some(Take { path, rate, frames, cuts: listener.into_cuts(), lost }))
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Write stereo samples to a new WAV file in `dir`; a name that is taken gets a number.
pub fn write_wav(dir: &std::path::Path, name: &str, rate: u32, samples: &[f32]) -> Result<PathBuf, String> {
    use std::io::Write;
    let fail = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(fail)?;
    let mut data = wav_header(rate, (samples.len() * 3) as u32).to_vec();
    for x in samples {
        data.extend_from_slice(&((x.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32).to_le_bytes()[..3]);
    }
    let (path, mut file) = create_recording(dir, name).map_err(fail)?;
    file.write_all(&data).map_err(fail)?;
    Ok(path)
}

/// A 24-bit stereo PCM WAV header for `data` bytes of samples.
pub(crate) fn wav_header(rate: u32, data: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    let block = 2 * 3;
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&data.saturating_add(36).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&2u16.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * block).to_le_bytes());
    h[32..34].copy_from_slice(&(block as u16).to_le_bytes());
    h[34..36].copy_from_slice(&24u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The jog held still while playing (vinyl mode): the engine stands, so the waveform must
    /// stand too, not run on at the tempo and jump back when the jog is let go.
    #[test]
    fn a_held_jog_holds_the_waveform() {
        let t0 = std::time::Instant::now();
        let mut s: Option<Smooth> = None;
        let mut shown = 0.0;
        // 60 screen frames over a second, the engine's position fixed at 10 s, the deck still
        // playing at normal speed with the jog touched (scratch speed 0).
        for k in 0..60 {
            let now = t0 + std::time::Duration::from_millis(16 * k);
            let next = Smooth::step(s, 10.0, now, Smooth::speed(1.0, false, true, 0.0), true);
            shown = next.shown;
            s = Some(next);
        }
        assert!((shown - 10.0).abs() < 1e-6, "the waveform ran on to {shown}");
        // Whatever the speed, the shown position never runs far from the engine's while it
        // does not move (an engine stall).
        let mut s: Option<Smooth> = None;
        for k in 0..60 {
            let now = t0 + std::time::Duration::from_millis(16 * k);
            let next = Smooth::step(s, 10.0, now, 1.0, true);
            shown = next.shown;
            s = Some(next);
        }
        assert!(shown - 10.0 <= Smooth::SNAP_S + 1e-9, "ran {} s ahead of the engine", shown - 10.0);
    }

    #[test]
    fn recording_names_never_truncate_an_earlier_take() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("recording-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let name = "mix 2026-01-01 12-00-00.wav";
        let (first, mut take) = create_recording(&dir, name).unwrap();
        take.write_all(b"first").unwrap();
        drop(take);
        let (second, take) = create_recording(&dir, name).unwrap();
        drop(take);
        let bytes = std::fs::read(&first).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(bytes, b"first");
        assert_ne!(first, second);
    }

    #[test]
    fn recording_finishes_when_writer_exits() {
        for result in [Ok(None), Err("disk full".to_string())] {
            let thread = std::thread::spawn(move || result);
            while !thread.is_finished() {
                std::thread::yield_now();
            }
            let recorder = Recorder {
                stop: Arc::default(),
                thread: Some(thread),
                path: PathBuf::new(),
                ms: Arc::default(),
            };
            assert!(!recorder.is_active());
        }
    }

    /// What the writer is handed ends up in the file, with the header it needs.
    #[test]
    fn the_writer_starts_and_ends_with_the_sound() {
        let dir = tempfile::tempdir().unwrap();
        let (path, file) = create_recording(dir.path(), "mix.wav").unwrap();
        let mut file = std::io::BufWriter::new(file);
        std::io::Write::write_all(&mut file, &wav_header(1000, 0)).unwrap();
        let ms = std::sync::atomic::AtomicI64::new(-1);
        let level = |v: f32, n: usize| vec![[v, v]; n];
        let mut sound = [level(0.0, 700), level(0.5, 1000), level(0.0, 3000), level(0.5, 1000), level(0.0, 21_000), level(0.5, 9)].into_iter();
        let listener = Listener::new(&RecordingSettings::default(), 1000);
        let take = write_recording(file, path.clone(), 1000, listener, &ms, |new| {
            new.extend(sound.next().expect("it ends by itself"));
            (false, 0)
        });
        let take = take.unwrap().unwrap();
        assert_eq!(take, Take { path: path.clone(), rate: 1000, frames: 25_200, cuts: vec![4000], lost: 0 });
        assert_eq!(ms.into_inner(), 25_200);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!((bytes.len(), &bytes[..44]), (44 + 25_200 * 6, &wav_header(1000, 25_200 * 6)[..]));
    }

    /// Through the engine: REC waits, and a recording without a sound leaves no file.
    #[test]
    fn a_recording_without_sound_leaves_no_file() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        init_offline();
        let dir = tempfile::tempdir().unwrap();
        let r = Recorder::start(dir.path(), &RecordingSettings::default(), Tap::Engine).unwrap();
        assert!(r.is_waiting() && r.path.is_file());
        assert_eq!(r.stop().unwrap(), None);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
