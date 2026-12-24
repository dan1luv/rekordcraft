//! The MIDI setting window, laid out as rekordbox's: the functions on a controller's buttons and
//! knobs, by tab, with LEARN, ADD, DUPLICATE, DELETE, IMPORT and EXPORT. The mapping's own
//! controls are listed with the ones added here; `rekordcraft_control::learn` runs both.

use crate::{theme, App};
use eframe::egui::{self, Color32, RichText, Sense};
use rekordcraft_control::learn::{self, Act, Function, Kind, Light, MidiSetting, Moved, Own, Row, Tab};
use rekordcraft_control::rbcsv;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const SELECTED: Color32 = Color32::from_rgb(0x36, 0x25, 0x86);
const BOX: Color32 = Color32::from_gray(0x1e);
const HEAD: Color32 = Color32::from_rgb(0x1f, 0x1c, 0x2c);
const LINE: Color32 = Color32::from_gray(0x50);
/// A code that several functions have.
const SHARED: Color32 = Color32::from_rgb(0xf0, 0xb0, 0x40);
const ROW_H: f32 = 22.0;
/// Function, Deck, MIDI IN, Type, MIDI OUT, Comment.
const COLUMNS: [(&str, f32); 6] = [("Function", 230.0), ("Deck", 70.0), ("MIDI IN", 74.0), ("Type", 178.0), ("MIDI OUT", 74.0), ("Comment", 300.0)];

/// A line of the list: one the user added, or a control of the mapping (by its own code).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Line {
    User(usize),
    Own(u16),
}

/// The window's state.
#[derive(Default)]
pub struct MidiWindow {
    pub open: bool,
    /// The controller shown, by its key.
    device: Option<String>,
    tab: usize,
    selected: Option<Line>,
    /// LEARN is on.
    learn: bool,
    /// The code given last in this run of LEARN: the same button again is no new answer.
    last: Option<u16>,
    /// What the controller thread was told to wait for.
    waiting: Option<(String, Kind, bool)>,
    /// Sorted by this column, up or down; None: as they were added.
    sort: Option<(usize, bool)>,
    /// The field being typed in.
    edit: Option<(Line, usize, String)>,
    /// What was typed, once the field is left: kept apart from the click that left it.
    typed: Option<(Line, usize, String)>,
    /// IMPORT asks first whether to export the setting there is.
    ask: Option<Ask>,
    message: String,
    /// The mapping's controls, for its file name.
    own: Option<(String, Vec<Own>)>,
    scroll_to: Option<Line>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Export,
    Default,
}

enum Do {
    Select(Line),
    Deck(usize, u8),
    Type(usize, Kind),
    Text(Line, usize, String),
    Add(Vec<(&'static str, u8)>),
    Duplicate,
    Delete,
    Import,
    Export,
    Default,
}

/// Put a code on a line.
fn give(s: &mut MidiSetting, line: Line, code: u16) {
    match line {
        Line::User(i) => s.assign(i, code),
        Line::Own(from) => s.shift(from, code),
    }
}

/// Where LEARN goes on after line `i` got its code: the next one like it still without.
fn next_line(s: &MidiSetting, i: usize) -> Option<usize> {
    let kind = |r: &Row| learn::function(&r.function).map(|f| (f.tab as u8, f.menu, r.kind.unwrap_or(f.kind)));
    let (a, b) = (s.rows.get(i)?, s.rows.get(i + 1)?);
    (b.input.is_none() && kind(a) == kind(b)).then_some(i + 1)
}

/// A second line like `i`, for the next deck, without codes.
fn duplicate(s: &mut MidiSetting, i: usize) -> Option<usize> {
    let mut r = s.rows.get(i)?.clone();
    (r.input, r.output) = (None, None);
    if (1..4).contains(&r.deck) {
        r.deck += 1;
    }
    s.rows.insert(i + 1, r);
    Some(i + 1)
}

/// The lines of a tab.
fn lines(s: &MidiSetting, own: &[Own], tab: Tab, sort: Option<(usize, bool)>) -> Vec<Line> {
    let mut v: Vec<Line> = own.iter().filter(|o| o.tab == tab && !s.moved.get(&o.code).is_some_and(|m| m.deleted)).map(|o| Line::Own(o.code)).collect();
    v.extend((0..s.rows.len()).filter(|&i| learn::function(&s.rows[i].function).is_some_and(|f| f.tab == tab)).map(Line::User));
    if let Some((col, up)) = sort {
        v.sort_by_cached_key(|l| cells(s, own, *l)[col].to_lowercase());
        if !up {
            v.reverse();
        }
    }
    v
}

fn hex(c: Option<u16>) -> String {
    c.map(|c| format!("{c:04X}")).unwrap_or_default()
}

/// What a line shows.
fn cells(s: &MidiSetting, own: &[Own], line: Line) -> [String; 6] {
    let deck = |d: u8| if d == 0 { String::new() } else { d.to_string() };
    match line {
        Line::User(i) => {
            let r = &s.rows[i];
            let f = learn::function(&r.function);
            let kind = r.kind.or(f.map(|f| f.kind)).map_or("", Kind::name);
            let comment = r.comment.clone().or(f.map(|f| f.comment.clone())).unwrap_or_default();
            [f.map_or(&r.function, |f| &f.label).clone(), deck(r.deck), hex(r.input), kind.into(), hex(r.output), comment]
        }
        Line::Own(c) => {
            let Some(o) = own.iter().find(|o| o.code == c) else { return Default::default() };
            let now = s.moved.get(&c).map_or(Some(c), |m| m.input);
            // What it does, then where it is, as the mappings write it.
            let short = o.name.split(", ").next().unwrap_or_default();
            [short.into(), deck(o.deck), hex(now), o.kind.name().into(), String::new(), o.name.clone()]
        }
    }
}

/// The names of the other lines with this line's MIDI IN, on any tab: they all work at once.
fn sharing(s: &MidiSetting, own: &[Own], line: Line) -> Vec<String> {
    let input = |l: Line| match l {
        Line::User(i) => s.rows[i].input,
        Line::Own(c) => s.moved.get(&c).map_or(Some(c), |m| m.input),
    };
    let Some(code) = input(line) else { return Vec::new() };
    let all = own.iter().map(|o| Line::Own(o.code)).chain((0..s.rows.len()).map(Line::User));
    all.filter(|l| *l != line && input(*l) == Some(code)).map(|l| cells(s, own, l)[0].clone()).collect()
}

/// rekordbox's own file for a device, if rekordbox is installed: what an exported file changed is
/// told from it.
fn factory(device: &str) -> Option<String> {
    let dirs = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    let mut apps: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        for d in dirs(Path::new("/Applications")) {
            apps.push(d.join("Contents/Resources"));
            apps.push(d.join("rekordbox.app/Contents/Resources"));
        }
    } else if let Some(pf) = std::env::var_os("ProgramFiles") {
        for maker in ["rekordbox", "Pioneer"] {
            for d in dirs(&Path::new(&pf).join(maker)) {
                apps.push(d.join("Resources"));
                apps.push(d);
            }
        }
    }
    apps.iter()
        .filter(|a| a.to_string_lossy().to_lowercase().contains("rekordbox"))
        .flat_map(|a| std::fs::read_dir(a.join("MidiMappings")).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("csv")))
        .find_map(|p| {
            let text = read_text(&p).ok()?;
            (rbcsv::device(&text)? == device).then_some(text)
        })
}

