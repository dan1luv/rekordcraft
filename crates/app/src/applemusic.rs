//! Apple Music: Music.app's playlists in the sidebar tree and the chosen node's tracks in the
//! list. Tracks go to the collection, playlists to the collection or a drive, and plain
//! Music playlists are edited in Music.app (add, remove, reorder).

use eframe::egui::{self, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rekordcraft_core::applemusic::edit::Edit;
use rekordcraft_core::applemusic::{AmImport, AmKind, AmLibrary};
use rekordcraft_core::export::ExportRequest;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::sidebar::{empty_note, tree_row_ex, Action};
use crate::{format_bpm, format_time, theme, App, DragTracks, View};

/// The section's state: the library read from Music and the list's selection.
#[derive(Default)]
pub struct AmState {
    pub lib: Option<AmLibrary>,
    pub error: Option<String>,
    pub loading: bool,
    /// Playlists with an edit running in Music.
    pub editing: HashSet<String>,
    /// Selected rows: positions in the shown list (a track can be in a playlist twice).
    pub selection: BTreeSet<usize>,
    pub anchor: Option<usize>,
}

/// Music tracks being dragged; `from` is set when they come from an editable playlist's
/// rows (its pid and their positions), so a drop inside it reorders.
#[derive(Clone)]
pub struct DragAmTracks {
    pub pids: Vec<String>,
    pub from: Option<(String, Vec<usize>)>,
}

/// A Music playlist or folder being dragged (onto a drive).
#[derive(Clone)]
pub struct DragAmNode(pub String);

/// Where Music tracks go once they are in the collection.
#[derive(Clone, Debug)]
pub enum AmTarget {
    Collection,
    Playlist(u32),
    Device(PathBuf),
    /// Deck `n`, or the focused one with `None`.
    Deck(Option<u8>),
}

/// What a click in the track list does, collected while the table is drawn.
enum Row {
    Click(usize, bool, bool),
    To(Vec<String>, AmTarget),
    Drop(usize, DragAmTracks),
    DropFiles(Vec<u32>),
    Remove,
    SelectAll,
    Reveal(PathBuf),
}

/// `list` with the tracks at `moved` put before position `target` (positions in `list`;
/// `target == list.len()` is the end).
pub fn reorder(list: &[String], moved: &[usize], target: usize) -> Vec<String> {
    let moved: BTreeSet<usize> = moved.iter().copied().filter(|i| *i < list.len()).collect();
    let picked: Vec<String> = moved.iter().map(|i| list[*i].clone()).collect();
    let before = moved.iter().filter(|i| **i < target).count();
    let mut rest: Vec<String> = list.iter().enumerate().filter(|(i, _)| !moved.contains(i)).map(|(_, t)| t.clone()).collect();
    let at = target.saturating_sub(before).min(rest.len());
    rest.splice(at..at, picked);
    rest
}

impl App {
    /// The sidebar body: Refresh, All Tracks and Music's playlist tree.
    pub(crate) fn apple_music_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.am.lib.is_none() && !self.am.loading && self.am.error.is_none() {
            self.am_reload();
        }
        let r = tree_row_ex(ui, 0, None, "↻ Refresh", None, false, Sense::click()).on_hover_text("Read the Music library again");
        if r.clicked() {
            actions.push(Action::AmRefresh);
        }
        if self.am.loading {
            empty_note(ui, "Reading the Music library…");
        }
        if let Some(e) = &self.am.error {
            empty_note(ui, e);
        }
        let Some(am) = &self.am.lib else { return };
        let r = tree_row_ex(ui, 0, None, "♪ All Tracks", Some(am.all.len()), self.view == View::AppleMusic(None), Sense::click());
        if r.clicked() {
            actions.push(Action::Select(View::AppleMusic(None)));
        }
        let ctx = TreeCtx {
            am,
            view: &self.view,
            devices: &self.devices,
            editing: &self.am.editing,
            busy: self.jobs.busy(),
        };
        am_tree(ui, &ctx, None, 0, actions);
    }

    /// "Analyze" on a playlist or folder: its tracks with a file join the collection, and
    /// those not analysed yet are analysed (whatever the auto analysis setting says).
    pub(crate) fn am_analyze(&mut self, pid: &str) {
        let Some(am) = &self.am.lib else { return };
        let pids = am.node_tracks(Some(pid));
        let Some(r) = self.am_add(&pids) else { return };
        // `am_add` already sent the new ones when auto analysis is on.
        let sent = self.prefs.settings.auto_analyze;
        let ids: Vec<u32> = r
            .ids
            .into_iter()
            .filter(|id| !(sent && r.added.contains(id)) && self.lib.track(*id).is_some_and(|t| !t.analyzed))
            .collect();
        self.analyze(ids);
    }

    /// The list of the chosen node: All Tracks, a playlist, or every track under a folder.
    pub(crate) fn apple_music_view(&mut self, ui: &mut egui::Ui, node: Option<String>) {
        let Some(am) = &self.am.lib else {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                let text = self.am.error.clone().unwrap_or_else(|| "Reading the Music library…".into());
                ui.label(RichText::new(text).color(theme::DIM));
            });
            return;
        };
        let rows = am.node_tracks(node.as_deref());
        let playlist = node.as_deref().and_then(|p| am.playlist(p));
        let editable = playlist.is_some_and(|p| p.editable());
        let title = playlist.map(|p| p.name.clone()).unwrap_or_else(|| "All Tracks".into());
        let saving = node.as_ref().is_some_and(|p| self.am.editing.contains(p));
        let missing = rows.iter().filter(|p| am.tracks.get(*p).is_some_and(|t| !t.available)).count();
        let mut actions: Vec<Row> = Vec::new();

        let head = Head {
            title,
            count: rows.len(),
            saving,
            selected: self.am.selection.len(),
            missing,
            skipped: if node.is_none() { am.skipped } else { 0 },
            locked: !editable && playlist.is_some(),
        };
        am_header(ui, &head);

        // Music has no key: show the one our analysis found for files already in the collection.
        // shortcut: rebuilt each frame over the whole collection, cache it if big libraries lag.
        let keys: HashMap<&Path, String> = self.lib.tracks.iter().filter(|t| !t.key.is_empty()).map(|t| (t.path.as_path(), self.key_display(&t.key))).collect();
        let load_to = self.load_targets();
        let table = TableCtx {
            am,
            keys: &keys,
            rows: &rows,
            sel: &self.am.selection,
            node: &node,
            editable,
            saving,
            devices: &self.devices,
            load_to: &load_to,
            busy: self.jobs.busy(),
        };
        am_table(ui, &table, &mut actions);
        // ⌘A selects every row; ⌫ takes the selection out of an editable playlist.
        let (select_all, delete) = ui.input(|i| (i.modifiers.command && i.key_pressed(egui::Key::A), i.key_pressed(egui::Key::Backspace) || i.key_pressed(egui::Key::Delete)));
        if !ui.ctx().egui_wants_keyboard_input() && self.has_keys() {
            if select_all {
                actions.push(Row::SelectAll);
            }
            if delete && editable && !saving && !self.am.selection.is_empty() {
                actions.push(Row::Remove);
            }
        }
        let pid = node.unwrap_or_default();
        for a in actions {
            self.am_row_action(&pid, &rows, a);
        }
    }

    fn am_row_action(&mut self, playlist: &str, rows: &[String], a: Row) {
        match a {
            Row::Click(k, cmd, shift) => {
                let s = &mut self.am.selection;
                match (shift, self.am.anchor) {
                    (true, Some(a)) => {
                        s.clear();
                        s.extend(a.min(k)..=a.max(k));
                    }
                    _ if cmd => {
                        if !s.remove(&k) {
                            s.insert(k);
                        }
                        self.am.anchor = Some(k);
                    }
                    _ => {
                        s.clear();
                        s.insert(k);
                        self.am.anchor = Some(k);
                    }
                }
            }
            Row::SelectAll => self.am.selection = (0..rows.len()).collect(),
            Row::Reveal(p) => crate::platform::reveal(&p),
            Row::To(pids, target) => self.am_to_collection(&pids, target),
            Row::Remove => {
                let at = self.am.selection.iter().filter_map(|i| rows.get(*i).map(|p| (*i, p.clone()))).collect();
                let edit = Edit::RemoveAt {
                    playlist: playlist.to_string(),
                    at,
                };
                self.am_edit(edit);
            }
            Row::Drop(k, p) => {
                let edit = match p.from {
                    Some((from, moved)) if from == playlist => Edit::Rewrite {
                        playlist: playlist.to_string(),
                        tracks: reorder(rows, &moved, k),
                    },
                    _ => Edit::Append {
                        playlist: playlist.to_string(),
                        tracks: p.pids,
                    },
                };
                self.am_edit(edit);
            }
            Row::DropFiles(ids) => self.am_add_files(playlist, &ids),
        }
    }

    /// Read the Music library again (on a thread).
    pub(crate) fn am_reload(&mut self) {
        self.am.loading = true;
        self.jobs.apple_music_read();
    }

    /// The library arrived from its thread.
    pub(crate) fn am_loaded(&mut self, r: Result<AmLibrary, String>) {
        self.am.loading = false;
        match r {
            Ok(lib) => {
                self.am.lib = Some(lib);
                self.am.error = None;
            }
            Err(e) => self.am.error = Some(e),
        }
        self.am.selection.clear();
        if let View::AppleMusic(Some(p)) = &self.view {
            if self.am.lib.as_ref().is_some_and(|am| am.playlist(p).is_none()) {
                self.set_view(View::AppleMusic(None));
            }
        }
    }

    /// Send a change of a Music playlist to Music; tracks whose file is missing are left
    /// out (Music refuses them).
    pub(crate) fn am_edit(&mut self, mut edit: Edit) {
        let Some(am) = &self.am.lib else { return };
        if self.am.editing.contains(edit.playlist()) {
            return;
        }
        // A reorder clears the playlist and adds every track again: a track whose file is
        // missing would not come back, and the playlist would lose it.
        if let Edit::Rewrite { playlist, .. } = &edit {
            let lost = am.node_tracks(Some(playlist)).iter().filter(|t| am.tracks.get(*t).is_none_or(|t| !t.available)).count();
            if lost > 0 {
                self.status = format!("Cannot reorder: {lost} track(s) of this playlist have no file (grey); Music would drop them");
                return;
            }
        }
        if let Edit::Append { tracks, .. } = &mut edit {
            let n = tracks.len();
            tracks.retain(|t| am.tracks.get(t).is_some_and(|t| t.available));
            if tracks.len() < n {
                self.status = format!("{} track(s) left out: their file is not found", n - tracks.len());
            }
            if tracks.is_empty() {
                return;
            }
        }
        self.am.editing.insert(edit.playlist().to_string());
        self.jobs.apple_music_edit(edit);
    }

    /// Collection tracks dropped on a Music playlist: their files go into it.
    pub(crate) fn am_add_files(&mut self, playlist: &str, ids: &[u32]) {
        let paths: Vec<PathBuf> = ids.iter().filter_map(|id| self.lib.track(*id)).map(|t| t.path.clone()).filter(|p| p.exists()).collect();
        if paths.len() < ids.len() {
            self.status = format!("{} track(s) left out: their file is not found", ids.len() - paths.len());
        }
        if paths.is_empty() {
            return;
        }
        let edit = Edit::AddFiles {
            playlist: playlist.to_string(),
            paths,
        };
        self.am_edit(edit);
    }

    /// An edit finished: show the playlist as Music has it now, or the error (and read the
    /// library again, so the list matches Music).
    pub(crate) fn am_edited(&mut self, playlist: String, r: Result<Vec<String>, String>) {
        self.am.editing.remove(&playlist);
        self.am.selection.clear();
        match r {
            Ok(tracks) => {
                let Some(am) = self.am.lib.as_mut() else { return };
                let known = std::mem::take(&mut am.tracks);
                if let Some(p) = am.playlist_mut(&playlist) {
                    p.set_tracks(tracks, &known);
                    self.status = format!("Saved \"{}\" in Music", p.name);
                }
                am.tracks = known;
            }
            Err(e) => {
                self.status = format!("Music playlist not changed: {e}");
                self.am_reload();
            }
        }
    }

    /// Bring Music tracks into the collection, then put them where they were sent.
    pub(crate) fn am_to_collection(&mut self, pids: &[String], target: AmTarget) {
        let Some(r) = self.am_add(pids) else { return };
        match target {
            AmTarget::Collection => {}
            AmTarget::Playlist(id) => self.sidebar_action(&self.ctx.clone(), Action::AddTracks(id, r.ids)),
            AmTarget::Device(d) => {
                let req = ExportRequest {
                    track_ids: r.ids,
                    ..Default::default()
                };
                self.export_to(d, req);
            }
            AmTarget::Deck(n) => {
                if let Some(id) = r.ids.first() {
                    self.load_to(n, *id);
                }
            }
        }
    }

    /// Add Music tracks to the collection (saved, new ones analysed when set) and say so.
    pub(crate) fn am_add(&mut self, pids: &[String]) -> Option<AmImport> {
        let am = self.am.lib.as_ref()?;
        let r = self.lib.add_apple_music_tracks(am, pids, self.prefs.settings.grouping_label);
        let mut msg = format!("{} track(s) in the collection ({} new)", r.ids.len(), r.added.len());
        if r.skipped > 0 {
            msg.push_str(&format!(", {} left out: file not found", r.skipped));
        }
        self.status = msg;
        self.save();
        if self.prefs.settings.auto_analyze && !r.added.is_empty() {
            self.analyze(r.added.clone());
        }
        Some(r)
    }

    /// Import a Music playlist or folder under the collection's "Apple Music" folder, and
    /// export it to a drive when one is given.
    pub(crate) fn am_import(&mut self, pid: &str, device: Option<PathBuf>) {
        let Some(am) = &self.am.lib else { return };
        let r = self.lib.import_apple_music(am, pid, self.prefs.settings.grouping_label);
        let mut msg = format!(
            "Imported into \"{}\": {} track(s), {} new",
            rekordcraft_core::applemusic::APPLE_MUSIC_FOLDER,
            r.ids.len(),
            r.added.len()
        );
        if r.skipped > 0 {
            msg.push_str(&format!(", {} left out: file not found", r.skipped));
        }
        self.status = msg;
        self.save();
        if self.prefs.settings.auto_analyze && !r.added.is_empty() {
            self.analyze(r.added.clone());
        }
        if let (Some(d), true) = (device, r.node != 0) {
            let req = ExportRequest {
                playlist_ids: vec![r.node],
                ..Default::default()
            };
            self.export_to(d, req);
        }
    }
}

