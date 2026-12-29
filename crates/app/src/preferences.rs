//! The Preferences window, laid out as rekordbox's: a category list on the left (with a
//! search field), tabs along the top, and each group of settings in its own card. Only the
//! settings rekordcraft has are shown.

use eframe::egui::{self, Color32, RichText, Sense};

pub(crate) mod controller;

use crate::{audio, sidebar::Section, App};

const CATS: [&str; 8] = ["View", "Audio", "Analysis", "DJ System", "Controller", "Keyboard", "Advanced", "Extensions"];

fn tabs_of(cat: usize) -> &'static [&'static str] {
    match cat {
        0 => &["Display Type", "Layout", "Color"],
        1 => &["Configuration", "Input/Output"],
        2 => &["Track Analysis", "CUE Analysis"],
        3 => &["General", "Category", "Sort", "Column", "My Settings", "Device", "Other"],
        4 => &["Deck", "Mixer", "Sampler", "Effect", "MIX POINT LINK", "Others", "MIDI / HID"],
        5 => &[],
        6 => &["Database", "Browse", "Recordings", "Other"],
        _ => &["STEMS"],
    }
}

#[test]
fn recordings_preferences_display_and_reset_the_output_folder() {
    assert_eq!(tabs_of(6), ["Database", "Browse", "Recordings", "Other"]);
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    let mut app = App::test_app();
    app.prefs_cat = 6;
    app.prefs_tab = tabs_of(6).iter().position(|tab| *tab == "Recordings").expect("Recordings tab in Advanced preferences");
    let folder = std::path::PathBuf::from("custom-recording-folder");
    app.prefs.settings = serde_json::from_value(serde_json::json!({"recordings_folder": folder, "write_tags": false})).unwrap();
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 400.0));
    let frame = |app: &mut App| {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
        output.textures_delta.clear();
        output
    };
    let contains = |output: &egui::FullOutput, text: &str| output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text));
    let output = frame(&mut app);
    assert!(contains(&output, "Recording folder"));
    assert!(contains(&output, "Browse"));
    assert!(contains(&output, folder.to_str().unwrap()));
    assert_eq!(app.prefs.settings.recordings_dir(), folder);
    let saved = serde_json::to_value(&app.prefs.settings).unwrap();
    assert_eq!(saved["recordings_folder"], serde_json::json!(folder));
    let restored: crate::Settings = serde_json::from_value(saved).unwrap();
    assert_eq!(restored.recordings_dir(), folder);
    let old: crate::Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(old.recordings_dir(), audio::recordings_dir());
    app.prefs.settings.recording.threshold_db = -60;
    app.reset_page();
    let saved = serde_json::to_value(&app.prefs.settings).unwrap();
    assert!(saved["recordings_folder"].is_null());
    assert_eq!(app.prefs.settings.recordings_dir(), audio::recordings_dir());
    assert!(app.prefs.settings.recording == Default::default());
    assert!(!app.prefs.settings.write_tags, "resetting recordings must not affect other pages");
    assert!(contains(&frame(&mut app), &audio::recordings_dir().to_string_lossy()));
}

const BLUE: Color32 = Color32::from_rgb(0x2f, 0x6f, 0xe0);
const CARD: Color32 = Color32::from_gray(0x24);

/// A group of settings: a lighter card with a bold title.
pub(crate) fn card(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(CARD).inner_margin(egui::Margin { left: 22, right: 18, top: 14, bottom: 16 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).size(17.0).strong().color(Color32::WHITE));
        ui.add_space(8.0);
        body(ui);
    });
    ui.add_space(4.0);
}

pub(crate) fn sub(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(14.5).strong().color(Color32::WHITE));
    ui.add_space(4.0);
}

/// rekordbox's switch: a blue pill when on, grey when off, with its label beside it.
pub(crate) fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        let (r, resp) = ui.allocate_exact_size(egui::vec2(30.0, 15.0), Sense::click());
        let t = ui.ctx().animate_bool(resp.id, *on);
        ui.painter().rect_filled(r, 7.5, if *on { BLUE } else { Color32::from_gray(0x80) });
        let x = egui::lerp(r.left() + 7.5..=r.right() - 7.5, t);
        ui.painter().circle_filled(egui::pos2(x, r.center().y), 5.8, Color32::WHITE);
        ui.add_space(6.0);
        let text = ui.add(egui::Label::new(RichText::new(label).size(13.0).color(Color32::WHITE)).wrap().sense(Sense::click()));
        if resp.clicked() || text.clicked() {
            *on = !*on;
            changed = true;
        }
    });
    changed
}

fn radio<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, mine: T, label: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        let (r, resp) = ui.allocate_exact_size(egui::vec2(15.0, 15.0), Sense::click());
        let on = *value == mine;
        ui.painter().circle_filled(r.center(), 7.0, if on { Color32::WHITE } else { Color32::from_gray(0x8a) });
        if on {
            ui.painter().circle_filled(r.center(), 4.5, BLUE);
        }
        ui.add_space(6.0);
        let text = ui.add(egui::Label::new(RichText::new(label).size(13.0).color(Color32::WHITE)).wrap().sense(Sense::click()));
        if (resp.clicked() || text.clicked()) && !on {
            *value = mine;
            changed = true;
        }
    });
    changed
}

/// rekordbox's Recordings settings (manual p. 236, 240).
fn recording_options(ui: &mut egui::Ui, r: &mut crate::recordings::RecordingSettings) {
    let slider = |ui: &mut egui::Ui, v: egui::Slider| {
        ui.horizontal(|ui| {
            ui.add_space(30.0);
            ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(60.0);
            ui.add(v);
        });
    };
    sub(ui, "Silence Level Threshold");
    slider(ui, egui::Slider::new(&mut r.threshold_db, -78..=-18).suffix(" dB"));
    sub(ui, "Recording starts when:");
    radio(ui, &mut r.start_on_sound, false, "Pressing the REC button.");
    radio(ui, &mut r.start_on_sound, true, "Detecting audio input.");
    sub(ui, "Recording ends when:");
    radio(ui, &mut r.stop_on_silence, false, "Pressing the REC button.");
    radio(ui, &mut r.stop_on_silence, true, "Detecting 20 sec. of silence.");
    sub(ui, "Recorded files");
    check(ui, &mut r.separate, "Automatically separate files when silence continues.");
    ui.add_enabled_ui(r.separate, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(50.0);
            ui.label("When silence continues for:");
        });
        slider(ui, egui::Slider::new(&mut r.separate_s, 1..=10).suffix(" sec."));
    });
    check(ui, &mut r.optimize, "Automatically optimize audio level of a recorded file.");
    check(ui, &mut r.import, "Automatically import a recorded file.");
    check(ui, &mut r.tag_window, "Automatically display tag information window of a recorded file.");
}

fn check(ui: &mut egui::Ui, on: &mut bool, label: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        let (r, resp) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::click());
        if *on {
            ui.painter().rect_filled(r, 2.0, BLUE);
            let p = |x: f32, y: f32| r.min + egui::vec2(x, y);
            ui.painter().line(vec![p(3.0, 7.0), p(6.0, 10.0), p(11.0, 4.0)], egui::Stroke::new(1.8, Color32::WHITE));
        } else {
            ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(1.0, Color32::from_gray(0xa0)), egui::StrokeKind::Inside);
        }
        ui.add_space(6.0);
        let text = ui.add(egui::Label::new(RichText::new(label).size(13.0).color(Color32::WHITE)).wrap().sense(Sense::click()));
        if resp.clicked() || text.clicked() {
            *on = !*on;
            changed = true;
        }
    });
    changed
}

/// Which audio input: none, the system's default (an empty name) or one by name.
fn input_dropdown(ui: &mut egui::Ui, id: &str, input: &mut Option<String>) {
    let name = |i: &Option<String>| match i.as_deref() {
        None => "None".to_string(),
        Some("") => "System default".into(),
        Some(d) => d.into(),
    };
    dropdown(ui, id, &name(input), |ui| {
        let devices = rekordcraft_engine::input_devices();
        for i in [None, Some(String::new())].into_iter().chain(devices.into_iter().map(Some)) {
            let label = name(&i);
            ui.selectable_value(input, i, label);
        }
    });
}

/// A dark drop-down, full width of the card.
pub(crate) fn dropdown(ui: &mut egui::Ui, id: &str, selected: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        ui.scope(|ui| {
            let v = &mut ui.style_mut().visuals;
            v.widgets.inactive.weak_bg_fill = Color32::BLACK;
            v.widgets.hovered.weak_bg_fill = Color32::from_gray(0x18);
            v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
            egui::ComboBox::from_id_salt(id)
                .width(ui.available_width() - 30.0)
                .selected_text(RichText::new(selected).strong().color(Color32::WHITE))
                .show_ui(ui, add);
        });
    });
}

/// A small grey line under a setting.
/// View › Color › PAD FX color: a swatch per effect that opens the pads' palette.
fn padfx_colors(ui: &mut egui::Ui, chosen: &mut std::collections::BTreeMap<String, u8>) {
    use crate::perform::padfx::{color_of, FXS, GROUPS, PAD_COLORS};
    for (g, title) in GROUPS {
        sub(ui, title);
        let list: Vec<_> = FXS.iter().filter(|f| f.group == g).collect();
        ui.columns(3, |cols| {
            for (k, f) in list.iter().enumerate() {
                let ui = &mut cols[k % 3];
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(26.0, 16.0), egui::Sense::click());
                    ui.painter().rect_filled(r, 2.0, color_of(f, chosen));
                    if resp.hovered() {
                        ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Inside);
                    }
                    ui.add_space(6.0);
                    ui.label(f.name);
                    egui::Popup::menu(&resp).show(|ui| {
                        crate::theme::rb_menu_style(ui);
                        if ui.button("Reset").clicked() {
                            chosen.remove(f.id);
                        }
                        for row in 0..4 {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                for (n, color) in PAD_COLORS.iter().enumerate().skip(row * 4).take(4) {
                                    let (r, cell) = ui.allocate_exact_size(egui::Vec2::splat(18.0), egui::Sense::click());
                                    ui.painter().rect_filled(r, 1.5, *color);
                                    if cell.hovered() {
                                        ui.painter().rect_stroke(r, 1.5, egui::Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Inside);
                                    }
                                    if cell.clicked() {
                                        chosen.insert(f.id.into(), n as u8 + 1);
                                    }
                                }
                            });
                        }
                    });
                });
            }
        });
    }
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(52.0);
        ui.add(egui::Label::new(RichText::new(text).size(11.5).color(Color32::from_gray(0x90))).wrap());
    });
}

