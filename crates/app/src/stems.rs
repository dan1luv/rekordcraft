//! STEMS: a deck's track split into its parts by Stemd (<https://github.com/NTSR-Division/stemd>),
//! a separate program. rekordcraft has no separation model of its own; it offers to download
//! Stemd when STEMS is switched on ([`engine`]).
//!
//! A Stemd that is already open on this computer is used as it is; otherwise rekordcraft starts
//! the installed one without a window, reachable from this computer only, and stops it when it
//! quits. A worker per track uploads the audio, asks for the parts around the playhead first and
//! hands the pieces to the engine as they come. The protocol is Stemd's `docs/api.md`, version 2.

pub mod engine;
pub mod layout;
pub mod vocal;

use rekordcraft_engine::stems::Stems;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// Where Stemd comes from.
pub const HOME_PAGE: &str = "https://github.com/NTSR-Division/stemd";

/// The rate Stemd's models work at.
const MODEL_RATE: u32 = 44_100;
/// The port a Stemd opened by the user listens on.
const USER_PORT: u16 = 8420;
/// The longest track separated, in minutes: 12 bytes a frame are kept here, more in Stemd.
const MAX_MINUTES: u32 = 15;
/// How long a running Stemd may take to answer, and one that may still be loading.
const BUSY: Duration = Duration::from_secs(3);
const LOADING: Duration = Duration::from_millis(300);

/// Stemd's separation models, by its own names for them. The user chooses.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
pub enum Model {
    #[default]
    Fast,
    Balanced,
    Quality,
}

impl Model {
    pub const ALL: [Model; 3] = [Model::Fast, Model::Balanced, Model::Quality];

    /// The name Stemd takes, also its file's.
    fn file(self) -> &'static str {
        match self {
            Model::Fast => "htdemucs",
            Model::Balanced => "htdemucs_ft",
            Model::Quality => "stemd_roformer",
        }
    }

    /// The download, in bytes.
    pub fn size(self) -> u64 {
        match self {
            Model::Fast => 168_005_865,
            Model::Balanced => 672_024_519,
            Model::Quality => 250_585_752,
        }
    }

    pub fn licence(self) -> &'static str {
        match self {
            Model::Fast | Model::Balanced => "for scientific purposes only",
            Model::Quality => "for non-commercial use only (CC BY-NC-SA)",
        }
    }

    /// By Stemd's own measurements.
    pub fn about(self) -> &'static str {
        match self {
            Model::Fast => "The quickest: a 6-minute track in about 20 s on an M1 Pro.",
            Model::Balanced => "A little cleaner: a 6-minute track in about 50 s on an M1 Pro.",
            Model::Quality => "The cleanest vocals, drums and instruments: a 6-minute track in about 110 s on an M1 Pro.",
        }
    }

    /// Whether Stemd has it already.
    pub fn there(self) -> bool {
        let dir = dirs::data_local_dir().map(|d| d.join(if cfg!(windows) { r"stemd\data\models" } else { "stemd/models" }));
        dir.is_some_and(|d| d.join(format!("{}.safetensors", self.file())).is_file())
    }
}

/// How Stemd is to be found and run.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Config {
    /// The program chosen by hand; `None` looks in the usual places.
    pub path: Option<PathBuf>,
    pub model: Model,
}

/// What the Preferences page shows.
#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    /// Not needed so far.
    Idle,
    Starting,
    /// The model's first download, per cent.
    Downloading(u8),
    /// Running, with the preset it separates with; `own`: started by rekordcraft.
    Running { preset: String, own: bool },
    Failed(String),
}

static STATUS: Mutex<Status> = Mutex::new(Status::Idle);
static SERVER: Mutex<Option<Server>> = Mutex::new(None);
static CHILD: Mutex<Option<Child>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
struct Server {
    port: u16,
    own: bool,
    config: Config,
}

pub fn status() -> Status {
    lock(&STATUS).clone()
}