fn read_text(p: &Path) -> std::io::Result<String> {
    Ok(String::from_utf8_lossy(&std::fs::read(p)?).into_owned())
}

impl App {
    /// The top bar's MIDI button.
    pub(crate) fn open_midi_setting(&mut self) {
        self.ctl.midi.open = true;
    }

    fn midi_controls(&mut self, key: &str) -> Vec<Own> {
        let file = self.prefs.controllers.get(key).map(|p| p.mapping.clone()).unwrap_or_default();
        if self.ctl.midi.own.as_ref().is_none_or(|o| o.0 != file) {
            let own = self.ctl.manager.as_ref().and_then(|m| m.mappings.iter().find(|m| crate::controllers::file_of(m) == file)).map(learn::own).unwrap_or_default();
            self.ctl.midi.own = Some((file, own));
        }
        self.ctl.midi.own.as_ref().map(|o| o.1.clone()).unwrap_or_default()
    }

    /// Keep a changed setting and give it to the controller.
    fn set_midi(&mut self, key: &str, s: MidiSetting) {
        let p = self.prefs.controllers.entry(key.to_string()).or_default();
        if p.midi == s {
            return;
        }
        // One no mapping is made for starts with its first function.
        p.enabled |= p.mapping.is_empty() && !s.is_empty();
        p.midi = s.clone();
        if let Some(m) = &self.ctl.manager {
            m.set_user(key, s);
        }
        self.save_prefs();
    }

    /// Codes the controller sent while LEARN waits.
    pub(crate) fn midi_learn_tick(&mut self) {
        let key = self.ctl.midi.device.clone().filter(|_| self.ctl.midi.open);
        if let Some(key) = &key {
            let codes = self.ctl.manager.as_ref().map(|m| m.take_learned()).unwrap_or_default();
            for code in codes {
                self.midi_learned(key, code);
            }
        }
        // What to wait for now.
        let w = &self.ctl.midi;
        let want = key.filter(|_| w.learn).and_then(|key| {
            let (kind, mode) = match w.selected? {
                Line::User(i) => {
                    let r = self.prefs.controllers.get(&key)?.midi.rows.get(i)?;
                    let f = learn::function(&r.function)?;
                    (r.kind.unwrap_or(f.kind), matches!(f.act, Act::Mode(_)))
                }
                Line::Own(c) => (w.own.as_ref()?.1.iter().find(|o| o.code == c)?.kind, false),
            };
            Some((key, kind, mode))
        });
        if want != self.ctl.midi.waiting {
            if let Some(m) = &self.ctl.manager {
                m.learn(want.clone());
            }
            self.ctl.midi.waiting = want;
        }
    }

    fn midi_learned(&mut self, key: &str, code: u16) {
        let w = &self.ctl.midi;
        let (true, Some(line)) = (w.learn && w.last != Some(code), w.selected) else { return };
        let mut s = self.prefs.controllers.get(key).map(|p| p.midi.clone()).unwrap_or_default();
        give(&mut s, line, code);
        let w = &mut self.ctl.midi;
        w.last = Some(code);
        if let Line::User(i) = line {
            if let Some(n) = next_line(&s, i) {
                w.selected = Some(Line::User(n));
                w.scroll_to = w.selected;
            }
        }
        self.set_midi(key, s);
    }