/// A number chosen from a list, its name in front.
fn number(ui: &mut egui::Ui, id: &str, name: &str, value: &mut u8, choices: impl IntoIterator<Item = u8>) {
    ui.horizontal(|ui| {
        ui.add_space(52.0);
        ui.label(RichText::new(name).size(13.0).color(Color32::from_gray(0xa0)));
        egui::ComboBox::from_id_salt(id).width(90.0).selected_text(value.to_string()).show_ui(ui, |ui| {
            for n in choices {
                ui.selectable_value(value, n, n.to_string());
            }
        });
    });
}

const BPM_RANGES: [(u16, u16); 7] = [(58, 115), (68, 135), (70, 180), (78, 155), (88, 175), (98, 195), (108, 215)];
const BUFFERS: [u32; 7] = [0, 64, 128, 256, 512, 1024, 2048];

impl App {
    /// Open the Preferences window (the ⚙ button).
    pub fn open_preferences(&mut self) {
        self.prefs_open = true;
    }

    /// Draw the Preferences window while it is open.
    pub fn preferences_window(&mut self, ctx: &egui::Context) {
        if !self.prefs_open {
            return;
        }
        // Its own macOS window, rekordbox's size, as rekordbox opens it.
        let before = serde_json::to_string(&self.prefs).unwrap_or_default();
        let mut open = true;
        let id = egui::ViewportId::from_hash_of("rekordcraft-preferences");
        let builder = egui::ViewportBuilder::default().with_title("Preferences").with_inner_size([800.0, 828.0]).with_resizable(false);
        // (Without window support egui shows it as a window inside the main one.)
        ctx.show_viewport_immediate(id, builder, |ctx, _class| {
            let assigning_key = egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ctx, |ui| {
                let h = ui.available_height();
                let assigning_key = self.prefs_body(ui, h);
                self.stems_window(&ui.ctx().clone());
                assigning_key
            }).inner;
            if preferences_close_requested(ctx, assigning_key) {
                open = false;
            }
        });
        if !open {
            self.prefs_open = false;
            self.perf.keys.ask_no_more();
        }
        if serde_json::to_string(&self.prefs).unwrap_or_default() != before {
            self.prefs.settings.apply(&self.ctx);
            self.save_prefs();
        }
    }

    /// The window's content: categories on the left, the chosen page on the right.
    fn prefs_body(&mut self, ui: &mut egui::Ui, h: f32) -> bool {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        // Sliders as rekordbox draws them: a thin light rail and a white handle.
        let v = ui.visuals_mut();
        v.widgets.inactive.bg_fill = Color32::from_gray(0x60);
        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, Color32::WHITE);
        v.widgets.hovered.bg_fill = Color32::from_gray(0x70);
        v.widgets.active.bg_fill = Color32::from_gray(0x80);
        v.selection.bg_fill = BLUE;
        v.slider_trailing_fill = false;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Categories on the left.
            let (left, _) = ui.allocate_exact_size(egui::vec2(160.0, h), Sense::hover());
            ui.painter().rect_filled(left, 0.0, Color32::from_gray(0x1e));
            let mut l = ui.new_child(egui::UiBuilder::new().max_rect(left.shrink(8.0)).layout(egui::Layout::top_down(egui::Align::Min)));
            self.prefs_categories(&mut l);
            // The chosen page on the right.
            let (right, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::hover());
            let mut r = ui.new_child(egui::UiBuilder::new().max_rect(right.shrink(4.0)).layout(egui::Layout::top_down(egui::Align::Min)));
            self.prefs_tabs(&mut r);
            let body_h = r.available_height() - 40.0;
            let assigning_key = egui::ScrollArea::vertical().id_salt("prefs-page").max_height(body_h).auto_shrink([false, false]).show(&mut r, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let assigning_key = self.prefs_cat == 5 && (self.perf.keys.asking() || ui.data(|d| d.get_temp::<u16>(ui.make_persistent_id("assign-player-key")).is_some()));
                self.prefs_page(ui);
                assigning_key
            }).inner;
            r.add_space(6.0);
            if r.add(egui::Button::new(RichText::new("Reset to default settings").size(13.0)).fill(Color32::from_gray(0x2a)).min_size(egui::vec2(250.0, 30.0))).clicked() {
                self.reset_page();
            }
            assigning_key
        }).inner
    }

    fn prefs_categories(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::TextEdit::singleline(&mut self.prefs_query).hint_text("🔍").background_color(Color32::BLACK).desired_width(f32::INFINITY));
        ui.add_space(12.0);
        let q = self.prefs_query.trim().to_lowercase();
        for (k, name) in CATS.iter().enumerate() {
            // The search keeps the categories whose name or tabs match.
            if !q.is_empty() && !name.to_lowercase().contains(&q) && !tabs_of(k).iter().any(|t| t.to_lowercase().contains(&q)) {
                continue;
            }
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
            let on = self.prefs_cat == k;
            if on {
                ui.painter().rect_filled(r, 0.0, BLUE);
            } else if resp.hovered() {
                ui.painter().rect_filled(r, 0.0, Color32::from_gray(0x2a));
            }
            draw_cat_icon(ui.painter(), egui::pos2(r.left() + 16.0, r.center().y), k, if on { Color32::WHITE } else { Color32::from_gray(0x9a) });
            ui.painter().text(egui::pos2(r.left() + 40.0, r.center().y), egui::Align2::LEFT_CENTER, *name, egui::FontId::proportional(13.5), if on { Color32::WHITE } else { Color32::from_gray(0xc8) });
            if resp.clicked() {
                self.prefs_cat = k;
                self.prefs_tab = 0;
            }
            ui.add_space(3.0);
        }
    }

    fn prefs_tabs(&mut self, ui: &mut egui::Ui) {
        let tabs = tabs_of(self.prefs_cat);
        if tabs.is_empty() {
            ui.add_space(30.0);
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (k, t) in tabs.iter().enumerate() {
                let on = self.prefs_tab == k;
                let b = egui::Button::new(RichText::new(*t).size(12.0).color(Color32::WHITE))
                    .fill(if on { BLUE } else { Color32::from_gray(0x2a) })
                    .corner_radius(0.0)
                    .min_size(egui::vec2(0.0, 26.0));
                if ui.add(b).clicked() {
                    self.prefs_tab = k;
                }
            }
        });
        ui.add_space(4.0);
    }

    fn prefs_page(&mut self, ui: &mut egui::Ui) {
        match (self.prefs_cat, self.prefs_tab) {
            (0, 0) => self.page_display(ui),
            (0, 1) => self.page_layout(ui),
            (0, _) => self.page_color(ui),
            (1, 1) => self.page_routing(ui),
            (1, _) => self.page_audio(ui),
            (2, 1) => self.page_cue_analysis(ui),
            (2, _) => self.page_analysis(ui),
            (3, t) => self.page_dj_system(ui, t),
            (4, 0) => self.page_controller_deck(ui),
            (4, 1) => self.page_controller_mixer(ui),
            (4, 2) => self.page_controller_sampler(ui),
            (4, 3) => self.page_controller_effect(ui),
            (4, 4) => self.page_controller_mpl(ui),
            (4, 5) => self.page_controller_others(ui),
            (4, _) => self.page_controllers(ui),
            (5, _) if self.performance() => self.page_perf_keys(ui),
            (5, _) => self.page_keyboard(ui),
            (6, t) => self.page_advanced(ui, t),
            _ => self.page_stems(ui),
        }
    }

    fn page_display(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.prefs.settings;
        card(ui, "Tooltips", |ui| {
            toggle(ui, &mut s.tooltips, "Show tooltips");
        });
        card(ui, "View", |ui| {
            sub(ui, "Font size");
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.spacing_mut().slider_width = ui.available_width() - 60.0;
                ui.add(egui::Slider::new(&mut s.list_font, 11.0..=20.0).show_value(false));
            });
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("small").size(11.5).color(Color32::from_gray(0xb0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(30.0);
                    ui.label(RichText::new("large").size(11.5).color(Color32::from_gray(0xb0)));
                });
            });
            toggle(ui, &mut s.list_bold, "Bold font");
            ui.separator();
            sub(ui, "Line spacing");
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.spacing_mut().slider_width = ui.available_width() - 60.0;
                ui.add(egui::Slider::new(&mut s.line_spacing, 0.0..=8.0).show_value(false));
            });
            ui.separator();
            check(ui, &mut s.selected_center, "Show the selected track in the center");
            let mut reset = false;
            ui.horizontal(|ui| {
                check(ui, &mut s.highlight_played, "Highlight played tracks");
                reset = ui.button("RESET").on_hover_text("Forget the tracks played so far").clicked();
            });
            if reset {
                self.played.clear();
            }
        });
        card(ui, "Key display format", |ui| {
            radio(ui, &mut self.prefs.camelot, false, "Classic");
            radio(ui, &mut self.prefs.camelot, true, "Alphanumeric");
            check(ui, &mut self.prefs.key_original, "Display key information on the database");
        });
        card(ui, "Full/Preview Waveform", |ui| {
            // 3Band comes only as the half one.
            let three = self.prefs.wave_color() == crate::waveform::WaveColor::ThreeBand;
            ui.add_enabled_ui(!three, |ui| {
                let mut half = three || self.prefs.settings.half_wave;
                let mut changed = radio(ui, &mut half, false, "Full Waveform");
                changed |= radio(ui, &mut half, true, "Half Waveform");
                if changed && !three {
                    self.prefs.settings.half_wave = half;
                }
            });
        });
        card(ui, "Beat Count Display", |ui| {
            for c in crate::waveform::BeatCount::ALL {
                radio(ui, &mut self.prefs.beat_count, c, c.label());
            }
        });
        card(ui, "Click on the waveform for PLAY and CUE", |ui| {
            toggle(ui, &mut self.prefs.click_wave_cue, "Enable");
            note(ui, "On the enlarged waveform: a left click plays and pauses, the right button works as CUE.");
        });
        card(ui, "Enlarged Waveform", |ui| {
            let s = &mut self.prefs.settings;
            radio(ui, &mut s.wave_order_custom, false, "Auto");
            radio(ui, &mut s.wave_order_custom, true, "Custom");
            // The four decks' order across and down, as rekordbox's two lists.
            const ORDERS: [&str; 2] = ["1-2-3-4", "3-1-2-4"];
            ui.add_enabled_ui(s.wave_order_custom, |ui| {
                // Side by side, each half the card, as rekordbox's.
                let lists = [("wave-order-h", "Horizontal layout", &mut s.wave_order_h), ("wave-order-v", "Vertical layout", &mut s.wave_order_v)];
                ui.columns(2, |cols| {
                    for (ui, (id, label, v)) in cols.iter_mut().zip(lists) {
                        ui.horizontal(|ui| {
                            ui.add_space(30.0);
                            ui.label(RichText::new(label).size(11.0).color(Color32::from_gray(0xb0)));
                        });
                        dropdown(ui, id, ORDERS[usize::from(*v).min(1)], |ui| {
                            for (k, o) in ORDERS.iter().enumerate() {
                                if ui.selectable_label(usize::from(*v) == k, *o).clicked() {
                                    *v = k as u8;
                                }
                            }
                        });
                    }
                });
            });
        });
        card(ui, "Switch JOG Display", |ui| {
            let s = &mut self.prefs.settings;
            radio(ui, &mut s.jog_countdown, false, "Current CUE / SLIP");
            radio(ui, &mut s.jog_countdown, true, "HOT CUE COUNTDOWN");
        });
        card(ui, "Traffic Light", |ui| {
            let s = &mut self.prefs.settings;
            // What lights for a track in 8A (Am).
            let keys = if self.prefs.camelot { ["8A", "8A, 8B", "8A, 8B, 7A, 9A", "8A, 8B, 7A, 9A, 7B, 9B"] } else { ["Am", "Am, C", "Am, C, Dm, Em", "Am, C, Dm, Em, F, G"] };
            for (k, name) in ["Same key", "And the relative key", "And the neighbouring keys", "And their relative keys"].iter().enumerate() {
                radio(ui, &mut s.traffic_range, k as u8 + 1, &format!("{name}: {}", keys[k]));
            }
            note(ui, "Keys lit green in the track list, here for a track in the first one.");
        });
    }

    fn page_layout(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.prefs.settings;
        card(ui, "Layout", |ui| {
            sub(ui, "Media Browser");
            let mut section = |ui: &mut egui::Ui, sec: Section, label: &str| {
                let mut on = !s.hidden_sections.contains(&sec);
                if check(ui, &mut on, label) {
                    if on {
                        s.hidden_sections.retain(|x| *x != sec);
                    } else {
                        s.hidden_sections.push(sec);
                    }
                }
            };
            ui.columns(2, |c| {
                section(&mut c[0], Section::Related, "Related Tracks");
                section(&mut c[0], Section::Suggestion, "Track Suggestion");
                section(&mut c[0], Section::Explorer, "Explorer");
                section(&mut c[0], Section::Itunes, "iTunes (with an iTunes Library File)");
                #[cfg(target_os = "macos")]
                section(&mut c[0], Section::AppleMusic, "Apple Music");
                section(&mut c[1], Section::Histories, "Histories");
                section(&mut c[1], Section::RekordboxXml, "rekordbox xml");
            });
            check(ui, &mut s.hot_cue_bank_lists, "Hot Cue Bank Lists (Devices)");
            ui.separator();
            sub(ui, "Browser panel");
            check(ui, &mut s.cue_playlist, "CUE Analysis Playlist");
            check(ui, &mut self.prefs.show_palette, "Playlist Palette");
            check(ui, &mut s.preview_cue_markers, "Display Cue Markers on Preview");
            check(ui, &mut s.playlist_search, "Playlist search filter");
            check(ui, &mut s.all_tracks_in_playlists, "Display All Tracks in the Playlists");
            check(ui, &mut s.tree_counts, "Display the number of tracks in a playlist on the Tree View");
            ui.separator();
            sub(ui, "Performance");
            let mut show = !self.prefs.perf_hide_sync_rate;
            if check(ui, &mut show, "Display SYNC RATE when the Beat Sync function is on") {
                self.prefs.perf_hide_sync_rate = !show;
            }
            ui.separator();
            sub(ui, "Phrases");
            check(ui, &mut s.phrase_enlarged, "Phrase on the enlarged waveform");
            check(ui, &mut s.phrase_overview, "Phrase on the full waveform");
            check(ui, &mut s.phrase_names, "Always show types of phrases");
            ui.separator();
            sub(ui, "Vocal");
            check(ui, &mut s.vocal_enlarged, "Vocal (Enlarged Waveform)");
            check(ui, &mut s.vocal_overview, "Vocal (Full Waveform)");
        });
        // rekordbox's PAD Mode: Auto switches to the PAD Display when a DJ controller is
        // connected; Custom picks LIST Display or PAD Display.
        card(ui, "PAD Mode", |ui| {
            let pd = &mut self.prefs.perf_pad_display;
            let mut custom = pd.is_some();
            radio(ui, &mut custom, false, "Auto");
            radio(ui, &mut custom, true, "Custom");
            if custom != pd.is_some() {
                *pd = custom.then_some(false);
            }
            ui.add_enabled_ui(custom, |ui| {
                let cur = if *pd == Some(true) { "PAD Display" } else { "LIST Display" };
                dropdown(ui, "pad-display", cur, |ui| {
                    for (v, label) in [(false, "LIST Display"), (true, "PAD Display")] {
                        if ui.selectable_label(*pd == Some(v), label).clicked() {
                            *pd = Some(v);
                        }
                    }
                });
            });
        });
    }

    fn page_color(&mut self, ui: &mut egui::Ui) {
        card(ui, "Waveform color", |ui| {
            let mut c = self.prefs.wave_color();
            for v in crate::waveform::WaveColor::ALL {
                radio(ui, &mut c, v, v.label());
            }
            if c != self.prefs.wave_color() {
                self.prefs.set_wave_color(c);
            }
        });
        let s = &mut self.prefs.settings;
        card(ui, "HOT CUE color", |ui| {
            for v in crate::waveform::HotCueColor::ALL {
                ui.horizontal(|ui| {
                    ui.set_min_width(170.0);
                    radio(ui, &mut s.hot_cue_color, v, v.label());
                    // A–H in it.
                    let left = ui.min_rect().left() + 180.0;
                    let y = ui.min_rect().center().y;
                    for n in 1..=8u32 {
                        let r = egui::Rect::from_center_size(egui::pos2(left + n as f32 * 18.0, y), egui::Vec2::splat(14.0));
                        ui.painter().rect_filled(r, 1.0, v.color(n));
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, crate::waveform::hot_cue_letter(n), egui::FontId::proportional(10.0), Color32::BLACK);
                    }
                });
            }
            note(ui, "Hot cue loops are amber in all of them.");
        });
        card(ui, "PAD FX color", |ui| padfx_colors(ui, &mut s.padfx_colors));
        card(ui, "SAMPLER color", |ui| {
            radio(ui, &mut s.sampler_color_sync, true, "Sync with Frequency");
            radio(ui, &mut s.sampler_color_sync, false, "Fixed");
        });
    }

    fn page_routing(&mut self, ui: &mut egui::Ui) {
        let sources = self.record_sources();
        let recording = self.perf.recorder.is_some();
        let automix = self.automix_on();
        let s = &mut self.prefs.settings;
        let ask = egui::Id::unique("external-mixer-ask");
        card(ui, "Mixer Mode", |ui| {
            let mut external = s.external_mixer;
            radio(ui, &mut external, false, "Internal");
            radio(ui, &mut external, true, "External");
            if external != s.external_mixer {
                if external && automix {
                    ui.data_mut(|d| d.insert_temp(ask, true));
                } else {
                    s.external_mixer = external;
                }
            }
            if ui.data(|d| d.get_temp(ask).unwrap_or(false)) {
                note(ui, "Automix will stop when switching to External Mixer mode. Are you sure you want to switch to External Mixer mode?");
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    let yes = ui.button("Yes").clicked();
                    s.external_mixer |= yes;
                    if yes || ui.button("No").clicked() || !automix {
                        ui.data_mut(|d| d.remove_temp::<bool>(ask));
                    }
                });
            }
            note(ui, "For PERFORMANCE. Internal: rekordcraft's mixer. External: a DJ mixer outside; every deck, the sampler and the preview have outputs of their own, and rekordcraft's faders, equalizers, CFX, MERGE FX, Automix and headphones are off.");
        });
        if s.external_mixer {
            card(ui, "External Mixer Outputs", |ui| {
                let pairs = (audio::output_channels(s.output_device.as_deref()) / 2) as u8;
                for (k, name) in ["Output Deck1", "Output Deck2", "Output Deck3", "Output Deck4", "Output Sampler Deck", "Output Preview"].into_iter().enumerate() {
                    sub(ui, name);
                    let name = |p: Option<u8>| match p {
                        None => "Off".to_string(),
                        Some(p) if p < pairs => format!("Channels {}–{}", 2 * p + 1, 2 * p + 2),
                        Some(p) => format!("Channels {}–{} (not on this device)", 2 * p + 1, 2 * p + 2),
                    };
                    let to = &mut s.external_pairs[k];
                    dropdown(ui, &format!("external_{k}"), &name(*to), |ui| {
                        for p in std::iter::once(None).chain((0..pairs).map(Some)) {
                            ui.selectable_value(to, p, name(p));
                        }
                    });
                }
                note(ui, "Outputs on the same channels are added up.");
            });
        }
        card(ui, "Outputs", |ui| {
            // A controller's sound card has 4 outputs or more: master on one pair, headphones
            // on another.
            let pair = |p: u8| format!("Channels {}–{}", 2 * p + 1, 2 * p + 2);
            let channels = || audio::output_channels(s.output_device.as_deref()).max(2);
            sub(ui, "Master");
            dropdown(ui, "main_pair", &pair(s.main_pair), |ui| {
                for p in 0..(channels() / 2) as u8 {
                    if ui.selectable_label(s.main_pair == p, pair(p)).clicked() {
                        s.main_pair = p;
                        for other in [&mut s.head_pair, &mut s.booth_pair] {
                            *other = other.filter(|o| *o != p);
                        }
                    }
                }
            });
            sub(ui, "Headphones (cue)");
            let cur = s.head_pair.map(pair).unwrap_or_else(|| "Off".into());
            dropdown(ui, "head_pair", &cur, |ui| {
                if ui.selectable_label(s.head_pair.is_none(), "Off").clicked() {
                    s.head_pair = None;
                }
                for p in 0..(channels() / 2) as u8 {
                    if p != s.main_pair && ui.selectable_label(s.head_pair == Some(p), pair(p)).clicked() {
                        s.head_pair = Some(p);
                        s.booth_pair = s.booth_pair.filter(|b| *b != p);
                    }
                }
            });
            sub(ui, "Booth");
            let cur = s.booth_pair.map(pair).unwrap_or_else(|| "Off".into());
            dropdown(ui, "booth_pair", &cur, |ui| {
                if ui.selectable_label(s.booth_pair.is_none(), "Off").clicked() {
                    s.booth_pair = None;
                }
                for p in 0..(channels() / 2) as u8 {
                    if p != s.main_pair && Some(p) != s.head_pair && ui.selectable_label(s.booth_pair == Some(p), pair(p)).clicked() {
                        s.booth_pair = Some(p);
                    }
                }
            });
            if s.booth_pair.is_some() {
                sub(ui, "Booth level");
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    ui.spacing_mut().slider_width = (ui.available_width() - 100.0).max(60.0);
                    if ui.add(egui::Slider::new(&mut s.booth_level, -40.0..=12.0).step_by(0.5).suffix(" dB")).double_clicked() {
                        s.booth_level = 0.0;
                    }
                });
                note(ui, "The booth has the master's sound; the master level does not change it.");
            }
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Headphones or a booth on a pair the device does not have play nothing.").size(11.5).color(Color32::from_gray(0x90)));
            });
        });
        card(ui, "Input Record", |ui| {
            sub(ui, "Audio input");
            ui.add_enabled_ui(!recording, |ui| {
                let was = s.record_input.clone();
                input_dropdown(ui, "record_input", &mut s.record_input);
                if s.record_input != was {
                    // What was just chosen is what will be recorded.
                    s.record_source = if s.record_input.is_some() { crate::perform::linein::FIRST } else { 0 };
                }
            });
            note(ui, "A turntable, a mixer or anything else connected to this computer. rekordcraft listens to it while the recording panel shows it, after you choose it or press REC.");
            sub(ui, "Recording source");
            let current = sources.iter().find(|(n, _)| *n == s.record_source).map_or("Master Out", |(_, label)| label.as_str());
            ui.add_enabled_ui(!recording, |ui| {
                dropdown(ui, "record_source", current, |ui| {
                    for (n, name) in &sources {
                        ui.selectable_value(&mut s.record_source, *n, name);
                    }
                });
            });
        });
        self.card_microphone(ui);
    }

    fn card_microphone(&mut self, ui: &mut egui::Ui) {
        let m = &mut self.prefs.settings.mic;
        card(ui, "Microphone", |ui| {
            let was = m.input.clone();
            input_dropdown(ui, "mic", &mut m.input);
            if m.input != was {
                m.channel = 0;
            }
            let Some(input) = m.input.clone() else {
                note(ui, "With an input chosen, PERFORMANCE has the microphone panel at the left under the decks, with the Mixer panel.");
                return;
            };
            let channel = |k: u16| format!("Channel {}", k + 1);
            sub(ui, "Channel");
            dropdown(ui, "mic_channel", &channel(m.channel), |ui| {
                for k in 0..rekordcraft_engine::input_channels((!input.is_empty()).then_some(input.as_str())).max(1) {
                    ui.selectable_value(&mut m.channel, k, channel(k));
                }
            });
            sub(ui, "Level");
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.spacing_mut().slider_width = (ui.available_width() - 100.0).max(60.0);
                if ui.add(egui::Slider::new(&mut m.level, crate::perform::mic::LEVEL).step_by(0.5).suffix(" dB")).double_clicked() {
                    m.level = 0.0;
                }
            });
            note(ui, "rekordcraft listens only while MIC ON is lit. Beside loudspeakers a microphone may howl: turn the level down, or use FEEDBACK REDUCER.");
        });
    }

    fn page_audio(&mut self, ui: &mut egui::Ui) {
        let pc_was = self.prefs.settings.pc_master_out;
        let mut pc = pc_was;
        let s = &mut self.prefs.settings;
        let devices = audio::output_devices();
        let info = audio::output_info().map(|(_, r)| r);
        card(ui, "Audio", |ui| {
            let cur = s.output_device.clone().unwrap_or_else(|| "System default".into());
            dropdown(ui, "device", &cur, |ui| {
                if ui.selectable_label(s.output_device.is_none(), "System default").clicked() {
                    s.output_device = None;
                }
                for d in &devices {
                    if ui.selectable_label(s.output_device.as_deref() == Some(d), d).clicked() {
                        s.output_device = Some(d.clone());
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Takes effect the next time rekordcraft starts.").size(11.5).color(Color32::from_gray(0x90)));
            });
            ui.add_space(6.0);
            toggle(ui, &mut pc, "Output audio through the computer's speakers and the DJ equipment (PC MASTER OUT)");
        });
        if pc != pc_was {
            self.set_pc_master_out(pc);
        }
        let s = &mut self.prefs.settings;
        card(ui, "Sample rate", |ui| {
            let rate = info.map(|r| format!("{r} Hz")).unwrap_or_else(|| "—".into());
            dropdown(ui, "rate", &rate, |ui| {
                let _ = ui.selectable_label(true, &rate);
            });
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("The output device's own rate; tracks are resampled to it.").size(11.5).color(Color32::from_gray(0x90)));
            });
        });
        card(ui, "Buffer size", |ui| {
            let rate = info.unwrap_or(44_100) as f32;
            let label = |b: u32| if b == 0 { "Device default".to_string() } else { format!("{b} samples ({:.1} ms)", b as f32 / rate * 1000.0) };
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new(label(s.buffer)).size(13.0).color(Color32::WHITE));
            });
            let mut k = BUFFERS.iter().position(|b| *b == s.buffer).unwrap_or(0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.spacing_mut().slider_width = ui.available_width() - 60.0;
                if ui.add(egui::Slider::new(&mut k, 0..=BUFFERS.len() - 1).show_value(false)).changed() {
                    s.buffer = BUFFERS[k];
                }
            });
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Takes effect the next time rekordcraft starts.").size(11.5).color(Color32::from_gray(0x90)));
            });
        });
        card(ui, "Metronome", |ui| {
            radio(ui, &mut s.click_sound, 0, "Click 01");
            radio(ui, &mut s.click_sound, 1, "Click 02");
            radio(ui, &mut s.click_sound, 2, "Click 03");
            ui.separator();
            sub(ui, "Volume level");
            radio(ui, &mut s.click_level, 0, "Small");
            radio(ui, &mut s.click_level, 1, "Middle");
            radio(ui, &mut s.click_level, 2, "Large");
        });
        if self.prefs.mode == crate::perform::Mode::Performance {
            card(ui, "Preview Volume", |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    ui.spacing_mut().slider_width = ui.available_width() - 60.0;
                    if ui.add(egui::Slider::new(&mut s.preview_volume, 0.0..=1.0).show_value(false)).double_clicked() {
                        s.preview_volume = crate::Settings::default().preview_volume;
                    }
                });
            });
        }
    }

    fn page_analysis(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.prefs.settings;
        card(ui, "Track Analysis", |ui| {
            use rekordcraft_core::dynamic::Mode;
            sub(ui, "Track Analysis Mode");
            radio(ui, &mut s.analysis_mode, Mode::Normal, "Normal: for tracks with a constant tempo");
            radio(ui, &mut s.analysis_mode, Mode::Dynamic, "Dynamic: for tracks that change tempo");
            radio(ui, &mut s.analysis_mode, Mode::Auto, "Auto: chooses one of them for each track");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("BPM Range").size(13.0).color(Color32::WHITE));
            });
            dropdown(ui, "bpm-range", &format!("{}-{}", s.bpm_lo, s.bpm_hi), |ui| {
                for (lo, hi) in BPM_RANGES {
                    if ui.selectable_label((s.bpm_lo, s.bpm_hi) == (lo, hi), format!("{lo}-{hi}")).clicked() {
                        s.bpm_lo = lo;
                        s.bpm_hi = hi;
                    }
                }
            });
            ui.separator();
            sub(ui, "Track Analysis Setting");
            check(ui, &mut s.analyze_grid, "BPM / Grid");
            check(ui, &mut s.analyze_key, "Key");
            check(ui, &mut s.analyze_phrase, "Phrase");
            check(ui, &mut s.stems.vocal, "Vocal");
            note(ui, "Found with the STEMS Engine (Stemd) after the rest of the analysis, one track at a time: about 10 to 20 s each with the Fast model on Apple silicon. Tracks that have it already are left as they are.");
            ui.separator();
            sub(ui, "Auto Analysis");
            toggle(ui, &mut s.auto_analyze, "Analyze tracks when they are added");
        });
        card(ui, "Key Analysis", |ui| {
            check(ui, &mut s.write_key, "Write the value to the ID3 tag");
        });
        card(ui, "Analysis Process", |ui| {
            use crate::jobs::AnalysisProcess;
            sub(ui, "Concurrent Process Mode");
            radio(ui, &mut s.analysis_process, AnalysisProcess::Performance, "Performance");
            radio(ui, &mut s.analysis_process, AnalysisProcess::Normal, "Normal");
            radio(ui, &mut s.analysis_process, AnalysisProcess::PowerSaving, "Power saving");
        });
    }

    fn page_cue_analysis(&mut self, ui: &mut egui::Ui) {
        use rekordcraft_core::intelligent_cue::{MAX_HOT, MAX_MEMORY};
        let trend = self.prefs.cue_trend.as_ref().map(|t| t.tracks);
        let s = &mut self.prefs.settings.intelligent_cue;
        card(ui, "Intelligent Cue Creation", |ui| {
            toggle(ui, &mut s.enabled, "Set CUE during analysis");
            radio(ui, &mut s.auto, true, "Auto");
            note(ui, "Cues on the starts of the track's phrases, the most important ones first.");
            let personal = match &trend {
                Some(n) => format!("Your own CUE points count too, learnt from {n} track(s) of the CUE Analysis Playlist."),
                None => "To have them where you put them yourself, add 30 or more tracks with your CUE points to the CUE Analysis Playlist and click Start beside it.".into(),
            };
            note(ui, &personal);
            radio(ui, &mut s.auto, false, "Manual");
            note(ui, "Cues on 1.1Bars and at equal distances from it.");
            ui.separator();
            sub(ui, "CUE Type");
            radio(ui, &mut s.hot, true, "HOT CUE");
            number(ui, "cue-hot-limit", "upper limit", &mut s.max_hot, 1..=MAX_HOT);
            radio(ui, &mut s.hot, false, "MEMORY CUE");
            number(ui, "cue-memory-limit", "upper limit", &mut s.max_memory, 1..=MAX_MEMORY);
            ui.separator();
            sub(ui, "CUE Setting");
            ui.add_enabled_ui(!s.auto, |ui| {
                check(ui, &mut s.first_bar, "Set to 1.1Bars");
                check(ui, &mut s.repeat, "Repeat CUE settings per setting value of bars from 1.1Bars");
                number(ui, "cue-bars", "Bars Setting", &mut s.bars, [4, 8, 16, 32, 64]);
            });
            let ask = egui::Id::unique("cue-overwrite-question");
            if toggle(ui, &mut s.keep, "Prohibit overwriting CUEs") && !s.keep {
                // As rekordbox: asked before cues may be lost.
                s.keep = true;
                ui.data_mut(|d| d.insert_temp(ask, true));
            }
            if ui.data(|d| d.get_temp(ask)) == Some(true) {
                note(ui, "CUEs that have already been set may be overwritten and deleted during analysis. Change the setting?");
                ui.horizontal(|ui| {
                    ui.add_space(66.0);
                    let change = ui.button("Change").clicked();
                    if change {
                        s.keep = false;
                    }
                    if change || ui.button("Cancel").clicked() {
                        ui.data_mut(|d| d.remove::<bool>(ask));
                    }
                });
            }
            toggle(ui, &mut s.comment, "Add a comment to CUE");
        });
    }

    /// Extensions › STEMS, as rekordbox's page, with Stemd in the place of its own model.
    fn page_stems(&mut self, ui: &mut egui::Ui) {
        use crate::stems::{self, Status};
        let s = &mut self.prefs.settings.stems;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let was = s.enabled;
            toggle(ui, &mut s.enabled, "Enable the STEMS Function");
            if was && !s.needed() {
                // Its models take a gigabyte of memory.
                std::thread::spawn(stems::shutdown);
            }
        });
        ui.add_space(4.0);
        let program = stems::find(&s.config());
        let status = stems::status();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_enabled_ui(s.enabled, |ui| toggle(ui, &mut s.groove, "Enable the GROOVE CIRCUIT Function"));
        });
        ui.add_space(4.0);
        card(ui, "Stemd", |ui| {
            note(ui, "Tracks are separated by Stemd, a separate free program. rekordcraft runs it in the background, for this computer only.");
            note(ui, "Stemd downloads its models itself. They have licences of their own, named with each model.");
            let text = match (&status, &program) {
                (Status::Running { preset, own: false }, _) => format!("Using the Stemd that is open ({preset}); the analysis process is chosen there"),
                (Status::Running { preset, .. }, _) => format!("Running ({preset})"),
                (Status::Downloading(p), _) => format!("Downloading the model: {p}%"),
                (Status::Starting, _) => "Starting…".into(),
                (_, None) => "Not installed".into(),
                (Status::Failed(e), _) => e.clone(),
                (Status::Idle, Some(_)) => "Installed".into(),
            };
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new(text).size(13.0).strong().color(Color32::WHITE));
            });
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                if ui.button("About Stemd…").on_hover_text(stems::HOME_PAGE).clicked() {
                    crate::platform::open(stems::HOME_PAGE);
                }
                if ui.button("Choose the program…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_file() {
                        s.program = Some(p);
                    }
                }
                if s.program.is_some() && ui.button("Use the usual place").clicked() {
                    s.program = None;
                }
            });
            if let Some(p) = &s.program {
                note(ui, &p.display().to_string());
            }
        });
        card(ui, "STEMS mode", |ui| {
            radio(ui, &mut s.four, false, "3 Stems(VOCAL, INST, DRUMS)");
            radio(ui, &mut s.four, true, "4 Stems(VOCAL, INST, BASS, DRUMS)");
        });
        card(ui, "STEMS Analysis Process", |ui| {
            for (m, name) in stems::Model::ALL.into_iter().zip(["Prioritize speed (Fast)", "Balanced", "Prioritize sound quality (Quality)"]) {
                radio(ui, &mut s.model, m, name);
                let there = if m.there() { "downloaded".into() } else { format!("{} MB to download", m.size() / 1_000_000) };
                note(ui, &format!("{} The model is {}; {there}.", m.about(), m.licence()));
            }
        });
        card(ui, "ACTIVE STEM/STEM ISO/STEM FX Layout", |ui| {
            use stems::layout::{name, StemLayout};
            radio(ui, &mut s.layout, StemLayout::Auto, "Auto Layout");
            radio(ui, &mut s.layout, StemLayout::Custom, "Custom Layout");
            ui.add_enabled_ui(s.layout == StemLayout::Custom, |ui| {
                dropdown(ui, "stem-layout", name(s.custom_layout, s.four), |ui| {
                    for n in 1..=6 {
                        ui.selectable_value(&mut s.custom_layout, n, name(n, s.four));
                    }
                });
            });
            radio(ui, &mut s.layout, StemLayout::Hidden, "Do not display");
        });
        card(ui, "STEM Waveform Display", |ui| {
            toggle(ui, &mut s.waveform, "Show only the Stems that sound in the enlarged waveform");
        });
        card(ui, "ACTIVE STEM Setting", |ui| {
            radio(ui, &mut s.solo, false, "MUTE");
            radio(ui, &mut s.solo, true, "SOLO");
            toggle(ui, &mut s.reset, "Reset the MUTE/SOLO state while loading");
        });
        card(ui, "DRUM SWAP", |ui| {
            sub(ui, "Eject/Load Lock");
            radio(ui, &mut s.swap_lock, false, "Unlock");
            radio(ui, &mut s.swap_lock, true, "Lock");
            toggle(ui, &mut s.swap_titles, "Display track titles on DRUM SWAP SLOT");
        });
        card(ui, "DRUM CAPTURE", |ui| {
            radio(ui, &mut s.capture_original, false, "DRUMS Stem");
            radio(ui, &mut s.capture_original, true, "Original track");
            sub(ui, "Location of Files");
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                let folder = s.capture_dir();
                let path = folder.display().to_string();
                let w = (ui.available_width() - 90.0).max(0.0);
                ui.add_sized([w, 22.0], egui::Label::new(RichText::new(&path).monospace().size(11.5)).truncate()).on_hover_text(&path);
                if ui.button("Browse").clicked() {
                    if let Some(folder) = rfd::FileDialog::new().set_directory(folder).pick_folder() {
                        s.capture_folder = Some(folder);
                    }
                }
            });
        });
        if matches!(status, Status::Starting | Status::Downloading(_)) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn page_dj_system(&mut self, ui: &mut egui::Ui, tab: usize) {
        match tab {
            0 => {
                let st = &mut self.prefs.settings;
                card(ui, "Waveform color", |ui| {
                    sub(ui, "Waveform color displayed on CDJ/XDJ");
                    radio(ui, &mut st.cdj_wave_color, 0, "BLUE");
                    radio(ui, &mut st.cdj_wave_color, 1, "RGB");
                    radio(ui, &mut st.cdj_wave_color, 2, "3Band");
                });
                card(ui, "Waveform Current Position", |ui| {
                    sub(ui, "Waveform Current Position displayed on CDJ/XDJ");
                    radio(ui, &mut st.cdj_wave_left, true, "LEFT");
                    radio(ui, &mut st.cdj_wave_left, false, "CENTER");
                });
                card(ui, "Waveform Divisions", |ui| {
                    sub(ui, "Waveform division displayed under the CDJ/XDJ waveform");
                    radio(ui, &mut st.cdj_divisions_phrase, false, "Time Scale");
                    radio(ui, &mut st.cdj_divisions_phrase, true, "Phrase");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        ui.label(RichText::new("Written to the drive with the next export.").size(11.5).color(Color32::from_gray(0x90)));
                    });
                });
                card(ui, "Image On-Jog Display", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Import image file").clicked() {
                            if let Some(path) = crate::device_settings::choose_image() {
                                match crate::device_settings::import(&path) {
                                    Ok(_) => st.jog_image_source = Some(path),
                                    Err(error) => self.status = format!("Import failed. {error:#}"),
                                }
                            }
                        }
                        if ui.add_enabled(st.jog_image_source.is_some(), egui::Button::new("Delete image")).clicked() {
                            st.jog_image_source = None;
                        }
                        ui.label(st.jog_image_source.as_deref().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("No image"));
                    });
                });
            }
            1..=4 | 6 => {
                ui.label("Settings for new drives. A drive that has its own settings keeps them.");
                ui.add_space(8.0);
                ui.push_id(("dj-template", tab), |ui| {
                    crate::device_settings::edit_defaults(ui, tab, &mut self.prefs.settings);
                });
            }
            _ => {
                let s = &mut self.prefs.settings;
                card(ui, "Delete tracks", |ui| {
                    toggle(ui, &mut s.remove_playlist_tracks, "Delete a playlist's tracks from the device when deleting the playlist");
                });
                card(ui, "History", |ui| {
                    toggle(ui, &mut s.auto_import_history, "Import the play history automatically");
                });
            }
        }
    }

    fn page_keyboard(&mut self, ui: &mut egui::Ui) {
        use crate::deck::keys::{APP_KEYS, DECK1_KEYS, DECK_KEYS};
        let capture = ui.make_persistent_id("assign-player-key");
        let mut editing = ui.data(|d| d.get_temp::<u16>(capture));
        let bindings = &mut self.prefs.settings.export_keys;
        if let Some(id) = editing {
            if let Some((key, modifiers)) = ui.input(|input| input.events.iter().find_map(|event| match event {
                egui::Event::Key { key, physical_key, modifiers, pressed: true, repeat: false } =>
                    Some((physical_key.unwrap_or(*key), *modifiers)),
                _ => None,
            })) {
                if key == egui::Key::Escape {
                    editing = None;
                } else if let Err(message) = bindings.assign(id, key, modifiers) {
                    ui.colored_label(Color32::LIGHT_RED, message);
                } else {
                    editing = None;
                }
            }
        }
        let player1: Vec<(String, String)> = DECK1_KEYS.iter().map(|(_, n, c, _)| (n.to_string(), c.label())).collect();
        let app: Vec<(String, String)> = APP_KEYS.iter().map(|(_, n, c, _)| (n.to_string(), c.label())).collect();
        let browse: Vec<(String, String)> = [
            ("Search within the track list", "⌘F"),
            ("Select all tracks", "⌘A"),
            ("Move the selection", "↑ / ↓"),
            ("Load the selected track", "Return"),
            ("Remove the selection", "⌫"),
            ("Close a menu or cancel renaming", "Esc"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let groups = [("Player 1", player1), ("Application", app), ("Browse", browse)];
        ui.label(RichText::new("Click a shortcut to change it. Shift controls the second deck, Esc cancels.").size(11.5).color(Color32::from_gray(0x90)));
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Frame::new().fill(Color32::from_gray(0x10)).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("▼ Player 1 / Player 2").strong().color(Color32::WHITE));
                for &(id, name, default, _) in DECK_KEYS {
                    let combo = bindings.get(id, default).label();
                    ui.horizontal(|ui| {
                        ui.add_space(22.0);
                        ui.label(name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let text = if editing == Some(id) { "Press a key…".into() } else { format!("{combo}   ⇧{combo}") };
                            if ui.button(text).clicked() {
                                editing = Some(id);
                            }
                        });
                    });
                }
                ui.data_mut(|d| {
                    d.remove::<u16>(capture);
                    if let Some(id) = editing {
                        d.insert_temp(capture, id);
                    }
                });
                for (group, items) in groups {
                    ui.label(RichText::new(format!("▼ {group}")).strong().color(Color32::WHITE));
                    for (what, key) in items {
                        ui.horizontal(|ui| {
                            ui.add_space(22.0);
                            ui.label(RichText::new(what).color(Color32::from_gray(0xd0)));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(key).monospace().color(Color32::WHITE));
                            });
                        });
                    }
                    ui.add_space(6.0);
                }
            });
        });
    }

    fn page_advanced(&mut self, ui: &mut egui::Ui, tab: usize) {
        match tab {
            0 => {
                let mut import: Option<std::path::PathBuf> = None;
                let xml_grid = &mut self.prefs.settings.xml_grid;
                card(ui, "rekordbox xml", |ui| {
                    sub(ui, "Export beat grid information");
                    radio(ui, xml_grid, false, "None");
                    radio(ui, xml_grid, true, "BPM change points");
                    ui.separator();
                    sub(ui, "Imported Library");
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        let path = self.prefs.settings.rekordbox_xml.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                        let w = ui.available_width() - 200.0;
                        ui.add_sized([w, 22.0], egui::Label::new(RichText::new(if path.is_empty() { "—".to_string() } else { path }).monospace().size(11.5)).truncate());
                        if ui.button("Browse").clicked() {
                            if let Some(f) = rfd::FileDialog::new().add_filter("rekordbox xml", &["xml"]).pick_file() {
                                self.prefs.settings.rekordbox_xml = Some(f);
                            }
                        }
                        if ui.add_enabled(self.prefs.settings.rekordbox_xml.is_some(), egui::Button::new("Import")).clicked() {
                            import = self.prefs.settings.rekordbox_xml.clone();
                        }
                    });
                });
                if let Some(f) = import {
                    self.import_rekordbox(&f);
                }
                let file = self.itunes_file();
                card(ui, if cfg!(target_os = "macos") { "iTunes / Apple Music" } else { "iTunes" }, |ui| {
                    sub(ui, "iTunes Library File");
                    let chosen = &mut self.prefs.settings.itunes_xml;
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        let path = file.map(|p| p.display().to_string()).unwrap_or_else(|| "—".into());
                        let w = ui.available_width() - 200.0;
                        ui.add_sized([w, 22.0], egui::Label::new(RichText::new(path).monospace().size(11.5)).truncate());
                        if ui.button("Browse").clicked() {
                            if let Some(f) = rfd::FileDialog::new().add_filter("iTunes Library XML", &["xml"]).pick_file() {
                                *chosen = Some(f);
                            }
                        }
                        if ui.add_enabled(chosen.is_some(), egui::Button::new("Clear")).clicked() {
                            *chosen = None;
                        }
                    });
                    note(ui, "Its tracks and playlists are then in the tree under iTunes. In Music: File › Library › Export Library…; in iTunes: Preferences › Advanced › Share iTunes Library XML with other applications.");
                    ui.separator();
                    toggle(ui, &mut self.prefs.settings.grouping_label, "Convert \"Grouping\" to rekordcraft \"Label\"");
                    note(ui, "For tracks imported from Music or iTunes from now on. Tracks without a grouping keep their label.");
                });
                let mut sync_now = false;
                card(ui, "rekordbox library", |ui| {
                    toggle(ui, &mut self.prefs.settings.rekordbox_library, "Show rekordbox's library and keep it up to date");
                    toggle(ui, &mut self.prefs.settings.rekordbox_write, "Save changes to rekordbox's library (new tracks, ratings, colours, comments, tags, My Tags, cues, beat grids, playlists and folders), while rekordbox is closed; its library is copied aside first");
                    toggle(ui, &mut self.prefs.settings.rekordbox_browse, "Keep browse settings synchronized (columns, their order and widths, sort, tree width; taken at start when rekordbox changed them)");
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        ui.add(egui::Label::new(
                            RichText::new("rekordbox's tracks and playlist tree, read from its own library on this computer whenever rekordbox changes it; changes made here are saved back to it while rekordbox is closed. When both change the same thing, rekordbox's wins.")
                                .size(12.0)
                                .color(Color32::from_gray(0xa8))).wrap(),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        sync_now = ui.button("Read now").clicked();
                    });
                });
                if sync_now {
                    self.check_rekordbox(true);
                }
                card(ui, "Auto Relocate Search Folders", |ui| {
                    let s = &mut self.prefs.settings;
                    check(ui, &mut s.relocate_music, "Music");
                    check(ui, &mut s.relocate_movies, if cfg!(windows) { "Videos" } else { "Movies" });
                    check(ui, &mut s.relocate_desktop, "Desktop");
                    sub(ui, "Specified user folders");
                    let folders = &mut s.relocate_folders;
                    let mut drop = None;
                    for (i, f) in folders.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add_space(30.0);
                            ui.label(RichText::new(f.display().to_string()).monospace().size(11.5));
                            if ui.small_button("×").on_hover_text("Remove from the search folders").clicked() {
                                drop = Some(i);
                            }
                        });
                    }
                    if let Some(i) = drop {
                        folders.remove(i);
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        if ui.button("Add folder…").clicked() {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                if !folders.contains(&d) {
                                    folders.push(d);
                                }
                            }
                        }
                    });
                });
            }
            1 => {
                let s = &mut self.prefs.settings;
                card(ui, "Color", |ui| {
                    if s.color_names.len() < 8 {
                        s.color_names.resize(8, String::new());
                    }
                    egui::Grid::new("color-names").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        for (k, name) in s.color_names.iter_mut().enumerate().take(8) {
                            ui.horizontal(|ui| {
                                ui.add_space(if k % 2 == 0 { 30.0 } else { 0.0 });
                                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 4.5, crate::theme::track_color(k as u8 + 1));
                                // A set width: a grid column takes no more than its first look at it asked for.
                                ui.add_sized([180.0, 20.0], egui::TextEdit::singleline(name).background_color(Color32::BLACK));
                            });
                            if k % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                });
                card(ui, "Drop-down menu", |ui| {
                    toggle(ui, &mut s.hold_menu, "Display the menu when long-pressing a track for 1 second.");
                });
                card(ui, "Tag List", |ui| {
                    check(ui, &mut s.tag_list_remove_on_load, "Delete a track from Tag List when the track is loaded");
                    check(ui, &mut s.tag_list_clear_on_exit, "Delete all tracks from Tag List when exiting rekordcraft");
                });
                card(ui, "Library Protection", |ui| {
                    toggle(ui, &mut s.library_protection, "Protect library edit.");
                    note(ui, "Tracks and lists cannot be edited, deleted or imported by hand. Cues, grids and analysis still work.");
                });
                card(ui, "Edit Library", |ui| {
                    toggle(ui, &mut s.dblclick_edit, "Double-click to edit");
                    let alt = if cfg!(target_os = "macos") { "Option" } else { "Alt" };
                    note(ui, &format!("On: double-click a cell of the track list to edit it; hold {alt} and double-click a track to load it."));
                    note(ui, "Off: click a cell of the selected track to edit it; double-click a track to load it.");
                });
                card(ui, "Playback time setting", |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        ui.vertical(|ui| {
                            ui.label("The length of time before a track is added to Histories");
                            ui.label("(Length of time before played tracks are displayed in color)");
                            ui.add_space(6.0);
                            ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(60.0);
                            ui.add(egui::Slider::new(&mut s.played_time, 1..=60).suffix(" seconds"));
                        });
                    });
                    note(ui, "In PERFORMANCE mode. A pause starts the count again.");
                });
                card(ui, "Tags", |ui| {
                    check(ui, &mut s.write_tags, "Write Track Information edits to the audio files' tags");
                });
            }
            2 => {
                let s = &mut self.prefs.settings;
                card(ui, "Recordings", |ui| {
                    sub(ui, "Recording folder");
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        let folder = s.recordings_dir();
                        let path = folder.display().to_string();
                        let w = (ui.available_width() - 90.0).max(0.0);
                        ui.add_sized([w, 22.0], egui::Label::new(RichText::new(&path).monospace().size(11.5)).truncate()).on_hover_text(&path);
                        if ui.button("Browse").clicked() {
                            if let Some(folder) = rfd::FileDialog::new().set_directory(folder).pick_folder() {
                                s.recordings_folder = Some(folder);
                            }
                        }
                    });
                    recording_options(ui, &mut s.recording);
                });
            }
            _ => {
                card(ui, "Updates", |ui| {
                    check(ui, &mut self.prefs.settings.check_updates, "Check for a new version at start (pre-releases included)");
                });
                card(ui, "HOT CUE", |ui| {
                    let s = &mut self.prefs.settings;
                    toggle(ui, &mut s.smart_cue, "Overwrite the current Cue with a Hot Cue (Smart Cue)");
                    toggle(ui, &mut s.gate_cue, "Gate playback during Pause (Gate Cue)");
                });
                card(ui, "Export Loop As WAV", |ui| {
                    sub(ui, "Sample Rate");
                    let rate = &mut self.prefs.settings.loop_wav_rate;
                    radio(ui, rate, 48_000, "48kHz");
                    radio(ui, rate, 44_100, "44.1kHz");
                });
                card(ui, "Computer name", |ui| {
                    let host = crate::platform::computer_name();
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        ui.label(RichText::new(host).monospace().color(Color32::WHITE));
                    });
                });
            }
        }
    }

    /// "Reset to default settings": the current page's settings go back to their defaults.
    fn reset_page(&mut self) {
        let d = crate::Settings::default();
        let s = &mut self.prefs.settings;
        let performance = self.prefs.mode == crate::perform::Mode::Performance;
        match (self.prefs_cat, self.prefs_tab) {
            (0, 0) => {
                s.tooltips = d.tooltips;
                s.list_font = d.list_font;
                s.list_bold = d.list_bold;
                s.line_spacing = d.line_spacing;
                s.selected_center = d.selected_center;
                s.highlight_played = d.highlight_played;
                s.jog_countdown = d.jog_countdown;
                s.half_wave = d.half_wave;
                self.prefs.click_wave_cue = false;
                s.traffic_range = d.traffic_range;
                self.prefs.beat_count = Default::default();
                self.prefs.camelot = false;
                self.prefs.key_original = false;
            }
            (0, 1) => {
                s.phrase_enlarged = d.phrase_enlarged;
                s.phrase_overview = d.phrase_overview;
                s.phrase_names = d.phrase_names;
                (s.vocal_enlarged, s.vocal_overview) = (d.vocal_enlarged, d.vocal_overview);
                s.hidden_sections.clear();
                s.hot_cue_bank_lists = true;
                s.playlist_search = true;
                s.preview_cue_markers = true;
                s.all_tracks_in_playlists = true;
                s.tree_counts = true;
                s.cue_playlist = true;
                self.prefs.show_palette = true;
            }
            (0, _) => {
                s.hot_cue_color = d.hot_cue_color;
                s.padfx_colors.clear();
                s.sampler_color_sync = d.sampler_color_sync;
                self.prefs.set_wave_color(crate::waveform::WaveColor::Rgb);
            }
            (1, 1) => {
                s.main_pair = 0;
                s.head_pair = None;
                (s.booth_pair, s.booth_level, s.external_mixer, s.external_pairs) = (None, 0.0, false, d.external_pairs);
                s.record_source = 0;
                (s.record_input, s.record_level) = (None, 0.0);
                (s.mic.input, s.mic.channel, s.mic.level) = (None, 0, 0.0);
            }
            (1, _) => {
                s.output_device = None;
                s.buffer = 0;
                s.click_sound = 0;
                s.click_level = 1;
                s.preview_volume = d.preview_volume;
            }
            (2, 1) => s.intelligent_cue = d.intelligent_cue,
            (2, _) => {
                s.analysis_mode = d.analysis_mode;
                s.bpm_lo = d.bpm_lo;
                s.bpm_hi = d.bpm_hi;
                s.analyze_grid = true;
                s.analyze_key = true;
                s.write_key = false;
                s.analysis_process = Default::default();
                s.analyze_phrase = true;
                s.stems.vocal = false;
                s.auto_analyze = true;
            }
            (3, 0) => {
                s.cdj_wave_color = d.cdj_wave_color;
                s.cdj_wave_left = d.cdj_wave_left;
                s.cdj_divisions_phrase = d.cdj_divisions_phrase;
                s.jog_image_source = None;
            }
            (3, tab @ (1..=4 | 6)) => {
                let factory = rekordcraft_core::device_settings::DeviceSettings::factory();
                if let Some(template) = &mut s.device_template {
                    match tab {
                        1 => template.menu.categories = factory.menu.categories,
                        2 => template.menu.sorts = factory.menu.sorts,
                        3 => template.menu.column = factory.menu.column,
                        4 => {
                            let menu = template.menu.clone();
                            *template = factory;
                            template.menu = menu;
                        }
                        _ => template.set(2, 25, factory.value(2, 25)),
                    }
                }
                if tab == 4 {
                    s.cdj_divisions_phrase = d.cdj_divisions_phrase;
                }
            }
            (3, _) => {
                s.remove_playlist_tracks = true;
                s.auto_import_history = false;
            }
            (4, 0) => {
                (s.auto_cue, s.auto_cue_level, s.smart_cue, s.gate_cue) = (None, None, false, false);
                s.controller.reset_deck();
            }
            (4, 1) => {
                s.controller.reset_mixer();
                (s.mic.advanced, s.mic.talkover_db) = (d.mic.advanced, d.mic.talkover_db);
            }
            (4, 2) => s.sampler = Default::default(),
            (4, 3) => s.controller.reset_effect(),
            (4, 4) => s.mpl = Default::default(),
            (4, 5) => {
                let c = &mut s.controller;
                (c.quantize, c.link_start_stop, c.link_panel) = Default::default();
            }
            (5, _) if performance => s.perf_keys.reset(),
            (5, _) => s.export_keys = Default::default(),
            (7, _) => s.stems = crate::StemsSettings { enabled: s.stems.enabled, program: s.stems.program.take(), vocal: s.stems.vocal, ..d.stems },
            (6, 2) => (s.recordings_folder, s.recording) = (None, Default::default()),
            (6, _) => {
                s.color_names = d.color_names;
                s.tag_list_remove_on_load = false;
                s.tag_list_clear_on_exit = false;
                s.write_tags = true;
                if self.prefs_tab == 0 {
                    s.grouping_label = d.grouping_label;
                    s.itunes_xml = None;
                }
                if self.prefs_tab == 3 {
                    s.loop_wav_rate = d.loop_wav_rate;
                }
                if self.prefs_tab == 1 {
                    s.played_time = d.played_time;
                    s.library_protection = d.library_protection;
                    s.dblclick_edit = d.dblclick_edit;
                    s.hold_menu = d.hold_menu;
                }
            }
            _ => {}
        }
    }
}