/// The Stemd program: the one chosen, or the installed one.
pub fn find(config: &Config) -> Option<PathBuf> {
    if let Some(p) = &config.path {
        // The app bundle holds the program.
        let inside = p.join("Contents/MacOS/stemd");
        return [inside, p.clone()].into_iter().find(|p| p.is_file());
    }
    let mut places: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        let app = "Applications/Stemd.app/Contents/MacOS/stemd";
        places.push(PathBuf::from("/").join(app));
        places.extend(dirs::home_dir().map(|h| h.join(app)));
    } else if cfg!(windows) {
        places.extend(dirs::data_local_dir().map(|d| d.join(r"Programs\Stemd\stemd-server.exe")));
        places.extend(std::env::var_os("ProgramFiles").map(|d| PathBuf::from(d).join(r"Stemd\stemd-server.exe")));
    } else {
        places.push("/usr/bin/stemd".into());
    }
    places.push(engine::own_program());
    places.into_iter().find(|p| p.is_file())
}

/// Stop the Stemd that rekordcraft started.
pub fn shutdown() {
    if let Some(mut c) = lock(&CHILD).take() {
        // Under macOS and Linux the shell around it sees its input close and stops Stemd.
        if c.stdin.take().is_none() || cfg!(windows) {
            let _ = c.kill();
        }
        let _ = c.wait();
        *lock(&STATUS) = Status::Idle;
    }
}

/// Start `program`, its messages going to the returned readers. It must not outlive rekordcraft,
/// however that ends.
fn spawn(program: &std::path::Path, args: &[String]) -> std::io::Result<(Child, Vec<Box<dyn Read + Send>>)> {
    #[cfg(unix)]
    {
        // The shell waits for its input to close, which it does when rekordcraft is gone.
        let script = r#""$0" "$@" 2>&1 </dev/null & p=$!; exec >/dev/null 2>&1; cat; kill $p; wait $p"#;
        let mut c = Command::new("/bin/sh").arg("-c").arg(script).arg(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let out = c.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        Ok((c, vec![Box::new(out)]))
    }
    #[cfg(not(unix))]
    {
        let mut c = Command::new(program);
        c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW
            c.creation_flags(0x0800_0000);
        }
        let mut c = c.spawn()?;
        let (out, err) = (c.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?, c.stderr.take().ok_or(std::io::ErrorKind::BrokenPipe)?);
        Ok((c, vec![Box::new(out), Box::new(err)]))
    }
}

/// The per cent in Stemd's download messages: `… htdemucs.safetensors: 34% (59/168 MB)`.
fn download_percent(line: &str) -> Option<u8> {
    let (before, _) = line.split_once("% (")?;
    before.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok().filter(|p| *p <= 100)
}

/// Whether a Stemd answers. One that is still loading its model takes the connection and says
/// nothing, so the wait is short.
fn health(port: u16, wait: Duration) -> Option<Value> {
    let (code, body) = request_within(port, "GET", "/v2/health", Body::Empty, wait).ok()?;
    let v: Value = serde_json::from_slice(&body).ok()?;
    (code == 200 && v["model_id"].is_string()).then_some(v)
}

fn running(v: &Value, own: bool) {
    let preset = v["preset"].as_str().or(v["model"].as_str()).unwrap_or_default().to_string();
    *lock(&STATUS) = Status::Running { preset, own };
}

/// The port of a Stemd that answers, started if need be. `wanted` ends the wait; `download`:
/// the user agreed to download a missing model.
fn ensure(config: &Config, download: bool, wanted: &dyn Fn() -> bool) -> Result<u16, String> {
    let mut server = lock(&SERVER);
    if let Some(s) = server.as_ref().filter(|s| !s.own || s.config == *config) {
        if let Some(v) = health(s.port, BUSY) {
            running(&v, s.own);
            return Ok(s.port);
        }
    }
    *server = None;
    if let Some(v) = health(USER_PORT, BUSY) {
        running(&v, false);
        *server = Some(Server { port: USER_PORT, own: false, config: config.clone() });
        return Ok(USER_PORT);
    }
    if !download && !config.model.there() {
        return Err("Stemd's model is not downloaded".into());
    }
    let port = start(config, wanted).inspect_err(|e| {
        shutdown();
        *lock(&STATUS) = if wanted() { Status::Failed(e.clone()) } else { Status::Idle };
    })?;
    *server = Some(Server { port, own: true, config: config.clone() });
    Ok(port)
}

