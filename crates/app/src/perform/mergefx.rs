//! MERGE FX (rekordbox's manual, p. 185): the MFX row of the effect panel, laid out as rekordbox
//! 7's, and the "MERGE FX Settings" window. The effect itself runs in the engine
//! (`rekordcraft_engine::merge`), which goes on by its controls alone.

use super::{chevron_down, draw_gear, e, knob, press, theme, BTN_HOVER, DECK_BG};
use crate::App;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use rekordcraft_engine::merge::{self, Clip, Pattern, BUILD_FX, BUILD_SAMPLES, DEFAULTS, DROP_SAMPLES, PRESETS, RELEASE_FX, TYPES, UNITS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// The row's height in units of 1/1383 of the window.
pub const HEIGHT: f32 = 30.0;
/// The most of a sampler slot's sound that is used, in seconds.
const MOST_S: usize = 60;
/// The sampler: banks of slots.
const BANKS: usize = 4;
const SLOTS: usize = 16;

/// A preset changed in the settings window, its parts as indices of the engine's lists.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Custom {
    pub build_fx: usize,
    pub build_sample: usize,
    pub release_fx: usize,
    pub drop_sample: usize,
    /// The sampler slots (of the 64 of all banks) REPEAT SAMPLE and SAMPLER play.
    pub slots: [Option<usize>; 2],
}

impl Custom {
    fn of(preset: usize) -> Self {
        let p = PRESETS[preset].1;
        Custom { build_fx: p.build_fx, build_sample: p.build_sample, release_fx: p.release_fx, drop_sample: p.drop_sample, slots: [None; 2] }
    }

    fn pattern(&self) -> Pattern {
        Pattern { build_fx: self.build_fx, build_sample: self.build_sample, release_fx: self.release_fx, drop_sample: self.drop_sample }
    }

    /// The slot part 0 (BUILD SAMPLE) or 1 (DROP SAMPLE) needs, if it plays one.
    fn slot(&self, part: usize) -> Option<usize> {
        let wants = if part == 0 { wants_slot(BUILD_SAMPLES, self.build_sample) } else { wants_slot(DROP_SAMPLES, self.drop_sample) };
        self.slots[part].filter(|_| wants)
    }
}

/// Whether entry `k` of a list plays a sampler slot.
fn wants_slot<const N: usize>(list: [&str; N], k: usize) -> bool {
    list.get(k).is_some_and(|n| n.contains("SAMPLE"))
}

/// One of MERGE FX1–4: its preset, and the presets changed for it.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TypePrefs {
    pub preset: usize,
    pub custom: BTreeMap<usize, Custom>,
}

impl TypePrefs {
    fn preset(&self) -> usize {
        self.preset.min(PRESETS.len() - 1)
    }

    fn now(&self) -> Custom {
        self.custom.get(&self.preset()).cloned().unwrap_or_else(|| Custom::of(self.preset()))
    }

    /// Keep `c` for the preset, or nothing when it is the preset as it came.
    fn set(&mut self, c: Custom) {
        let k = self.preset();
        if c == Custom::of(k) {
            self.custom.remove(&k);
        } else {
            self.custom.insert(k, c);
        }
    }