/// Our own small icons for the categories.
fn draw_cat_icon(p: &egui::Painter, c: egui::Pos2, k: usize, col: Color32) {
    let st = egui::Stroke::new(1.4, col);
    match k {
        // View: an eye.
        0 => {
            p.circle_stroke(c, 2.6, st);
            p.line(vec![c + egui::vec2(-7.0, 0.0), c + egui::vec2(-3.5, -4.0), c + egui::vec2(3.5, -4.0), c + egui::vec2(7.0, 0.0), c + egui::vec2(3.5, 4.0), c + egui::vec2(-3.5, 4.0), c + egui::vec2(-7.0, 0.0)], st);
        }
        // Audio: a speaker.
        1 => {
            p.rect_filled(egui::Rect::from_center_size(c + egui::vec2(-4.0, 0.0), egui::vec2(4.0, 6.0)), 0.0, col);
            p.add(egui::Shape::convex_polygon(vec![c + egui::vec2(-2.0, -3.0), c + egui::vec2(4.0, -7.0), c + egui::vec2(4.0, 7.0), c + egui::vec2(-2.0, 3.0)], col, egui::Stroke::NONE));
        }
        // Analysis: a waveform.
        2 => {
            for (i, h) in [3.0, 6.0, 4.0, 7.0, 2.5].iter().enumerate() {
                let x = c.x - 6.0 + i as f32 * 3.0;
                p.line_segment([egui::pos2(x, c.y - h), egui::pos2(x, c.y + h)], st);
            }
        }
        // DJ System: a player.
        3 => {
            p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(14.0, 10.0)), 1.0, st, egui::StrokeKind::Inside);
            p.circle_stroke(c + egui::vec2(2.0, 0.0), 2.5, st);
        }
        // Controller: a jog wheel and two faders.
        4 => {
            p.circle_stroke(c + egui::vec2(-2.5, 0.0), 4.5, st);
            p.line_segment([c + egui::vec2(4.5, -6.0), c + egui::vec2(4.5, 6.0)], st);
            p.line_segment([c + egui::vec2(7.5, -6.0), c + egui::vec2(7.5, 6.0)], st);
        }
        // Keyboard: a key cap.
        5 => {
            p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(12.0, 12.0)), 2.0, st, egui::StrokeKind::Inside);
            p.text(c, egui::Align2::CENTER_CENTER, "A", egui::FontId::proportional(9.0), col);
        }
        // Extensions: two gears.
        7 => {
            for (o, r) in [(egui::vec2(-3.0, 2.5), 3.0), (egui::vec2(4.0, -3.0), 2.2)] {
                p.circle_stroke(c + o, r, st);
                for k in 0..6 {
                    let d = egui::Vec2::angled(k as f32 * std::f32::consts::TAU / 6.0);
                    p.line_segment([c + o + d * r, c + o + d * (r + 1.8)], st);
                }
            }
        }
        // Advanced: three lines.
        _ => {
            for i in 0..3 {
                let y = c.y - 4.0 + i as f32 * 4.0;
                p.line_segment([egui::pos2(c.x - 6.0, y), egui::pos2(c.x + 6.0, y)], st);
            }
        }
    }
}

