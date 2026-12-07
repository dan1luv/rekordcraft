//! Waveform drawing from the analysis data: full-track overview and scrolling detail view.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use rekordcraft_core::analysis::{Analysis, WAVE_FPS};
use rekordcraft_core::anlz::Cue;

const BG: Color32 = Color32::BLACK;
const PLAYHEAD: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf2);
const MEMORY: Color32 = Color32::from_rgb(0xff, 0x3b, 0x30);

/// Phrase colours (this app's own palette, in the spirit of rekordbox's).
pub fn phrase_color(k: rekordcraft_core::phrase::Kind) -> Color32 {
    use rekordcraft_core::phrase::Kind;
    match k {
        Kind::Intro => Color32::from_rgb(0xe0, 0x4a, 0x5a),
        Kind::Up => Color32::from_rgb(0xa8, 0x6c, 0xf0),
        Kind::Down => Color32::from_rgb(0x4a, 0x84, 0xe8),
        Kind::Chorus => Color32::from_rgb(0x5c, 0xd0, 0x6a),
        Kind::Outro => Color32::from_rgb(0x52, 0xb4, 0xd8),
        Kind::Verse(_) => Color32::from_rgb(0xe8, 0xa0, 0x40),
        Kind::Bridge => Color32::from_rgb(0x48, 0xc8, 0xb8),
    }
}

/// Colours of hot cue pads A–H (this app's own palette).
/// Hot cues are green, as rekordbox shows them by default.
pub fn hot_cue_color(_n: u32) -> Color32 {
    Color32::from_rgb(0x2c, 0xd8, 0x2c)
}

pub fn hot_cue_letter(n: u32) -> char {
    (b'A' + (n.clamp(1, 8) - 1) as u8) as char
}

fn color_of(word: u16) -> (Color32, f32) {
    let r = ((word >> 13) & 7) as f32 / 7.0;
    let g = ((word >> 10) & 7) as f32 / 7.0;
    let b = ((word >> 7) & 7) as f32 / 7.0;
    let h = ((word >> 2) & 31) as f32 / 31.0;
    // Low = red/orange, mid = green, high = blue/white, brightened for display.
    let c = Color32::from_rgb(
        (60.0 + 195.0 * r) as u8,
        (40.0 + 180.0 * g.max(r * 0.35)) as u8,
        (70.0 + 185.0 * b.max(g * 0.3)) as u8,
    );
    (c, h)
}

fn draw_cue_flag(p: &egui::Painter, x: f32, rect: Rect, cue: &Cue, top: bool) {
    let (color, label) = if cue.hot_cue > 0 {
        (hot_cue_color(cue.hot_cue), hot_cue_letter(cue.hot_cue).to_string())
    } else {
        (MEMORY, String::new())
    };
    let y = if top { rect.top() } else { rect.bottom() };
    let dir = if top { 1.0 } else { -1.0 };
    if cue.hot_cue > 0 {
        let r = Rect::from_min_size(Pos2::new(x, if top { y } else { y - 12.0 }), Vec2::new(11.0, 12.0));
        p.rect_filled(r, 1.0, color);
        p.text(r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::monospace(9.0), Color32::BLACK);
    } else {
        p.add(egui::Shape::convex_polygon(
            vec![Pos2::new(x - 5.0, y), Pos2::new(x + 5.0, y), Pos2::new(x, y + dir * 7.0)],
            color,
            Stroke::NONE,
        ));
    }
    p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0, color.gamma_multiply(0.7)));
}

/// How waveforms are coloured, as the players offer it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaveColor {
    /// One colour: blue, whiter where the sound is brighter (the classic player look).
    Blue,
    /// Bass red, mids green, highs blue, mixed.
    Rgb,
    /// Low (blue), mid (amber) and high (white) bands overlaid.
    ThreeBand,
}

impl WaveColor {
    pub const ALL: [WaveColor; 3] = [WaveColor::Blue, WaveColor::Rgb, WaveColor::ThreeBand];

    pub fn label(self) -> &'static str {
        match self {
            WaveColor::Blue => "BLUE",
            WaveColor::Rgb => "RGB",
            WaveColor::ThreeBand => "3Band",
        }
    }
}

// Band palettes measured from the players' looks: a moment's colour is the mix of its
// bands' colours, weighted by how strong each band is against its loudest in the track.
const BLUE_PAL: [[f32; 3]; 3] = [[55.0, 105.0, 210.0], [60.0, 208.0, 218.0], [200.0, 225.0, 232.0]];
/// The BLUE overview is quieter than its close-up: bass a deep sea blue, mids a pale grey-blue.
const BLUE_OVERVIEW_PAL: [[f32; 3]; 3] = [[25.0, 115.0, 180.0], [150.0, 185.0, 212.0], [215.0, 230.0, 240.0]];
const RGB_PAL: [[f32; 3]; 3] = [[225.0, 45.0, 25.0], [40.0, 200.0, 60.0], [40.0, 130.0, 235.0]];

