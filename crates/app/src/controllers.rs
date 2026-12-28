//! MIDI and HID controllers: Mixxx's mappings run by `rekordcraft-control`. Plugged-in
//! controllers are found every two seconds and opened with their chosen mapping (the one
//! made for them, the first time); Preferences › Controller picks the mapping, its settings
//! and shows its log. What a mapping asks of the app (load the selected track, move the
//! selection, record) arrives here as actions.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use eframe::egui::{self, Color32, RichText};
use rekordcraft_control::manager::{Controllers, Device, Kind};
use rekordcraft_control::mapping::{SettingKind, SettingValue};
use rekordcraft_control::surface::AppAction;
use serde::{Deserialize, Serialize};

use crate::{audio, App, View};

/// A controller's choices, by its device key.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ControllerPref {
    /// The mapping's file name.
    pub mapping: String,
    pub enabled: bool,
    /// The mapping's settings that differ from its defaults.
    pub settings: BTreeMap<String, serde_json::Value>,
    /// The MIDI setting window's: functions put on it over the mapping.
    #[serde(skip_serializing_if = "rekordcraft_control::learn::MidiSetting::is_empty")]
    pub midi: rekordcraft_control::learn::MidiSetting,
}

/// The app's side of the controllers.
#[derive(Default)]
pub struct Ctl {
    pub manager: Option<Controllers>,
    pub devices: Vec<Device>,
    last_scan: f64,
    /// Device keys asked to open.
    open: BTreeSet<String>,
    /// Device keys to close and open again (the mapping or a setting changed).
    reopen: BTreeSet<String>,
    /// Whether the chosen audio output was there at the last scan (None before the first).
    output_seen: Option<bool>,
    /// The audio outputs, as last listed in the background (None before the first list).
    outputs: OutputList,
    /// Rows the track list's selection is to move.
    pub moves: i32,
    /// The mapping's navigation moves through the playlists rather than the tracks.
    pub tree_focus: bool,
    /// The cursor's row is in the tree shown this frame (so it, not the list's, is lit).
    pub cursor_shown: bool,
    /// The tree row the controller's cursor stands on, when it is in the tree.
    pub tree_cursor: Option<TreeItem>,
    /// Scroll the tree to the cursor's row on the next frame.
    pub tree_scroll: bool,
    /// The controller chosen in Preferences › Controller.
    pub chosen: Option<String>,
    /// The MIDI setting window.
    pub midi: crate::midi_setting::MidiWindow,
}

/// The system's audio outputs, listed on a thread of its own: listing them takes CoreAudio
/// several milliseconds, too long to do every two seconds inside a frame.
#[derive(Default)]
struct OutputList {
    list: std::sync::Arc<std::sync::Mutex<Option<Vec<String>>>>,
    busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl OutputList {
    /// The last list (None before the first), and a fresh one started unless one is running.
    fn get(&self, ctx: &egui::Context) -> Option<Vec<String>> {
        use std::sync::atomic::Ordering::{Acquire, Release};
        if !self.busy.swap(true, Acquire) {
            let (list, busy, ctx) = (self.list.clone(), self.busy.clone(), ctx.clone());
            let spawned = std::thread::Builder::new().name("audio outputs".into()).spawn(move || {
                let first = list.lock().unwrap().is_none();
                *list.lock().unwrap() = Some(audio::output_devices());
                busy.store(false, Release);
                if first {
                    ctx.request_repaint();
                }
            });
            if spawned.is_err() {
                self.busy.store(false, Release);
            }
        }
        self.list.lock().unwrap().clone()
    }
}

pub(crate) fn file_of(m: &rekordcraft_control::mapping::Mapping) -> String {
    m.path.file_name().and_then(|f| f.to_str()).unwrap_or("").to_string()
}

fn to_value(v: &SettingValue) -> serde_json::Value {
    match v {
        SettingValue::Bool(b) => (*b).into(),
        SettingValue::Int(i) => (*i).into(),
        SettingValue::Real(r) => (*r).into(),
        SettingValue::Enum(s) => s.clone().into(),
    }
}

fn from_value(kind: &SettingKind, v: &serde_json::Value) -> Option<SettingValue> {
    Some(match kind {
        SettingKind::Bool => SettingValue::Bool(v.as_bool()?),
        SettingKind::Int { .. } => SettingValue::Int(v.as_i64()?),
        SettingKind::Real { .. } => SettingValue::Real(v.as_f64()?),
        SettingKind::Enum(_) => SettingValue::Enum(v.as_str()?.to_string()),
    })
}

impl App {
    /// Start the controllers once the audio engine runs, look for controllers now and then,
    /// and do what the mappings ask of the app.
    pub fn controllers_tick(&mut self, now: f64) {
        if self.ctl.manager.is_none() {
            if !self.performance() && !audio::engine_running() {
                return;
            }
            let dir = rekordcraft_core::library::Library::default_root().join("controllers");
            let m = Controllers::start(audio::engine().controls.clone(), &dir);
            // Redraw when a controller moves something, not on a timer.
            let ctx = self.ctx.clone();
            m.set_waker(move || ctx.request_repaint());
            self.ctl.manager = Some(m);
            self.ctl.last_scan = f64::NEG_INFINITY;
        }
        if now - self.ctl.last_scan > 2.0 {
            self.ctl.last_scan = now;
            self.scan_controllers();
        }
        let reopen = std::mem::take(&mut self.ctl.reopen);
        for key in reopen {
            if let Some(m) = &self.ctl.manager {
                m.close(&key);
            }
            self.ctl.open.remove(&key);
            self.open_controller(&key);
        }
        let actions = self.ctl.manager.as_ref().map(|m| m.take_app_actions()).unwrap_or_default();
        for a in actions {
            self.controller_action(a);
        }
        self.midi_learn_tick();
        if self.prefs.controllers.values().any(|p| !p.midi.rows.is_empty()) {
            self.controller_lights();
        }
    }

