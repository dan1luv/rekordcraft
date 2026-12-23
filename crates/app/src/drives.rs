//! Looking at the drives, away from the window's thread. A drive that is being mounted or
//! checked, or is failing, can keep a file-system call waiting for seconds or for good; on the
//! window's thread that froze the whole app the moment a USB stick was plugged in.
//!
//! One thread at a time lists the drives; each drive's contents are read on a thread of their
//! own, so one that does not answer holds up neither the window nor the other drives.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use eframe::egui;
use rekordcraft_core::export::{self, DeviceManifest};

use crate::{App, DeviceCache, DevNode, View};

/// What is read from a drive when it appears, and again after an export changed it.
#[derive(Default)]
pub(crate) struct Contents {
    pub manifest: DeviceManifest,
    pub space: Option<(u64, u64)>,
    pub has_db: bool,
    pub history: Vec<(String, Vec<PathBuf>)>,
}

impl Contents {
    pub fn read(root: &Path) -> Self {
        let manifest = export::device_library(root);
        let ours = !manifest.settings_only && (root.join("PIONEER/rekordcraft.json").exists() || root.join(export::OLD_MANIFEST).exists());
        Contents {
            has_db: root.join("PIONEER/rekordbox/export.pdb").exists() && !ours,
            manifest,
            space: crate::platform::disk_space(root),
            history: export::device_history(root),
        }
    }
}

enum Found {
    /// The drives there are, and how long looking took (ms).
    Drives(Vec<PathBuf>, f32),
    Contents(PathBuf, u64, Box<Contents>),
}

pub(crate) struct Drives {
    tx: Sender<Found>,
    rx: Receiver<Found>,
    /// A thread is listing the drives.
    listing: bool,
    /// The drives there when the app started have been listed.
    started: bool,
    /// Number of the last read, so that an outdated one is not taken for the latest.
    reads: u64,
    list: fn() -> Vec<PathBuf>,
    read: fn(&Path) -> Contents,
    /// Unit tests read their folders at once.
    at_once: bool,
}

impl Default for Drives {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Drives { tx, rx, listing: false, started: false, reads: 0, list: export::list_devices, read: Contents::read, at_once: cfg!(test) }
    }
}

impl App {
    /// Look which drives are there, unless a look is still under way.
    pub(crate) fn rescan_devices(&mut self) {
        if std::mem::replace(&mut self.drives.listing, true) {
            return;
        }
        let (tx, ctx, list) = (self.drives.tx.clone(), self.ctx.clone(), self.drives.list);
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let drives = list();
            let _ = tx.send(Found::Drives(drives, t0.elapsed().as_secs_f32() * 1000.0));
            ctx.request_repaint();
        });
    }

    /// Take what the threads found.
    pub(crate) fn poll_drives(&mut self) {
        while let Ok(found) = self.drives.rx.try_recv() {
            match found {
                Found::Drives(devices, ms) => {
                    self.drives.listing = false;
                    self.diag.scan_ms = ms;
                    self.set_devices(devices);
                }
                Found::Contents(root, read, contents) => {
                    let Some(dev) = self.devices_cache.get_mut(&root).filter(|d| d.reading == Some(read)) else { continue };
                    dev.fill(*contents);
                    // Preferences › DJ System › Device: bring in the players' history when a
                    // drive arrives.
                    let n = dev.history.len();
                    if std::mem::take(&mut dev.arrived) && n > 0 && self.prefs.settings.auto_import_history {
                        self.import_device_history(&root, &(0..n).collect::<Vec<_>>());
                    }
                }
            }
        }
    }

    pub(crate) fn set_devices(&mut self, devices: Vec<PathBuf>) {
        let started = std::mem::replace(&mut self.drives.started, true);
        if devices == self.devices {
            return;
        }
        let new: Vec<PathBuf> = devices.iter().filter(|d| !self.devices.contains(d)).cloned().collect();
        self.devices = devices;
        let present = self.devices.clone();
        self.devices_cache.retain(|d, _| present.contains(d));
        if started {
            for d in &new {
                self.device_cache(d).arrived = true;
            }
        }
        if self.target_device.as_ref().is_none_or(|d| !self.devices.contains(d)) {
            self.target_device = self.devices.first().cloned();
        }
        if let View::Device(d) = &self.view {
            if !self.devices.contains(d) {
                self.set_view(View::Collection);
            }
        }
    }

    /// The drive's contents, read once and kept until an export or removal changes them. They
    /// are empty, with `reading` set, until the drive has answered.
    pub(crate) fn device_cache(&mut self, root: &Path) -> &mut DeviceCache {
        if !self.devices_cache.contains_key(root) {
            // Read again: the waveforms and covers may have changed too.
            self.device_thumbs.forget(root);
            let mut dev = DeviceCache::empty(root);
            let read = self.drives.read;
            if self.drives.at_once {
                dev.fill(read(root));
            } else {
                self.drives.reads += 1;
                let n = self.drives.reads;
                dev.reading = Some(n);
                let (tx, ctx, root) = (self.drives.tx.clone(), self.ctx.clone(), root.to_path_buf());
                std::thread::spawn(move || {
                    let contents = Box::new(read(&root));
                    let _ = tx.send(Found::Contents(root, n, contents));
                    ctx.request_repaint();
                });
            }
            self.devices_cache.insert(root.to_path_buf(), dev);
        }
        self.devices_cache.get_mut(root).expect("just read")
    }
}

