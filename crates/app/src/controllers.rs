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
    /// Rows the track list's selection is to move.
    pub moves: i32,
    /// The mapping's navigation moves through the playlists rather than the tracks.
    tree_focus: bool,
    /// The controller chosen in Preferences › Controller.
    pub chosen: Option<String>,
}

fn file_of(m: &rekordcraft_control::mapping::Mapping) -> String {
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
            self.ctl.manager = Some(Controllers::start(audio::engine().controls.clone(), &dir));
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
        if !self.ctl.open.is_empty() {
            // Keep the screen following the controller.
            self.ctx.request_repaint_after(std::time::Duration::from_millis(30));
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
                    self.prefs.controllers.insert(d.key.clone(), ControllerPref { mapping, enabled: true, settings: BTreeMap::new() });
                    added = true;
                }
            }
        }
        if added {
            self.save_prefs();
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
        let Some(i) = m.mappings.iter().position(|x| file_of(x) == p.mapping) else { return };
        let settings: HashMap<String, SettingValue> = m.mappings[i]
            .settings
            .iter()
            .filter_map(|s| Some((s.variable.clone(), from_value(&s.kind, p.settings.get(&s.variable)?)?)))
            .collect();
        m.open(dev, i, settings);
        self.ctl.open.insert(key.to_string());
    }

    fn controller_action(&mut self, a: AppAction) {
        match a {
            AppAction::LoadSelected { group, play } => {
                let Some(id) = self.selected_track() else { return };
                if group == "[PreviewDeck1]" {
                    self.preview_track(id, None);
                } else if let Some(n) = group.strip_prefix("[Channel").and_then(|g| g.strip_suffix(']')).and_then(|n| n.parse::<u8>().ok()) {
                    self.controller_load(n, id, play);
                }
            }
            AppAction::LoadIntoFirstStopped => self.load_first_stopped(),
            AppAction::SelectTrack(n) => self.ctl.moves += n,
            AppAction::MoveVertical(n) if !self.ctl.tree_focus => self.ctl.moves += n,
            AppAction::MoveVertical(n) | AppAction::SelectPlaylist(n) => self.step_playlist(n),
            AppAction::ScrollVertical(n) => self.ctl.moves += n * 10,
            AppAction::MoveFocus(_) | AppAction::MoveHorizontal(_) => self.ctl.tree_focus = !self.ctl.tree_focus,
            AppAction::GoToItem => {
                if self.ctl.tree_focus {
                    self.ctl.tree_focus = false;
                } else {
                    self.load_first_stopped();
                }
            }
            AppAction::ToggleRecording => self.toggle_recording(),
            AppAction::ToggleSidebarItem | AppAction::MaximizeLibrary(_) => {}
        }
    }

    fn controller_load(&mut self, n: u8, id: u32, play: bool) {
        if !self.performance() {
            self.load_into_deck(id);
            return;
        }
        if n > if self.perf_four() { 4 } else { 2 } {
            return;
        }
        self.perf_load(n, id);
        if play {
            if let Some(c) = audio::engine().controls.find(&format!("[Channel{n}]"), "play") {
                audio::engine().set(&c, 1.0);
            }
        }
    }

    fn load_first_stopped(&mut self) {
        let Some(id) = self.selected_track() else { return };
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
    fn step_playlist(&mut self, by: i32) {
        fn walk(lib: &rekordcraft_core::library::Library, parent: u32, out: &mut Vec<View>) {
            for p in lib.children(parent) {
                if p.is_folder {
                    walk(lib, p.id, out);
                } else {
                    out.push(View::Playlist(p.id));
                }
            }
        }
        let mut views = vec![View::Collection];
        walk(&self.lib, 0, &mut views);
        let cur = views.iter().position(|v| *v == self.view).unwrap_or(0) as i32;
        let next = (cur + by).clamp(0, views.len() as i32 - 1) as usize;
        self.ctl.tree_focus = true;
        let v = views.swap_remove(next);
        self.set_view(v);
    }

    /// Preferences › Controller.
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