#[test]
fn dj_defaults_pages_are_available_before_a_drive_is_connected() {
    assert_eq!(tabs_of(3), ["General", "Category", "Sort", "Column", "My Settings", "Device", "Other"]);
}

#[test]
fn export_keyboard_can_rebind_quantize_and_reset() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    app.prefs.mode = crate::perform::Mode::Export;
    app.prefs_cat = 5;
    let ctx = egui::Context::default();
    let mut frame = |events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 800.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.page_keyboard(ui));
        output.textures_delta.clear();
        output
    };
    let output = frame(vec![]);
    let pos = output.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.text().starts_with('Q') && !t.galley.text().contains("Quantize") => Some(t.pos + egui::vec2(3., 4.)),
        _ => None,
    }).unwrap();
    let click = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame(vec![egui::Event::PointerMoved(pos), click(true)]);
    frame(vec![click(false)]);
    let event = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
    frame(vec![event(egui::Key::F8)]);
    let press = |app: &mut App, key| {
        let ctx = egui::Context::default();
        let input = egui::RawInput { events: vec![event(key)], ..Default::default() };
        ctx.run_ui(input, |ui| app.handle_shortcuts(ui.ctx())).textures_delta.clear();
    };
    let before = app.deck.quantize;
    press(&mut app, egui::Key::F8);
    assert_ne!(app.deck.quantize, before);
    press(&mut app, egui::Key::Q);
    assert_ne!(app.deck.quantize, before);
    app.reset_page();
    press(&mut app, egui::Key::Q);
    assert_eq!(app.deck.quantize, before);
}