    fn scan_controllers(&mut self) {
        let Some(m) = &mut self.ctl.manager else { return };
        let devices = m.devices();
        // Gone: close.
        let present: BTreeSet<String> = devices.iter().map(|d| d.key.clone()).collect();
        for key in self.ctl.open.iter().filter(|k| !present.contains(*k)) {
            m.close(key);
        }
        self.ctl.open.retain(|k| present.contains(k));
        // New: the mapping made for it, turned on, the first time it is seen.
        let mut added = false;
        for d in &devices {
            if !self.prefs.controllers.contains_key(&d.key) {
                if let Some(i) = m.suggest(d) {
                    let mapping = file_of(&m.mappings[i]);
                    self.prefs.controllers.insert(d.key.clone(), ControllerPref { mapping, enabled: true, ..Default::default() });
                    added = true;
                }
            }
        }
        if added {
            self.save_prefs();
        }
        // A controller with its own sound card (as the DDJ-RB): play through it, master on
        // channels 1–2 and headphones on 3–4, as rekordbox does, unless an output was chosen.
        let need = self.prefs.settings.output_device.is_some() || !devices.is_empty();
        let outputs = if need { self.ctl.outputs.get(&self.ctx) } else { None };
        if let Some(outputs) = outputs.as_ref().filter(|_| self.prefs.settings.output_device.is_none() && !devices.is_empty()) {
            let card = devices.iter().find_map(|d| {
                let want = d.name.to_lowercase();
                outputs.iter().find(|name| {
                    let o = name.to_lowercase();
                    !want.is_empty() && (o.contains(&want) || want.contains(&o)) && audio::output_channels(Some(name.as_str())) >= 4
                })
            });
            if let Some(card) = card.cloned() {
                let s = &mut self.prefs.settings;
                s.output_device = Some(card.clone());
                s.main_pair = 0;
                s.head_pair = Some(1);
                s.apply(&self.ctx);
                audio::reopen_output();
                self.save_prefs();
                self.status = format!("Audio through {card}: master on channels 1–2, headphones on 3–4");
            }
        }
        // The chosen output (a controller's sound card) plugged in again, or only after start:
        // its stream died or never opened on it, so open it again, as rekordbox picks it up.
        if let (Some(want), Some(outputs)) = (self.prefs.settings.output_device.clone(), outputs.as_ref()) {
            let here = outputs.contains(&want);
            if self.ctl.output_seen == Some(false) && here {
                audio::reopen_output();
                self.status = format!("Audio through {want} again");
            }
            self.ctl.output_seen = Some(here);
        }
        self.ctl.devices = devices;
        let keys: Vec<String> = self.ctl.devices.iter().map(|d| d.key.clone()).collect();
        for k in keys {
            if !self.ctl.open.contains(&k) {
                self.open_controller(&k);
            }
        }
    }

    fn open_controller(&mut self, key: &str) {
        let (Some(m), Some(p)) = (&self.ctl.manager, self.prefs.controllers.get(key)) else { return };
        let Some(dev) = self.ctl.devices.iter().find(|d| d.key == key) else { return };
        if !p.enabled {
            return;
        }
        let i = m.mappings.iter().position(|x| file_of(x) == p.mapping);
        // One without a mapping runs what the MIDI setting gives it; the window listens to it too.
        if i.is_none() && p.midi.is_empty() {
            return;
        }
        let settings: HashMap<String, SettingValue> = i
            .iter()
            .flat_map(|&i| &m.mappings[i].settings)
            .filter_map(|s| Some((s.variable.clone(), from_value(&s.kind, p.settings.get(&s.variable)?)?)))
            .collect();
        m.open(dev, i, settings, p.midi.clone());
        self.ctl.open.insert(key.to_string());
    }

