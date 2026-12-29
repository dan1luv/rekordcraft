//! Left tree: Collection, the playlist/folder tree and connected devices.

use chrono::{Datelike, NaiveDate};
use crate::shortcuts::{self, Target};
use eframe::egui::{self, RichText, Sense};
use rekordcraft_core::export::ExportRequest;
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::controllers::TreeItem;
use crate::playlist_files::Format;
use crate::bank_ui::{BankTree, DragBank};
use crate::{theme, App, Category, Confirm, DevNode, DragFolder, DragNode, DragTracks, View};

struct Node {
    id: u32,
    depth: usize,
    name: String,
    is_folder: bool,
    /// An intelligent playlist: its tracks come from its conditions.
    smart: bool,
    count: usize,
    open: bool,
}

/// A list that can have a picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum ListId {
    Playlist(u32),
    Bank(u32),
}

pub(crate) enum Action {
    /// Choose a picture for a playlist or bank list.
    PickArtwork(ListId),
    DeleteArtwork(ListId),
    Select(View),
    Toggle(u32),
    NewNode { parent: u32, folder: bool },
    /// A new intelligent playlist under a folder (0 = root), with its conditions open.
    NewSmart(u32),
    EditSmart(u32),
    /// The playlist's tracks become the Automix playlist.
    Automix(u32),
    StartRename(u32),
    CommitRename,
    CancelRename,
    Delete(u32),
    Export(u32),
    ExportFile(u32, Format),
    /// Put a folder's playlists (0 = root) in order of name (asks first).
    SortItems(u32),
    /// A playlist of the tracks in a folder on disk.
    FolderToPlaylist(PathBuf),
    AddTracks(u32, Vec<u32>),
    Move(u32, u32),
    /// Into the first empty place of the tree's shortcuts.
    AddShortcut(Target),
    Eject(PathBuf),
    /// Show a node of a drive's tree.
    DeviceNode(PathBuf, DevNode),
    /// Export tracks, or a playlist (or folder), to a drive.
    ExportTo(PathBuf, Vec<u32>, Option<u32>),
    ReloadDevice(PathBuf),
    ImportDevicePlaylist(PathBuf, usize),
    /// A folder of a drive's playlists; the empty path is all of them.
    ImportDeviceFolder(PathBuf, Vec<String>),
    ImportDeviceHistory(PathBuf, Vec<usize>),
    RemoveDevicePlaylist(PathBuf, Vec<String>, String),
    HistoryToPlaylist(u32),
    DeleteHistory(u32),
    /// Something in the Hot Cue Bank Lists' tree.
    Bank(BankTree),
    Related(crate::related::RelatedTree),
    ExportBankTo(PathBuf, u32),
    ExportCollection(PathBuf),
    /// Read a drive back and compare it with what was exported.
    CheckDevice(PathBuf),
    /// Bring the drive's playlists up to date with the collection (asks first).
    SyncDevice(PathBuf),
    /// Take over what the players changed on a drive.
    UpdateCollection(PathBuf),
    /// Read the Music library again.
    AmRefresh,
    ItunesRefresh,
    /// Change a Music playlist in Music.app.
    AmEdit(rekordcraft_core::applemusic::edit::Edit),
    /// Collection tracks dropped on a Music playlist (its persistent ID).
    AmAddFiles(String, Vec<u32>),
    /// Import a Music playlist or folder into the collection, and export it to a drive.
    AmImport(String, Option<PathBuf>),
    AmAnalyze(String),
    /// One dropped on Playlists or a folder: a new playlist there.
    AmDrop(String, u32),
    /// Music tracks into the collection, then to a playlist or a drive.
    AmTo(Vec<String>, crate::applemusic::AmTarget),
}

impl Action {
    /// Brings tracks or playlists into the collection.
    fn imports(&self) -> bool {
        use crate::applemusic::AmTarget;
        match self {
            // A Music track loaded onto a deck is played, as in rekordbox.
            Action::AmTo(_, target) => !matches!(target, AmTarget::Deck(_)),
            Action::FolderToPlaylist(_) | Action::AmImport(..) | Action::AmDrop(..) | Action::ImportDevicePlaylist(..) | Action::ImportDeviceFolder(..) | Action::ImportDeviceHistory(..) => true,
            _ => false,
        }
    }

    /// Changes or deletes what the tree holds.
    fn edits(&self) -> bool {
        match self {
            Action::Bank(b) => !matches!(b, BankTree::CancelRename),
            Action::Related(r) => matches!(r, crate::related::RelatedTree::ToPlaylist(_)),
            Action::PickArtwork(_)
            | Action::DeleteArtwork(_)
            | Action::NewNode { .. }
            | Action::NewSmart(_)
            | Action::EditSmart(_)
            | Action::StartRename(_)
            | Action::CommitRename
            | Action::Delete(_)
            | Action::SortItems(_)
            | Action::AddTracks(..)
            | Action::Move(..)
            | Action::RemoveDevicePlaylist(..)
            | Action::HistoryToPlaylist(_)
            | Action::DeleteHistory(_)
            | Action::UpdateCollection(_) => true,
            _ => false,
        }
    }
}

/// Width of the strip of section buttons on the left.
const STRIP_W: f32 = 31.0;
/// The toolbar row along the top of the sidebar.
const TOOLBAR_H: f32 = 22.0;
/// Distance between the section buttons.
const STRIP_PITCH: f32 = 20.75;
/// A section's title row ("Collection").
const TITLE_H: f32 = 17.0;
const PANEL_BG: egui::Color32 = egui::Color32::from_gray(0x1e);
const TITLE_BG: egui::Color32 = PANEL_BG;

/// The sections of the sidebar. Streaming and the two cloud sections
/// are rekordbox features rekordcraft lacks: they stay in the enum only so that
/// prefs saved by 0.8.x (which name them) still load, and are never shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Section {
    Collection,
    #[default]
    Playlists,
    Related,
    Suggestion,
    AppleMusic,
    Itunes,
    Streaming,
    RekordboxXml,
    Explorer,
    Devices,
    CloudLibrary,
    CloudSync,
    Histories,
    Recordings,
    Sampler,
}

impl Section {
    /// The strip, top to bottom, as in rekordbox. Apple Music (Music.app) is macOS only.
    #[cfg(target_os = "macos")]
    pub(crate) const ALL: [Section; 12] = [
        Section::Collection,
        Section::Playlists,
        Section::Related,
        Section::Suggestion,
        Section::Itunes,
        Section::AppleMusic,
        Section::RekordboxXml,
        Section::Explorer,
        Section::Devices,
        Section::Histories,
        Section::Recordings,
        Section::Sampler,
    ];
    #[cfg(not(target_os = "macos"))]
    pub(crate) const ALL: [Section; 11] = [
        Section::Collection,
        Section::Playlists,
        Section::Related,
        Section::Suggestion,
        Section::Itunes,
        Section::RekordboxXml,
        Section::Explorer,
        Section::Devices,
        Section::Histories,
        Section::Recordings,
        Section::Sampler,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Section::Collection => "Collection",
            Section::Playlists => "Playlists",
            Section::Related => "Related Tracks",
            Section::Suggestion => "Track Suggestion",
            Section::AppleMusic => "Apple Music",
            Section::Itunes => "iTunes",
            Section::RekordboxXml => "rekordbox xml",
            Section::Explorer => "Explorer",
            Section::Devices => "Devices",
            Section::Histories => "Histories",
            Section::Recordings => "Recordings",
            Section::Sampler => "Sampler",
            Section::Streaming | Section::CloudLibrary | Section::CloudSync => "",
        }
    }

    /// The strip button's tooltip, in rekordbox's words.
    fn tooltip(self) -> &'static str {
        match self {
            Section::Collection => "Display Collection",
            Section::Playlists => "Display Playlists",
            Section::Related => "Display Related Track List",
            Section::Suggestion => "Display Track Suggestion",
            Section::AppleMusic => "Display Apple Music",
            Section::Itunes => "Display iTunes",
            Section::RekordboxXml => "Display rekordbox xml",
            Section::Explorer => "Display Explorer",
            Section::Devices => "Display Devices",
            Section::Histories => "Display Histories",
            Section::Recordings => "Display Recordings",
            Section::Sampler => "Display Sampler",
            Section::Streaming | Section::CloudLibrary | Section::CloudSync => "",
        }
    }
}

/// The section the sidebar shows: the saved one, or Playlists when it is hidden or one of the
/// sections rekordcraft no longer shows.
/// Keys the open state of a drive's tree rows is kept under (by the sidebar and the
/// controller's cursor alike).
pub(crate) fn dev_open_id(d: &std::path::Path) -> egui::Id {
    egui::Id::unique(("dev-open", d))
}
pub(crate) fn dev_playlists_id(d: &std::path::Path) -> egui::Id {
    egui::Id::unique(("dev-pl-open", d))
}
pub(crate) fn dev_histories_id(d: &std::path::Path) -> egui::Id {
    egui::Id::unique(("dev-hist-open", d))
}
pub(crate) fn dev_banks_id(d: &std::path::Path) -> egui::Id {
    egui::Id::unique(("dev-bank-open", d))
}
pub(crate) fn dev_folder_id(d: &std::path::Path, path: &[String]) -> egui::Id {
    egui::Id::unique(("dev-folder", d, path))
}

/// Which lists of a drive a tree of folders shows.
#[derive(Clone, Copy, PartialEq)]
enum DevLists {
    Playlists,
    Banks,
}

/// The lists: their folders, name and count.
type Lists<'a> = (DevLists, &'a [(Vec<String>, String, usize)]);

impl DevLists {
    fn node(self, i: usize) -> DevNode {
        match self {
            DevLists::Playlists => DevNode::Playlist(i),
            DevLists::Banks => DevNode::Bank(i),
        }
    }

    fn folder_id(self, d: &std::path::Path, path: &[String]) -> egui::Id {
        match self {
            DevLists::Playlists => dev_folder_id(d, path),
            DevLists::Banks => dev_folder_id(d, path).with("banks"),
        }
    }
}

/// One level of a drive's playlist folders as rows of the controller's tree: subfolders
/// first (and inside them when open), then its playlists, as `device_folder` draws them.
fn device_folder_items(ctx: &egui::Context, k: usize, d: &std::path::Path, (kind, playlists): Lists, prefix: &[String], out: &mut Vec<(TreeItem, bool)>) {
    let mut subs: Vec<&String> = Vec::new();
    for (f, _, _) in playlists {
        if f.len() > prefix.len() && f.starts_with(prefix) && !subs.contains(&&f[prefix.len()]) {
            subs.push(&f[prefix.len()]);
        }
    }
    for sub in subs {
        let mut path = prefix.to_vec();
        path.push(sub.clone());
        let key = kind.folder_id(d, &path);
        out.push((TreeItem::DevToggle(k, key), true));
        if ctx.data_mut(|x| *x.get_persisted_mut_or(key, true)) {
            device_folder_items(ctx, k, d, (kind, playlists), &path, out);
        }
    }
    for (i, (f, _, _)) in playlists.iter().enumerate() {
        if f.as_slice() == prefix {
            out.push((TreeItem::DevNode(k, kind.node(i)), false));
        }
    }
}

pub(crate) fn shown_section(saved: Section, hidden: &[Section]) -> Section {
    if Section::ALL.contains(&saved) && !hidden.contains(&saved) {
        saved
    } else {
        Section::Playlists
    }
}

/// A row of a section: an optional ▸/▾, the label grey when dimmed, blue when selected.
fn section_item(ui: &mut egui::Ui, open: Option<bool>, label: &str, selected: bool, dim: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 0.0, theme::ROW_SELECTED);
    } else if resp.hovered() {
        p.rect_filled(rect, 0.0, egui::Color32::from_gray(0x2a));
    }
    if let Some(open) = open {
        p.text(egui::pos2(rect.left() + 9.0, rect.center().y), egui::Align2::CENTER_CENTER, if open { "▼" } else { "▶" }, egui::FontId::proportional(7.0), egui::Color32::from_gray(0xc0));
    }
    let c = if dim && !selected { egui::Color32::from_gray(0xa8) } else { egui::Color32::WHITE };
    p.text(egui::pos2(rect.left() + 19.0, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.3), c);
    resp
}

pub(crate) fn empty_note(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(text).color(theme::DIM).size(12.0));
    });
}