fn preferences_close_requested(ctx: &egui::Context, assigning_key: bool) -> bool {
    ctx.input_mut(|i| {
        i.viewport().close_requested()
            || (!assigning_key
                && (i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    || i.consume_key(egui::Modifiers::COMMAND, egui::Key::W)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_dismissal_shortcuts() {
        for (key, modifiers, assigning_key, expected) in [
            (egui::Key::Escape, egui::Modifiers::NONE, false, true),
            (egui::Key::W, egui::Modifiers::COMMAND, false, true),
            (egui::Key::W, egui::Modifiers::NONE, false, false),
            (egui::Key::Escape, egui::Modifiers::NONE, true, false),
            (egui::Key::W, egui::Modifiers::COMMAND, true, false),
        ] {
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                events: vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                assert_eq!(preferences_close_requested(ui.ctx(), assigning_key), expected, "{key:?} {modifiers:?}");
            });
            output.textures_delta.clear();
        }
    }
}

#[test]
fn parity_audio_routing_has_an_input_record_tab() {
    assert_eq!(tabs_of(1), ["Configuration", "Input/Output"]);
}

#[test]
fn cue_analysis_is_a_tab_of_analysis_and_resets() {
    assert_eq!(tabs_of(2), ["Track Analysis", "CUE Analysis"]);
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    (app.prefs_cat, app.prefs_tab) = (2, 1);
    app.prefs.settings.auto_analyze = false;
    app.prefs.settings.intelligent_cue.enabled = true;
    app.reset_page();
    assert_eq!(app.prefs.settings.intelligent_cue, Default::default());
    assert!(!app.prefs.settings.auto_analyze, "the other tab keeps its settings");
}

#[test]
fn an_analysis_keeps_the_grid_and_writes_the_key_as_set() {
    use rekordcraft_core::{analysis::Analysis, library::{read_tags, Library, Track}};
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = Library::open(dir.path()).unwrap();
    let file = |name: &str| {
        let path = dir.path().join(name);
        let mut b = crate::audio::wav_header(44_100, 8820).to_vec();
        b.resize(b.len() + 8820, 0);
        std::fs::write(&path, b).unwrap();
        path
    };
    let result = |bpm: f32| {
        let mut a = Analysis { duration_s: 60.0, bpm, key: Some("Am".into()), ..Default::default() };
        a.regrid(250.0, bpm);
        a
    };
    let path = file("a.wav");
    let id = app.lib.add_track(Track { path: path.clone(), ..Default::default() });
    app.analyzed(id, result(120.0));
    assert_eq!((app.lib.track(id).unwrap().key.as_str(), read_tags(&path).key.as_str()), ("Am", ""), "off by default");
    // BPM / Grid off: the grid stays; the key, already in the collection, goes to the file.
    app.prefs.settings.write_key = true;
    app.prefs.settings.analyze_grid = false;
    app.analyzed(id, result(130.0));
    assert_eq!((app.lib.track(id).unwrap().bpm, app.lib.load_analysis(id).unwrap().beats[0].tempo), (120.0, 12000));
    assert_eq!(read_tags(&path).key, "Am");
    // A new track gets no grid, and a key of its own stays.
    let path = file("b.wav");
    let id = app.lib.add_track(Track { path: path.clone(), key: "5A".into(), bpm: 99.0, ..Default::default() });
    app.analyzed(id, result(130.0));
    let t = app.lib.track(id).unwrap();
    assert_eq!((t.bpm, t.key.as_str(), t.analyzed), (99.0, "5A", true));
    assert!(app.lib.load_analysis(id).unwrap().beats.is_empty());
    assert_eq!(read_tags(&path).key, "");
}

#[test]
fn keys_can_be_shown_as_recorded() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    app.prefs.camelot = true;
    assert_eq!((app.key_display("A minor"), app.shifted_key("Am", 1)), ("8A".into(), "3A".into()));
    app.prefs.key_original = true;
    assert_eq!((app.key_display("A minor"), app.shifted_key("Am", 0)), ("A minor".into(), "Am".into()));
    assert_eq!(app.shifted_key("Am", 1), "3A", "a shifted key is worked out here");
}

#[test]
fn analysed_tracks_get_cues_only_when_asked() {
    use rekordcraft_core::analysis::Analysis;
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    let id = app.lib.add_track(rekordcraft_core::library::Track { path: "/music/cue.mp3".into(), ..Default::default() });
    let mut a = Analysis { duration_s: 60.0, bpm: 120.0, ..Default::default() };
    a.regrid(500.0, 120.0);
    app.set_intelligent_cues(id, &a);
    assert!(app.lib.track(id).unwrap().cues.is_empty(), "off by default");
    app.prefs.settings.intelligent_cue.enabled = true;
    app.set_intelligent_cues(id, &a);
    let cues = &app.lib.track(id).unwrap().cues;
    assert_eq!((cues.len(), cues[0].time_ms, cues[0].comment.as_str()), (1, 500, "1.1Bars"));
}

#[test]
fn overwriting_cues_is_asked_about_first() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    let ctx = egui::Context::default();
    // Clicks a label of the page; the page is drawn before, during and after the click.
    let click = |app: &mut App, label: &str| {
        let mut events = vec![];
        for step in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 900.))),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.page_cue_analysis(ui));
            output.textures_delta.clear();
            let Some(pos) = output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + egui::vec2(4., 5.)),
                _ => None,
            }) else {
                continue;
            };
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            match step {
                0 => events.extend([egui::Event::PointerMoved(pos), button(true)]),
                1 => events.push(button(false)),
                _ => {}
            }
        }
    };
    click(&mut app, "Prohibit overwriting CUEs");
    assert!(app.prefs.settings.intelligent_cue.keep, "asked first");
    click(&mut app, "Cancel");
    assert!(app.prefs.settings.intelligent_cue.keep);
    click(&mut app, "Prohibit overwriting CUEs");
    click(&mut app, "Change");
    assert!(!app.prefs.settings.intelligent_cue.keep);
    click(&mut app, "Prohibit overwriting CUEs");
    assert!(app.prefs.settings.intelligent_cue.keep, "back on without a question");
}