/// Colour of a moment in the BLUE or RGB look from its band levels, each against the band's
/// loudest in the track (about 0–1).
fn band_mix(color: WaveColor, rel: [f32; 3]) -> Color32 {
    mix(color, if color == WaveColor::Blue { BLUE_PAL } else { RGB_PAL }, rel)
}

/// [`band_mix`] for the overview.
fn overview_mix(color: WaveColor, rel: [f32; 3]) -> Color32 {
    mix(color, if color == WaveColor::Blue { BLUE_OVERVIEW_PAL } else { RGB_PAL }, rel)
}

fn mix(color: WaveColor, pal: [[f32; 3]; 3], rel: [f32; 3]) -> Color32 {
    let w = rel.map(|v| v.max(0.0) * v.max(0.0));
    let sum = w[0] + w[1] + w[2];
    let share = if sum <= 1e-9 { [0.0, 1.0, 0.0] } else { w.map(|v| v / sum) };
    let mut c = [0f32; 3];
    for k in 0..3 {
        for ch in 0..3 {
            c[ch] += share[k] * pal[k][ch];
        }
    }
    if color != WaveColor::Blue {
        // Mixed bands keep full brightness rather than going muddy.
        let top = c[0].max(c[1]).max(c[2]).max(1.0);
        c = c.map(|v| v * 215.0 / top);
    }
    Color32::from_rgb(c[0].min(255.0) as u8, c[1].min(255.0) as u8, c[2].min(255.0) as u8)
}

/// Band levels of the audio, each against the band's loudest in the track.
fn rel_bands(wd: &crate::wave::WaveData, bands: [f32; 3]) -> [f32; 3] {
    [bands[0] / wd.max_band[0], bands[1] / wd.max_band[1], bands[2] / wd.max_band[2]]
}

/// [`band_mix`] for the audio's band levels.
fn wave_mix(color: WaveColor, wd: &crate::wave::WaveData, bands: [f32; 3]) -> Color32 {
    band_mix(color, rel_bands(wd, bands))
}

/// Band levels for a whiteness (0–1) of the mono waveforms: dull is bass, bright is highs.
fn white_rel(white: f32) -> [f32; 3] {
    let w = white.clamp(0.0, 1.0);
    [1.0 - w, 0.8, w * w * 0.7]
}

/// Width (points) of one column of the close-up waveform.
const COLUMN_PX: f32 = 0.5;

/// The waveform itself, as the players draw it close up: one column per pixel from the
/// lowest to the highest sample under it, joined to its neighbours, so at close zoom the
/// trace of the signal shows (a bass note as a wavy line), not a mirrored outline. Columns
/// sit on a grid fixed in track time, so they keep their shape while the track scrolls.
#[allow(clippy::too_many_arguments)]
fn trace(p: &egui::Painter, rect: Rect, mid: f32, half: f32, wd: &crate::wave::WaveData, start_t: f64, visible_s: f32, color: WaveColor) {
    let px_per_s = f64::from(rect.width() / visible_s);
    let r = f64::from(wd.rate);
    let n = wd.samples.len() / 2;
    let s = &wd.samples;
    let mono = |i: usize| 0.5 * (s[i * 2] + s[i * 2 + 1]);
    // Single samples rarely land on the peaks, so the line is scaled up a little.
    let scale = half * 1.3 / wd.loud_peak;
    let y = |v: f32| mid - (v * scale).clamp(-half, half);
    let x_of = |t: f64| rect.left() + ((t - start_t) * px_per_s) as f32;
    let end_t = start_t + f64::from(visible_s);
    // Colour from at least one envelope frame around the moment, so it changes smoothly.
    let col_at = |t: f64| wave_mix(color, wd, wd.bands(t - 0.006, t + 0.006));
    let spp = r / px_per_s;
    let width = 1.2;
    if spp <= f64::from(COLUMN_PX) {
        // Fewer samples than pixels: a line through the samples.
        let (i0, i1) = (((start_t * r).floor().max(0.0)) as usize, ((end_t * r).ceil() as usize + 1).min(n));
        let mut prev: Option<Pos2> = None;
        let mut c = Color32::WHITE;
        for i in i0..i1 {
            let t = i as f64 / r;
            if i % 64 == 0 || prev.is_none() {
                c = col_at(t);
            }
            let pt = Pos2::new(x_of(t), y(mono(i)));
            if let Some(q) = prev {
                p.line_segment([q, pt], Stroke::new(width, c));
            }
            prev = Some(pt);
        }
        return;
    }
    // Otherwise the line runs through one sample per column, taken on a grid fixed in track
    // time: loud parts read as uneven spikes around a dense core, a lone bass note as a clean
    // curve, and nothing shimmers while the track scrolls.
    let span = f64::from(COLUMN_PX) / px_per_s;
    let (k0, k1) = ((start_t / span).floor() as i64 - 1, (end_t / span).ceil() as i64 + 1);
    let mut prev: Option<Pos2> = None;
    for k in k0..=k1 {
        let t = k as f64 * span;
        let i = (t * r).round();
        if i < 0.0 || i as usize >= n {
            prev = None;
            continue;
        }
        let pt = Pos2::new(x_of(t), y(mono(i as usize)));
        if let Some(q) = prev {
            p.line_segment([q, pt], Stroke::new(width, col_at(t)));
        }
        prev = Some(pt);
    }
}

