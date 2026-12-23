//! Persist device edits on change. Navigation alone never writes to the drive.
mod my;
use crate::{device::device_name, App};
use eframe::egui::{self, Color32, RichText, Ui};
use rekordcraft_core::{
    device_settings::{items, jog, DeviceSettings},
    export::PlayerSettings,
    pdb::COLOR_NAMES,
};
use std::path::Path;

const TABS: [&str; 6] = [
    "Основные",
    "Категория",
    "Сортировка",
    "Колонка",
    "Цвет",
    "Мои настройки",
];
const BLUE: Color32 = Color32::from_rgb(20, 115, 230);
const DARK: Color32 = Color32::from_gray(30);
const COLORS: [u32; 8] = [
    0xf161dc, 0xf02018, 0xff9200, 0xffda19, 0x24cd41, 0x1de4de, 0x1870fa, 0x9b28ef,
];

#[derive(Default)]
pub(crate) struct Editor {
    settings: DeviceSettings,
    original: DeviceSettings,
    tab: usize,
    selected: [Option<u16>; 2],
    texture: Option<egui::TextureHandle>,
    source: Option<std::path::PathBuf>,
    message: String,
    /// When the first edit not yet written was made; edits close together are written once.
    dirty_since: Option<std::time::Instant>,
    /// A write running on its own thread: the settings it writes and its outcome.
    saving: Option<(DeviceSettings, std::sync::mpsc::Receiver<anyhow::Result<()>>)>,
}

/// How long edits are gathered before they go to the drive (typing a name, quick clicks).
const SAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 0 } else { 400 });

/// Reuse the drive controls, without creating a writer or attaching to a drive.
pub(crate) fn edit_defaults(ui: &mut Ui, tab: usize, st: &mut crate::Settings) {
    let mut editor = Editor {
        settings: st.device_template.clone().unwrap_or_else(DeviceSettings::factory),
        ..Default::default()
    };
    editor.settings.set(3, 4, 0x80 + u8::from(st.cdj_divisions_phrase));
    let before = editor.settings.clone();
    let id = ui.make_persistent_id("dj-system-selection");
    editor.selected = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    match tab {
        1 | 2 => editor.lists(ui, tab == 2),
        3 => editor.column(ui),
        4 => my::tree(ui, &mut editor.settings),
        6 => my::hot_cue_auto_load(ui, &mut editor.settings),
        _ => return,
    }
    ui.data_mut(|d| d.insert_temp(id, editor.selected));
    if before != editor.settings {
        st.cdj_divisions_phrase = editor.settings.value(3, 4) == 0x81;
        st.device_template = Some(editor.settings);
    }
}

impl App {
    /// Finish every drive's settings write.
    pub(crate) fn flush_device_settings(&mut self) {
        for (root, cache) in &mut self.devices_cache {
            if let Some(Ok(editor)) = &mut cache.settings_editor {
                editor.flush(root);
            }
        }
    }

    pub(crate) fn device_settings(&mut self, ui: &mut Ui, root: &Path, busy: bool) {
        let st = &self.prefs.settings;
        let defaults = PlayerSettings {
            waveform_color: st.cdj_wave_color,
            waveform_left: st.cdj_wave_left,
            key_alphanumeric: self.prefs.camelot,
            divisions_phrase: st.cdj_divisions_phrase,
        };
        let template = st.device_template.clone();
        let source = st.jog_image_source.clone();
        let cache = self.device_cache(root);
        if cache.reading.is_some() {
            crate::drives::reading_note(ui);
            return;
        }
        let space = cache.space;
        let known = cache.manifest.settings.is_some();
        let state = cache.settings_editor.get_or_insert_with(|| {
            let mut settings = DeviceSettings::load_with_template(root, Some(&defaults), template.as_ref())?;
            if template.is_none() && !known && !root.join("PIONEER/rekordbox/export.pdb").exists() {
                let _ = settings.use_library_menu(&device_name(root));
            }
            Ok(Editor {
                original: settings.clone(),
                settings,
                ..Default::default()
            })
        });
        let mut reload = false;
        ui.push_id(root, |ui| match state {
            Ok(editor) => {
                editor.source = source;
                editor.show(ui, root, space, busy);
            }
            Err(e) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Не удалось прочитать настройки. {e:#}"),
                );
                reload = ui.button("Повторить").clicked();
            }
        });
        if reload {
            cache.settings_editor = None;
        }
    }
}

