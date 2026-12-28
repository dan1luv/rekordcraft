//! The menu bar, laid out as rekordbox's: rekordcraft, File, View, Track, Playlist and Help.
//! On macOS it is the system menu bar; on Windows it sits in the window, with Preferences and
//! Exit under File and About under Help, as Windows apps have them. Items run the same actions as the buttons and right-click menus in the window.

use crate::playlist_files::Format;
use crate::browser::{RowAction, Side};
use crate::deck::PlayerLayout;
use crate::sidebar::Action;
use crate::{App, View};
use eframe::egui;
use muda::accelerator::{Accelerator, Code, CMD_OR_CTRL};
use muda::{AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use std::sync::mpsc::{channel, Receiver};

/// What a menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cmd {
    Preferences,
    ImportRekordbox,
    /// Windows: the window's own Full Screen and Exit (macOS has system items for both).
    #[cfg_attr(not(windows), allow(dead_code))]
    FullScreen,
    #[cfg_attr(not(windows), allow(dead_code))]
    Quit,
    ImportTracks,
    ImportToCollection,
    ImportFolder,
    ImportPlaylist,
    MissingTracks,
    RelocateMissing,
    Duplicates,
    BackupLibrary,
    RestoreLibrary,
    ShowBackups,
    ExportXml,
    Layout(PlayerLayout),
    /// PERFORMANCE's layouts: four decks, vertical; `None` for Browse.
    PerfLayout(Option<(bool, bool)>),
    PadsAndPlatters,
    Appearance(bool),
    Side(Side),
    /// The sub browser beside the list (true) or under it (false).
    SubBrowser(bool),
    SplitScreen,
    AnalyzeTrack,
    LockAnalysis(bool),
    ReloadTag,
    ItunesInfo,
    AddTo(u32),
    /// Export the selected tracks to this device (an index into the app's devices).
    ExportTo(usize),
    RemoveFromCollection,
    ShowInFinder,
    Relocate,
    ExportPlaylist,
    ExportPlaylistFile(Format),
    SortItems,
    Renumber,
    NewPlaylist,
    NewSmart,
    NewFolder,
    DeletePlaylist,
    Keyboard,
    Website,
    CheckUpdates,
}

fn track_menu_requires_selection(cmd: Cmd) -> bool {
    matches!(cmd, Cmd::ImportToCollection | Cmd::LockAnalysis(_) | Cmd::RelocateMissing | Cmd::AnalyzeTrack | Cmd::ReloadTag | Cmd::ItunesInfo | Cmd::RemoveFromCollection | Cmd::ShowInFinder | Cmd::Relocate)
}

const LAYOUTS: [(PlayerLayout, &str); 5] =
    [(PlayerLayout::One, "1 PLAYER"), (PlayerLayout::Two, "2 PLAYER"), (PlayerLayout::Dual, "Dual Player"), (PlayerLayout::Simple, "Simple Player"), (PlayerLayout::FullBrowser, "Full Browser")];

/// PERFORMANCE's (four decks, vertical; `None` for Browse), as rekordbox's View menu names them.
const PERF_LAYOUTS: [(Option<(bool, bool)>, &str); 5] = [
    (Some((false, false)), "2 Deck Horizontal"),
    (Some((false, true)), "2 Deck Vertical"),
    (Some((true, false)), "4 Deck Horizontal"),
    (Some((true, true)), "4 Deck Vertical"),
    (None, "Browse"),
];

/// A drive in Export Track: its name, and whether it can be exported to at all.
type MenuDrive = (String, bool);

/// The menu bar and the items whose state follows the app.
pub struct MenuBar {
    _menu: Menu,
    rx: Receiver<String>,
    items: Vec<(String, Cmd)>,
    layouts: Vec<(PlayerLayout, CheckMenuItem)>,
    perf_layouts: Vec<(Option<(bool, bool)>, CheckMenuItem)>,
    pads: MenuItem,
    my_tag: CheckMenuItem,
    related: CheckMenuItem,
    suggestion: CheckMenuItem,
    automix: CheckMenuItem,
    information: CheckMenuItem,
    dark: CheckMenuItem,
    light: CheckMenuItem,
    split: CheckMenuItem,
    sub_vertical: CheckMenuItem,
    sub_horizontal: CheckMenuItem,
    /// Track ▸ Add to Playlist and Export Track, filled from the library and the devices
    /// whenever those change (the key says what they were filled from).
    add_to: Submenu,
    export_to: Submenu,
    filled: (Vec<(u32, String)>, Vec<MenuDrive>),
    /// Items that need a selected track, a playlist, or a device.
    track_items: Vec<MenuItem>,
    playlist_items: Vec<MenuItem>,
}

