//! Background work: analysis on a worker pool, export on its own thread.

use rekordcraft_core::masterdb::ReadNotes;
use rekordcraft_core::rbxml::RbCollection;
use eframe::egui;
use rekordcraft_core::analysis::{analyze_file, Analysis};
use rekordcraft_core::applemusic::{edit::Edit, AmLibrary};
use rekordcraft_core::device_import::ImportPlan;
use rekordcraft_core::device_update::{DeviceUpdate, Infos, TrackUpdate};
use rekordcraft_core::export::{export_to_device, sync_device, ExportReport, ExportRequest, SyncPlan};
use rekordcraft_core::library::{Library, Track};
use crate::stems::vocal::Failed;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// Preferences › Analysis › Analysis Process: how many tracks are analysed at once.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
pub enum AnalysisProcess {
    #[default]
    Performance,
    Normal,
    PowerSaving,
}

impl AnalysisProcess {
    /// Threads on a computer with `cores`: all of them, half or a quarter, as in rekordbox, but
    /// never more than eight (each holds a decoded track's data).
    fn threads(self, cores: usize) -> usize {
        let share = match self {
            AnalysisProcess::Performance => cores,
            AnalysisProcess::Normal => cores / 2,
            AnalysisProcess::PowerSaving => cores / 4,
        };
        share.clamp(1, 8)
    }
}

#[test]
fn power_saving_analyses_fewer_tracks_at_once() {
    use AnalysisProcess::*;
    assert_eq!([Performance, Normal, PowerSaving].map(|p| p.threads(8)), [8, 4, 2]);
    assert_eq!([Performance, Normal, PowerSaving].map(|p| p.threads(1)), [1, 1, 1]);
    assert_eq!([Performance, Normal, PowerSaving].map(|p| p.threads(24)), [8, 8, 6]);
}

pub enum Msg {
    Analyzed(u32, Result<Analysis, String>),
    /// An export to or sync of a drive.
    ExportDone(PathBuf, Result<ExportReport, String>),
    /// 3-band waveforms (detail, preview) computed for an existing analysis.
    /// Waveforms recomputed for an older analysis (3-band and detail fields filled).
    ThreeBand(u32, Result<Analysis, String>),
    /// The auto gain (dB) of a track analysed before it was measured.
    AutoGain(u32, Result<f32, String>),
    /// The Music library, read on a thread.
    AppleMusicLoaded(Result<AmLibrary, String>),
    /// An iTunes library XML, and which file it was.
    ItunesLoaded(std::path::PathBuf, Result<AmLibrary, String>),
    /// A Music playlist edit finished: its tracks as Music now has them.
    AppleMusicEdited(String, Result<Vec<String>, String>),
    /// rekordbox's own library, read on a thread, with the signature of its files.
    RekordboxRead(Result<(RbCollection, ReadNotes, String), String>),
    /// rekordbox's Related Tracks lists.
    RelatedRead(Result<Vec<rekordcraft_core::related::RelatedList>, String>),
    /// What the players changed on a drive (Update Collection).
    DeviceCompared(PathBuf, Result<DeviceUpdate, String>),
    /// A track copied from a drive (Import Playlist), by its path there.
    DeviceTrackCopied(String, Result<Box<(Track, Analysis)>, String>),
    /// All of them are, or it was cancelled: the playlists' pictures.
    DeviceImported(Result<Vec<Option<Vec<u8>>>, String>),
    /// It was noted on the drive what was taken from it.
    DeviceMarked(PathBuf, Result<(), String>),
    /// Changes written into rekordbox's library, with the signature of its files after.
    RekordboxWritten(Result<(rekordcraft_core::rbsync::Written, String), String>),
    /// Where the vocals of a track are ([`rekordcraft_core::vocal`]).
    Vocal(u32, Result<Vec<u8>, String>),
    /// What the CUE Analysis Playlist's tracks taught.
    CuesLearnt(Result<rekordcraft_core::intelligent_cue::Trend, String>),
}

#[derive(Clone, Default)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub text: String,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.done as f32 / self.total as f32
        }
    }
}

/// How many drives are written to at the same time, as in rekordbox.
const DRIVES_AT_ONCE: usize = 2;

