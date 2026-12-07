//! The macOS menu bar, laid out as rekordbox's: rekordcraft, File, View, Track, Playlist and
//! Help. Items run the same actions as the buttons and right-click menus in the window.

use crate::browser::RowAction;
use crate::deck::PlayerLayout;
use crate::sidebar::Action;
use crate::{App, View};
use eframe::egui;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use std::sync::mpsc::{channel, Receiver};

/// What a menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmd {
    Preferences,
    ImportTracks,
    ImportFolder,
    ImportXml,
    MissingTracks,
    RelocateMissing,
    RelocateFromFolder,
    Duplicates,
    BackupLibrary,
    RestoreLibrary,
    ShowBackups,
    AnalyzeAll,
    SyncDevice,
    Layout(PlayerLayout),
    MyTagPanel,
    RelatedPanel,
    SubBrowser,
    TrackInfo,
    AnalyzeTrack,
    LockAnalysis,
    ReloadTag,
    ExportTrack,
    RemoveFromCollection,
    ShowInFinder,
    Relocate,
    ExportPlaylist,
    NewPlaylist,
    NewSmart,
    NewFolder,
    DeletePlaylist,
    Keyboard,
    Website,
}

const LAYOUTS: [(PlayerLayout, &str); 4] =
    [(PlayerLayout::One, "1 PLAYER"), (PlayerLayout::Two, "2 PLAYER"), (PlayerLayout::Simple, "Simple Player"), (PlayerLayout::FullBrowser, "Full Browser")];

/// The menu bar and the items whose state follows the app.
pub struct MenuBar {
    _menu: Menu,
    rx: Receiver<String>,
    items: Vec<(String, Cmd)>,
    layouts: Vec<(PlayerLayout, CheckMenuItem)>,
    my_tag: CheckMenuItem,
    related: CheckMenuItem,
    sub_browser: CheckMenuItem,
    /// Items that need a selected track, a playlist, or a device.
    track_items: Vec<MenuItem>,
    playlist_items: Vec<MenuItem>,
    device_items: Vec<MenuItem>,
}

