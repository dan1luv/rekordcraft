//! The Preferences window, laid out as rekordbox's: a category list on the left (with a
//! search field), tabs along the top, and each group of settings in its own card. Settings
//! rekordcraft does not have are shown locked.

use eframe::egui::{self, Color32, RichText, Sense};

use crate::{audio, sidebar::Section, App};

const CATS: [&str; 8] = ["View", "Audio", "Analysis", "DJ System", "Keyboard", "Advanced", "PLAN", "CLOUD"];

fn tabs_of(cat: usize) -> &'static [&'static str] {
    match cat {
        0 => &["Display Type", "Layout", "Color"],
        1 => &["Configuration", "Input/Output"],
        2 => &["Track Analysis", "CUE Analysis"],
        3 => &["General", "Category", "Sort", "Column", "My Settings", "Device", "Other"],
        4 | 6 | 7 => &[],
        _ => &["Database", "Browse", "Recordings", "Other"],
    }
}

const BLUE: Color32 = Color32::from_rgb(0x2f, 0x6f, 0xe0);
const CARD: Color32 = Color32::from_gray(0x24);
const LOCKED: &str = "Not available in rekordcraft";

/// A group of settings: a lighter card with a bold title.
fn card(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(CARD).inner_margin(egui::Margin { left: 22, right: 18, top: 14, bottom: 16 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).size(17.0).strong().color(Color32::WHITE));
        ui.add_space(8.0);
        body(ui);
    });
    ui.add_space(4.0);
}

fn sub(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(14.5).strong().color(Color32::WHITE));
    ui.add_space(4.0);
}

/// rekordbox's switch: a blue pill when on, grey when off, with its label beside it.
fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        let (r, resp) = ui.allocate_exact_size(egui::vec2(30.0, 15.0), Sense::click());
        let t = ui.ctx().animate_bool(resp.id, *on);
        ui.painter().rect_filled(r, 7.5, if *on { BLUE } else { Color32::from_gray(0x80) });
        let x = egui::lerp(r.left() + 7.5..=r.right() - 7.5, t);
        ui.painter().circle_filled(egui::pos2(x, r.center().y), 5.8, Color32::WHITE);
        ui.add_space(6.0);
        let text = ui.add(egui::Label::new(RichText::new(label).size(13.0).color(Color32::WHITE)).sense(Sense::click()));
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
        let text = ui.add(egui::Label::new(RichText::new(label).size(13.0).color(Color32::WHITE)).sense(Sense::click()));
        if (resp.clicked() || text.clicked()) && !on {
            *value = mine;
            changed = true;
        }
    });
    changed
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
        let text = ui.add(egui::Label::new(RichText::new(label).size(13.0).color(Color32::WHITE)).sense(Sense::click()));
        if resp.clicked() || text.clicked() {
            *on = !*on;
            changed = true;
        }
    });
    changed
}

/// A setting rekordcraft does not have: dimmed, with a lock.
fn locked(ui: &mut egui::Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
        let c = Color32::from_gray(0x70);
        ui.painter().rect_filled(egui::Rect::from_center_size(r.center() + egui::vec2(0.0, 2.0), egui::vec2(9.0, 7.0)), 1.0, c);
        ui.painter().circle_stroke(r.center() + egui::vec2(0.0, -2.0), 3.0, egui::Stroke::new(1.4, c));
        ui.label(RichText::new(label).size(13.0).color(Color32::from_gray(0x80))).on_hover_text(LOCKED);
    });
}