#[test]
fn the_view_pages_draw_and_reset_what_is_drawn() {
    use crate::perform::padfx::{color_of, FXS, PAD_COLORS};
    let mut app = App::test_app();
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 3000.0));
    let shows = |app: &mut App, tab: usize, texts: &[&str]| {
        (app.prefs_cat, app.prefs_tab) = (0, tab);
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
        out.textures_delta.clear();
        for text in texts {
            assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains(text))), "{text}");
        }
    };
    shows(&mut app, 0, &["Half Waveform", "Count to the next MEMORY CUE (Beats)", "Click on the waveform for PLAY and CUE", "Traffic Light"]);
    shows(&mut app, 1, &["Always show types of phrases"]);
    shows(&mut app, 2, &["COLORFUL", "PAD FX color", "RELEASE FX", "SPIRAL DOWN"]);

    let echo = FXS.iter().find(|f| f.id == "ECHO").unwrap();
    let s = &mut app.prefs.settings;
    s.padfx_colors.insert("ECHO".into(), 16);
    assert_eq!(color_of(echo, &s.padfx_colors), PAD_COLORS[15]);
    s.padfx_colors.insert("ECHO".into(), 99);
    assert_eq!(color_of(echo, &s.padfx_colors), echo.color, "out of the palette");
    (s.half_wave, s.phrase_names, s.traffic_range, s.hot_cue_color) = (true, false, 1, crate::waveform::HotCueColor::Cold1);
    app.prefs.click_wave_cue = true;
    app.sync_look();
    assert_eq!(crate::waveform::hot_cue_color(1), crate::waveform::HotCueColor::Cold1.color(1));
    for tab in 0..3 {
        (app.prefs_cat, app.prefs_tab) = (0, tab);
        app.reset_page();
    }
    let s = &app.prefs.settings;
    assert!(!s.half_wave && s.phrase_names && s.traffic_range == 4 && s.hot_cue_color == Default::default() && s.padfx_colors.is_empty());
    assert!(!app.prefs.click_wave_cue);
}