impl MenuBar {
    /// Build the menu bar and put it on the app (call on the main thread once the app runs).
    pub fn install(ctx: &egui::Context) -> Option<MenuBar> {
        let (tx, rx) = channel();
        let repaint = ctx.clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let _ = tx.send(e.id().0.clone());
            repaint.request_repaint();
        }));
        let mut items = Vec::new();
        let mut item = |label: &str, cmd: Cmd, key: Option<Accelerator>| {
            let i = MenuItem::new(label, true, key);
            items.push((i.id().0.clone(), cmd));
            i
        };
        let cmd_key = |c: Code| Some(Accelerator::new(Some(Modifiers::SUPER), c));

        let app = Submenu::new("rekordcraft", true);
        let about = AboutMetadata { name: Some("rekordcraft".into()), version: Some(env!("CARGO_PKG_VERSION").into()), ..Default::default() };
        let prefs = item("Preferences…", Cmd::Preferences, cmd_key(Code::Comma));
        app.append_items(&[
            &PredefinedMenuItem::about(Some("About rekordcraft"), Some(about)),
            &PredefinedMenuItem::separator(),
            &prefs,
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::services(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some("Hide rekordcraft")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(Some("Quit rekordcraft")),
        ])
        .ok()?;

        let file = Submenu::new("File", true);
        let import = Submenu::with_items(
            "Import",
            true,
            &[
                &item("Import Track…", Cmd::ImportTracks, None),
                &item("Import Folder…", Cmd::ImportFolder, None),
                &item("Import rekordbox xml…", Cmd::ImportXml, None),
            ],
        )
        .ok()?;
        let library = Submenu::with_items(
            "Library",
            true,
            &[
                &item("Backup Library", Cmd::BackupLibrary, None),
                &item("Restore Library…", Cmd::RestoreLibrary, None),
                &item("Show Backups in Finder", Cmd::ShowBackups, None),
            ],
        )
        .ok()?;
        let sync = item("Sync Device with Playlists…", Cmd::SyncDevice, None);
        file.append_items(&[
            &import,
            &PredefinedMenuItem::separator(),
            &item("Manage Missing Tracks", Cmd::MissingTracks, None),
            &item("Relocate Missing Tracks", Cmd::RelocateMissing, None),
            &item("Relocate Missing Tracks from Folder…", Cmd::RelocateFromFolder, None),
            &item("Display Duplicates", Cmd::Duplicates, None),
            &PredefinedMenuItem::separator(),
            &library,
            &PredefinedMenuItem::separator(),
            &item("Analyze All Tracks", Cmd::AnalyzeAll, None),
            &sync,
        ])
        .ok()?;

        let view = Submenu::new("View", true);
        view.append(&PredefinedMenuItem::fullscreen(Some("Full Screen"))).ok()?;
        view.append(&PredefinedMenuItem::separator()).ok()?;
        let mut layouts = Vec::new();
        for (l, name) in LAYOUTS {
            let c = CheckMenuItem::new(name, true, false, None);
            items.push((c.id().0.clone(), Cmd::Layout(l)));
            view.append(&c).ok()?;
            layouts.push((l, c));
        }
        view.append(&PredefinedMenuItem::separator()).ok()?;
        let check = |items: &mut Vec<(String, Cmd)>, label: &str, cmd: Cmd| {
            let c = CheckMenuItem::new(label, true, false, None);
            items.push((c.id().0.clone(), cmd));
            c
        };
        let my_tag = check(&mut items, "My Tag Panel", Cmd::MyTagPanel);
        let related = check(&mut items, "\"Related Tracks\" Panel", Cmd::RelatedPanel);
        let sub_browser = check(&mut items, "Sub Browser", Cmd::SubBrowser);
        view.append_items(&[&my_tag, &related, &sub_browser]).ok()?;

        let mut item = |label: &str, cmd: Cmd, key: Option<Accelerator>| {
            let i = MenuItem::new(label, true, key);
            items.push((i.id().0.clone(), cmd));
            i
        };
        let track = Submenu::new("Track", true);
        let track_items = vec![
            item("Track Information…", Cmd::TrackInfo, None),
            item("Analyze Track", Cmd::AnalyzeTrack, None),
            item("Lock / Unlock Analysis", Cmd::LockAnalysis, None),
            item("Reload Tag", Cmd::ReloadTag, None),
            item("Export Track", Cmd::ExportTrack, None),
            item("Remove from Collection…", Cmd::RemoveFromCollection, None),
            item("Show in Finder", Cmd::ShowInFinder, None),
            item("Relocate…", Cmd::Relocate, None),
        ];
        track.append(&item("Import to Collection…", Cmd::ImportTracks, None)).ok()?;
        track.append(&PredefinedMenuItem::separator()).ok()?;
        for i in &track_items {
            track.append(i).ok()?;
        }
        track.append(&item("Auto Relocate", Cmd::RelocateMissing, None)).ok()?;

        let playlist = Submenu::new("Playlist", true);
        let export_pl = item("Export Playlist", Cmd::ExportPlaylist, None);
        let delete_pl = item("Delete Playlist…", Cmd::DeletePlaylist, None);
        playlist
            .append_items(&[
                &export_pl,
                &PredefinedMenuItem::separator(),
                &item("Create New Playlist", Cmd::NewPlaylist, None),
                &item("Create New Intelligent Playlist", Cmd::NewSmart, None),
                &item("Create New Folder", Cmd::NewFolder, None),
                &PredefinedMenuItem::separator(),
                &delete_pl,
            ])
            .ok()?;

        let help = Submenu::new("Help", true);
        help.append_items(&[&item("Keyboard Shortcuts", Cmd::Keyboard, None), &item("rekordcraft on GitHub", Cmd::Website, None)]).ok()?;

        let menu = Menu::new();
        menu.append_items(&[&app, &file, &view, &track, &playlist, &help]).ok()?;
        #[cfg(target_os = "macos")]
        {
            menu.init_for_nsapp();
            help.set_as_help_menu_for_nsapp();
        }
        Some(MenuBar {
            _menu: menu,
            rx,
            items,
            layouts,
            my_tag,
            related,
            sub_browser,
            track_items,
            playlist_items: vec![export_pl, delete_pl],
            device_items: vec![sync],
        })
    }

    fn take(&self) -> Vec<Cmd> {
        self.rx.try_iter().filter_map(|id| self.items.iter().find(|(i, _)| *i == id).map(|(_, c)| *c)).collect()
    }
}