/// The icon of a section button, drawn in the 19 pt box centred on `c`.
fn draw_section_icon(p: &egui::Painter, c: egui::Pos2, s: Section, col: egui::Color32) {
    let st = egui::Stroke::new(1.3, col);
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(c + egui::vec2(x0, y0), c + egui::vec2(x1, y1));
    match s {
        Section::Collection => {
            // A bookmark.
            p.add(egui::Shape::convex_polygon(vec![c + egui::vec2(-4.5, -6.0), c + egui::vec2(4.5, -6.0), c + egui::vec2(4.5, 6.5), c + egui::vec2(0.0, 2.5), c + egui::vec2(-4.5, 6.5)], col, egui::Stroke::NONE));
        }
        Section::Playlists => {
            // A table: frame, header line and rows.
            p.rect_stroke(r(-6.0, -6.0, 6.0, 6.0), 0.0, st, egui::StrokeKind::Inside);
            for y in [-2.0f32, 1.0, 4.0] {
                p.line_segment([c + egui::vec2(-4.0, y), c + egui::vec2(-2.5, y)], st);
                p.line_segment([c + egui::vec2(-1.0, y), c + egui::vec2(4.0, y)], st);
            }
        }
        Section::Related => {
            // Two dots joined by a line.
            p.line_segment([c + egui::vec2(-4.0, 4.0), c + egui::vec2(4.0, -4.0)], egui::Stroke::new(1.8, col));
            p.circle_filled(c + egui::vec2(-4.0, 4.0), 2.6, col);
            p.circle_filled(c + egui::vec2(4.0, -4.0), 2.6, col);
        }
        Section::RekordboxXml => {
            // ‹ › inside a square.
            p.rect_stroke(r(-6.0, -6.0, 6.0, 6.0), 1.0, st, egui::StrokeKind::Inside);
            p.line_segment([c + egui::vec2(-1.0, -3.0), c + egui::vec2(-3.5, 0.0)], st);
            p.line_segment([c + egui::vec2(-3.5, 0.0), c + egui::vec2(-1.0, 3.0)], st);
            p.line_segment([c + egui::vec2(1.0, -3.0), c + egui::vec2(3.5, 0.0)], st);
            p.line_segment([c + egui::vec2(3.5, 0.0), c + egui::vec2(1.0, 3.0)], st);
        }
        Section::Explorer => {
            // A laptop.
            p.rect_stroke(r(-5.5, -5.0, 5.5, 2.5), 0.5, st, egui::StrokeKind::Inside);
            p.line_segment([c + egui::vec2(-7.0, 5.0), c + egui::vec2(7.0, 5.0)], egui::Stroke::new(1.6, col));
        }
        Section::Devices => {
            // A USB stick.
            p.rect_stroke(r(-4.0, -1.0, 4.0, 7.0), 0.5, st, egui::StrokeKind::Inside);
            p.rect_stroke(r(-2.5, -6.5, 2.5, -1.0), 0.0, st, egui::StrokeKind::Inside);
            p.rect_filled(r(-1.5, -5.0, -0.5, -3.5), 0.0, col);
            p.rect_filled(r(0.5, -5.0, 1.5, -3.5), 0.0, col);
        }
        Section::Histories => {
            // A clock with a turning arrow.
            let pts: Vec<egui::Pos2> = (0..=16).map(|i| {
                let t = -2.6 + 5.2 * i as f32 / 16.0 + std::f32::consts::FRAC_PI_2;
                c + egui::vec2(t.cos(), t.sin()) * 6.0
            }).collect();
            p.add(egui::Shape::line(pts, st));
            p.add(egui::Shape::convex_polygon(vec![c + egui::vec2(-7.5, -2.0), c + egui::vec2(-3.0, -2.5), c + egui::vec2(-6.0, 1.5)], col, egui::Stroke::NONE));
            p.line_segment([c, c + egui::vec2(0.0, -3.5)], st);
            p.line_segment([c, c + egui::vec2(2.5, 1.5)], st);
        }
        Section::Itunes => {
            // A disc's edge with a note in it.
            p.circle_stroke(c, 7.0, egui::Stroke::new(1.2, col));
            p.circle_filled(c + egui::vec2(-1.8, 2.8), 1.5, col);
            p.circle_filled(c + egui::vec2(2.4, 2.0), 1.5, col);
            p.line_segment([c + egui::vec2(-0.7, 2.8), c + egui::vec2(-0.7, -3.0)], egui::Stroke::new(1.0, col));
            p.line_segment([c + egui::vec2(3.5, 2.0), c + egui::vec2(3.5, -3.8)], egui::Stroke::new(1.0, col));
            p.line_segment([c + egui::vec2(-0.7, -3.0), c + egui::vec2(3.5, -3.8)], egui::Stroke::new(1.3, col));
        }
        Section::AppleMusic => {
            // A red tile with a note (Apple Music's icon, as rekordbox shows it).
            p.rect_filled(r(-7.5, -7.5, 7.5, 7.5), 2.5, egui::Color32::from_rgb(0xf0, 0x40, 0x55));
            p.circle_filled(c + egui::vec2(-2.5, 3.5), 2.0, egui::Color32::WHITE);
            p.circle_filled(c + egui::vec2(3.0, 2.5), 2.0, egui::Color32::WHITE);
            p.line_segment([c + egui::vec2(-0.8, 3.5), c + egui::vec2(-0.8, -4.5)], egui::Stroke::new(1.3, egui::Color32::WHITE));
            p.line_segment([c + egui::vec2(4.7, 2.5), c + egui::vec2(4.7, -5.5)], egui::Stroke::new(1.3, egui::Color32::WHITE));
            p.line_segment([c + egui::vec2(-0.8, -4.5), c + egui::vec2(4.7, -5.5)], egui::Stroke::new(1.6, egui::Color32::WHITE));
        }
        Section::Recordings => {
            p.circle_stroke(c, 6.0, st);
            p.circle_filled(c, 3.0, col);
        }
        Section::Sampler => {
            // Four pads.
            for (x, y) in [(-6.0, -6.0), (0.8, -6.0), (-6.0, 0.8), (0.8, 0.8)] {
                p.rect_filled(r(x, y, x + 5.2, y + 5.2), 1.0, col);
            }
        }
        Section::Suggestion => {
            // An atom, as on the panel's button.
            for angle in [0.0, std::f32::consts::FRAC_PI_3, -std::f32::consts::FRAC_PI_3] {
                let points = (0..=32).map(|i| c + egui::emath::Rot2::from_angle(angle) * (egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 32.0) * egui::vec2(7.0, 2.5))).collect();
                p.add(egui::Shape::line(points, egui::Stroke::new(0.9, col)));
            }
            p.circle_filled(c, 1.0, col);
        }
        Section::Streaming | Section::CloudLibrary | Section::CloudSync => {}
    }
}

/// A full-width row of the Collection tree: indent, an optional ▸/▾ arrow, the label, and a
/// blue bar when selected (rekordbox's tree look).
fn tree_row(ui: &mut egui::Ui, depth: usize, open: Option<bool>, label: &str, selected: bool) -> egui::Response {
    tree_row_ex(ui, depth, open, label, None, selected, Sense::click())
}

/// A tree row with an optional track count, right-aligned in its own column as in rekordbox.
pub(crate) fn tree_row_ex(ui: &mut egui::Ui, depth: usize, open: Option<bool>, label: &str, count: Option<usize>, selected: bool, sense: Sense) -> egui::Response {
    let h = 19.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), sense);
    let p = ui.painter();
    // The background is a shape of its own, kept so the browse cursor can light the row the
    // same way (see `mark_cursor`).
    let bg = if selected {
        egui::Shape::rect_filled(rect, 0.0, theme::ROW_SELECTED)
    } else if resp.hovered() {
        egui::Shape::rect_filled(rect, 0.0, egui::Color32::from_gray(0x2a))
    } else {
        egui::Shape::Noop
    };
    let idx = p.add(bg);
    ui.ctx().data_mut(|d| d.insert_temp(resp.id.with("row-bg"), (idx, rect)));
    let p = ui.painter();
    let mut x = rect.left() + 12.0 + depth as f32 * 14.0;
    if let Some(open) = open {
        p.text(egui::pos2(x - 11.0, rect.center().y), egui::Align2::LEFT_CENTER, if open { "▼" } else { "▶" }, egui::FontId::proportional(8.5), theme::TEXT);
    }
    x += 2.0;
    let count_w = if count.is_some() { 44.0 } else { 0.0 };
    let clip = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - count_w, rect.bottom()));
    p.with_clip_rect(clip).text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.3), theme::TEXT);
    if let Some(n) = count {
        p.text(egui::pos2(rect.right() - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, n.to_string(), egui::FontId::proportional(14.3), theme::TEXT);
    }
    resp
}

/// A top-level folder row of the tree (Playlists, Histories, Explorer, Devices) that opens
/// and closes; its state is kept between runs.
pub(crate) fn section_open_id(key: &str) -> egui::Id {
    egui::Id::unique(("section-open", key))
}

pub(crate) fn section_row(ui: &mut egui::Ui, key: &str, label: &str) -> (bool, egui::Response) {
    let id = section_open_id(key);
    let open = ui.ctx().data_mut(|d| *d.get_persisted_mut_or(id, true));
    let r = tree_row_ex(ui, 0, Some(open), label, None, false, Sense::click());
    if r.clicked() {
        ui.ctx().data_mut(|d| d.insert_persisted(id, !open));
    }
    (open, r)
}

fn history_group_row(ui: &mut egui::Ui, key: impl egui::AsIdSalt, depth: usize, label: &str) -> bool {
    ui.push_id(key, |ui| {
        let id = ui.scope_id().with("open");
        let mut open = ui.ctx().data_mut(|d| *d.get_persisted_mut_or(id, true));
        let mut row = tree_row(ui, depth, Some(open), label, false);
        if row.clicked() {
            open = !open;
            ui.ctx().data_mut(|d| d.insert_persisted(id, open));
            row.mark_changed();
        }
        row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, ui.is_enabled(), label));
        ui.ctx().accesskit_node_builder(row.id, |node| node.set_expanded(open));
        open
    }).inner
}

/// A small drive: a rounded body with a light at the front.
fn draw_drive(p: &egui::Painter, c: egui::Pos2, col: egui::Color32) {
    let body = egui::Rect::from_center_size(c, egui::vec2(9.0, 12.0));
    p.rect_stroke(body, 1.5, egui::Stroke::new(1.2, col), egui::StrokeKind::Inside);
    p.rect_filled(egui::Rect::from_center_size(c + egui::vec2(0.0, -6.5), egui::vec2(5.0, 2.5)), 0.0, col);
    p.circle_filled(c + egui::vec2(0.0, 3.0), 1.2, col);
}

/// A yellow triangle with "!" on the drive's icon: players cannot read its file system.
fn draw_warning(p: &egui::Painter, c: egui::Pos2) {
    let at = |x: f32, y: f32| c + egui::vec2(x, y);
    p.add(egui::Shape::convex_polygon(vec![at(0.0, -5.5), at(6.0, 5.0), at(-6.0, 5.0)], egui::Color32::from_rgb(0xff, 0xc8, 0x1e), egui::Stroke::new(1.0, PANEL_BG)));
    p.line_segment([at(0.0, -2.0), at(0.0, 1.5)], egui::Stroke::new(1.3, egui::Color32::BLACK));
    p.circle_filled(at(0.0, 3.4), 0.8, egui::Color32::BLACK);
}

/// Tracks or a playlist dropped on a drive's row are exported there.
fn drop_export(ui: &egui::Ui, r: &egui::Response, d: &std::path::Path, actions: &mut Vec<Action>) {
    use crate::applemusic::{AmTarget, DragAmNode, DragAmTracks};
    if let Some(t) = crate::dropped_on::<DragAmTracks>(r) {
        actions.push(Action::AmTo(t.pids.clone(), AmTarget::Device(d.to_path_buf())));
    }
    if let Some(n) = crate::dropped_on::<DragAmNode>(r) {
        actions.push(Action::AmImport(n.0.clone(), Some(d.to_path_buf())));
    }
    let music = r.dnd_hover_payload::<DragAmTracks>().is_some() || r.dnd_hover_payload::<DragAmNode>().is_some();
    if music || r.dnd_hover_payload::<DragTracks>().is_some() || r.dnd_hover_payload::<DragNode>().is_some() || r.dnd_hover_payload::<DragBank>().is_some() {
        ui.painter().rect_stroke(r.rect, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
    }
    if let Some(t) = crate::dropped_on::<DragTracks>(r) {
        actions.push(Action::ExportTo(d.to_path_buf(), t.0.clone(), None));
    }
    if let Some(n) = crate::dropped_on::<DragNode>(r) {
        actions.push(Action::ExportTo(d.to_path_buf(), vec![], Some(n.0)));
    }
    if let Some(b) = crate::dropped_on::<DragBank>(r) {
        actions.push(Action::ExportBankTo(d.to_path_buf(), b.0));
    }
}

/// Set while the tree has yet to scroll to the row it shows in the list.
pub(crate) fn reveal_id() -> egui::Id {
    egui::Id::unique("tree-reveal")
}

/// Scroll to `r`, the row of what the list shows, after a shortcut opened it.
fn reveal(r: &egui::Response, selected: bool) {
    if selected && r.ctx.data_mut(|d| d.remove_temp::<bool>(reveal_id())).is_some() {
        r.scroll_to_me(None);
    }
}

pub(crate) fn open_id(id: u32) -> egui::Id {
    egui::Id::unique(("folder-open", id))
}

/// Paths and direct track counts shown in Explorer.
fn explorer_folders(folders: Vec<(PathBuf, usize)>) -> Vec<(PathBuf, usize)> {
    let mut tree = std::collections::BTreeMap::new();
    for (dir, count) in folders {
        for parent in dir.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty()) {
            tree.entry(parent.to_path_buf()).or_insert(0);
        }
        tree.insert(dir, count);
    }
    tree.into_iter().collect()
}

