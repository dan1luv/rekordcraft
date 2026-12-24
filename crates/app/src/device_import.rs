//! rekordbox's "Import Playlist from Device" (right-click a playlist or folder of a drive):
//! tracks the collection does not have are copied to this computer first.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{self, RichText};
use rekordcraft_core::analysis::Analysis;
use rekordcraft_core::device_import::{self, ImportPlan, What};
use rekordcraft_core::library::Track;

use crate::device::{device_name, gb};
use crate::{theme, App, View};

/// An import being asked about or carried out.
pub(crate) struct DeviceImport {
    root: PathBuf,
    /// The new folder's name; `None` for a single playlist.
    folder: Option<String>,
    plan: ImportPlan,
    dest: PathBuf,
    /// Copying; set to stop it.
    cancel: Option<Arc<AtomicBool>>,
    /// The collection's tracks by path on the drive.
    ids: HashMap<String, u32>,
    copied: usize,
    analyze: Vec<u32>,
    errors: Vec<String>,
}

impl DeviceImport {
    fn asking(&self) -> bool {
        self.cancel.is_none()
    }
}

fn files(n: usize) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

fn size(bytes: u64) -> String {
    if bytes < 1_000_000_000 { format!("{:.0} MB", bytes as f64 / 1e6) } else { gb(bytes) }
}

/// Free space where a folder is or will be.
fn free_at(folder: &Path) -> Option<u64> {
    let there = folder.ancestors().find(|p| p.is_dir())?;
    crate::platform::disk_space(there).map(|(_, free)| free)
}

fn default_folder() -> PathBuf {
    dirs::audio_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from(".")).join("rekordcraft").join("Imported from Device")
}

impl App {
    /// Import a drive's playlist, or a folder of them (an empty path is all). Asks first when
    /// files have to be copied.
    pub(crate) fn import_from_device(&mut self, root: &Path, what: What) {
        if self.jobs.busy() || self.device_import.is_some() {
            self.status = "Wait for the current job to finish".into();
            return;
        }
        let folder = match what {
            What::Playlist(_) => None,
            What::Folder(path) => Some(path.last().cloned().unwrap_or_else(|| device_name(root))),
        };
        let dev = self.device_cache(root);
        if dev.reading.is_some() {
            return;
        }
        let manifest = std::mem::take(&mut dev.manifest);
        let plan = device_import::plan(&self.lib, &manifest, what);
        self.device_cache(root).manifest = manifest;
        if plan.playlists.is_empty() {
            self.status = "There are no playlists to import".into();
            return;
        }
        let ask = !plan.copy.is_empty();
        self.device_import = Some(DeviceImport {
            root: root.to_path_buf(),
            folder,
            ids: plan.known.clone(),
            plan,
            dest: self.prefs.settings.device_import_folder.clone().unwrap_or_else(default_folder),
            cancel: None,
            copied: 0,
            analyze: Vec::new(),
            errors: Vec::new(),
        });
        if !ask {
            self.start_device_import();
        }
    }

    fn start_device_import(&mut self) {
        let Some(d) = &mut self.device_import else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.import_from_device(d.root.clone(), d.plan.clone(), d.dest.clone(), cancel.clone());
        d.cancel = Some(cancel);
    }

    /// A track was copied: into the collection with it.
    pub(crate) fn device_track_copied(&mut self, device_path: String, r: Result<(Track, Analysis), String>) {
        let Some(d) = &mut self.device_import else { return };
        let r = r.and_then(|(t, a)| device_import::add(&mut self.lib, t, a).map_err(|e| format!("{e:#}")));
        match r {
            Ok((id, analyze)) => {
                d.ids.insert(device_path, id);
                d.copied += 1;
                if analyze {
                    d.analyze.push(id);
                }
            }
            Err(e) => {
                let name = device_path.rsplit('/').next().unwrap_or_default();
                d.errors.push(format!("{name}: {e}"));
            }
        }
    }

