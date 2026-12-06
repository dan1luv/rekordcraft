//! Devices, as rekordbox shows them: the drive's tree lives in the sidebar (All Tracks,
//! Playlists, Histories); this is the track list of the chosen node, with the drive's free
//! space and eject in its header.

use eframe::egui::{self, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rekordcraft_core::export::DeviceManifest;
use std::path::{Path, PathBuf};

use crate::{format_bpm, format_time, theme, App, Confirm, DevNode, DeviceCache, DragTracks};

/// (total, free) bytes of the volume holding `path`.
fn disk_space(path: &Path) -> Option<(u64, u64)> {
    let out = std::process::Command::new("df").arg("-k").arg(path).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().nth(1)?;
    let f: Vec<&str> = line.split_whitespace().collect();
    let total: u64 = f.get(1)?.parse().ok()?;
    let free: u64 = f.get(3)?.parse().ok()?;
    Some((total * 1024, free * 1024))
}

pub(crate) fn chrono_today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub(crate) fn gb(b: u64) -> String {
    format!("{:.1} GB", b as f64 / 1e9)
}

pub(crate) fn device_name(root: &Path) -> String {
    root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string())
}

/// What a click on a device track does, collected while the table is drawn.
enum DevAction {
    Click(String, bool, bool),
    Load(u32),
    Remove,
    Reveal(PathBuf),
    SelectAll,
}

impl App {
    /// The drive's contents, read once and kept until an export or removal changes them.
    pub(crate) fn device_cache(&mut self, root: &Path) -> &mut DeviceCache {
        self.devices_cache.entry(root.to_path_buf()).or_insert_with(|| {
            let manifest = DeviceManifest::load(root);
            let pdb = root.join("PIONEER/rekordbox/export.pdb");
            let ours = root.join("PIONEER/rekordcraft.json").exists() || root.join(rekordcraft_core::export::OLD_MANIFEST).exists();
            DeviceCache {
                root: root.to_path_buf(),
                manifest,
                space: disk_space(root),
                has_db: pdb.exists() && !ours,
                node: DevNode::All,
                history: rekordcraft_core::export::device_history(root),
            }
        })
    }

    /// Manifest indices of the tracks under a node of the drive's tree.
    pub(crate) fn device_rows(dev: &DeviceCache, node: DevNode) -> Vec<usize> {
        let m = &dev.manifest;
        match node {
            DevNode::All => (0..m.tracks.len()).collect(),
            DevNode::Playlist(i) => m
                .playlists
                .get(i)
                .map(|p| p.tracks.iter().filter_map(|path| m.tracks.iter().position(|t| &t.device_path == path)).collect())
                .unwrap_or_default(),
            DevNode::History(i) => dev
                .history
                .get(i)
                .map(|(_, paths)| paths.iter().filter_map(|src| m.tracks.iter().position(|t| &t.source == src)).collect())
                .unwrap_or_default(),
            DevNode::Bank(i) => m
                .hot_cue_banks
                .get(i)
                .map(|b| b.entries.iter().filter_map(|e| m.tracks.iter().position(|t| t.device_path == e.track)).collect())
                .unwrap_or_default(),
        }
    }

    /// The node's name for the list header.
    fn device_node_title(dev: &DeviceCache, node: DevNode) -> String {
        match node {
            DevNode::All => "All Tracks".into(),
            DevNode::Playlist(i) => dev.manifest.playlists.get(i).map(|p| p.name.clone()).unwrap_or_default(),
            DevNode::History(i) => dev.history.get(i).map(|h| h.0.clone()).unwrap_or_default(),
            DevNode::Bank(i) => dev.manifest.hot_cue_banks.get(i).map(|b| b.name.clone()).unwrap_or_default(),
        }
    }

