//! Shortcuts of the tree (rekordbox's manual, p. 10): a column of eight at the left of the
//! browser. › over the tree shows it; a folder, playlist or other row of the tree dropped on a
//! place makes a shortcut there.

use crate::bank_ui::{BankTree, DragBank};
use crate::related::DragRelated;
use crate::sidebar::{Action, Section};
use crate::{theme, App, Category, DragFolder, DragNode, DragTracks, View};
use eframe::egui::{self, Color32, Sense};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const COUNT: usize = 8;
pub const WIDTH: f32 = 78.0;
const ROW_H: f32 = 21.0;
const TEXT_X: f32 = 22.0;
/// rekordbox's words.
const TIP: &str = "Tree Shortcut:\nYou can create shortcuts to a playlist or a folder in the Tree View.";

/// What a shortcut leads to.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Target {
    Section(Section),
    /// A node of Collection, or one of its values.
    Category(Category, Option<String>),
    Playlist(u32),
    Bank(u32),
    History(u32),
    Folder(PathBuf),
    Related(String),
    Drive(PathBuf),
}

/// The name is kept for when what it leads to is not there (a drive taken out).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Shortcut {
    pub to: Target,
    pub name: String,
}

/// rekordbox's first ones: Collection, the Music library and Devices, at the bottom.
pub fn defaults() -> Vec<Option<Shortcut>> {
    let mut out = vec![None; COUNT];
    for (k, s) in [(5, Section::Collection), (6, Section::AppleMusic), (7, Section::Devices)] {
        if Section::ALL.contains(&s) {
            out[k] = Some(Shortcut { to: Target::Section(s), name: s.title().into() });
        }
    }
    out
}

/// A row of the tree that is dragged for nothing else than a shortcut.
pub struct DragTree(pub Target);
/// A shortcut on its way to another place.
struct DragShortcut(usize);

/// The tree's row `r` can be dragged onto the shortcuts.
pub(crate) fn drag(r: &egui::Response, to: Target) {
    let r = r.interact(Sense::drag());
    if r.drag_started() {
        r.dnd_set_drag_payload(DragTree(to));
    }
}

/// What of the tree is dragged over `r`, and whether it was let go there.
fn tree_drop(r: &egui::Response) -> Option<(Target, bool)> {
    let to = if let Some(d) = r.dnd_hover_payload::<DragTree>() {
        d.0.clone()
    } else if let Some(d) = r.dnd_hover_payload::<DragNode>() {
        Target::Playlist(d.0)
    } else if let Some(d) = r.dnd_hover_payload::<DragBank>() {
        Target::Bank(d.0)
    } else if let Some(d) = r.dnd_hover_payload::<DragFolder>() {
        Target::Folder(d.0.clone())
    } else {
        Target::Related(r.dnd_hover_payload::<DragRelated>()?.0.clone())
    };
    Some((to, r.ctx.input(|i| i.pointer.any_released())))
}