fn start(config: &Config, wanted: &dyn Fn() -> bool) -> Result<u16, String> {
    shutdown();
    let program = find(config).ok_or("Stemd is not installed")?;
    *lock(&STATUS) = Status::Starting;
    let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    let mut args: Vec<String> = ["--headless", "--no-mdns", "--max-sessions", "8"].map(String::from).to_vec();
    args.extend(["--bind".into(), format!("127.0.0.1:{port}")]);
    args.extend(["--max-track-minutes".into(), MAX_MINUTES.to_string()]);
    args.extend(["--demucs-model".into(), config.model.file().into()]);
    // Its own cache: the user's Stemd may be opened beside this one.
    if let Some(d) = dirs::cache_dir() {
        args.extend(["--cache-dir".into(), d.join("rekordcraft").join("stems").to_string_lossy().into_owned()]);
    }
    let (child, out) = spawn(&program, &args).map_err(|e| format!("Stemd could not be started: {e}"))?;
    *lock(&CHILD) = Some(child);
    // Its messages: the download's progress, and why it stopped if it does.
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    for out in out {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut out = BufReader::new(out);
            let mut line = Vec::new();
            // Read to the end whether or not anyone listens: a full pipe would stall it.
            while out.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let _ = tx.send(String::from_utf8_lossy(&line).trim().to_string());
                line.clear();
            }
        });
    }
    drop(tx);
    let (mut last, mut heard) = (String::new(), Instant::now());
    loop {
        if let Some(v) = health(port, LOADING) {
            running(&v, true);
            return Ok(port);
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(l) => {
                heard = Instant::now();
                if let Some(p) = download_percent(&l) {
                    *lock(&STATUS) = Status::Downloading(p);
                }
                // The error itself, not the causes listed after it.
                if !l.is_empty() && !last.starts_with("Error:") {
                    last = l;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return Err(format!("Stemd stopped: {last}")),
        }
        if heard.elapsed() > Duration::from_secs(120) {
            return Err("Stemd does not answer".into());
        }
        if !wanted() {
            return Err("Stemd was not needed any more".into());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// HTTP to this computer
// ---------------------------------------------------------------------------------------------

enum Body<'a> {
    Empty,
    Json(&'a str),
    /// Interleaved samples, sent as `f32le`.
    Pcm(&'a [f32]),
}

/// One request. HTTP/1.0: the answer ends with the connection, so there are no chunks to undo.
fn request(port: u16, method: &str, path: &str, body: Body) -> std::io::Result<(u16, Vec<u8>)> {
    request_within(port, method, path, body, Duration::from_secs(60))
}

fn request_within(port: u16, method: &str, path: &str, body: Body, wait: Duration) -> std::io::Result<(u16, Vec<u8>)> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(500))?;
    s.set_read_timeout(Some(wait))?;
    s.set_write_timeout(Some(Duration::from_secs(60)))?;
    let (len, kind) = match &body {
        Body::Empty => (0, ""),
        Body::Json(j) => (j.len(), "Content-Type: application/json\r\n"),
        Body::Pcm(p) => (p.len() * 4, "Content-Type: application/octet-stream\r\n"),
    };
    s.write_all(format!("{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n{kind}Content-Length: {len}\r\n\r\n").as_bytes())?;
    let sent = match body {
        Body::Empty => Ok(()),
        Body::Json(j) => s.write_all(j.as_bytes()),
        Body::Pcm(p) => p.chunks(1 << 16).try_for_each(|c| s.write_all(&c.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>())),
    };
    // A refusal may come before the whole body went out: the answer says why.
    let mut raw = Vec::new();
    let read = s.read_to_end(&mut raw);
    let bad = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        sent?;
        read?;
        return Err(bad());
    };
    let head = String::from_utf8_lossy(&raw[..end]).into_owned();
    let code = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or_else(bad)?;
    let body = raw.split_off(end + 4);
    let length = head.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse::<usize>().ok());
    if length.is_some_and(|l| l != body.len()) {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok((code, body))
}

fn json(port: u16, method: &str, path: &str, body: Body) -> Result<(u16, Value), String> {
    let (code, body) = request(port, method, path, body).map_err(|e| format!("Stemd does not answer: {e}"))?;
    Ok((code, serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

// ---------------------------------------------------------------------------------------------
// A track's separation
// ---------------------------------------------------------------------------------------------

/// A track being separated, or separated. The worker stops when every deck let go of it.
pub struct Track {
    pub stems: Arc<Stems>,
    pub four: bool,
    config: Config,
    /// The samples it belongs to.
    samples: Weak<Vec<f32>>,
    error: Arc<Mutex<Option<String>>>,
}

impl Track {
    /// Whether these are the parts of `samples`, split as asked.
    pub fn fits(&self, samples: &Arc<Vec<f32>>, four: bool, config: &Config) -> bool {
        self.four == four && self.config == *config && Weak::ptr_eq(&self.samples, &Arc::downgrade(samples))
    }

    pub fn error(&self) -> Option<String> {
        lock(&self.error).clone()
    }

    /// Start separating a decoded track.
    pub fn start(samples: &Arc<Vec<f32>>, rate: u32, four: bool, config: &Config, ctx: eframe::egui::Context) -> Track {
        let stems = Arc::new(Stems::new(samples.len() / 2, four));
        let error = Arc::new(Mutex::new(None));
        let t = Track { stems: stems.clone(), four, config: config.clone(), samples: Arc::downgrade(samples), error: error.clone() };
        let (samples, config) = (samples.clone(), config.clone());
        std::thread::spawn(move || {
            let run = || {
                if samples.len() / 2 > (MAX_MINUTES * 60 * rate) as usize {
                    return Err(format!("Tracks longer than {MAX_MINUTES} minutes are not separated"));
                }
                let port = ensure(&config, false, &|| Arc::strong_count(&stems) > 1)?;
                separate(port, samples, rate, &stems, 0, &|| Arc::strong_count(&stems) > 1, &|| ctx.request_repaint())
            };
            if let Err(e) = run() {
                *lock(&error) = Some(e);
            }
            ctx.request_repaint();
        });
        t
    }
}

/// Which samples the server can send now, by its session view.
struct Ready {
    complete: bool,
    /// Spans of samples in its memory.
    spans: Vec<(usize, usize)>,
    /// Per part, spans of whole grid pieces on its disk.
    stored: Vec<Vec<(usize, usize)>>,
    stride: usize,
}

impl Ready {
    fn new(view: &Value) -> Ready {
        let spans = |v: &Value| -> Vec<(usize, usize)> {
            v.as_array().into_iter().flatten().filter_map(|s| Some((s[0].as_u64()? as usize, s[1].as_u64()? as usize))).collect()
        };
        let stored = view["stems"].as_array().into_iter().flatten();
        let stored = stored.map(|s| if s["stored"] == "whole" { vec![(0, usize::MAX)] } else { spans(&s["pieces"]) }).collect();
        Ready { complete: view["complete"] == true, spans: spans(&view["ready"]), stored, stride: view["grid"]["stride_frames"].as_u64().unwrap_or(0) as usize }
    }

    fn has(&self, from: usize, to: usize) -> bool {
        let within = |v: &[(usize, usize)], a: usize, b: usize| v.iter().any(|&(x, y)| x <= a && b <= y);
        if self.complete || within(&self.spans, from, to) {
            return true;
        }
        if self.stride == 0 || self.stored.is_empty() {
            return false;
        }
        // Piece by piece of the server's grid, from its memory or its disk.
        (from / self.stride..=(to - 1) / self.stride).all(|k| {
            let (a, b) = (from.max(k * self.stride), to.min((k + 1) * self.stride));
            within(&self.spans, a, b) || self.stored.iter().all(|s| within(s, k, k + 1))
        })
    }
}

/// Extra samples fetched around a piece for the rate conversion.
const TAPS: usize = 64;

/// Have a track separated into `stems`, as long as it is `wanted`; `later`: how far behind the
/// decks' tracks (Stemd takes the lowest first).
#[allow(clippy::too_many_arguments)]
fn separate(port: u16, samples: Arc<Vec<f32>>, rate: u32, stems: &Stems, later: u32, wanted: &dyn Fn() -> bool, repaint: &dyn Fn()) -> Result<(), String> {
    let names: &[&str] = if stems.parts() == 3 { &["vocals", "other", "bass"] } else { &["vocals", "harmonics"] };
    let ratio = f64::from(MODEL_RATE) / f64::from(rate);
    let frames = (stems.frames() as f64 * ratio).ceil() as usize;
    if frames == 0 {
        return Ok(());
    }
    let session = {
        let pcm = if rate == MODEL_RATE { samples } else { Arc::new(resample(&samples, 0, ratio, 0..frames)) };
        let peak = pcm.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let peak = if peak <= 16.0 { format!("&peak={peak}") } else { String::new() };
        let path = format!("/v2/sessions?frames={frames}&format=f32le&output_format=pcm16&output_sample_rate={MODEL_RATE}&parts={}{peak}", names.join(","));
        loop {
            if !wanted() {
                return Ok(());
            }
            let (code, v) = json(port, "POST", &path, Body::Pcm(&pcm[..frames * 2]))?;
            match code {
                201 => break v,
                // As many as it takes at once: wait for a place.
                429 => std::thread::sleep(Duration::from_secs(1)),
                _ => return Err(refused(code, &v)),
            }
        }
    };
    let id = session["id"].as_str().ok_or("Stemd sent no session")?.to_string();
    let gain = session["output"]["gain"].as_f64().filter(|g| *g > 0.0).unwrap_or(1.0);
    stems.set_scale((1.0 / 32_767.0 / gain) as f32);
    let path = format!("/v2/sessions/{id}");
    let done = follow(port, &path, stems, names, ratio, frames, later, wanted, repaint);
    let _ = request(port, "DELETE", &path, Body::Empty);
    done
}

fn refused(code: u16, v: &Value) -> String {
    match v["error"].as_str() {
        _ if code == 413 => "The track is too long for Stemd".into(),
        Some(e) => format!("Stemd: {e}"),
        None => format!("Stemd refused the track ({code})"),
    }
}

/// Ask for the parts around the playhead and fetch the pieces as they get ready.
#[allow(clippy::too_many_arguments)]
fn follow(port: u16, path: &str, stems: &Stems, names: &[&str], ratio: f64, frames: usize, later: u32, wanted: &dyn Fn() -> bool, repaint: &dyn Fn()) -> Result<(), String> {
    let mut asked: Option<usize> = None;
    let mut missing: Vec<usize> = (0..stems.pieces()).collect();
    while !missing.is_empty() && wanted() {
        let head = (stems.playhead.load(Relaxed) as usize).min(stems.frames() - 1);
        let at = ((head as f64 * ratio) as usize).min(frames - 1);
        // From the playhead on, then backwards from it; again when it moved elsewhere.
        if asked.is_none_or(|a| a.abs_diff(at) > 5 * MODEL_RATE as usize) {
            let w = serde_json::json!({"regions": [{"at": at, "ahead": frames - at, "priority": later}, {"at": at, "ahead": 0, "behind": at, "priority": later + 60}]});
            let (code, v) = json(port, "PUT", &format!("{path}/window"), Body::Json(&w.to_string()))?;
            if code != 200 {
                return Err(refused(code, &v));
            }
            asked = Some(at);
        }
        let (code, view) = json(port, "GET", path, Body::Empty)?;
        if code != 200 || view["state"] == "closed" {
            return Err(refused(code, &view));
        }
        let ready = Ready::new(&view);
        let cur = head / rekordcraft_engine::stems::PIECE;
        missing.sort_by_key(|&k| if k >= cur { k - cur } else { stems.pieces() + cur - k });
        // The samples a piece needs, with the rate conversion's margin.
        let margin = if ratio == 1.0 { 0 } else { TAPS };
        let span = |k: usize| {
            let r = stems.range(k);
            (((r.start as f64 * ratio) as usize).saturating_sub(margin), ((r.end as f64 * ratio).ceil() as usize + margin).min(frames))
        };
        // A few at a time: the playhead may have moved meanwhile.
        let now: Vec<usize> = missing.iter().copied().filter(|&k| { let (a, b) = span(k); ready.has(a, b) }).take(8).collect();
        for &k in &now {
            let (from, to) = span(k);
            let mut parts = Vec::with_capacity(names.len());
            for name in names {
                let (code, body) = request(port, "GET", &format!("{path}/stems/{name}?from={from}&to={to}"), Body::Empty).map_err(|e| format!("Stemd does not answer: {e}"))?;
                if code != 200 || body.len() != (to - from) * 4 {
                    return Err(refused(code, &serde_json::from_slice(&body).unwrap_or(Value::Null)));
                }
                let pcm = body.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b));
                parts.push(if ratio == 1.0 {
                    pcm.collect()
                } else {
                    let pcm: Vec<f32> = pcm.map(f32::from).collect();
                    resample(&pcm, from, 1.0 / ratio, stems.range(k)).iter().map(|x| x.round() as i16).collect()
                });
            }
            if !stems.set(k, parts) {
                return Err("Stemd sent a wrong piece".into());
            }
        }
        missing.retain(|k| !now.contains(k));
        if now.is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        } else {
            repaint();
        }
    }
    Ok(())
}

/// The frames `out` of stereo `src` converted to `ratio` times its rate; `src` starts at its
/// frame `first`. A windowed sinc, silent beyond the ends.
pub(crate) fn resample(src: &[f32], first: usize, ratio: f64, out: std::ops::Range<usize>) -> Vec<f32> {
    const LOBES: f64 = 24.0;
    const STEPS: usize = 256;
    let cut = ratio.min(1.0) * 0.97;
    // Half the kernel, a Blackman window over the sinc, by distance in lobes.
    let kernel: Vec<f32> = (0..=LOBES as usize * STEPS + 1)
        .map(|i| {
            let x = i as f64 / STEPS as f64;
            let sinc = if i == 0 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
            let w = std::f64::consts::PI * (x / LOBES).min(1.0);
            (cut * sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())) as f32
        })
        .collect();
    let n = src.len() / 2;
    let reach = LOBES / cut;
    let mut v = Vec::with_capacity(out.len() * 2);
    for k in out {
        let t = k as f64 / ratio - first as f64;
        let a = (t - reach).ceil().max(0.0) as usize;
        let b = ((t + reach).floor().max(-1.0) + 1.0) as usize;
        let (mut l, mut r) = (0.0f32, 0.0f32);
        for i in a..b.min(n) {
            let x = (t - i as f64).abs() * cut * STEPS as f64;
            let j = x as usize;
            let g = kernel[j] + (kernel[j + 1] - kernel[j]) * (x - j as f64) as f32;
            l += g * src[i * 2];
            r += g * src[i * 2 + 1];
        }
        v.push(l);
        v.push(r);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_messages_give_the_percent() {
        assert_eq!(download_percent("12:00 INFO htdemucs.safetensors: 34% (59/168 MB)"), Some(34));
        assert_eq!(download_percent("listening on 127.0.0.1:8420"), None);
    }

    #[test]
    fn a_stemd_still_loading_does_not_hold_up_the_check() {
        // Takes connections and never answers.
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let t = Instant::now();
        assert!(health(silent.local_addr().unwrap().port(), LOADING).is_none());
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    }

    #[test]
    fn resampling_keeps_a_tone_and_its_place() {
        let tone = |rate: f64, n: usize| -> Vec<f32> { (0..n).flat_map(|i| { let v = (i as f64 / rate * 1_000.0 * std::f64::consts::TAU).sin() as f32; [v, -v] }).collect() };
        for (a, b) in [(48_000.0, 44_100.0), (44_100.0, 48_000.0), (96_000.0, 44_100.0), (44_100.0, 96_000.0)] {
            let src = tone(a, 20_000);
            let want = tone(b, 9_000);
            // The whole, and a part of it from a part of the source.
            let first = (4_000.0 * a / b) as usize;
            for (src, first) in [(&src[..], 0), (&src[(first - TAPS * 2) * 2..], first - TAPS * 2)] {
                let out = resample(src, first, b / a, 4_000..5_000);
                let worst = out.iter().zip(&want[8_000..]).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
                assert!(worst < 0.003, "{a} to {b}: {worst}");
            }
        }
    }

    #[test]
    fn ready_joins_memory_and_disk() {
        let v = serde_json::json!({"complete": false, "ready": [[0, 150]], "grid": {"stride_frames": 100},
            "stems": [{"stored": "partial", "pieces": [[2, 4]]}, {"stored": "partial", "pieces": [[2, 3]]}]});
        let r = Ready::new(&v);
        assert!(r.has(0, 150) && !r.has(100, 200));
        assert!(r.has(200, 300) && r.has(210, 290) && !r.has(250, 310), "every part must have the piece");
    }

    /// A stand-in for Stemd: takes a track, has the first piece at once and the rest later.
    #[test]
    fn a_track_is_uploaded_and_its_parts_fetched_by_the_playhead() {
        use rekordcraft_engine::stems::PIECE;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let n = PIECE * 2 + 1_000;
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = log.clone();
        std::thread::spawn(move || {
            let mut views = 0;
            for s in listener.incoming() {
                let mut s = BufReader::new(s.unwrap());
                let (mut line, mut len) = (String::new(), 0);
                s.read_line(&mut line).unwrap();
                let first = line.trim().to_string();
                while { line.clear(); s.read_line(&mut line).unwrap() > 2 } {
                    if let Some(l) = line.strip_prefix("Content-Length: ") {
                        len = l.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                s.read_exact(&mut body).unwrap();
                let mut code = 200;
                let out = if first.starts_with("POST") {
                    code = 201;
                    assert_eq!(len, n * 8);
                    br#"{"id":"abc","output":{"gain":0.5}}"#.to_vec()
                } else if let Some((name, q)) = first.split_once("/stems/").and_then(|x| x.1.split_once('?')) {
                    let nums: Vec<usize> = q.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
                    let v: i16 = if name == "vocals" { 100 } else { -200 };
                    v.to_le_bytes().repeat((nums[1] - nums[0]) * 2)
                } else {
                    views += 1;
                    let ready = if views < 4 { PIECE + 5 } else { n };
                    let v = serde_json::json!({"state": "open", "complete": false, "ready": [[0, ready]], "stems": [], "grid": {"stride_frames": 1000}});
                    v.to_string().into_bytes()
                };
                lock(&seen).push(first);
                let s = s.get_mut();
                s.write_all(format!("HTTP/1.0 {code} OK\r\ncontent-length: {}\r\n\r\n", out.len()).as_bytes()).unwrap();
                s.write_all(&out).unwrap();
            }
        });
        let stems = Arc::new(Stems::new(n, false));
        let deck = stems.clone();
        separate(port, Arc::new(vec![0.25; n * 2]), MODEL_RATE, &stems, 0, &|| true, &|| ()).unwrap();
        assert_eq!(deck.done(), 1.0);
        let log = lock(&log);
        assert!(log[0].starts_with("POST /v2/sessions?frames=") && log[0].contains("parts=vocals,harmonics") && log[0].contains("peak=0.25"), "{}", log[0]);
        assert!(log[1].starts_with("PUT /v2/sessions/abc/window"));
        let fetched: Vec<_> = log.iter().filter(|l| l.contains("/stems/vocals")).collect();
        assert_eq!(fetched.len(), 3);
        assert!(fetched[0].contains("from=0&"));
        assert!(log.last().unwrap().starts_with("DELETE /v2/sessions/abc"));
    }
    /// With a real Stemd: `STEMD=<program> STEMD_TRACK=<44.1 kHz stereo f32le file>`, the
    /// model downloaded. Prints how long each step takes.
    #[test]
    #[ignore = "needs Stemd"]
    fn live() {
        let config = Config { path: Some(std::env::var_os("STEMD").unwrap().into()), model: Model::Fast };
        let raw = std::fs::read(std::env::var_os("STEMD_TRACK").unwrap()).unwrap();
        let pcm: Vec<f32> = raw.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        for (rate, four) in [(MODEL_RATE, true), (48_000, false)] {
            let n = (pcm.len() / 2) * rate as usize / MODEL_RATE as usize;
            let pcm = Arc::new(if rate == MODEL_RATE { pcm.clone() } else { resample(&pcm, 0, f64::from(rate) / f64::from(MODEL_RATE), 0..n) });
            let t0 = Instant::now();
            let t = Track::start(&pcm, rate, four, &config, eframe::egui::Context::default());
            let head = n / 2;
            t.stems.playhead.store(head as u64, Relaxed);
            let mut first = None;
            while t.stems.done() < 1.0 {
                assert_eq!(t.error(), None);
                if first.is_none() && t.stems.at(head as f64) {
                    first = Some(t0.elapsed());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            println!("{rate} Hz, four {four}: playhead after {first:?}, whole after {:?}, {:?}", t0.elapsed(), status());
        }
        shutdown();
        assert_eq!(status(), Status::Idle);
    }
}