/// A dark drop-down, full width of the card.
fn dropdown(ui: &mut egui::Ui, id: &str, selected: &str, add: impl FnOnce(&mut egui::Ui)) {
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
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ctx, |ui| {
                let h = ui.available_height();
                self.prefs_body(ui, h);
            });
            if ctx.input(|i| i.viewport().close_requested()) {
                open = false;
            }
        });
        if !open {
            self.prefs_open = false;
        }
        if serde_json::to_string(&self.prefs).unwrap_or_default() != before {
            self.prefs.settings.apply(&self.ctx);
            self.save_prefs();
        }
    }

    /// The window's content: categories on the left, the chosen page on the right.
    fn prefs_body(&mut self, ui: &mut egui::Ui, h: f32) {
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
            egui::ScrollArea::vertical().id_salt("prefs-page").max_height(body_h).auto_shrink([false, false]).show(&mut r, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                self.prefs_page(ui);
            });
            r.add_space(6.0);
            if r.add(egui::Button::new(RichText::new("Reset to default settings").size(13.0)).fill(Color32::from_gray(0x2a)).min_size(egui::vec2(250.0, 30.0))).clicked() {
                self.reset_page();
            }
        });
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
            (1, 0) => self.page_audio(ui),
            (1, _) => {
                card(ui, "Input channels", |ui| locked(ui, "Setup utility, input record"));
                card(ui, "Output channels", |ui| {
                    ui.label(RichText::new("      L  Output 1      R  Output 2").color(Color32::from_gray(0xc0)));
                    locked(ui, "Routing to other outputs");
                });
            }
            (2, 0) => self.page_analysis(ui),
            (2, _) => {
                card(ui, "Intelligent Cue Creation", |ui| {
                    locked(ui, "Set CUE during analysis (Auto / Manual)");
                    locked(ui, "CUE Type: HOT CUE / MEMORY CUE, upper limit");
                    locked(ui, "CUE Setting: set to 1.1Bars, repeat per bars, prohibit overwriting, add a comment");
                });
            }
            (3, t) => self.page_dj_system(ui, t),
            (4, _) => self.page_keyboard(ui),
            // rekordbox's subscription and cloud pages: nothing of the kind in rekordcraft.
            (6, _) => card(ui, "Plan", |ui| {
                locked(ui, "Subscription plan and the features it unlocks");
                locked(ui, "Sign in with an AlphaTheta account");
            }),
            (7, _) => card(ui, "Cloud", |ui| {
                locked(ui, "Cloud Library Sync");
                locked(ui, "Cloud Export and CloudDirectPlay");
                locked(ui, "Cloud Analysis");
            }),
            (_, t) => self.page_advanced(ui, t),
        }
    }

    fn page_display(&mut self, ui: &mut egui::Ui) {
        card(ui, "Language", |ui| dropdown(ui, "lang", "English", |ui| {
            let _ = ui.selectable_label(true, "English");
        }));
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
                section(&mut c[0], Section::Histories, "Histories");
                section(&mut c[1], Section::RekordboxXml, "rekordbox xml");
                section(&mut c[1], Section::AppleMusic, "Apple Music");
                section(&mut c[1], Section::Streaming, "Streaming services");
                section(&mut c[1], Section::Recordings, "Recordings");
            });
            check(ui, &mut s.hot_cue_bank_lists, "Hot Cue Bank Lists (Devices)");
            ui.separator();
            sub(ui, "Browser panel");
            locked(ui, "CUE Analysis Playlist");
            check(ui, &mut self.prefs.show_palette, "Playlist Palette");
            locked(ui, "Show cue markers in the Preview column");
            check(ui, &mut s.playlist_search, "Playlist search filter");
            check(ui, &mut s.all_tracks_in_playlists, "Display All Tracks in the Playlists");
            check(ui, &mut s.tree_counts, "Display the number of tracks in a playlist on the Tree View");
            ui.separator();
            sub(ui, "Phrases");
            check(ui, &mut s.phrase_enlarged, "Phrase on the enlarged waveform");
            check(ui, &mut s.phrase_overview, "Phrase on the full waveform");
            sub(ui, "Vocal");
            locked(ui, "Vocal on the enlarged / full waveform");
        });
    }

    fn page_color(&mut self, ui: &mut egui::Ui) {
        card(ui, "Appearance", |ui| {
            let mut dark = true;
            radio(ui, &mut dark, true, "Dark");
            locked(ui, "Light");
        });
        card(ui, "Waveform color", |ui| {
            let mut c = self.prefs.wave_color();
            for v in crate::waveform::WaveColor::ALL {
                radio(ui, &mut c, v, v.label());
            }
            if c != self.prefs.wave_color() {
                self.prefs.set_wave_color(c);
            }
        });
        card(ui, "HOT CUE color", |ui| locked(ui, "CDJ colors (rekordcraft uses its own hot cue colors)"));
    }

    fn page_audio(&mut self, ui: &mut egui::Ui) {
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
        });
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
    }

    fn page_analysis(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.prefs.settings;
        card(ui, "Track Analysis", |ui| {
            locked(ui, "Use high precision BeatGrid analysis");
            ui.separator();
            sub(ui, "Track Analysis Mode");
            locked(ui, "Analysis Mode: Normal / Dynamic");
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
            let mut always = true;
            check(ui, &mut always, "BPM / Grid");
            check(ui, &mut s.analyze_key, "Key");
            check(ui, &mut s.analyze_phrase, "Phrase");
            locked(ui, "Vocal");
            ui.separator();
            sub(ui, "Auto Analysis");
            toggle(ui, &mut s.auto_analyze, "Analyze tracks when they are added");
            ui.separator();
            locked(ui, "Cloud Analysis");
            locked(ui, "Radar Analysis");
        });
        card(ui, "Key detection", |ui| locked(ui, "Write value to the ID3 tag"));
    }

    fn page_dj_system(&mut self, ui: &mut egui::Ui, tab: usize) {
        match tab {
            0 => {
                card(ui, "Display username on-screen", |ui| locked(ui, "Display the account nickname on CDJ/XDJ"));
                card(ui, "Background color", |ui| locked(ui, "Color of the device displayed on CDJ/XDJ"));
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
            }
            1 => card(ui, "Category", |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    ui.label(RichText::new("Active on the players: ARTIST, ALBUM, KEY, PLAYLIST, HISTORY, DATE ADDED").size(12.5).color(Color32::from_gray(0xc0)));
                });
                locked(ui, "Choose and order the categories");
            }),
            2 => card(ui, "Sort", |ui| locked(ui, "Choose and order the sort options")),
            3 => card(ui, "Column", |ui| locked(ui, "Information shown next to the track title on CDJ/XDJ")),
            4 => card(ui, "My Settings", |ui| {
                locked(ui, "Player: DJ SETTING, DISPLAY (LCD), DISPLAY (INDICATOR)");
                locked(ui, "Mixer: DJ SETTING, BRIGHTNESS");
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    ui.label(RichText::new("The drive keeps the settings files rekordbox put there.").size(11.5).color(Color32::from_gray(0x90)));
                });
            }),
            5 => {
                let s = &mut self.prefs.settings;
                card(ui, "Delete tracks", |ui| {
                    toggle(ui, &mut s.remove_playlist_tracks, "Delete a playlist's tracks from the device when deleting the playlist");
                });
                card(ui, "History", |ui| {
                    toggle(ui, &mut s.auto_import_history, "Import the play history automatically");
                    locked(ui, "Delete from the device after importing the play history");
                });
            }
            _ => {
                card(ui, "HOT CUE AUTO LOAD", |ui| locked(ui, "Turn on hot cue auto load on CDJ/XDJ when importing"));
                card(ui, "LINK MONITOR", |ui| locked(ui, "Use the function"));
            }
        }
    }

    fn page_keyboard(&mut self, ui: &mut egui::Ui) {
        use crate::deck::keys::{APP_KEYS, DECK1_KEYS, DECK_KEYS};
        let player: Vec<(String, String)> = DECK_KEYS.iter().map(|(_, n, c, _)| (n.to_string(), format!("{}   ⇧{}", c.label(), c.label()))).collect();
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
        let groups = [("Player 1   (with ⇧: Player 2)", player), ("Player 1", player1), ("Application", app), ("Browse", browse)];
        ui.label(RichText::new("Export (Preset): the same keys as rekordbox. Keys work by their place on the keyboard, in any layout.").size(11.5).color(Color32::from_gray(0x90)));
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Frame::new().fill(Color32::from_gray(0x10)).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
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
                card(ui, "iTunes", |ui| locked(ui, "Load method, iTunes Library XML, convert Collections to Labels"));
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
                card(ui, "Auto Relocate Search Folders", |ui| {
                    let s = &mut self.prefs.settings;
                    check(ui, &mut s.relocate_music, "Music");
                    check(ui, &mut s.relocate_movies, "Movies");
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
                card(ui, "My Tag", |ui| locked(ui, "Add My Tag to Comments"));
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
                                ui.add(egui::TextEdit::singleline(name).desired_width(180.0).background_color(Color32::BLACK));
                            });
                            if k % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                });
                card(ui, "Tag List", |ui| {
                    check(ui, &mut s.tag_list_remove_on_load, "Delete a track from Tag List when the track is loaded");
                    check(ui, &mut s.tag_list_clear_on_exit, "Delete all tracks from Tag List when exiting rekordcraft");
                });
                card(ui, "Tags", |ui| {
                    check(ui, &mut s.write_tags, "Write Track Information edits to the audio files' tags");
                });
                card(ui, "Library protection", |ui| locked(ui, "Protect the library from editing"));
            }
            2 => card(ui, "Recordings", |ui| locked(ui, "File location, silence level, start and stop conditions")),
            _ => {
                card(ui, "Computer name", |ui| {
                    let host = std::process::Command::new("scutil").args(["--get", "ComputerName"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        ui.label(RichText::new(host).monospace().color(Color32::WHITE));
                    });
                });
                card(ui, "BEAT/BPM SYNC", |ui| locked(ui, "Sync type: BEAT SYNC / BPM SYNC"));
                card(ui, "HOT CUE", |ui| locked(ui, "Smart Cue, Gate Cue"));
                card(ui, "Save this loop as a WAV file", |ui| locked(ui, "48 kHz / 44.1 kHz"));
            }
        }
    }

    /// "Reset to default settings": the current page's settings go back to their defaults.
    fn reset_page(&mut self) {
        let d = crate::Settings::default();
        let s = &mut self.prefs.settings;
        match (self.prefs_cat, self.prefs_tab) {
            (0, 0) => {
                s.tooltips = d.tooltips;
                s.list_font = d.list_font;
                s.list_bold = d.list_bold;
                s.line_spacing = d.line_spacing;
                s.selected_center = d.selected_center;
                s.highlight_played = d.highlight_played;
                self.prefs.camelot = false;
            }
            (0, 1) => {
                s.phrase_enlarged = d.phrase_enlarged;
                s.phrase_overview = d.phrase_overview;
                s.hidden_sections.clear();
                s.hot_cue_bank_lists = true;
                s.playlist_search = true;
                s.all_tracks_in_playlists = true;
                s.tree_counts = true;
                self.prefs.show_palette = true;
            }
            (0, _) => self.prefs.set_wave_color(crate::waveform::WaveColor::Rgb),
            (1, _) => {
                s.output_device = None;
                s.buffer = 0;
                s.click_sound = 0;
                s.click_level = 1;
            }
            (2, _) => {
                s.bpm_lo = d.bpm_lo;
                s.bpm_hi = d.bpm_hi;
                s.analyze_key = true;
                s.analyze_phrase = true;
                s.auto_analyze = true;
            }
            (3, 0) => {
                s.cdj_wave_color = d.cdj_wave_color;
                s.cdj_wave_left = d.cdj_wave_left;
                s.cdj_divisions_phrase = d.cdj_divisions_phrase;
            }
            (3, _) => {
                s.remove_playlist_tracks = true;
                s.auto_import_history = false;
            }
            (5, _) => {
                s.color_names = d.color_names;
                s.tag_list_remove_on_load = false;
                s.tag_list_clear_on_exit = false;
                s.write_tags = true;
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
        // Keyboard: a key cap.
        4 => {
            p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(12.0, 12.0)), 2.0, st, egui::StrokeKind::Inside);
            p.text(c, egui::Align2::CENTER_CENTER, "A", egui::FontId::proportional(9.0), col);
        }
        // PLAN: a card.
        6 => {
            p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(14.0, 10.0)), 2.0, st, egui::StrokeKind::Inside);
            p.line_segment([c + egui::vec2(-7.0, -1.5), c + egui::vec2(7.0, -1.5)], st);
        }
        // CLOUD: a cloud.
        7 => {
            p.circle_stroke(c + egui::vec2(-3.0, 1.5), 3.0, st);
            p.circle_stroke(c + egui::vec2(1.0, -1.5), 4.0, st);
            p.circle_stroke(c + egui::vec2(4.5, 2.0), 2.5, st);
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