/// An export to or sync of a drive.
#[derive(Clone)]
pub struct DriveJob {
    pub root: PathBuf,
    pub progress: Progress,
    cancel: Arc<AtomicBool>,
}

impl DriveJob {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Tracks waiting for their vocals to be found, one at a time.
#[derive(Default)]
struct Vocals {
    queue: VecDeque<(u32, PathBuf)>,
    /// Finished since the queue was last empty.
    done: usize,
    /// The track being worked on, and what stops it.
    now: Option<(String, Arc<AtomicBool>)>,
}

pub struct Jobs {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    progress: Arc<Mutex<Option<Progress>>>,
    running: Arc<Mutex<usize>>,
    /// Something else than an export or sync writes to a drive right now.
    writing: Arc<Mutex<usize>>,
    drives: Arc<Mutex<Vec<DriveJob>>>,
    vocals: Arc<Mutex<Vocals>>,
}

impl Jobs {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        Jobs { ctx, tx, rx, progress: Arc::default(), running: Arc::default(), writing: Arc::default(), drives: Arc::default(), vocals: Arc::default() }
    }

    pub fn busy(&self) -> bool {
        *self.running.lock().unwrap() > 0 || !self.drives.lock().unwrap().is_empty()
    }

    /// An export or sync is writing to a drive: a drive that busy can keep file-system calls
    /// waiting, so the app leaves the drives alone meanwhile.
    pub fn writing_drive(&self) -> bool {
        *self.writing.lock().unwrap() > 0 || !self.drives.lock().unwrap().is_empty()
    }

    pub fn restore(&mut self, lib: &Library, path: &std::path::Path, keep: usize) -> anyhow::Result<Library> {
        anyhow::ensure!(!self.busy(), "Wait for the current job to finish before restoring");
        let restored = lib.restore(path, keep)?;
        self.stop_vocals();
        // Discard queued results and disconnect outstanding waveform workers.
        *self = Self::new(self.ctx.clone());
        Ok(restored)
    }

    pub fn progress(&self) -> Option<Progress> {
        self.progress.lock().unwrap().clone()
    }