    pub(crate) fn controller_action(&mut self, a: AppAction) {
        self.controller_to_devices();
        if self.ctl.moves != 0 && !matches!(self.view, crate::View::Device(_)) && matches!(a, AppAction::LoadSelected { .. } | AppAction::LoadIntoFirstStopped | AppAction::GoToItem) {
            let rows = self.visible_tracks();
            if let Some(action) = self.controller_move(&rows) {
                self.apply_row_action(action, &rows, self.current_playlist());
            }
        }
        match a {
            AppAction::LoadSelected { group, play } => {
                let Some(id) = self.controller_track() else { return };
                if group == "[PreviewDeck1]" {
                    self.load_preview(id, play);
                } else if let Some(n) = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok()) {
                    self.controller_load(n, id, play);
                } else if let Some(n) = group.strip_prefix("[Sampler").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<usize>().ok()) {
                    self.load_sampler_slot(n, id, play);
                }
            }
            AppAction::LoadIntoFirstStopped => self.load_first_stopped(),
            AppAction::SelectTrack(n) => self.ctl.moves += n,
            AppAction::MoveVertical(n) if !self.ctl.tree_focus => self.ctl.moves += n,
            AppAction::MoveVertical(n) | AppAction::SelectPlaylist(n) => self.step_playlist(n),
            AppAction::ScrollVertical(n) => self.ctl.moves += n * 10,
            AppAction::MoveFocus(_) | AppAction::MoveHorizontal(_) => self.tree_press(),
            AppAction::ToggleSidebarItem => {
                self.toggle_tree_item();
            }
            AppAction::GoToItem => {
                if self.ctl.tree_focus {
                    self.ctl.tree_focus = false;
                } else {
                    self.load_first_stopped();
                }
            }
            AppAction::ToggleRecording => self.toggle_recording(),
            AppAction::Clone { group, from } => {
                let n = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok());
                if let Some(n) = n.filter(|_| self.performance()) {
                    self.instant_double(n, from);
                }
            }
            AppAction::PadMode { group, mode } => {
                let n = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok());
                if let Some(n) = n {
                    self.controller_sampler_mode(n, mode == crate::perform::SAMPLER_MODE);
                    self.controller_pad_mode(n, mode);
                }
            }
            AppAction::Pad { group, kind, pad, down } => {
                let n = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok());
                if let Some(n) = n {
                    self.controller_pad(n, kind, pad, down);
                }
            }
            AppAction::SlicerCapture { group } => {
                let n = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok());
                if let Some(n) = n.filter(|_| self.performance()) {
                    self.slicer_capture(n);
                }
            }
            AppAction::Mpl { group, what } => {
                let n = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok());
                if let Some(n) = n.filter(|_| self.performance()) {
                    self.mpl_control(n, what);
                }
            }
            AppAction::Drum { group, drum, down } => {
                let n = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok());
                if let Some(n) = n.filter(|_| self.performance()) {
                    self.drum_control(n, drum, down);
                }
            }
            AppAction::LinkTap => self.link_tap(),
            AppAction::LinkStep(d) => self.link_step(d),
            AppAction::SequenceLoad { group } => {
                let n = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok());
                if let Some(n) = n.filter(|_| self.performance()) {
                    self.sequence_load(n);
                }
            }
            AppAction::SortColumn(col) => {
                // Mixxx's column ids.
                let c = match col {
                    1 => crate::browser::Col::Artist,
                    2 => crate::browser::Col::Title,
                    3 => crate::browser::Col::Album,
                    15 => crate::browser::Col::Bpm,
                    20 => crate::browser::Col::Key,
                    _ => return,
                };
                self.sort = if self.sort.0 == c { (c, !self.sort.1) } else { (c, true) };
            }
            AppAction::MaximizeLibrary(_) => {}
        }
    }

    pub(crate) fn controller_load(&mut self, n: u8, id: u32, play: bool) {
        if !self.performance() {
            self.load_into_deck(id);
            return;
        }
        if n == 0 || n > if self.perf_four() { 4 } else { 2 } {
            return;
        }
        if self.perf_load(n, id) && play {
            self.perf.decks[usize::from(n - 1)].autoplay = true;
        }
    }

    /// rekordbox's INSTANT DOUBLES: deck `n` gets deck `from`'s track, at its position and
    /// playing if it plays.
    pub(crate) fn instant_double(&mut self, n: u8, from: u8) {
        let decks = if self.perf_four() { 4 } else { 2 };
        if n == from || n == 0 || from == 0 || n > decks || from > decks {
            return;
        }
        let (i, src) = (usize::from(n - 1), usize::from(from - 1));
        let Some(id) = self.perf.decks[src].track else { return };
        // rekordbox turns KEY SYNC off for every deck.
        self.set_key_sync(false);
        if self.perf_load(n, id) {
            self.perf.decks[i].clone_from = Some(src);
        }
    }

    /// With the Devices section open, the controller browses a drive even before one of its
    /// nodes was clicked: the list shows the export target (else the first drive).
    fn controller_to_devices(&mut self) {
        let section = crate::sidebar::shown_section(self.prefs.sidebar_section, &self.prefs.settings.hidden_sections);
        if section != crate::sidebar::Section::Devices || matches!(self.view, crate::View::Device(_)) {
            return;
        }
        let drive = self.target_device.clone().filter(|d| self.devices.contains(d)).or_else(|| self.devices.first().cloned());
        if let Some(d) = drive {
            self.set_view(crate::View::Device(d));
        }
    }

    /// The track the controller loads: the drive list's under the cursor when a drive is
    /// shown, else the collection list's selected one.
    fn controller_track(&mut self) -> Option<u32> {
        if matches!(self.view, crate::View::Device(_)) {
            return self.device_controller_track();
        }
        self.selected_track()
    }

    fn load_first_stopped(&mut self) {
        let Some(id) = self.controller_track() else { return };
        if !self.performance() {
            self.load_into_deck(id);
            return;
        }
        let decks = if self.perf_four() { 4 } else { 2 };
        if let Some(n) = (1..=decks).find(|n| !self.perf.decks[usize::from(*n - 1)].player.is_playing()) {
            self.perf_load(n, id);
        }
    }

    /// Collection, then the playlists in the order of the tree.
    /// The browse knob in the tree: the cursor moves over the rows as they are shown (All
    /// Tracks, Playlists, folders, playlists); a playlist it reaches opens in the track list.
    fn step_playlist(&mut self, by: i32) {
        let items = self.tree_items(&self.ctx.clone());
        if items.is_empty() {
            return;
        }
        // From the tracks (SHIFT + turn), start at the playlist they show.
        let from = if self.ctl.tree_focus { self.ctl.tree_cursor } else { None };
        self.ctl.tree_focus = true;
        // A cursor left in another section's tree (the section was switched) starts over from
        // what the list shows, else from the top.
        let at = |c: Option<TreeItem>| c.and_then(|c| items.iter().position(|x| x.0 == c));
        let cur = at(from).or_else(|| at(self.view_item())).unwrap_or(0) as i32;
        let to = (cur + by).clamp(0, items.len() as i32 - 1);
        self.ctl.tree_cursor = Some(items[to as usize].0);
        self.ctl.tree_scroll = true;
        // A fast turn comes as one step of several rows. The list shows what turning one row at
        // a time would have left in it: the row reached, else the last one passed that opens
        // in the list (a folder or the drive's row opens nothing).
        let passed = if to >= cur { (cur + 1..=to).rev().collect::<Vec<_>>() } else { (to..cur).collect() };
        let Some(&(item, folder)) = passed.iter().map(|&i| &items[i as usize]).find(|x| !x.1) else { return };
        match item {
            TreeItem::All => self.set_view(View::Collection),
            TreeItem::Node(id) if !folder => self.set_view(View::Playlist(id)),
            TreeItem::DevNode(k, node) => self.open_device_node(k, node),
            _ => {}
        }
    }

    /// Show a drive's node in the track list.
    fn open_device_node(&mut self, k: usize, node: crate::DevNode) {
        let Some(d) = self.devices.get(k).cloned() else { return };
        let dev = self.device_cache(&d);
        if dev.node != node {
            dev.node = node;
            dev.cursor = None;
            dev.scroll = Some(0);
            self.device_selection.clear();
        }
        self.set_view(View::Device(d));
    }

    /// The tree row of what the track list shows.
    fn view_item(&self) -> Option<TreeItem> {
        match &self.view {
            View::Collection => Some(TreeItem::All),
            View::Playlist(id) => Some(TreeItem::Node(*id)),
            View::Device(d) => {
                let k = self.devices.iter().position(|x| x == d)?;
                Some(TreeItem::DevNode(k, self.devices_cache.get(d).map(|c| c.node).unwrap_or_default()))
            }
            _ => None,
        }
    }

    /// The browse knob pressed: from the tracks into the tree; in the tree, a folder (or the
    /// Playlists row) opens or closes, and a playlist takes the cursor to its tracks.
    fn tree_press(&mut self) {
        if !self.ctl.tree_focus {
            // Into the tree of the shown section, on the row of what the list shows (else its
            // first row).
            let items = self.tree_items(&self.ctx.clone());
            let here = self.view_item().filter(|v| items.iter().any(|x| x.0 == *v));
            self.ctl.tree_focus = true;
            self.ctl.tree_cursor = here.or_else(|| items.first().map(|x| x.0));
            self.ctl.tree_scroll = true;
            return;
        }
        if !self.toggle_tree_item() {
            self.ctl.tree_focus = false;
        }
    }

    /// Whether a tree row opens and closes (a folder, the Playlists row, a drive's rows that
    /// hold others) rather than opening in the track list.
    pub(crate) fn tree_item_folds(&self, item: TreeItem) -> bool {
        match item {
            TreeItem::Playlists | TreeItem::DevToggle(..) => true,
            TreeItem::Node(n) => self.lib.playlists.iter().any(|p| p.id == n && p.is_folder),
            TreeItem::All | TreeItem::DevNode(..) => false,
        }
    }

    /// Open or close the folder (or the Playlists row) under the tree cursor; false when the
    /// cursor is not on one.
    fn toggle_tree_item(&mut self) -> bool {
        let id = match self.ctl.tree_cursor {
            Some(TreeItem::DevToggle(_, key)) => {
                // A drive's rows start open except Histories and Hot Cue Bank Lists.
                let default = self.devices.iter().any(|d| key == super::sidebar::dev_open_id(d) || key == super::sidebar::dev_playlists_id(d))
                    || !self.devices.iter().any(|d| key == super::sidebar::dev_histories_id(d) || key == super::sidebar::dev_banks_id(d));
                self.ctx.data_mut(|d| {
                    let open = *d.get_persisted_mut_or(key, default);
                    d.insert_persisted(key, !open);
                });
                return true;
            }
            Some(TreeItem::Playlists) => super::sidebar::section_open_id("playlists"),
            Some(TreeItem::Node(n)) if self.lib.playlists.iter().any(|p| p.id == n && p.is_folder) => super::sidebar::open_id(n),
            _ => return false,
        };
        self.ctx.data_mut(|d| {
            let open = *d.get_persisted_mut_or(id, true);
            d.insert_persisted(id, !open);
        });
        true
    }

    /// Preferences › Controller › MIDI / HID.
    pub fn page_controllers(&mut self, ui: &mut egui::Ui) {
        let Some(m) = &self.ctl.manager else {
            super::preferences::card(ui, "Controllers", |ui| {
                ui.label(RichText::new("Controllers start with Performance mode.").color(Color32::from_gray(0xc8)));
            });
            return;
        };
        let status = m.status();
        let devices = self.ctl.devices.clone();
        let mut changed: Option<String> = None;
        super::preferences::card(ui, "Controllers", |ui| {
            if devices.is_empty() {
                ui.label(RichText::new("No controller is connected.").color(Color32::from_gray(0xc8)));
            }
            for d in &devices {
                let st = status.get(&d.key);
                let on = self.prefs.controllers.get(&d.key).is_some_and(|p| p.enabled);
                let (state, col) = match st {
                    _ if !on => ("Off", Color32::from_gray(0x90)),
                    Some(s) if s.error.is_some() => ("Error", Color32::from_rgb(0xe0, 0x50, 0x40)),
                    Some(s) if !s.scripts => ("Running, scripts off", Color32::from_rgb(0xe0, 0xa0, 0x30)),
                    Some(_) => ("Running", Color32::from_rgb(0x40, 0xc0, 0x60)),
                    None => ("Not mapped", Color32::from_gray(0x90)),
                };
                let chosen = self.ctl.chosen.as_deref() == Some(d.key.as_str());
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    let kind = if d.kind == Kind::Hid { "HID" } else { "MIDI" };
                    let text = RichText::new(format!("{}  ({kind})", d.name)).size(13.0).color(Color32::WHITE);
                    if ui.selectable_label(chosen, text).clicked() {
                        self.ctl.chosen = Some(d.key.clone());
                    }
                    ui.label(RichText::new(state).size(12.0).color(col));
                    if let Some(s) = st {
                        ui.label(RichText::new(format!("in {} · out {}", s.messages_in, s.messages_out)).size(11.0).color(Color32::from_gray(0x90)));
                    }
                });
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("{} mappings from Mixxx {}", m.mappings.len(), rekordcraft_control::MIXXX_VERSION))
                    .size(11.0)
                    .color(Color32::from_gray(0x90)),
            );
        });
        if self.ctl.chosen.as_ref().is_none_or(|k| !devices.iter().any(|d| &d.key == k)) {
            self.ctl.chosen = devices.first().map(|d| d.key.clone());
        }
        let Some(dev) = self.ctl.chosen.as_ref().and_then(|k| devices.iter().find(|d| &d.key == k)).cloned() else { return };
        let choices = m.mappings_for(&dev);
        let pref = self.prefs.controllers.entry(dev.key.clone()).or_default();
        let current = m.mappings.iter().position(|x| file_of(x) == pref.mapping);
        super::preferences::card(ui, &dev.name, |ui| {
            if super::preferences::toggle(ui, &mut pref.enabled, "Use this controller") {
                changed = Some(dev.key.clone());
            }
            super::preferences::sub(ui, "Mapping");
            let name = current.map(|i| m.mappings[i].name.clone()).unwrap_or_else(|| "None".into());
            super::preferences::dropdown(ui, "ctl-mapping", &name, |ui| {
                ui.set_min_width(360.0);
                egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                    for &i in &choices {
                        if ui.selectable_label(current == Some(i), &m.mappings[i].name).clicked() {
                            pref.mapping = file_of(&m.mappings[i]);
                            pref.settings.clear();
                            // Its controls had their own codes.
                            pref.midi.moved.clear();
                            changed = Some(dev.key.clone());
                        }
                    }
                });
            });
            if let Some(i) = current {
                let map = &m.mappings[i];
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(30.0);
                    let mut about = String::new();
                    if !map.author.is_empty() {
                        about += &format!("By {}. ", map.author);
                    }
                    about += map.description.trim();
                    ui.label(RichText::new(about).size(12.0).color(Color32::from_gray(0xb0)));
                });
                if !map.manual.is_empty() || !map.wiki.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        let url = if map.manual.is_empty() { map.wiki.clone() } else { format!("https://manual.mixxx.org/2.5/en/hardware/controllers/{}", map.manual) };
                        if ui.link("Manual").clicked() {
                            crate::platform::open(&url);
                        }
                    });
                }
                if !map.settings.is_empty() {
                    super::preferences::sub(ui, "Settings");
                    for s in &map.settings {
                        let mut v = pref.settings.get(&s.variable).and_then(|v| from_value(&s.kind, v)).unwrap_or_else(|| s.default.clone());
                        let before = v.clone();
                        ui.horizontal(|ui| {
                            ui.add_space(30.0);
                            match (&s.kind, &mut v) {
                                (SettingKind::Bool, SettingValue::Bool(b)) => {
                                    ui.checkbox(b, RichText::new(&s.label).color(Color32::WHITE));
                                }
                                (SettingKind::Int { min, max, step }, SettingValue::Int(x)) => {
                                    ui.label(RichText::new(&s.label).color(Color32::WHITE));
                                    ui.add(egui::DragValue::new(x).range(*min..=*max).speed((*step).max(1) as f64));
                                }
                                (SettingKind::Real { min, max, step, precision }, SettingValue::Real(x)) => {
                                    ui.label(RichText::new(&s.label).color(Color32::WHITE));
                                    ui.add(egui::DragValue::new(x).range(*min..=*max).speed(*step).fixed_decimals(*precision as usize));
                                }
                                (SettingKind::Enum(opts), SettingValue::Enum(x)) => {
                                    ui.label(RichText::new(&s.label).color(Color32::WHITE));
                                    let shown = opts.iter().find(|(v, _)| v == x).map(|(_, l)| l.clone()).unwrap_or_else(|| x.clone());
                                    egui::ComboBox::from_id_salt(("ctl-set", &s.variable)).selected_text(shown).show_ui(ui, |ui| {
                                        for (val, label) in opts {
                                            ui.selectable_value(x, val.clone(), label);
                                        }
                                    });
                                }
                                _ => {}
                            }
                        });
                        if !s.description.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.add_space(30.0);
                                ui.label(RichText::new(&s.description).size(11.0).color(Color32::from_gray(0x90)));
                            });
                        }
                        if v != before {
                            if v == s.default {
                                pref.settings.remove(&s.variable);
                            } else {
                                pref.settings.insert(s.variable.clone(), to_value(&v));
                            }
                            changed = Some(dev.key.clone());
                        }
                    }
                }
            }
        });
        if let Some(s) = status.get(&dev.key) {
            super::preferences::card(ui, "Log", |ui| {
                if let Some(e) = &s.error {
                    ui.label(RichText::new(e).color(Color32::from_rgb(0xe0, 0x50, 0x40)));
                }
                egui::ScrollArea::vertical().id_salt("ctl-log").max_height(220.0).stick_to_bottom(true).show(ui, |ui| {
                    for l in &s.log {
                        let col = match l.level {
                            rekordcraft_control::script::Level::Error => Color32::from_rgb(0xe0, 0x50, 0x40),
                            rekordcraft_control::script::Level::Warning => Color32::from_rgb(0xe0, 0xa0, 0x30),
                            _ => Color32::from_gray(0xb0),
                        };
                        ui.label(RichText::new(&l.text).monospace().size(11.0).color(col));
                    }
                });
            });
        }
        if let Some(k) = changed {
            self.ctl.reopen.insert(k);
        }
    }
}

