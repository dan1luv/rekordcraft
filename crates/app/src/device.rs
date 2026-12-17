//! Devices, as rekordbox shows them: the drive's tree lives in the sidebar (All Tracks,
//! Playlists, Histories); this is the track list of the chosen node, with the drive's free
//! space and eject in its header.

use eframe::egui::{self, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use std::path::{Path, PathBuf};

use crate::browser::{self, Col};
use crate::{theme, App, Confirm, DevNode, DeviceCache, DragDriveTrack, DragTracks, View};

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
    /// A track that is not in the collection: loaded from the drive itself.
    LoadDrive(usize),
    Remove,
    Reveal(PathBuf),
    SelectAll,
}

impl App {
    /// The drive's contents, read once and kept until an export or removal changes them.
    pub(crate) fn device_cache(&mut self, root: &Path) -> &mut DeviceCache {
        if !self.devices_cache.contains_key(root) {
            // Read again: the waveforms and covers may have changed too.
            self.device_thumbs.forget(root);
        }
        self.devices_cache.entry(root.to_path_buf()).or_insert_with(|| {
            let manifest = rekordcraft_core::export::device_library(root);
            let pdb = root.join("PIONEER/rekordbox/export.pdb");
            let ours = root.join("PIONEER/rekordcraft.json").exists() || root.join(rekordcraft_core::export::OLD_MANIFEST).exists();
            DeviceCache {
                root: root.to_path_buf(),
                manifest,
                space: crate::platform::disk_space(root),
                has_db: pdb.exists() && !ours,
                node: DevNode::All,
                sort: None,
                cursor: None,
                scroll: None,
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
        let cols: Vec<Col> = self.prefs.columns.clone();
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
                RichText::new("⚠ This drive holds a rekordbox library. Exports add rekordcraft's tracks to it; its databases are backed up on the drive before the first write.")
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

        // The same columns as the collection's list, filled from the drive: its database for the
        // texts, its ANLZ files for the waveform and cues, its covers.
        let rows = Self::sorted(dev, rows);
        let sort = dev.sort;
        // A controller's browse knob moves over the rows.
        self.device_controller_move(&root, &rows);
        let dev = self.devices_cache.get_mut(&root).expect("read above");
        let scroll_row = dev.scroll.take();
        let extras: Vec<Option<std::sync::Arc<crate::thumbs::DeviceExtra>>> = {
            let dev = self.devices_cache.get(&root).expect("read above");
            let shown = cols.iter().any(|c| matches!(c, Col::Preview | Col::Artwork));
            rows.iter()
                .map(|i| {
                    let t = &dev.manifest.tracks[*i];
                    if !shown || t.analyze_path.is_empty() {
                        return None;
                    }
                    self.device_thumbs.get(&root, &t.analyze_path, t.artwork.as_deref())
                })
                .collect()
        };
        let mut sort_by: Option<Col> = None;
        let dev = self.devices_cache.get(&root).expect("read above");
        let this = &*self;
        if !rows.is_empty() {
            let st = &this.prefs.settings;
            let font = if st.list_bold { theme::bold(st.list_font) } else { egui::FontId::proportional(st.list_font) };
            let row_h = browser::ROW_H + st.line_spacing.round();
            ui.painter().rect_filled(ui.available_rect_before_wrap(), 0.0, theme::ROW_EVEN);
            egui::ScrollArea::horizontal().id_salt("device_h").auto_shrink([false, false]).show(ui, |ui| {
                ui.style_mut().text_styles.insert(egui::TextStyle::Body, font);
                ui.spacing_mut().item_spacing.y = 0.0;
                let order_key: Vec<u8> = cols.iter().map(|c| *c as u8).collect();
                let mut table = TableBuilder::new(ui)
                    .id_salt(("device-tracks", order_key))
                    .striped(true)
                    .resizable(true)
                    .sense(Sense::click_and_drag())
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .min_scrolled_height(0.0);
                if let Some(r) = scroll_row {
                    table = table.scroll_to_row(r, Some(egui::Align::Center));
                }
                for c in &cols {
                    table = table.column(c.column());
                }
                table = table.column(Column::remainder());
                table
                    .header(browser::ROW_H, |mut header| {
                        for c in &cols {
                            let (_, resp) = header.col(|ui| {
                                browser::header_cell_bg(ui);
                                let sorted = sort.filter(|s| s.0 == *c);
                                ui.label(RichText::new(c.name()).color(if sorted.is_some() { theme::ACCENT } else { theme::HEADER_TEXT }).size(14.0));
                                if let Some((_, asc)) = sorted {
                                    let r = ui.max_rect();
                                    ui.painter().text(egui::pos2(r.right() - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, if asc { "↑" } else { "↓" }, egui::FontId::proportional(14.0), theme::ACCENT);
                                }
                            });
                            if resp.clicked() {
                                sort_by = Some(*c);
                            }
                        }
                        header.col(browser::header_cell_bg);
                    })
                    .body(|body| {
                        body.rows(row_h, rows.len(), |mut row| {
                            let k = row.index();
                            let dt = &dev.manifest.tracks[rows[k]];
                            let t = &dt.meta;
                            let extra = extras[k].as_deref();
                            row.set_selected(selection.contains(&dt.device_path));
                            for c in &cols {
                                row.col(|ui| match c {
                                    Col::Index => {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(RichText::new((k + 1).to_string()).color(theme::DIM).size(14.0));
                                        });
                                    }
                                    Col::Color => {
                                        let r = ui.max_rect();
                                        let bar = egui::Rect::from_center_size(r.center(), egui::vec2(4.0, r.height() - 6.0));
                                        ui.painter().rect_filled(bar, 1.0, theme::track_color(t.color));
                                    }
                                    Col::Preview => {
                                        let cell = ui.max_rect();
                                        ui.painter().rect_filled(cell.expand2(egui::vec2(4.0, 0.0)), 0.0, egui::Color32::BLACK);
                                        if let Some(x) = extra {
                                            browser::list_thumb(ui, &x.thumb, this.prefs.wave_color());
                                            if this.prefs.settings.preview_cue_markers {
                                                browser::cue_markers(ui.painter(), cell, browser::preview_wave_rect(cell), &x.cues, t.duration_s);
                                            }
                                        }
                                    }
                                    Col::Artwork => {
                                        if let Some(tex) = extra.and_then(|x| x.art.as_ref()) {
                                            let r = ui.max_rect();
                                            let h = (r.height() / r.width().max(1.0)).min(1.0);
                                            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.5 - h / 2.0), egui::pos2(1.0, 0.5 + h / 2.0));
                                            ui.painter().image(tex.id(), r, uv, egui::Color32::WHITE);
                                        }
                                    }
                                    Col::Rating => {
                                        browser::stars(ui, t.rating, None);
                                    }
                                    _ => {
                                        let text = c.text(t, this);
                                        if c.right_aligned() {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.label(text);
                                            });
                                        } else {
                                            ui.label(text);
                                        }
                                    }
                                });
                            }
                            row.col(|_| {});
                            let r = row.response().on_hover_text_at_pointer(&dt.device_path);
                            let lib_id = lib_ids.get(&dt.source).copied();
                            if r.clicked() {
                                let m = r.ctx.input(|i| i.modifiers);
                                actions.push(DevAction::Click(dt.device_path.clone(), m.command, m.shift));
                            }
                            if r.double_clicked() {
                                actions.push(lib_id.map_or(DevAction::LoadDrive(rows[k]), DevAction::Load));
                            }
                            // Drag device tracks into collection playlists (or onto the deck).
                            if r.drag_started() && lib_id.is_none() {
                                // Not in the collection: it can only go onto a deck.
                                r.dnd_set_drag_payload(DragDriveTrack { root: root.clone(), index: rows[k] });
                            } else if r.drag_started() {
                                let ids: Vec<u32> = if selection.contains(&dt.device_path) {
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
                                if ui.button("Load to Deck").clicked() {
                                    actions.push(lib_id.map_or(DevAction::LoadDrive(rows[k]), DevAction::Load));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Select All").clicked() {
                                    actions.push(DevAction::SelectAll);
                                    ui.close();
                                }
                                if ui.button("Show in Finder").clicked() {
                                    actions.push(DevAction::Reveal(root.join(dt.device_path.trim_start_matches('/'))));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.add_enabled(!busy, egui::Button::new("Remove from Device…")).clicked() {
                                    if !selection.contains(&dt.device_path) {
                                        actions.push(DevAction::Click(dt.device_path.clone(), false, false));
                                    }
                                    actions.push(DevAction::Remove);
                                    ui.close();
                                }
                            });
                        });
                    });
            });
        }
        // A click on a header sorts by it; a second one turns the order round, a third goes
        // back to the drive's order.
        if let Some(c) = sort_by {
            let dev = self.device_cache(&root);
            dev.sort = match dev.sort {
                Some((s, true)) if s == c => Some((c, false)),
                Some((s, false)) if s == c => None,
                _ => Some((c, true)),
            };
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
                    self.device_cache(&root).cursor = Some(path.clone());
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
                DevAction::LoadDrive(i) => self.load_from_drive(&root, i),
                DevAction::SelectAll => self.device_selection = paths.iter().cloned().collect(),
                DevAction::Reveal(p) => {
                    crate::platform::reveal(&p);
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

    /// Load a track of the drive that is not in the collection, as rekordbox does: the file
    /// on the drive, with the grid, waveforms and cues of the drive's analysis files. It
    /// stays out of the collection; edits to it last for the session.
    pub(crate) fn load_from_drive(&mut self, root: &Path, i: usize) {
        if let Some(id) = self.device_track_id(root, i) {
            self.load_into_deck(id);
        }
    }

    /// The id a deck loads a track of the drive by: its collection id when its file is in
    /// the collection, else a session-only track read from the drive.
    pub(crate) fn device_track_id(&mut self, root: &Path, i: usize) -> Option<u32> {
        let dt = self.device_cache(root).manifest.tracks.get(i).cloned()?;
        if let Some(t) = self.lib.tracks.iter().find(|t| t.path == dt.source) {
            return Some(t.id);
        }
        let path = root.join(dt.device_path.trim_start_matches('/'));
        if !path.is_file() {
            self.status = format!("Not on the drive: {}", dt.device_path);
            return None;
        }
        let dat = root.join(dt.analyze_path.trim_start_matches('/'));
        let read = |ext: &str| if dt.analyze_path.is_empty() { Vec::new() } else { std::fs::read(dat.with_extension(ext)).unwrap_or_default() };
        let (mut a, cues) = rekordcraft_core::anlz::read_device(&read("DAT"), &read("EXT"), &read("2EX"));
        a.duration_s = f64::from(dt.meta.duration_s);
        a.sample_rate = dt.meta.sample_rate;
        a.bit_depth = dt.meta.bit_depth;
        if a.beats.is_empty() {
            a.bpm = dt.bpm;
        }
        let mut t = dt.meta.clone();
        t.path = path;
        t.cues = cues;
        t.has_artwork = false;
        if t.bpm <= 0.0 {
            t.bpm = a.bpm;
        }
        Some(self.lib.add_drive_track(t, a))
    }

    /// Manifest indices of a node's rows in the order the list shows them.
    fn sorted(dev: &DeviceCache, mut rows: Vec<usize>) -> Vec<usize> {
        if let Some((col, asc)) = dev.sort {
            let tracks = &dev.manifest.tracks;
            rows.sort_by(|a, b| {
                let o = col.compare(&tracks[*a].meta, &tracks[*b].meta);
                if asc { o } else { o.reverse() }
            });
        }
        rows
    }

    /// The rows of the drive's list as shown.
    fn device_list(&mut self, root: &Path) -> Vec<usize> {
        let dev = self.device_cache(root);
        let rows = Self::device_rows(dev, dev.node);
        Self::sorted(dev, rows)
    }

    /// Move the controller's browse cursor over the drive's list by the knob's pending steps:
    /// the row it reaches is selected and scrolled into view.
    fn device_controller_move(&mut self, root: &Path, rows: &[usize]) {
        if self.ctl.moves == 0 || !self.has_keys() {
            return;
        }
        let by = std::mem::take(&mut self.ctl.moves);
        if rows.is_empty() {
            return;
        }
        let dev = self.device_cache(root);
        let cur = dev.cursor.as_ref().and_then(|c| rows.iter().position(|i| &dev.manifest.tracks[*i].device_path == c));
        let next = match cur {
            None => 0,
            Some(p) => (p as i64 + i64::from(by)).clamp(0, rows.len() as i64 - 1) as usize,
        };
        let path = dev.manifest.tracks[rows[next]].device_path.clone();
        dev.cursor = Some(path.clone());
        dev.scroll = Some(next);
        self.device_selection.clear();
        self.device_selection.insert(path);
    }

    /// The drive track a controller loads: the row under its browse cursor (after any steps
    /// not drawn yet), else the first selected one. `None` outside a drive's list.
    pub(crate) fn device_controller_track(&mut self) -> Option<u32> {
        let View::Device(root) = self.view.clone() else { return None };
        let rows = self.device_list(&root);
        self.device_controller_move(&root, &rows);
        let selection = self.device_selection.clone();
        let dev = self.device_cache(&root);
        let at = |p: &String| rows.iter().copied().find(|i| &dev.manifest.tracks[*i].device_path == p);
        let i = dev.cursor.as_ref().filter(|c| selection.contains(*c)).and_then(at).or_else(|| selection.iter().find_map(at))?;
        self.device_track_id(&root, i)
    }

    /// The browse knob in the Devices tree: steps over each drive's All Tracks, playlists,
    /// history and hot cue bank lists, in the order of the tree, opening each in the list.
    pub(crate) fn device_step_node(&mut self, by: i32) -> bool {
        let View::Device(root) = self.view.clone() else { return false };
        let mut nodes: Vec<(PathBuf, DevNode)> = Vec::new();
        for d in self.devices.clone() {
            let dev = self.device_cache(&d);
            nodes.push((d.clone(), DevNode::All));
            nodes.extend((0..dev.manifest.playlists.len()).map(|i| (d.clone(), DevNode::Playlist(i))));
            nodes.extend((0..dev.history.len()).map(|i| (d.clone(), DevNode::History(i))));
            nodes.extend((0..dev.manifest.hot_cue_banks.len()).map(|i| (d.clone(), DevNode::Bank(i))));
        }
        let here = self.device_cache(&root).node;
        let Some(cur) = nodes.iter().position(|(d, n)| *d == root && *n == here) else { return true };
        let next = (cur as i64 + i64::from(by)).clamp(0, nodes.len() as i64 - 1) as usize;
        if next != cur {
            let (d, node) = nodes[next].clone();
            let dev = self.device_cache(&d);
            dev.node = node;
            dev.cursor = None;
            dev.scroll = Some(0);
            self.device_selection.clear();
            if d != root {
                self.view = View::Device(d);
            }
        }
        true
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