/// Set in egui's memory: the playlist search field is to take the keyboard.
const SEARCH_PLAYLISTS: &str = "tree-query-focus";

impl App {
    /// Open the playlist search and type into it, unless Preferences hides it.
    pub(crate) fn search_playlists(&mut self) {
        if self.prefs.settings.playlist_search {
            self.prefs.tree_search = true;
            self.ctx.data_mut(|d| d.insert_temp(egui::Id::unique(SEARCH_PLAYLISTS), true));
        }
    }

    /// Values under a Collection browsing node, with their track counts, sorted (newest first
    /// for dates).
    fn category_values(&self, cat: Category) -> Vec<(String, usize)> {
        let mut m: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for t in self.lib.collection() {
            *m.entry(cat.value(t)).or_default() += 1;
        }
        let mut v: Vec<(String, usize)> = m.into_iter().collect();
        if cat == Category::DateAdded {
            v.reverse();
        } else {
            v.sort_by_key(|a| (a.0.is_empty(), a.0.to_lowercase()));
        }
        v
    }

    fn flatten(&self, ctx: &egui::Context, parent: u32, depth: usize, out: &mut Vec<Node>) {
        // In list order, as rekordbox shows its tree (its `Seq`): folders and playlists mixed.
        let mut kids = self.lib.children(parent);
        // The CUE Analysis Playlist is first, or hidden.
        if let Some(i) = self.lib.cue_playlist().and_then(|id| kids.iter().position(|p| p.id == id)) {
            let p = kids.remove(i);
            if self.cue_playlist().is_some() {
                kids.insert(0, p);
            }
        }
        for p in kids {
            let open = ctx.data_mut(|d| *d.get_persisted_mut_or(open_id(p.id), true));
            let count = if p.is_folder { self.lib.children(p.id).len() } else { p.track_ids.len() };
            out.push(Node { id: p.id, depth, name: p.name.clone(), is_folder: p.is_folder, smart: p.smart.is_some(), count, open });
            if p.is_folder && open {
                self.flatten(ctx, p.id, depth + 1, out);
            }
        }
    }

    /// The rows of the shown section's tree that the controller's cursor walks, in the order
    /// shown, each with whether it opens and closes (a folder) rather than opening in the list.
    pub(crate) fn tree_items(&self, ctx: &egui::Context) -> Vec<(TreeItem, bool)> {
        let mut out = Vec::new();
        if shown_section(self.prefs.sidebar_section, &self.hidden_sections()) == Section::Devices {
            self.device_tree_items(ctx, &mut out);
            return out;
        }
        if self.prefs.column_view {
            return out;
        }
        if self.prefs.settings.all_tracks_in_playlists {
            out.push((TreeItem::All, false));
        }
        out.push((TreeItem::Playlists, true));
        if ctx.data_mut(|d| *d.get_persisted_mut_or(section_open_id("playlists"), true)) {
            let mut nodes = Vec::new();
            self.flatten(ctx, 0, 0, &mut nodes);
            out.extend(nodes.iter().map(|n| (TreeItem::Node(n.id), n.is_folder)));
        }
        out
    }

    /// The Devices tree's rows as [`Self::devices_section`] draws them.
    fn device_tree_items(&self, ctx: &egui::Context, out: &mut Vec<(TreeItem, bool)>) {
        let open = |key: egui::Id, default: bool| ctx.data_mut(|x| *x.get_persisted_mut_or(key, default));
        for (k, d) in self.devices.iter().enumerate() {
            out.push((TreeItem::DevToggle(k, dev_open_id(d)), true));
            if !open(dev_open_id(d), true) {
                continue;
            }
            let dev = self.devices_cache.get(d);
            let playlists: Vec<(Vec<String>, String, usize)> =
                dev.map(|c| c.manifest.playlists.iter().map(|p| (p.folder.clone(), p.name.clone(), 0)).collect()).unwrap_or_default();
            let history = dev.map_or(0, |c| c.history.len());
            let banks: Vec<(Vec<String>, String, usize)> =
                dev.map(|c| c.manifest.hot_cue_banks.iter().map(|b| (b.folder.clone(), b.name.clone(), 0)).collect()).unwrap_or_default();
            out.push((TreeItem::DevNode(k, DevNode::All), false));
            out.push((TreeItem::DevToggle(k, dev_playlists_id(d)), true));
            if open(dev_playlists_id(d), true) {
                device_folder_items(ctx, k, d, (DevLists::Playlists, &playlists), &[], out);
            }
            out.push((TreeItem::DevToggle(k, dev_histories_id(d)), true));
            if open(dev_histories_id(d), false) {
                out.extend((0..history).map(|i| (TreeItem::DevNode(k, DevNode::History(i)), false)));
            }
            if self.prefs.settings.hot_cue_bank_lists {
                out.push((TreeItem::DevToggle(k, dev_banks_id(d)), true));
                if open(dev_banks_id(d), false) {
                    device_folder_items(ctx, k, d, (DevLists::Banks, &banks), &[], out);
                }
            }
        }
    }

    /// The controller's browse cursor: a blue frame on its tree row, scrolled into view.
    /// A click with the mouse is a press of the knob on that row: the knob and the mouse
    /// share one cursor, as in rekordbox. On a row that opens and closes the cursor stays in
    /// the tree; on one that opens in the list the knob goes on into its tracks.
    fn mark_cursor(&mut self, ui: &egui::Ui, resp: &egui::Response, item: TreeItem) {
        if resp.clicked() {
            self.ctl.tree_cursor = Some(item);
            self.ctl.tree_focus = self.tree_item_folds(item);
        }
        // While the knob is in the tree, its row is the one lit, as rekordbox lights a selected
        // row: the same blue, no frame, and no other row of the tree lit.
        if !self.ctl.tree_focus || !self.ctl.cursor_shown {
            return;
        }
        let lit = self.ctl.tree_cursor == Some(item);
        if let Some((idx, rect)) = ui.ctx().data(|d| d.get_temp::<(egui::layers::ShapeIdx, egui::Rect)>(resp.id.with("row-bg"))) {
            let bg = if lit {
                egui::Shape::rect_filled(rect, 0.0, theme::ROW_SELECTED)
            } else if resp.hovered() {
                egui::Shape::rect_filled(rect, 0.0, egui::Color32::from_gray(0x2a))
            } else {
                egui::Shape::Noop
            };
            ui.painter().set(idx, bg);
        }
        if !lit {
            return;
        }
        if std::mem::take(&mut self.ctl.tree_scroll) {
            resp.scroll_to_me(None);
        }
    }

    pub fn sidebar(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        // The knob's cursor lights its row only when that row is in the tree shown.
        self.ctl.cursor_shown = self.ctl.tree_focus && self.ctl.tree_cursor.is_some_and(|c| self.tree_items(&ui.ctx().clone()).iter().any(|x| x.0 == c));
        // rekordbox's layout: a toolbar row along the top, the strip of section buttons on the
        // left, and the chosen section beside it.
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, PANEL_BG);
        // The sub browser's tree has no toolbar.
        let bar_h = if self.in_sub { 4.0 } else { TOOLBAR_H };
        let toolbar = egui::Rect::from_min_max(full.min, egui::pos2(full.right(), full.top() + bar_h));
        let strip = egui::Rect::from_min_max(egui::pos2(full.left(), toolbar.bottom()), egui::pos2(full.left() + STRIP_W, full.bottom()));
        let panel = egui::Rect::from_min_max(egui::pos2(strip.right() + 8.0, toolbar.bottom()), full.right_bottom());
        if !self.in_sub {
            self.sidebar_toolbar(ui, toolbar);
        }
        self.strip_buttons(ui, strip);
        ui.advance_cursor_after_rect(full);