/// What the track table needs from the app while it is borrowed.
struct TableCtx<'a> {
    am: &'a AmLibrary,
    /// Keys of collection tracks by file, in the chosen notation.
    keys: &'a HashMap<&'a Path, String>,
    rows: &'a [String],
    sel: &'a BTreeSet<usize>,
    node: &'a Option<String>,
    editable: bool,
    saving: bool,
    devices: &'a [PathBuf],
    /// The decks the "Load" menu offers.
    load_to: &'a [(Option<u8>, String)],
    busy: bool,
}

/// The track rows: selection, double-click, drag out, drops for reorder and adding, menu.
fn am_table(ui: &mut egui::Ui, c: &TableCtx, actions: &mut Vec<Row>) {
    TableBuilder::new(ui)
        .id_salt("apple-music-tracks")
        .striped(true)
        .resizable(true)
        .sense(Sense::click_and_drag())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(36.0))
        .column(Column::initial(260.0).clip(true))
        .column(Column::initial(170.0).clip(true))
        .column(Column::initial(150.0).clip(true))
        .column(Column::initial(100.0).clip(true))
        .column(Column::initial(60.0))
        .column(Column::initial(50.0))
        .column(Column::initial(50.0))
        .column(Column::remainder().clip(true))
        .header(20.0, |mut h| {
            for n in ["#", "Track Title", "Artist", "Album", "Genre", "BPM", "Time", "Key", "Location"] {
                h.col(|ui| {
                    ui.label(RichText::new(n).color(theme::DIM).size(12.0));
                });
            }
        })
        .body(|body| {
            body.rows(20.0, c.rows.len(), |mut row| {
                let k = row.index();
                let Some(t) = c.am.tracks.get(&c.rows[k]) else { return };
                let color = if t.available { theme::TEXT } else { theme::DIM };
                row.set_selected(c.sel.contains(&k));
                let cells = [
                    (k + 1).to_string(),
                    t.title.clone(),
                    t.artist.clone(),
                    t.album.clone(),
                    t.genre.clone(),
                    format_bpm(t.bpm),
                    format_time(t.duration_s),
                    c.keys.get(t.path.as_path()).cloned().unwrap_or_default(),
                ];
                for c in cells {
                    row.col(|ui| {
                        ui.label(RichText::new(c).color(color));
                    });
                }
                row.col(|ui| {
                    ui.label(RichText::new(t.path.display().to_string()).color(theme::DIM).size(11.0));
                });
                let r = row.response();
                // The rows a drag or menu acts on: the selection when this row is in it.
                let picked: Vec<usize> = if c.sel.contains(&k) { c.sel.iter().copied().filter(|i| *i < c.rows.len()).collect() } else { vec![k] };
                let pids: Vec<String> = picked.iter().map(|i| c.rows[*i].clone()).collect();
                if r.clicked() {
                    let m = r.ctx.input(|i| i.modifiers);
                    actions.push(Row::Click(k, m.command, m.shift));
                }
                if r.double_clicked() {
                    actions.push(Row::To(vec![t.pid.clone()], AmTarget::Deck(None)));
                }
                let held = crate::hold_menu::held(&r);
                if r.drag_started() && !held {
                    let from = c.editable.then(|| (c.node.clone().unwrap_or_default(), picked.clone()));
                    let payload = DragAmTracks {
                        pids: pids.clone(),
                        from,
                    };
                    r.dnd_set_drag_payload(payload);
                }
                if c.editable && !c.saving {
                    // The lower half of a row drops after it, so the end is reachable.
                    let below = r.ctx.pointer_interact_pos().is_some_and(|p| p.y > r.rect.center().y);
                    let hover = r.dnd_hover_payload::<DragAmTracks>().is_some() || r.dnd_hover_payload::<DragTracks>().is_some();
                    if hover {
                        let y = if below { r.rect.bottom() } else { r.rect.top() };
                        ui_line(&r, y);
                    }
                    if let Some(p) = crate::dropped_on::<DragAmTracks>(&r) {
                        actions.push(Row::Drop(k + usize::from(below), (*p).clone()));
                    }
                    if let Some(p) = crate::dropped_on::<DragTracks>(&r) {
                        actions.push(Row::DropFiles(p.0.clone()));
                    }
                }
                let menu = RowMenu {
                    row: k,
                    pid: t.pid.clone(),
                    pids,
                    path: t.path.clone(),
                    devices: c.devices,
                    load_to: c.load_to,
                    busy: c.busy,
                    editable: c.editable,
                    saving: c.saving,
                    in_selection: c.sel.contains(&k),
                };
                crate::hold_menu::track_menu(&r, held, |ui| row_menu(ui, &menu, actions));
            });
        });
}