    pub(crate) fn midi_window(&mut self, ctx: &egui::Context) {
        if !self.ctl.midi.open {
            return;
        }
        let builder = egui::ViewportBuilder::default().with_title("MIDI setting").with_inner_size([980.0, 620.0]).with_min_inner_size([760.0, 360.0]);
        let mut close = false;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("rekordcraft-midi"), builder, |ctx, _class| {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK).inner_margin(12.0)).show(ctx, |ui| self.midi_content(ui));
            close = ctx.input_mut(|i| i.viewport().close_requested() || i.consume_key(egui::Modifiers::COMMAND, egui::Key::W));
        });
        if close {
            // What is being typed is kept; LEARN ends with the window.
            self.ctl.midi.typed = self.ctl.midi.edit.take();
            if let Some(key) = self.ctl.midi.device.clone() {
                let own = self.midi_controls(&key);
                self.midi_apply(None, &key, "", &own);
            }
            let w = &mut self.ctl.midi;
            (w.open, w.learn, w.edit, w.ask, w.message) = (false, false, None, None, String::new());
        }
    }

    fn midi_content(&mut self, ui: &mut egui::Ui) {
        // HID controllers send no MIDI codes.
        let devices: Vec<(String, String)> = self.ctl.devices.iter().filter(|d| d.kind == rekordcraft_control::manager::Kind::Midi).map(|d| (d.key.clone(), d.name.clone())).collect();
        if self.ctl.midi.device.as_ref().is_none_or(|k| !devices.iter().any(|d| &d.0 == k)) {
            let w = &mut self.ctl.midi;
            w.device = devices.first().map(|d| d.0.clone());
            (w.selected, w.learn, w.edit) = (None, false, None);
        }
        let mut act: Option<Do> = None;
        ui.label(RichText::new("Connected device").size(12.0).color(theme::DIM));
        ui.horizontal(|ui| {
            let now = self.ctl.midi.device.clone();
            let name = devices.iter().find(|d| Some(&d.0) == now.as_ref()).map_or("No MIDI controller is connected", |d| &d.1);
            egui::ComboBox::from_id_salt("midi-device").width(260.0).selected_text(name).show_ui(ui, |ui| {
                for (key, name) in &devices {
                    if ui.selectable_label(Some(key) == now.as_ref(), name).clicked() {
                        let w = &mut self.ctl.midi;
                        w.device = Some(key.clone());
                        (w.selected, w.learn, w.edit) = (None, false, None);
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "DEFAULT", false, now.is_some(), "Back to the controller's own mapping").clicked() {
                    act = Some(Do::Default);
                }
            });
        });
        let Some(key) = self.ctl.midi.device.clone() else { return };
        let device = devices.iter().find(|d| d.0 == key).map(|d| d.1.clone()).unwrap_or_default();
        let own = self.midi_controls(&key);
        let setting = self.prefs.controllers.get(&key).map(|p| p.midi.clone()).unwrap_or_default();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            ui.spacing_mut().item_spacing.y = 0.0;
            for (k, (_, name)) in Tab::ALL.iter().enumerate() {
                let on = self.ctl.midi.tab == k;
                let text = RichText::new(*name).size(11.5).color(if on { Color32::WHITE } else { Color32::from_gray(0xd8) });
                if ui.add(egui::Button::new(text).fill(if on { Color32::from_gray(0x3a) } else { Color32::from_gray(0x5e) }).corner_radius(0.0).min_size(egui::vec2(74.0, 24.0))).clicked() {
                    let w = &mut self.ctl.midi;
                    w.tab = k;
                    w.typed = w.edit.take().or(w.typed.take());
                    (w.selected, w.learn) = (None, false);
                }
            }
        });
        let tab = Tab::ALL[self.ctl.midi.tab].0;
        self.midi_table(ui, &setting, &own, tab, &mut act);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let sel = self.ctl.midi.selected;
            let learn = self.ctl.midi.learn;
            if button(ui, "LEARN", learn, sel.is_some(), "Press or turn something on the controller: the selected line gets it").clicked() {
                let w = &mut self.ctl.midi;
                (w.learn, w.last) = (!learn, None);
            }
            ui.add_enabled_ui(!learn, |ui| {
                let add = egui::Button::new(RichText::new("ADD").size(12.0).color(Color32::WHITE)).fill(BOX).min_size(egui::vec2(112.0, 24.0));
                egui::containers::menu::MenuButton::from_button(add).ui(ui, |ui| add_menu(ui, tab, &mut act)).0.on_hover_text("Add a function of this tab");
                if button(ui, "DUPLICATE", false, matches!(sel, Some(Line::User(_))), "Add the same function once more, for the next deck").clicked() {
                    act = Some(Do::Duplicate);
                }
                if button(ui, "DELETE", false, sel.is_some(), "Take the selected line out").clicked() {
                    act = Some(Do::Delete);
                }
                ui.add_space(40.0);
                if button(ui, "IMPORT", false, true, "Read a MIDI setting file (.csv), rekordbox's too").clicked() {
                    act = Some(Do::Import);
                }
                if button(ui, "EXPORT", false, true, "Save this MIDI setting as a file").clicked() {
                    act = Some(Do::Export);
                }
            });
        });
        let hint = match () {
            _ if self.prefs.controllers.get(&key).is_some_and(|p| !p.enabled && !p.mapping.is_empty()) => "This controller is off: turn it on in Preferences › Controller",
            _ if self.ctl.midi.learn => "Waiting for the controller…",
            _ => &self.ctl.midi.message,
        };
        ui.add_space(4.0);
        ui.label(RichText::new(hint).size(12.0).color(theme::DIM));
        self.midi_ask(ui, &key, &device);
        self.midi_apply(act, &key, &device, &own);
    }

    /// What was typed, then what was clicked: one click may end the first and begin the second.
    fn midi_apply(&mut self, act: Option<Do>, key: &str, device: &str, own: &[Own]) {
        let setting = |app: &App| app.prefs.controllers.get(key).map(|p| p.midi.clone()).unwrap_or_default();
        let mut message = String::new();
        if let Some((line, k, text)) = self.ctl.midi.typed.take() {
            let s = setting(self);
            if cells(&s, own, line)[k] != text {
                self.midi_do(Do::Text(line, k, text), key, device, s);
                message = self.ctl.midi.message.clone();
            }
        }
        if let Some(a) = act {
            let select = matches!(a, Do::Select(_));
            self.midi_do(a, key, device, setting(self));
            if select {
                self.ctl.midi.message = message;
            }
        }
    }

    fn midi_table(&mut self, ui: &mut egui::Ui, s: &MidiSetting, own: &[Own], tab: Tab, act: &mut Option<Do>) {
        let sort = self.ctl.midi.sort;
        let height = (ui.available_height() - 66.0).max(80.0);
        let (area, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
        ui.painter().rect_stroke(area, 0.0, egui::Stroke::new(1.0, Color32::from_gray(0x60)), egui::StrokeKind::Inside);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(1.0)));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = |k: usize| if k == 5 { (area.width() - COLUMNS[..5].iter().map(|c| c.1).sum::<f32>() - 14.0).max(COLUMNS[5].1.min(120.0)) } else { COLUMNS[k].1 };
        let rects = |r: egui::Rect| -> [egui::Rect; 6] {
            let mut x = r.left() + 6.0;
            std::array::from_fn(|k| {
                let c = egui::Rect::from_min_size(egui::pos2(x, r.top()), egui::vec2(width(k) - 6.0, r.height()));
                x += width(k);
                c
            })
        };
        let (head, _) = ui.allocate_exact_size(egui::vec2(area.width() - 2.0, 20.0), Sense::hover());
        ui.painter().rect_filled(head, 0.0, HEAD);
        for (k, c) in rects(head).into_iter().enumerate() {
            if k > 0 {
                ui.painter().vline(c.left() - 5.0, head.shrink(3.0).y_range(), egui::Stroke::new(1.0, LINE));
            }
            let resp = ui.interact(c, ui.scope_id().with(("midi-head", k)), Sense::click());
            let mark = match sort {
                Some((at, up)) if at == k => if up { "  ▲" } else { "  ▼" },
                _ => "",
            };
            ui.painter().text(c.left_center(), egui::Align2::LEFT_CENTER, format!("{}{mark}", COLUMNS[k].0), egui::FontId::proportional(11.0), Color32::from_gray(0xb0));
            if resp.clicked() {
                self.ctl.midi.sort = match sort {
                    Some((at, true)) if at == k => Some((k, false)),
                    Some((at, false)) if at == k => None,
                    _ => Some((k, true)),
                };
            }
        }
        let shown = lines(s, own, tab, sort);
        let to = self.ctl.midi.scroll_to.take().and_then(|l| shown.iter().position(|x| *x == l));
        let mut scroll = egui::ScrollArea::vertical().id_salt(("midi-list", self.ctl.midi.tab)).auto_shrink([false, false]);
        if let Some(n) = to {
            scroll = scroll.vertical_scroll_offset((n as f32 * ROW_H - ui.available_height() / 2.0).max(0.0));
        }
        scroll.show_rows(ui, ROW_H, shown.len(), |ui, range| {
            for n in range {
                let line = shown[n];
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_H), Sense::click());
                let selected = self.ctl.midi.selected == Some(line);
                let fill = if selected { SELECTED } else if n % 2 == 1 { Color32::from_gray(0x12) } else { Color32::BLACK };
                ui.painter().rect_filled(r, 0.0, fill);
                ui.painter().vline(rects(r)[1].left() - 5.0, r.y_range(), egui::Stroke::new(1.0, LINE));
                let text = cells(s, own, line);
                let shared = sharing(s, own, line);
                let at = rects(r);
                let user = match line {
                    Line::User(i) => Some((i, &s.rows[i])),
                    Line::Own(_) => None,
                };
                let f: Option<&'static Function> = user.and_then(|u| learn::function(&u.1.function));
                for (k, c) in at.into_iter().enumerate() {
                    let cell = c.shrink2(egui::vec2(0.0, 2.0));
                    match (k, f, user) {
                        (1, Some(f), Some((i, r))) if f.deck => {
                            let mut d = r.deck;
                            combo(ui, cell, ("midi-deck", i), &d.to_string(), |ui| {
                                for n in 1..=4 {
                                    ui.selectable_value(&mut d, n, n.to_string());
                                }
                            });
                            if d != r.deck {
                                *act = Some(Do::Deck(i, d));
                            }
                        }
                        (3, Some(f), Some((i, r))) => {
                            let now = r.kind.unwrap_or(f.kind);
                            let mut t = now;
                            combo(ui, cell, ("midi-type", i), now.name(), |ui| {
                                for o in Kind::ALL.into_iter().filter(|o| o.pressed() == f.kind.pressed()) {
                                    ui.selectable_value(&mut t, o, o.name());
                                }
                            });
                            if t != now {
                                *act = Some(Do::Type(i, t));
                            }
                        }
                        _ => {
                            let can = k == 2 || (k == 5 && user.is_some()) || (k == 4 && f.is_some_and(|f| f.light != Light::None));
                            if can && self.midi_field(ui, cell, line, k, &text[k], act) {
                                continue;
                            }
                            let col = match () {
                                _ if k == 2 && !shared.is_empty() => SHARED,
                                _ if user.is_none() && !selected => Color32::from_gray(0xb4),
                                _ => Color32::WHITE,
                            };
                            let size = if k == 0 { 14.0 } else { 12.0 };
                            ui.painter().with_clip_rect(c.intersect(ui.clip_rect())).text(c.left_center(), egui::Align2::LEFT_CENTER, &text[k], egui::FontId::proportional(size), col);
                        }
                    }
                }
                if resp.clicked() || resp.secondary_clicked() {
                    *act = act.take().or(Some(Do::Select(line)));
                }
                if !shared.is_empty() {
                    resp.on_hover_text(format!("{} is also on: {}. They all work; clear MIDI IN of what is not needed.", text[2], shared.join(", ")));
                } else if text[0].len() > 34 || text[5].len() > 40 {
                    resp.on_hover_text(if user.is_some() { &text[0] } else { &text[5] });
                }
            }
        });
    }

    /// A field typed in after a click on it in the selected line, or a double click. Whether it
    /// is shown.
    fn midi_field(&mut self, ui: &mut egui::Ui, c: egui::Rect, line: Line, k: usize, text: &str, act: &mut Option<Do>) -> bool {
        let w = &mut self.ctl.midi;
        let id = ui.scope_id().with(("midi-field", line, k));
        if let Some((_, col, typed)) = w.edit.as_mut().filter(|e| (e.0, e.1) == (line, k)) {
            let resp = ui.put(c, egui::TextEdit::singleline(typed).id(id).font(egui::FontId::proportional(12.0)).background_color(BOX).char_limit(if *col == 5 { 200 } else { 4 }));
            if resp.lost_focus() {
                let done = w.edit.take();
                if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    w.typed = done;
                }
            }
            return true;
        }
        let resp = ui.interact(c, id.with("open"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text);
        if resp.clicked() {
            if w.selected == Some(line) && !w.learn {
                w.edit = Some((line, k, text.to_string()));
                ui.memory_mut(|m| m.request_focus(id));
            } else {
                *act = Some(Do::Select(line));
            }
        }
        false
    }

    fn midi_ask(&mut self, ui: &mut egui::Ui, key: &str, device: &str) {
        let Some(ask) = self.ctl.midi.ask else { return };
        let mut answer = None;
        egui::Window::new("MIDI setting").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ui.ctx(), |ui| {
            ui.label(match ask {
                Ask::Export => "Do you want to export the current MIDI setting first?\nIMPORT replaces it.",
                Ask::Default => "Reset the MIDI setting of this controller?\nThe functions added here are removed.",
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Yes").clicked() {
                    answer = Some(true);
                }
                if ui.button("No").clicked() {
                    answer = Some(false);
                }
            });
        });
        let Some(yes) = answer else { return };
        self.ctl.midi.ask = None;
        match ask {
            Ask::Export => {
                if !yes || self.midi_export(key, device) {
                    self.midi_import(key);
                }
            }
            Ask::Default if yes => {
                self.set_midi(key, MidiSetting::default());
                self.ctl.midi.selected = None;
            }
            Ask::Default => {}
        }
    }

    fn midi_do(&mut self, a: Do, key: &str, device: &str, mut s: MidiSetting) {
        let sel = self.ctl.midi.selected;
        self.ctl.midi.message.clear();
        match a {
            Do::Select(l) => {
                self.ctl.midi.selected = Some(l);
                self.ctl.midi.last = None;
            }
            Do::Deck(i, d) => {
                s.rows[i].deck = d;
                self.ctl.midi.selected = Some(Line::User(i));
            }
            Do::Type(i, t) => {
                s.rows[i].kind = Some(t);
                self.ctl.midi.selected = Some(Line::User(i));
            }
            Do::Text(l, 5, t) => {
                if let Line::User(i) = l {
                    s.rows[i].comment = Some(t);
                }
            }
            Do::Text(l, k, t) => {
                let code = learn::parse_code(&t);
                if code.is_none() && !t.trim().is_empty() {
                    self.ctl.midi.message = format!("{t} is not a MIDI code: four hex digits, 9 or B first (900B, B013)");
                    return;
                }
                match (k, l, code) {
                    (2, l, Some(c)) => give(&mut s, l, c),
                    (2, Line::User(i), None) => s.clear(i),
                    (2, Line::Own(from), None) => {
                        s.moved.insert(from, Moved::default());
                    }
                    (_, Line::User(i), c) => s.rows[i].output = c,
                    _ => {}
                }
            }
            Do::Add(rows) => {
                let first = s.rows.len();
                s.rows.extend(rows.into_iter().map(|(f, deck)| Row { function: f.into(), deck, ..Default::default() }));
                let w = &mut self.ctl.midi;
                w.selected = Some(Line::User(first));
                w.scroll_to = w.selected;
                w.sort = None;
            }
            Do::Duplicate => {
                if let Some(Line::User(i)) = sel {
                    let n = duplicate(&mut s, i).map(Line::User);
                    (self.ctl.midi.selected, self.ctl.midi.scroll_to) = (n, n);
                }
            }
            Do::Delete => {
                match sel {
                    Some(Line::User(i)) if i < s.rows.len() => {
                        s.rows.remove(i);
                    }
                    Some(Line::Own(c)) => {
                        s.moved.insert(c, Moved { input: None, deleted: true });
                    }
                    _ => {}
                }
                self.ctl.midi.selected = None;
            }
            Do::Import if s.is_empty() => return self.midi_import(key),
            Do::Import => self.ctl.midi.ask = Some(Ask::Export),
            Do::Export => {
                self.midi_export(key, device);
            }
            Do::Default => self.ctl.midi.ask = Some(Ask::Default),
        }
        self.set_midi(key, s);
    }

    /// Whether a file was written.
    fn midi_export(&mut self, key: &str, device: &str) -> bool {
        let Some(p) = rfd::FileDialog::new().add_filter("MIDI setting", &["csv"]).set_file_name(format!("{device}.midi.csv")).save_file() else { return false };
        let s = self.prefs.controllers.get(key).map(|p| p.midi.clone()).unwrap_or_default();
        let done = std::fs::write(&p, rbcsv::write(device, &s));
        self.ctl.midi.message = match &done {
            Ok(()) => format!("Exported to {}", p.display()),
            Err(e) => format!("Could not export: {e}"),
        };
        done.is_ok()
    }

    fn midi_import(&mut self, key: &str) {
        if let Some(p) = rfd::FileDialog::new().add_filter("MIDI setting", &["csv"]).pick_file() {
            self.midi_import_file(key, &p);
        }
    }

    fn midi_import_file(&mut self, key: &str, p: &Path) {
        let known: BTreeSet<u16> = self.midi_controls(key).iter().map(|o| o.code).collect();
        let read = read_text(p).map_err(|e| e.to_string()).and_then(|t| {
            let factory = rbcsv::device(&t).and_then(factory);
            rbcsv::read(&t, factory.as_deref(), &known)
        });
        self.ctl.midi.message = match read {
            Err(e) => format!("Could not import: {e}"),
            Ok(i) => {
                let n = i.setting.rows.len();
                let mut m = if i.setting.is_empty() { "Imported: the file has the factory setting, nothing is changed in it".into() } else { format!("Imported: {n} assignments differ from the factory setting") };
                if !i.unknown.is_empty() {
                    m += &format!(". Not in rekordcraft: {}", i.unknown.join(", "));
                }
                self.ctl.midi.selected = None;
                self.set_midi(key, i.setting);
                m
            }
        };
    }
}

