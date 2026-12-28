//! Apple Music: Music.app's playlists in the sidebar tree and the chosen node's tracks in the
//! list. Tracks go to the collection, playlists to the collection or a drive, and plain
//! Music playlists are edited in Music.app (add, remove, reorder).
//!
//! The iTunes section is the same over a library XML (rekordbox's manual, pp. 15-16, 45), without
//! the edits. Its ids say so ([`is_xml`]), so tracks and playlists sent anywhere find their library.

use eframe::egui::{self, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rekordcraft_core::applemusic::edit::Edit;
use rekordcraft_core::applemusic::xml::is_xml;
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
    /// iTunes: the file `lib` or `error` came from.
    file: Option<PathBuf>,
    /// iTunes: collection tracks that wait for the library to take its information.
    info: Vec<u32>,
}

/// The view of a node: All Tracks (None), a playlist or a folder of the one library or the other.
fn view(xml: bool, node: Option<String>) -> View {
    if xml { View::Itunes(node) } else { View::AppleMusic(node) }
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
    /// Get Info from iTunes.
    Info(Vec<String>),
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
    /// The library the ids of are `xml`'s or Music's.
    fn music(&self, xml: bool) -> &AmState {
        if xml { &self.itunes } else { &self.am }
    }

    fn music_mut(&mut self, xml: bool) -> &mut AmState {
        if xml { &mut self.itunes } else { &mut self.am }
    }

    /// The iTunes library file: the chosen one, or iTunes' own where it keeps it.
    pub(crate) fn itunes_file(&self) -> Option<PathBuf> {
        static OWN: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        let own = || {
            let dir = dirs::audio_dir().filter(|_| !cfg!(test))?.join("iTunes");
            ["iTunes Music Library.xml", "iTunes Library.xml"].iter().map(|n| dir.join(n)).find(|f| f.is_file())
        };
        self.prefs.settings.itunes_xml.clone().or_else(|| OWN.get_or_init(own).clone())
    }

    /// Read the iTunes library when it is not there yet, or another file was chosen.
    fn itunes_wanted(&mut self) {
        let file = self.itunes_file();
        if file.is_none() || self.itunes.file == file {
            return;
        }
        self.itunes = AmState { info: std::mem::take(&mut self.itunes.info), ..Default::default() };
        self.itunes_reload();
    }

    pub(crate) fn itunes_reload(&mut self) {
        let Some(file) = self.itunes_file() else { return };
        self.itunes.file = Some(file.clone());
        self.itunes.loading = true;
        self.jobs.itunes_read(file);
    }

    pub(crate) fn itunes_loaded(&mut self, file: PathBuf, r: Result<AmLibrary, String>) {
        // Another file was chosen meanwhile.
        if self.itunes.file.as_ref() != Some(&file) {
            return;
        }
        let info = std::mem::take(&mut self.itunes.info);
        let read = r.is_ok();
        self.music_loaded(true, r);
        if !info.is_empty() && read {
            self.itunes_info(&info);
        } else if let Some(e) = self.itunes.error.as_ref().filter(|_| !read) {
            self.status = format!("iTunes library: {e}");
        }
    }

    /// Get Info from iTunes: the information iTunes has, into tracks of the collection.
    pub(crate) fn itunes_info(&mut self, ids: &[u32]) {
        if self.protected() {
            return;
        }
        if self.itunes_file().is_none() {
            self.status = "Settings must be configured to display the iTunes library: Preferences › Advanced › Database".into();
            return;
        }
        self.itunes_wanted();
        let Some(am) = self.itunes.lib.as_ref().filter(|_| !self.itunes.loading) else {
            if self.itunes.loading {
                self.itunes.info = ids.to_vec();
            }
            return;
        };
        let n = self.lib.itunes_info(am, ids, self.prefs.settings.grouping_label);
        self.status = format!("Information of {n} track(s) taken from iTunes");
        if n < ids.len() {
            self.status.push_str(&format!(", {} not in its library", ids.len() - n));
        }
        if n > 0 {
            self.save();
        }
    }

    /// The sidebar body: Refresh, All Tracks and Music's playlist tree.
    pub(crate) fn apple_music_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.am.lib.is_none() && !self.am.loading && self.am.error.is_none() {
            self.am_reload();
        }
        self.music_section(ui, false, actions);
    }

    /// The same for the iTunes library.
    pub(crate) fn itunes_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        self.itunes_wanted();
        self.music_section(ui, true, actions);
    }

    fn music_section(&mut self, ui: &mut egui::Ui, xml: bool, actions: &mut Vec<Action>) {
        let m = self.music(xml);
        let r = tree_row_ex(ui, 0, None, "↻ Refresh", None, false, Sense::click()).on_hover_text(if xml { "Reload iTunes library" } else { "Read the Music library again" });
        if r.clicked() {
            actions.push(if xml { Action::ItunesRefresh } else { Action::AmRefresh });
        }
        if m.loading {
            empty_note(ui, if xml { "Loading iTunes Library…" } else { "Reading the Music library…" });
        }
        if let Some(e) = &m.error {
            empty_note(ui, e);
        }
        let Some(am) = &m.lib else { return };
        let all = view(xml, None);
        let r = tree_row_ex(ui, 0, None, if xml { "♪ All Audio" } else { "♪ All Tracks" }, Some(am.all.len()), self.view == all, Sense::click());
        if r.clicked() {
            actions.push(Action::Select(all));
        }
        let ctx = TreeCtx {
            am,
            view: &self.view,
            devices: &self.devices,
            editing: &m.editing,
            busy: self.jobs.busy(),
        };
        am_tree(ui, &ctx, None, 0, actions);
    }

    /// "Analyze" on a playlist or folder: its tracks with a file join the collection, and
    /// those not analysed yet are analysed (whatever the auto analysis setting says).
    pub(crate) fn am_analyze(&mut self, pid: &str) {
        let Some(am) = &self.music(is_xml(pid)).lib else { return };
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
        self.music_view(ui, false, node);
    }

    pub(crate) fn itunes_view(&mut self, ui: &mut egui::Ui, node: Option<String>) {
        self.itunes_wanted();
        self.music_view(ui, true, node);
    }

    fn music_view(&mut self, ui: &mut egui::Ui, xml: bool, node: Option<String>) {
        let m = self.music(xml);
        let Some(am) = &m.lib else {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                let wait = if xml { "Loading iTunes Library…" } else { "Reading the Music library…" };
                let text = m.error.clone().unwrap_or_else(|| wait.into());
                ui.label(RichText::new(text).color(theme::DIM));
            });
            return;
        };
        let rows = am.node_tracks(node.as_deref());
        let playlist = node.as_deref().and_then(|p| am.playlist(p));
        let editable = playlist.is_some_and(|p| p.editable());
        let title = playlist.map(|p| p.name.clone()).unwrap_or_else(|| if xml { "All Audio" } else { "All Tracks" }.into());
        let saving = node.as_ref().is_some_and(|p| m.editing.contains(p));
        let missing = rows.iter().filter(|p| am.tracks.get(*p).is_some_and(|t| !t.available)).count();
        let mut actions: Vec<Row> = Vec::new();

        let head = Head {
            xml,
            title,
            count: rows.len(),
            saving,
            selected: m.selection.len(),
            missing,
            skipped: if node.is_none() { am.skipped } else { 0 },
            locked: !xml && !editable && playlist.is_some(),
        };
        am_header(ui, &head);

        // Music has no key: show the one our analysis found for files already in the collection,
        // and its BPM.
        // shortcut: rebuilt each frame over the whole collection, cache it if big libraries lag.
        let known: HashMap<&Path, (String, f32)> = self.lib.tracks.iter().map(|t| (t.path.as_path(), (if t.key.is_empty() { String::new() } else { self.key_display(&t.key) }, t.bpm))).collect();
        let load_to = self.load_targets();
        let table = TableCtx {
            am,
            xml,
            known: &known,
            rows: &rows,
            sel: &m.selection,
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
            if delete && editable && !saving && !self.music(xml).selection.is_empty() {
                actions.push(Row::Remove);
            }
        }
        let pid = node.unwrap_or_default();
        for a in actions {
            self.am_row_action(xml, &pid, &rows, a);
        }
    }

    fn am_row_action(&mut self, xml: bool, playlist: &str, rows: &[String], a: Row) {
        match a {
            Row::Click(k, cmd, shift) => {
                let m = self.music_mut(xml);
                let s = &mut m.selection;
                match (shift, m.anchor) {
                    (true, Some(a)) => {
                        s.clear();
                        s.extend(a.min(k)..=a.max(k));
                    }
                    _ if cmd => {
                        if !s.remove(&k) {
                            s.insert(k);
                        }
                        m.anchor = Some(k);
                    }
                    _ => {
                        s.clear();
                        s.insert(k);
                        m.anchor = Some(k);
                    }
                }
            }
            Row::SelectAll => self.music_mut(xml).selection = (0..rows.len()).collect(),
            Row::Reveal(p) => crate::platform::reveal(&p),
            // As from the tree: Library Protection is looked at there.
            Row::To(pids, target) => self.sidebar_action(&self.ctx.clone(), Action::AmTo(pids, target)),
            Row::Info(pids) => {
                let Some(am) = &self.itunes.lib else { return };
                let files = pids.iter().filter_map(|p| am.tracks.get(p)).filter(|t| t.available);
                let ids: Vec<u32> = files.filter_map(|t| self.lib.track_by_path(&t.path.canonicalize().unwrap_or_else(|_| t.path.clone()))).collect();
                self.itunes_info(&ids);
            }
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
        self.music_loaded(false, r);
    }

    fn music_loaded(&mut self, xml: bool, r: Result<AmLibrary, String>) {
        let m = self.music_mut(xml);
        m.loading = false;
        match r {
            Ok(lib) => {
                m.lib = Some(lib);
                m.error = None;
            }
            Err(e) => m.error = Some(e),
        }
        m.selection.clear();
        if let View::AppleMusic(Some(p)) | View::Itunes(Some(p)) = &self.view {
            let gone = is_xml(p) == xml && self.music(xml).lib.as_ref().is_some_and(|am| am.playlist(p).is_none());
            if gone {
                self.set_view(view(xml, None));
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
        let from = if pids.first().is_some_and(|p| is_xml(p)) { &self.itunes } else { &self.am };
        let am = from.lib.as_ref()?;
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

    /// Import a playlist or folder of Music or iTunes under the collection's folder for them, and
    /// export it to a drive when one is given.
    pub(crate) fn am_import(&mut self, pid: &str, device: Option<PathBuf>) {
        let from = if is_xml(pid) { &self.itunes } else { &self.am };
        let Some(am) = &from.lib else { return };
        let r = self.lib.import_apple_music(am, pid, self.prefs.settings.grouping_label);
        self.am_imported(rekordcraft_core::applemusic::import_folder(pid), r, device);
    }

    /// One dropped on Playlists or a folder (0: the top) becomes a new playlist there.
    pub(crate) fn am_drop(&mut self, pid: &str, folder: u32) {
        let from = if is_xml(pid) { &self.itunes } else { &self.am };
        let Some(am) = &from.lib else { return };
        let r = self.lib.import_apple_music_to(am, pid, folder, self.prefs.settings.grouping_label);
        self.am_imported("Playlists", r, None);
    }

    fn am_imported(&mut self, into: &str, r: AmImport, device: Option<PathBuf>) {
        let mut msg = format!("Imported into \"{into}\": {} track(s), {} new", r.ids.len(), r.added.len());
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
    xml: bool,
    am: &'a AmLibrary,
    /// The collection's tracks by file: the key in the chosen notation, and the BPM.
    known: &'a HashMap<&'a Path, (String, f32)>,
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
        .id_salt(if c.xml { "itunes-tracks" } else { "apple-music-tracks" })
        .striped(true)
        .resizable(true)
        .sense(Sense::click_and_drag())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(36.0))
        .column(Column::exact(16.0))
        .column(Column::initial(260.0).clip(true))
        .column(Column::initial(170.0).clip(true))
        .column(Column::initial(150.0).clip(true))
        .column(Column::initial(100.0).clip(true))
        .column(Column::initial(60.0))
        .column(Column::initial(50.0))
        .column(Column::initial(50.0))
        .column(Column::remainder().clip(true))
        .header(20.0, |mut h| {
            for n in ["#", "", "Track Title", "Artist", "Album", "Genre", "BPM", "Time", "Key", "Location"] {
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
                let known = c.known.get(t.path.as_path());
                row.col(|ui| {
                    ui.label(RichText::new((k + 1).to_string()).color(color));
                });
                row.col(|ui| {
                    if known.is_some() {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.0, theme::ACCENT);
                        resp.on_hover_text("In the collection");
                    }
                });
                let cells = [
                    t.title.clone(),
                    t.artist.clone(),
                    t.album.clone(),
                    t.genre.clone(),
                    format_bpm(known.map(|k| k.1).filter(|b| *b > 0.0).unwrap_or(t.bpm)),
                    format_time(t.duration_s),
                    known.map(|k| k.0.clone()).unwrap_or_default(),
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
                    info: c.xml && picked.iter().any(|i| c.am.tracks.get(&c.rows[*i]).is_some_and(|t| c.known.contains_key(t.path.as_path()))),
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
    xml: bool,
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
        ui.label(RichText::new(format!("{}  ›  {}  ({} tracks)", if h.xml { "iTunes" } else { "Apple Music" }, h.title, h.count)).size(14.5).color(theme::TEXT));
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
        notes.push(format!("{} file(s) not found (grey): connect their drive or relink them in {}", h.missing, if h.xml { "iTunes, then refresh" } else { "Music" }));
    }
    if h.skipped > 0 {
        let what = if h.xml { "without an audio file here (cloud, protected, video)" } else { "without a file on this Mac (streaming, cloud, DRM)" };
        notes.push(format!("{} item(s) {what} are not listed", h.skipped));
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
    if m.info && ui.button("Get Info from iTunes").on_hover_text("Put the information iTunes has into the collection's track; what was changed here is replaced").clicked() {
        actions.push(Row::Info(m.pids.clone()));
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
    /// Get Info from iTunes: one of the tracks is in the collection.
    info: bool,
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
        let here = view(is_xml(&p.pid), Some(p.pid.clone()));
        let selected = *c.view == here;
        let count = (!folder).then_some(p.tracks.len());
        let r = tree_row_ex(ui, depth, open, &format!("{icon} {}", p.name), count, selected, Sense::click_and_drag());
        if r.clicked() {
            if let Some(o) = open {
                ui.ctx().data_mut(|x| x.insert_persisted(open_key, !o));
            }
            actions.push(Action::Select(here));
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
            let label = match (is_xml(&p.pid), folder) {
                (false, _) => "Import to Collection",
                (true, false) => "Import Playlist",
                (true, true) => "Import Folder",
            };
            let hint = format!("Copy it into the collection's \"{}\" folder; importing again updates it", rekordcraft_core::applemusic::import_folder(&p.pid));
            if ui.button(label).on_hover_text(hint).clicked() {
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
        let c = TableCtx { xml: false, am: &am, known: &keys, rows: &rows, sel: &sel, node: &node, editable: true, saving: false, devices: &[], load_to: &[], busy: false };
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

#[cfg(test)]
mod itunes_tests {
    use super::*;
    use crate::sidebar::Section;

    const LIBRARY: &str = r#"<plist version="1.0"><dict><key>Tracks</key><dict>
        <key>1</key><dict><key>Track ID</key><integer>1</integer><key>Name</key><string>Salt</string><key>Grouping</key><string>Peak</string><key>Persistent ID</key><string>A</string><key>Location</key><string>file://FILE</string></dict>
        </dict><key>Playlists</key><array>
        <dict><key>Name</key><string>Friday</string><key>Playlist Persistent ID</key><string>P</string><key>Playlist Items</key><array><dict><key>Track ID</key><integer>1</integer></dict></array></dict>
        </array></dict></plist>"#;

    /// An app with an iTunes library of one track in one playlist, everything in `dir`.
    fn app(dir: &Path) -> App {
        let mut app = App::test_app();
        app.lib = rekordcraft_core::library::Library::open(&dir.join("lib")).unwrap();
        app.prefs.settings.auto_analyze = false;
        let song = dir.join("song.mp3");
        std::fs::write(&song, b"").unwrap();
        let xml = dir.join("Library.xml");
        std::fs::write(&xml, LIBRARY.replace("FILE", &song.display().to_string())).unwrap();
        app.prefs.settings.itunes_xml = Some(xml);
        app
    }

    fn wait(app: &mut App) {
        for _ in 0..500 {
            app.handle_messages();
            if !app.itunes.loading {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the library was not read");
    }

    fn texts(app: &mut App, mut draw: impl FnMut(&mut App, &mut egui::Ui)) -> Vec<String> {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut out = vec![];
        for _ in 0..2 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 500.0))), ..Default::default() };
            let mut o = ctx.run_ui(input, |ui| draw(app, ui));
            o.textures_delta.clear();
            out = o.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_string()) } else { None }).collect();
        }
        out
    }

    #[test]
    fn the_section_is_there_with_a_library_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        assert!(!app.hidden_sections().contains(&Section::Itunes));
        let file = app.prefs.settings.itunes_xml.take();
        assert!(app.hidden_sections().contains(&Section::Itunes));
        app.prefs.settings.itunes_xml = file;

        let _ = texts(&mut app, |a, ui| a.itunes_section(ui, &mut vec![]));
        wait(&mut app);
        let tree = texts(&mut app, |a, ui| a.itunes_section(ui, &mut vec![]));
        assert!(tree.iter().any(|t| t.contains("All Audio")) && tree.iter().any(|t| t.contains("Friday")), "{tree:?}");
        let list = texts(&mut app, |a, ui| a.itunes_view(ui, Some("xml:P".into())));
        assert!(list.iter().any(|t| t.starts_with("iTunes  ›  Friday")) && list.iter().any(|t| t == "Salt"), "{list:?}");

        // A file that is no library says so and is not read over and over.
        let bad = dir.path().join("bad.xml");
        std::fs::write(&bad, "<DJ_PLAYLISTS/>").unwrap();
        app.prefs.settings.itunes_xml = Some(bad);
        let _ = texts(&mut app, |a, ui| a.itunes_section(ui, &mut vec![]));
        wait(&mut app);
        assert!(app.itunes.error.is_some() && app.itunes.lib.is_none());
        let _ = texts(&mut app, |a, ui| a.itunes_section(ui, &mut vec![]));
        assert!(!app.itunes.loading);
    }

    #[test]
    fn playlists_and_information_come_into_the_collection() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.itunes_wanted();
        wait(&mut app);
        let ctx = egui::Context::default();
        // Library Protection holds for the tree and for the list.
        app.prefs.settings.library_protection = true;
        app.sidebar_action(&ctx, Action::AmDrop("xml:P".into(), 0));
        app.am_row_action(true, "xml:P", &[], Row::To(vec!["xml:A".into()], AmTarget::Collection));
        assert!(app.lib.tracks.is_empty() && app.lib.playlists.is_empty());
        app.prefs.settings.library_protection = false;

        app.sidebar_action(&ctx, Action::AmDrop("xml:P".into(), 0));
        assert_eq!(app.lib.playlists.iter().map(|p| (p.name.as_str(), p.parent, p.track_ids.len())).collect::<Vec<_>>(), [("Friday", 0, 1)]);
        let id = app.lib.tracks[0].id;
        assert_eq!((app.lib.tracks[0].title.as_str(), app.lib.tracks[0].label.as_str()), ("Salt", ""));

        app.lib.track_mut(id).unwrap().title = "Mine".into();
        app.prefs.settings.grouping_label = true;
        app.am_row_action(true, "xml:P", &[], Row::Info(vec!["xml:A".into()]));
        assert_eq!((app.lib.tracks[0].title.as_str(), app.lib.tracks[0].label.as_str()), ("Salt", "Peak"));

        // From the menu, before the library was ever opened.
        app.itunes = AmState::default();
        app.lib.track_mut(id).unwrap().title = "Mine".into();
        app.itunes_info(&[id]);
        assert_eq!(app.lib.tracks[0].title, "Mine");
        wait(&mut app);
        assert_eq!(app.lib.tracks[0].title, "Salt", "{}", app.status);
    }
}