/// What the list's header shows.
struct Head {
    title: String,
    count: usize,
    saving: bool,
    selected: usize,
    missing: usize,
    skipped: usize,
    /// A playlist that cannot be edited here.
    locked: bool,
}

/// The title row (with the edit in progress and the selection) and the notes under it.
fn am_header(ui: &mut egui::Ui, h: &Head) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Apple Music  ›  {}  ({} tracks)", h.title, h.count)).size(14.5).color(theme::TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if h.saving {
                ui.spinner();
                ui.label(RichText::new("Saving to Music…").color(theme::DIM));
            }
            if h.selected > 0 {
                ui.label(RichText::new(format!("{} selected", h.selected)).color(theme::DIM));
            }
        });
    });
    let mut notes = Vec::new();
    if h.missing > 0 {
        notes.push(format!("{} file(s) not found (grey): connect their drive or relink them in Music", h.missing));
    }
    if h.skipped > 0 {
        notes.push(format!("{} item(s) without a file on this Mac (streaming, cloud, DRM) are not listed", h.skipped));
    }
    if h.locked {
        notes.push("Read only here: a smart playlist, a folder, or a playlist with streaming tracks".into());
    }
    for n in notes {
        ui.label(RichText::new(n).color(theme::DIM).size(11.5));
    }
}