impl DeviceCache {
    pub(crate) fn empty(root: &Path) -> Self {
        DeviceCache {
            root: root.to_path_buf(),
            reading: None,
            arrived: false,
            manifest: DeviceManifest::default(),
            space: None,
            has_db: false,
            settings_editor: None,
            node: DevNode::All,
            search: String::new(),
            sort: None,
            cursor: None,
            scroll: None,
            history: Vec::new(),
        }
    }

    fn fill(&mut self, c: Contents) {
        self.reading = None;
        self.manifest = c.manifest;
        self.space = c.space;
        self.has_db = c.has_db;
        self.history = c.history;
    }
}

/// Shown in place of a drive's contents until they are read.
pub(crate) const READING: &str = "Reading the drive…";

pub(crate) fn reading_note(ui: &mut egui::Ui) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(READING).color(crate::theme::DIM));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    /// Held by the test while the "drive" must not answer.
    static DRIVE: Mutex<()> = Mutex::new(());

    fn wait(app: &mut App, done: impl Fn(&App) -> bool) {
        let t0 = Instant::now();
        while !done(app) {
            assert!(t0.elapsed() < Duration::from_secs(10), "nothing came back");
            std::thread::sleep(Duration::from_millis(2));
            app.poll_drives();
        }
    }

    #[test]
    fn a_drive_that_does_not_answer_leaves_the_window_alive() {
        let _engine = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let dir = tempfile::tempdir().unwrap();
        app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
        app.prefs.settings.auto_import_history = true;
        app.drives.at_once = false;
        app.drives.list = || {
            drop(DRIVE.lock());
            vec![PathBuf::from("/drive")]
        };
        app.drives.read = |_| {
            drop(DRIVE.lock());
            Contents { history: vec![("HISTORY 001".into(), vec![])], ..Default::default() }
        };
        // The app is running already when the drive is plugged in.
        app.drives.started = true;
        let root = PathBuf::from("/drive");

        let stuck = DRIVE.lock().unwrap();
        app.rescan_devices();
        app.rescan_devices();
        app.poll_drives();
        assert!(app.devices.is_empty(), "still looking, and the window goes on");
        drop(stuck);
        wait(&mut app, |a| !a.devices.is_empty());
        wait(&mut app, |a| a.devices_cache[&root].reading.is_none());

        // Read again, as after an export, with the drive stuck once more.
        let stuck = DRIVE.lock().unwrap();
        app.devices_cache.clear();
        app.device_cache(&root);
        app.devices_cache.clear();
        let second = app.device_cache(&root).reading;
        app.set_view(View::Device(root.clone()));
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.device_view(ui, root.clone()));
        out.textures_delta.clear();
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == READING)));
        assert_eq!(app.devices_cache[&root].reading, second, "drawn without waiting for the drive");
        drop(stuck);
        wait(&mut app, |a| a.devices_cache[&root].reading.is_none());
        assert_eq!(app.devices_cache[&root].history.len(), 1);

        // Its history was imported when it arrived, and only then.
        assert_eq!(app.lib.history.len(), 1);
    }

    #[test]
    fn drives_there_at_the_start_do_not_count_as_plugged_in() {
        let _engine = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.set_devices(vec![PathBuf::from("/one")]);
        assert_eq!(app.target_device, Some(PathBuf::from("/one")));
        assert!(app.devices_cache.is_empty());
        app.set_devices(vec![PathBuf::from("/one"), PathBuf::from("/two")]);
        assert!(app.devices_cache[Path::new("/two")].arrived);
        app.set_view(View::Device(PathBuf::from("/two")));
        app.set_devices(vec![PathBuf::from("/one")]);
        assert!(app.view == View::Collection && app.devices_cache.is_empty());
    }
}