/// A row of the playlist tree that the controller's browse cursor can stand on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TreeItem {
    /// A row of the Devices tree that opens and closes (the drive, its Playlists, Histories
    /// and Hot Cue Bank Lists rows, a playlist folder): the drive's index in the list of
    /// connected drives and the key its open state is kept under.
    DevToggle(usize, egui::Id),
    /// A node of a drive that opens in the track list.
    DevNode(usize, crate::DevNode),
    All,
    /// The Playlists section row.
    Playlists,
    /// A folder or playlist.
    Node(u32),
}

#[test]
fn regression_browse_load() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let id = app.lib.add_track(rekordcraft_core::library::Track { analyzed: true, ..Default::default() });
    app.selection.insert(id);
    app.anchor = Some(id);
    let next = app.lib.add_track(rekordcraft_core::library::Track { analyzed: true, ..Default::default() });
    app.controller_action(AppAction::SelectTrack(1));
    app.controller_action(AppAction::LoadSelected { group: "[Channel1]".into(), play: false });
    assert_eq!(app.perf.decks[0].track, Some(next));
}

#[test]
fn regression_load_play() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let id = app.lib.add_track(rekordcraft_core::library::Track { analyzed: true, ..Default::default() });
    app.controller_load(1, id, true);
    let player = &app.perf.decks[0].player;
    assert!(player.is_loading());
    assert!(!player.is_playing(), "play was sent while decoding");
}