impl App {
    /// The name of what `to` leads to, and whether it is a folder; none while it is not there.
    fn shortcut_name(&self, to: &Target) -> Option<(String, bool)> {
        match to {
            Target::Section(s) => (Section::ALL.contains(s) && !self.prefs.settings.hidden_sections.contains(s)).then(|| (s.title().into(), *s != Section::Collection)),
            Target::Category(c, None) => Some((c.name().into(), false)),
            Target::Category(c, Some(v)) => Some((format!("{}-{}", c.name(), if v.is_empty() { "(none)" } else { v }), false)),
            Target::Playlist(id) => self.lib.playlists.iter().find(|p| p.id == *id).map(|p| (p.name.clone(), p.is_folder)),
            Target::Bank(id) => self.lib.hot_cue_banks.iter().find(|b| b.id == *id && self.prefs.settings.hot_cue_bank_lists).map(|b| (b.name.clone(), b.is_folder)),
            Target::History(id) => self.lib.history.iter().find(|h| h.id == *id).map(|h| (h.name.clone(), false)),
            Target::Folder(d) => {
                let there = self.lib.tracks.iter().any(|t| t.path.starts_with(d));
                there.then(|| (d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned()), true))
            }
            Target::Related(id) => self.prefs.related_lists.iter().find(|l| l.id == *id).map(|l| (l.name.clone(), l.folder)),
            Target::Drive(d) => self.devices.contains(d).then(|| (crate::device::device_name(d), true)),
        }
    }

    /// Put `to` in place `k`, over what is there, or in the first empty one.
    pub(crate) fn add_shortcut(&mut self, k: Option<usize>, to: Target) {
        self.prefs.shortcuts.resize(COUNT, None);
        let Some(k) = k.or_else(|| self.prefs.shortcuts.iter().position(|s| s.is_none())) else { return };
        let Some((name, _)) = self.shortcut_name(&to) else { return };
        if self.protected() {
            return;
        }
        self.prefs.shortcuts[k] = Some(Shortcut { to, name });
        self.save_prefs();
    }

    /// "Add To Shortcut" in a menu of the tree; grey when all places are taken.
    pub(crate) fn shortcut_item(&self, ui: &mut egui::Ui, to: Target, actions: &mut Vec<Action>) {
        let free = self.prefs.shortcuts.len() < COUNT || self.prefs.shortcuts.iter().any(|s| s.is_none());
        if ui.add_enabled(free, egui::Button::new("Add To Shortcut")).clicked() {
            actions.push(Action::AddShortcut(to));
            ui.close();
        }
    }

    pub(crate) fn toggle_shortcuts(&mut self) {
        self.prefs.shortcuts_open ^= true;
        self.save_prefs();
    }

    /// Select in the tree what shortcut `k` leads to, and show it in the list.
    pub(crate) fn open_shortcut(&mut self, k: usize) {
        let Some(Some(s)) = self.prefs.shortcuts.get(k).cloned() else { return };
        if self.shortcut_name(&s.to).is_none() {
            self.status = format!("{} is not there now", s.name);
            return;
        }
        let ctx = self.ctx.clone();
        let open = |id: egui::Id| ctx.data_mut(|d| d.insert_persisted(id, true));
        let (section, view) = match s.to {
            Target::Section(s) => return self.open_section(s),
            Target::Category(c, v) => {
                if v.is_some() {
                    open(egui::Id::unique(("cat-open", c.name())));
                }
                (Section::Collection, View::Category(c, v))
            }
            Target::Playlist(id) => {
                open(crate::sidebar::section_open_id("playlists"));
                let mut at = id;
                while let Some(p) = self.lib.playlists.iter().find(|p| p.id == at && p.parent != 0) {
                    at = p.parent;
                    open(crate::sidebar::open_id(at));
                }
                (Section::Playlists, View::Playlist(id))
            }
            Target::Bank(id) => {
                open(crate::sidebar::section_open_id("banks"));
                let folder = self.lib.hot_cue_banks.iter().any(|b| b.id == id && b.is_folder);
                let mut at = id;
                if folder {
                    open(crate::bank_ui::bank_open_id(id));
                }
                while let Some(b) = self.lib.hot_cue_banks.iter().find(|b| b.id == at && b.parent != 0) {
                    at = b.parent;
                    open(crate::bank_ui::bank_open_id(at));
                }
                (Section::Playlists, if folder { self.view.clone() } else { View::Bank(id) })
            }
            Target::History(id) => (Section::Histories, View::History(id)),
            Target::Folder(d) => {
                for up in d.ancestors().skip(1) {
                    open(egui::Id::unique(("explorer-open", up)));
                }
                (Section::Explorer, View::Folder(d))
            }
            Target::Related(id) => {
                let folder = self.prefs.related_lists.iter().any(|l| l.id == id && l.folder);
                if folder {
                    open(crate::related::folder_open_id(&id));
                }
                let mut at = id.clone();
                while let Some(l) = self.prefs.related_lists.iter().find(|l| l.id == at && !l.parent.is_empty()) {
                    at = l.parent.clone();
                    open(crate::related::folder_open_id(&at));
                }
                (Section::Related, if folder { self.view.clone() } else { View::Related(id) })
            }
            Target::Drive(d) => {
                self.device_cache(&d).node = crate::DevNode::Settings;
                (Section::Devices, View::Device(d))
            }
        };
        // Its row comes into view, not hidden by a search or the Column View.
        ctx.data_mut(|d| {
            d.remove::<String>(egui::Id::unique("tree-query"));
            d.insert_temp(crate::sidebar::reveal_id(), true);
        });
        self.renaming = None;
        self.prefs.column_view = false;
        self.prefs.sidebar_section = section;
        self.prefs.tree_collapsed = false;
        self.set_view(view);
        self.save_prefs();
    }

    /// The playlist by hand that shortcut `k` leads to.
    pub(crate) fn shortcut_playlist(&self, k: usize) -> Option<u32> {
        let Some(Some(Shortcut { to: Target::Playlist(id), .. })) = self.prefs.shortcuts.get(k) else { return None };
        self.lib.playlists.iter().any(|p| p.id == *id && p.editable()).then_some(*id)
    }

    pub(crate) fn shortcuts_ui(&mut self, ui: &mut egui::Ui) {
        self.prefs.shortcuts.resize(COUNT, None);
        let full = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(full);
        ui.painter().rect_filled(full, 0.0, Color32::from_gray(0x06));
        let mut actions = Vec::new();
        for k in 0..COUNT {
            let r = egui::Rect::from_min_size(full.min + egui::vec2(0.0, k as f32 * ROW_H), egui::vec2(full.width(), ROW_H));
            self.shortcut_row(ui, r, k, &mut actions);
        }
        for a in actions {
            self.sidebar_action(ui.ctx(), a);
        }
    }

    fn shortcut_row(&mut self, ui: &mut egui::Ui, r: egui::Rect, k: usize, actions: &mut Vec<Action>) {
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        p.hline(r.x_range(), r.bottom() - 0.5, egui::Stroke::new(1.0, Color32::from_gray(0x30)));
        let resp = ui.interact(r, ui.scope_id().with(("shortcut", k)), Sense::click_and_drag());
        let mark = |r: egui::Rect| {
            p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
        };

        // Another shortcut goes between two.
        if let Some(from) = resp.dnd_hover_payload::<DragShortcut>() {
            let below = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| p.y > r.center().y);
            p.hline(r.x_range(), if below { r.bottom() - 1.0 } else { r.top() + 1.0 }, egui::Stroke::new(2.0, theme::ACCENT));
            if crate::dropped_on::<DragShortcut>(&resp).is_some() {
                let at = k + usize::from(below);
                let s = self.prefs.shortcuts.remove(from.0);
                self.prefs.shortcuts.insert(if at > from.0 { at - 1 } else { at }, s);
                self.save_prefs();
                return;
            }
        }
        if let Some((to, dropped)) = tree_drop(&resp) {
            mark(r);
            if dropped {
                egui::DragAndDrop::clear_payload(ui.ctx());
                self.add_shortcut(Some(k), to);
            }
        }

        let Some(s) = self.prefs.shortcuts[k].clone() else {
            resp.on_hover_text(TIP);
            return;
        };
        let known = self.shortcut_name(&s.to);
        let missing = known.is_none();
        let (name, folder) = known.unwrap_or((s.name.clone(), false));
        if name != s.name {
            // Renamed in the tree.
            self.prefs.shortcuts[k] = Some(Shortcut { name: name.clone(), ..s.clone() });
        }
        if resp.drag_started() {
            resp.dnd_set_drag_payload(DragShortcut(k));
        }
        let color = Color32::from_gray(if missing { 0x5a } else if resp.hovered() { 0xff } else { 0xa8 });
        let c = egui::pos2(r.left() + 11.0, r.center().y);
        if missing {
            // An exclamation mark in a box.
            p.rect_filled(egui::Rect::from_center_size(c, egui::vec2(11.0, 11.0)), 1.0, Color32::from_gray(0xa8));
            p.text(c, egui::Align2::CENTER_CENTER, "!", theme::bold(10.0), Color32::BLACK);
        } else if folder {
            p.rect_filled(egui::Rect::from_min_max(c + egui::vec2(-6.0, -4.5), c + egui::vec2(-0.5, 0.0)), 1.0, color);
            p.rect_filled(egui::Rect::from_min_max(c + egui::vec2(-6.0, -3.0), c + egui::vec2(6.0, 4.5)), 1.0, color);
        }
        p.text(egui::pos2(r.left() + TEXT_X, r.center().y), egui::Align2::LEFT_CENTER, &name, egui::FontId::proportional(12.0), color);

        // Tracks dropped on a playlist or a bank list join it.
        let playlist = self.shortcut_playlist(k);
        let bank = match s.to {
            Target::Bank(id) => self.lib.hot_cue_banks.iter().any(|b| b.id == id && !b.is_folder).then_some(id),
            _ => None,
        };
        let music = playlist.is_some() && resp.dnd_hover_payload::<crate::applemusic::DragAmTracks>().is_some();
        if music || ((playlist.is_some() || bank.is_some()) && resp.dnd_hover_payload::<DragTracks>().is_some()) {
            mark(r);
        }
        if let Some(id) = playlist {
            if let Some(t) = crate::dropped_on::<DragTracks>(&resp) {
                actions.push(Action::AddTracks(id, t.0.clone()));
            }
            if let Some(t) = crate::dropped_on::<crate::applemusic::DragAmTracks>(&resp) {
                actions.push(Action::AmTo(t.pids.clone(), crate::applemusic::AmTarget::Playlist(id)));
            }
        } else if let Some(id) = bank {
            if let Some(t) = crate::dropped_on::<DragTracks>(&resp) {
                actions.push(Action::Bank(BankTree::Add(id, t.0.clone())));
            }
        }
        resp.context_menu(|ui| {
            theme::rb_menu_style(ui);
            if ui.button("Delete Shortcut").clicked() {
                self.prefs.shortcuts[k] = None;
                self.save_prefs();
                ui.close();
            }
        });
        if resp.clicked() {
            self.open_shortcut(k);
        }
        resp.on_hover_text(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::{Library, Track};

    fn app(dir: &std::path::Path) -> App {
        let mut app = App::test_app();
        app.lib = Library::open(dir).unwrap();
        app
    }

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH, 400.0))), events, ..Default::default() };
        ctx.run_ui(input, |ui| app.shortcuts_ui(ui)).textures_delta.clear();
    }

    fn button(k: f32, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at(k), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    /// The middle of place `k`.
    fn at(k: f32) -> egui::Pos2 {
        egui::pos2(40.0, (k + 0.5) * ROW_H)
    }

    /// Let `payload` go over place `k`.
    fn drop_on<T: std::any::Any + Send + Sync>(app: &mut App, ctx: &egui::Context, k: f32, payload: T) {
        frame(app, ctx, vec![egui::Event::PointerMoved(at(k)), button(k, true)]);
        egui::DragAndDrop::set_payload(ctx, payload);
        frame(app, ctx, vec![egui::Event::PointerMoved(at(k) + egui::vec2(1.0, 0.0))]);
        frame(app, ctx, vec![button(k, false)]);
        egui::DragAndDrop::clear_payload(ctx);
        frame(app, ctx, vec![]);
    }

    fn places(app: &App) -> Vec<Option<Target>> {
        app.prefs.shortcuts.iter().map(|s| s.as_ref().map(|s| s.to.clone())).collect()
    }

    #[test]
    fn what_is_dropped_becomes_a_shortcut_and_tracks_join_its_playlist() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = (app(dir.path()), egui::Context::default());
        app.lib.tracks = vec![Track { id: 7, ..Default::default() }];
        let list = app.lib.create_playlist("List");
        assert_eq!(app.prefs.shortcuts[5].as_ref().unwrap().name, "Collection");

        drop_on(&mut app, &ctx, 1.0, DragNode(list));
        assert_eq!(places(&app)[1], Some(Target::Playlist(list)));
        drop_on(&mut app, &ctx, 1.0, DragTracks(vec![7]));
        assert_eq!(app.lib.playlist_mut(list).unwrap().track_ids, [7]);
        // Over another: it is replaced.
        drop_on(&mut app, &ctx, 5.0, DragTree(Target::Category(Category::Genre, Some("House".into()))));
        assert_eq!(app.prefs.shortcuts[5].as_ref().unwrap().name, "Genre-House");

        app.prefs.settings.library_protection = true;
        drop_on(&mut app, &ctx, 0.0, DragNode(list));
        assert_eq!(places(&app)[0], None, "not under Library Protection");
    }

    #[test]
    fn a_shortcut_moves_and_opens_its_playlist_in_the_tree() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = (app(dir.path()), egui::Context::default());
        let folder = app.lib.create_node("Sets", 0, true);
        let list = app.lib.create_node("Friday", folder, false);
        app.prefs.shortcuts = vec![None; COUNT];
        app.add_shortcut(None, Target::Playlist(list));
        app.add_shortcut(None, Target::Section(Section::Histories));
        let histories = Some(Target::Section(Section::Histories));
        // To under the fourth, then back over the first.
        drop_on(&mut app, &ctx, 3.3, DragShortcut(0));
        assert_eq!((&places(&app)[0], &places(&app)[3]), (&histories, &Some(Target::Playlist(list))));
        drop_on(&mut app, &ctx, -0.3, DragShortcut(3));
        assert_eq!((&places(&app)[0], &places(&app)[1]), (&Some(Target::Playlist(list)), &histories));

        app.ctx.data_mut(|d| d.insert_persisted(crate::sidebar::open_id(folder), false));
        app.prefs.sidebar_section = Section::Devices;
        frame(&mut app, &ctx, vec![egui::Event::PointerMoved(at(0.0))]);
        frame(&mut app, &ctx, vec![button(0.0, true)]);
        frame(&mut app, &ctx, vec![button(0.0, false)]);
        assert!(app.view == View::Playlist(list) && app.prefs.sidebar_section == Section::Playlists);
        assert_eq!(app.ctx.data_mut(|d| d.get_persisted(crate::sidebar::open_id(folder))), Some(true), "its folder is open");

        // Deleted in the tree: the shortcut stays and leads nowhere.
        app.lib.playlists.retain(|p| p.id != list);
        app.view = View::Collection;
        app.open_shortcut(0);
        assert!(app.view == View::Collection && app.status == "Friday is not there now");
        // Kept in the settings.
        let text = serde_json::to_string(&app.prefs).unwrap();
        let back: crate::Prefs = serde_json::from_str(&text).unwrap();
        assert_eq!(back.shortcuts, app.prefs.shortcuts);
    }

    /// With the mouse, in the whole browser: the Playlists row of the tree onto the first place.
    #[test]
    fn a_row_is_dragged_out_of_the_tree() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx) = (app(dir.path()), egui::Context::default());
        app.prefs.shortcuts_open = true;
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 600.0))), events, ..Default::default() };
            ctx.run_ui(input, |ui| app.browser_area(ui)).textures_delta.clear();
        };
        run(&mut app, vec![]);
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let to = (0..60).map(|k| egui::pos2(40.0, k as f32 * 10.0));
        let mut found = false;
        for y in (20..200).step_by(8) {
            let from = egui::pos2(200.0, y as f32);
            for end in to.clone().take(4) {
                run(&mut app, vec![egui::Event::PointerMoved(from)]);
                run(&mut app, vec![press(from, true)]);
                run(&mut app, vec![egui::Event::PointerMoved(from - egui::vec2(30.0, 0.0))]);
                run(&mut app, vec![egui::Event::PointerMoved(end)]);
                run(&mut app, vec![press(end, false)]);
                run(&mut app, vec![]);
                found |= places(&app)[0] == Some(Target::Section(Section::Playlists));
            }
        }
        assert!(found, "{:?}", places(&app));
    }
}