fn button(ui: &mut egui::Ui, text: &str, on: bool, enabled: bool, tip: &str) -> egui::Response {
    let col = if on { Color32::BLACK } else if enabled { Color32::WHITE } else { Color32::from_gray(0x60) };
    let b = egui::Button::new(RichText::new(text).size(12.0).color(col)).fill(if on { theme::ACCENT } else { BOX }).min_size(egui::vec2(112.0, 24.0));
    ui.add_enabled(enabled, b).on_hover_text(tip)
}

fn combo(ui: &mut egui::Ui, r: egui::Rect, id: impl std::hash::Hash + std::fmt::Debug, text: &str, add: impl FnOnce(&mut egui::Ui)) {
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
    ui.spacing_mut().interact_size.y = r.height();
    ui.spacing_mut().button_padding.y = 0.0;
    ui.spacing_mut().combo_width = 0.0;
    egui::ComboBox::from_id_salt(id).width(r.width() - 4.0).selected_text(RichText::new(text).size(12.0))
        .icon(|ui: &egui::Ui, r: egui::Rect, _: &egui::style::WidgetVisuals, _: bool| {
            let (c, h) = (r.center(), 4.0);
            let points = vec![c + egui::vec2(-h, -h * 0.5), c + egui::vec2(0.0, h * 0.5), c + egui::vec2(h, -h * 0.5)];
            ui.painter().add(egui::Shape::line(points, egui::Stroke::new(1.6, Color32::from_gray(0xe0))));
        })
        .show_ui(&mut ui, add);
}