/// The right-click menu of a track row.
fn row_menu(ui: &mut egui::Ui, m: &RowMenu, actions: &mut Vec<Row>) {
    theme::rb_menu_style(ui);
    if ui.button("Add to Collection").clicked() {
        actions.push(Row::To(m.pids.clone(), AmTarget::Collection));
        ui.close();
    }
    ui.menu_button("Load", |ui| {
        theme::rb_menu_style(ui);
        for (n, label) in m.load_to {
            if ui.button(label).clicked() {
                actions.push(Row::To(vec![m.pid.clone()], AmTarget::Deck(*n)));
                ui.close();
            }
        }
    });
    for d in m.devices {
        let label = format!("Export to {}", crate::device::device_name(d));
        if ui.add_enabled(!m.busy, egui::Button::new(label)).clicked() {
            actions.push(Row::To(m.pids.clone(), AmTarget::Device(d.clone())));
            ui.close();
        }
    }
    ui.separator();
    if ui.button("Select All").clicked() {
        actions.push(Row::SelectAll);
        ui.close();
    }
    if ui.button("Show in Finder").clicked() {
        actions.push(Row::Reveal(m.path.clone()));
        ui.close();
    }
    if m.editable {
        ui.separator();
        if ui.add_enabled(!m.saving, egui::Button::new("Remove from Playlist")).clicked() {
            if !m.in_selection {
                actions.push(Row::Click(m.row, false, false));
            }
            actions.push(Row::Remove);
            ui.close();
        }
    }
}