    /// Read the Music library (Apple Music section).
    pub fn apple_music_read(&self) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = rekordcraft_core::applemusic::read().map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::AppleMusicLoaded(r));
            ctx.request_repaint();
        });
    }

    /// Read an iTunes library XML (iTunes section).
    pub fn itunes_read(&self, file: std::path::PathBuf) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = rekordcraft_core::applemusic::xml::read(&file).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::ItunesLoaded(file, r));
            ctx.request_repaint();
        });
    }

    /// Read rekordbox's own library (`master.db`, from a copy).
    pub fn rekordbox_read(&self, loc: rekordcraft_core::masterdb::Location) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let sig = rekordcraft_core::masterdb::signature(&loc);
            let r = rekordcraft_core::masterdb::read(&loc).map(|(rb, n)| (rb, n, sig)).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::RekordboxRead(r));
            ctx.request_repaint();
        });
    }

    /// Read rekordbox's Related Tracks lists (from a copy). Without them the present ones stay.
    pub fn related_read(&self, loc: rekordcraft_core::masterdb::Location) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = rekordcraft_core::related::read_rekordbox(&loc).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::RelatedRead(r));
            ctx.request_repaint();
        });
    }

    /// Write this library's changes into rekordbox's (refused while rekordbox runs).
    pub fn rekordbox_write(&self, loc: rekordcraft_core::masterdb::Location, wanted: rekordcraft_core::rbsync::Wanted, base: rekordcraft_core::rbsync::Base, backup: PathBuf, copy_db: bool) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = rekordcraft_core::rbsync::write(&loc, &wanted, &base, &backup, copy_db).map(|w| (w, rekordcraft_core::masterdb::signature(&loc))).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::RekordboxWritten(r));
            ctx.request_repaint();
        });
    }

    /// Change a Music playlist through Music.app; the result carries the playlist read back.
    pub fn apple_music_edit(&self, edit: Edit) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = rekordcraft_core::applemusic::edit::run(&edit).map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::AppleMusicEdited(edit.playlist().to_string(), r));
            ctx.request_repaint();
        });
    }

    pub fn poll(&self) -> Vec<Msg> {
        self.rx.try_iter().collect()
    }

    pub fn analyze(&self, work: Vec<(u32, PathBuf, Option<f32>)>, process: AnalysisProcess) {
        let total = work.len();
        let queue = Arc::new(Mutex::new(work));
        let done = Arc::new(Mutex::new(0usize));
        *self.progress.lock().unwrap() = Some(Progress { done: 0, total, text: "Analyzing".into() });
        let workers = process.threads(std::thread::available_parallelism().map_or(4, |n| n.get())).min(total);
        *self.running.lock().unwrap() += workers;
        for _ in 0..workers {
            let (queue, done, tx, ctx) = (queue.clone(), done.clone(), self.tx.clone(), self.ctx.clone());
            let (progress, running) = (self.progress.clone(), self.running.clone());
            std::thread::spawn(move || {
                loop {
                    let Some((id, path, bpm)) = queue.lock().unwrap().pop() else { break };
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let r = guarded(|| analyze_file(&path, bpm));
                    let _ = tx.send(Msg::Analyzed(id, r));
                    let mut d = done.lock().unwrap();
                    *d += 1;
                    *progress.lock().unwrap() = Some(Progress { done: *d, total, text: format!("Analyzing {name}") });
                    ctx.request_repaint();
                }
                let mut r = running.lock().unwrap();
                *r -= 1;
                if *r == 0 {
                    *progress.lock().unwrap() = None;
                }
                ctx.request_repaint();
            });
        }
    }

    /// Have the vocals of a track found, after those already waiting.
    pub fn vocal(&self, id: u32, path: PathBuf) {
        let mut v = self.vocals.lock().unwrap();
        if !v.queue.iter().any(|(i, _)| *i == id) {
            v.queue.push_back((id, path));
        }
    }

    /// Forget the tracks waiting for their vocals, and leave the one being worked on.
    pub fn stop_vocals(&self) {
        let mut v = self.vocals.lock().unwrap();
        v.queue.clear();
        if let Some((_, stop)) = &v.now {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn vocals_progress(&self) -> Option<Progress> {
        let v = self.vocals.lock().unwrap();
        let (name, stop) = v.now.as_ref()?;
        let total = v.done + 1 + v.queue.len();
        let text = if stop.load(Ordering::Relaxed) { "Vocal: stopping…".into() } else { format!("Vocal {}/{total}: {name}", v.done + 1) };
        Some(Progress { done: v.done, total, text })
    }

    /// Work on the tracks waiting for their vocals. Nothing happens while it runs already or
    /// when none waits.
    pub fn run_vocals(&self, find: impl Fn(&Path, &dyn Fn() -> bool) -> Result<Option<Vec<u8>>, Failed> + Send + 'static) {
        // The next track, or the end: under one lock, so that none is left waiting.
        fn next(v: &Mutex<Vocals>) -> Option<(u32, PathBuf, Arc<AtomicBool>)> {
            let mut v = v.lock().unwrap();
            let Some((id, path)) = v.queue.pop_front() else {
                (v.done, v.now) = (0, None);
                return None;
            };
            let stop = Arc::new(AtomicBool::new(false));
            v.now = Some((path.file_name().unwrap_or_default().to_string_lossy().into_owned(), stop.clone()));
            Some((id, path, stop))
        }
        if self.vocals.lock().unwrap().now.is_some() {
            return;
        }
        let Some(first) = next(&self.vocals) else { return };
        let (vocals, tx, ctx) = (self.vocals.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut at = Some(first);
            while let Some((id, path, stop)) = at {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| find(&path, &|| !stop.load(Ordering::Relaxed))));
                let r = r.unwrap_or_else(|_| Err(Failed::Track("the analysis crashed".into())));
                let sent = match r {
                    Ok(Some(levels)) => tx.send(Msg::Vocal(id, Ok(levels))),
                    Ok(None) => Ok(()),
                    Err(Failed::Track(e)) => tx.send(Msg::Vocal(id, Err(e))),
                    Err(Failed::Engine(e)) => {
                        vocals.lock().unwrap().queue.clear();
                        tx.send(Msg::Vocal(id, Err(e)))
                    }
                };
                if sent.is_err() {
                    // The library was replaced.
                    vocals.lock().unwrap().queue.clear();
                }
                vocals.lock().unwrap().done += 1;
                at = next(&vocals);
                ctx.request_repaint();
            }
        });
    }

    /// Compute 3-band waveforms for a track whose analysis predates them.
    pub fn three_band(&self, id: u32, path: PathBuf) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            // Phrases stay the stored analysis's own.
            let mut a = Analysis { phrases: Some(rekordcraft_core::phrase::Phrases { mood: rekordcraft_core::phrase::Mood::High, phrases: Vec::new(), end_beat: 0 }), ..Default::default() };
            let r = guarded(|| rekordcraft_core::analysis::fill_three_band(&path, &mut a).map(|_| a));
            let _ = tx.send(Msg::ThreeBand(id, r));
            ctx.request_repaint();
        });
    }

    /// Measure the auto gain of a track whose analysis predates it.
    pub fn auto_gain(&self, id: u32, path: PathBuf) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = guarded(|| rekordcraft_core::loudness::auto_gain(&path));
            let _ = tx.send(Msg::AutoGain(id, r));
            ctx.request_repaint();
        });
    }

    /// Learn where the user puts cues from these tracks.
    pub fn learn_cues(&self, lib: Library, ids: Vec<u32>) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = guarded(|| {
                let mut trend = rekordcraft_core::intelligent_cue::Trend::default();
                for t in ids.iter().filter_map(|id| lib.track(*id)).filter(|t| !t.cues.is_empty()) {
                    if let Some(a) = lib.load_analysis(t.id) {
                        trend.learn(&a, &t.cues);
                    }
                }
                Ok(trend)
            });
            let _ = tx.send(Msg::CuesLearnt(r));
            ctx.request_repaint();
        });
    }

    /// A drive can be exported to: no other work is under way but one export to another drive.
    pub fn can_export(&self, root: &Path) -> bool {
        let drives = self.drives.lock().unwrap();
        *self.running.lock().unwrap() == 0 && drives.len() < DRIVES_AT_ONCE && drives.iter().all(|d| d.root != root)
    }

    /// Nothing is being done with this drive: it can be ejected while another is written to.
    pub fn drive_free(&self, root: &Path) -> bool {
        *self.running.lock().unwrap() == 0 && self.drives.lock().unwrap().iter().all(|d| d.root != root)
    }

    /// The exports and syncs under way, in the order they were started.
    pub fn drive_jobs(&self) -> Vec<DriveJob> {
        self.drives.lock().unwrap().clone()
    }

    /// Stop writing to a drive after the track being copied.
    pub fn cancel_export(&self, root: &Path) {
        if let Some(d) = self.drives.lock().unwrap().iter().find(|d| d.root == root) {
            d.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn export(&self, lib: Library, device: PathBuf, req: ExportRequest) {
        self.to_drive(device, "Exporting", move |device, cancel, progress| export_to_device(&lib, device, &ExportRequest { cancel, ..req }, progress));
    }

    /// Bring a drive in line with the collection's playlists (see `export::sync_plan`).
    pub fn sync(&self, lib: Library, device: PathBuf, plan: SyncPlan, camelot_keys: bool) {
        self.to_drive(device, "Syncing", move |device, cancel, progress| sync_device(&lib, device, &SyncPlan { cancel, ..plan }, camelot_keys, progress));
    }

    fn to_drive(
        &self,
        root: PathBuf,
        verb: &'static str,
        work: impl FnOnce(&Path, Option<Arc<AtomicBool>>, &mut dyn FnMut(usize, usize, &str)) -> anyhow::Result<ExportReport> + Send + 'static,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.drives.lock().unwrap().push(DriveJob { root: root.clone(), progress: Progress::default(), cancel: cancel.clone() });
        let (tx, ctx, drives) = (self.tx.clone(), self.ctx.clone(), self.drives.clone());
        std::thread::spawn(move || {
            let r = guarded(|| {
                work(&root, Some(cancel), &mut |done, total, text| {
                    if done < 3 || done == total {
                        crate::step(&format!("drive work {done}/{total}"));
                    }
                    if let Some(d) = drives.lock().unwrap().iter_mut().find(|d| d.root == root) {
                        d.progress = Progress { done, total, text: format!("{verb} {text}") };
                    }
                    ctx.request_repaint();
                })
            });
            drives.lock().unwrap().retain(|d| d.root != root);
            let _ = tx.send(Msg::ExportDone(root, r));
            ctx.request_repaint();
        });
    }

    /// Look for what the players changed on a drive (see `device_update::compare`).
    pub fn compare_device(&self, lib: Library, device: PathBuf, cancel: Arc<AtomicBool>) {
        *self.running.lock().unwrap() += 1;
        let (tx, ctx, progress, running) = (self.tx.clone(), self.ctx.clone(), self.progress.clone(), self.running.clone());
        std::thread::spawn(move || {
            let r = guarded(|| {
                rekordcraft_core::device_update::compare(&lib, &device, |done, total, text| {
                    *progress.lock().unwrap() = Some(Progress { done, total, text: format!("Reading {text}") });
                    ctx.request_repaint();
                    !cancel.load(Ordering::Relaxed)
                })
            });
            let _ = tx.send(Msg::DeviceCompared(device, r));
            *running.lock().unwrap() -= 1;
            *progress.lock().unwrap() = None;
            ctx.request_repaint();
        });
    }

    /// Copy the tracks of an import from a drive into `dest` (see `device_import`).
    pub fn import_from_device(&self, root: PathBuf, plan: ImportPlan, dest: PathBuf, cancel: Arc<AtomicBool>) {
        *self.running.lock().unwrap() += 1;
        let (tx, ctx, progress, running) = (self.tx.clone(), self.ctx.clone(), self.progress.clone(), self.running.clone());
        std::thread::spawn(move || {
            let r = guarded(|| {
                let infos = Infos::read(&root);
                let total = plan.copy.len();
                for (done, d) in plan.copy.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        return Ok(Vec::new());
                    }
                    *progress.lock().unwrap() = Some(Progress { done, total, text: format!("Copying {}", d.meta.display_title()) });
                    ctx.request_repaint();
                    let r = guarded(|| rekordcraft_core::device_import::fetch(&root, d, &infos, &dest));
                    let _ = tx.send(Msg::DeviceTrackCopied(d.device_path.clone(), r.map(Box::new)));
                }
                Ok(rekordcraft_core::device_import::pictures(&root, &plan.playlists))
            });
            // Not counted as running any more when the app acts on it (it may start analysing).
            *progress.lock().unwrap() = None;
            *running.lock().unwrap() -= 1;
            let _ = tx.send(Msg::DeviceImported(r));
            ctx.request_repaint();
        });
    }

    /// Note on a drive which changes were taken from it.
    pub fn mark_taken(&self, device: PathBuf, taken: Vec<TrackUpdate>) {
        *self.running.lock().unwrap() += 1;
        *self.writing.lock().unwrap() += 1;
        let (tx, ctx, running, writing) = (self.tx.clone(), self.ctx.clone(), self.running.clone(), self.writing.clone());
        std::thread::spawn(move || {
            let r = guarded(|| rekordcraft_core::device_update::mark_taken(&device, &taken));
            let _ = tx.send(Msg::DeviceMarked(device, r));
            *running.lock().unwrap() -= 1;
            *writing.lock().unwrap() -= 1;
            ctx.request_repaint();
        });
    }
}