/// ADD's menu: the tab's functions, the pads also eight at a time for both decks.
fn add_menu(ui: &mut egui::Ui, tab: Tab, act: &mut Option<Do>) {
    let of_tab: Vec<&'static Function> = learn::FUNCTIONS.iter().filter(|f| f.tab == tab).collect();
    let deck = |f: &Function| u8::from(f.deck);
    let mut menus: Vec<&str> = Vec::new();
    for f in &of_tab {
        if !menus.contains(&f.menu) {
            menus.push(f.menu);
        }
    }
    let item = |ui: &mut egui::Ui, f: &'static Function, act: &mut Option<Do>| {
        if ui.button(&f.label).on_hover_text(&f.comment).clicked() {
            *act = Some(Do::Add(vec![(&f.id, deck(f))]));
            ui.close();
        }
    };
    ui.set_min_width(180.0);
    theme::rb_menu_style(ui);
    egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
        for m in menus {
            let here: Vec<_> = of_tab.iter().copied().filter(|f| f.menu == m).collect();
            if m.is_empty() {
                here.into_iter().for_each(|f| item(ui, f, act));
                continue;
            }
            ui.menu_button(m, |ui| {
                egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                    for (name, eight) in eights(&here) {
                        if ui.button(RichText::new(format!("{name}, decks 1 and 2")).strong()).clicked() {
                            *act = Some(Do::Add((1..=2).flat_map(|d| eight.iter().map(move |f| (f.id.as_str(), d))).collect()));
                            ui.close();
                        }
                    }
                    here.iter().for_each(|f| item(ui, f, act));
                });
            });
        }
    });
}