#[test]
fn colour_name_fields_have_room_for_the_names() {
    let mut app = App::test_app();
    (app.prefs_cat, app.prefs_tab) = (6, 1);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 3000.0));
    let ctx = egui::Context::default();
    let mut out = Default::default();
    for _ in 0..3 {
        out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
        out.textures_delta.clear();
    }
    let fields: Vec<f32> = out.shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Rect(r) if r.fill == Color32::BLACK && (15.0..30.0).contains(&r.rect.height()) => Some(r.rect.width()),
        _ => None,
    }).collect();
    assert_eq!(fields.len(), 8, "{fields:?}");
    assert!(fields.iter().all(|w| *w >= 175.0), "{fields:?}");
}

#[test]
fn no_text_runs_past_the_edge_of_a_page() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    // The window's 800 points less the list of pages.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(634.0, 6000.0));
    let mut cut = vec![];
    for mode in [crate::perform::Mode::Export, crate::perform::Mode::Performance] {
        app.prefs.mode = mode;
        for (cat, tab) in (0..8).flat_map(|c| (0..tabs_of(c).len().max(1)).map(move |t| (c, t))) {
            (app.prefs_cat, app.prefs_tab) = (cat, tab);
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            for last in [false, false, true] {
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
                out.textures_delta.clear();
                for s in out.shapes.iter().filter(|_| last) {
                    if let egui::Shape::Text(t) = &s.shape {
                        let right = t.pos.x + t.galley.rect.right();
                        if right > screen.right().min(s.clip_rect.right()) + 0.5 {
                            cut.push(format!("{cat}/{tab} {right:.0}: {}", t.galley.text()));
                        }
                    }
                }
            }
        }
    }
    cut.sort();
    cut.dedup();
    assert!(cut.is_empty(), "{cut:#?}");
}

