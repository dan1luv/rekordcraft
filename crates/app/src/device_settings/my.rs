use eframe::egui;
use rekordcraft_core::device_settings::{
    fields::{Field, FIELDS},
    DeviceSettings,
};

pub(super) fn show(ui: &mut egui::Ui, s: &mut DeviceSettings) {
    egui::ScrollArea::vertical()
        .id_salt("my-settings")
        .show(ui, |ui| {
            ui.add_space(12.0);
            egui::CollapsingHeader::new("Проигрыватель")
                .default_open(true)
                .show(ui, |ui| {
                    group(ui, s, "Player", "DJ SETTING");
                    group(ui, s, "Player", "DISPLAY(LCD)");
                    group(ui, s, "Player", "DISPLAY(INDICATOR)");
                });
            egui::CollapsingHeader::new("Микшер")
                .default_open(true)
                .show(ui, |ui| {
                    group(ui, s, "Mixer", "DJ SETTING");
                    group(ui, s, "Mixer", "BRIGHTNESS");
                });
        });
}

fn group(ui: &mut egui::Ui, s: &mut DeviceSettings, section: &str, name: &str) {
    let group = format!("{section} / {name}");
    egui::CollapsingHeader::new(name)
        .id_salt(&group)
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new(&group)
                .min_col_width(220.0)
                .spacing([12.0, 3.0])
                .show(ui, |ui| {
                    for field in FIELDS.iter().filter(|f| f.group == group) {
                        let label = match field.label {
                            "HEADPHONES / PRE EQ (A)" => {
                                heading_row(ui, "HEADPHONES");
                                "     PRE EQ (A)"
                            }
                            "HEADPHONES / MONO SPLIT (A)" => "     MONO SPLIT (A)",
                            "TALKOVER / MODE" => {
                                heading_row(ui, "TALKOVER");
                                "     MODE"
                            }
                            "TALKOVER / LEVEL" => "     LEVEL",
                            "MIDI / CH" => {
                                heading_row(ui, "MIDI");
                                "     CH"
                            }
                            "MIDI / BUTTON TYPE" => "     BUTTON TYPE",
                            other => other,
                        };
                        field_row(ui, s, field, label);
                        match field.label {
                            "HOT CUE COLOR" => {
                                unsupported(ui, "GATE CUE", "OFF");
                                unsupported(
                                    ui,
                                    "OVERWRITE CURRENT CUE\n   WITH HOT CUE (SMART CUE)",
                                    "OFF",
                                );
                            }
                            "HEADPHONES / MONO SPLIT (A)" => {
                                unsupported(ui, "     MONO SPLIT (B)", "NONE")
                            }
                            "MIC LOW CUT" => {
                                heading_row(ui, "MIC ECHO BEATS");
                                unsupported(ui, "     BEAT", "1");
                            }
                            _ => {}
                        }
                    }
                });
        });
}

fn row_label(ui: &mut egui::Ui, label: &str) {
    if label.starts_with(' ') {
        ui.label(label);
    } else {
        ui.label(format!("• {label}"));
    }
}

fn heading_row(ui: &mut egui::Ui, label: &str) {
    row_label(ui, label);
    ui.label("");
    ui.end_row();
}

fn unsupported(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.add_enabled_ui(false, |ui| row_label(ui, label))
        .response
        .on_disabled_hover_text("This setting has no documented device file mapping");
    ui.add_enabled(false, egui::Label::new(value))
        .on_disabled_hover_text("This setting has no documented device file mapping");
    ui.end_row();
}

fn field_row(ui: &mut egui::Ui, s: &mut DeviceSettings, field: &Field, label: &str) {
    row_label(ui, label);
    let value = s.value(field.file, field.offset);
    let selected = field
        .options
        .iter()
        .find(|(_, v)| *v == value)
        .map(|(name, _)| *name);
    let unknown = format!("Unknown ({value:#04x})");
    ui.horizontal(|ui| {
        if field.label.ends_with("CURVE") || field.label == "CH FADER CURVE (LONG FADER)" {
            if let Some(name) = selected {
                curve_icon(ui, field.label, name);
            }
        }
        egui::ComboBox::from_id_salt((field.file, field.offset))
            .selected_text(selected.unwrap_or(&unknown))
            .width(140.0)
            .show_ui(ui, |ui| {
                for &(name, option) in field.options {
                    if ui.selectable_label(value == option, name).clicked() {
                        s.set(field.file, field.offset, option);
                    }
                }
            });
    });
    ui.end_row();
}

fn curve_icon(ui: &mut egui::Ui, label: &str, name: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(23.0, 14.0), egui::Sense::hover());
    let stroke = egui::Stroke::new(1.5, ui.visuals().text_color());
    let point = |x: f32, y: f32| {
        egui::pos2(
            rect.left() + x * rect.width(),
            rect.bottom() - y * rect.height(),
        )
    };
    let left = |t: f32| match name {
        "Steep Top" | "Exponential" | "Fast Cut" => t.powi(4),
        "Steep Bottom" => 1.0 - (1.0 - t).powi(4),
        "Smooth" => t * t * (3.0 - 2.0 * t),
        "Constant Power" => (t * std::f32::consts::FRAC_PI_2).sin(),
        _ => t,
    };
    let cross = label == "CROSSFADER CURVE";
    let level = |t: f32| match name {
        "Fast Cut" => (t * 10.0).min(1.0),
        "Slow Cut" => t,
        _ => left(t),
    };
    let points: Vec<_> = (0..=24)
        .map(|x| {
            let t = x as f32 / 24.0;
            point(t, if cross { level(t) } else { left(t) })
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, stroke));
    if cross {
        let points: Vec<_> = (0..=24)
            .map(|x| {
                let t = x as f32 / 24.0;
                point(t, level(1.0 - t))
            })
            .collect();
        ui.painter().add(egui::Shape::line(points, stroke));
    }
}