impl MenuBar {
    /// Build the menu bar and put it on the app (call on the main thread once the app runs).
    pub fn install(cc: &eframe::CreationContext) -> Option<MenuBar> {
        let ctx = &cc.egui_ctx;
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
        let cmd_key = |c: Code| Some(Accelerator::new(Some(CMD_OR_CTRL), c));

        let about = AboutMetadata { name: Some("rekordcraft".into()), version: Some(env!("CARGO_PKG_VERSION").into()), ..Default::default() };
        let prefs = item("Preferences…", Cmd::Preferences, cmd_key(Code::Comma));
        #[cfg(target_os = "macos")]
        let app = Submenu::new("rekordcraft", true);
        #[cfg(target_os = "macos")]
        app.append_items(&[
            &PredefinedMenuItem::about(Some("About rekordcraft"), Some(about.clone())),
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
                &item("Import Playlist…", Cmd::ImportPlaylist, None),
                &item("Read rekordbox Library Now", Cmd::ImportRekordbox, None),
            ],
        )
        .ok()?;
        let library = Submenu::with_items(
            "Library",
            true,
            &[
                &item("Backup Library", Cmd::BackupLibrary, None),
                &item("Restore Library…", Cmd::RestoreLibrary, None),
                &item(&format!("Show Backups in {}", crate::platform::FILE_MANAGER), Cmd::ShowBackups, None),
            ],
        )
        .ok()?;
        file.append_items(&[
            &import,
            &PredefinedMenuItem::separator(),
            &item("Manage Missing Tracks", Cmd::MissingTracks, None),
            &item("Display Duplicates", Cmd::Duplicates, None),
            &PredefinedMenuItem::separator(),
            &library,
            &PredefinedMenuItem::separator(),
            &item("Export Collection in xml format…", Cmd::ExportXml, None),
        ])
        .ok()?;
        #[cfg(windows)]
        file.append_items(&[
            &PredefinedMenuItem::separator(),
            &prefs,
            &PredefinedMenuItem::separator(),
            &item("Exit", Cmd::Quit, Some(Accelerator::new(Some(muda::accelerator::Modifiers::ALT), Code::F4))),
        ])
        .ok()?;

        let view = Submenu::new("View", true);
        #[cfg(target_os = "macos")]
        view.append(&PredefinedMenuItem::fullscreen(Some("Full Screen"))).ok()?;
        #[cfg(not(target_os = "macos"))]
        view.append(&item("Full Screen", Cmd::FullScreen, Some(Accelerator::new(None, Code::F11)))).ok()?;
        view.append(&PredefinedMenuItem::separator()).ok()?;
        let appearance = Submenu::new("Appearance", true);
        let dark = CheckMenuItem::new("Dark", true, true, None);
        let light = CheckMenuItem::new("Light", true, false, None);
        items.push((dark.id().0.clone(), Cmd::Appearance(false)));
        items.push((light.id().0.clone(), Cmd::Appearance(true)));
        appearance.append_items(&[&dark, &light]).ok()?;
        view.append_items(&[&appearance, &PredefinedMenuItem::separator()]).ok()?;
        let mut layouts = Vec::new();
        for (l, name) in LAYOUTS {
            let c = CheckMenuItem::new(name, true, false, None);
            items.push((c.id().0.clone(), Cmd::Layout(l)));
            view.append(&c).ok()?;
            layouts.push((l, c));
        }
        view.append(&PredefinedMenuItem::separator()).ok()?;
        let mut perf_layouts = Vec::new();
        for (l, name) in PERF_LAYOUTS {
            let c = CheckMenuItem::new(name, true, false, None);
            items.push((c.id().0.clone(), Cmd::PerfLayout(l)));
            view.append(&c).ok()?;
            perf_layouts.push((l, c));
        }
        let pads = MenuItem::new("Show / Hide Pad and Platter", true, None);
        items.push((pads.id().0.clone(), Cmd::PadsAndPlatters));
        view.append_items(&[&pads, &PredefinedMenuItem::separator()]).ok()?;
        let check = |items: &mut Vec<(String, Cmd)>, label: &str, cmd: Cmd| {
            let c = CheckMenuItem::new(label, true, false, None);
            items.push((c.id().0.clone(), cmd));
            c
        };
        let split = check(&mut items, "Show Split Screen", Cmd::SplitScreen);
        let my_tag = check(&mut items, "My Tag Configuration Window", Cmd::Side(Side::MyTag));
        let related = check(&mut items, "\"Related tracks\" on Subpanel", Cmd::Side(Side::Related));
        let suggestion = check(&mut items, "\"Track Suggestion\" on Subpanel", Cmd::Side(Side::Sampler));
        let information = check(&mut items, "Information Window", Cmd::Side(Side::Info));
        let sub_vertical = check(&mut items, "Vertical sub-browser", Cmd::SubBrowser(true));
        let sub_horizontal = check(&mut items, "Horizontal sub-browser", Cmd::SubBrowser(false));
        let automix = check(&mut items, "Automix", Cmd::Side(Side::Automix));
        view.append_items(&[&split, &PredefinedMenuItem::separator(), &my_tag, &related, &suggestion, &information, &PredefinedMenuItem::separator(), &sub_vertical, &sub_horizontal, &PredefinedMenuItem::separator(), &automix]).ok()?;

        let mut track_items = Vec::new();
        let mut item = |label: &str, cmd: Cmd, key: Option<Accelerator>| {
            let i = MenuItem::new(label, true, key);
            items.push((i.id().0.clone(), cmd));
            if track_menu_requires_selection(cmd) {
                track_items.push(i.clone());
            }
            i
        };
        let track = Submenu::new("Track", true);
        let lock = Submenu::with_items("Analysis Lock", true, &[&item("Enable", Cmd::LockAnalysis(true), None), &item("Disable", Cmd::LockAnalysis(false), None)]).ok()?;
        let add_to = Submenu::new("Add to Playlist", true);
        let export_to = Submenu::new("Export Track", true);
        let row_items = [
            item("Analyze Track", Cmd::AnalyzeTrack, None),
            item("Reload Tag", Cmd::ReloadTag, None),
            item("Remove from Collection…", Cmd::RemoveFromCollection, None),
            item("Show in Finder", Cmd::ShowInFinder, None),
            item("Relocate…", Cmd::Relocate, None),
            item("Get Info from iTunes", Cmd::ItunesInfo, None),
        ];
        track
            .append_items(&[
                &item("Import to Collection…", Cmd::ImportToCollection, None),
                &PredefinedMenuItem::separator(),
                &row_items[0],
                &lock,
                &PredefinedMenuItem::separator(),
                &add_to,
                &row_items[1],
                &row_items[5],
                &PredefinedMenuItem::separator(),
                &export_to,
                &PredefinedMenuItem::separator(),
                &row_items[2],
                &row_items[3],
                &PredefinedMenuItem::separator(),
                &item("Auto Relocate", Cmd::RelocateMissing, None),
                &row_items[4],
            ])
            .ok()?;

        let playlist = Submenu::new("Playlist", true);
        let export_pl = item("Export Playlist", Cmd::ExportPlaylist, None);
        let export_txt = item("Export a playlist to a file (*.txt)", Cmd::ExportPlaylistFile(Format::Txt), None);
        let export_m3u8 = item("Export a playlist to a file for music apps (*.m3u8)", Cmd::ExportPlaylistFile(Format::M3u8), None);
        let export_file = Submenu::with_items("Export a playlist to a file", true, &[&export_txt, &export_m3u8]).ok()?;
        let renumber = item("Renumber track order", Cmd::Renumber, None);
        let delete_pl = item("Delete Playlist…", Cmd::DeletePlaylist, None);
        playlist
            .append_items(&[
                &export_pl,
                &item("Import Playlist…", Cmd::ImportPlaylist, None),
                &PredefinedMenuItem::separator(),
                &item("Create New Playlist", Cmd::NewPlaylist, None),
                &item("Create New Intelligent Playlist", Cmd::NewSmart, None),
                &item("Create New Folder", Cmd::NewFolder, None),
                &PredefinedMenuItem::separator(),
                &delete_pl,
                &PredefinedMenuItem::separator(),
                &item("Sort Items…", Cmd::SortItems, None),
                &renumber,
                &export_file,
            ])
            .ok()?;

        let help = Submenu::new("Help", true);
        help.append_items(&[
            &item("Keyboard Shortcuts", Cmd::Keyboard, None),
            &item("rekordcraft on GitHub", Cmd::Website, None),
            &item("Check for Updates…", Cmd::CheckUpdates, None),
        ])
        .ok()?;

        let menu = Menu::new();
        #[cfg(target_os = "macos")]
        {
            menu.append_items(&[&app, &file, &view, &track, &playlist, &help]).ok()?;
            menu.init_for_nsapp();
            help.set_as_help_menu_for_nsapp();
        }
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            help.append_items(&[&PredefinedMenuItem::separator(), &PredefinedMenuItem::about(Some("About rekordcraft"), Some(about))]).ok()?;
            menu.append_items(&[&file, &view, &track, &playlist, &help]).ok()?;
            let RawWindowHandle::Win32(h) = cc.window_handle().ok()?.as_raw() else { return None };
            // SAFETY: the handle is eframe's main window, alive for the whole run.
            unsafe { menu.init_for_hwnd_with_theme(h.hwnd.get(), muda::MenuTheme::Dark).ok()? };
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = (cc, &about, &prefs);
        Some(MenuBar {
            _menu: menu,
            rx,
            items,
            layouts,
            perf_layouts,
            pads,
            my_tag,
            related,
            suggestion,
            automix,
            information,
            dark,
            light,
            split,
            sub_vertical,
            sub_horizontal,
            add_to,
            export_to,
            filled: (Vec::new(), Vec::new()),
            track_items,
            playlist_items: vec![export_pl, export_txt, export_m3u8, renumber, delete_pl],
        })
    }