#[test]
fn regression_preview_command() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let id = app.lib.add_track(rekordcraft_core::library::Track { analyzed: true, ..Default::default() });
    app.selection.insert(id);
    app.anchor = Some(id);
    app.controller_action(AppAction::LoadSelected { group: "[PreviewDeck1]".into(), play: true });
    assert_eq!(app.preview.track_id, Some(id));
    assert!(app.preview_start.is_some());
    app.controller_action(AppAction::LoadSelected { group: "[PreviewDeck1]".into(), play: false });
    assert_eq!(app.preview.track_id, Some(id));
    assert!(app.preview_start.is_none());
}

#[test]
fn regression_sampler_load() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let id = app.lib.add_track(rekordcraft_core::library::Track { analyzed: true, ..Default::default() });
    app.selection.insert(id);
    app.anchor = Some(id);
    app.controller_action(AppAction::LoadSelected { group: "[Sampler1]".into(), play: true });
    assert_eq!(app.prefs.perf_sampler.first(), Some(&id));
}

#[test]
fn browse_and_load_in_a_drives_list() {
    use rekordcraft_core::export::{DeviceManifest, DevicePlaylist, DeviceTrack};
    use rekordcraft_core::library::{Library, Track};
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let drive = tempfile::tempdir().unwrap();
    let root = drive.path().to_path_buf();
    std::fs::create_dir_all(root.join("Contents")).unwrap();
    std::fs::write(root.join("Contents/b.mp3"), b"").unwrap();
    // One track whose file is in the collection, one only on the drive (rekordbox's).
    let in_lib = app.lib.add_track(Track { path: "/music/a.mp3".into(), analyzed: true, ..Default::default() });
    let dt = |source: std::path::PathBuf, device: &str| DeviceTrack {
        device_path: device.into(),
        source,
        meta: Track { title: device.into(), duration_s: 60.0, ..Default::default() },
        bpm: 120.0,
        analyze_path: String::new(),
        artwork: None,
        from_rekordbox: false,
        grid: None,
        taken: None,
    };
    let manifest = DeviceManifest {
        tracks: vec![dt("/music/a.mp3".into(), "/Contents/a.mp3"), dt(root.join("Contents/b.mp3"), "/Contents/b.mp3")],
        playlists: vec![DevicePlaylist { folder: vec![], name: "Set".into(), tracks: vec!["/Contents/b.mp3".into()], from_rekordbox: true, artwork: None }],
        ..Default::default()
    };
    app.device_cache(&root).manifest = manifest;
    // The Devices section open, the list still on the collection: the knob browses the drive.
    app.devices = vec![root.clone()];
    app.prefs.sidebar_section = crate::sidebar::Section::Devices;
    app.view = crate::View::Collection;

    // First the tree knob, before any click: it walks the drive's tree (drive, All Tracks,
    // Playlists, the playlist), not the collection's playlists.
    app.ctl.tree_focus = true;
    app.controller_action(AppAction::MoveVertical(2));
    assert!(app.view == crate::View::Device(root.clone()), "the list shows the drive");
    assert_eq!(app.device_cache(&root).node, crate::DevNode::Playlist(0));
    app.controller_action(AppAction::MoveVertical(-2));
    assert_eq!(app.device_cache(&root).node, crate::DevNode::All);
    // Pressing the knob goes into the node's tracks, and back up to the tree.
    app.controller_action(AppAction::MoveVertical(2));
    app.controller_action(AppAction::MoveFocus(1));
    assert!(!app.ctl.tree_focus, "into the playlist's tracks");
    assert_eq!(app.device_cache(&root).node, crate::DevNode::Playlist(0));
    app.controller_action(AppAction::MoveVertical(1));
    app.controller_action(AppAction::LoadSelected { group: "[Channel1]".into(), play: false });
    assert!(app.perf.decks[0].track.is_some_and(Library::is_drive_track), "the playlist's track loads");
    app.controller_action(AppAction::MoveFocus(1));
    assert!(app.ctl.tree_focus, "back to the tree, on the playlist");
    assert_eq!(app.ctl.tree_cursor, Some(TreeItem::DevNode(0, crate::DevNode::Playlist(0))));
    // On a row that opens and closes, the press folds it and the cursor stays in the tree.
    let pl = TreeItem::DevToggle(0, crate::sidebar::dev_playlists_id(&root));
    app.controller_action(AppAction::MoveVertical(-1));
    assert_eq!(app.ctl.tree_cursor, Some(pl));
    app.controller_action(AppAction::MoveFocus(1));
    assert!(app.ctl.tree_focus);
    let ctx = app.ctx.clone();
    assert!(!app.tree_items(&ctx).iter().any(|x| matches!(x.0, TreeItem::DevNode(_, crate::DevNode::Playlist(_)))), "Playlists folded");
    app.controller_action(AppAction::MoveFocus(1));
    assert!(app.tree_items(&ctx).iter().any(|x| matches!(x.0, TreeItem::DevNode(_, crate::DevNode::Playlist(_)))), "and opened again");
    app.controller_action(AppAction::MoveVertical(-1));
    assert_eq!(app.device_cache(&root).node, crate::DevNode::All);
    app.ctl.tree_focus = false;

    // The browse knob walks the drive's rows; LOAD takes the one it is on.
    app.controller_action(AppAction::SelectTrack(1));
    app.controller_action(AppAction::LoadSelected { group: "[Channel1]".into(), play: false });
    assert_eq!(app.perf.decks[0].track, Some(in_lib));
    app.controller_action(AppAction::SelectTrack(1));
    app.controller_action(AppAction::LoadSelected { group: "[Channel2]".into(), play: false });
    let drive_id = app.perf.decks[1].track.expect("the drive's own track loads");
    assert!(Library::is_drive_track(drive_id));
    assert_eq!(app.lib.track(drive_id).unwrap().path, root.join("Contents/b.mp3"));

    // In the tree, the knob steps over the drive's rows and stops at the last.
    app.ctl.tree_focus = true;
    app.controller_action(AppAction::MoveVertical(1));
    assert_eq!(app.ctl.tree_cursor, Some(pl));
    app.controller_action(AppAction::MoveVertical(1));
    assert_eq!(app.device_cache(&root).node, crate::DevNode::Playlist(0));
    // A fast turn back up passes All Tracks on its way to the drive's row: the list shows it.
    app.controller_action(AppAction::MoveVertical(-10));
    assert_eq!(app.ctl.tree_cursor, Some(TreeItem::DevToggle(0, crate::sidebar::dev_open_id(&root))));
    assert_eq!(app.device_cache(&root).node, crate::DevNode::All, "the last node passed opens");
    app.controller_action(AppAction::MoveVertical(3));
    assert_eq!(app.device_cache(&root).node, crate::DevNode::Playlist(0));
    let last = *app.tree_items(&ctx).last().unwrap();
    app.controller_action(AppAction::MoveVertical(50));
    assert_eq!(app.ctl.tree_cursor, Some(last.0), "stops at the last row");

    // Back in the Playlists section the knob walks the collection's tree, not the drive's.
    app.prefs.sidebar_section = crate::sidebar::Section::Playlists;
    app.controller_action(AppAction::MoveVertical(1));
    assert!(app.ctl.tree_cursor.is_some_and(|c| !matches!(c, TreeItem::DevNode(..) | TreeItem::DevToggle(..))), "the collection's tree");
}