impl App {
    /// Run what was chosen in the menu bar, and keep its ticks and greyed items current.
    pub fn menu_bar(&mut self, ctx: &egui::Context) {
        let Some(bar) = self.menubar.as_ref() else { return };
        let cmds = bar.take();
        for c in cmds {
            self.run_menu(ctx, c);
        }
        let Some(bar) = self.menubar.as_ref() else { return };
        for (l, c) in &bar.layouts {
            c.set_checked(self.prefs.player_layout == *l);
        }
        bar.my_tag.set_checked(self.prefs.my_tag_panel);
        bar.related.set_checked(self.prefs.related_panel);
        bar.sub_browser.set_checked(self.prefs.sub_browser);
        let has_selection = !self.selection.is_empty();
        for i in &bar.track_items {
            i.set_enabled(has_selection);
        }
        let has_playlist = matches!(self.view, View::Playlist(_));
        for i in &bar.playlist_items {
            i.set_enabled(has_playlist);
        }
        let can_export = self.target_device.is_some() && !self.jobs.busy();
        for i in &bar.device_items {
            i.set_enabled(can_export);
        }
    }

    fn run_menu(&mut self, ctx: &egui::Context, c: Cmd) {
        let rows = self.visible_tracks();
        let playlist = self.current_playlist();
        let row = |app: &mut App, a: RowAction| app.apply_row_action(a, &rows, playlist);
        let first = self.selection.iter().next().copied();
        match c {
            Cmd::Preferences => self.open_preferences(),
            Cmd::Keyboard => {
                self.open_preferences();
                self.prefs_cat = 4;
                self.prefs_tab = 0;
            }
            Cmd::Website => {
                let _ = std::process::Command::new("open").arg("https://github.com/dan1luv/rekordcraft").spawn();
            }
            Cmd::ImportTracks => {
                let picked = rfd::FileDialog::new().add_filter("Audio", &rekordcraft_core::library::AUDIO_EXTENSIONS).pick_files();
                self.import(picked.unwrap_or_default());
            }
            Cmd::ImportFolder => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.import(vec![dir]);
                }
            }
            Cmd::ImportXml => {
                if let Some(f) = rfd::FileDialog::new().add_filter("rekordbox xml", &["xml"]).pick_file() {
                    self.import_rekordbox(&f);
                }
            }
            Cmd::MissingTracks => {
                self.refresh_missing();
                self.status = format!("{} missing track(s)", self.missing.len());
                self.set_view(View::Missing);
            }
            Cmd::RelocateMissing => self.relocate(self.prefs.settings.relocate_folders.clone()),
            Cmd::RelocateFromFolder => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.relocate(vec![dir]);
                }
            }
            Cmd::Duplicates => {
                self.dupes = self.lib.duplicates();
                self.status = format!("{} group(s) of duplicates", self.dupes.len());
                self.set_view(View::Duplicates);
            }
            Cmd::BackupLibrary => {
                self.save();
                self.status = match self.lib.backup(crate::BACKUPS_KEPT) {
                    Ok(p) => format!("Backed up to {}", p.display()),
                    Err(e) => format!("Backup failed: {e:#}"),
                };
            }
            Cmd::RestoreLibrary => {
                let _ = std::fs::create_dir_all(self.lib.backup_dir());
                if let Some(dir) = rfd::FileDialog::new().set_directory(self.lib.backup_dir()).set_title("Choose a backup to restore").pick_folder() {
                    self.confirm = Some(crate::Confirm::Restore(dir));
                }
            }
            Cmd::ShowBackups => {
                let _ = std::fs::create_dir_all(self.lib.backup_dir());
                let _ = std::process::Command::new("open").arg(self.lib.backup_dir()).spawn();
            }
            Cmd::AnalyzeAll => {
                let ids: Vec<u32> = self.lib.tracks.iter().filter(|t| !t.analyzed).map(|t| t.id).collect();
                if ids.is_empty() {
                    self.status = "All tracks are analyzed".into();
                } else {
                    self.analyze(ids);
                }
            }
            Cmd::SyncDevice => self.ask_sync(),
            Cmd::Layout(l) => {
                self.set_player_layout(l);
                self.save_prefs();
            }
            Cmd::MyTagPanel => {
                self.prefs.my_tag_panel = !self.prefs.my_tag_panel;
                self.save_prefs();
            }
            Cmd::RelatedPanel => {
                self.prefs.related_panel = !self.prefs.related_panel;
                self.save_prefs();
            }
            Cmd::SubBrowser => {
                self.prefs.sub_browser = !self.prefs.sub_browser;
                self.save_prefs();
            }
            Cmd::TrackInfo => row(self, RowAction::Info),
            Cmd::AnalyzeTrack => row(self, RowAction::Analyze),
            Cmd::ExportTrack => {
                if let Some(d) = self.target_device.clone().or_else(|| self.devices.first().cloned()) {
                    row(self, RowAction::Export(d));
                }
            }
            Cmd::RemoveFromCollection => row(self, RowAction::RemoveFromCollection),
            Cmd::ShowInFinder => row(self, RowAction::Reveal),
            Cmd::Relocate => {
                if let Some(id) = first {
                    row(self, RowAction::Relocate(id));
                }
            }
            Cmd::LockAnalysis => {
                let ids: Vec<u32> = self.selection.iter().copied().collect();
                let lock = !ids.iter().filter_map(|id| self.lib.track(*id)).all(|t| t.grid_locked);
                for id in &ids {
                    if let Some(t) = self.lib.track_mut(*id) {
                        t.grid_locked = lock;
                    }
                }
                self.status = format!("{} the analysis of {} track(s)", if lock { "Locked" } else { "Unlocked" }, ids.len());
                self.save();
            }
            Cmd::ReloadTag => {
                let ids: Vec<u32> = self.selection.iter().copied().collect();
                let mut n = 0;
                for id in &ids {
                    let Some(t) = self.lib.track_mut(*id) else { continue };
                    if !t.path.is_file() {
                        continue;
                    }
                    let f = rekordcraft_core::library::read_tags(&t.path);
                    t.title = f.title;
                    t.artist = f.artist;
                    t.album = f.album;
                    t.album_artist = f.album_artist;
                    t.genre = f.genre;
                    t.label = f.label;
                    t.remixer = f.remixer;
                    t.composer = f.composer;
                    t.original_artist = f.original_artist;
                    t.comment = f.comment;
                    t.isrc = f.isrc;
                    t.year = f.year;
                    t.track_number = f.track_number;
                    t.disc_number = f.disc_number;
                    if !f.key.is_empty() {
                        t.key = f.key;
                    }
                    t.file_size = f.file_size;
                    n += 1;
                }
                for id in &ids {
                    self.lib.refresh_artwork(*id);
                    self.artwork.remove(id);
                }
                self.status = format!("Reloaded the tags of {n} track(s)");
                self.save();
            }
            Cmd::ExportPlaylist => {
                if let View::Playlist(pid) = self.view {
                    self.sidebar_action(ctx, Action::Export(pid));
                }
            }
            Cmd::NewPlaylist | Cmd::NewFolder => {
                // Inside the open folder, or next to the open playlist.
                let parent = match self.view {
                    View::Playlist(id) => self.lib.playlists.iter().find(|p| p.id == id).map_or(0, |p| if p.is_folder { p.id } else { p.parent }),
                    _ => 0,
                };
                self.sidebar_action(ctx, Action::NewNode { parent, folder: c == Cmd::NewFolder });
            }
            Cmd::NewSmart => self.sidebar_action(ctx, Action::NewSmart(0)),
            Cmd::DeletePlaylist => {
                if let View::Playlist(pid) = self.view {
                    self.sidebar_action(ctx, Action::Delete(pid));
                }
            }
        }
    }
}