    fn changed(&self) -> bool {
        self.custom.contains_key(&self.preset())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MergePrefs {
    pub types: [TypePrefs; TYPES],
    /// The settings window's lock.
    pub locked: bool,
    /// Each unit's deck (0 is 1 or 2, 1 is 3 or 4) and MERGE FX.
    pub decks: [usize; UNITS],
    pub kinds: [usize; UNITS],
    pub volume: f64,
}

impl Default for MergePrefs {
    fn default() -> Self {
        MergePrefs { types: DEFAULTS.map(|preset| TypePrefs { preset, custom: BTreeMap::new() }), locked: false, decks: [0; UNITS], kinds: [0; UNITS], volume: 0.5 }
    }
}

/// A sampler slot's sound on its way to the engine.
#[derive(Default)]
struct Loading {
    of: Option<PathBuf>,
    rx: Option<Receiver<Result<Clip, String>>>,
}

#[derive(Default)]
pub struct MergeFx {
    /// The engine's controls have what the preferences say.
    live: bool,
    settings: bool,
    unsaved: bool,
    clips: [[Loading; 2]; TYPES],
}

fn read(path: &Path) -> Result<Clip, String> {
    let (mut out, mut rate) = (Vec::new(), 44_100);
    rekordcraft_core::analysis::decode_file(path, |buf, ch, r| {
        rate = r;
        for x in buf.chunks_exact(ch) {
            if out.len() < MOST_S * r as usize * 2 {
                out.extend([x[0], x[usize::from(ch > 1)]]);
            }
        }
    })
    .map_err(|e| format!("{e:#}"))?;
    Ok((Arc::new(out), rate))
}

/// "1-3": bank 1's slot 3, of the 64 slots' `i`.
fn slot_name(i: usize) -> String {
    format!("{}-{}", i / SLOTS + 1, i % SLOTS + 1)
}

impl App {
    /// Every frame of PERFORMANCE: the choices to the engine and back, the sampler slots' sounds.
    pub(super) fn merge_tick(&mut self, ctx: &egui::Context) {
        let c = &e().merge;
        if !self.prefs.settings.controller.merge_fx {
            self.perf.merge.live = false;
            return;
        }
        let first = !std::mem::replace(&mut self.perf.merge.live, true);
        let p = &mut self.prefs.perf_merge;
        if first {
            e().set(&c.volume, p.volume.clamp(0.0, 1.0));
            for (u, (deck, kind)) in c.units.iter().zip(p.decks.iter().zip(&p.kinds)) {
                e().set(&u.deck, (*deck).min(1) as f64);
                e().set(&u.kind, (*kind).min(TYPES - 1) as f64);
            }
        }
        // From here the controls lead: a controller may change them as well.
        let now = (c.units.each_ref().map(|u| u.deck.get() as usize), c.units.each_ref().map(|u| u.kind.get() as usize), c.volume.get());
        if (p.decks, p.kinds, p.volume) != now {
            (p.decks, p.kinds, p.volume) = now;
            self.perf.merge.unsaved = true;
        }
        if self.perf.merge.unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.perf.merge.unsaved = false;
            self.save_prefs();
        }
        if c.units.iter().any(|u| u.state.get() != merge::OFF) {
            ctx.request_repaint();
        }
        for t in 0..TYPES {
            let now = self.prefs.perf_merge.types[t].now();
            if c.pattern(t) != now.pattern() {
                c.set_pattern(t, now.pattern());
            }
            for part in 0..2 {
                let path = now.slot(part).and_then(|i| self.prefs.perf_sampler.get(i)).and_then(|id| self.lib.track(*id)).map(|t| t.path.clone());
                let l = &mut self.perf.merge.clips[t][part];
                if l.of != path {
                    e().set_merge_clip(t, part, None);
                    *l = Loading { of: path.clone(), rx: None };
                    if let Some(path) = path {
                        let (tx, rx) = channel();
                        l.rx = Some(rx);
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(read(&path));
                            ctx.request_repaint();
                        });
                    }
                }
                if let Some(r) = l.rx.as_ref().and_then(|r| r.try_recv().ok()) {
                    l.rx = None;
                    match r {
                        Ok(clip) => e().set_merge_clip(t, part, Some(clip)),
                        Err(err) => self.status = format!("Could not load the sample: {err}"),
                    }
                }
            }
        }
    }

    /// The MFX row: MFX1 (decks 1 and 3) on the left, MFX2 (2 and 4) from the middle, SAMPLE VOL
    /// and the settings at the right end. Places from rekordbox 7's `MFXUnitPanel`.
    pub(super) fn merge_panel(&mut self, ui: &mut egui::Ui, r: Rect, u: f32) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, DECK_BG);
        p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, Color32::BLACK));
        let c = &e().merge;
        let y = r.center().y;
        let small = theme::bold(7.5 * u);
        for (n, uc) in c.units.iter().enumerate() {
            let x0 = r.left() + if n == 0 { 0.0 } else { r.width() / 2.0 };
            let at = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x0 + x * u, y - 9.0 * u), Vec2::new(w, 18.0) * u);
            if n > 0 {
                p.line_segment([Pos2::new(x0, r.top()), Pos2::new(x0, r.bottom())], Stroke::new(1.0, Color32::BLACK));
            }
            p.text(Pos2::new(x0 + 8.0 * u, y), egui::Align2::LEFT_CENTER, format!("MFX{}", n + 1), theme::bold(8.5 * u), Color32::from_gray(0x80));
            for (k, a) in uc.assign.iter().enumerate() {
                let b = at(64.0 + 20.0 * k as f32, 18.0);
                let deck = n + 1 + 2 * k;
                let resp = ui.interact(b, ui.scope_id().with(("mfx-deck", n, k)), Sense::click()).on_hover_text(format!("MERGE FX on deck {deck}"));
                let lit = uc.deck.get() as usize == k;
                p.rect_filled(b, 0.0, if lit { theme::ACCENT } else if resp.hovered() { BTN_HOVER } else { Color32::BLACK });
                p.text(b.center(), egui::Align2::CENTER_CENTER, deck, small.clone(), Color32::WHITE);
                if resp.clicked() {
                    press(a, true);
                    press(a, false);
                }
            }
            // The button, with its MERGE FX's name; then up and down through the four.
            let on = uc.enabled.get_bool();
            let b = at(120.0, 68.0);
            let kind = uc.kind.get() as usize;
            let made = &self.prefs.perf_merge.types[kind.min(TYPES - 1)];
            let resp = ui.interact(b, ui.scope_id().with(("mfx-on", n)), Sense::click());
            let releasing = uc.state.get() == merge::RELEASING;
            p.rect_filled(b, 1.5, if on { theme::ACCENT } else if resp.hovered() { BTN_HOVER } else { Color32::BLACK });
            if releasing {
                p.rect_stroke(b, 1.5, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            p.text(b.center(), egui::Align2::CENTER_CENTER, format!("MERGE FX {}", kind + 1), small.clone(), Color32::WHITE);
            if resp.clicked() {
                if on && ui.input(|i| i.modifiers.shift) {
                    press(&uc.cancel, true);
                    press(&uc.cancel, false);
                } else {
                    e().set(&uc.enabled, f64::from(u8::from(!on)));
                }
            }
            resp.on_hover_text(format!("MERGE FX On/Off: {}\nOn: builds up on the deck. Off: releases it. Shift+click: cancels.", PRESETS[made.preset()].0));
            let arrows = at(189.0, 17.0);
            p.rect_filled(arrows, 1.5, Color32::BLACK);
            for (up, a) in [(true, &uc.prev), (false, &uc.next)] {
                let (top, bottom) = arrows.split_top_bottom_at_fraction(0.5);
                let half = if up { top } else { bottom };
                let resp = ui.interact(half, ui.scope_id().with(("mfx-type", n, up)), Sense::click()).on_hover_text("MERGE FX type");
                let col = if resp.hovered() { theme::ACCENT } else { Color32::WHITE };
                chevron_down(&p, half.center() + Vec2::new(0.0, if up { 1.0 } else { -1.0 } * u), if up { -2.6 } else { 2.6 } * u, col);
                if resp.clicked() {
                    press(a, true);
                    press(a, false);
                }
            }
            knob(ui, Pos2::new(x0 + 236.0 * u, y), 9.0 * u, &uc.knob, "MERGE FX parameter");
        }
        let right = |x: f32| Pos2::new(r.right() - x * u, y);
        p.text(right(118.0), egui::Align2::RIGHT_CENTER, "SAMPLE VOL", theme::bold(7.5 * u), Color32::from_gray(0x80));
        knob(ui, right(101.0), 8.0 * u, &c.volume, "Volume of MERGE FX's samples");
        let g = Rect::from_center_size(right(23.0), Vec2::splat(18.0 * u));
        let resp = ui.interact(g, ui.scope_id().with("mfx-settings"), Sense::click()).on_hover_text("MERGE FX Settings");
        draw_gear(&p, g.center(), 6.5 * u, if self.perf.merge.settings || resp.hovered() { theme::ACCENT } else { Color32::from_gray(0xb0) });
        if resp.clicked() {
            self.perf.merge.settings ^= true;
        }
    }

    /// The "MERGE FX Settings" window: a block for each of MERGE FX1–4.
    pub(crate) fn merge_window(&mut self, ctx: &egui::Context) {
        if !self.perf.merge.settings {
            return;
        }
        if !self.performance() || !self.prefs.settings.controller.merge_fx {
            self.perf.merge.settings = false;
            return;
        }
        let mut p = self.prefs.perf_merge.clone();
        let titles: Vec<Option<String>> = (0..BANKS * SLOTS).map(|i| self.prefs.perf_sampler.get(i).and_then(|id| self.lib.track(*id)).map(|t| t.display_title())).collect();
        let mut open = true;
        egui::Window::new("MERGE FX Settings").open(&mut open).collapsible(false).resizable(false).default_pos([200.0, 180.0]).show(ctx, |ui| {
            let gap = 10.0;
            let (all, _) = ui.allocate_exact_size(Vec2::new(BLOCK.x * 2.0 + gap, BLOCK.y * 2.0 + gap + 28.0), Sense::hover());
            let lock = Rect::from_center_size(Pos2::new(all.right() - 10.0, all.top() + 10.0), Vec2::splat(20.0));
            let resp = ui.interact(lock, ui.scope_id().with("mfx-lock"), Sense::click()).on_hover_text("Locks/unlocks setting content of MERGE FX.");
            padlock(ui.painter(), lock.center(), p.locked, if p.locked { theme::ACCENT } else { Color32::from_gray(if resp.hovered() { 0xe0 } else { 0x90 }) });
            if resp.clicked() {
                p.locked ^= true;
            }
            for t in 0..TYPES {
                let o = all.min + Vec2::new((t % 2) as f32 * (BLOCK.x + gap), 28.0 + (t / 2) as f32 * (BLOCK.y + gap));
                ui.push_id(("mfx-block", t), |ui| block(ui, o, t, &mut p.types[t], p.locked, &titles));
            }
        });
        self.perf.merge.settings = open;
        if p != self.prefs.perf_merge {
            self.prefs.perf_merge = p;
            self.save_prefs();
        }
    }
}