    /// Everything was copied (or the copying cancelled): the playlists are made.
    pub(crate) fn device_imported(&mut self, r: Result<Vec<Option<Vec<u8>>>, String>) {
        let Some(d) = self.device_import.take() else { return };
        let copied = if d.copied > 0 { format!(", {} copied to {}", files(d.copied), d.dest.display()) } else { String::new() };
        let cancelled = d.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed));
        self.status = match r {
            Err(e) => format!("Import from {} failed: {e}{copied}", device_name(&d.root)),
            Ok(_) if cancelled => format!("Import cancelled, no playlists made{copied}"),
            Ok(pictures) => {
                let id = device_import::make_lists(&mut self.lib, &d.plan.playlists, &pictures, d.folder.as_deref(), &device_name(&d.root), &d.ids);
                self.set_view(View::Playlist(id));
                let name = self.lib.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
                format!("Imported \"{name}\"{copied}")
            }
        };
        if !d.errors.is_empty() {
            self.status.push_str(&format!("; {} not imported: {}", files(d.errors.len()), d.errors.join("; ")));
        }
        self.save();
        self.analyze(d.analyze);
    }

    pub(crate) fn device_import_window(&mut self, ctx: &egui::Context) {
        let Some(d) = self.device_import.as_ref().filter(|d| !d.plan.copy.is_empty()) else { return };
        let (mut stop, mut start, mut change) = (ctx.input(|i| i.key_pressed(egui::Key::Escape)), false, false);
        egui::Window::new("Import Playlist from Device")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(520.0);
                if !d.asking() {
                    let p = self.jobs.progress().unwrap_or_default();
                    ui.label("Copying the music files…");
                    ui.add(egui::ProgressBar::new(p.fraction()).text(RichText::new(p.text).size(10.0)));
                    ui.add_space(8.0);
                    stop |= ui.button("Cancel").clicked();
                    return;
                }
                let n = d.plan.copy.len();
                ui.label("Some music files of this import are not in the collection. They will be copied to this computer with their cues and beat grids.");
                ui.add_space(8.0);
                ui.label(format!("Music files to be copied: {} ({})", files(n), size(d.plan.bytes)));
                if !d.plan.known.is_empty() {
                    ui.label(RichText::new(format!("Already in the collection: {}. They stay as they are; Update Collection brings changes made on a player.", d.plan.known.len())).color(theme::DIM).size(11.0));
                }
                ui.add_space(8.0);
                ui.label("Music file copy destination:");
                ui.horizontal(|ui| {
                    let path = d.dest.display().to_string();
                    let w = (ui.available_width() - 80.0).max(0.0);
                    ui.add_sized([w, 22.0], egui::Label::new(RichText::new(&path).monospace().size(11.5)).truncate()).on_hover_text(&path);
                    change = ui.button("Change").clicked();
                });
                let free = free_at(&d.dest);
                let fits = free.is_none_or(|f| f > d.plan.bytes);
                if let Some(f) = free {
                    let color = if fits { theme::DIM } else { egui::Color32::from_rgb(0xe0, 0x50, 0x40) };
                    ui.label(RichText::new(format!("Free space there: {}", size(f))).color(color).size(11.0));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    stop |= ui.button("Cancel").clicked();
                    start = ui.add_enabled(fits && !self.jobs.busy(), egui::Button::new("Import").fill(theme::ACCENT_DARK)).clicked();
                });
            });
        if stop {
            match &d.cancel {
                Some(c) => c.store(true, Ordering::Relaxed),
                None => self.device_import = None,
            }
        } else if start {
            self.start_device_import();
        } else if change {
            let from = d.dest.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf).unwrap_or_default();
            if let Some(folder) = rfd::FileDialog::new().set_directory(from).pick_folder() {
                self.prefs.settings.device_import_folder = Some(folder.clone());
                self.save_prefs();
                if let Some(d) = &mut self.device_import {
                    d.dest = folder;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::export::{export_to_device, ExportRequest};
    use rekordcraft_core::library::Library;

    #[test]
    fn a_strangers_playlist_is_asked_about_and_copied() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let usb = dir.path().join("USB");
        {
            let mut lib = Library::open(&dir.path().join("theirs")).unwrap();
            let path = dir.path().join("Song.wav");
            std::fs::write(&path, [7; 1000]).unwrap();
            let id = lib.add_track(Track { path: path.clone(), title: "Song".into(), file_size: 1000, ..Default::default() });
            // Waveforms are missing: the track is to be analysed here.
            lib.store_analysis(id, &Analysis { duration_s: 10.0, sample_rate: 44_100, three_band: vec![1; 4500], wave: rekordcraft_core::analysis::WAVE, ..Default::default() }).unwrap();
            let list = lib.create_playlist("Set");
            lib.playlist_mut(list).unwrap().track_ids = vec![id];
            export_to_device(&lib, &usb, &ExportRequest { playlist_ids: vec![list], ..Default::default() }, |_, _, _| {}).unwrap();
            std::fs::remove_file(path).unwrap();
        }
        let mut app = App::test_app();
        app.lib = Library::open(&dir.path().join("lib")).unwrap();
        app.prefs.settings.device_import_folder = Some(dir.path().join("Imported"));
        app.devices = vec![usb.clone()];

        app.import_from_device(&usb, What::Playlist(0));
        let d = app.device_import.as_ref().unwrap();
        assert!(d.asking() && d.plan.copy.len() == 1 && d.plan.bytes == 1000);
        assert!(app.lib.tracks.is_empty() && !dir.path().join("Imported").exists(), "asked first");
        let wait = |app: &mut App| {
            for _ in 0..500 {
                app.handle_messages();
                if app.device_import.is_none() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("no end to it");
        };
        app.start_device_import();
        wait(&mut app);
        assert_eq!((app.lib.tracks.len(), app.lib.playlists.len()), (1, 1), "{}", app.status);
        assert_eq!((app.lib.playlists[0].name.as_str(), app.lib.playlists[0].track_ids.len()), ("Set", 1));
        assert!(app.lib.tracks[0].path.is_file());
        assert_eq!(Library::open(app.lib.root()).unwrap().tracks.len(), 1, "saved");

        // Everything is in the collection now: nothing to ask. The whole drive, as a folder.
        while app.jobs.busy() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.import_from_device(&usb, What::Folder(&[]));
        assert!(!app.device_import.as_ref().unwrap().asking());
        wait(&mut app);
        assert_eq!(app.lib.children(0).iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["USB", "Set"]);
        assert_eq!(app.lib.tracks.len(), 1);
    }
}
