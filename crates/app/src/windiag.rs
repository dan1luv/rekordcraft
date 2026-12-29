//! Diagnostic branch only, never merged: export from the running app to the drive RC_DRIVE and
//! log once a second how old the last frame is.
use crate::App;
use rekordcraft_core::export::ExportRequest;
use std::io::Write;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static T0: OnceLock<Instant> = OnceLock::new();
static FRAME: AtomicU64 = AtomicU64::new(0);
static PHASE: AtomicUsize = AtomicUsize::new(0);
static STATE: Mutex<String> = Mutex::new(String::new());

fn ms() -> u64 {
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn log(s: &str) {
    let Ok(p) = std::env::var("RC_LOG") else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{:7} {s}", ms());
    }
}

pub fn wav(path: &std::path::Path, seconds: u32, seed: u32) {
    let (rate, mut d) = (44100u32, Vec::new());
    let mut r = seed.wrapping_mul(2654435761) | 1;
    for i in 0..rate * seconds {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        let at = f64::from(i % (rate / 2)) / f64::from(rate);
        let s = (std::f64::consts::TAU * 60.0 * at).sin() * (-at * 20.0).exp() * 20000.0 + f64::from((r >> 20) as i32 - 2048);
        for _ in 0..2 {
            d.extend((s as i16).to_le_bytes());
        }
    }
    let mut o = Vec::new();
    o.extend(b"RIFF");
    o.extend((36 + d.len() as u32).to_le_bytes());
    o.extend(b"WAVEfmt ");
    o.extend(16u32.to_le_bytes());
    for v in [1u16, 2] {
        o.extend(v.to_le_bytes());
    }
    o.extend(rate.to_le_bytes());
    o.extend((rate * 4).to_le_bytes());
    for v in [4u16, 16] {
        o.extend(v.to_le_bytes());
    }
    o.extend(b"data");
    o.extend((d.len() as u32).to_le_bytes());
    o.extend(d);
    std::fs::write(path, o).unwrap();
}

pub fn tick(app: &mut App, ctx: &eframe::egui::Context) {
    let Ok(drive) = std::env::var("RC_DRIVE") else { return };
    let drive = std::path::PathBuf::from(drive);
    if T0.get().is_none() {
        ms();
        log("first frame");
        std::thread::spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let age = ms().saturating_sub(FRAME.load(Relaxed));
            let state = STATE.try_lock().map(|s| s.clone()).unwrap_or_default();
            log(&format!("phase {} age {age} {}{state}", PHASE.load(Relaxed), if age > 5000 { "STUCK " } else { "" }));
        });
    }
    if ctx.input(|i| i.pointer.any_pressed()) {
        log(&format!("pressed at {:?} scale {}", ctx.pointer_latest_pos(), ctx.pixels_per_point()));
    }
    let last = FRAME.swap(ms(), Relaxed);
    if ms() - last > 1000 {
        log(&format!("slow frame: {} ms", ms() - last));
    }
    let jobs: Vec<String> = app.jobs.drive_jobs().iter().map(|d| format!("{}/{} {}", d.progress.done, d.progress.total, d.progress.text)).collect();
    *STATE.lock().unwrap() = format!("jobs {jobs:?} status {:?}", app.status);
    let phase = PHASE.load(Relaxed);
    let next = |s: &str| {
        log(s);
        PHASE.store(phase + 1, Relaxed);
    };
    let req = |app: &App| ExportRequest { playlist_ids: app.lib.playlists.iter().map(|p| p.id).collect(), ..app.collection_export() };
    let idle = !app.jobs.busy();
    match phase {
        0 if ms() > 4000 => {
            // The files are made by the script (RC_MUSIC), so that no frame is slow for them.
            let dir = std::path::PathBuf::from(std::env::var("RC_MUSIC").unwrap());
            let files: Vec<_> = (0..12).map(|i| dir.join(format!("Дорожка №{i}.wav"))).collect();
            let ids = app.lib.import_paths(&files);
            let p = app.lib.create_playlist("Test");
            app.lib.playlist_mut(p).unwrap().track_ids = ids;
            let _ = app.lib.save();
            let view = std::env::var("RC_VIEW").unwrap_or_default();
            if view == "settings" || view == "all" {
                app.device_cache(&drive).node = if view == "all" { crate::DevNode::All } else { crate::DevNode::Settings };
                app.set_view(crate::View::Device(drive));
            }
            if view == "playlist" {
                app.set_view(crate::View::Playlist(p));
            }
            next("library made");
            if std::env::var("RC_MANUAL").is_ok() {
                PHASE.store(100, Relaxed);
            }
        }
        1 if app.devices.contains(&drive) => {
            let r = req(app);
            app.export_to(drive, r);
            next("export 1 (tracks not analysed)");
        }
        2 | 4 if app.confirm.is_some() && ms() % 5000 < 4800 => {}
        2 | 4 if app.confirm.is_some() => {
            log("a question is open");
            let c = app.confirm.take().unwrap();
            app.apply_confirmed(c);
        }
        2 if idle => next(&format!("export 1 done: {}", app.status)),
        3 => {
            let r = req(app);
            app.export_to(drive, r);
            next("export 2 (all there already)");
        }
        4 if idle => next(&format!("export 2 done: {}", app.status)),
        5 if std::env::var("RC_HANG").is_ok() => {
            next("sleeping on purpose");
            std::thread::sleep(std::time::Duration::from_secs(20));
            log("FINISHED");
        }
        5 => {
            app.target_device = Some(drive);
            app.ask_sync();
            next(&format!("sync asked, {}", app.confirm.is_some()));
        }
        6 => {
            if let Some(c) = app.confirm.take() {
                app.apply_confirmed(c);
            }
            next("sync");
        }
        7 if idle => {
            next(&format!("sync done: {}", app.status));
            log("FINISHED");
        }
        _ => {}
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
}