#[test]
fn a_loaded_track_is_cued_as_rekordbox_auto_cue_says() {
    use rekordcraft_core::library::Track;
    let mut app = crate::App::test_app();
    let id = app.lib.add_track(Track { path: "/music/a.mp3".into(), cues: vec![rekordcraft_core::anlz::Cue::point(0, 5000)], ..Default::default() });
    let mut a = rekordcraft_core::analysis::Analysis { three_band: vec![0; 3 * 600], ..Default::default() };
    a.three_band[3 * 300] = 100;
    a.regrid(0.5, 120.0);
    // Off: the start of the track, not the first beat.
    app.prefs.settings.auto_cue = Some([false; 4]);
    assert_eq!(app.auto_cue_point(1, id, Some(&a)), 0.0);
    // On at MEMORY: the first memory cue.
    app.prefs.settings.auto_cue = Some([true, false, true, true]);
    app.prefs.settings.auto_cue_level = Some(rekordcraft_core::rbbrowse::AUTO_CUE_MEMORY);
    assert_eq!(app.auto_cue_point(1, id, Some(&a)), 5.0);
    assert_eq!(app.auto_cue_point(2, id, Some(&a)), 0.0, "per deck");
    // On at −36 dB: where the sound starts.
    app.prefs.settings.auto_cue_level = Some(0);
    assert_eq!(app.auto_cue_point(1, id, Some(&a)), 2.0);
}

