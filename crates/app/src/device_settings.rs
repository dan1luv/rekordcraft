//! A draft lives in the device cache and is discarded on unmount or reload.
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
    tab: usize,
    selected: [Option<u16>; 2],
    texture: Option<egui::TextureHandle>,
    message: String,
}

impl App {
    pub(crate) fn device_settings(&mut self, ui: &mut Ui, root: &Path, busy: bool) {
        let st = &self.prefs.settings;
        let defaults = PlayerSettings {
            waveform_color: st.cdj_wave_color,
            waveform_left: st.cdj_wave_left,
            key_alphanumeric: self.prefs.camelot,
            divisions_phrase: st.cdj_divisions_phrase,
        };
        let cache = self.device_cache(root);
        let space = cache.space;
        let known = cache.manifest.settings.is_some();
        let state = cache.settings_editor.get_or_insert_with(|| {
            let mut settings = DeviceSettings::load(root, Some(&defaults))?;
            if !known && !root.join("PIONEER/rekordbox/export.pdb").exists() {
                let _ = settings.use_library_menu(&device_name(root));
            }
            Ok(Editor {
                settings,
                ..Default::default()
            })
        });
        let mut reload = false;
        ui.push_id(root, |ui| match state {
            Ok(editor) => reload = editor.show(ui, root, space, busy),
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
    fn show(&mut self, ui: &mut Ui, root: &Path, space: Option<(u64, u64)>, busy: bool) -> bool {
        let mut reload = false;
        egui::Frame::new()
            .fill(DARK)
            .inner_margin(5)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    let width = ((ui.available_width() - 200.) / 6.).clamp(98., 130.);
                    for (i, title) in TABS.iter().enumerate() {
                        let active = self.tab == i;
                        let label = RichText::new(*title).size(12.).color(if active {
                            Color32::BLACK
                        } else {
                            Color32::LIGHT_GRAY
                        });
                        if ui
                            .add_sized(
                                [width, 21.],
                                egui::Button::new(label)
                                    .fill(if active { BLUE } else { Color32::from_gray(50) })
                                    .corner_radius(0.),
                            )
                            .clicked()
                        {
                            self.tab = i;
                        }
                    }
                    ui.add_space(8.);
                    if ui
                        .add_enabled(!busy, egui::Button::new("Сохранить"))
                        .clicked()
                    {
                        self.message = match self.settings.save(root) {
                            Ok(()) => "Настройки сохранены".into(),
                            Err(e) => format!("Ошибка сохранения. {e:#}"),
                        };
                    }
                    reload = ui
                        .button("Сбросить")
                        .on_hover_text("Заново прочитать настройки устройства")
                        .clicked();
                });
                if !self.message.is_empty() {
                    ui.label(&self.message);
                }
            });
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 0., Color32::BLACK);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(12.)), |ui| {
            ui.visuals_mut().override_text_color = Some(Color32::from_gray(220));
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
        reload
    }

    fn basic(&mut self, ui: &mut Ui, space: Option<(u64, u64)>) {
        let s = &mut self.settings;
        caption(ui, "Имя устройства");
        ui.add(
            egui::TextEdit::singleline(&mut s.menu.name)
                .desired_width(640.)
                .char_limit(64),
        );
        caption(ui, "Цвет фона");
        let background = |v: u8| {
            if v == 0 {
                "Default Color"
            } else {
                COLOR_NAMES.get(v as usize - 1).copied().unwrap_or("—")
            }
        };
        egui::ComboBox::from_id_salt("bg")
            .width(648.)
            .selected_text(background(s.menu.background))
            .show_ui(ui, |ui| {
                for i in 0..=8 {
                    ui.selectable_value(&mut s.menu.background, i, background(i));
                }
            });
        ui.add_space(36.);
        radio(
            ui,
            s,
            "Цвет формы волны",
            0,
            10,
            &[("BLUE", 1), ("RGB", 3), ("3Band", 4)],
        );
        radio(
            ui,
            s,
            "Waveform Current Position",
            0,
            13,
            &[("LEFT", 2), ("CENTER", 1)],
        );
        radio(
            ui,
            s,
            "Waveform Divisions",
            3,
            4,
            &[("TIMESCALE", 0x80), ("PHRASE", 0x81)],
        );
        radio(
            ui,
            s,
            "Тип обзора формы волны",
            0,
            9,
            &[("Половина формы сигнала", 1), ("Полная форма сигнала", 2)],
        );
        radio(
            ui,
            s,
            "Key display format",
            0,
            12,
            &[("Classic", 1), ("Alphanumeric", 2)],
        );
        radio(
            ui,
            s,
            "Image On-Jog Display",
            0,
            15,
            &[("ARTWORK", 1), ("CUSTOMIMAGE", 2)],
        );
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
                    egui::FontId::proportional(17.),
                    Color32::WHITE,
                );
            }
            ui.vertical(|ui| {
                ui.add_enabled(false, egui::Button::new("Copy from [Preferences]"))
                    .on_disabled_hover_text("В общих настройках нет пользовательского изображения");
                if ui.button("Import image file").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                        .pick_file()
                    {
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
                }
                if ui
                    .add_enabled(s.image.is_some(), egui::Button::new("Delete image"))
                    .clicked()
                {
                    s.image = None;
                    s.set(0, 15, 1);
                    self.texture = None;
                }
            });
        });
        ui.add_space(24.);
        if let Some((total, free)) = space {
            for (title, n) in [("Ёмкость", total), ("Доступно", free)] {
                caption(ui, title);
                ui.label(format!("{:.1} ГБ", n as f64 / 1e9).replace('.', ","));
            }
        }
    }

    fn colors(&mut self, ui: &mut Ui) {
        caption(ui, "Настроить цветовые комментарии");
        for (i, name) in self.settings.menu.colors.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let rgb = COLORS[i].to_be_bytes();
                let (r, _) = ui.allocate_exact_size(egui::vec2(12., 20.), egui::Sense::hover());
                ui.painter().circle_filled(
                    r.center(),
                    4.,
                    Color32::from_rgb(rgb[1], rgb[2], rgb[3]),
                );
                ui.add(
                    egui::TextEdit::singleline(name)
                        .desired_width(614.)
                        .char_limit(64),
                );
            });
        }
    }

    fn column(&mut self, ui: &mut Ui) {
        caption(ui, "Настройка по умолчанию для 2-ой колонки на CDJ/XDJ");
        ui.label("Выберите тип информации, отображаемой рядом с названием композиции на CDJ/XDJ");
        let mut options: Vec<_> = items(true).filter(|(id, _)| *id < 25).collect();
        options.sort_by_key(|x| x.1);
        let selected = &mut self.settings.menu.column;
        let name = options
            .iter()
            .find(|x| Some(x.0) == *selected)
            .map_or("Не указан", |x| x.1);
        egui::ComboBox::from_id_salt("sub-column")
            .width(260.)
            .height(430.)
            .selected_text(name)
            .show_ui(ui, |ui| {
                for (id, name) in options {
                    ui.selectable_value(selected, Some(id), name);
                }
                ui.selectable_value(selected, None, "Не указан");
            });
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
        ui.horizontal_top(|ui| {
            ui.add_space(38.);
            ui.vertical(|ui| {
                caption(
                    ui,
                    if sort {
                        "Недоступные опции сортировки"
                    } else {
                        "Неактивные категории"
                    },
                );
                list(ui, &off, selected, |_| false, 270.);
            });
            ui.vertical(|ui| {
                ui.add_space(100.);
                let id = selected.unwrap_or_default();
                if ui
                    .add_enabled(id != 0 && !active.contains(&id), egui::Button::new("➡"))
                    .clicked()
                {
                    active.push(id);
                }
                if ui
                    .add_enabled(active.contains(&id) && !fixed(id), egui::Button::new("⬅"))
                    .clicked()
                {
                    active.retain(|i| *i != id);
                }
            });
            ui.vertical(|ui| {
                caption(
                    ui,
                    if sort {
                        "Активные опции сортировки"
                    } else {
                        "Активные категории"
                    },
                );
                list(ui, &on, selected, fixed, 230.);
                ui.horizontal(|ui| {
                    ui.add_space(45.);
                    let index = active.iter().position(|id| Some(*id) == *selected);
                    for (title, delta) in [("Вверх", -1), ("Вниз", 1)] {
                        let pair = index
                            .and_then(|i| i.checked_add_signed(delta).map(|j| (i, j)))
                            .filter(|(_, j)| *j < active.len());
                        if ui
                            .add_enabled(
                                pair.is_some(),
                                egui::Button::new(title).min_size(egui::vec2(94., 28.)),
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
) {
    egui::Frame::new().fill(DARK).show(ui, |ui| {
        ui.set_width(300.);
        ui.set_height(height);
        egui::ScrollArea::vertical()
            .max_height(height)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for &(id, name) in rows {
                    let text = RichText::new(name).color(if fixed(id) {
                        Color32::GRAY
                    } else {
                        Color32::WHITE
                    });
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(288., 20.), egui::Sense::click());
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
                    ui.put(
                        rect.shrink2(egui::vec2(6., 0.)),
                        egui::Label::new(text)
                            .halign(egui::Align::Min)
                            .sense(egui::Sense::hover()),
                    );
                }
            });
    });
}
fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(Color32::GRAY));
}
fn radio(
    ui: &mut Ui,
    s: &mut DeviceSettings,
    title: &str,
    file: usize,
    at: usize,
    choices: &[(&str, u8)],
) {
    caption(ui, title);
    ui.horizontal(|ui| {
        for &(name, v) in choices {
            let enabled = file != 0 || at != 15 || v != 2 || s.image.is_some();
            ui.add_enabled_ui(enabled, |ui| {
                ui.set_width(204.);
                let value = s.value(file, at);
                let selected = value == v || (file == 0 && at == 15 && value == 0 && v == 1);
                if ui.radio(selected, name).clicked() {
                    s.set(file, at, v);
                }
            });
        }
    });
    ui.add_space(5.);
}
fn import(path: &Path) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        path.metadata()?.len() <= jog::MAX_SOURCE_BYTES,
        "Файл больше 32 МБ"
    );
    jog::prepare(&std::fs::read(path)?)
}

#[test]
fn six_tabs_render_on_a_copy_without_writing_until_save() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut editor = Editor {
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
    let mut click = |label: &str| {
        let pos = texts[label];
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
        texts = frame(vec![]);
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
        assert!(
            shown.contains_key(expected),
            "{tab} missing {expected}: {:?}",
            shown.keys()
        );
    }
    click("Категория");
    click("GENRE");
    let active = click("➡");
    assert!(active["GENRE"].x > active["➡"].x);
    click("Вверх");
    click("Основные");
    click("3Band");
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
    click("Сохранить");
    let saved = DeviceSettings::load(root, None).unwrap();
    assert_eq!(saved.value(0, 10), 4);
    assert_eq!(saved.menu.categories.iter().rev().nth(1), Some(&1));
}