impl Editor {
    fn show(&mut self, ui: &mut Ui, root: &Path, space: Option<(u64, u64)>, busy: bool) {
        egui::Frame::new()
            .fill(DARK)
            .inner_margin(egui::Margin::symmetric(14, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    let width = ((ui.available_width() - 20.) / 6.).clamp(98., 128.);
                    for (i, title) in TABS.iter().enumerate() {
                        let active = self.tab == i;
                        let label = RichText::new(*title).size(11.).color(if active {
                            Color32::BLACK
                        } else {
                            Color32::LIGHT_GRAY
                        });
                        if ui
                            .add_sized(
                                [width, 20.],
                                egui::Button::new(label)
                                    .fill(if active { BLUE } else { Color32::from_gray(50) })
                                    .corner_radius(0.),
                            )
                            .clicked()
                        {
                            self.tab = i;
                        }
                    }
                });
                if !self.message.is_empty() {
                    ui.label(&self.message);
                }
            });
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 0., Color32::BLACK);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(10.)), |ui| {
            if busy {
                ui.disable();
            }
            ui.visuals_mut().override_text_color = Some(Color32::from_gray(245));
            ui.spacing_mut().item_spacing.y = 3.;
            ui.spacing_mut().interact_size.y = 22.;
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(14.));
            ui.visuals_mut().extreme_bg_color = Color32::from_gray(16);
            ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_gray(25);
            ui.visuals_mut().selection.bg_fill = BLUE;
            if self.tab == 5 {
                my::show(ui, &mut self.settings);
                return;
            }
            egui::ScrollArea::both()
                .id_salt(self.tab)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(660.);
                    match self.tab {
                        0 => self.basic(ui, space),
                        1 | 2 => self.lists(ui, self.tab == 2),
                        3 => self.column(ui),
                        _ => self.colors(ui),
                    }
                });
        });
        ui.advance_cursor_after_rect(rect);
        self.save_in_background(ui.ctx(), root, busy);
    }

    /// Wait for a write in progress and write what is left, before the app quits or the
    /// editor is dropped.
    pub(crate) fn flush(&mut self, root: &Path) {
        if let Some((written, rx)) = self.saving.take() {
            if let Ok(Ok(())) = rx.recv() {
                self.original = written;
            }
        }
        if self.settings != self.original && self.settings.save_edit(root, &self.original).is_ok() {
            self.original.clone_from(&self.settings);
        }
    }

    /// Writing to a USB drive flushes every file to the device and can take seconds, so it
    /// runs on its own thread; the editor stays usable meanwhile.
    fn save_in_background(&mut self, ctx: &egui::Context, root: &Path, busy: bool) {
        if let Some((written, rx)) = &self.saving {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    self.original = written.clone();
                    self.message.clear();
                    self.saving = None;
                }
                Ok(Err(e)) => {
                    self.settings.clone_from(&self.original);
                    self.texture = None;
                    self.message = format!("Изменение не сохранено. {e:#}");
                    self.saving = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.saving = None;
                }
            }
        }
        if busy || self.settings == self.original {
            self.dirty_since = None;
            return;
        }
        let since = *self.dirty_since.get_or_insert_with(std::time::Instant::now);
        if since.elapsed() < SAVE_DELAY {
            ctx.request_repaint_after(SAVE_DELAY - since.elapsed());
            return;
        }
        self.dirty_since = None;
        let (tx, rx) = std::sync::mpsc::channel();
        let (settings, previous, root, ctx2) = (self.settings.clone(), self.original.clone(), root.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(settings.save_edit(&root, &previous));
            ctx2.request_repaint();
        });
        self.saving = Some((self.settings.clone(), rx));
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }

    fn basic(&mut self, ui: &mut Ui, space: Option<(u64, u64)>) {
        let s = &mut self.settings;
        caption(ui, "Имя устройства");
        ui.add(
            egui::TextEdit::singleline(&mut s.menu.name)
                .desired_width(650.)
                .char_limit(64),
        );
        ui.add_space(5.);
        caption(ui, "Цвет фона :");
        let background = |v: u8| {
            if v == 0 {
                "Default Color"
            } else {
                COLOR_NAMES.get(v as usize - 1).copied().unwrap_or("—")
            }
        };
        selector("bg", 656., background(s.menu.background)).show_ui(ui, |ui| {
            for i in 0..=8 {
                ui.selectable_value(&mut s.menu.background, i, background(i));
            }
        });
        ui.add_space(38.);
        radio(
            ui,
            s,
            "Цвет формы волны",
            10,
            &[("BLUE", 1), ("RGB", 3), ("3Band", 4)],
        );
        radio(
            ui,
            s,
            "Waveform Current Position",
            13,
            &[("LEFT", 2), ("CENTER", 1)],
        );
        radio(
            ui,
            s,
            "Waveform Divisions",
            14,
            &[("TIMESCALE", 1), ("PHRASE", 2)],
        );
        radio(
            ui,
            s,
            "Тип Обзора формы волны",
            9,
            &[("Половина формы сигнала", 1), ("Полная форма сигнала", 2)],
        );
        radio(
            ui,
            s,
            "Key display format",
            12,
            &[("Classic", 1), ("Alphanumeric", 2)],
        );
        radio(
            ui,
            s,
            "Image On-Jog Display",
            15,
            &[("ARTWORK", 1), ("CUSTOMIMAGE", 2)],
        );
        ui.add_space(-4.);
        ui.horizontal(|ui| {
            if self.texture.is_none() {
                if let Some(img) = s
                    .image
                    .as_ref()
                    .and_then(|b| image::load_from_memory(b).ok())
                {
                    let rgba = img.to_rgba8();
                    self.texture = Some(ui.ctx().load_texture(
                        "jog",
                        egui::ColorImage::from_rgba_unmultiplied(
                            [rgba.width() as usize, rgba.height() as usize],
                            rgba.as_raw(),
                        ),
                        Default::default(),
                    ));
                }
            }
            if let Some(tex) = &self.texture {
                ui.image((tex.id(), egui::vec2(100., 100.)));
            } else {
                let (r, _) = ui.allocate_exact_size(egui::vec2(100., 100.), egui::Sense::hover());
                ui.painter().rect_filled(r, 0., Color32::from_gray(16));
                ui.painter()
                    .circle_filled(r.center(), 43., Color32::from_gray(50));
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "No image",
                    crate::theme::bold(17.),
                    Color32::WHITE,
                );
            }
            ui.add_space(10.);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let copy = jog_action(ui, 0, "Copy from [Preferences]", self.source.is_some())
                    .on_disabled_hover_text(
                        "Выберите изображение в Preferences → DJ System → General",
                    )
                    .clicked();
                let pick = jog_action(ui, 1, "Import image file", true).clicked();
                let path = if copy {
                    self.source.clone()
                } else if pick {
                    choose_image()
                } else {
                    None
                };
                if let Some(path) = path {
                    match import(&path) {
                        Ok(bytes) => {
                            s.image = Some(bytes);
                            s.set(0, 15, 2);
                            self.texture = None;
                            self.message.clear();
                        }
                        Err(e) => self.message = format!("Ошибка импорта. {e:#}"),
                    }
                }
                if jog_action(ui, 2, "Delete image", s.image.is_some()).clicked() {
                    s.image = None;
                    s.set(0, 15, 1);
                    self.texture = None;
                }
            });
        });
        if let Some((total, free)) = space {
            ui.add_space(300.);
            ui.spacing_mut().item_spacing.y = 0.;
            for (title, n) in [("Ёмкость", total), ("Доступно", free)] {
                let (r, _) = ui.allocate_exact_size(egui::vec2(656., 25.), egui::Sense::hover());
                let p = ui.painter();
                let line = egui::Stroke::new(1., Color32::from_gray(49));
                p.hline(r.x_range(), r.top(), line);
                p.hline(r.x_range(), r.bottom(), line);
                p.vline(r.left() + 155., r.shrink(3.).y_range(), line);
                let (v, unit) = if n < 1 << 30 {
                    (n as f64 / 1048576., "МБ")
                } else {
                    (n as f64 / 1073741824., "ГБ")
                };
                let num = format!("{v:.1}");
                let value = format!("{} {unit}", num.trim_end_matches(".0").replace('.', ","));
                for (offset, text, color) in [
                    (0., title, Color32::GRAY),
                    (162., value.as_str(), Color32::WHITE),
                ] {
                    p.text(
                        r.left_center() + egui::vec2(offset, 0.),
                        egui::Align2::LEFT_CENTER,
                        text,
                        egui::FontId::proportional(14.),
                        color,
                    );
                }
            }
            ui.add_space(136.);
        }
    }

    fn colors(&mut self, ui: &mut Ui) {
        caption(ui, "Настроить цветовые комментарии");
        ui.spacing_mut().item_spacing.y = 5.;
        // The text box starts two points below the top of its 22-point row.
        ui.spacing_mut().interact_size.y = 20.;
        for (i, name) in self.settings.menu.colors.iter_mut().enumerate() {
            let (r, _) = ui.allocate_exact_size(egui::vec2(650., 22.), egui::Sense::hover());
            ui.painter().rect_filled(r, 0., Color32::from_gray(25));
            let [_, red, green, blue] = COLORS[i].to_be_bytes();
            ui.painter().circle_filled(
                r.left_center() + egui::vec2(8., 0.),
                4.,
                Color32::from_rgb(red, green, blue),
            );
            let edit = egui::Rect::from_min_max(r.min + egui::vec2(19., 2.), r.max);
            ui.put(
                edit,
                egui::TextEdit::singleline(name)
                    .frame(egui::Frame::NONE)
                    .margin(0.)
                    .desired_width(edit.width())
                    .char_limit(64)
                    .text_color(Color32::LIGHT_GRAY),
            );
        }
    }

    fn column(&mut self, ui: &mut Ui) {
        caption(ui, "Настройка по умолчанию для 2-ой колонки на CDJ/XDJ");
        ui.add_space(5.);
        ui.label("Выберите тип информации, отображаемой рядом с названием композиции на CDJ/XDJ");
        let (rule, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(656.), 7.), egui::Sense::hover());
        ui.painter().hline(
            rule.x_range(),
            rule.top(),
            egui::Stroke::new(1., Color32::from_gray(48)),
        );
        let mut options: Vec<_> = items(true).filter(|(id, _)| *id < 25).collect();
        options.sort_by_key(|x| x.1);
        let selected = &mut self.settings.menu.column;
        let name = options
            .iter()
            .find(|x| Some(x.0) == *selected)
            .map_or("Не указан", |x| x.1);
        let response = selector("sub-column", 260., name).show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            ui.spacing_mut().interact_size.y = 24.;
            ui.set_min_width(244.);
            for (id, label) in options
                .into_iter()
                .map(|(i, l)| (Some(i), l))
                .chain([(None, "Не указан")])
            {
                if crate::theme::menu_tick(ui, id == *selected, true, label) {
                    *selected = id;
                    ui.close();
                }
            }
        });
        response
            .response
            .on_hover_text("Информация рядом с названием дорожки");
    }

    fn lists(&mut self, ui: &mut Ui, sort: bool) {
        let selected = &mut self.selected[usize::from(sort)];
        let active = if sort {
            &mut self.settings.menu.sorts
        } else {
            &mut self.settings.menu.categories
        };
        let fixed = |id: u16| {
            if sort {
                matches!(id, 25 | 26)
            } else {
                matches!(id, 4 | 17 | 19 | 20 | 24)
            }
        };
        let mut off: Vec<_> = items(sort).filter(|(id, _)| !active.contains(id)).collect();
        off.sort_by_key(|x| x.1);
        let on: Vec<_> = active
            .iter()
            .filter_map(|id| items(sort).find(|x| x.0 == *id))
            .collect();
        let margin = (ui.available_width() - 675.).clamp(0., 50.);
        let width = ((ui.available_width() - margin - 70.) / 2.).clamp(220., 305.);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.;
            ui.add_space(margin);
            ui.vertical(|ui| {
                list_caption(
                    ui,
                    if sort {
                        "Недоступные опции сортировки"
                    } else {
                        "Неактивные категории"
                    },
                );
                list(ui, &off, selected, |_| false, 266., width);
            });
            ui.vertical(|ui| {
                ui.add_space(108.);
                ui.spacing_mut().item_spacing.y = 10.;
                ui.spacing_mut().button_padding = egui::vec2(1., 1.);
                let id = selected.unwrap_or_default();
                if ui
                    .add(arrow(true, id != 0 && !active.contains(&id)))
                    .clicked()
                {
                    active.push(id);
                }
                if ui
                    .add(arrow(false, active.contains(&id) && !fixed(id)))
                    .clicked()
                {
                    active.retain(|i| *i != id);
                }
            });
            ui.vertical(|ui| {
                list_caption(
                    ui,
                    if sort {
                        "Активные опции сортировки"
                    } else {
                        "Активные категории"
                    },
                );
                list(ui, &on, selected, fixed, 227., width);
                ui.add_space(7.);
                ui.horizontal(|ui| {
                    ui.add_space(((width - 196.) / 2.).max(0.));
                    ui.spacing_mut().item_spacing.x = 6.;
                    let index = active.iter().position(|id| Some(*id) == *selected);
                    for (title, delta) in [("Вверх", -1), ("Вниз", 1)] {
                        let pair = index
                            .and_then(|i| i.checked_add_signed(delta).map(|j| (i, j)))
                            .filter(|(_, j)| *j < active.len());
                        if ui
                            .add(
                                egui::Button::new(title)
                                    .fill(Color32::from_gray(50))
                                    .min_size(egui::vec2(95., 30.)),
                            )
                            .clicked()
                        {
                            if let Some((i, j)) = pair {
                                active.swap(i, j);
                            }
                        }
                    }
                });
            });
        });
    }
}
fn list(
    ui: &mut Ui,
    rows: &[(u16, &str)],
    selected: &mut Option<u16>,
    fixed: impl Fn(u16) -> bool,
    height: f32,
    width: f32,
) {
    egui::Frame::new().fill(DARK).show(ui, |ui| {
        ui.set_width(width);
        ui.set_height(height);
        egui::ScrollArea::vertical()
            .max_height(height)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for &(id, name) in rows {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(width - 13., 20.), egui::Sense::click());
                    if response.clicked() {
                        *selected = Some(id);
                    }
                    if *selected == Some(id) || response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            0.,
                            if *selected == Some(id) {
                                BLUE
                            } else {
                                Color32::from_gray(50)
                            },
                        );
                    }
                    ui.painter().text(
                        rect.left_center() + egui::vec2(6., 0.),
                        egui::Align2::LEFT_CENTER,
                        name,
                        egui::FontId::proportional(14.),
                        if fixed(id) {
                            Color32::from_gray(103)
                        } else {
                            Color32::WHITE
                        },
                    );
                }
            });
    });
}
fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(14.).color(Color32::from_gray(153)));
}
fn radio(
    ui: &mut Ui,
    s: &mut DeviceSettings,
    title: &str,
    dev_offset: usize,
    choices: &[(&str, u8)],
) {
    let (row, _) = ui.allocate_exact_size(egui::vec2(656., 51.), egui::Sense::hover());
    ui.painter().text(
        row.min,
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(14.),
        Color32::from_gray(153),
    );
    for (i, &(name, v)) in choices.iter().enumerate() {
        let enabled = dev_offset != 15 || v != 2 || s.image.is_some();
        let value = s.value(0, dev_offset);
        let selected = value == v || (matches!(dev_offset, 14 | 15) && value == 0 && v == 1);
        let r = egui::Rect::from_min_size(
            row.min + egui::vec2(i as f32 * 210., 20.),
            egui::vec2(207., 22.),
        );
        let resp = ui.interact(
            r,
            ui.scope_id().with((dev_offset, v)),
            if enabled {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            },
        );
        let c = r.left_center() + egui::vec2(6., 0.);
        let ink = if !enabled {
            Color32::from_gray(78)
        } else if resp.hovered() {
            BLUE
        } else {
            Color32::WHITE
        };
        ui.painter()
            .circle_stroke(c, 5.5, egui::Stroke::new(1., ink));
        if selected {
            ui.painter().circle_filled(c, 3.8, ink);
        }
        ui.painter().text(
            c + egui::vec2(10., 0.),
            egui::Align2::LEFT_CENTER,
            name,
            egui::FontId::proportional(11.),
            ink,
        );
        if resp.clicked() && enabled {
            s.set(0, dev_offset, v);
        }
    }
}
fn selector(id: &str, width: f32, label: &str) -> egui::ComboBox<'static> {
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .height(460.)
        .selected_text(RichText::new(label).font(crate::theme::bold(14.)))
        .icon(|ui, r, _, _| {
            let p = ui.painter();
            for sign in [-1., 1.] {
                let a = r.center() + egui::vec2(0., 6. * sign);
                for x in [-4., 4.] {
                    p.line_segment(
                        [a, a + egui::vec2(x, -4. * sign)],
                        egui::Stroke::new(1.7, Color32::GRAY),
                    );
                }
            }
        })
}
fn list_caption(ui: &mut Ui, title: &str) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(220., 14.), egui::Sense::hover());
    ui.painter().text(
        r.left_center() + egui::vec2(6., 0.),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.),
        Color32::from_gray(153),
    );
}
fn arrow(right: bool, enabled: bool) -> impl egui::Widget {
    move |ui: &mut Ui| {
        let (r, response) = ui.allocate_exact_size(
            egui::vec2(28., 28.),
            if enabled {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            },
        );
        let p = ui.painter();
        let c = r.center();
        p.rect_filled(
            r,
            0.,
            if enabled && response.hovered() {
                BLUE
            } else {
                Color32::from_gray(50)
            },
        );
        let ink = if enabled {
            Color32::WHITE
        } else {
            Color32::from_gray(148)
        };
        let d = if right { 1. } else { -1. };
        p.rect_filled(
            egui::Rect::from_center_size(c - egui::vec2(d * 4., 0.), egui::vec2(10., 7.)),
            0.,
            ink,
        );
        p.add(egui::Shape::convex_polygon(
            vec![
                c + egui::vec2(0., -9.),
                c + egui::vec2(9. * d, 0.),
                c + egui::vec2(0., 9.),
            ],
            ink,
            egui::Stroke::NONE,
        ));
        response
    }
}
fn jog_action(ui: &mut Ui, action: u8, label: &str, enabled: bool) -> egui::Response {
    let (row, resp) = ui.allocate_exact_size(
        egui::vec2(250., 34.),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let icon = egui::Rect::from_center_size(
        row.left_center() + egui::vec2(17., 0.),
        egui::vec2(34., 20.),
    );
    let p = ui.painter();
    p.rect_filled(
        icon,
        1.,
        if !enabled {
            DARK
        } else if resp.hovered() {
            BLUE
        } else {
            Color32::from_gray(81)
        },
    );
    let ink = if enabled {
        Color32::WHITE
    } else {
        Color32::GRAY
    };
    let c = icon.center();
    p.text(
        c - egui::vec2(8., 0.),
        egui::Align2::CENTER_CENTER,
        if action == 2 { "→" } else { "←" },
        crate::theme::bold(13.),
        ink,
    );
    let at = c + egui::vec2(6., 0.);
    let rect = |x, y, w, h| egui::Rect::from_min_size(at + egui::vec2(x, y), egui::vec2(w, h));
    match action {
        0 => {
            p.text(
                at,
                egui::Align2::CENTER_CENTER,
                "⚙",
                egui::FontId::proportional(15.),
                ink,
            );
        }
        1 => {
            p.rect_filled(rect(-6., -3., 12., 8.), 1., ink);
            p.rect_filled(rect(-6., -5., 6., 4.), 1., ink);
        }
        _ => {
            p.rect_filled(rect(-4., -3., 8., 9.), 1., ink);
            p.rect_filled(rect(-5., -5., 10., 1.), 0., ink);
            p.rect_filled(rect(-2., -7., 4., 2.), 0., ink);
        }
    }
    p.text(
        row.left_center() + egui::vec2(46., 0.),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.),
        Color32::WHITE,
    );
    resp
}
pub(super) fn choose_image() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
        .pick_file()
}
pub(super) fn import(path: &Path) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        path.metadata()?.len() <= jog::MAX_SOURCE_BYTES,
        "Файл больше 32 МБ"
    );
    jog::prepare(&std::fs::read(path)?)
}