    /// Put the current playlists and devices into Add to Playlist and Export Track.
    fn refill(&mut self, lists: Vec<(u32, String)>, devices: Vec<MenuDrive>) {
        for sub in [&self.add_to, &self.export_to] {
            while sub.remove_at(0).is_some() {}
        }
        self.items.retain(|(_, c)| !matches!(c, Cmd::AddTo(_) | Cmd::ExportTo(_)));
        for (id, name) in &lists {
            let i = MenuItem::new(name, true, None);
            self.items.push((i.id().0.clone(), Cmd::AddTo(*id)));
            let _ = self.add_to.append(&i);
        }
        for (n, (name, enabled)) in devices.iter().enumerate() {
            let i = MenuItem::new(name, *enabled, None);
            self.items.push((i.id().0.clone(), Cmd::ExportTo(n)));
            let _ = self.export_to.append(&i);
        }
        self.filled = (lists, devices);
    }

    fn take(&self) -> Vec<Cmd> {
        self.rx.try_iter().filter_map(|id| self.items.iter().find(|(i, _)| *i == id).map(|(_, c)| *c)).collect()
    }
}

impl App {
    /// Run what was chosen in the menu bar, and keep its ticks and greyed items current.
    pub fn menu_bar(&mut self, ctx: &egui::Context) {
        let Some(bar) = self.menubar.as_ref() else { return };
        #[allow(unused_mut)]
        let mut cmds = bar.take();
        // A window menu on Windows shows its shortcuts but leaves the keys to the window.
        #[cfg(windows)]
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma) {
                cmds.push(Cmd::Preferences);
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::F11) {
                cmds.push(Cmd::FullScreen);
            }
        });
        for c in cmds {
            self.run_menu(ctx, c);
        }
        let lists: Vec<(u32, String)> = self
            .lib
            .playlists
            .iter()
            .filter(|p| p.editable())
            .map(|p| {
                let mut path = self.lib.folder_path(p.id);
                path.push(p.name.clone());
                (p.id, path.join(" / "))
            })
            .collect();
        let devices: Vec<MenuDrive> = self.devices.iter().map(|d| (self.device_label(d), self.file_system(d).supported())).collect();
        let can_export = self.devices.iter().any(|d| self.can_export(d));
        let (performance, split, pads) = (self.performance(), self.is_split(), self.pads_can_hide());
        let perf_layout = (!self.perf_browse()).then(|| (self.perf_four(), self.perf_vertical()));
        let Some(bar) = self.menubar.as_mut() else { return };
        if bar.filled.0 != lists || bar.filled.1 != devices {
            bar.refill(lists, devices);
        }
        for (l, c) in &bar.layouts {
            c.set_checked(!performance && self.prefs.player_layout == *l);
            c.set_enabled(!performance);
        }
        for (l, c) in &bar.perf_layouts {
            c.set_checked(performance && perf_layout == *l);
            c.set_enabled(performance);
        }
        bar.pads.set_enabled(pads);
        bar.dark.set_checked(!self.prefs.light_appearance);
        bar.light.set_checked(self.prefs.light_appearance);
        bar.my_tag.set_checked(self.prefs.side == Some(Side::MyTag));
        bar.suggestion.set_checked(self.prefs.side == Some(Side::Sampler));
        bar.automix.set_checked(performance && self.prefs.side == Some(Side::Automix));
        bar.automix.set_enabled(performance);
        bar.information.set_checked(self.prefs.side == Some(Side::Info));
        bar.related.set_checked(self.prefs.side == Some(crate::browser::Side::Related));
        bar.split.set_checked(split);
        bar.split.set_enabled(performance);
        bar.sub_vertical.set_checked(self.prefs.sub_browser && self.prefs.sub_vertical);
        bar.sub_horizontal.set_checked(self.prefs.sub_browser && !self.prefs.sub_vertical);
        let has_selection = !self.selection.is_empty();
        for i in &bar.track_items {
            i.set_enabled(has_selection);
        }
        bar.add_to.set_enabled(has_selection);
        bar.export_to.set_enabled(has_selection && can_export);
        let has_playlist = matches!(self.view, View::Playlist(_));
        for i in &bar.playlist_items {
            i.set_enabled(has_playlist);
        }
    }

    /// The open folder of the playlist tree, or the one the open playlist is in (0 = root).
    pub(crate) fn open_folder(&self) -> u32 {
        match self.view {
            View::Playlist(id) => self.lib.playlists.iter().find(|p| p.id == id).map_or(0, |p| if p.is_folder { p.id } else { p.parent }),
            _ => 0,
        }
    }

    pub(crate) fn run_menu(&mut self, ctx: &egui::Context, c: Cmd) {
        let rows = self.visible_tracks();
        let playlist = self.current_playlist();
        let row = |app: &mut App, a: RowAction| app.apply_row_action(a, &rows, playlist);
        let first = self.selection.iter().next().copied();
        let imports = matches!(c, Cmd::ImportTracks | Cmd::ImportToCollection | Cmd::ImportFolder | Cmd::ImportPlaylist);
        let edits = matches!(c, Cmd::RelocateMissing | Cmd::RestoreLibrary | Cmd::LockAnalysis(_) | Cmd::ReloadTag | Cmd::Renumber);
        if (imports && self.import_protected()) || (edits && self.protected()) {
            return;
        }
        match c {
            Cmd::Preferences => self.open_preferences(),
            Cmd::FullScreen => {
                let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
            }
            Cmd::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Cmd::Keyboard => {
                self.open_preferences();
                self.prefs_cat = 5;
                self.prefs_tab = 0;
            }
            Cmd::Website => {
                crate::platform::open("https://github.com/dan1luv/rekordcraft");
            }
            Cmd::CheckUpdates => self.updater.check(ctx, true),
            Cmd::ImportTracks | Cmd::ImportToCollection => {
                let picked = rfd::FileDialog::new().add_filter("Audio", &rekordcraft_core::library::AUDIO_EXTENSIONS).pick_files();
                self.import(picked.unwrap_or_default());
            }
            Cmd::ImportRekordbox => self.import_rekordbox_library(),
            Cmd::ImportFolder => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.import(vec![dir]);
                }
            }
            Cmd::ImportPlaylist => {
                for f in rfd::FileDialog::new().add_filter("Playlist", &crate::playlist_files::IMPORTED).pick_files().unwrap_or_default() {
                    self.import_playlist_file(&f);
                }
            }
            Cmd::ExportXml => {
                if let Some(f) = rfd::FileDialog::new().add_filter("rekordbox xml", &["xml"]).set_file_name("rekordbox.xml").save_file() {
                    self.status = match std::fs::write(&f, rekordcraft_core::rbxml::to_xml(&self.lib, self.prefs.settings.xml_grid)) {
                        Ok(()) => format!("Exported {} tracks to {}", self.lib.tracks.len(), f.display()),
                        Err(e) => format!("Export failed: {e}"),
                    };
                }
            }
            Cmd::MissingTracks => {
                self.refresh_missing();
                self.status = format!("{} missing track(s)", self.missing.len());
                self.set_view(View::Missing);
            }
            Cmd::RelocateMissing => {
                let ids: Vec<u32> = self.selection.iter().copied().collect();
                self.relocate(&ids);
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
                crate::platform::open(self.lib.backup_dir());
            }
            Cmd::Layout(l) => {
                self.set_player_layout(l);
                self.save_prefs();
            }
            Cmd::PerfLayout(Some((four, vertical))) => self.set_perf_layout(four, vertical),
            Cmd::PerfLayout(None) => {
                self.prefs.perf_browse = true;
                self.save_prefs();
            }
            Cmd::PadsAndPlatters => self.toggle_pads(),
            Cmd::Appearance(light) => {
                self.prefs.light_appearance = light;
                crate::theme::set_appearance(ctx, light);
                self.save_prefs();
            }
            Cmd::Side(side) => self.toggle_side(Some(side)),
            Cmd::SplitScreen => self.toggle_split(),
            Cmd::SubBrowser(vertical) => self.toggle_sub_browser(vertical),
            Cmd::AddTo(pid) => row(self, RowAction::AddTo(pid)),
            Cmd::ExportTo(n) => {
                if let Some(d) = self.devices.get(n).cloned() {
                    row(self, RowAction::Export(d));
                }
            }
            Cmd::AnalyzeTrack => row(self, RowAction::Analyze),
            Cmd::RemoveFromCollection => row(self, RowAction::RemoveFromCollection),
            Cmd::ShowInFinder => row(self, RowAction::Reveal),
            Cmd::Relocate => {
                if let Some(id) = first {
                    row(self, RowAction::Relocate(id));
                }
            }
            Cmd::LockAnalysis(lock) => {
                let ids: Vec<u32> = self.selection.iter().copied().collect();
                for id in &ids {
                    if let Some(t) = self.lib.track_mut(*id) {
                        t.grid_locked = lock;
                    }
                }
                self.status = format!("{} the analysis of {} track(s)", if lock { "Locked" } else { "Unlocked" }, ids.len());
                self.save();
            }
            Cmd::ItunesInfo => {
                let ids: Vec<u32> = self.selection.iter().copied().collect();
                self.itunes_info(&ids);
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
            Cmd::ExportPlaylistFile(format) => {
                if let View::Playlist(pid) = self.view {
                    self.export_playlist_file(pid, format);
                }
            }
            Cmd::Renumber => {
                // The playlist's order becomes the order it is shown in now.
                if let View::Playlist(pid) = self.view {
                    if self.search.is_empty() {
                        if let Some(p) = self.lib.playlist_mut(pid).filter(|p| p.editable() && p.track_ids.len() == rows.len()) {
                            p.track_ids = rows.clone();
                            self.sort = (crate::browser::Col::Index, true);
                            self.save();
                        }
                    }
                }
            }
            Cmd::SortItems => {
                let parent = self.open_folder();
                self.sidebar_action(ctx, Action::SortItems(parent));
            }
            Cmd::NewPlaylist | Cmd::NewFolder => {
                let parent = self.open_folder();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_menu_commands_need_selection() {
        for cmd in [Cmd::ImportToCollection, Cmd::LockAnalysis(true), Cmd::LockAnalysis(false), Cmd::RelocateMissing] {
            assert!(track_menu_requires_selection(cmd));
        }
        assert!(!track_menu_requires_selection(Cmd::ImportTracks));
    }
}