    pub fn device_view(&mut self, ui: &mut egui::Ui, root: PathBuf) {
        let name = device_name(&root);
        let busy = self.jobs.busy();
        let mut eject = false;
        let mut refresh = false;
        let mut actions: Vec<DevAction> = Vec::new();
        let selection = self.device_selection.clone();

        // Library ids of the device's tracks (by their source file), to load and drag them.
        let lib_ids: std::collections::HashMap<PathBuf, u32> = self.lib.tracks.iter().map(|t| (t.path.clone(), t.id)).collect();
        let dev = self.device_cache(&root);
        let node = dev.node;
        let rows = Self::device_rows(dev, node);
        let title = Self::device_node_title(dev, node);

        // The list header: drive › node (count), then space, reload and eject on the right.
        let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::hover());
        ui.painter().rect_filled(bar, 0.0, egui::Color32::from_gray(0x1e));
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(egui::vec2(8.0, 2.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        bar_ui.label(RichText::new(format!("{name}  ›  {title}  ({} tracks)", rows.len())).size(14.5).color(theme::TEXT));
        bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(!busy, egui::Button::new("⏏ Eject")).on_hover_text("Unmount the drive so it can be unplugged").clicked() {
                eject = true;
            }
            if ui.button("↻").on_hover_text("Read the drive again").clicked() {
                refresh = true;
            }
            if let Some((total, free)) = dev.space {
                let used = total.saturating_sub(free);
                ui.add(
                    egui::ProgressBar::new(used as f32 / total.max(1) as f32)
                        .desired_width(180.0)
                        .text(RichText::new(format!("{} free of {}", gb(free), gb(total))).size(11.0)),
                );
            }
            if !selection.is_empty() {
                ui.label(RichText::new(format!("{} selected", selection.len())).color(theme::DIM));
            }
        });
        if dev.has_db {
            ui.label(
                RichText::new("⚠ This drive holds a rekordbox library that rekordcraft did not write. Exporting here replaces it with rekordcraft's tracks only.")
                    .color(egui::Color32::from_rgb(0xf0, 0xb0, 0x40)),
            );
        }
        if rows.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                let hint = match node {
                    DevNode::History(_) => "None of these tracks are on the drive any more",
                    _ if dev.manifest.tracks.is_empty() => "Nothing exported yet: drag tracks or playlists onto the drive in the Devices tree",
                    _ => "This playlist is empty",
                };
                ui.label(RichText::new(hint).color(theme::DIM));
            });
        }

        let dev = &*dev;
        if !rows.is_empty() {
            TableBuilder::new(ui)
                .id_salt("device-tracks")
                .striped(true)
                .resizable(true)
                .sense(Sense::click_and_drag())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial(36.0))
                .column(Column::initial(260.0).clip(true))
                .column(Column::initial(170.0).clip(true))
                .column(Column::initial(150.0).clip(true))
                .column(Column::initial(60.0))
                .column(Column::initial(44.0))
                .column(Column::initial(50.0))
                .column(Column::remainder().clip(true))
                .header(20.0, |mut h| {
                    for n in ["#", "Track Title", "Artist", "Album", "BPM", "Key", "Time", "Path on device"] {
                        h.col(|ui| {
                            ui.label(RichText::new(n).color(theme::DIM).size(12.0));
                        });
                    }
                })
                .body(|body| {
                    body.rows(20.0, rows.len(), |mut row| {
                        let k = row.index();
                        let t = &dev.manifest.tracks[rows[k]];
                        row.set_selected(selection.contains(&t.device_path));
                        row.col(|ui| {
                            ui.label(RichText::new((k + 1).to_string()).color(theme::DIM));
                        });
                        row.col(|ui| {
                            ui.label(t.meta.display_title());
                        });
                        row.col(|ui| {
                            ui.label(&t.meta.artist);
                        });
                        row.col(|ui| {
                            ui.label(&t.meta.album);
                        });
                        row.col(|ui| {
                            ui.label(format_bpm(t.bpm));
                        });
                        row.col(|ui| {
                            ui.label(&t.meta.key);
                        });
                        row.col(|ui| {
                            ui.label(format_time(t.meta.duration_s));
                        });
                        row.col(|ui| {
                            ui.label(RichText::new(&t.device_path).color(theme::DIM).size(11.0));
                        });
                        let r = row.response();
                        let lib_id = lib_ids.get(&t.source).copied();
                        if r.clicked() {
                            let m = r.ctx.input(|i| i.modifiers);
                            actions.push(DevAction::Click(t.device_path.clone(), m.command, m.shift));
                        }
                        if r.double_clicked() {
                            if let Some(id) = lib_id {
                                actions.push(DevAction::Load(id));
                            }
                        }
                        // Drag device tracks into collection playlists (or onto the deck).
                        if r.drag_started() {
                            let ids: Vec<u32> = if selection.contains(&t.device_path) {
                                rows.iter()
                                    .map(|i| &dev.manifest.tracks[*i])
                                    .filter(|x| selection.contains(&x.device_path))
                                    .filter_map(|x| lib_ids.get(&x.source).copied())
                                    .collect()
                            } else {
                                lib_id.into_iter().collect()
                            };
                            if !ids.is_empty() {
                                r.dnd_set_drag_payload(DragTracks(ids));
                            }
                        }
                        r.context_menu(|ui| {
                            if ui.add_enabled(lib_id.is_some(), egui::Button::new("Load to Deck")).clicked() {
                                if let Some(id) = lib_id {
                                    actions.push(DevAction::Load(id));
                                }
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Select All").clicked() {
                                actions.push(DevAction::SelectAll);
                                ui.close();
                            }
                            if ui.button("Show in Finder").clicked() {
                                actions.push(DevAction::Reveal(root.join(t.device_path.trim_start_matches('/'))));
                                ui.close();
                            }
                            ui.separator();
                            if ui.add_enabled(!busy, egui::Button::new("Remove from Device…")).clicked() {
                                if !selection.contains(&t.device_path) {
                                    actions.push(DevAction::Click(t.device_path.clone(), false, false));
                                }
                                actions.push(DevAction::Remove);
                                ui.close();
                            }
                        });
                    });
                });
        }

        let paths: Vec<String> = {
            let dev = self.device_cache(&root);
            rows.iter().map(|i| dev.manifest.tracks[*i].device_path.clone()).collect()
        };
        // ⌘A selects every row; ⌫ asks to remove the selection from the drive.
        let (select_all, delete) = ui.input(|i| (i.modifiers.command && i.key_pressed(egui::Key::A), i.key_pressed(egui::Key::Backspace) || i.key_pressed(egui::Key::Delete)));
        if !ui.ctx().egui_wants_keyboard_input() && self.has_keys() {
            if select_all {
                actions.push(DevAction::SelectAll);
            }
            if delete && !self.device_selection.is_empty() && !busy {
                actions.push(DevAction::Remove);
            }
        }
        for a in actions {
            match a {
                DevAction::Click(path, cmd, shift) => {
                    if shift {
                        let anchor = self.device_selection.iter().filter_map(|s| paths.iter().position(|p| p == s)).min();
                        let to = paths.iter().position(|p| *p == path);
                        if let (Some(a), Some(b)) = (anchor, to) {
                            self.device_selection = paths[a.min(b)..=a.max(b)].iter().cloned().collect();
                        }
                    } else if cmd {
                        if !self.device_selection.remove(&path) {
                            self.device_selection.insert(path);
                        }
                    } else {
                        self.device_selection.clear();
                        self.device_selection.insert(path);
                    }
                }
                DevAction::Load(id) => self.load_into_deck(id),
                DevAction::SelectAll => self.device_selection = paths.iter().cloned().collect(),
                DevAction::Reveal(p) => {
                    let _ = std::process::Command::new("open").arg("-R").arg(p).spawn();
                }
                DevAction::Remove => {
                    if !self.device_selection.is_empty() {
                        self.confirm = Some(Confirm::RemoveFromDevice { root: root.clone(), tracks: self.device_selection.iter().cloned().collect(), playlists: vec![] });
                    }
                }
            }
        }
        if refresh {
            self.devices_cache.remove(&root);
            self.device_selection.clear();
        }
        if eject {
            self.eject_device(&root);
        }
    }

    /// Unmount a drive and drop what was read from it.
    pub(crate) fn eject_device(&mut self, root: &Path) {
        let name = device_name(root);
        match rekordcraft_core::export::eject_device(root) {
            Ok(()) => {
                self.status = format!("Ejected {name}. It is safe to unplug the drive.");
                self.devices_cache.remove(root);
                self.last_device_scan = 0.0;
                self.rescan_devices();
            }
            Err(e) => self.status = format!("Could not eject {name}: {e:#}"),
        }
    }

    /// Copy a drive's playlist into the collection's playlists (tracks found by their source file).
    pub(crate) fn import_device_playlist(&mut self, root: &Path, i: usize) {
        let dev = self.device_cache(root);
        let Some(p) = dev.manifest.playlists.get(i).cloned() else { return };
        let sources: Vec<PathBuf> =
            p.tracks.iter().filter_map(|path| dev.manifest.tracks.iter().find(|t| &t.device_path == path)).map(|t| t.source.clone()).collect();
        let ids: Vec<u32> = sources.iter().filter_map(|s| self.lib.track_by_path(s)).collect();
        let id = self.lib.create_node(&format!("{} ({})", p.name, device_name(root)), 0, false);
        if let Some(pl) = self.lib.playlist_mut(id) {
            pl.track_ids = ids.clone();
        }
        self.status = format!("Imported \"{}\": {} of {} tracks found in the collection", p.name, ids.len(), p.tracks.len());
        self.save();
    }

    /// Copy history lists the players recorded on the drive into rekordcraft's Histories.
    pub(crate) fn import_device_history(&mut self, root: &Path, which: &[usize]) {
        let name = device_name(root);
        let lists: Vec<(String, Vec<PathBuf>)> = {
            let dev = self.device_cache(root);
            which.iter().filter_map(|i| dev.history.get(*i).cloned()).collect()
        };
        let today = chrono_today();
        let mut n = 0;
        for (hname, paths) in lists {
            let ids: Vec<u32> = paths.iter().filter_map(|p| self.lib.track_by_path(p)).collect();
            let full = format!("{name} {hname}");
            if self.lib.history.iter().any(|h| h.name == full && h.track_ids == ids) {
                continue;
            }
            self.lib.add_history(&full, &today, ids);
            n += 1;
        }
        self.status = format!("Imported {n} history list(s) from {name}");
        self.save();
    }
}