#[test]
fn six_tabs_save_edits_immediately_but_navigation_does_not_write() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut editor = Editor {
        original: DeviceSettings::load(root, None).unwrap(),
        settings: DeviceSettings::load(root, None).unwrap(),
        ..Default::default()
    };
    let mut frame = |events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 670.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show(ui, root, Some((15_000_000_000, 14_300_000_000)), false);
            },
        );
        out.textures_delta.clear();
        out.shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                }
                _ => None,
            })
            .collect::<std::collections::HashMap<_, _>>()
    };
    let mut texts = frame(vec![]);
    assert!((texts["Waveform Current Position"].y - texts["Цвет формы волны"].y - 54.).abs() < 1.);
    assert!(!texts.contains_key("Сохранить"));
    assert!(texts.contains_key("Default Color"));
    let mut click = |label: &str| {
        let pos = if label == "→" {
            texts["Категория"] + egui::vec2(179., 152.)
        } else {
            texts[label]
        };
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                },
            ]);
        }
        // Let the write on its own thread finish and be taken in.
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            texts = frame(vec![]);
        }
        texts.clone()
    };
    for (tab, expected) in TABS.into_iter().zip([
        "Имя устройства",
        "Активные категории",
        "Активные опции сортировки",
        "Не указан",
        "Pink",
        "Проигрыватель",
    ]) {
        let shown = click(tab);
        if tab == "Мои настройки" {
            assert!(!shown.contains_key("DJ SETTING"));
        }
        assert!(
            shown.contains_key(expected),
            "{tab} missing {expected}: {:?}",
            shown.keys()
        );
    }

    let colors = click("Цвет");
    assert!((colors["Purple"].y - colors["Pink"].y - 7. * 27.).abs() < 1.);
    click("Мои настройки");
    let player = click("Проигрыватель");
    assert!(player.contains_key("DISPLAY(LCD)"));
    assert!(!player.contains_key("UNLOCK"));
    let lists = click("Категория");
    assert!(
        (lists["GENRE"].x - lists["BITRATE"].x).abs() > 1.,
        "align left edges, not centres"
    );
    click("GENRE");
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
    let active = click("→");
    assert_eq!(
        DeviceSettings::load(root, None)
            .unwrap()
            .menu
            .categories
            .last(),
        Some(&1)
    );
    assert!(active["GENRE"].x > active["Категория"].x + 179.);
    click("Вверх");
    assert_eq!(
        DeviceSettings::load(root, None)
            .unwrap()
            .menu
            .categories
            .iter()
            .rev()
            .nth(1),
        Some(&1)
    );
    click("Основные");
    click("PHRASE");
    assert_eq!(DeviceSettings::load(root, None).unwrap().value(0, 14), 2);
    let shown = click("3Band");
    assert!(!shown.contains_key("Сохранить") && !shown.contains_key("Сбросить"));
    let saved = DeviceSettings::load(root, None).unwrap();
    assert_eq!(saved.value(0, 14), 2);
    assert_eq!(saved.value(0, 10), 4);
    assert_eq!(saved.menu.categories.iter().rev().nth(1), Some(&1));
}