        let section = shown_section(self.prefs.sidebar_section, &self.hidden_sections());
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(panel).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.y = 0.0;
        if section == Section::Playlists {
            self.playlists_section(ui, &mut actions);
        } else {
            // Every other section opens with its name in a dark title row.
            let (r, title) = ui.allocate_exact_size(egui::vec2(ui.available_width(), TITLE_H), Sense::hover());
            shortcuts::drag(&title, Target::Section(section));
            ui.painter().rect_filled(r, 0.0, TITLE_BG);
            ui.painter().text(egui::pos2(r.left() + 5.0, r.center().y), egui::Align2::LEFT_CENTER, section.title(), egui::FontId::proportional(13.5), egui::Color32::WHITE);
            if section == Section::Related {
                self.related_title(ui, r, &mut actions);
            }
            ui.add_space(1.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                match section {
                    Section::Collection => self.collection_section(ui, &mut actions),
                    Section::Histories => self.histories_section(ui, &mut actions),
                    Section::Explorer => self.explorer_section(ui, &mut actions),
                    Section::Recordings => self.recordings_section(ui, &mut actions),
                    Section::Sampler => {
                        let n = self.lib.tracks.iter().filter(|t| t.capture).count();
                        if tree_row_ex(ui, 0, None, "Capture", Some(n), self.view == View::Captures, Sense::click()).clicked() {
                            actions.push(Action::Select(View::Captures));
                        }
                    }
                    Section::Devices => self.devices_section(ui, &mut actions),
                    Section::AppleMusic => self.apple_music_section(ui, &mut actions),
                    Section::Itunes => self.itunes_section(ui, &mut actions),
                    Section::Related => self.related_section(ui, &mut actions),
                    Section::Suggestion => self.suggestion_section(ui),
                    Section::RekordboxXml => {
                        if tree_row_ex(ui, 0, None, "Read rekordbox library now", None, false, Sense::click())
                            .on_hover_text("rekordbox's tracks and playlists show up by themselves and follow rekordbox's changes, and changes made here go back to rekordbox while it is closed (Preferences › Advanced › rekordbox library). This reads it again now.")
                            .clicked()
                        {
                            self.import_rekordbox_library();
                        }
                        if tree_row_ex(ui, 0, None, "Import collection xml…", None, false, Sense::click())
                            .on_hover_text("In rekordbox choose File → Export Collection in xml format, then pick that file.")
                            .clicked()
                        {
                            if let Some(f) = rfd::FileDialog::new().add_filter("rekordbox xml", &["xml"]).pick_file() {
                                self.import_rekordbox(&f);
                            }
                        }
                        if let Some(folder) = self.lib.rekordbox_import_folder() {
                            let id = folder.id;
                            let sel = self.view == View::Playlist(id);
                            if tree_row_ex(ui, 0, None, &format!("{} (imported)", folder.name), None, sel, Sense::click()).clicked() {
                                actions.push(Action::Select(View::Playlist(id)));
                            }
                        }
                    }
                    _ => {}
                }
            });
        }

        for a in actions {
            self.sidebar_action(ui.ctx(), a);
        }
    }

    /// The toolbar row over the sidebar: › hides the panel, then the panel toggles and the
    /// panels menu, as rekordbox lays them out.
    fn sidebar_toolbar(&mut self, ui: &mut egui::Ui, row: egui::Rect) {
        let cy = row.center().y;
        let x0 = row.left();
        let hover_col = |r: &egui::Response| if r.hovered() { egui::Color32::WHITE } else { egui::Color32::from_gray(0x9a) };
        // ›: the tree's shortcuts; while the tree is hidden (the ☰ menu's Tree view), the tree.
        let r = egui::Rect::from_center_size(egui::pos2(x0 + 15.0, cy), egui::vec2(16.0, 18.0));
        let resp = ui.interact(r, ui.scope_id().with("tb-collapse"), Sense::click());
        let c = hover_col(&resp);
        let st = egui::Stroke::new(1.6, c);
        let (dx, flip) = if self.prefs.shortcuts_open && !self.prefs.tree_collapsed { (0.0, -1.0) } else { (0.0, 1.0) };
        ui.painter().line_segment([egui::pos2(x0 + 13.0 + dx, cy - 4.5), egui::pos2(x0 + 13.0 + 4.0 * flip + dx, cy)], st);
        ui.painter().line_segment([egui::pos2(x0 + 13.0 + 4.0 * flip + dx, cy), egui::pos2(x0 + 13.0 + dx, cy + 4.5)], st);
        if resp.on_hover_text(if self.prefs.tree_collapsed { "Show the tree" } else { "Open/close shortcuts" }).clicked() {
            if self.prefs.tree_collapsed {
                self.prefs.tree_collapsed = false;
                self.save_prefs();
            } else {
                self.toggle_shortcuts();
            }
        }
        if self.prefs.tree_collapsed {
            return;
        }
        let p = ui.painter().clone();
        let gray = |on: bool, r: &egui::Response| if on { egui::Color32::WHITE } else if r.hovered() { egui::Color32::from_gray(0xc0) } else { egui::Color32::from_gray(0x8a) };
        // ▭: show or hide the sub browser (a second tree and list under the first).
        let r = egui::Rect::from_center_size(egui::pos2(x0 + 58.5, cy), egui::vec2(15.0, 12.0));
        let resp = ui.interact(r.expand(2.0), ui.scope_id().with("tb-sub"), Sense::click()).on_hover_text("Show/hide the sub browser");
        let on = self.prefs.sub_browser && !self.prefs.sub_vertical;
        let c = gray(on, &resp);
        p.rect_stroke(r, 1.0, egui::Stroke::new(1.2, c), egui::StrokeKind::Inside);
        p.rect_filled(egui::Rect::from_min_max(r.min, egui::pos2(r.right(), r.top() + 3.5)), 0.0, c);
        if on {
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.left(), r.center().y + 1.0), r.right_bottom()), 0.0, c);
        }
        if resp.clicked() {
            self.toggle_sub_browser(false);
        }
        // TAG, REQ and the three palette banks pick what the bar over the list shows.
        let small = |x: f32, w: f32| egui::Rect::from_min_size(egui::pos2(x0 + x, cy - 4.5), egui::vec2(w, 9.5));
        let src = self.prefs.palette_src;
        let mut pick: Option<u8> = None;
        {
            let r = small(77.0, 22.0);
            let resp = ui.interact(r.expand(2.0), ui.scope_id().with("tb-tag"), Sense::click());
            let resp = resp.on_hover_text(format!("Tag List ({}/100)", self.prefs.tag_list.len()));
            let on = src == 0;
            let c = gray(on, &resp);
            p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, c), egui::StrokeKind::Inside);
            p.text(r.center(), egui::Align2::CENTER_CENTER, "TAG", egui::FontId::proportional(8.0), c);
            if resp.clicked() {
                pick = Some(0);
            }
            if let Some(d) = resp.dnd_release_payload::<DragTracks>() {
                self.add_to_tag_list(&d.0);
            }
        }
        {
            let r = small(104.0, 22.0);
            let resp = ui.interact(r.expand(2.0), ui.scope_id().with("tb-req"), Sense::click()).on_hover_text(format!("Request Catalog ({}/200)", self.prefs.request_catalog.len()));
            let c = gray(src == 1, &resp);
            p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, c), egui::StrokeKind::Inside);
            p.text(r.center(), egui::Align2::CENTER_CENTER, "REQ", egui::FontId::proportional(8.0), c);
            if resp.clicked() {
                pick = Some(1);
            }
            if let Some(d) = resp.dnd_release_payload::<DragTracks>() {
                self.add_to_request_catalog(&d.0);
            }
        }
        for k in 0..3u8 {
            let r = small(131.0 + k as f32 * 27.0, 22.0);
            let resp = ui.interact(r.expand(2.0), ui.scope_id().with(("tb-bank", k)), Sense::click()).on_hover_text(format!("Select Palette Bank {}", k + 1));
            let on = src == 2 + k;
            p.rect_filled(r, 0.0, if on { egui::Color32::from_gray(0xa0) } else { egui::Color32::BLACK });
            p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, gray(on, &resp)), egui::StrokeKind::Inside);
            if resp.clicked() {
                pick = Some(2 + k);
            }
        }
        if let Some(k) = pick {
            self.prefs.palette_src = k;
            self.prefs.show_palette = true;
            self.save_prefs();
        }
        // ☰ ⌄: open the bar to show the Tag List's or the palette playlists' tracks.
        let r = egui::Rect::from_min_size(egui::pos2(x0 + 211.0, cy - 8.0), egui::vec2(32.0, 16.0));
        let resp = ui.interact(r, ui.scope_id().with("tb-palette"), Sense::click()).on_hover_text("Show/Hide playlists in Tag List/Palette");
        let on = self.prefs.palette_open && self.prefs.show_palette;
        let c = if on { egui::Color32::from_rgb(0x2a, 0x8c, 0xff) } else { hover_col(&resp) };
        for k in 0..3 {
            let y = cy - 4.0 + k as f32 * 4.0;
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(x0 + 212.0, y - 0.8), egui::vec2(2.0, 1.8)), 0.0, c);
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(x0 + 216.0, y - 0.8), egui::vec2(10.0, 1.8)), 0.0, c);
        }
        let o = egui::pos2(x0 + 236.0, cy);
        let d = if on { -1.0 } else { 1.0 };
        p.line_segment([o + egui::vec2(-4.0, -2.0 * d), o + egui::vec2(0.0, 2.0 * d)], egui::Stroke::new(1.3, c));
        p.line_segment([o + egui::vec2(0.0, 2.0 * d), o + egui::vec2(4.0, -2.0 * d)], egui::Stroke::new(1.3, c));
        if resp.clicked() {
            self.prefs.palette_open = !on;
            self.prefs.show_palette = true;
            self.save_prefs();
        }
    }

    /// Sections that are not shown: the ones turned off, and iTunes while there is no library.
    pub(crate) fn hidden_sections(&self) -> Vec<Section> {
        let mut hidden = self.prefs.settings.hidden_sections.clone();
        if self.itunes_file().is_none() {
            hidden.push(Section::Itunes);
        }
        hidden
    }

    /// The strip of section buttons: a boxed icon each, the current one lit blue with a blue
    /// mark at the edge.
    fn strip_buttons(&mut self, ui: &mut egui::Ui, strip: egui::Rect) {
        let cx = strip.left() + 16.5;
        let hidden = self.hidden_sections();
        for (k, s) in Section::ALL.into_iter().filter(|s| !hidden.contains(s)).enumerate() {
            let c = egui::pos2(cx, strip.top() + 13.5 + k as f32 * STRIP_PITCH);
            let r = egui::Rect::from_center_size(c, egui::vec2(19.0, 19.0));
            let resp = ui.interact(r.expand(1.0), ui.scope_id().with(("strip", k)), Sense::click());
            let on = self.prefs.sidebar_section == s && !self.prefs.tree_collapsed;
            let p = ui.painter();
            p.rect_filled(r, 2.0, if on { egui::Color32::from_rgb(0x2c, 0x47, 0x66) } else { egui::Color32::from_gray(0x0c) });
            let border = if on || resp.hovered() { egui::Color32::WHITE } else { egui::Color32::from_gray(0x6a) };
            p.rect_stroke(r, 2.0, egui::Stroke::new(1.0, border), egui::StrokeKind::Inside);
            if on {
                p.rect_filled(egui::Rect::from_min_max(egui::pos2(strip.left() + 1.0, r.top() - 1.0), egui::pos2(strip.left() + 2.5, r.bottom() + 1.0)), 0.0, egui::Color32::from_rgb(0x40, 0x6f, 0xdb));
            }
            draw_section_icon(p, c, s, egui::Color32::WHITE);
            let resp = resp.on_hover_text(s.tooltip());
            if resp.clicked() {
                self.open_section(s);
            }
        }
    }

    pub(crate) fn open_section(&mut self, s: Section) {
        match s {
            Section::Collection => self.set_view(View::Collection),
            Section::Devices if !matches!(self.view, View::Device(_)) => {
                let last = self.last_browsed_device.as_ref().filter(|d| self.devices.contains(d));
                if let Some(root) = last.or_else(|| self.devices.first()) {
                    self.set_view(View::Device(root.clone()));
                }
            }
            _ => {}
        }
        self.prefs.sidebar_section = s;
        self.prefs.tree_collapsed = false;
        self.save_prefs();
    }

    /// The left panel while the tree is hidden: the toolbar's › and the strip.
    pub fn sidebar_strip_only(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, PANEL_BG);
        let toolbar = egui::Rect::from_min_max(full.min, egui::pos2(full.right(), full.top() + TOOLBAR_H));
        let strip = egui::Rect::from_min_max(egui::pos2(full.left(), toolbar.bottom()), full.right_bottom());
        self.sidebar_toolbar(ui, toolbar);
        self.strip_buttons(ui, strip);
        ui.advance_cursor_after_rect(full);
    }

    /// Collection: All, then Date Added, Genre, Artist and Album; each opens to its values.
    fn collection_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if section_item(ui, None, "All", self.view == View::Collection, false).clicked() {
            actions.push(Action::Select(View::Collection));
        }
        for cat in Category::ALL {
            let open_key = egui::Id::unique(("cat-open", cat.name()));
            let open = ui.ctx().data_mut(|d| *d.get_persisted_mut_or(open_key, false));
            let selected = self.view == View::Category(cat, None);
            let r = section_item(ui, Some(open), cat.name(), selected, false);
            shortcuts::drag(&r, Target::Category(cat, None));
            if r.clicked() {
                ui.ctx().data_mut(|d| d.insert_persisted(open_key, !open || !selected));
                actions.push(Action::Select(View::Category(cat, None)));
            }
            if open {
                for (v, n) in self.category_values(cat) {
                    let label = if v.is_empty() { "(none)".to_string() } else { v.clone() };
                    let sel = self.view == View::Category(cat, Some(v.clone()));
                    let r = tree_row_ex(ui, 2, None, &label, Some(n), sel, Sense::click());
                    shortcuts::drag(&r, Target::Category(cat, Some(v.clone())));
                    reveal(&r, sel);
                    if r.clicked() {
                        actions.push(Action::Select(View::Category(cat, Some(v))));
                    }
                }
            }
        }
    }

    /// Playlists: the Tree View / Column View tabs, All Tracks and the playlist tree.
    fn playlists_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        self.cue_playlist_tick();
        ui.add_space(4.0);
        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width() - 4.0, 20.0), Sense::hover());
        // The playlist search button, left of the tabs: a page with a magnifier (Preferences ›
        // Layout › Playlist search filter hides it).
        let show_search = self.prefs.settings.playlist_search;
        if !show_search && self.prefs.tree_search {
            self.prefs.tree_search = false;
        }
        let sr = egui::Rect::from_center_size(egui::pos2(row.left() + 9.0, row.center().y), egui::vec2(14.0, 15.0));
        let resp = ui.interact(sr.expand(2.0), ui.scope_id().with("pl-search"), if show_search { Sense::click() } else { Sense::hover() });
        let resp = if show_search { resp.on_hover_text("Displays the playlist search filter") } else { resp };
        let on = self.prefs.tree_search;
        let c = if on { egui::Color32::from_rgb(0x2a, 0x8c, 0xff) } else if resp.hovered() { egui::Color32::WHITE } else { egui::Color32::from_gray(0xb0) };
        if show_search {
            ui.painter().rect_stroke(sr, 1.0, egui::Stroke::new(1.2, c), egui::StrokeKind::Inside);
            let lens = sr.center() + egui::vec2(0.5, 0.5);
            ui.painter().circle_stroke(lens, 3.0, egui::Stroke::new(1.2, c));
            ui.painter().line_segment([lens + egui::vec2(2.2, 2.2), lens + egui::vec2(4.5, 4.5)], egui::Stroke::new(1.5, c));
        }
        if show_search && resp.clicked() {
            self.prefs.tree_search = !on;
            if on {
                ui.ctx().data_mut(|d| d.remove::<String>(egui::Id::unique("tree-query")));
            }
            self.save_prefs();
        }
        let tabs = egui::Rect::from_min_max(egui::pos2(row.left() + if show_search { 20.0 } else { 0.0 }, row.top()), row.right_bottom());
        let half = tabs.width() / 2.0;
        for (k, name) in ["Tree View", "Column View"].into_iter().enumerate() {
            let r = egui::Rect::from_min_size(egui::pos2(tabs.left() + k as f32 * half, tabs.top()), egui::vec2(half, tabs.height()));
            let resp = ui.interact(r, ui.scope_id().with(("tree-tab", k)), Sense::click());
            let on = self.prefs.column_view == (k == 1);
            let fill = if on { egui::Color32::from_rgb(0x40, 0x6f, 0xdb) } else { egui::Color32::from_gray(0x45) };
            ui.painter().rect_filled(r, 0.0, fill);
            let color = if on { egui::Color32::WHITE } else { egui::Color32::from_gray(0xb0) };
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(12.0), color);
            if resp.clicked() && !on {
                self.prefs.column_view = k == 1;
                self.save_prefs();
            }
        }
        ui.add_space(4.0);
        // The playlist search field (the toolbar's search button): lists matching playlists flat.
        let qid = egui::Id::unique("tree-query");
        let mut query = ui.ctx().data_mut(|d| d.get_temp::<String>(qid)).unwrap_or_default();
        if self.prefs.tree_search {
            let edit = egui::TextEdit::singleline(&mut query)
                .hint_text("Search playlists")
                .desired_width(ui.available_width() - 4.0)
                .background_color(egui::Color32::BLACK);
            let edit = ui.add(edit);
            if ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(SEARCH_PLAYLISTS))).is_some() {
                edit.request_focus();
            }
            if edit.changed() {
                ui.ctx().data_mut(|d| d.insert_temp(qid, query.clone()));
            }
            ui.add_space(4.0);
        }
        let query = query.trim().to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if self.prefs.settings.all_tracks_in_playlists {
                let all = tree_row_ex(ui, 0, None, "♪ All Tracks", Some(self.lib.collection().count()), self.view == View::Collection, Sense::click());
                self.mark_cursor(ui, &all, TreeItem::All);
                if all.clicked() {
                    actions.push(Action::Select(View::Collection));
                }
                if let Some(p) = all.dnd_release_payload::<crate::applemusic::DragAmTracks>() {
                    actions.push(Action::AmTo(p.pids.clone(), crate::applemusic::AmTarget::Collection));
                }
            }
            if self.prefs.column_view {
                for cat in Category::ALL {
                    let open_key = egui::Id::unique(("cat-open", cat.name()));
                    let open = ui.ctx().data_mut(|d| *d.get_persisted_mut_or(open_key, false));
                    let selected = self.view == View::Category(cat, None);
                    let r = tree_row(ui, 1, Some(open), cat.name(), selected);
                    shortcuts::drag(&r, Target::Category(cat, None));
                    if r.clicked() {
                        ui.ctx().data_mut(|d| d.insert_persisted(open_key, !open || !selected));
                        actions.push(Action::Select(View::Category(cat, None)));
                    }
                    if open {
                        for (v, n) in self.category_values(cat) {
                            let label = if v.is_empty() { "(none)".to_string() } else { v.clone() };
                            let sel = self.view == View::Category(cat, Some(v.clone()));
                            let r = tree_row_ex(ui, 2, None, &label, Some(n), sel, Sense::click());
                            shortcuts::drag(&r, Target::Category(cat, Some(v.clone())));
                            if r.clicked() {
                                actions.push(Action::Select(View::Category(cat, Some(v))));
                            }
                        }
                    }
                }
                return;
            }
            let (pl_open, header) = section_row(ui, "playlists", "Playlists");
            self.mark_cursor(ui, &header, TreeItem::Playlists);
            shortcuts::drag(&header, Target::Section(Section::Playlists));
            // ⊕ makes a playlist, as rekordbox's on the Playlists row.
            let plus = egui::Rect::from_min_size(egui::pos2(header.rect.right() - 22.0, header.rect.top()), egui::vec2(18.0, header.rect.height()));
            let mut plus_ui = ui.new_child(egui::UiBuilder::new().max_rect(plus));
            let b = egui::Button::new(RichText::new("⊕").size(13.0).color(theme::TEXT)).frame(false);
            if plus_ui.add(b).on_hover_text("Create New Playlist").clicked() {
                actions.push(Action::NewNode { parent: 0, folder: false });
            }
            // The right-click menu has the rest: folders, intelligent playlists.
            header.context_menu(|ui| {
               theme::rb_menu_style(ui);
                theme::rb_menu_style(ui);
                if ui.button("Create New Playlist").clicked() {
                    actions.push(Action::NewNode { parent: 0, folder: false });
                    ui.close();
                }
                if ui.button("Create New Intelligent Playlist").clicked() {
                    actions.push(Action::NewSmart(0));
                    ui.close();
                }
                if ui.button("Create New Folder").clicked() {
                    actions.push(Action::NewNode { parent: 0, folder: true });
                    ui.close();
                }
                ui.separator();
                if ui.button("Sort Items…").clicked() {
                    actions.push(Action::SortItems(0));
                    ui.close();
                }
            });
            // Dropping a node on the header moves it to the root.
            if let Some(p) = crate::dropped_on::<DragNode>(&header) {
                actions.push(Action::Move(p.0, 0));
            }
            // A folder of Explorer becomes a playlist.
            if let Some(p) = crate::dropped_on::<DragFolder>(&header) {
                actions.push(Action::FolderToPlaylist(p.0.clone()));
            }
            // So does one of Music's or iTunes' (and its folder a folder).
            if let Some(p) = crate::dropped_on::<crate::applemusic::DragAmNode>(&header) {
                actions.push(Action::AmDrop(p.0.clone(), 0));
            }
            if header.dnd_hover_payload::<DragNode>().is_some() || header.dnd_hover_payload::<DragFolder>().is_some() || header.dnd_hover_payload::<crate::applemusic::DragAmNode>().is_some() {
                ui.painter().rect_stroke(header.rect, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let mut nodes = Vec::new();
            if !query.is_empty() {
                for p in self.lib.playlists.iter().filter(|p| !p.is_folder && p.name.to_lowercase().contains(&query)) {
                    nodes.push(Node { id: p.id, depth: 0, name: p.name.clone(), is_folder: false, smart: p.smart.is_some(), count: p.track_ids.len(), open: false });
                }
                if nodes.is_empty() {
                    empty_note(ui, "No playlists match");
                }
            } else if pl_open {
                self.flatten(ui.ctx(), 0, 0, &mut nodes);
            }
            for node in &nodes {
                self.node_row(ui, node, actions);
            }
            if query.is_empty() && self.prefs.settings.hot_cue_bank_lists {
                self.banks_section(ui, actions);
            }
        });
    }

    fn histories_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.lib.history.is_empty() {
            empty_note(ui, "Tracks played for a few seconds are kept here by day");
            return;
        }
        let mut hist: Vec<_> = self.lib.history.iter().collect();
        hist.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));
        let mut years: BTreeMap<_, BTreeMap<_, Vec<_>>> = BTreeMap::new();
        for h in hist {
            let date = NaiveDate::parse_from_str(&h.date, "%Y-%m-%d").ok();
            let year = date.map(|d| d.year());
            let month = date.map(|d| d.month());
            years.entry(year).or_default().entry(month).or_default().push(h);
        }
        for (year, months) in years.into_iter().rev() {
            let label = year.map_or_else(|| "Unknown date".to_owned(), |y| format!("{y:04}"));
            if !history_group_row(ui, ("history-year", year), 0, &label) {
                continue;
            }
            for (month, histories) in months.into_iter().rev() {
                if let Some(m) = month {
                    if !history_group_row(ui, ("history-month", year, m), 1, &format!("{m:02}")) {
                        continue;
                    }
                }
                let depth = if month.is_some() { 2 } else { 1 };
                for h in histories {
                    let hid = h.id;
                    let selected = self.view == View::History(hid);
                    ui.push_id(("history-leaf", hid), |ui| {
                        let r = tree_row_ex(ui, depth, None, &h.name, Some(h.track_ids.len()), selected, Sense::click());
                        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, ui.is_enabled(), selected, &h.name));
                        if r.clicked() {
                            actions.push(Action::Select(View::History(hid)));
                        }
                        shortcuts::drag(&r, Target::History(hid));
                        reveal(&r, selected);
                        r.context_menu(|ui| {
                            theme::rb_menu_style(ui);
                            if ui.button("Save as Playlist").clicked() {
                                actions.push(Action::HistoryToPlaylist(hid));
                                ui.close();
                            }
                            if ui.button("Delete…").clicked() {
                                actions.push(Action::DeleteHistory(hid));
                                ui.close();
                            }
                        });
                    });
                }
            }
        }
    }

    fn explorer_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let mut rows = explorer_folders(self.track_folders()).into_iter().peekable();
        let mut closed: Option<PathBuf> = None;
        while let Some((dir, n)) = rows.next() {
            if closed.as_ref().is_some_and(|parent| dir.starts_with(parent)) {
                continue;
            }
            closed = None;
            let depth = dir.components().count().saturating_sub(1);
            let has_children = rows.peek().is_some_and(|(next, _)| next.starts_with(&dir));
            let id = egui::Id::unique(("explorer-open", &dir));
            let open = has_children.then(|| ui.ctx().data_mut(|d| *d.get_persisted_mut_or(id, true)));
            let name = dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string());
            let sel = self.view == View::Folder(dir.clone());
            let r = tree_row_ex(ui, depth, open, &format!("📁 {name}"), Some(n), sel, Sense::click_and_drag());
            if r.drag_started() {
                r.dnd_set_drag_payload(DragFolder(dir.clone()));
            }
            reveal(&r, sel);
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if ui.button("Create Playlist from Folder").clicked() {
                    actions.push(Action::FolderToPlaylist(dir.clone()));
                    ui.close();
                }
                self.shortcut_item(ui, Target::Folder(dir.clone()), actions);
            });
            if r.clicked() {
                let arrow_x = r.rect.left() + 12.0 + depth as f32 * 14.0;
                if has_children && r.interact_pointer_pos().is_some_and(|p| p.x < arrow_x) {
                    ui.ctx().data_mut(|d| d.insert_persisted(id, open == Some(false)));
                } else {
                    actions.push(Action::Select(View::Folder(dir.clone())));
                }
            }
            r.on_hover_text(format!("{}\n{n} tracks", dir.display()));
            if open == Some(false) {
                closed = Some(dir);
            }
        }
    }

    fn recordings_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let dir = self.prefs.settings.recordings_dir();
        let recordings = recordings_cached(ui.ctx(), &dir);
        let folder_view = View::Folder(dir.clone());
        if tree_row_ex(ui, 0, None, "Recordings", Some(recordings.len()), self.view == folder_view, Sense::click()).clicked() {
            actions.push(Action::Select(folder_view));
        }
        if recordings.is_empty() {
            empty_note(ui, "No recordings yet");
        }
        // Tagged recordings are in folders: artist, then album.
        let mut shown: Vec<PathBuf> = vec![];
        for path in recordings.iter() {
            let parent = path.parent().unwrap_or(&dir);
            let folders: Vec<PathBuf> = parent.ancestors().take_while(|a| *a != dir).map(PathBuf::from).collect();
            let mut hidden = false;
            for (k, folder) in folders.iter().rev().enumerate() {
                let id = egui::Id::unique(("recordings-open", folder));
                let open = ui.ctx().data_mut(|d| *d.get_persisted_mut_or(id, true));
                if !shown.contains(folder) {
                    shown.push(folder.clone());
                    let name = folder.file_name().unwrap_or_default().to_string_lossy();
                    let view = View::Folder(folder.clone());
                    let r = tree_row_ex(ui, k + 1, Some(open), &name, None, self.view == view, Sense::click());
                    if r.clicked() {
                        if r.interact_pointer_pos().is_some_and(|p| p.x < r.rect.left() + 12.0 + (k + 1) as f32 * 14.0) {
                            ui.ctx().data_mut(|d| d.insert_persisted(id, !open));
                        } else {
                            actions.push(Action::Select(view));
                        }
                    }
                }
                if !open {
                    hidden = true;
                    break;
                }
            }
            if hidden {
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let r = tree_row(ui, folders.len() + 1, None, &name, false);
            if r.double_clicked() {
                crate::platform::open(path);
            }
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if ui.button("Open").clicked() {
                    crate::platform::open(path);
                    ui.close();
                }
                if ui.button("Import to Collection").clicked() {
                    self.set_view(View::Folder(parent.to_path_buf()));
                    self.import(vec![path.clone()]);
                    ui.close();
                }
                if ui.button("Remove Recorded File…").clicked() {
                    if !self.protected() {
                        self.confirm = Some(crate::Confirm::RemoveRecording(path.clone()));
                    }
                    ui.close();
                }
                if ui.button(format!("Show in {}", crate::platform::FILE_MANAGER)).clicked() {
                    crate::platform::reveal(path);
                    ui.close();
                }
            });
        }
    }

    /// Devices, as rekordbox: each drive opens into All Tracks, its Playlists (with their
    /// folders) and the Histories its players recorded. Drop tracks or playlists on the drive,
    /// its All Tracks or its Playlists to export them there.
    fn devices_section(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.devices.is_empty() {
            empty_note(ui, "Connect a USB drive or SD card");
        }
        let busy = self.jobs.busy();
        for (k, d) in self.devices.clone().into_iter().enumerate() {
            let name = crate::device::device_name(&d);
            let (tracks, playlists, history, banks, space) = {
                let dev = self.device_cache(&d);
                let pl: Vec<(Vec<String>, String, usize)> = dev.manifest.playlists.iter().map(|p| (p.folder.clone(), p.name.clone(), p.tracks.len())).collect();
                let hi: Vec<(String, usize)> = dev.history.iter().map(|h| (h.0.clone(), h.1.len())).collect();
                let bk: Vec<(Vec<String>, String, usize)> = dev.manifest.hot_cue_banks.iter().map(|b| (b.folder.clone(), b.name.clone(), b.entries.len())).collect();
                (dev.manifest.tracks.len(), pl, hi, bk, dev.space)
            };
            let reading = self.devices_cache.get(&d).is_some_and(|c| c.reading.is_some());
            let node = self.devices_cache.get(&d).map(|c| c.node).unwrap_or_default();
            let here = self.view == View::Device(d.clone());
            let open_key = dev_open_id(&d);
            let open = ui.ctx().data_mut(|x| *x.get_persisted_mut_or(open_key, true));

            // The drive's row: ▼ drive icon, name, then ⊖ to eject on the right.
            let r = tree_row_ex(ui, 0, Some(open), &format!("     {name}"), None, here && node == DevNode::Settings, Sense::click());
            let supported = self.file_system(&d).supported();
            let icon = egui::pos2(r.rect.left() + 21.0, r.rect.center().y);
            draw_drive(ui.painter(), icon, theme::TEXT);
            if !supported {
                draw_warning(ui.painter(), icon + egui::vec2(4.0, 3.0));
            }
            let ej = egui::Rect::from_center_size(egui::pos2(r.rect.right() - 13.0, r.rect.center().y), egui::vec2(14.0, 14.0));
            let ej_resp = ui.interact(ej, ui.scope_id().with(("eject", &d)), Sense::click());
            let c = if ej_resp.hovered() { egui::Color32::WHITE } else { egui::Color32::from_gray(0xa0) };
            ui.painter().circle_filled(ej.center(), 6.0, c);
            ui.painter().rect_filled(egui::Rect::from_center_size(ej.center(), egui::vec2(7.0, 1.6)), 0.0, PANEL_BG);
            let tip = match space {
                Some((total, free)) => format!("Eject {name} ({} free of {})", crate::device::gb(free), crate::device::gb(total)),
                None => format!("Eject {name}"),
            };
            if ej_resp.on_hover_text(tip).clicked() && self.jobs.drive_free(&d) {
                actions.push(Action::Eject(d.clone()));
            } else if r.clicked() {
                if r.interact_pointer_pos().is_some_and(|p| p.x < r.rect.left() + 16.0) {
                    ui.ctx().data_mut(|x| x.insert_persisted(open_key, !open));
                } else {
                    actions.push(Action::DeviceNode(d.clone(), DevNode::Settings));
                }
            }
            self.mark_cursor(ui, &r, TreeItem::DevToggle(k, open_key));
            shortcuts::drag(&r, Target::Drive(d.clone()));
            let r = if supported { r } else { r.on_hover_text(crate::drives::FORMATS) };
            drop_export(ui, &r, &d, actions);
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if ui.add_enabled(self.can_export(&d), egui::Button::new("Export Collection to Device")).clicked() {
                    actions.push(Action::ExportCollection(d.clone()));
                    ui.close();
                }
                if ui
                    .add_enabled(!busy && !reading, egui::Button::new("Update Collection"))
                    .on_hover_text("Bring cues, loops, beat grids, ratings, colors and comments changed on a DJ player back into the collection. Shows the changes first.")
                    .clicked()
                {
                    actions.push(Action::UpdateCollection(d.clone()));
                    ui.close();
                }
                if ui.button("Show in Finder").clicked() {
                    crate::platform::open(&d);
                    ui.close();
                }
                if ui.button("Reload").clicked() {
                    actions.push(Action::ReloadDevice(d.clone()));
                    ui.close();
                }
                if ui.add_enabled(!busy, egui::Button::new("Check Drive")).on_hover_text("Read the drive back and compare it with what was exported").clicked() {
                    actions.push(Action::CheckDevice(d.clone()));
                    ui.close();
                }
                if ui
                    .add_enabled(self.can_export(&d), egui::Button::new("Sync with Playlists…"))
                    .on_hover_text("Bring the playlists on the drive up to date with the collection: new tracks are copied, removed playlists and tracks no playlist needs are deleted from the drive. Asks first.")
                    .clicked()
                {
                    actions.push(Action::SyncDevice(d.clone()));
                    ui.close();
                }
                ui.separator();
                if ui.add_enabled(self.jobs.drive_free(&d), egui::Button::new("Eject")).clicked() {
                    actions.push(Action::Eject(d.clone()));
                    ui.close();
                }
            });
            if !open {
                continue;
            }
            if reading {
                empty_note(ui, crate::drives::READING);
                continue;
            }

            let r = tree_row_ex(ui, 1, None, "♪ All Tracks", Some(tracks), here && node == DevNode::All, Sense::click());
            if r.clicked() {
                actions.push(Action::DeviceNode(d.clone(), DevNode::All));
            }
            self.mark_cursor(ui, &r, TreeItem::DevNode(k, DevNode::All));
            drop_export(ui, &r, &d, actions);

            let pk = dev_playlists_id(&d);
            let p_open = ui.ctx().data_mut(|x| *x.get_persisted_mut_or(pk, true));
            let r = tree_row_ex(ui, 1, Some(p_open), "📁 Playlists", None, false, Sense::click());
            if r.clicked() {
                ui.ctx().data_mut(|x| x.insert_persisted(pk, !p_open));
            }
            self.mark_cursor(ui, &r, TreeItem::DevToggle(k, pk));
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if ui.add_enabled(!busy && !playlists.is_empty(), egui::Button::new("Import Folder")).on_hover_text("Every playlist of the drive, in a folder named after it").clicked() {
                    actions.push(Action::ImportDeviceFolder(d.clone(), Vec::new()));
                    ui.close();
                }
            });
            drop_export(ui, &r, &d, actions);
            if p_open {
                if playlists.is_empty() {
                    let r = tree_row_ex(ui, 2, None, "(none — drop playlists here)", None, false, Sense::hover());
                    drop_export(ui, &r, &d, actions);
                }
                self.device_folder(ui, (k, &d), (DevLists::Playlists, &playlists), &[], 2, here.then_some(node), actions);
            }

            let hk = dev_histories_id(&d);
            let h_open = ui.ctx().data_mut(|x| *x.get_persisted_mut_or(hk, false));
            let r = tree_row_ex(ui, 1, Some(h_open), "📁 Histories", Some(history.len()), false, Sense::click());
            if r.clicked() {
                ui.ctx().data_mut(|x| x.insert_persisted(hk, !h_open));
            }
            self.mark_cursor(ui, &r, TreeItem::DevToggle(k, hk));
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if ui.add_enabled(!history.is_empty(), egui::Button::new("Import All to History")).clicked() {
                    actions.push(Action::ImportDeviceHistory(d.clone(), (0..history.len()).collect()));
                    ui.close();
                }
            });
            if h_open {
                if history.is_empty() {
                    tree_row_ex(ui, 2, None, "(players have not recorded any)", None, false, Sense::hover());
                }
                for (i, (hname, n)) in history.iter().enumerate() {
                    let r = tree_row_ex(ui, 2, None, &format!("🕘 {hname}"), Some(*n), here && node == DevNode::History(i), Sense::click());
                    if r.clicked() {
                        actions.push(Action::DeviceNode(d.clone(), DevNode::History(i)));
                    }
                    self.mark_cursor(ui, &r, TreeItem::DevNode(k, DevNode::History(i)));
                    r.context_menu(|ui| {
                        theme::rb_menu_style(ui);
                        if ui.button("Import to History").clicked() {
                            actions.push(Action::ImportDeviceHistory(d.clone(), vec![i]));
                            ui.close();
                        }
                    });
                }
            }
            if !self.prefs.settings.hot_cue_bank_lists {
                continue;
            }
            let bk = dev_banks_id(&d);
            let b_open = ui.ctx().data_mut(|x| *x.get_persisted_mut_or(bk, false));
            let r = tree_row_ex(ui, 1, Some(b_open), "📁 Hot Cue Bank Lists", Some(banks.len()), false, Sense::click());
            if r.clicked() {
                ui.ctx().data_mut(|x| x.insert_persisted(bk, !b_open));
            }
            self.mark_cursor(ui, &r, TreeItem::DevToggle(k, bk));
            if b_open {
                if banks.is_empty() {
                    tree_row_ex(ui, 2, None, "(none exported)", None, false, Sense::hover());
                }
                self.device_folder(ui, (k, &d), (DevLists::Banks, &banks), &[], 2, here.then_some(node), actions);
            }
        }
    }

    /// One level of a drive's playlist folders: subfolders first, then its playlists.
    #[allow(clippy::too_many_arguments)]
    fn device_folder(
        &mut self,
        ui: &mut egui::Ui,
        (k, d): (usize, &std::path::Path),
        (kind, playlists): Lists,
        prefix: &[String],
        depth: usize,
        node: Option<DevNode>,
        actions: &mut Vec<Action>,
    ) {
        let mut subs: Vec<&String> = Vec::new();
        for (f, _, _) in playlists {
            if f.len() > prefix.len() && f.starts_with(prefix) && !subs.contains(&&f[prefix.len()]) {
                subs.push(&f[prefix.len()]);
            }
        }
        for sub in subs {
            let mut path = prefix.to_vec();
            path.push(sub.clone());
            let key = kind.folder_id(d, &path);
            let open = ui.ctx().data_mut(|x| *x.get_persisted_mut_or(key, true));
            let r = tree_row_ex(ui, depth, Some(open), &format!("📁 {sub}"), None, false, Sense::click());
            if r.clicked() {
                ui.ctx().data_mut(|x| x.insert_persisted(key, !open));
            }
            self.mark_cursor(ui, &r, TreeItem::DevToggle(k, key));
            if kind == DevLists::Playlists {
                r.context_menu(|ui| {
                    theme::rb_menu_style(ui);
                    if ui.add_enabled(!self.jobs.busy(), egui::Button::new("Import Folder")).clicked() {
                        actions.push(Action::ImportDeviceFolder(d.to_path_buf(), path.clone()));
                        ui.close();
                    }
                });
            }
            if open {
                self.device_folder(ui, (k, d), (kind, playlists), &path, depth + 1, node, actions);
            }
        }
        for (i, (f, name, n)) in playlists.iter().enumerate() {
            if f.as_slice() != prefix {
                continue;
            }
            let r = tree_row_ex(ui, depth, None, &format!("{} {name}", if kind == DevLists::Banks { "▦" } else { "☰" }), Some(*n), node == Some(kind.node(i)), Sense::click());
            if r.clicked() {
                actions.push(Action::DeviceNode(d.to_path_buf(), kind.node(i)));
            }
            self.mark_cursor(ui, &r, TreeItem::DevNode(k, kind.node(i)));
            if kind == DevLists::Banks {
                continue;
            }
            r.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if ui.add_enabled(!self.jobs.busy(), egui::Button::new("Import Playlist")).clicked() {
                    actions.push(Action::ImportDevicePlaylist(d.to_path_buf(), i));
                    ui.close();
                }
                ui.separator();
                if ui.add_enabled(!self.jobs.busy(), egui::Button::new("Remove Playlist from Device…")).clicked() {
                    actions.push(Action::RemoveDevicePlaylist(d.to_path_buf(), f.clone(), name.clone()));
                    ui.close();
                }
            });
        }
    }

    /// Folders that hold collection tracks, with their counts, sorted by path.
    pub(crate) fn track_folders(&self) -> Vec<(PathBuf, usize)> {
        let mut m: std::collections::BTreeMap<PathBuf, usize> = std::collections::BTreeMap::new();
        for t in &self.lib.tracks {
            if let Some(p) = t.path.parent() {
                *m.entry(p.to_path_buf()).or_default() += 1;
            }
        }
        m.into_iter().collect()
    }

    fn node_row(&mut self, ui: &mut egui::Ui, node: &Node, actions: &mut Vec<Action>) {
        {
            if let Some((_, text)) = self.renaming.as_mut().filter(|(rid, _)| *rid == node.id) {
                ui.horizontal(|ui| {
                    ui.add_space(26.0 + node.depth as f32 * 14.0);
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width() - 8.0));
                    if self.rename_needs_focus {
                        r.request_focus();
                        r.scroll_to_me(None);
                        self.rename_needs_focus = false;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        actions.push(Action::CancelRename);
                    } else if r.lost_focus() {
                        actions.push(Action::CommitRename);
                    }
                });
                return;
            }

            let icon = if node.is_folder {
                "📁"
            } else if node.smart {
                "⚙"
            } else {
                "☰"
            };
            let selected = self.view == View::Playlist(node.id);
            let open = node.is_folder.then_some(node.open);
            let resp = tree_row_ex(ui, node.depth + 1, open, &format!("{icon}  {}", node.name), self.prefs.settings.tree_counts.then_some(node.count), selected, Sense::click_and_drag())
                .on_hover_text(if node.is_folder { format!("{} items", node.count) } else { format!("{} tracks", node.count) });
            self.mark_cursor(ui, &resp, TreeItem::Node(node.id));
            reveal(&resp, selected);
            let cues = self.cue_playlist() == Some(node.id);
            if cues {
                self.cue_start_button(ui, resp.rect, node.id);
            }
            // The arrow of a folder opens and closes it.
            let arrow_x = resp.rect.left() + 12.0 + (node.depth + 1) as f32 * 14.0;
            if node.is_folder && resp.clicked() && resp.interact_pointer_pos().is_some_and(|p| p.x < arrow_x) {
                actions.push(Action::Toggle(node.id));
                return;
            }

            if resp.clicked() {
                actions.push(Action::Select(View::Playlist(node.id)));
            }
            if resp.double_clicked() && !cues {
                actions.push(Action::StartRename(node.id));
            }
            if resp.drag_started() && !cues {
                resp.dnd_set_drag_payload(DragNode(node.id));
            }
            // Drop targets: tracks onto playlists, nodes onto folders.
            // An intelligent playlist takes no tracks by hand: its conditions pick them.
            let takes_tracks = !node.is_folder && !node.smart;
            let hovering = (takes_tracks && resp.dnd_hover_payload::<DragTracks>().is_some())
                || (node.is_folder && (resp.dnd_hover_payload::<DragNode>().is_some_and(|p| p.0 != node.id) || resp.dnd_hover_payload::<crate::applemusic::DragAmNode>().is_some()));
            if hovering {
                ui.painter().rect_stroke(resp.rect, 2.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
            }
            if takes_tracks && resp.dnd_hover_payload::<crate::applemusic::DragAmTracks>().is_some() {
                ui.painter().rect_stroke(resp.rect, 2.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
            }
            if takes_tracks {
                if let Some(p) = crate::dropped_on::<DragTracks>(&resp) {
                    actions.push(Action::AddTracks(node.id, p.0.clone()));
                }
                if let Some(p) = crate::dropped_on::<crate::applemusic::DragAmTracks>(&resp) {
                    actions.push(Action::AmTo(p.pids.clone(), crate::applemusic::AmTarget::Playlist(node.id)));
                }
            } else if let Some(p) = crate::dropped_on::<DragNode>(&resp) {
                if p.0 != node.id {
                    actions.push(Action::Move(p.0, node.id));
                }
            } else if let Some(p) = crate::dropped_on::<crate::applemusic::DragAmNode>(&resp) {
                actions.push(Action::AmDrop(p.0.clone(), node.id));
            }

            resp.context_menu(|ui| {
                theme::rb_menu_style(ui);
                if node.is_folder {
                    if ui.button("New Playlist").clicked() {
                        actions.push(Action::NewNode { parent: node.id, folder: false });
                        ui.close();
                    }
                    if ui.button("New Intelligent Playlist").clicked() {
                        actions.push(Action::NewSmart(node.id));
                        ui.close();
                    }
                    if ui.button("New Folder").clicked() {
                        actions.push(Action::NewNode { parent: node.id, folder: true });
                        ui.close();
                    }
                    if ui.button("Sort Items…").clicked() {
                        actions.push(Action::SortItems(node.id));
                        ui.close();
                    }
                    ui.separator();
                }
                if node.smart {
                    if ui.button("Edit Intelligent Playlist").clicked() {
                        actions.push(Action::EditSmart(node.id));
                        ui.close();
                    }
                    ui.separator();
                }
                if self.performance() {
                    if ui.button("Select as Automix playlist").clicked() {
                        actions.push(Action::Automix(node.id));
                        ui.close();
                    }
                    ui.separator();
                }
                if !node.is_folder {
                    self.artwork_menu(ui, ListId::Playlist(node.id), actions);
                }
                self.shortcut_item(ui, Target::Playlist(node.id), actions);
                if !cues && ui.button("Rename").clicked() {
                    actions.push(Action::StartRename(node.id));
                    ui.close();
                }
                let can = self.target_device.as_ref().is_some_and(|d| self.can_export(d));
                let dev = self.target_device.as_ref().map(|d| self.device_label(d));
                if ui
                    .add_enabled(can, egui::Button::new(format!("Export to {}", dev.unwrap_or_else(|| "device".into()))))
                    .clicked()
                {
                    actions.push(Action::Export(node.id));
                    ui.close();
                }
                if !node.is_folder {
                    if ui.button("Export a playlist to a file (*.txt)").clicked() {
                        actions.push(Action::ExportFile(node.id, Format::Txt));
                        ui.close();
                    }
                    if ui.button("Export a playlist to a file for music apps (*.m3u8)").clicked() {
                        actions.push(Action::ExportFile(node.id, Format::M3u8));
                        ui.close();
                    }
                }
                if cues {
                    return;
                }
                ui.separator();
                if ui.button("Delete…").clicked() {
                    actions.push(Action::Delete(node.id));
                    ui.close();
                }
            });
        }
    }

    /// The playlist's picture in its menu, as in rekordbox, and the commands for it.
    pub(crate) fn artwork_menu(&mut self, ui: &mut egui::Ui, id: ListId, actions: &mut Vec<Action>) {
        let picture = self.list_artwork_texture(ui.ctx(), &self.list_artwork_path(id));
        if let Some(t) = &picture {
            ui.add(egui::Image::new(t).max_size(egui::vec2(120.0, 120.0)));
        }
        if ui.button(if picture.is_some() { "Change Artwork…" } else { "Add Artwork…" }).clicked() {
            actions.push(Action::PickArtwork(id));
            ui.close();
        }
        if picture.is_some() && ui.button("Delete Artwork").clicked() {
            actions.push(Action::DeleteArtwork(id));
            ui.close();
        }
        ui.separator();
    }

    fn list_artwork_path(&self, id: ListId) -> PathBuf {
        match id {
            ListId::Playlist(id) => self.lib.playlist_artwork_path(id),
            ListId::Bank(id) => self.lib.bank_artwork_path(id),
        }
    }

    fn set_artwork(&mut self, id: ListId, file: Option<&std::path::Path>) {
        let set = file.map(std::fs::read).transpose().map_err(Into::into).and_then(|b| match id {
            ListId::Playlist(id) => self.lib.set_playlist_artwork(id, b.as_deref()),
            ListId::Bank(id) => self.lib.set_bank_artwork(id, b.as_deref()),
        });
        self.list_artwork.remove(&self.list_artwork_path(id));
        self.save();
        if let Err(e) = set {
            self.status = format!("Can't change the artwork: {e:#}");
        }
    }

    pub(crate) fn sidebar_action(&mut self, ctx: &egui::Context, a: Action) {
        if (a.imports() && self.import_protected()) || (a.edits() && self.protected()) {
            // A name being typed when the protection came on is dropped.
            self.renaming = None;
            self.bank_renaming = None;
            return;
        }
        match a {
            // rekordbox knows it by what it is: it stays as it is, only hidden.
            Action::StartRename(id) | Action::Delete(id) if self.lib.cue_playlist() == Some(id) => {
                self.status = "The CUE Analysis Playlist cannot be renamed or deleted; Preferences › View › Layout hides it".into();
            }
            Action::Select(v) => {
                self.renaming = None;
                self.set_view(v);
            }
            Action::Toggle(id) => ctx.data_mut(|d| {
                let v = d.get_persisted_mut_or(open_id(id), true);
                *v = !*v;
            }),
            Action::NewNode { parent, folder } => {
                let name = if folder { "New Folder" } else { "New Playlist" };
                let id = self.lib.new_node(name, parent, folder);
                if parent != 0 {
                    ctx.data_mut(|d| d.insert_persisted(open_id(parent), true));
                }
                self.renaming = Some((id, name.into()));
                self.rename_needs_focus = true;
                if !folder {
                    self.set_view(View::Playlist(id));
                }
                self.save();
            }
            Action::NewSmart(parent) => {
                let id = self.lib.create_smart("New Intelligent Playlist", parent, rekordcraft_core::smart::Rules::default());
                if parent != 0 {
                    ctx.data_mut(|d| d.insert_persisted(open_id(parent), true));
                }
                self.renaming = None;
                self.set_view(View::Playlist(id));
                self.open_smart_editor(id, true);
                self.save();
            }
            Action::Automix(id) => self.automix_take_playlist(id),
            Action::EditSmart(id) => {
                self.renaming = None;
                self.set_view(View::Playlist(id));
                self.open_smart_editor(id, false);
            }
            Action::StartRename(id) => {
                let name = self.lib.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
                self.renaming = Some((id, name));
                self.rename_needs_focus = true;
            }
            Action::CommitRename => {
                if let Some((id, name)) = self.renaming.take() {
                    let name = name.trim().to_string();
                    if let (Some(p), false) = (self.lib.playlist_mut(id), name.is_empty()) {
                        p.name = name;
                    }
                    self.save();
                }
            }
            Action::PickArtwork(id) => {
                if let Some(f) = rfd::FileDialog::new().add_filter("JPEG, PNG", &["jpg", "jpeg", "png"]).pick_file() {
                    self.set_artwork(id, Some(&f));
                }
            }
            Action::DeleteArtwork(id) => self.set_artwork(id, None),
            Action::CancelRename => self.renaming = None,
            Action::Delete(id) => self.confirm = Some(Confirm::DeleteNode(id)),
            Action::ExportFile(id, format) => self.export_playlist_file(id, format),
            Action::SortItems(parent) => self.confirm = Some(Confirm::SortItems(parent)),
            Action::FolderToPlaylist(dir) => self.folder_to_playlist(&dir),
            Action::Export(id) => self.export(ExportRequest { track_ids: vec![], playlist_ids: vec![id], ..Default::default() }),
            Action::AddTracks(pid, ids) => {
                if let Some(p) = self.lib.playlist_mut(pid) {
                    let n = ids.len();
                    p.track_ids.extend(ids);
                    self.status = format!("Added {n} track(s) to {}", p.name);
                }
                self.save();
            }
            Action::AddShortcut(to) => self.add_shortcut(None, to),
            Action::Move(id, parent) => {
                if self.lib.move_node(id, parent) {
                    if parent != 0 {
                        ctx.data_mut(|d| d.insert_persisted(open_id(parent), true));
                    }
                    self.save();
                } else {
                    self.status = "A folder cannot be moved inside itself".into();
                }
            }
            Action::HistoryToPlaylist(hid) => {
                if let Some(h) = self.lib.history.iter().find(|h| h.id == hid).cloned() {
                    let id = self.lib.new_node(&h.name, 0, false);
                    if let Some(p) = self.lib.playlist_mut(id) {
                        p.track_ids = h.track_ids;
                    }
                    self.set_view(View::Playlist(id));
                    self.save();
                }
            }
            Action::DeleteHistory(hid) => self.confirm = Some(Confirm::DeleteHistory(hid)),
            Action::Eject(d) => self.eject_device(&d),
            Action::DeviceNode(d, node) => {
                self.renaming = None;
                self.device_cache(&d).node = node;
                self.device_selection.clear();
                if self.view != View::Device(d.clone()) {
                    self.set_view(View::Device(d));
                }
            }
            Action::AmRefresh => self.am_reload(),
            Action::ItunesRefresh => self.itunes_reload(),
            Action::AmDrop(p, folder) => self.am_drop(&p, folder),
            Action::AmEdit(e) => self.am_edit(e),
            Action::AmAddFiles(p, ids) => self.am_add_files(&p, &ids),
            Action::AmImport(p, d) => self.am_import(&p, d),
            Action::AmAnalyze(p) => self.am_analyze(&p),
            Action::AmTo(pids, target) => self.am_to_collection(&pids, target),
            Action::ExportTo(d, tracks, playlist) => {
                let req = rekordcraft_core::export::ExportRequest { track_ids: tracks, playlist_ids: playlist.into_iter().collect(), ..Default::default() };
                self.export_to(d, req);
            }
            Action::ReloadDevice(d) => {
                self.devices_cache.remove(&d);
            }
            Action::Bank(a) => self.bank_action(a),
            Action::Related(a) => self.related_action(a),
            Action::ExportBankTo(d, id) => self.export_to(d, ExportRequest { bank_ids: self.lib.banks_under(id), ..Default::default() }),
            Action::ExportCollection(d) => {
                let req = self.collection_export();
                self.export_to(d, req);
            }
            Action::SyncDevice(d) => {
                self.target_device = Some(d);
                self.ask_sync();
            }
            Action::UpdateCollection(d) => self.ask_device_update(&d),
            Action::CheckDevice(d) => {
                let manifest = rekordcraft_core::export::device_library(&d);
                let c = rekordcraft_core::export::check_device(&d, &manifest);
                let name = crate::device::device_name(&d);
                self.status = if c.ok() {
                    format!("{name} checked: {} tracks, {} playlists, {} bank lists, all in place ✓", c.tracks, c.playlists, c.banks)
                } else {
                    format!("{name}: {} problem(s): {}", c.problems.len(), c.problems.join("; "))
                };
            }
            Action::ImportDevicePlaylist(d, i) => self.import_from_device(&d, rekordcraft_core::device_import::What::Playlist(i)),
            Action::ImportDeviceFolder(d, path) => self.import_from_device(&d, rekordcraft_core::device_import::What::Folder(&path)),
            Action::ImportDeviceHistory(d, which) => self.import_device_history(&d, &which),
            Action::RemoveDevicePlaylist(d, folder, name) => {
                self.confirm = Some(Confirm::RemoveFromDevice { root: d, tracks: vec![], playlists: vec![(folder, name)] });
            }
        }
    }
}