const BLOCK: Vec2 = Vec2::new(466.0, 205.0);
const TEXT: Color32 = Color32::from_gray(0xc0);

/// A list at `r`, white as rekordbox's; the entry picked.
#[allow(clippy::too_many_arguments)]
fn list(ui: &mut egui::Ui, r: Rect, id: &str, tip: &str, shown: &str, names: &[&str], now: usize, enabled: bool) -> Option<usize> {
    let resp = ui.interact(r, ui.scope_id().with(id), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    p.rect_filled(r, 2.0, if enabled { Color32::WHITE } else { Color32::from_gray(0x90) });
    p.with_clip_rect(Rect::from_min_max(r.min, Pos2::new(r.right() - 13.0, r.bottom()))).text(Pos2::new(r.left() + 6.0, r.center().y), egui::Align2::LEFT_CENTER, shown, egui::FontId::proportional(11.5), Color32::BLACK);
    for up in [true, false] {
        chevron_down(p, Pos2::new(r.right() - 8.0, r.center().y + if up { -4.0 } else { 4.0 }), if up { -3.0 } else { 3.0 }, Color32::from_gray(0x50));
    }
    let mut picked = None;
    egui::Popup::menu(&resp).show(|ui| {
        theme::rb_menu_style(ui);
        ui.set_min_width(r.width());
        for (k, n) in names.iter().enumerate() {
            if theme::menu_tick(ui, k == now, true, n) {
                picked = Some(k);
                ui.close();
            }
        }
    });
    resp.on_hover_text(tip);
    picked
}

fn block(ui: &mut egui::Ui, o: Pos2, t: usize, ty: &mut TypePrefs, locked: bool, titles: &[Option<String>]) {
    let p = ui.painter().clone();
    let at = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(o + Vec2::new(x0, y0), o + Vec2::new(x1, y1));
    let text = |x: f32, y: f32, align: egui::Align2, s: &str| {
        p.text(o + Vec2::new(x, y), align, s, egui::FontId::proportional(13.0), TEXT);
    };
    p.rect_filled(Rect::from_min_size(o, BLOCK), 0.0, Color32::BLACK);
    text(20.0, 95.0, egui::Align2::LEFT_CENTER, "MERGE");
    text(20.0, 110.0, egui::Align2::LEFT_CENTER, &format!("FX{}", t + 1));
    text(97.0, 20.0, egui::Align2::LEFT_CENTER, "PRESET");
    let mut c = ty.now();
    let shown = format!("{}{}", PRESETS[ty.preset()].0, if ty.changed() { " [CUSTOM]" } else { "" });
    let names = PRESETS.map(|p| p.0);
    if let Some(k) = list(ui, at(180.0, 11.0, 376.0, 29.0), "preset", "Selects the MERGE FX preset.", &shown, &names, ty.preset(), !locked) {
        ty.preset = k;
        return;
    }
    let reset = at(386.0, 10.0, 446.0, 30.0);
    let can = ty.changed() && !locked;
    let resp = ui.interact(reset, ui.scope_id().with("reset"), if can { Sense::click() } else { Sense::hover() }).on_hover_text("Returns to the default preset value.");
    let col = Color32::from_gray(if !can { 0x40 } else if resp.hovered() { 0xff } else { 0xb0 });
    p.rect_stroke(reset, 0.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
    p.text(reset.center(), egui::Align2::CENTER_CENTER, "RESET", egui::FontId::proportional(11.5), col);
    if resp.clicked() {
        ty.set(Custom::of(ty.preset()));
        return;
    }
    // Build over release over drop.
    let (dark, lighter) = (Color32::from_gray(0x24), Color32::from_gray(0x33));
    for (y0, y1, name) in [(40.0, 116.5, "BUILD"), (117.5, 155.5, "RELEASE"), (156.5, 194.5, "DROP")] {
        p.rect_filled(at(96.0, y0, 178.5, y1), 0.0, dark);
        text(137.0, (y0 + y1) / 2.0, egui::Align2::CENTER_CENTER, name);
        if y0 > 40.0 {
            let a = o + Vec2::new(137.0, y0);
            p.add(egui::Shape::line(vec![a + Vec2::new(-8.0, -1.0), a + Vec2::new(0.0, 7.0), a + Vec2::new(8.0, -1.0)], Stroke::new(1.0, Color32::BLACK)));
        }
    }
    // Name, hint, list, choice, and which sampler slot it can use.
    type Row<'a> = (&'a str, &'a str, &'a [&'a str], &'a mut usize, Option<usize>);
    let rows: [Row; 4] = [
        ("BUILD FX", "Changes the type of effect that is applied when MERGE FX is turned on.", &BUILD_FX, &mut c.build_fx, None),
        ("BUILD SAMPLE", "Changes the type of sample sound/oscillator sound that is played at the same time as the song when MERGE FX is turned on.", &BUILD_SAMPLES, &mut c.build_sample, Some(0)),
        ("RELEASE FX", "Changes the type of Release FX to be applied when MERGE FX is turned off.", &RELEASE_FX, &mut c.release_fx, None),
        ("DROP SAMPLE", "Changes the type of sample sound that is played after Release FX when MERGE FX is turned off.", &DROP_SAMPLES, &mut c.drop_sample, Some(1)),
    ];
    for (k, (name, tip, names, v, part)) in rows.into_iter().enumerate() {
        let y = 40.0 + 38.75 * k as f32;
        p.rect_filled(at(179.5, y, 456.0, y + 37.75), 0.0, lighter);
        text(189.0, y + 19.0, egui::Align2::LEFT_CENTER, name);
        let i = (*v).min(names.len() - 1);
        // The sampler slot of REPEAT SAMPLE, REPEAT UP SAMPLE and SAMPLER, in front of the list.
        let slot = part.filter(|_| names[i].contains("SAMPLE"));
        if let Some(part) = slot {
            slot_button(ui, at(291.0, y + 10.0, 313.0, y + 28.0), name, &mut c.slots[part], locked, titles);
        }
        if let Some(n) = list(ui, at(if slot.is_some() { 316.0 } else { 296.0 }, y + 10.0, 446.0, y + 28.0), name, tip, names[i], names, i, !locked) {
            *v = n;
        }
    }
    if c != ty.now() {
        ty.set(c);
    }
}

/// [?] beside a list: the sampler slot whose sound is played.
fn slot_button(ui: &mut egui::Ui, r: Rect, id: &str, slot: &mut Option<usize>, locked: bool, titles: &[Option<String>]) {
    let resp = ui.interact(r, ui.scope_id().with((id, "slot")), if locked { Sense::hover() } else { Sense::click() });
    let p = ui.painter();
    p.rect_stroke(r, 2.0, Stroke::new(1.0, if slot.is_none() { theme::ACCENT } else { Color32::from_gray(0x90) }), egui::StrokeKind::Inside);
    let shown = slot.map_or("?".to_string(), slot_name);
    p.text(r.center(), egui::Align2::CENTER_CENTER, shown, egui::FontId::proportional(if slot.is_none() { 12.0 } else { 9.5 }), Color32::WHITE);
    egui::Popup::menu(&resp).show(|ui| {
        theme::rb_menu_style(ui);
        for bank in 0..BANKS {
            ui.menu_button(format!("BANK {}", bank + 1), |ui| {
                theme::rb_menu_style(ui);
                for k in 0..SLOTS {
                    let i = bank * SLOTS + k;
                    let title = titles.get(i).and_then(Option::as_deref);
                    if theme::menu_tick(ui, *slot == Some(i), title.is_some(), &format!("{}  {}", k + 1, title.unwrap_or("-"))) {
                        *slot = Some(i);
                        ui.close();
                    }
                }
            });
        }
    });
    let now = slot.and_then(|i| titles.get(i)).and_then(Option::as_deref);
    resp.on_hover_text(format!("You can select the audio in the Sampler Slot by clicking on the icon.{}", now.map(|t| format!("\n{t}")).unwrap_or_default()));
}

fn padlock(p: &egui::Painter, c: Pos2, closed: bool, col: Color32) {
    p.rect_filled(Rect::from_center_size(c + Vec2::new(0.0, 3.0), Vec2::new(12.0, 8.0)), 1.0, col);
    let (x, top) = (3.5, c.y - if closed { 6.0 } else { 9.0 });
    let mut line = vec![Pos2::new(c.x - x, c.y - if closed { 1.0 } else { 4.5 })];
    line.extend((0..=8).map(|k| {
        let a = std::f32::consts::PI * (1.0 + k as f32 / 8.0);
        Pos2::new(c.x + a.cos() * x, top + x + a.sin() * x)
    }));
    line.push(Pos2::new(c.x + x, c.y - 1.0));
    p.add(egui::Shape::line(line, Stroke::new(1.8, col)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::{Library, Track};

    #[test]
    fn a_changed_preset_is_kept_for_its_merge_fx_and_reset() {
        let mut p = MergePrefs::default();
        assert_eq!(p.types.each_ref().map(|t| PRESETS[t.preset()].0), ["SNARE RISER", "SPACE RISER", "SPACE DROP", "ECHO DROP"]);
        let ty = &mut p.types[0];
        let mut c = ty.now();
        c.build_sample = BUILD_SAMPLES.iter().position(|n| *n == "REPEAT SAMPLE").unwrap();
        c.slots[0] = Some(17);
        ty.set(c.clone());
        assert!(ty.changed());
        assert_eq!((ty.now().slot(0), slot_name(17)), (Some(17), "2-2".to_string()));
        // Another preset, and back: what was changed is still there.
        ty.preset = 4;
        assert!(!ty.changed());
        assert_eq!(ty.now().pattern(), PRESETS[4].1);
        ty.preset = 0;
        assert_eq!(ty.now(), c);
        // A sound without a slot plays none, whatever was chosen before.
        c.build_sample = 0;
        assert_eq!(c.slot(0), None);
        ty.set(Custom::of(0));
        assert!(!ty.changed() && ty.custom.is_empty());
        let saved = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<MergePrefs>(&saved).unwrap(), p);
    }

    const ROW: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1383.0, HEIGHT) };

    fn frame(app: &mut App, ctx: &egui::Context, mut events: Vec<egui::Event>, modifiers: egui::Modifiers) {
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 800.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            app.merge_tick(ui.ctx());
            app.merge_panel(ui, ROW, 1.0);
            app.merge_window(ui.ctx());
        });
        out.textures_delta.clear();
    }

    fn click(app: &mut App, ctx: &egui::Context, x: f32, y: f32, modifiers: egui::Modifiers) {
        let pos = Pos2::new(x, y);
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)], modifiers);
        for pressed in [true, false] {
            frame(app, ctx, vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers }], modifiers);
        }
    }

    #[test]
    fn the_panel_works_the_engines_controls_and_keeps_the_choices() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let dir = tempfile::tempdir().unwrap();
        app.lib = Library::open(dir.path()).unwrap();
        app.lib.tracks.push(Track { id: 7, title: "Riser".into(), path: dir.path().join("none.wav"), ..Default::default() });
        app.prefs.perf_sampler = vec![0, 7];
        app.prefs.settings.controller.merge_fx = true;
        app.prefs.perf_merge.kinds = [2, 0];
        app.prefs.perf_merge.volume = 0.25;
        let ctx = egui::Context::default();
        let none = egui::Modifiers::default();
        let c = &e().merge;
        frame(&mut app, &ctx, vec![], none);
        assert_eq!((c.units[0].kind.get(), c.volume.get()), (2.0, 0.25), "as it was left");
        // The button of MFX2 (its half starts in the middle), then Shift with it on: cancel.
        let x = 1383.0 / 2.0 + 150.0;
        click(&mut app, &ctx, x, 15.0, none);
        assert_eq!((c.units[0].enabled.get(), c.units[1].enabled.get()), (0.0, 1.0));
        let before = c.units[1].cancel.seq();
        click(&mut app, &ctx, x, 15.0, egui::Modifiers::SHIFT);
        assert!(c.units[1].cancel.seq() > before);
        c.units[1].enabled.publish(0.0);
        // Deck 3, and the type's arrows, go to the engine as events.
        let seq = [&c.units[0].assign[1], &c.units[0].prev, &c.units[0].next].map(|c| c.seq());
        for (x, y) in [(93.0, 15.0), (197.0, 9.0), (197.0, 21.0)] {
            click(&mut app, &ctx, x, y, none);
        }
        assert!([&c.units[0].assign[1], &c.units[0].prev, &c.units[0].next].iter().zip(seq).all(|(c, s)| c.seq() > s));
        // What a controller chose is kept.
        c.units[0].kind.publish(3.0);
        c.units[0].deck.publish(1.0);
        frame(&mut app, &ctx, vec![], none);
        assert_eq!((app.prefs.perf_merge.kinds, app.prefs.perf_merge.decks), ([3, 0], [1, 0]));
        // A changed MERGE FX reaches the engine; a sample that does not open is told of.
        let t = &mut app.prefs.perf_merge.types[1];
        let mut now = t.now();
        (now.drop_sample, now.slots[1]) = (4, Some(1));
        t.set(now);
        frame(&mut app, &ctx, vec![], none);
        assert_eq!(c.pattern(1).drop_sample, 4);
        for _ in 0..200 {
            if app.status.starts_with("Could not load the sample") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame(&mut app, &ctx, vec![], none);
        }
        assert!(app.status.starts_with("Could not load the sample"), "{}", app.status);
        // The gear opens the settings; the lock is in the window's corner.
        click(&mut app, &ctx, 1360.0, 15.0, none);
        assert!(app.perf.merge.settings);
        frame(&mut app, &ctx, vec![], none);
        // The shared engine as other tests expect it.
        c.units[0].kind.publish(0.0);
        c.units[0].deck.publish(0.0);
        c.volume.publish(0.5);
        c.set_pattern(1, PRESETS[DEFAULTS[1]].1);
    }
}