/// Height (0–1) and whiteness (0–1) of a byte of the mono waveforms (`height(5) | white(3) << 5`).
fn mono(byte: u8) -> (f32, f32) {
    (f32::from(byte & 31) / 31.0, f32::from(byte >> 5) / 7.0)
}

/// 3-band colours, in the spirit of the players: low blue, mid amber, high white.
const LOW: Color32 = Color32::from_rgb(0x1f, 0x6f, 0xff);
const MID: Color32 = Color32::from_rgb(0xf0, 0xa8, 0x3c);
const HIGH: Color32 = Color32::from_rgb(0xf4, 0xf4, 0xf4);

/// Draw one column of a 3-band waveform: bands overlaid, the biggest (low) at the back.
fn three_band_column(p: &egui::Painter, x: f32, w: f32, mid_y: f32, half: f32, bands: [f32; 3], dim: bool) {
    for (k, color) in [(0usize, LOW), (1, MID), (2, HIGH)] {
        let h = bands[k].clamp(0.0, 1.0) * half;
        if h < 0.5 {
            continue;
        }
        let c = if dim { color.gamma_multiply(0.45) } else { color };
        p.rect_filled(Rect::from_min_max(Pos2::new(x, mid_y - h), Pos2::new(x + w, mid_y + h)), 0.0, c);
    }
}

/// The track list's Preview cell: [`Analysis::list_thumb`] drawn in the player's colour mode.
pub fn list_thumb(p: &egui::Painter, r: Rect, t: &[u8], color: WaveColor) {
    use rekordcraft_core::analysis::{THUMB_COLS, THUMB_STRIDE};
    if t.len() < THUMB_COLS * THUMB_STRIDE {
        return;
    }
    let cols = t.chunks_exact(THUMB_STRIDE);
    let w = r.width() / THUMB_COLS as f32;
    let mid = r.center().y;
    let half = r.height() / 2.0;
    let has_3band = cols.clone().any(|c| c[6..9].iter().any(|&b| b > 0));
    let has_blue = cols.clone().any(|c| c[4] > 0);
    if color == WaveColor::ThreeBand && has_3band {
        for (i, c) in cols.enumerate() {
            let x = r.left() + i as f32 * w;
            // As the players' track lists show it: not mirrored but standing on the bottom,
            // the bands stacked — a blue bass body, a thin amber band of mids on it, the
            // highs as white spikes on top.
            let b = [c[6], c[7], c[8]].map(|v| f32::from(v) / 255.0);
            let mut y = r.bottom();
            // A power curve, so breakdowns drop as clearly as they do there.
            for (h, col) in [(0.68 * b[0].powf(1.8), LOW), (0.12 * b[1], MID), (0.3 * b[2].powf(1.4), HIGH)] {
                let top = (y - h * r.height()).max(r.top());
                if y - top >= 0.3 {
                    p.rect_filled(Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + w, y)), 0.0, col);
                }
                y = top;
            }
        }
        return;
    }
    // BLUE and RGB: one smooth mirrored outline, the colour of each point taken over its
    // neighbours so it flows along the track instead of flickering column to column.
    let cols: Vec<&[u8]> = cols.collect();
    let blue = color == WaveColor::Blue && has_blue;
    let n = cols.len();
    let pts = (0..n).map(|i| {
        let (a, b) = (i.saturating_sub(2), (i + 3).min(n));
        let k = (b - a) as f32;
        let (h, col) = if blue {
            let white = cols[a..b].iter().map(|c| f32::from(c[5])).sum::<f32>() / k / 7.0;
            (crate::wave::height(f32::from(cols[i][4]), 31.0), overview_mix(WaveColor::Blue, white_rel(white)))
        } else {
            let mut rel = [0f32; 3];
            for c in &cols[a..b] {
                for j in 0..3 {
                    rel[j] += f32::from(c[1 + j]) / 100.0 / k;
                }
            }
            // Squared once more than the overview, so the small cells keep clear colours.
            (crate::wave::height(f32::from(cols[i][0]), 255.0), overview_mix(WaveColor::Rgb, rel.map(|v| v * v)))
        };
        // The loudest parts stop short of the edges, as in the players' lists.
        (r.left() + (i as f32 + 0.5) * w, h * half * 0.95, col)
    });
    envelope(p, mid, pts);
}