/// The recordings in `dir`, read again at most every two seconds, not on every frame.
fn recordings_cached(ctx: &egui::Context, dir: &std::path::Path) -> std::sync::Arc<Vec<PathBuf>> {
    const KEEP: std::time::Duration = std::time::Duration::from_secs(2);
    let id = egui::Id::unique(("recordings", dir));
    let kept = ctx.data(|d| d.get_temp::<(std::time::Instant, std::sync::Arc<Vec<PathBuf>>)>(id));
    if let Some((read, files)) = kept.filter(|(read, _)| read.elapsed() < KEEP) {
        ctx.request_repaint_after(KEEP.saturating_sub(read.elapsed()));
        return files;
    }
    let files = std::sync::Arc::new(recording_files(dir));
    ctx.data_mut(|d| d.insert_temp(id, (std::time::Instant::now(), files.clone())));
    ctx.request_repaint_after(KEEP);
    files
}

fn recording_files(dir: &std::path::Path) -> Vec<PathBuf> {
    /// Into artist and album folders, and not without end in a folder that is something else.
    fn collect(dir: &std::path::Path, depth: usize, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok) {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < 2 {
                    collect(&path, depth + 1, files);
                }
            } else if path.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wav")) {
                files.push(path);
            }
        }
    }
    let mut files = vec![];
    collect(dir, 0, &mut files);
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applemusic::{AmTarget, DragAmNode, DragAmTracks};

    /// What dropping `payload` on a drive's row asks for.
    fn on_drive<T: std::any::Any + Send + Sync>(payload: T) -> Vec<Action> {
        let mut actions = vec![];
        crate::drop_at(payload, egui::pos2(60.0, 15.0), |ui| {
            let r = tree_row_ex(ui, 0, None, "USB", None, false, Sense::click());
            drop_export(ui, &r, std::path::Path::new("/usb"), &mut actions);
        });
        actions
    }

    #[test]
    fn everything_dropped_on_a_drive_is_exported() {
        let music = DragAmTracks { pids: vec!["A".into()], from: None };
        assert!(matches!(&on_drive(music)[..], [Action::AmTo(p, AmTarget::Device(_))] if p[0] == "A"));
        assert!(matches!(&on_drive(DragAmNode("P".into()))[..], [Action::AmImport(p, Some(_))] if p == "P"), "Music playlist");
        assert!(matches!(&on_drive(DragTracks(vec![7]))[..], [Action::ExportTo(_, t, None)] if t[..] == [7]), "collection tracks");
        assert!(matches!(&on_drive(DragNode(3))[..], [Action::ExportTo(_, _, Some(3))]), "collection playlist");
        assert!(matches!(&on_drive(DragBank(4))[..], [Action::ExportBankTo(_, 4)]), "hot cue bank list");
    }

    #[test]
    fn a_playlists_menu_shows_its_picture() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::test_app();
        app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
        let id = ListId::Playlist(app.lib.create_playlist("List"));
        let ctx = egui::Context::default();
        let menu = |app: &mut App| {
            let mut out = ctx.run_ui(Default::default(), |ui| app.artwork_menu(ui, id, &mut vec![]));
            out.textures_delta.clear();
            let texts = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            });
            texts.collect::<Vec<_>>()
        };
        assert_eq!(menu(&mut app), ["Add Artwork…"]);
        let file = dir.path().join("cover.png");
        image::RgbImage::new(4, 8).save(&file).unwrap();
        app.set_artwork(id, Some(&file));
        assert_eq!(menu(&mut app), ["Change Artwork…", "Delete Artwork"]);
        assert!(app.list_artwork[&app.list_artwork_path(id)].1.is_some());

        std::fs::write(&file, b"no picture").unwrap();
        app.set_artwork(id, Some(&file));
        assert!(app.status.starts_with("Can't change the artwork"));
        assert_eq!(menu(&mut app).len(), 2, "the old one stays");
        app.sidebar_action(&egui::Context::default(), Action::DeleteArtwork(id));
        assert_eq!(menu(&mut app), ["Add Artwork…"]);
    }

    #[test]
    fn collection_and_music_tracks_drop_on_a_playlist() {
        let mut app = App::test_app();
        let node = Node { id: 5, name: "List".into(), is_folder: false, smart: false, depth: 0, count: 0, open: false };
        let mut actions = vec![];
        crate::drop_at(DragTracks(vec![7]), egui::pos2(60.0, 15.0), |ui| app.node_row(ui, &node, &mut actions));
        assert!(matches!(&actions[..], [Action::AddTracks(5, t)] if t[..] == [7]), "collection tracks");
        actions.clear();
        let music = DragAmTracks { pids: vec!["A".into()], from: None };
        crate::drop_at(music, egui::pos2(60.0, 15.0), |ui| app.node_row(ui, &node, &mut actions));
        assert!(matches!(&actions[..], [Action::AmTo(p, AmTarget::Playlist(5))] if p[0] == "A"), "Music tracks");
    }

    #[test]
    fn an_explorer_folder_drops_on_playlists() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        // The section is drawn whole; the drop goes down it until it meets the title row.
        let dropped = (0..20).any(|k| {
            let mut actions = vec![];
            crate::drop_at(DragFolder("/music/set".into()), egui::pos2(60.0, 4.0 + 8.0 * k as f32), |ui| app.playlists_section(ui, &mut actions));
            matches!(&actions[..], [Action::FolderToPlaylist(d)] if d == std::path::Path::new("/music/set"))
        });
        assert!(dropped);
    }

    #[test]
    fn sort_items_asks_and_then_sorts() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::test_app();
        app.lib = rekordcraft_core::library::Library::open(dir.path()).unwrap();
        for n in ["Warm up", "Closing", "ambient"] {
            app.lib.create_playlist(n);
        }
        let names = |app: &App| app.lib.children(0).iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let ctx = egui::Context::default();
        app.sidebar_action(&ctx, Action::SortItems(0));
        assert_eq!(names(&app), ["Warm up", "Closing", "ambient"], "asked first");
        let mut events = vec![];
        for _ in 0..6 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.))),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.confirm_dialog(&ui.ctx().clone()));
            output.textures_delta.clear();
            let sort = output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Sort" => Some(t.pos + egui::vec2(4., 5.)),
                _ => None,
            });
            if let Some(pos) = sort {
                let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                let down = ctx.input(|i| i.pointer.primary_down());
                events = if down { vec![button(false)] } else { vec![egui::Event::PointerMoved(pos), button(true)] };
            }
        }
        assert_eq!(names(&app), ["ambient", "Closing", "Warm up"]);
        assert!(app.confirm.is_none());
    }


    /// Sections rekordcraft has no function for: kept in the enum for saved prefs only.
    const STUBS: [Section; 3] = [Section::Streaming, Section::CloudLibrary, Section::CloudSync];

    #[test]
    fn recordings_section_lists_wav_files() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.wav", "a.WAV", "notes.txt"] {
            std::fs::File::create(dir.path().join(name)).unwrap();
        }
        std::fs::create_dir(dir.path().join("folder.wav")).unwrap();
        assert_eq!(recording_files(dir.path()), vec![dir.path().join("a.WAV"), dir.path().join("b.wav")]);
        // Tagged recordings are in artist and album folders.
        let album = dir.path().join("artist").join("album");
        std::fs::create_dir_all(album.join("deeper")).unwrap();
        for file in [album.join("c.wav"), album.join("deeper").join("d.wav")] {
            std::fs::File::create(file).unwrap();
        }
        assert_eq!(recording_files(dir.path()).last(), Some(&dir.path().join("b.wav")));
        assert_eq!(recording_files(dir.path())[1], album.join("c.wav"));
        assert_eq!(recording_files(dir.path()).len(), 3);
        std::fs::remove_dir_all(dir.path().join("artist")).unwrap();
        assert!(recording_files(&dir.path().join("missing")).is_empty());
        let ctx = egui::Context::default();
        let first = recordings_cached(&ctx, dir.path());
        assert_eq!(first.len(), 2);
        assert!(std::sync::Arc::ptr_eq(&first, &recordings_cached(&ctx, dir.path())), "not read again on the next frame");
    }

    #[test]
    fn recordings_section_is_available() {
        assert_eq!(shown_section(Section::Recordings, &[]), Section::Recordings);
        assert_eq!(shown_section(Section::Recordings, &[Section::Recordings]), Section::Playlists);
        assert_eq!(Section::Recordings.title(), "Recordings");
    }

    #[test]
    fn local_histories_expand_by_year_and_month() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let mut app = App::test_app();
        app.lib.add_history("Older December", "2025-12-01", vec![1]);
        app.lib.add_history("November", "2026-11-23", vec![1]);
        app.lib.add_history("December early", "2026-12-03", vec![1]);
        app.lib.add_history("December first", "2026-12-23", vec![1]);
        let recent = app.lib.add_history("December latest", "2026-12-23", vec![1, 2, 3]);
        app.lib.add_history("Undated", "invalid date", vec![1]);
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(350.0, 500.0));
        let mut frame = |events| {
            let mut actions = Vec::new();
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.histories_section(ui, &mut actions));
            output.textures_delta.clear();
            (output, actions)
        };
        let find = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos),
                _ => None,
            })
        };
        let (output, _) = frame(vec![]);
        let year = find(&output, "2026").expect("year folder");
        let month = find(&output, "12").expect("month folder");
        let leaf = find(&output, "December latest").expect("history leaf");
        assert!(year.x < month.x && month.x < leaf.x);
        assert!(leaf.y < find(&output, "December first").unwrap().y);
        assert!(find(&output, "December first").unwrap().y < find(&output, "December early").unwrap().y);
        assert!(find(&output, "December early").unwrap().y < find(&output, "November").unwrap().y);
        assert!(find(&output, "November").unwrap().y < find(&output, "Older December").unwrap().y);
        assert!(find(&output, "Undated").is_some());
        assert_eq!(find(&output, "3").unwrap().y, leaf.y);
        let click = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let pos = leaf + egui::vec2(5.0, 6.0);
        frame(vec![egui::Event::PointerMoved(pos), click(pos, true)]);
        let (_, actions) = frame(vec![click(pos, false)]);
        assert!(matches!(actions.as_slice(), [Action::Select(View::History(id))] if *id == recent));
        let pos = month + egui::vec2(5.0, 6.0);
        frame(vec![egui::Event::PointerMoved(pos), click(pos, true)]);
        frame(vec![click(pos, false)]);
        let (closed, _) = frame(vec![]);
        assert!(find(&closed, "December latest").is_none());
        assert!(find(&closed, "November").is_some());
        assert!(find(&closed, "Older December").is_some());
        let pos = year + egui::vec2(5.0, 6.0);
        frame(vec![egui::Event::PointerMoved(pos), click(pos, true)]);
        frame(vec![click(pos, false)]);
        let (closed, _) = frame(vec![]);
        assert!(find(&closed, "November").is_none());
        assert!(find(&closed, "Older December").is_some());
        frame(vec![egui::Event::PointerMoved(pos), click(pos, true)]);
        frame(vec![click(pos, false)]);
        let (opened, _) = frame(vec![]);
        assert!(find(&opened, "November").is_some());
        assert!(find(&opened, "December latest").is_none());
    }

    #[test]
    fn explorer_includes_ancestors_and_preserves_direct_counts() {
        let parent = PathBuf::from("music");
        let child = parent.join("album");
        let grandchild = child.join("bonus");
        let peer = parent.join("singles");
        let rows = explorer_folders(vec![(child.clone(), 2), (grandchild.clone(), 3), (peer.clone(), 1)]);
        assert_eq!(rows, vec![(parent, 0), (child, 2), (grandchild, 3), (peer, 1)]);
    }

    #[test]
    fn strip_shows_only_working_sections() {
        for s in STUBS {
            assert!(!Section::ALL.contains(&s), "{s:?} is a stub");
        }
        assert_eq!(Section::ALL.contains(&Section::AppleMusic), cfg!(target_os = "macos"));
        assert_eq!(Section::ALL.len(), if cfg!(target_os = "macos") { 12 } else { 11 });
    }

    #[test]
    fn removed_or_hidden_section_opens_playlists() {
        assert_eq!(shown_section(Section::Streaming, &[]), Section::Playlists);
        assert_eq!(shown_section(Section::Explorer, &[Section::Explorer]), Section::Playlists);
        assert_eq!(shown_section(Section::Devices, &[Section::Recordings]), Section::Devices);
    }

    #[test]
    fn saved_apple_music_opens_it_on_macos_only() {
        let want = if cfg!(target_os = "macos") { Section::AppleMusic } else { Section::Playlists };
        assert_eq!(shown_section(Section::AppleMusic, &[]), want);
    }

    #[test]
    fn prefs_from_0_8_with_removed_sections_load() {
        let mut v = serde_json::to_value(crate::Prefs::default()).unwrap();
        v["sidebar_section"] = "Streaming".into();
        v["palette_src"] = 1.into();
        v["settings"]["hidden_sections"] = serde_json::json!(["Recordings", "Streaming"]);
        let p: crate::Prefs = serde_json::from_value(v).expect("old prefs load");
        assert_eq!(shown_section(p.sidebar_section, &p.settings.hidden_sections), Section::Playlists);
    }
}

#[test]
fn audit_device_collection_roundtrip() {
    let mut app = App::test_app();
    let drive = std::path::PathBuf::from("drive");
    app.devices = vec![std::path::PathBuf::from("other"), drive.clone()];
    app.view = View::Device(drive.clone());
    app.prefs.sidebar_section = Section::Devices;
    let ctx = egui::Context::default();
    for section in [Section::Collection, Section::Devices] {
        let hidden = app.hidden_sections();
        let row = Section::ALL.iter().filter(|s| !hidden.contains(s)).position(|s| *s == section).unwrap();
        let pos = egui::pos2(16.5, 13.5 + row as f32 * STRIP_PITCH);
        for pressed in [false, true, false] {
            let input = egui::RawInput {
                events: vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
                }],
                ..Default::default()
            };
            ctx.run_ui(input, |ui| app.strip_buttons(ui, ui.max_rect())).textures_delta.clear();
        }
        assert!(app.prefs.sidebar_section == section);
        assert!(app.view == if section == Section::Collection { View::Collection } else { View::Device(drive.clone()) });
    }
}