/// Run a job step, turning a panic into an error: a thread that dies without reporting would
/// leave its job counted as running, and the app busy, until restart.
fn guarded<T>(f: impl FnOnce() -> anyhow::Result<T>) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r.map_err(|e| format!("{e:#}")),
        Err(p) => {
            let text = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            Err(format!("internal error: {text}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocals_are_found_one_track_after_another_until_stopped() {
        let wait = |f: &dyn Fn() -> bool| {
            for _ in 0..500 {
                if f() { return; }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("not in time");
        };
        let jobs = Jobs::new(egui::Context::default());
        let got = |jobs: &Jobs| jobs.poll().into_iter().filter_map(|m| if let Msg::Vocal(id, r) = m { Some((id, r)) } else { None }).collect::<Vec<_>>();
        jobs.run_vocals(|_, _| panic!("nothing waits"));
        assert!(jobs.vocals_progress().is_none());
        for id in [1, 2, 2, 3] {
            jobs.vocal(id, format!("/{id}.mp3").into());
        }
        // The second cannot be read; the rest goes on. Other work may start meanwhile.
        jobs.run_vocals(|p, _| if p.ends_with("2.mp3") { Err(Failed::Track("bad".into())) } else { Ok(Some(vec![4])) });
        assert!(!jobs.busy());
        wait(&|| jobs.vocals_progress().is_none());
        assert_eq!(got(&jobs), [(1, Ok(vec![4])), (2, Err("bad".into())), (3, Ok(vec![4]))]);
        // Stopped: the one at work ends, the others are not begun.
        (4..9).for_each(|id| jobs.vocal(id, "/x.mp3".into()));
        jobs.run_vocals(|_, wanted| { while wanted() { std::thread::sleep(std::time::Duration::from_millis(5)); } Ok(None) });
        assert_eq!(jobs.vocals_progress().unwrap().text, "Vocal 1/5: x.mp3");
        jobs.stop_vocals();
        wait(&|| jobs.vocals_progress().is_none());
        assert!(got(&jobs).is_empty());
        // Without the engine no other track is tried.
        (4..9).for_each(|id| jobs.vocal(id, "/x.mp3".into()));
        jobs.run_vocals(|_, _| Err(Failed::Engine("gone".into())));
        wait(&|| jobs.vocals_progress().is_none());
        assert_eq!(got(&jobs), [(4, Err("gone".into()))]);
    }

    #[test]
    fn two_drives_at_once_each_with_its_own_progress_and_cancel() {
        let jobs = Jobs::new(egui::Context::default());
        let (a, b, c) = (PathBuf::from("/a"), PathBuf::from("/b"), PathBuf::from("/c"));
        // Each works until it is cancelled.
        let start = |root: &PathBuf| {
            jobs.to_drive(root.clone(), "Exporting", |root, cancel, progress| {
                progress(1, 4, &root.display().to_string());
                while !cancel.as_ref().unwrap().load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Ok(ExportReport { cancelled: true, ..Default::default() })
            });
        };
        assert!(jobs.can_export(&a));
        start(&a);
        assert!(!jobs.can_export(&a) && jobs.can_export(&b) && jobs.busy() && jobs.writing_drive());
        start(&b);
        assert!(!jobs.can_export(&c), "no third one");
        let done = |n: usize| {
            for _ in 0..2000 {
                if jobs.drive_jobs().len() == n && jobs.drive_jobs().iter().all(|d| d.progress.total == 4) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            panic!("{n} expected");
        };
        done(2);
        assert_eq!(jobs.drive_jobs()[1].progress.text, "Exporting /b");
        jobs.cancel_export(&a);
        done(1);
        assert!(jobs.drive_free(&a) && !jobs.drive_free(&b));
        assert_eq!(jobs.drive_jobs()[0].root, b);
        assert!(jobs.can_export(&a) && jobs.busy());
        jobs.cancel_export(&b);
        done(0);
        assert!(!jobs.busy());
        // Other work keeps exports waiting, as before.
        *jobs.running.lock().unwrap() = 1;
        assert!(!jobs.can_export(&a));
    }

    #[test]
    fn restore_waits_for_running_jobs() {
        let jobs = &mut Jobs::new(egui::Context::default());
        *jobs.running.lock().unwrap() = 1;
        let err = jobs.restore(&Library::default(), std::path::Path::new("missing-backup"), 1).unwrap_err();
        assert!(err.to_string().contains("job"), "{err}");
    }

    #[test]
    fn guarded_turns_panics_into_errors() {
        assert_eq!(guarded(|| Ok(1)), Ok(1));
        assert_eq!(guarded::<()>(|| Err(anyhow::anyhow!("no device"))), Err("no device".to_string()));
        let r = guarded::<()>(|| panic!("row does not fit"));
        assert_eq!(r, Err("internal error: row does not fit".to_string()));
    }
}