/// The runs of eight pads among a menu's functions, with their names: "HotCue1–8 Delete".
fn eights<'a>(menu: &'a [&'static Function]) -> Vec<(String, &'a [&'static Function])> {
    let number = |f: &Function| f.id.strip_prefix("PAD")?.split(|c: char| !c.is_ascii_digit()).next()?.parse::<usize>().ok();
    menu.windows(8)
        .filter(|w| w.iter().all(|f| f.deck && f.kind == Kind::Pad))
        .filter_map(|w| {
            let n = number(w[0]).filter(|n| n % 8 == 1)?;
            w.iter().enumerate().all(|(k, f)| number(f) == Some(n + k)).then_some(())?;
            let label = &w[0].label;
            let name = match label.rfind(&n.to_string()) {
                Some(at) => format!("{}{n}–{}{}", &label[..at], n + 7, &label[at + n.to_string().len()..]),
                None => format!("{label}…{}", w[7].label),
            };
            Some((name, w))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_control::surface::{AppAction, PadKind};

    fn row(f: &str, deck: u8) -> Row {
        Row { function: f.into(), deck, ..Default::default() }
    }

    /// ADD on the PAD tab: rekordbox's groups in its order, STEMS as there, then our own.
    #[test]
    fn the_pad_menu_is_rekordboxs() {
        let pad: Vec<&'static Function> = learn::FUNCTIONS.iter().filter(|f| f.tab == Tab::Pad).collect();
        let mut menus: Vec<&str> = pad.iter().map(|f| f.menu).collect();
        menus.dedup();
        assert_eq!(menus, ["HotCue", "MemoryCue", "PadFX", "Slicer", "BeatJump", "BeatLoop", "ActiveCensor", "KeyShift", "Keyboard", "SampleScratch", "STEMS", "Pads of the mode on screen"]);
        let of = |m: &str| pad.iter().copied().filter(|f| f.menu == m).collect::<Vec<_>>();
        let stems: Vec<_> = of("STEMS").iter().map(|f| f.label.as_str()).collect();
        let part = |fx: &str| ["Inst", "Bass", "Vocal", "Drums"].map(|p| format!("ActiveStem {fx}{p}"));
        assert_eq!(stems, [vec!["StemsMode".to_string()], part("").to_vec(), part("FX ").to_vec()].concat());
        let runs = |m: &str| eights(&of(m)).into_iter().map(|e| e.0).collect::<Vec<_>>();
        assert_eq!(runs("HotCue"), ["HotCue1–8", "HotCue9–16", "HotCue1–8 Delete", "HotCue9–16 Delete"]);
        assert_eq!(runs("PadFX"), ["PadFX1 Pad1–8", "PadFX2 Pad1–8"]);
        assert_eq!(runs("Pads of the mode on screen"), ["Screen Pad1–8", "Screen Pad1–8 Shift"]);
        assert_eq!(runs("SampleScratch"), ["SampleScratch Pad1–8", "SampleScratch Eject Pad1–8"]);
        assert!(runs("STEMS").is_empty());
    }

    /// MIDI IN of a mapping's control erased by hand: with Enter, by a click on another line or
    /// on the same one, or by a click outside the list. Escape leaves it.
    #[test]
    fn a_code_is_erased_by_hand() {
        use egui::{pos2, Event, Key, PointerButton};
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let own: Vec<Own> = (0..4).map(|k| Own { code: 0x9700 + k, name: format!("HOT CUE {k}"), tab: Tab::Pad, deck: 1, kind: Kind::Button }).collect();
        let code_x = COLUMNS[0].1 + COLUMNS[1].1 + 20.0;
        let line_y = |n: usize| 21.0 + ROW_H * (n as f32 + 0.5);
        #[derive(Debug, Clone, Copy, PartialEq)]
        enum End {
            Enter,
            Line,
            Code,
            SameLine,
            Outside,
            Escape,
        }
        for end in [End::Code, End::Enter, End::Line, End::SameLine, End::Outside, End::Escape] {
            let mut app = App::test_app();
            let ctx = egui::Context::default();
            let mut time = 0.0;
            let mut frame = |app: &mut App, events: Vec<Event>| {
                time += 0.1;
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 500.0))), time: Some(time), events, ..Default::default() };
                ctx.run_ui(input, |ui| {
                    let s = app.prefs.controllers.get("x").map(|p| p.midi.clone()).unwrap_or_default();
                    let mut act = None;
                    app.midi_table(ui, &s, &own, Tab::Pad, &mut act);
                    app.midi_apply(act, "x", "x", &own);
                })
                .textures_delta
                .clear();
            };
            let mut click = |app: &mut App, x: f32, y: f32| {
                let pos = pos2(x, y);
                let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
                for events in [vec![Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![], vec![]] {
                    frame(app, events);
                }
            };
            click(&mut app, code_x, line_y(1));
            assert_eq!(app.ctl.midi.selected, Some(Line::Own(0x9701)));
            click(&mut app, code_x, line_y(1));
            app.ctl.midi.edit.as_mut().expect("a field").2.clear();
            match end {
                End::Line => click(&mut app, 60.0, line_y(3)),
                End::Code => click(&mut app, code_x, line_y(3)),
                End::SameLine => click(&mut app, 60.0, line_y(1)),
                End::Outside => click(&mut app, 60.0, 470.0),
                End::Enter | End::Escape => {
                    let key = if end == End::Enter { Key::Enter } else { Key::Escape };
                    frame(&mut app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
                    frame(&mut app, vec![]);
                }
            }
            assert!(app.ctl.midi.edit.is_none(), "{end:?}: still a field");
            let to = app.prefs.controllers.get("x").map(|p| p.midi.to_mapping(0x9701)).unwrap_or(vec![0x9701]);
            assert_eq!(to.is_empty(), end != End::Escape, "{end:?}");
            let selected = if matches!(end, End::Line | End::Code) { 0x9703 } else { 0x9701 };
            assert_eq!(app.ctl.midi.selected, Some(Line::Own(selected)), "{end:?}");
        }
    }

    /// A code on two lines is seen on both, until one of them is cleared.
    #[test]
    fn lines_with_one_code_are_named() {
        let own = [Own { code: 0x9700, name: "HOT CUE A, press".into(), tab: Tab::Pad, deck: 1, kind: Kind::Button }];
        let mut s = MidiSetting::default();
        s.rows.push(Row { function: "ActivePartVocal".into(), deck: 1, ..Default::default() });
        assert!(sharing(&s, &own, Line::Own(0x9700)).is_empty());
        give(&mut s, Line::User(0), 0x9700);
        assert_eq!(sharing(&s, &own, Line::Own(0x9700)), ["ActiveStem Vocal"]);
        assert_eq!(sharing(&s, &own, Line::User(0)), ["HOT CUE A"]);
        s.clear(0);
        assert!(sharing(&s, &own, Line::Own(0x9700)).is_empty());
        assert_eq!(s.rows[0].output, None);
    }

    /// Eight pads in a row: LEARN goes on by itself and stops at the last; a button held or
    /// pressed twice gives one code.
    #[test]
    fn learn_goes_through_the_pads() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let mut app = App::test_app();
        let s = MidiSetting { rows: vec![row("PAD1", 1), row("PAD2", 1), row("Stems", 1)], ..Default::default() };
        app.set_midi("x", s);
        let w = &mut app.ctl.midi;
        (w.learn, w.selected) = (true, Some(Line::User(0)));
        for code in [0x9720, 0x9720, 0x9721, 0x9721] {
            app.midi_learned("x", code);
        }
        let p = &app.prefs.controllers["x"];
        assert_eq!(p.midi.rows.iter().map(|r| r.input).collect::<Vec<_>>(), [Some(0x9720), Some(0x9721), None]);
        assert_eq!(p.midi.rows[1].output, Some(0x9721));
        assert!(p.enabled, "a controller without a mapping starts");
        assert_eq!(app.ctl.midi.selected, Some(Line::User(1)));
        let kept: crate::controllers::ControllerPref = serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap();
        assert_eq!(kept.midi, p.midi);
    }

    #[test]
    fn a_duplicate_is_for_the_next_deck() {
        let mut s = MidiSetting { rows: vec![Row { input: Some(0x9001), ..row("Slip", 1) }], ..Default::default() };
        assert_eq!(duplicate(&mut s, 0), Some(1));
        assert_eq!((s.rows[1].deck, s.rows[1].input), (2, None));
    }

    /// The pads of the mode on screen: STEMS mutes parts; another mode, other work.
    #[test]
    fn a_controllers_pads_play_the_mode_on_screen() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let mut app = App::test_app();
        let c = app.perf.decks[0].player.controls();
        // As the controllers register them; a second `Surface` would take another test's presses.
        rekordcraft_control::surface::register_lights(&crate::audio::engine().controls, "[Channel1]");
        let pad = |app: &mut App, kind, pad, down| app.controller_action(AppAction::Pad { group: "[Channel1]".into(), kind, pad, down });
        app.prefs.settings.stems.enabled = true;
        app.controller_action(AppAction::PadMode { group: "[Channel1]".into(), mode: 10 });
        app.controller_lights();
        let lit = |n: usize| crate::audio::engine().controls.find("[Channel1]", &format!("rekordcraft_pad_{n}_lit")).unwrap().get();
        assert_eq!((lit(1), lit(5)), (1.0, 1.0));
        assert_eq!(crate::audio::engine().controls.find("[Channel1]", "rekordcraft_pad_mode_shown").unwrap().get(), 10.0);
        // FX VOCAL needs no track.
        pad(&mut app, PadKind::Screen, 4, true);
        pad(&mut app, PadKind::Screen, 4, false);
        app.controller_lights();
        assert_eq!((lit(1), lit(5)), (1.0, 0.0));
        pad(&mut app, PadKind::StemFx, 0, true);
        app.controller_lights();
        assert_eq!(lit(5), 1.0);
        // HOT CUE: held while the mode changes, still let go.
        app.controller_action(AppAction::PadMode { group: "[Channel1]".into(), mode: 1 });
        pad(&mut app, PadKind::Screen, 2, true);
        assert_eq!(c.p.hotcues[2].activate.get(), 1.0);
        app.controller_action(AppAction::PadMode { group: "[Channel1]".into(), mode: 10 });
        pad(&mut app, PadKind::Screen, 2, false);
        assert_eq!(c.p.hotcues[2].activate.get(), 0.0);
        // A pad of one mode works while another is on screen; pages stop at the ends.
        app.controller_action(AppAction::PadMode { group: "[Channel1]".into(), mode: 1 });
        for on in [0.0, 1.0] {
            pad(&mut app, PadKind::Mode(10), 4, true);
            app.controller_lights();
            assert_eq!(crate::audio::engine().controls.find("[Channel1]", "rekordcraft_fx_part_1_lit").unwrap().get(), on);
        }
        for _ in 0..9 {
            pad(&mut app, PadKind::Page(7), 0, true);
        }
        for _ in 0..2 {
            pad(&mut app, PadKind::Page(7), 1, true);
        }
        assert_eq!(app.pad_pages(0)[1], 2);
    }

    #[test]
    fn a_file_is_imported() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let mut app = App::test_app();
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("x.midi.csv");
        std::fs::write(&f, "@file,1,No Such Controller\r\n#name\r\nStems,,Button,9020,0,1,,,9020,0,1,,,,STEMS\r\n").unwrap();
        app.midi_import_file("x", &f);
        let rows = &app.prefs.controllers["x"].midi.rows;
        assert_eq!(rows.iter().map(|r| (r.deck, r.input)).collect::<Vec<_>>(), [(1, Some(0x9020)), (2, Some(0x9120))]);
        std::fs::write(&f, "something else").unwrap();
        app.midi_import_file("x", &f);
        assert!(app.ctl.midi.message.starts_with("Could not import"));
        assert_eq!(app.prefs.controllers["x"].midi.rows.len(), 2, "the setting stays");
    }
}