#[test]
fn each_advanced_page_resets_its_own_settings() {
    let mut app = App::test_app();
    (app.prefs.settings.grouping_label, app.prefs.settings.loop_wav_rate) = (true, 44_100);
    let left = |app: &App| (app.prefs.settings.grouping_label, app.prefs.settings.loop_wav_rate);
    for (tab, want) in [(1, (true, 44_100)), (3, (true, 48_000)), (0, (false, 48_000))] {
        (app.prefs_cat, app.prefs_tab) = (6, tab);
        app.reset_page();
        assert_eq!(left(&app), want, "page {tab}");
    }
}

#[test]
fn the_browse_page_sets_the_playback_time() {
    let mut app = App::test_app();
    assert_eq!(app.prefs.settings.played_time, 60, "rekordbox's");
    app.prefs.settings.played_time = 7;
    app.prefs.settings.library_protection = true;
    app.prefs.settings.dblclick_edit = true;
    app.prefs.settings.hold_menu = false;
    (app.prefs_cat, app.prefs_tab) = (6, 1);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 3000.0));
    let mut out = egui::Context::default().run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
    out.textures_delta.clear();
    for text in ["Playback time setting", "7", " seconds"] {
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text)), "{text}");
    }
    app.prefs_tab = 0;
    app.reset_page();
    assert_eq!(app.prefs.settings.played_time, 7, "another page's reset");
    app.prefs_tab = 1;
    app.reset_page();
    assert_eq!(app.prefs.settings.played_time, 60);
    assert!(!app.prefs.settings.library_protection && !app.prefs.settings.dblclick_edit && app.prefs.settings.hold_menu);
}