/// What a row's menu needs.
struct RowMenu<'a> {
    row: usize,
    pid: String,
    pids: Vec<String>,
    path: PathBuf,
    devices: &'a [PathBuf],
    load_to: &'a [(Option<u8>, String)],
    busy: bool,
    editable: bool,
    saving: bool,
    in_selection: bool,
}

/// What the tree rows need from the app while it is borrowed.
struct TreeCtx<'a> {
    am: &'a AmLibrary,
    view: &'a View,
    devices: &'a [PathBuf],
    editing: &'a HashSet<String>,
    busy: bool,
}

/// Music's playlists under `parent`, folders open and close.
fn am_tree(ui: &mut egui::Ui, c: &TreeCtx, parent: Option<&str>, depth: usize, actions: &mut Vec<Action>) {
    for p in c.am.playlists.iter().filter(|p| p.parent.as_deref() == parent) {
        let folder = p.kind == AmKind::Folder;
        let open_key = egui::Id::unique(("am-open", &p.pid));
        let open = folder.then(|| ui.ctx().data_mut(|x| *x.get_persisted_mut_or(open_key, false)));
        let icon = match p.kind {
            AmKind::Folder => "📁",
            AmKind::Smart => "⚙",
            AmKind::Playlist => "♫",
        };
        let selected = *c.view == View::AppleMusic(Some(p.pid.clone()));
        let count = (!folder).then_some(p.tracks.len());
        let r = tree_row_ex(ui, depth, open, &format!("{icon} {}", p.name), count, selected, Sense::click_and_drag());
        if r.clicked() {
            if let Some(o) = open {
                ui.ctx().data_mut(|x| x.insert_persisted(open_key, !o));
            }
            actions.push(Action::Select(View::AppleMusic(Some(p.pid.clone()))));
        }
        if r.drag_started() {
            r.dnd_set_drag_payload(DragAmNode(p.pid.clone()));
        }
        if p.editable() && !c.editing.contains(&p.pid) {
            let hover = r.dnd_hover_payload::<DragAmTracks>().is_some() || r.dnd_hover_payload::<DragTracks>().is_some();
            if hover {
                ui.painter().rect_stroke(r.rect, 2.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let own_rows = |d: &DragAmTracks| d.from.as_ref().is_some_and(|(from, _)| *from == p.pid);
            if let Some(d) = crate::dropped_on::<DragAmTracks>(&r).filter(|d| !own_rows(d)) {
                let edit = Edit::Append {
                    playlist: p.pid.clone(),
                    tracks: d.pids.clone(),
                };
                actions.push(Action::AmEdit(edit));
            }
            if let Some(d) = crate::dropped_on::<DragTracks>(&r) {
                actions.push(Action::AmAddFiles(p.pid.clone(), d.0.clone()));
            }
        }
        r.context_menu(|ui| {
            theme::rb_menu_style(ui);
            if ui.button("Import to Collection").on_hover_text("Copy it into the collection's \"Apple Music\" folder; importing again updates it").clicked() {
                actions.push(Action::AmImport(p.pid.clone(), None));
                ui.close();
            }
            let analyze = egui::Button::new("Analyze (adds to Collection)");
            if ui.add_enabled(!c.busy, analyze).on_hover_text("Add its tracks to the collection and analyse them, to show their key and BPM here").clicked() {
                actions.push(Action::AmAnalyze(p.pid.clone()));
                ui.close();
            }
            for d in c.devices {
                let label = format!("Export to {}", crate::device::device_name(d));
                if ui.add_enabled(!c.busy, egui::Button::new(label)).clicked() {
                    actions.push(Action::AmImport(p.pid.clone(), Some(d.clone())));
                    ui.close();
                }
            }
        });
        if open == Some(true) {
            am_tree(ui, c, Some(&p.pid), depth + 1, actions);
        }
    }
}

/// The insertion line over a row while tracks are dragged onto it.
fn ui_line(r: &egui::Response, y: f32) {
    let stroke = egui::Stroke::new(2.0, theme::ACCENT);
    r.ctx.layer_painter(r.layer_id).line_segment([egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)], stroke);
}

#[cfg(test)]
mod tests {
    use super::reorder;

    fn v(s: &str) -> Vec<String> {
        s.chars().map(String::from).collect()
    }

    #[test]
    fn reorder_moves_tracks_before_the_target_row() {
        assert_eq!(reorder(&v("ABCDE"), &[3], 1), v("ADBCE"));
        assert_eq!(reorder(&v("ABCDE"), &[0], 3), v("BCADE"));
        assert_eq!(reorder(&v("ABCDE"), &[0, 2], 5), v("BDEAC"));
        assert_eq!(reorder(&v("ABCDE"), &[1, 3], 0), v("BDACE"));
    }

    #[test]
    fn reorder_keeps_duplicates_and_ignores_bad_positions() {
        assert_eq!(reorder(&v("ABA"), &[2], 0), v("AAB"));
        assert_eq!(reorder(&v("AB"), &[7], 0), v("AB"));
        assert_eq!(reorder(&v("AB"), &[0], 9), v("BA"));
    }
}

#[cfg(test)]
mod drop_tests {
    use super::DragAmTracks;
    use eframe::egui;
    use crate::{take_drop, DragDriveTrack, Dropped};

    #[test]
    fn music_tracks_dropped_on_a_deck_are_taken() {
        let ctx = egui::Context::default();
        let payload = DragAmTracks { pids: vec!["A".into(), "B".into()], from: None };
        egui::DragAndDrop::set_payload(&ctx, payload);
        assert!(matches!(take_drop(&ctx), Some(Dropped::Music(p)) if p == "A"));
        assert!(!crate::dragging_loadable(&ctx));
    }

    #[test]
    fn a_drive_track_dropped_on_a_deck_is_taken() {
        let ctx = egui::Context::default();
        let payload = DragDriveTrack { root: "/Volumes/USB".into(), index: 3 };
        egui::DragAndDrop::set_payload(&ctx, payload);
        assert!(matches!(take_drop(&ctx), Some(Dropped::Drive(d)) if d.index == 3));
    }
}

#[cfg(test)]
mod deck_drop_tests {
    use super::*;
    use egui::{pos2, Event, PointerButton, Rect};

    /// Press on each y down the list until a drag starts, carry it to `q` and let go there.
    fn drag_to(app: &mut App, q: egui::Pos2) {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        // The Performance panel over the list, as the window lays them out (without the
        // controllers, which would open real devices).
        let frame = |app: &mut App, events: Vec<Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1800.0, 1100.0))), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let h = app.perf_height(ui.available_width());
                egui::Panel::top("perf").resizable(false).exact_size(h).show(ui, |ui| app.perf_panel(ui));
                egui::CentralPanel::default().show(ui, |ui| match app.view.clone() {
                    View::AppleMusic(p) => app.apple_music_view(ui, p),
                    _ => app.browser(ui),
                });
            });
            output.textures_delta.clear();
            crate::dragging_loadable(&ctx)
        };
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, vec![]);
        frame(app, vec![]);
        for y in (480..1050).step_by(6) {
            let p = pos2(700.0, y as f32);
            frame(app, vec![Event::PointerMoved(p), button(p, true)]);
            let mut started = false;
            for dx in 1..=6 {
                started |= frame(app, vec![Event::PointerMoved(pos2(p.x + dx as f32 * 10.0, p.y))]);
            }
            if started {
                for k in 1..=10 {
                    let t = k as f32 / 10.0;
                    frame(app, vec![Event::PointerMoved(pos2(760.0 + (q.x - 760.0) * t, p.y + (q.y - p.y) * t))]);
                }
                frame(app, vec![button(q, false)]);
                frame(app, vec![]);
                return;
            }
            frame(app, vec![button(p, false)]);
        }
        panic!("no row started a drag");
    }

    /// A test app whose library saves into a temporary folder, not the working directory.
    fn app() -> App {
        let mut app = App::test_app();
        let root = tempfile::tempdir().unwrap().keep();
        app.lib = rekordcraft_core::library::Library::open(&root).unwrap();
        app
    }

    fn audio_file() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rc-deck-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("song.mp3");
        std::fs::write(&f, b"").unwrap();
        f
    }

    #[test]
    fn a_music_track_dragged_onto_a_performance_deck_loads_there() {
        let mut app = app();
        let f = audio_file();
        let mut am = AmLibrary::default();
        let t = rekordcraft_core::applemusic::AmTrack { pid: "A".into(), path: f, title: "Song".into(), available: true, ..Default::default() };
        am.tracks.insert("A".into(), t);
        am.all = vec!["A".into()];
        app.am.lib = Some(am);
        app.view = View::AppleMusic(None);
        // Deck 1's own panel at this window size.
        drag_to(&mut app, pos2(300.0, 350.0));
        assert!(app.perf.decks[0].track.is_some(), "deck 1 is empty; status: {}", app.status);
    }

    #[test]
    fn a_collection_track_dragged_onto_a_performance_deck_loads_there() {
        let mut app = app();
        let f = audio_file();
        let ids = app.lib.import_paths(&[f]);
        drag_to(&mut app, pos2(300.0, 350.0));
        assert_eq!(app.perf.decks[0].track, ids.first().copied(), "status: {}", app.status);
    }

    #[test]
    fn a_track_dragged_onto_a_waveform_lane_loads_that_deck() {
        let mut app = app();
        let f = audio_file();
        let ids = app.lib.import_paths(&[f]);
        // The enlarged waveforms over the decks: deck 1's lane, then deck 2's under it.
        drag_to(&mut app, pos2(900.0, 100.0));
        let loaded: Vec<_> = app.perf.decks.iter().map(|d| d.track).collect();
        assert_eq!(loaded[..2], [ids.first().copied(), None], "decks: {loaded:?}");
        drag_to(&mut app, pos2(900.0, 160.0));
        let loaded: Vec<_> = app.perf.decks.iter().map(|d| d.track).collect();
        assert_eq!(loaded[1], ids.first().copied(), "decks: {loaded:?}");
    }
}

