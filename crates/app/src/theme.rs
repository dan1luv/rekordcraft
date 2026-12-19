//! Dark theme in the spirit of DJ software: near-black panels, blue accent.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke};

/// rekordbox blue: selected tabs, Q, the selected list row's text accents.
/// Tracks played this session, when highlighted (Preferences › View).
pub const PLAYED: Color32 = Color32::from_rgb(0x6c, 0xb4, 0xf0);
pub const ACCENT: Color32 = Color32::from_rgb(0x14, 0x73, 0xe9);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0x1a, 0x5c, 0xc0);
pub const DIM: Color32 = Color32::from_rgb(0x8c, 0x8c, 0x8c);
/// Text on black.
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe8, 0xe8);
/// Deck and waveform background.
pub const DECK: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
/// Selected list row.
pub const ROW_SELECTED: Color32 = Color32::from_rgb(0x29, 0x4c, 0x6a);
/// Harmonic key match in the list.
pub const KEY_MATCH: Color32 = Color32::from_rgb(0x74, 0xfa, 0x4b);
/// Orange of CUE.
pub const CUE: Color32 = Color32::from_rgb(0xf5, 0xa6, 0x23);
/// Green of PLAY.
pub const PLAY: Color32 = Color32::from_rgb(0x3c, 0xb8, 0x4a);
/// Column headers of the track list.
pub const HEADER: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
pub const HEADER_TEXT: Color32 = Color32::from_rgb(0xe0, 0xe0, 0xe0);
/// Panels: tree, list header, palette, the deck's lower row.
pub const BG: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
/// Even rows of the track list (odd rows are [`ROW_ODD`]).
pub const ROW_EVEN: Color32 = Color32::from_rgb(0x0f, 0x0f, 0x0f);
pub const ROW_ODD: Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
const PANEL: Color32 = Color32::from_rgb(0x16, 0x16, 0x16);
const BAR: Color32 = Color32::from_rgb(0x0f, 0x0f, 0x0f);

/// rekordbox draws its interface in the system sans (Arial on macOS and Windows). Use Arial when
/// the system has it, with egui's own fonts behind it for symbols and emoji.
fn fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let load = |p: &str| std::fs::read(p).ok();
    let (regular, bold) = crate::platform::font_files();
    let (regular, bold) = (load(regular), load(bold));
    if let Some(r) = regular {
        defs.font_data.insert("sys".into(), std::sync::Arc::new(egui::FontData::from_owned(r)));
        {
            let fam = egui::FontFamily::Proportional;
            defs.families.entry(fam).or_default().insert(0, "sys".into());
        }
    }
    let mut bold_family = Vec::new();
    if let Some(b) = bold {
        defs.font_data.insert("sys-bold".into(), std::sync::Arc::new(egui::FontData::from_owned(b)));
        bold_family.push("sys-bold".to_string());
    }
    for (i, path) in crate::platform::symbol_fonts().iter().enumerate() {
        if let Some(data) = load(path) {
            let name = format!("sys-symbols-{i}");
            defs.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(data)));
            for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                defs.families.entry(fam).or_default().push(name.clone());
            }
        }
    }
    bold_family.extend(defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
    defs.families.insert(egui::FontFamily::Name("bold".into()), bold_family);
    ctx.set_fonts(defs);
}

/// Bold text in the system sans (track title, EXPORT, the clock).
pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

pub fn apply(ctx: &egui::Context) {
    fonts(ctx);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = Color32::from_rgb(0x08, 0x08, 0x08);
    v.faint_bg_color = ROW_ODD;
    v.table.stripe_fill = Some(ROW_ODD);
    v.table.selected_row_fill = Some(ROW_SELECTED);
    v.table.hovered_row_fill = Some(Color32::from_rgb(0x2a, 0x2a, 0x2a));
    v.table.resize_stroke = Some(Stroke::new(1.0, Color32::from_rgb(0x2c, 0x2c, 0x2c)));
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ROW_SELECTED;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = ACCENT;
    v.text_edit_bg_color = Some(Color32::from_rgb(0x0c, 0x0c, 0x0c));
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x2a, 0x2a, 0x2a));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x26, 0x26, 0x26);
    v.widgets.inactive.bg_fill = Color32::from_rgb(0x26, 0x26, 0x26);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(2);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x34, 0x34, 0x34);
    v.widgets.hovered.corner_radius = CornerRadius::same(2);
    v.widgets.active.weak_bg_fill = ACCENT_DARK;
    v.widgets.active.corner_radius = CornerRadius::same(2);
    v.widgets.open.corner_radius = CornerRadius::same(2);
    // Use one set of drawing primitives for the widgets and custom-painted controls.
    ctx.add_plugin(Appearance);
    ctx.set_visuals_of(egui::Theme::Dark, v.clone());
    ctx.set_visuals_of(egui::Theme::Light, v);
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|s| {
        // Table cells and tree rows are drag sources; selectable text would swallow the drag.
        s.interaction.selectable_labels = false;
        s.spacing.button_padding = egui::vec2(6.0, 2.0);
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
    });
}

pub fn bar_frame() -> egui::Frame {
    egui::Frame::new().fill(BAR).inner_margin(Margin::symmetric(8, 2))
}

pub fn side_frame() -> egui::Frame {
    egui::Frame::new().fill(BG).inner_margin(Margin::ZERO)
}

pub fn deck_frame() -> egui::Frame {
    egui::Frame::new().fill(PANEL).inner_margin(Margin::ZERO)
}

pub fn central_frame() -> egui::Frame {
    egui::Frame::new().fill(BG).inner_margin(Margin { left: 0, right: 0, top: 4, bottom: 0 }).corner_radius(CornerRadius::ZERO)
}

