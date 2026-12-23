use eframe::egui;
use rekordcraft_core::device_settings::{
    fields::{Field, FIELDS, MIC_ECHO_BEATS},
    DeviceSettings,
};

pub(super) fn show(ui: &mut egui::Ui, s: &mut DeviceSettings) {
    egui::ScrollArea::vertical()
        .id_salt("my-settings")
        .show(ui, |ui| tree(ui, s));
}

pub(super) fn hot_cue_auto_load(ui: &mut egui::Ui, s: &mut DeviceSettings) {
    if let Some(field) = FIELDS.iter().find(|f| f.label == "HOT CUE AUTO LOAD") {
        field_row(ui, s, field, field.label);
    }
}

pub(super) fn tree(ui: &mut egui::Ui, s: &mut DeviceSettings) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(20.0);
    section(ui, "player", "Проигрыватель", 44.0, |ui| {
        group(ui, s, "Player", "DJ SETTING");
        group(ui, s, "Player", "DISPLAY(LCD)");
        group(ui, s, "Player", "DISPLAY(INDICATOR)");
    });
    ui.add_space(2.0);
    section(ui, "mixer", "микшера", 44.0, |ui| {
        group(ui, s, "Mixer", "DJ SETTING");
        group(ui, s, "Mixer", "BRIGHTNESS");
    });
}

fn group(ui: &mut egui::Ui, s: &mut DeviceSettings, category: &str, name: &str) {
    let group = format!("{category} / {name}");
    ui.add_space(2.0);
    section(ui, &group, name, 64.0, |ui| {
        ui.add_space(4.0);
        for field in FIELDS.iter().filter(|f| f.group == group) {
            let label = match field.label {
                "HEADPHONES / PRE EQ (A)" => {
                    heading_row(ui, "HEADPHONES");
                    "     PRE EQ (A)"
                }
                "HEADPHONES / MONO SPLIT (A)" => "     MONO SPLIT (A)",
                "HEADPHONES / MONO SPLIT (B)" => "     MONO SPLIT (B)",
                "OVERWRITE CURRENT CUE WITH HOT CUE (SMART CUE)" => {
                    "OVERWRITE CURRENT CUE\n   WITH HOT CUE (SMART CUE)"
                }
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
                "LCD BRIGHTNESS /LCD BRIGHTNESS (Main Display)" => {
                    "LCD BRIGHTNESS\n/LCD BRIGHTNESS (Main Display)"
                }
                "JOG LCD BRIGHTNESS /LCD BRIGHTNESS (Deck Display)" => {
                    "JOG LCD BRIGHTNESS\n/LCD BRIGHTNESS (Deck Display)"
                }
                other => other,
            };
            field_row(ui, s, field, label);
            if field.label == "MIC LOW CUT" {
                heading_row(ui, "MIC ECHO BEATS");
                echo_row(ui, s);
            }
        }
    });
}

const VALUE_X: f32 = 346.0;
const ROW_HEIGHT: f32 = 23.0;