#[cfg(test)]
mod auto_analyze_tests {
    use super::*;
    use rekordcraft_core::applemusic::{AmPlaylist, AmTrack};

    /// An app with a Music playlist "P" of one track whose file exists ("A") and one whose
    /// file does not ("B"); its library saves into a temporary folder.
    fn app() -> (App, std::path::PathBuf) {
        let mut app = App::test_app();
        let root = tempfile::tempdir().unwrap().keep();
        app.lib = rekordcraft_core::library::Library::open(&root).unwrap();
        let file = root.join("song.mp3");
        std::fs::write(&file, b"").unwrap();
        let mut am = AmLibrary::default();
        am.tracks.insert("A".into(), AmTrack { pid: "A".into(), path: file.clone(), available: true, ..Default::default() });
        am.tracks.insert("B".into(), AmTrack { pid: "B".into(), path: root.join("gone.mp3"), available: false, ..Default::default() });
        am.all = vec!["A".into(), "B".into()];
        am.playlists.push(AmPlaylist { pid: "P".into(), parent: None, name: "P".into(), kind: AmKind::Playlist, tracks: vec!["A".into(), "B".into()], hidden: 0 });
        app.am.lib = Some(am);
        (app, file)
    }

    #[test]
    fn analyze_adds_the_playlists_tracks_with_a_file_even_with_auto_analysis_off() {
        let (mut app, file) = app();
        app.prefs.settings.auto_analyze = false;
        app.am_analyze("P");
        let canon = file.canonicalize().unwrap();
        assert_eq!(app.lib.tracks.len(), 1, "only the track whose file exists");
        assert!(app.lib.track_by_path(&canon).is_some());
    }
}

