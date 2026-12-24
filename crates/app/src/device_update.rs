//! rekordbox's "Update Collection with USB Device" (right-click a drive): what the players
//! changed on the drive is shown track by track, and the ticked tracks are taken over.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use rekordcraft_core::device_update::{self, DeviceUpdate, TrackUpdate};
use rekordcraft_core::library::Track;

use crate::device::device_name;
use crate::{format_bpm, theme, App};

pub(crate) struct UpdateWindow {
    root: PathBuf,
    cancel: Arc<AtomicBool>,
    /// What was found, with a tick for each track; `None` while the drive is read.
    found: Option<(DeviceUpdate, Vec<bool>)>,
}

impl Drop for UpdateWindow {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn tracks(n: usize) -> String {
    format!("{n} track{}", if n == 1 { "" } else { "s" })
}

fn stars(n: u8) -> String {
    if n == 0 { "none".into() } else { "★".repeat(usize::from(n.min(5))) }
}

fn cue_count(cues: &[rekordcraft_core::anlz::Cue]) -> String {
    let hot = cues.iter().filter(|c| c.hot_cue > 0).count();
    format!("{hot} hot, {} memory", cues.len() - hot)
}

/// What changes on a track, one text for each thing.
fn changes(u: &TrackUpdate, t: &Track, colors: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(c) = &u.cues {
        let (was, now) = (cue_count(&t.cues), cue_count(c));
        out.push(if was == now { format!("Cues ({now}) moved or renamed") } else { format!("Cues: {was} → {now}") });
    }
    if let Some(g) = &u.grid {
        let (was, now) = (format_bpm(t.bpm), format_bpm(g.first().map_or(0.0, |s| s.bpm)));
        out.push(if was == now { format!("Beat grid ({now})") } else { format!("Beat grid: {was} → {now}") });
    }
    if let Some(r) = u.rating {
        out.push(format!("Rating: {} → {}", stars(t.rating), stars(r)));
    }
    if let Some(c) = u.color {
        let name = |c: u8| if c == 0 { "none" } else { colors.get(usize::from(c) - 1).map_or("?", String::as_str) };
        out.push(format!("Color: {} → {}", name(t.color), name(c)));
    }
    if let Some(c) = &u.comment {
        out.push(if c.is_empty() { "Comment removed".into() } else { format!("Comment: {c}") });
    }
    out
}

impl App {
    /// Read what the players changed on a drive, then ask what to take.
    pub(crate) fn ask_device_update(&mut self, root: &Path) {
        if self.jobs.busy() {
            self.status = "Wait for the current job to finish".into();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.compare_device(self.lib.clone(), root.to_path_buf(), cancel.clone());
        self.device_update = Some(UpdateWindow { root: root.to_path_buf(), cancel, found: None });
    }

    pub(crate) fn device_compared(&mut self, root: &Path, r: Result<DeviceUpdate, String>) {
        // Cancelled meanwhile, or another drive was asked for.
        let Some(w) = self.device_update.as_mut().filter(|w| w.root == root && w.found.is_none()) else { return };
        match r {
            Ok(u) => {
                // Known to be a player's change, and nothing of the collection's own is lost.
                let ticks = u.tracks.iter().map(|t| t.changed_on_player && !t.changed_here).collect();
                w.found = Some((u, ticks));
            }
            Err(e) => {
                self.status = format!("Could not read {}: {e}", device_name(root));
                self.device_update = None;
            }
        }
    }

    pub(crate) fn device_update_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.device_update.take() else { return };
        let (mut close, mut take) = (ctx.input(|i| i.key_pressed(egui::Key::Escape)), false);
        egui::Window::new("Update Collection with USB Device")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(640.0);
                let name = device_name(&w.root);
                let Some((u, ticks)) = &mut w.found else {
                    let p = self.jobs.progress().unwrap_or_default();
                    ui.label(format!("Reading {name}…"));
                    ui.add(egui::ProgressBar::new(p.fraction()).text(RichText::new(p.text).size(10.0)));
                    ui.add_space(8.0);
                    close |= ui.button("Cancel").clicked();
                    return;
                };
                if u.tracks.is_empty() {
                    ui.label(format!("Nothing to update: {} on {name} compared with the collection, no changes made on a DJ player.", tracks(u.compared)));
                } else {
                    ui.label(format!("{} of {} tracks on {name} differ. The ticked ones replace the collection's own.", u.tracks.len(), u.compared));
                    if u.tracks.iter().any(|t| !t.changed_on_player) {
                        ui.label(RichText::new("Tracks exported by rekordbox are not ticked: the drive does not say whether it or the collection is newer.").color(theme::DIM).size(11.0));
                    }
                }
                for (n, text) in [(u.unknown, "not in the collection"), (u.unread, "with analysis files that could not be read")] {
                    if n > 0 {
                        ui.label(RichText::new(format!("{} {text}: skipped.", tracks(n))).color(theme::DIM).size(11.0));
                    }
                }
                if !u.tracks.is_empty() {
                    ui.add_space(6.0);
                    let mut all = ticks.iter().all(|t| *t);
                    if ui.checkbox(&mut all, "Select All").changed() {
                        ticks.fill(all);
                    }
                    let texts: Vec<Option<(String, String)>> = u
                        .tracks
                        .iter()
                        .map(|x| {
                            let t = self.lib.track(x.track_id)?;
                            let mut what = changes(x, t, &self.prefs.settings.color_names).join(" · ");
                            if x.changed_here {
                                what = format!("Changed here too · {what}");
                            }
                            let title = if t.artist.is_empty() { t.display_title() } else { format!("{} – {}", t.artist, t.display_title()) };
                            Some((title, what))
                        })
                        .collect();
                    TableBuilder::new(ui)
                        .id_salt("device_update")
                        .striped(true)
                        .max_scroll_height(320.0)
                        .column(Column::exact(22.0))
                        .column(Column::exact(260.0).clip(true))
                        .column(Column::remainder().clip(true))
                        .body(|body| {
                            body.rows(22.0, texts.len(), |mut row| {
                                let k = row.index();
                                let Some((title, what)) = &texts[k] else { return };
                                row.col(|ui| {
                                    ui.checkbox(&mut ticks[k], "");
                                });
                                for text in [title, what] {
                                    row.col(|ui| {
                                        ui.add(egui::Label::new(text).truncate()).on_hover_text(text);
                                    });
                                }
                            });
                        });
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let n = ticks.iter().filter(|t| **t).count();
                    close |= ui.button(if u.tracks.is_empty() { "Close" } else { "Cancel" }).clicked();
                    if !u.tracks.is_empty() {
                        take = ui.add_enabled(n > 0 && !self.jobs.busy(), egui::Button::new(format!("Update {}", tracks(n))).fill(theme::ACCENT_DARK)).clicked();
                    }
                });
            });
        if take {
            self.take_device_update(&w);
        } else if !close {
            self.device_update = Some(w);
        }
    }

    fn take_device_update(&mut self, w: &UpdateWindow) {
        let Some((u, ticks)) = &w.found else { return };
        let taken: Vec<TrackUpdate> = u.tracks.iter().zip(ticks).filter(|(_, t)| **t).map(|(u, _)| u.clone()).collect();
        let ids = device_update::apply(&mut self.lib, &taken);
        for id in &ids {
            self.waveform_cache.remove(id);
        }
        self.status = format!("Collection updated from {}: {}", device_name(&w.root), tracks(ids.len()));
        self.save();
        self.jobs.mark_taken(w.root.clone(), taken);
    }

    pub(crate) fn device_marked(&mut self, root: &Path, r: Result<(), String>) {
        if let Err(e) = r {
            self.status = format!("The collection is updated, but {} could not be written to and will offer the same changes again: {e}", device_name(root));
        }
        self.devices_cache.remove(root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::analysis::{Analysis, GridSection};
    use rekordcraft_core::anlz::Cue;
    use rekordcraft_core::export::{export_to_device, DeviceManifest, ExportRequest};
    use rekordcraft_core::library::Library;

    /// A drive with one track whose cue was set on a player.
    fn app(dir: &Path) -> (App, u32, PathBuf) {
        let mut app = App::test_app();
        app.lib = Library::open(&dir.join("lib")).unwrap();
        let path = dir.join("Song.wav");
        std::fs::write(&path, [0; 1000]).unwrap();
        let id = app.lib.add_track(Track { path, title: "Song".into(), cues: vec![Cue::point(1, 1500)], ..Default::default() });
        let mut a = Analysis { duration_s: 10.0, sample_rate: 44_100, three_band: vec![1; 4500], wave: rekordcraft_core::analysis::WAVE, ..Default::default() };
        a.set_sections(&[GridSection { start_ms: 0.0, bpm: 120.0, number: 1 }]);
        app.lib.store_analysis(id, &a).unwrap();
        let drive = dir.join("USB");
        export_to_device(&app.lib, &drive, &ExportRequest { track_ids: vec![id], ..Default::default() }, |_, _, _| {}).unwrap();
        // As if it had been exported without the cue.
        app.lib.track_mut(id).unwrap().cues.clear();
        let mut m = DeviceManifest::load(&drive);
        m.tracks[0].meta.cues.clear();
        std::fs::write(drive.join("PIONEER/rekordcraft.json"), serde_json::to_vec(&m).unwrap()).unwrap();
        app.devices = vec![drive.clone()];
        (app, id, drive)
    }

    /// Draw the window until `done`, clicking the text `label` when it is there.
    fn drive_window(app: &mut App, label: &str, done: impl Fn(&App) -> bool) {
        let ctx = egui::Context::default();
        let mut events = vec![];
        for _ in 0..500 {
            app.handle_messages();
            if done(app) {
                return;
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.device_update_window(&ui.ctx().clone()));
            out.textures_delta.clear();
            let at = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + egui::vec2(4.0, 5.0)),
                _ => None,
            });
            if let Some(pos) = at {
                let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                let down = ctx.input(|i| i.pointer.primary_down());
                events = if down { vec![button(false)] } else { vec![egui::Event::PointerMoved(pos), button(true)] };
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no end to it");
    }

    #[test]
    fn a_players_cue_is_taken_once() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, id, drive) = app(dir.path());
        app.ask_device_update(&drive);
        drive_window(&mut app, "Update 1 track", |a| a.device_update.is_none() && !a.jobs.busy());
        assert_eq!(app.lib.track(id).unwrap().cues, [Cue::point(1, 1500)]);
        assert_eq!(Library::open(app.lib.root()).unwrap().track(id).unwrap().cues.len(), 1, "saved");
        app.ask_device_update(&drive);
        drive_window(&mut app, "Close", |a| a.device_update.is_none());
    }

    #[test]
    fn cancel_and_an_unticked_track_change_nothing() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, id, drive) = app(dir.path());
        // Changed on both sides: shown, not ticked.
        app.lib.track_mut(id).unwrap().cues = vec![Cue::point(2, 100)];
        app.ask_device_update(&drive);
        drive_window(&mut app, "", |a| a.device_update.as_ref().is_some_and(|w| w.found.is_some()));
        assert_eq!(app.device_update.as_ref().unwrap().found.as_ref().unwrap().1, [false]);
        drive_window(&mut app, "Cancel", |a| a.device_update.is_none());
        assert_eq!(app.lib.track(id).unwrap().cues, [Cue::point(2, 100)]);
    }
}