/// The controller's pad mode buttons change the pads on screen, STEMS included.
#[test]
fn pad_mode_follows_the_controller() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let mut go = |mode| {
        app.controller_action(AppAction::PadMode { group: "[Channel2]".into(), mode });
        app.pad_mode_label(1)
    };
    assert_eq!(go(10), ("STEMS", 1));
    assert_eq!(go(1), ("HOT CUE", 1));
    assert_eq!(go(12), ("PAD FX", 2));
    assert_eq!(go(4), ("BEAT JUMP", 2));
    assert_eq!(go(2), ("PAD FX", 1));
    assert_eq!(go(15), ("PAD FX", 1), "no such mode");
    assert_eq!(go(14), ("SP.SCRATCH", 1));
    assert_eq!(app.pad_mode_label(0), ("HOT CUE", 1));
}

/// SLICER LOOP shows SLICER with its loop on, SLICER with it off.
#[test]
fn slicer_loop_follows_the_controller() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = crate::App::test_app();
    for mode in [13, 3, 13, 1] {
        app.controller_action(AppAction::PadMode { group: "[Channel2]".into(), mode });
        assert_eq!(app.pad_mode_number(1), mode);
        assert_eq!(app.pad_mode_label(1).0, if mode == 1 { "HOT CUE" } else { "SLICER" });
    }
}