/// Fill a waveform mirrored around `mid` through the given (x, half-height, colour) points,
/// as one mesh: heights and colours blend between points, with no seams between columns.
fn envelope(p: &egui::Painter, mid: f32, pts: impl Iterator<Item = (f32, f32, Color32)>) {
    let mut mesh = egui::Mesh::default();
    for (x, h, c) in pts {
        let h = h.max(0.0);
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(Pos2::new(x, mid - h), c);
        mesh.colored_vertex(Pos2::new(x, mid + h), c);
        if i >= 2 {
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    if mesh.vertices.len() >= 4 {
        p.add(egui::Shape::mesh(mesh));
    }
}

/// Full-track overview. Returns a seek target (seconds) when clicked or dragged.
pub fn overview(
    ui: &mut egui::Ui,
    size: Vec2,
    a: Option<&Analysis>,
    position_s: f64,
    cues: &[Cue],
    looping: Option<(f64, f64)>,
    color: WaveColor,
    wave: Option<&crate::wave::WaveData>,
) -> Option<f64> {
    let three_band = color == WaveColor::ThreeBand;
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, BG);
    let Some(a) = a.filter(|a| a.color_preview.len() >= 6 && a.duration_s > 0.0) else {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, "not analyzed", egui::FontId::proportional(12.0), Color32::from_gray(90));
        return None;
    };
    let dur = a.duration_s;
    let x_of = |t: f64| rect.left() + (t / dur) as f32 * rect.width();
    let cols = a.color_preview.len() / 6;
    // As rekordbox: cue flags along the top, the waveform, a grey time line at the bottom.
    let wave_rect = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 7.0), Pos2::new(rect.right(), rect.bottom() - 6.0));
    let mid = wave_rect.center().y;
    let half = wave_rect.height() / 2.0;
    let w = rect.width() / cols as f32;
    let played_x = x_of(position_s);
    if let Some(wd) = wave {
        // From the audio: a translucent peak outline and a bright body, like rekordbox.
        let span = dur / f64::from(rect.width());
        for px in 0..rect.width() as usize {
            let t0 = px as f64 * span;
            let x = rect.left() + px as f32;
            let top = wd.loud_peak;
            let peak = crate::wave::height(wd.peak(t0, t0 + span), top);
            let bands = wd.bands(t0, t0 + span);
            let dim = x < played_x;
            if three_band {
                let b = [bands[0] / wd.max_band[0], 0.7 * bands[1] / wd.max_band[1], 0.45 * bands[2] / wd.max_band[2]];
                three_band_column(&p, x, 1.0, mid, half, b, dim);
                continue;
            }
            let mut c = overview_mix(color, rel_bands(wd, bands));
            let mut outline = c.gamma_multiply(0.45);
            if dim {
                c = c.gamma_multiply(0.5);
                outline = outline.gamma_multiply(0.5);
            }
            let h = peak * half;
            p.line_segment([Pos2::new(x + 0.5, mid - h), Pos2::new(x + 0.5, mid + h)], Stroke::new(1.0, outline));
            let body = crate::wave::height(wd.body(t0, t0 + span) * 1.6, top).min(peak) * half;
            p.line_segment([Pos2::new(x + 0.5, mid - body), Pos2::new(x + 0.5, mid + body)], Stroke::new(1.0, c));
        }
    } else if three_band && a.three_band_preview.len() >= 3 {
        let tb = &a.three_band_preview;
        let n = tb.len() / 3;
        let top = f32::from(*tb.iter().max().unwrap_or(&1)).max(1.0) * 0.9;
        let w = rect.width() / n as f32;
        for i in 0..n {
            let x = rect.left() + i as f32 * w;
            // Bands are normalised separately in the preview; nest them so each stays visible.
            let b = [f32::from(tb[i * 3]) / top, 0.7 * f32::from(tb[i * 3 + 1]) / top, 0.45 * f32::from(tb[i * 3 + 2]) / top];
            three_band_column(&p, x, w.max(1.0), mid, half, b, x < played_x);
        }
    } else if color == WaveColor::Blue && !a.preview.is_empty() {
        let n = a.preview.len();
        let w = rect.width() / n as f32;
        for (i, &byte) in a.preview.iter().enumerate() {
            let (h, white) = mono(byte);
            let x = rect.left() + i as f32 * w;
            let mut c = overview_mix(WaveColor::Blue, white_rel(white));
            if x < played_x {
                c = c.gamma_multiply(0.45);
            }
            p.rect_filled(Rect::from_min_max(Pos2::new(x, mid - h * half), Pos2::new(x + w.max(1.0), mid + h * half)), 0.0, c);
        }
    } else {
    let means = a.band_means();
    for i in 0..cols {
        let c = &a.color_preview[i * 6..i * 6 + 6];
        let h = f32::from(c[1]) / 255.0 * half;
        let [r, g, b] = Analysis::preview_color(c, means);
        let mut color = Color32::from_rgb(r, g, b);
        let x = rect.left() + i as f32 * w;
        if x < played_x {
            color = color.gamma_multiply(0.45);
        }
        p.rect_filled(Rect::from_min_max(Pos2::new(x, mid - h), Pos2::new(x + w.max(1.0), mid + h)), 0.0, color);
    }
    }
    // The time line, with a tick every minute below it.
    let ty = rect.bottom() - 4.0;
    p.line_segment([Pos2::new(rect.left(), ty), Pos2::new(rect.right(), ty)], Stroke::new(2.0, Color32::from_gray(0x48)));
    let mut m = 60.0;
    while m < dur {
        let x = x_of(m);
        p.line_segment([Pos2::new(x, ty + 1.0), Pos2::new(x, ty + 3.0)], Stroke::new(1.0, Color32::from_gray(0xb0)));
        m += 60.0;
    }
    if let Some((s, e)) = looping {
        p.rect_filled(Rect::from_min_max(Pos2::new(x_of(s), rect.top()), Pos2::new(x_of(e), rect.bottom())), 0.0, Color32::from_rgba_unmultiplied(255, 170, 0, 50));
    }
    for c in cues {
        draw_cue_flag(&p, x_of(f64::from(c.time_ms) / 1000.0), Rect::from_min_max(rect.min, Pos2::new(rect.right(), ty)), c, true);
    }
    p.line_segment([Pos2::new(played_x, rect.top() + 6.0), Pos2::new(played_x, ty)], Stroke::new(1.5, Color32::WHITE));

    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            return Some((((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64) * dur);
        }
    }
    None
}