/// The black strip at the bottom: logo and list totals.
pub fn status_frame() -> egui::Frame {
    egui::Frame::new().fill(Color32::BLACK).inner_margin(Margin::symmetric(8, 2))
}

/// Track colour labels in player order (Pink … Purple).
pub fn track_color(i: u8) -> Color32 {
    match i {
        1 => Color32::from_rgb(0xf8, 0x70, 0xc0),
        2 => Color32::from_rgb(0xf0, 0x40, 0x40),
        3 => Color32::from_rgb(0xf8, 0x90, 0x30),
        4 => Color32::from_rgb(0xf0, 0xd8, 0x30),
        5 => Color32::from_rgb(0x50, 0xd0, 0x50),
        6 => Color32::from_rgb(0x40, 0xd0, 0xe0),
        7 => Color32::from_rgb(0x40, 0x70, 0xf0),
        8 => Color32::from_rgb(0xa0, 0x60, 0xf0),
        _ => Color32::TRANSPARENT,
    }
}

/// What a round overlay button on an artwork shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ArtIcon {
    Play,
    /// Skip ahead (two triangles).
    Skip,
    Eject,
}

/// A round button over an artwork: a dark translucent disc, a white ring and the symbol.
pub fn art_icon(p: &egui::Painter, c: egui::Pos2, r: f32, icon: ArtIcon, hot: bool) {
    p.circle_filled(c, r, Color32::from_black_alpha(if hot { 150 } else { 90 }));
    let w = Color32::WHITE;
    p.circle_stroke(c, r * 0.72, Stroke::new((r * 0.12).max(1.0), w));
    let s = r * 0.32;
    let tri = |x0: f32, x1: f32| egui::Shape::convex_polygon(vec![egui::pos2(c.x + x0, c.y - s * 0.8), egui::pos2(c.x + x1, c.y), egui::pos2(c.x + x0, c.y + s * 0.8)], w, Stroke::NONE);
    match icon {
        ArtIcon::Play => {
            p.add(tri(-s * 0.55, s * 0.85));
        }
        ArtIcon::Skip => {
            p.add(tri(-s * 0.9, s * 0.05));
            p.add(tri(s * 0.05, s * 1.0));
        }
        ArtIcon::Eject => {
            p.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x - s, c.y + s * 0.15), egui::pos2(c.x, c.y - s * 0.85), egui::pos2(c.x + s, c.y + s * 0.15)], w, Stroke::NONE));
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(c.x - s, c.y + s * 0.4), egui::pos2(c.x + s, c.y + s * 0.75)), 0.0, w);
        }
    }
}

/// A menu item as rekordbox draws one: a ✓ in a margin at the left when on, the text turning
/// blue under the pointer (no highlight behind it), grey when it can't be chosen. Returns
/// whether it was clicked; the caller closes the menu.
pub fn menu_tick(ui: &mut egui::Ui, on: bool, enabled: bool, label: &str) -> bool {
    let font = egui::FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), TEXT);
    let h = ui.spacing().interact_size.y.max(18.0);
    // As wide as the label, or the items above it: not the space the popup could take
    // (a submenu that opens to the left would stretch across the window).
    let w = (galley.size().x + 30.0).max(ui.min_rect().width());
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let color = if !enabled {
        Color32::from_gray(0x66)
    } else if resp.hovered() {
        ACCENT
    } else {
        TEXT
    };
    let p = ui.painter();
    if on {
        p.text(egui::pos2(r.left() + 4.0, r.center().y), egui::Align2::LEFT_CENTER, "✓", font.clone(), color);
    }
    p.text(egui::pos2(r.left() + 20.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, color);
    enabled && resp.clicked()
}

/// Menus as rekordbox draws them: the item under the pointer turns its text blue, with no
/// highlight behind it.
pub fn rb_menu_style(ui: &mut egui::Ui) {
    let w = &mut ui.visuals_mut().widgets;
    for s in [&mut w.hovered, &mut w.active] {
        s.weak_bg_fill = Color32::TRANSPARENT;
        s.bg_fill = Color32::TRANSPARENT;
        s.bg_stroke = egui::Stroke::NONE;
        s.fg_stroke.color = ACCENT;
    }
}

pub fn set_appearance(ctx: &egui::Context, light: bool) {
    ctx.set_theme(if light { egui::ThemePreference::Light } else { egui::ThemePreference::Dark });
}

// Recolour neutral UI paint only. Keep artwork textures and cue colours intact.
struct Appearance;
impl egui::plugin::Plugin for Appearance {
    fn debug_name(&self) -> &'static str { "Appearance" }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        if ctx.theme() != egui::Theme::Light {
            return;
        }
        for clipped in &mut output.shapes {
            if matches!(&clipped.shape, egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default()) {
                continue;
            }
            egui::epaint::shape_transform::adjust_colors(&mut clipped.shape, light_color);
        }
    }
}

fn light_color(c: &mut Color32) {
    if *c == ROW_SELECTED {
        *c = Color32::from_rgb(0xab, 0xd5, 0xf6);
    } else if c.a() == 255 && c.r() == c.g() && c.g() == c.b() {
        *c = Color32::from_gray(255 - c.r());
    }
}

#[test]
fn appearance_changes_neutral_paint_only() {
    for mut c in [ACCENT, CUE, PLAY, Color32::TRANSPARENT, Color32::PLACEHOLDER] {
        let original = c;
        light_color(&mut c);
        assert_eq!(c, original);
    }
    let mut bg = BG;
    light_color(&mut bg);
    assert_eq!(bg, Color32::from_gray(225));
}