#[cfg(test)]
mod music_playlist_drop_tests {
    use super::*;
    use crate::{drop_at, DragTracks};
    use egui::pos2;
    use rekordcraft_core::applemusic::{AmPlaylist, AmTrack};

    /// A Music library with a plain playlist "P" of one track, "A".
    fn music() -> AmLibrary {
        let mut am = AmLibrary::default();
        am.tracks.insert("A".into(), AmTrack { pid: "A".into(), title: "Song".into(), available: true, ..Default::default() });
        am.playlists.push(AmPlaylist { pid: "P".into(), parent: None, name: "P".into(), kind: AmKind::Playlist, tracks: vec!["A".into()], hidden: 0 });
        am
    }

    fn from_music() -> DragAmTracks {
        DragAmTracks { pids: vec!["B".into()], from: None }
    }

    fn on_tree<T: std::any::Any + Send + Sync>(payload: T) -> Vec<Action> {
        let (am, editing) = (music(), HashSet::new());
        let c = TreeCtx { am: &am, view: &View::Collection, devices: &[], editing: &editing, busy: false };
        let mut actions = vec![];
        drop_at(payload, pos2(60.0, 15.0), |ui| am_tree(ui, &c, None, 0, &mut actions));
        actions
    }

    fn on_list<T: std::any::Any + Send + Sync>(payload: T) -> Vec<Row> {
        let (am, keys, sel) = (music(), HashMap::new(), BTreeSet::new());
        let (rows, node) = (["A".to_string()], Some("P".to_string()));
        let c = TableCtx { am: &am, keys: &keys, rows: &rows, sel: &sel, node: &node, editable: true, saving: false, devices: &[], load_to: &[], busy: false };
        let mut actions = vec![];
        drop_at(payload, pos2(100.0, 42.0), |ui| am_table(ui, &c, &mut actions));
        actions
    }

    #[test]
    fn music_and_collection_tracks_drop_on_a_music_playlist() {
        assert!(matches!(&on_tree(from_music())[..], [Action::AmEdit(Edit::Append { tracks, .. })] if tracks[0] == "B"), "Music tracks");
        assert!(matches!(&on_tree(DragTracks(vec![7]))[..], [Action::AmAddFiles(p, t)] if p == "P" && t[..] == [7]), "collection tracks");
    }

    #[test]
    fn music_and_collection_tracks_drop_in_an_open_music_list() {
        let dropped = |rows: Vec<Row>| rows.into_iter().filter(|r| matches!(r, Row::Drop(..) | Row::DropFiles(_))).collect::<Vec<_>>();
        assert!(matches!(&dropped(on_list(from_music()))[..], [Row::Drop(_, d)] if d.pids[0] == "B"), "Music tracks");
        assert!(matches!(&dropped(on_list(DragTracks(vec![7])))[..], [Row::DropFiles(t)] if t[..] == [7]), "collection tracks");
    }
}
