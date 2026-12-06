//! Track playback: the whole track is decoded to memory, a cpal stream plays it with linear
//! resampling to the output rate.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct State {
    /// Stereo interleaved samples.
    samples: Arc<Vec<f32>>,
    rate: u32,
    /// Position in source frames.
    pos: f64,
    playing: bool,
    /// Loop in source frames.
    looping: Option<(f64, f64)>,
    /// Vinyl-style scrubbing: playback follows `target` (source frames) at a smoothed speed.
    scrub: Option<Scrub>,
    /// Metronome: beat times in source frames, `true` on downbeats. Empty when off.
    clicks: Arc<Vec<(f64, bool)>>,
    /// The click sounding now: (phase, frequency in Hz, gain).
    click: Option<(f32, f32, f32)>,
    /// Output peak per channel since the UI last read it.
    peak: [f32; 2],
    /// Share of each buffer's time spent rendering it (smoothed).
    load: f32,
    /// Master gain (linear) the UI asks for, and the one applied now, eased towards it so a
    /// turn of the knob does not click.
    master: f32,
    master_now: f32,
    /// Playback speed (1 = the track's own tempo): the deck's tempo and pitch bend.
    speed: f64,
}

#[derive(Default, Clone, Copy)]
struct Scrub {
    target: f64,
    /// Current speed in source frames per output frame.
    vel: f64,
    /// Smoothed output gain, so a hand at rest is silent instead of a DC click.
    gain: f32,
}

impl State {
    fn frames(&self) -> usize {
        self.samples.len() / 2
    }
}

pub struct Player {
    state: Arc<Mutex<State>>,
    _stream: Option<cpal::Stream>,
    pub error: Option<String>,
    pub track_id: Option<u32>,
    loading: Option<(u32, Receiver<Result<crate::wave::WaveData, String>>)>,
    /// High-resolution waveform of the loaded track.
    pub wave: Option<Arc<crate::wave::WaveData>>,
    /// Compute the waveform when loading (off for the browser's preview player).
    waves: bool,
}

impl Player {
    pub fn new() -> Self {
        let state = Arc::new(Mutex::new(State { master: 1.0, master_now: 1.0, speed: 1.0, ..State::default() }));
        match open_stream(state.clone()) {
            Ok((stream, _)) => Player { state, _stream: Some(stream), error: None, track_id: None, loading: None, wave: None, waves: true },
            Err(e) => Player { state, _stream: None, error: Some(e), track_id: None, loading: None, wave: None, waves: true },
        }
    }

    /// A player for listening from the browser's Preview column: no waveform analysis, so it
    /// starts sooner.
    pub fn preview() -> Self {
        Player { waves: false, ..Player::new() }
    }