/// A controller's PAD FX pad holds its effect; SLICER pads are held until the last is let go.
#[test]
fn controller_pads_play_the_modes_of_the_app() {
    use rekordcraft_control::surface::PadKind;
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = crate::App::test_app();
    let mut pad = |kind, pad, down| app.controller_action(AppAction::Pad { group: "[Channel2]".into(), kind, pad, down });
    let en = crate::audio::engine();
    let c = en.deck(rekordcraft_engine::Channel::Deck(2));
    let state = || {
        let rolls: Vec<bool> = c.p.rolls.iter().map(|r| r.get_bool()).collect();
        let on: Vec<bool> = en.fx.units[rekordcraft_engine::fx::UNITS + 1].slots.iter().map(|s| s.enabled.get_bool()).collect();
        let single = en.fx.units[rekordcraft_engine::fx::UNITS + 1].pad.as_ref().unwrap().on.get_bool();
        (rolls, on, single, en.cfx.pads[1].enabled.get_bool())
    };
    let idle = state();
    for bank in [1, 2] {
        for k in 0..8 {
            pad(PadKind::Fx(bank), k, true);
            let held = state();
            pad(PadKind::Fx(bank), k, false);
            assert_ne!(held, idle, "PAD FX{bank} pad {k}");
            assert_eq!(state(), idle, "PAD FX{bank} pad {k} stayed on");
        }
    }
    en.set(&c.p.slice, 100.0);
    pad(PadKind::Slicer, 0, true);
    pad(PadKind::Slicer, 1, true);
    pad(PadKind::Slicer, 0, false);
    assert_eq!(c.p.slice.get(), 100.0);
    pad(PadKind::Slicer, 1, false);
    assert_eq!(c.p.slice.get(), -1.0);
}