pub enum DetailInput {
    None,
    /// The waveform was grabbed: start scrubbing.
    ScrubStart,
    /// The waveform was grabbed with Shift in GRID mode: start dragging the beat grid. The
    /// following `ScrubBy` deltas then move the grid (negated) and `ScrubEnd` ends it.
    GridDragStart,
    /// The grabbed waveform moved by this many seconds (positive = forward in the track).
    ScrubBy(f64),
    /// The waveform was let go.
    ScrubEnd,
    /// Zoom factor change (multiply visible seconds).
    Zoom(f32),
}

/// What the counter on the enlarged waveform shows (rekordbox's Beat Count Display).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum BeatCount {
    /// Bar and beat at the playhead (`12.3Bars`).
    #[default]
    Position,
    /// Bars and beats left to the next memory cue.
    BarsToMemory,
    /// Beats left to the next memory cue.
    BeatsToMemory,
}

impl BeatCount {
    pub const ALL: [BeatCount; 3] = [BeatCount::Position, BeatCount::BarsToMemory, BeatCount::BeatsToMemory];

    pub fn label(self) -> &'static str {
        match self {
            BeatCount::Position => "Current Position (Bars)",
            BeatCount::BarsToMemory => "Count to the next MEMORY CUE (Bars)",
            BeatCount::BeatsToMemory => "Count to the next MEMORY CUE (Beats)",
        }
    }

    /// The counter's text at `position_s`, if there is one to show.
    fn text(self, a: &Analysis, cues: &[Cue], position_s: f64) -> Option<String> {
        let ms = position_s * 1000.0;
        if self == BeatCount::Position {
            let (bar, beat) = a.bar_beat_at(ms)?;
            return Some(format!("{bar}.{beat}Bars"));
        }
        // Whole beats from the playhead up to the next memory cue.
        let next = cues.iter().filter(|c| c.hot_cue == 0 && f64::from(c.time_ms) > ms + 1.0).map(|c| f64::from(c.time_ms)).fold(None, |m: Option<f64>, t| Some(m.map_or(t, |m| m.min(t))));
        let Some(cue) = next else {
            return Some(if self == BeatCount::BarsToMemory { "--.-Bars".into() } else { "--Beats".into() });
        };
        let from = a.beats.partition_point(|b| f64::from(b.time_ms) <= ms + 0.5);
        let to = a.beats.partition_point(|b| f64::from(b.time_ms) <= cue - 0.5);
        let n = to.saturating_sub(from);
        Some(match self {
            BeatCount::BarsToMemory => format!("{}.{}Bars", n / 4, n % 4),
            _ => format!("{n}Beats"),
        })
    }
}