    /// Start decoding a track in the background; playback position resets to `start_s`.
    pub fn load(&mut self, id: u32, path: PathBuf, ctx: eframe::egui::Context) {
        {
            let mut s = self.state.lock().unwrap();
            s.playing = false;
            s.samples = Arc::new(Vec::new());
            s.pos = 0.0;
            s.looping = None;
        }
        self.track_id = Some(id);
        self.wave = None;
        let (tx, rx) = channel();
        self.loading = Some((id, rx));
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
        let (id, rx) = self.loading.as_ref()?;
        let msg = rx.try_recv().ok()?;
        let id = *id;
        self.loading = None;
        if self.track_id != Some(id) {
            return None;
        }
        match msg {
            Ok(w) => {
                let mut s = self.state.lock().unwrap();
                s.samples = w.samples.clone();
                s.rate = w.rate;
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
        !self.state.lock().unwrap().samples.is_empty()
    }

    pub fn is_playing(&self) -> bool {
        self.state.lock().unwrap().playing
    }

    pub fn set_playing(&self, on: bool) {
        let mut s = self.state.lock().unwrap();
        s.playing = on && !s.samples.is_empty();
    }

    pub fn position_s(&self) -> f64 {
        let s = self.state.lock().unwrap();
        if s.rate == 0 {
            0.0
        } else {
            s.pos / f64::from(s.rate)
        }
    }

    pub fn duration_s(&self) -> f64 {
        let s = self.state.lock().unwrap();
        if s.rate == 0 {
            0.0
        } else {
            s.frames() as f64 / f64::from(s.rate)
        }
    }

    pub fn seek(&self, t: f64) {
        let mut s = self.state.lock().unwrap();
        let max = s.frames() as f64;
        s.pos = (t * f64::from(s.rate)).clamp(0.0, max);
    }

    /// Start scrubbing at the current position (normal playback pauses meanwhile).
    pub fn begin_scrub(&self) {
        let mut s = self.state.lock().unwrap();
        let pos = s.pos;
        s.scrub = Some(Scrub { target: pos, vel: 0.0, gain: 0.0 });
    }

    /// Move the scrub target to `t` seconds.
    pub fn scrub_to(&self, t: f64) {
        let mut s = self.state.lock().unwrap();
        let max = s.frames() as f64;
        let target = (t * f64::from(s.rate)).clamp(0.0, max);
        if let Some(sc) = s.scrub.as_mut() {
            sc.target = target;
        }
    }

    /// Where the scrub is heading (seconds), if scrubbing.
    pub fn scrub_target(&self) -> Option<f64> {
        let s = self.state.lock().unwrap();
        let r = f64::from(s.rate.max(1));
        s.scrub.map(|sc| sc.target / r)
    }

    /// Stop scrubbing: the position lands on the target; playback resumes if `play`.
    pub fn end_scrub(&self, play: bool) {
        let mut s = self.state.lock().unwrap();
        if let Some(sc) = s.scrub.take() {
            s.pos = sc.target;
        }
        s.playing = play && !s.samples.is_empty();
    }

    /// Metronome clicks at these beat times (seconds, `true` = downbeat); empty turns it off.
    pub fn set_metronome(&self, beats_s: &[(f64, bool)]) {
        let mut s = self.state.lock().unwrap();
        let r = f64::from(s.rate.max(1));
        s.clicks = Arc::new(beats_s.iter().map(|(t, d)| (t * r, *d)).collect());
        s.click = None;
    }

    pub fn set_loop(&self, range_s: Option<(f64, f64)>) {
        let mut s = self.state.lock().unwrap();
        let r = f64::from(s.rate);
        s.looping = range_s.filter(|(a, b)| b > a).map(|(a, b)| (a * r, b * r));
    }

    pub fn looping(&self) -> Option<(f64, f64)> {
        let s = self.state.lock().unwrap();
        let r = f64::from(s.rate.max(1));
        s.looping.map(|(a, b)| (a / r, b / r))
    }

    pub fn unload(&mut self) {
        let mut s = self.state.lock().unwrap();
        *s = State::default();
        self.track_id = None;
        self.loading = None;
        self.wave = None;
    }

    #[allow(dead_code)]
    /// Output peak (left, right) since the last call.
    pub fn take_peak(&self) -> [f32; 2] {
        let mut s = self.state.lock().unwrap();
        std::mem::take(&mut s.peak)
    }

    /// Set the playback speed (1 = original tempo; the pitch follows).
    pub fn set_speed(&self, speed: f64) {
        self.state.lock().unwrap().speed = speed.clamp(0.25, 4.0);
    }

    /// Set the master gain (linear, 1 = unchanged).
    pub fn set_master(&self, gain: f32) {
        self.state.lock().unwrap().master = gain.max(0.0);
    }

    /// Share of the audio buffer time spent rendering (0–1).
    pub fn cpu_load(&self) -> f32 {
        self.state.lock().unwrap().load
    }
}

/// Metronome sound (0–2, "Click 01–03") and level (0 small, 1 middle, 2 large), as in
/// rekordbox's Audio preferences.
pub static CLICK_SOUND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub static CLICK_LEVEL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
/// The output device by name (None: the system's default) and the buffer size in frames
/// (0: the device's default). Read when a player opens its stream, so at the next start.
pub static OUTPUT_DEVICE: Mutex<Option<String>> = Mutex::new(None);
pub static BUFFER_FRAMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Names of the audio outputs.
pub fn output_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices().map(|ds| ds.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

/// The output in use (by the setting, else the default): its name and sample rate.
pub fn output_info() -> Option<(String, u32)> {
    let d = pick_device()?;
    let name = d.description().ok().map(|x| x.name().to_string()).unwrap_or_default();
    let rate = d.default_output_config().ok()?.sample_rate();
    Some((name, rate))
}

fn pick_device() -> Option<cpal::Device> {
    let host = cpal::default_host();
    let want = OUTPUT_DEVICE.lock().ok().and_then(|g| g.clone());
    if let Some(name) = want {
        if let Some(d) = host.output_devices().ok()?.find(|d| d.description().ok().is_some_and(|x| x.name() == name)) {
            return Some(d);
        }
    }
    host.default_output_device()
}

fn open_stream(state: Arc<Mutex<State>>) -> Result<(cpal::Stream, u32), String> {
    let device = pick_device().ok_or("no audio output device")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let mut cfg = config.config();
    let out_rate = cfg.sample_rate;
    let channels = cfg.channels as usize;
    let frames = BUFFER_FRAMES.load(std::sync::atomic::Ordering::Relaxed);
    cfg.buffer_size = if frames > 0 { cpal::BufferSize::Fixed(frames) } else { cpal::BufferSize::Default };
    let stream = device
        .build_output_stream::<f32, _, _>(
            cfg,
            move |out: &mut [f32], _| {
                let t0 = std::time::Instant::now();
                let Ok(mut s) = state.try_lock() else {
                    out.fill(0.0);
                    return;
                };
                render(&mut s, out, channels, out_rate);
                // Master volume, eased per frame, and held inside full scale.
                let ease = 1.0 - (-1.0 / (out_rate as f32 * 0.01)).exp();
                for fr in out.chunks_mut(channels) {
                    s.master_now += (s.master - s.master_now) * ease;
                    for x in fr.iter_mut() {
                        *x = (*x * s.master_now).clamp(-1.0, 1.0);
                    }
                }
                // Output level (peak per channel, held until the UI reads it) and how much of
                // the buffer's time the rendering took.
                let (mut pl, mut pr) = (0f32, 0f32);
                for fr in out.chunks(channels) {
                    pl = pl.max(fr[0].abs());
                    pr = pr.max(fr.get(1).copied().unwrap_or(fr[0]).abs());
                }
                s.peak = [s.peak[0].max(pl), s.peak[1].max(pr)];
                let dur = (out.len() / channels.max(1)) as f32 / out_rate as f32;
                s.load = 0.9 * s.load + 0.1 * (t0.elapsed().as_secs_f32() / dur.max(1e-6));
            },
            |e| eprintln!("audio stream error: {e}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, out_rate))
}

/// Fill one output buffer from the player state.
fn render(s: &mut State, out: &mut [f32], channels: usize, out_rate: u32) {
    let frames = s.frames();
    if frames < 2 || s.rate == 0 {
        out.fill(0.0);
        return;
    }
    let step = f64::from(s.rate) / f64::from(out_rate);
    let samples = s.samples.clone();
    if let Some(mut sc) = s.scrub {
        // Follow the target like a platter under a hand: the speed eases towards
        // the one that would reach the target in ~25 ms.
        let lag = f64::from(out_rate) * 0.025;
        let ease = 1.0 - (-1.0 / (f64::from(out_rate) * 0.008)).exp();
        for frame in out.chunks_mut(channels) {
            let want = ((sc.target - s.pos) / lag).clamp(-8.0 * step, 8.0 * step);
            sc.vel += (want - sc.vel) * ease;
            s.pos = (s.pos + sc.vel).clamp(0.0, (frames - 2) as f64);
            let speed = (sc.vel / step).abs() as f32;
            let g = (speed * 3.0).min(1.0);
            sc.gain += (g - sc.gain) * 0.01;
            let i = s.pos as usize;
            let f = (s.pos - i as f64) as f32;
            let l = (samples[i * 2] * (1.0 - f) + samples[i * 2 + 2] * f) * sc.gain;
            let r = (samples[i * 2 + 1] * (1.0 - f) + samples[i * 2 + 3] * f) * sc.gain;
            for (c, o) in frame.iter_mut().enumerate() {
                *o = match c {
                    0 => l,
                    1 => r,
                    _ => 0.0,
                };
            }
            if channels == 1 {
                frame[0] = 0.5 * (l + r);
            }
        }
        s.scrub = Some(sc);
        return;
    }
    if !s.playing {
        out.fill(0.0);
        return;
    }
    let step = step * s.speed;
    let clicks = s.clicks.clone();
    let mut next_click = clicks.partition_point(|(f, _)| *f < s.pos);
    let click_step = std::f32::consts::TAU / out_rate as f32;
    let click_decay = (-1.0 / (out_rate as f32 * 0.012)).exp();
    for frame in out.chunks_mut(channels) {
        if let Some((a, b)) = s.looping {
            if s.pos >= b {
                s.pos = a + (s.pos - b);
                next_click = clicks.partition_point(|(f0, _)| *f0 < s.pos);
            }
        }
        let i = s.pos as usize;
        if i + 1 >= frames {
            s.playing = false;
            frame.fill(0.0);
            continue;
        }
        let f = (s.pos - i as f64) as f32;
        let mut l = samples[i * 2] * (1.0 - f) + samples[i * 2 + 2] * f;
        let mut r = samples[i * 2 + 1] * (1.0 - f) + samples[i * 2 + 3] * f;
        // Metronome: a short sine blip on each beat, higher on the downbeat.
        if let Some((at, down)) = clicks.get(next_click) {
            if *at < s.pos + step {
                use std::sync::atomic::Ordering::Relaxed;
                let (hi, lo) = match CLICK_SOUND.load(Relaxed) {
                    1 => (2_400.0, 1_800.0),
                    2 => (1_000.0, 800.0),
                    _ => (1_760.0, 1_320.0),
                };
                let gain = [0.25, 0.5, 0.85][CLICK_LEVEL.load(Relaxed).min(2) as usize];
                s.click = Some((0.0, if *down { hi } else { lo }, gain));
                next_click += 1;
            }
        }
        if let Some((ph, hz, g)) = s.click {
            let v = ph.sin() * g;
            l += v;
            r += v;
            s.click = (g > 0.002).then_some((ph + hz * click_step, hz, g * click_decay));
        }
        for (c, out) in frame.iter_mut().enumerate() {
            *out = match c {
                0 => l,
                1 => r,
                _ => 0.0,
            };
        }
        if channels == 1 {
            frame[0] = 0.5 * (l + r);
        }
        s.pos += step;
    }
}