fn section(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    indent: f32,
    body: impl FnOnce(&mut egui::Ui),
) {
    let id = ui.make_persistent_id(id);
    let mut open = ui.data_mut(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let (row, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
    let control =
        egui::Rect::from_min_size(row.min + egui::vec2(indent, 4.0), egui::vec2(9.0, 9.0));
    let response = ui.interact(
        egui::Rect::from_min_max(control.min, row.right_bottom()),
        id,
        egui::Sense::click(),
    );
    if response.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let painter = ui.painter();
    painter.rect_filled(control, 0.0, egui::Color32::from_gray(95));
    let c = control.center();
    let stroke = egui::Stroke::new(1.0, egui::Color32::BLACK);
    painter.line_segment([c - egui::vec2(2.5, 0.0), c + egui::vec2(2.5, 0.0)], stroke);
    if !open {
        painter.line_segment([c - egui::vec2(0.0, 2.5), c + egui::vec2(0.0, 2.5)], stroke);
    }
    painter.text(
        row.min + egui::vec2(indent + if indent == 44.0 { 25.0 } else { 17.0 }, 2.0),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(13.0),
        egui::Color32::WHITE,
    );
    if open {
        body(ui);
    }
}

fn row_label(ui: &mut egui::Ui, label: &str, color: egui::Color32) -> egui::Rect {
    let height = ROW_HEIGHT + 14.0 * (label.lines().count() - 1) as f32;
    let (row, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let nested = label.starts_with(' ');
    let x = if nested { 125.0 } else { 84.0 };
    if !nested {
        ui.painter()
            .circle_filled(row.min + egui::vec2(77.0, 7.0), 2.2, color);
    }
    ui.painter().text(
        row.min + egui::vec2(x, 0.0),
        egui::Align2::LEFT_TOP,
        label.trim_start(),
        egui::FontId::proportional(13.0),
        color,
    );
    egui::Rect::from_min_size(
        row.min + egui::vec2(VALUE_X, 0.0),
        egui::vec2(180.0, ROW_HEIGHT),
    )
}

fn heading_row(ui: &mut egui::Ui, label: &str) {
    row_label(ui, label, egui::Color32::WHITE);
}

fn echo_row(ui: &mut egui::Ui, s: &mut DeviceSettings) {
    let rect = row_label(ui, "     BEAT", egui::Color32::WHITE);
    let value = s.mic_echo();
    let name = MIC_ECHO_BEATS
        .iter()
        .find(|(_, pair)| *pair == value)
        .map_or("—", |(name, _)| *name);
    ui.painter().text(
        rect.min,
        egui::Align2::LEFT_TOP,
        name,
        crate::theme::bold(13.),
        egui::Color32::WHITE,
    );
    let response = ui
        .interact(
            rect,
            ui.make_persistent_id("mic-echo"),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    egui::Popup::menu(&response).show(|ui| {
        for &(name, pair) in MIC_ECHO_BEATS {
            if crate::theme::menu_tick(ui, value == pair, true, name) {
                s.set_mic_echo(pair);
                ui.close();
            }
        }
    });
}

fn field_row(ui: &mut egui::Ui, s: &mut DeviceSettings, field: &Field, label: &str) {
    let rect = row_label(ui, label, egui::Color32::WHITE);
    let value = s.value(field.file, field.offset);
    let selected = field
        .options
        .iter()
        .find(|(_, v)| *v == value)
        .map(|(name, _)| *name);
    let unknown = format!("Unknown ({value:#04x})");
    let is_curve = field.label.ends_with("CURVE") || field.label == "CH FADER CURVE (LONG FADER)";
    let response = ui
        .interact(
            rect,
            ui.make_persistent_id((field.file, field.offset)),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(name) = selected.filter(|_| is_curve) {
        curve_icon(
            ui,
            egui::Rect::from_min_size(rect.min - egui::vec2(0.0, 3.0), egui::vec2(30.0, 19.0)),
            field.label,
            name,
        );
        response.clone().on_hover_text(name);
    } else {
        ui.painter().text(
            rect.min,
            egui::Align2::LEFT_TOP,
            selected.unwrap_or(&unknown),
            crate::theme::bold(13.0),
            egui::Color32::WHITE,
        );
    }
    egui::Popup::menu(&response).show(|ui| {
        for &(name, option) in field.options {
            if crate::theme::menu_tick(ui, value == option, true, name) {
                s.set(field.file, field.offset, option);
                ui.close();
            }
        }
    });
}

fn curve_icon(ui: &mut egui::Ui, rect: egui::Rect, label: &str, name: &str) {
    let stroke = egui::Stroke::new(2.5, egui::Color32::WHITE);
    let point = |x: f32, y: f32| {
        egui::pos2(
            rect.left() + x * rect.width(),
            rect.bottom() - y * rect.height(),
        )
    };
    if label == "CROSSFADER CURVE" && name == "Fast Cut" {
        ui.painter().add(egui::Shape::line(
            vec![
                point(0.14, 0.),
                point(0.14, 0.8),
                point(0.86, 0.8),
                point(0.86, 0.),
            ],
            stroke,
        ));
        return;
    }
    let left = |t: f32| match name {
        "Steep Top" | "Exponential" => t.powi(4),
        "Steep Bottom" => 1.0 - (1.0 - t).powi(4),
        "Smooth" => t * t * (3.0 - 2.0 * t),
        "Constant Power" => (t * std::f32::consts::FRAC_PI_2).sin(),
        _ => t,
    };
    let cross = label == "CROSSFADER CURVE";
    let level = |t: f32| match name {
        "Slow Cut" => t,
        _ => left(t),
    };
    let points: Vec<_> = (0..=24)
        .map(|x| {
            let t = x as f32 / 24.0;
            point(t, if cross { level(t) } else { left(t) })
        })
        .collect();
    if !cross {
        // A shared mesh avoids hairlines between adjacent antialiased strips.
        let mut mesh = egui::Mesh::default();
        for (i, top) in points.into_iter().enumerate() {
            mesh.colored_vertex(egui::pos2(top.x, rect.bottom()), egui::Color32::WHITE);
            mesh.colored_vertex(top, egui::Color32::WHITE);
            if i > 0 {
                let k = i as u32 * 2;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k + 1, k);
            }
        }
        ui.painter().add(mesh);
        return;
    }
    ui.painter().add(egui::Shape::line(points, stroke));
    let points: Vec<_> = (0..=24)
        .map(|x| {
            let t = x as f32 / 24.0;
            point(t, level(1.0 - t))
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, stroke));
}

#[test]
fn values_share_a_fixed_column() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = DeviceSettings::load(dir.path(), None).unwrap();
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800., 1600.),
            )),
            ..Default::default()
        },
        |ui| {
            for key in [
                "player",
                "mixer",
                "Player / DJ SETTING",
                "Mixer / DJ SETTING",
            ] {
                let id = ui.make_persistent_id(key);
                ui.data_mut(|d| d.insert_temp(id, true));
            }
            tree(ui, &mut settings)
        },
    );
    output.textures_delta.clear();
    let mut positions = Vec::new();
    for shape in output.shapes {
        if let egui::Shape::Text(text) = shape.shape {
            if ["UNLOCK", "MEMORY CUE", "POST EQ", "STEREO"].contains(&text.galley.text()) {
                positions.push(text.pos.x);
            }
        }
    }
    assert!(positions.len() >= 4, "{positions:?}");
    assert!(
        positions.iter().all(|x| (x - VALUE_X).abs() < 0.5),
        "{positions:?}"
    );
}