/// What the detail waveform shows of grid editing.
pub struct GridView {
    /// GRID mode: stronger beat lines, tempo section markers.
    pub editing: bool,
    /// "Grid from here" marker (seconds).
    pub marker: Option<f64>,
    /// 2 PLAYER: draw into this rect (shared by both decks) instead of taking space, showing
    /// only one half of the mirrored waveform.
    pub area: Option<(Rect, Half)>,
    /// What the bar counter shows.
    pub count: BeatCount,
}

/// Which half of a shared waveform a deck shows (2 PLAYER: A above the centre line, B below).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Half {
    Top,
    Bottom,
}

/// Scrolling detail waveform centred on the playhead, `visible_s` seconds wide.
#[allow(clippy::too_many_arguments)]
pub fn detail(
    ui: &mut egui::Ui,
    size: Vec2,
    a: Option<&Analysis>,
    position_s: f64,
    visible_s: f32,
    cues: &[Cue],
    cue_point_s: Option<f64>,
    looping: Option<(f64, f64)>,
    color: WaveColor,
    grid: &GridView,
    wave: Option<&crate::wave::WaveData>,
) -> DetailInput {
    let three_band = color == WaveColor::ThreeBand;
    let half_of = grid.area.map(|(_, h)| h);
    let (rect, resp, clip) = match grid.area {
        Some((r, h)) => {
            let c = match h {
                Half::Top => Rect::from_min_max(r.min, Pos2::new(r.right(), r.center().y)),
                Half::Bottom => Rect::from_min_max(Pos2::new(r.left(), r.center().y), r.max),
            };
            let resp = ui.interact(c, ui.scope_id().with(("detail-half", h == Half::Top)), egui::Sense::click_and_drag());
            (r, resp, c)
        }
        None => {
            let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
            (r, resp, r)
        }
    };
    let p = ui.painter_at(clip);
    p.rect_filled(clip, 0.0, BG);
    let Some(a) = a.filter(|a| !a.color_detail.is_empty()) else {
        if half_of.is_none() {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "Load a track: double-click it in the list", egui::FontId::proportional(13.0), Color32::from_gray(90));
        }
        return DetailInput::None;
    };
    let px_per_s = rect.width() / visible_s;
    let x_of = |t: f64| rect.center().x + ((t - position_s) as f32) * px_per_s;
    let mid = rect.center().y;
    let half = rect.height() / 2.0 - 3.0;

    // Waveform columns: one per pixel, using the loudest detail column under it.
    let cols_per_px = WAVE_FPS as f32 / px_per_s;
    let start_t = position_s - f64::from(visible_s) / 2.0;
    let tb = &a.three_band;
    if let Some(wd) = wave.filter(|_| !three_band) {
        trace(&p, rect, mid, half, wd, start_t, visible_s, color);
    } else if let Some(wd) = wave {
        // One column per pixel, laid on a grid fixed in track time (column k covers
        // [k·span, (k+1)·span)), so a column keeps its shape while the track scrolls and only
        // moves by sub-pixel steps; windows that follow the playhead would make the peaks jump.
        // Each band is one mesh, so its outline is continuous between columns.
        let span = 1.0 / f64::from(px_per_s);
        let end_t = start_t + f64::from(visible_s);
        let (k0, k1) = ((start_t / span).floor() as i64 - 1, (end_t / span).ceil() as i64 + 1);
        let dur = wd.duration_s();
        let mut cols: Vec<(f32, [f32; 3])> = Vec::with_capacity((k1 - k0 + 1).max(0) as usize);
        for k in k0..=k1 {
            let t0 = k as f64 * span;
            if t0 + span <= 0.0 || t0 >= dur {
                continue;
            }
            let x = x_of(t0 + span / 2.0);
            let bands = wd.bands(t0 - 0.002, t0 + span + 0.002);
            let b = [bands[0] / wd.max_band[0] * 0.95, bands[1] / wd.max_band[1] * 0.75, bands[2] / wd.max_band[2] * 0.5];
            cols.push((x, b.map(|v| v.clamp(0.0, 1.0) * half)));
        }
        for (k, color) in [(0usize, LOW), (1, MID), (2, HIGH)] {
            envelope(&p, mid, cols.iter().map(|&(x, h)| (x, h[k], color)));
        }
    } else if three_band && tb.len() >= 3 {
        let n = tb.len() / 3;
        for px in 0..rect.width() as usize {
            let t0 = start_t + f64::from(px as f32 / px_per_s);
            let i0 = (t0 * f64::from(WAVE_FPS)).floor();
            if i0 < 0.0 {
                continue;
            }
            let i0 = i0 as usize;
            let i1 = (i0 + cols_per_px.ceil().max(1.0) as usize).min(n);
            if i0 >= i1 {
                continue;
            }
            let mut b = [0f32; 3];
            for i in i0..i1 {
                for k in 0..3 {
                    b[k] = b[k].max(f32::from(tb[i * 3 + k]) / 127.0);
                }
            }
            three_band_column(&p, rect.left() + px as f32, 1.0, mid, half, b, false);
        }
    } else if color == WaveColor::Blue && !a.detail.is_empty() {
        for px in 0..rect.width() as usize {
            let t0 = start_t + f64::from(px as f32 / px_per_s);
            let i0 = (t0 * f64::from(WAVE_FPS)).floor();
            if i0 < 0.0 {
                continue;
            }
            let i0 = i0 as usize;
            let i1 = (i0 + cols_per_px.ceil().max(1.0) as usize).min(a.detail.len());
            if i0 >= i1 {
                continue;
            }
            let byte = *a.detail[i0..i1].iter().max_by_key(|b| *b & 31).unwrap();
            let (h, white) = mono(byte);
            let x = rect.left() + px as f32;
            p.line_segment([Pos2::new(x, mid - h * half), Pos2::new(x, mid + h * half)], Stroke::new(1.0, band_mix(WaveColor::Blue, white_rel(white))));
        }
    } else {
    for px in 0..rect.width() as usize {
        let t0 = start_t + f64::from(px as f32 / px_per_s);
        let i0 = (t0 * f64::from(WAVE_FPS)).floor();
        if i0 < 0.0 {
            continue;
        }
        let i0 = i0 as usize;
        let i1 = (i0 + cols_per_px.ceil().max(1.0) as usize).min(a.color_detail.len());
        if i0 >= i1 {
            continue;
        }
        let word = *a.color_detail[i0..i1].iter().max_by_key(|w| (*w >> 2) & 31).unwrap();
        let (color, h) = color_of(word);
        let x = rect.left() + px as f32;
        p.line_segment([Pos2::new(x, mid - h * half), Pos2::new(x, mid + h * half)], Stroke::new(1.0, color));
    }
    }

    // Phrases (GRID mode, where they are edited): a strip along the bottom with the phrase name
    // at its start.
    if let Some(ph) = a.phrases.as_ref().filter(|_| grid.editing) {
        let h = 13.0;
        for (phrase, t0, t1) in ph.spans(a) {
            let (x0, x1) = (x_of(t0 / 1000.0), x_of(t1 / 1000.0));
            if x1 < rect.left() || x0 > rect.right() {
                continue;
            }
            let c = phrase_color(phrase.kind);
            let band = Rect::from_min_max(Pos2::new(x0, rect.bottom() - h), Pos2::new(x1, rect.bottom()));
            p.rect_filled(band, 0.0, c.gamma_multiply(0.85));
            p.line_segment([Pos2::new(x0, rect.top()), Pos2::new(x0, rect.bottom())], Stroke::new(1.0, c.gamma_multiply(0.7)));
            // Keep the name in view while the phrase scrolls past.
            let tx = x0.max(rect.left()).min(x1 - 40.0).max(x0) + 4.0;
            p.text(Pos2::new(tx, band.center().y), egui::Align2::LEFT_CENTER, phrase.kind.label(), egui::FontId::proportional(10.5), Color32::BLACK);
        }
    }

    // Beat grid as rekordbox draws it: a thin blue-grey line on every beat with small marks
    // at the edges, red with triangles on every bar.
    for b in &a.beats {
        let x = x_of(f64::from(b.time_ms) / 1000.0);
        if x < rect.left() || x > rect.right() {
            continue;
        }
        let down = b.number == 1;
        let c = if down { Color32::from_rgb(0xe0, 0x30, 0x30) } else { Color32::from_rgb(0x6c, 0xa8, 0xe0) };
        let alpha = if grid.editing || down { 0.95 } else { 0.75 };
        p.line_segment([Pos2::new(x, rect.top() + 3.0), Pos2::new(x, rect.bottom() - 3.0)], Stroke::new(1.0, c.gamma_multiply(alpha)));
        if down {
            for (y, dy) in [(rect.top(), 5.0), (rect.bottom(), -5.0)] {
                p.add(egui::Shape::convex_polygon(vec![Pos2::new(x - 4.0, y), Pos2::new(x + 4.0, y), Pos2::new(x, y + dy)], c, Stroke::NONE));
            }
        } else {
            p.rect_filled(Rect::from_center_size(Pos2::new(x, rect.top() + 2.0), Vec2::new(3.0, 4.0)), 0.0, c);
            p.rect_filled(Rect::from_center_size(Pos2::new(x, rect.bottom() - 2.0), Vec2::new(3.0, 4.0)), 0.0, c);
        }
    }
    if grid.editing {
        // Where the tempo changes: a marker with the section's BPM.
        let secs = a.sections();
        for s in secs.iter().skip(1) {
            let x = x_of(s.start_ms / 1000.0);
            if x < rect.left() - 40.0 || x > rect.right() {
                continue;
            }
            let c = Color32::from_rgb(0x40, 0xc0, 0xff);
            p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.5, c));
            p.add(egui::Shape::convex_polygon(
                vec![Pos2::new(x - 5.0, rect.top()), Pos2::new(x + 5.0, rect.top()), Pos2::new(x, rect.top() + 6.0)],
                c,
                Stroke::NONE,
            ));
            p.text(Pos2::new(x + 4.0, rect.top() + 6.0), egui::Align2::LEFT_TOP, format!("{:.2}", s.bpm), egui::FontId::monospace(10.0), c);
        }
    }
    if let Some(m) = grid.marker {
        let x = x_of(m);
        if x >= rect.left() && x <= rect.right() {
            let c = Color32::from_rgb(0xff, 0xe0, 0x40);
            p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0, c));
            p.text(Pos2::new(x + 3.0, rect.bottom() - 3.0), egui::Align2::LEFT_BOTTOM, "from here", egui::FontId::proportional(10.0), c);
        }
    }
    if let Some((s, e)) = looping {
        p.rect_filled(Rect::from_min_max(Pos2::new(x_of(s).max(rect.left()), rect.top()), Pos2::new(x_of(e).min(rect.right()), rect.bottom())), 0.0, Color32::from_rgba_unmultiplied(255, 170, 0, 45));
    }
    for c in cues {
        let x = x_of(f64::from(c.time_ms) / 1000.0);
        if let Some(end) = c.loop_end_ms {
            let xe = x_of(f64::from(end) / 1000.0);
            let color = if c.hot_cue > 0 { hot_cue_color(c.hot_cue) } else { MEMORY };
            p.rect_filled(Rect::from_min_max(Pos2::new(x, rect.bottom() - 4.0), Pos2::new(xe, rect.bottom())), 0.0, color.gamma_multiply(0.7));
        }
        if x >= rect.left() - 12.0 && x <= rect.right() {
            draw_cue_flag(&p, x, rect, c, half_of != Some(Half::Bottom));
        }
    }
    if let Some(cp) = cue_point_s {
        let x = x_of(cp);
        // On the bottom edge; in 2 PLAYER on the centre line, pointing into each deck's half.
        let (y, dy) = match half_of {
            None => (rect.bottom(), -7.0),
            Some(Half::Top) => (mid, -7.0),
            Some(Half::Bottom) => (mid, 7.0),
        };
        p.add(egui::Shape::convex_polygon(
            vec![Pos2::new(x - 5.0, y), Pos2::new(x + 5.0, y), Pos2::new(x, y + dy)],
            Color32::from_rgb(0xff, 0xa0, 0x00),
            Stroke::NONE,
        ));
    }
    let cx = rect.center().x;
    if half_of.is_none() {
        p.line_segment([Pos2::new(cx, rect.top()), Pos2::new(cx, rect.bottom())], Stroke::new(1.0, PLAYHEAD));
    }
    // The bar counter by the playhead (deck B: at the bottom).
    if let Some(text) = grid.count.text(a, cues, position_s) {
        let (pos, align) = match half_of {
            Some(Half::Bottom) => (Pos2::new(rect.center().x - 7.0, rect.bottom() - 1.0), egui::Align2::RIGHT_BOTTOM),
            _ => (Pos2::new(rect.center().x - 7.0, rect.top() + 1.0), egui::Align2::RIGHT_TOP),
        };
        p.text(
            pos,
            align,
            text,
            egui::FontId::proportional(13.0),
            Color32::from_rgb(0x2a, 0x7d, 0xff),
        );
    }

    // Grab-and-drag like a platter: the waveform follows the hand, so dragging left moves
    // forward in the track. In GRID mode, Shift+drag moves the beat grid instead.
    if resp.drag_started() {
        if grid.editing && ui.input(|i| i.modifiers.shift) {
            return DetailInput::GridDragStart;
        }
        return DetailInput::ScrubStart;
    }
    if resp.drag_stopped() {
        return DetailInput::ScrubEnd;
    }
    if resp.dragged() {
        let dx = resp.drag_delta().x;
        if dx != 0.0 {
            return DetailInput::ScrubBy(-f64::from(dx / px_per_s));
        }
        return DetailInput::None;
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.5 {
            return DetailInput::Zoom(if scroll > 0.0 { 0.9 } else { 1.0 / 0.9 });
        }
    }
    DetailInput::None
}
