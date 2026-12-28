//! Waveform drawing from the analysis data: full-track overview and scrolling detail view.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use rekordcraft_core::analysis::{Analysis, WAVE_FPS};
use rekordcraft_core::anlz::Cue;

const BG: Color32 = Color32::BLACK;
const PLAYHEAD: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf2);
const MEMORY: Color32 = Color32::from_rgb(0xff, 0x3b, 0x30);

/// Phrase colours, as rekordbox shows the High mood (Intro red, Up purple, Down ochre,
/// Chorus green, Outro blue); the Mid mood's Verse and Bridge in this app's own colours.
pub fn phrase_color(k: rekordcraft_core::phrase::Kind) -> Color32 {
    use rekordcraft_core::phrase::Kind;
    match k {
        Kind::Intro => Color32::from_rgb(0xd0, 0x3c, 0x2c),
        Kind::Up => Color32::from_rgb(0x64, 0x3c, 0xd8),
        Kind::Down => Color32::from_rgb(0xa4, 0x84, 0x28),
        Kind::Chorus => Color32::from_rgb(0x38, 0xb4, 0x2c),
        Kind::Outro => Color32::from_rgb(0x44, 0x74, 0xd8),
        Kind::Verse(_) => Color32::from_rgb(0xe8, 0xa0, 0x40),
        Kind::Bridge => Color32::from_rgb(0x48, 0xc8, 0xb8),
    }
}

/// View › Color › HOT CUE color, as rekordbox's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum HotCueColor {
    /// Green, as the players show them.
    #[default]
    Cdj,
    /// Blue and green.
    Cold1,
    /// Shades of blue.
    Cold2,
    Colorful,
}

impl HotCueColor {
    pub const ALL: [HotCueColor; 4] = [HotCueColor::Cdj, HotCueColor::Cold1, HotCueColor::Cold2, HotCueColor::Colorful];

    pub fn label(self) -> &'static str {
        match self {
            HotCueColor::Cdj => "CDJ",
            HotCueColor::Cold1 => "COLD1",
            HotCueColor::Cold2 => "COLD2",
            HotCueColor::Colorful => "COLORFUL",
        }
    }

    /// The colour of hot cue `n` (1 = A). I–P repeat A–H, but for CDJ, where they are lighter.
    pub fn color(self, n: u32) -> Color32 {
        let k = n.max(1) as usize - 1;
        let set: [u32; 8] = match self {
            HotCueColor::Cdj => [if k < 8 { 0x2cd82c } else { 0xa5e116 }; 8],
            HotCueColor::Cold1 => [0x50a0ff, 0x10b176, 0xc542ff, 0x45acdb, 0x21b4b9, 0xaa72ff, 0x1fa392, 0x305aff],
            HotCueColor::Cold2 => [0x1fa392, 0x32d2e6, 0x45acdb, 0x50b4ff, 0x508cff, 0x305aff, 0x8272ff, 0xaa5aff],
            HotCueColor::Colorful => [0xff376f, 0x45acdb, 0x7dc13d, 0xaa72ff, 0x30d26e, 0xe0641b, 0x305aff, 0xc3af04],
        };
        let c = set[k % 8];
        Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
    }
}

/// What Preferences › View sets for everything drawn here.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub hot_cue: HotCueColor,
    /// Half Waveform: the overview and the list's previews stand on their bottom edge.
    pub half: bool,
    /// Always show types of phrases; else only under the pointer.
    pub phrase_names: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look { hot_cue: HotCueColor::Cdj, half: false, phrase_names: true }
    }
}

thread_local! {
    // The interface draws on one thread; the app sets this each frame.
    static LOOK: std::cell::Cell<Look> = std::cell::Cell::new(Look::default());
}

pub fn set_look(look: Look) {
    LOOK.set(look);
}

/// A hot cue loop, whatever the hot cues' colours.
pub const HOT_LOOP: Color32 = Color32::from_rgb(0xff, 0x8c, 0x00);

/// The colour of hot cue `n` (1 = A), as Preferences › View › Color sets it.
pub fn hot_cue_color(n: u32) -> Color32 {
    LOOK.get().hot_cue.color(n)
}

/// Colour `n` of rekordbox's table for hot cues.
pub fn table_color(n: u8) -> Option<Color32> {
    rekordcraft_core::cue_color::screen(n).map(|c| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8))
}

/// The colour chosen for this very cue.
pub fn own_color(c: &Cue) -> Option<Color32> {
    match c.hot_cue {
        0 => (1..=8).contains(&c.color).then(|| crate::theme::track_color(c.color)),
        _ => table_color(c.color),
    }
}

/// The colour of a set cue: its own, or red for a memory cue, amber for a hot cue loop and the
/// slot's for a hot cue.
pub fn cue_color(c: &Cue) -> Color32 {
    if let Some(own) = own_color(c) {
        return own;
    }
    match c.hot_cue {
        0 => MEMORY,
        _ if c.loop_end_ms.is_some() => HOT_LOOP,
        n => hot_cue_color(n),
    }
}

/// Where a waveform `r` high is drawn from and how far up: from its middle, or with Half
/// Waveform from its bottom edge (what falls below is clipped away).
fn base_line(r: Rect, half: bool) -> (f32, f32) {
    if half {
        (r.bottom(), r.height())
    } else {
        (r.center().y, r.height() / 2.0)
    }
}

/// Whether the phrases' names show on `rect`.
fn phrase_names(p: &egui::Painter, rect: Rect) -> bool {
    LOOK.get().phrase_names || p.ctx().pointer_hover_pos().is_some_and(|at| rect.contains(at))
}

pub fn hot_cue_letter(n: u32) -> char {
    (b'A' + (n.clamp(1, 16) - 1) as u8) as char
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

/// Where a cue's mark sits.
#[derive(Clone, Copy, PartialEq)]
enum FlagPlace {
    /// Centred on the cue in one row: the EXPORT overview, measured off rekordbox 7.
    Centred,
    /// Centred, the hot cues a row further in than the memory cues, so that both show where
    /// they fall on one spot: EXPORT's enlarged waveform.
    Rows,
    /// The hot cue's flag flies to the right of its line: PERFORMANCE.
    Right,
}

fn draw_cue_flag(p: &egui::Painter, x: f32, rect: Rect, cue: &Cue, top: bool, through: bool, place: FlagPlace) {
    let color = cue_color(cue);
    let label = if cue.hot_cue > 0 { hot_cue_letter(cue.hot_cue).to_string() } else { String::new() };
    let y = if top { rect.top() } else { rect.bottom() };
    let dir = if top { 1.0 } else { -1.0 };
    if through {
        p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0, color.gamma_multiply(0.7)));
    }
    if cue.hot_cue > 0 {
        let left = if place == FlagPlace::Right { x } else { x - 5.5 };
        let y = if place == FlagPlace::Rows { y + dir * 6.0 } else { y };
        let r = Rect::from_min_size(Pos2::new(left, if top { y } else { y - 12.0 }), Vec2::new(11.0, 12.0));
        p.rect_filled(r, 1.0, color);
        p.text(r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::monospace(9.0), Color32::BLACK);
    } else {
        // Wider than a centred flag, so that its corners show behind one.
        let w = if place == FlagPlace::Right { 5.0 } else { 7.0 };
        p.add(egui::Shape::convex_polygon(
            vec![Pos2::new(x - w, y), Pos2::new(x + w, y), Pos2::new(x, y + dir * 7.0)],
            color,
            Stroke::NONE,
        ));
    }
}

/// Memory cues first, so that the hot cues' letters are drawn over them.
fn flag_order(cues: &[Cue]) -> impl Iterator<Item = &Cue> {
    cues.iter().filter(|c| c.hot_cue == 0).chain(cues.iter().filter(|c| c.hot_cue > 0))
}

/// The line a cue draws down through the overview, as rekordbox 7: only the active loop has
/// one, red from its flag to the time bar; other cues show just their flag.
fn overview_line(cue: &Cue) -> Option<Color32> {
    (cue.active_loop && cue.loop_end_ms.is_some()).then_some(MEMORY)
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


/// Band levels for a whiteness (0–1) of the mono waveforms: dull is bass, bright is highs.
fn white_rel(white: f32) -> [f32; 3] {
    let w = white.clamp(0.0, 1.0);
    [1.0 - w, 0.8, w * w * 0.7]
}

/// Colour of an `r g b` entry of the colour waveform (3 bits each), as rekordbox draws it:
/// measured column by column against rekordbox's own drawing of its data.
fn rgb_of(word: u16) -> Color32 {
    let b = [(word >> 13) & 7, (word >> 10) & 7, (word >> 7) & 7].map(f32::from);
    let lift = 1.2 * (b[0] + b[1] + b[2]) + 15.5;
    let ch = |v: f32| (27.0 * v + lift).min(255.0) as u8;
    Color32::from_rgb(ch(b[0]), ch(b[1]), ch(b[2]))
}

/// Mean colour of the colour waveform between two times (s), louder entries counting more.
fn rgb_span(a: &Analysis, t0: f64, t1: f64) -> Color32 {
    let fps = f64::from(WAVE_FPS);
    let n = a.color_detail.len();
    let i0 = ((t0 * fps).floor().max(0.0) as usize).min(n);
    let i1 = ((t1 * fps).ceil().max(0.0) as usize).clamp(i0, n);
    let (mut sum, mut wsum) = ([0f32; 3], 0f32);
    for &word in &a.color_detail[i0..i1.max(i0 + 1).min(n)] {
        let c = rgb_of(word);
        let w = f32::from((word >> 2) & 31) + 1.0;
        for (s, v) in sum.iter_mut().zip([c.r(), c.g(), c.b()]) {
            *s += w * f32::from(v);
        }
        wsum += w;
    }
    if wsum == 0.0 {
        return Color32::from_gray(60);
    }
    Color32::from_rgb((sum[0] / wsum) as u8, (sum[1] / wsum) as u8, (sum[2] / wsum) as u8)
}

/// Height on screen (share of the half height) of a 5-bit waveform height, as rekordbox draws it.
fn drawn(h: u16) -> f32 {
    0.75 * (f32::from(h.min(31)) / 31.0).sqrt()
}

/// Colour of the waveform at a moment: the colour waveform's entry there (blended with the
/// next, so it changes smoothly when zoomed in), or the BLUE look's from the mono waveform.
fn color_at(a: &Analysis, t: f64, color: WaveColor) -> Color32 {
    let x = (t * f64::from(WAVE_FPS)).max(0.0);
    let (i, f) = (x.floor() as usize, (x.fract()) as f32);
    if color == WaveColor::Blue {
        let white = |i: usize| a.detail.get(i).map_or(0.0, |b| mono(*b).1);
        return band_mix(WaveColor::Blue, white_rel(white(i) * (1.0 - f) + white(i + 1) * f));
    }
    let c0 = rgb_of(a.color_detail.get(i).copied().unwrap_or(0));
    let c1 = a.color_detail.get(i + 1).map_or(c0, |w| rgb_of(*w));
    let mixc = |p: u8, q: u8| (f32::from(p) * (1.0 - f) + f32::from(q) * f) as u8;
    Color32::from_rgb(mixc(c0.r(), c1.r()), mixc(c0.g(), c1.g()), mixc(c0.b(), c1.b()))
}

/// Most samples under one column for which the close-up shows the bare signal peaks (about
/// 5 ms at 44.1 kHz); wider columns are eased with their neighbours.
const SHARP_SAMPLES: usize = 220;

/// The BLUE and RGB close-up as rekordbox draws it, from the audio itself: each half-point
/// column spans the lowest to the highest sample under it (joined to the column before), so
/// at the default zoom the waveform is a dense mirrored shape with spiky kicks, and zoomed in
/// all the way the signal shows as a thick line, a bass note as a curve. Columns sit on a grid
/// fixed in track time, so nothing shimmers while the track scrolls. The colour comes from
/// the colour waveform ([`color_at`]).
#[allow(clippy::too_many_arguments)]
fn signal(p: &egui::Painter, rect: Rect, mid: f32, half: f32, wd: &crate::wave::WaveData, a: &Analysis, start_t: f64, visible_s: f32, color: WaveColor, ppp: f32) {
    // One physical pixel per column, each drawn on whole pixels (the caller moves the view
    // in whole pixels too), so a column covers the same pixel every frame.
    let col = 1.0 / ppp;
    let px_per_s = f64::from(rect.width() / visible_s);
    let r = f64::from(wd.rate);
    let n = wd.samples.len() / 2;
    let mono_at = |i: usize| wd.at(i).iter().sum::<f32>() * 0.5;
    let scale = half * 0.92 / wd.loud_peak.max(1e-6);
    let y = |v: f32| mid - (v * scale).clamp(-half, half);
    let span = f64::from(col) / px_per_s;
    let end_t = start_t + f64::from(visible_s);
    let snap = |x: f32| (x * ppp).round() / ppp;
    let x_of = |t: f64| snap(rect.left() + ((t - start_t) * px_per_s) as f32);
    let dur = wd.duration_s();
    // Zoomed out, a column holds many samples and its peak alone makes a forest of
    // one-pixel spikes; there each peak is eased with its neighbours ([1 2 1]), as rekordbox
    // smooths its zoomed-out waveform. Zoomed in, the signal itself is drawn as before.
    let zoomed_out = span * r > 64.0;
    let (k0, k1) = ((start_t / span).floor() as i64 - 1, (end_t / span).ceil() as i64 + 1);
    let mut cols: Vec<(f64, f32, f32)> = Vec::with_capacity((k1 - k0 + 1).max(0) as usize);
    let mut prev: Option<f32> = None;
    for k in k0..=k1 {
        let t0 = k as f64 * span;
        if t0 + span <= 0.0 || t0 >= dur {
            prev = None;
            cols.push((t0, 0.0, 0.0));
            continue;
        }
        let (i0, i1) = (((t0.max(0.0)) * r) as usize, (((t0 + span) * r) as usize).clamp(0, n));
        if i1.saturating_sub(i0) > 64 && i1 - i0 <= SHARP_SAMPLES {
            // The loudest of the mono signal under the column, unsmoothed: at the default
            // zoom rekordbox's waveform is a comb of thin lines, one per half cycle of the bass,
            // with black between them where the signal crosses zero.
            // Taken over a short stretch in the middle of the column, so the zero crossings
            // stay black as there.
            let c = (i0 + i1) / 2;
            let short = (c.saturating_sub(8)..(c + 8).min(n)).fold(0f32, |m, i| m.max(mono_at(i).abs()));
            // The column's own peak sets the outline; the short stretch only cuts it down
            // towards the crossings, so the kicks keep their shape.
            let full = (i0..i1).fold(0f32, |m, i| m.max(mono_at(i).abs())).max(1e-9);
            let m = full * (short / full).sqrt();
            cols.push((t0, -m, m));
            prev = None;
        } else if zoomed_out || i1.saturating_sub(i0) > 64 {
            let m = wd.peak(t0, t0 + span);
            cols.push((t0, -m, m));
            prev = None;
        } else {
            let i1 = i1.max(i0 + 1).min(n);
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for i in i0..i1 {
                let v = mono_at(i);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if let Some(q) = prev {
                lo = lo.min(q);
                hi = hi.max(q);
            }
            prev = Some(mono_at(i1 - 1));
            cols.push((t0, lo, hi));
        }
    }
    if span * r > SHARP_SAMPLES as f64 && cols.len() >= 3 {
        let peaks: Vec<f32> = cols.iter().map(|c| c.2).collect();
        for i in 1..cols.len() - 1 {
            let m = 0.25 * (peaks[i - 1] + 2.0 * peaks[i] + peaks[i + 1]);
            cols[i].1 = -m;
            cols[i].2 = m;
        }
    }
    let mut mesh = egui::Mesh::default();
    for &(t0, lo, hi) in &cols[1..cols.len().saturating_sub(1)] {
        if t0 + span <= 0.0 || t0 >= dur {
            continue;
        }
        let (top, bottom) = (y(hi), y(lo));
        // The line keeps some thickness where the signal is flat.
        let (top, bottom) = if bottom - top < 1.6 { let c = 0.5 * (top + bottom); (c - 0.8, c + 0.8) } else { (top, bottom) };
        let x0 = x_of(t0);
        mesh.add_colored_rect(Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + col, bottom)), color_at(a, t0 + span / 2.0, color));
    }
    p.add(egui::Shape::mesh(mesh));
}

/// The BLUE and RGB close-up as rekordbox draws it: mirrored columns from the 150/s waveform
/// data. Columns sit on a grid fixed in track time (each the loudest entry under it, or one
/// entry spread over several pixels when zoomed in), so they keep their shape while the track
/// scrolls.
#[allow(clippy::too_many_arguments)]
fn data_columns(p: &egui::Painter, rect: Rect, mid: f32, half: f32, a: &Analysis, start_t: f64, visible_s: f32, color: WaveColor) {
    let px_per_s = f64::from(rect.width() / visible_s);
    let fps = f64::from(WAVE_FPS);
    let span = (1.0 / px_per_s).max(1.0 / fps);
    let end_t = start_t + f64::from(visible_s);
    let n = if color == WaveColor::Blue { a.detail.len() } else { a.color_detail.len() };
    let x_of = |t: f64| rect.left() + ((t - start_t) * px_per_s) as f32;
    let mut mesh = egui::Mesh::default();
    for k in (start_t / span).floor() as i64..=(end_t / span).ceil() as i64 {
        let t0 = k as f64 * span;
        let i0 = (t0 * fps).floor();
        if i0 < 0.0 || i0 as usize >= n {
            continue;
        }
        let i0 = i0 as usize;
        let i1 = (((t0 + span) * fps).floor() as usize).clamp(i0 + 1, n);
        let (h, c) = if color == WaveColor::Blue {
            let byte = *a.detail[i0..i1].iter().max_by_key(|b| *b & 31).unwrap();
            let (h, white) = mono(byte);
            (drawn((h * 31.0).round() as u16), band_mix(WaveColor::Blue, white_rel(white)))
        } else {
            let word = *a.color_detail[i0..i1].iter().max_by_key(|w| (*w >> 2) & 31).unwrap();
            (drawn((word >> 2) & 31), rgb_of(word))
        };
        if h <= 0.0 {
            continue;
        }
        let r = Rect::from_min_max(Pos2::new(x_of(t0), mid - h * half), Pos2::new(x_of(t0 + span).max(x_of(t0) + 1.0), mid + h * half));
        mesh.add_colored_rect(r, c);
    }
    p.add(egui::Shape::mesh(mesh));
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
    let cols = t.as_chunks::<THUMB_STRIDE>().0.iter();
    let w = r.width() / THUMB_COLS as f32;
    let (mid, half) = base_line(r, LOOK.get().half);
    let p = &p.with_clip_rect(r.intersect(p.clip_rect()));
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
    if color != WaveColor::Blue || !has_blue {
        use rekordcraft_core::analysis::THUMB_SHADES;
        // Interpolate at fixed vertical positions so adjacent columns can
        // blend without stretching one another's edges across a quiet gap.
        const ROWS: u32 = 2 * THUMB_SHADES as u32 + 3;
        let samples = t.as_chunks::<THUMB_STRIDE>().0;
        let mut mesh = egui::Mesh::default();
        mesh.reserve_vertices(samples.len() * ROWS as usize);
        mesh.reserve_triangles(samples.len() * 2 * (ROWS as usize - 1));
        for (i, c) in cols.enumerate() {
            let x = r.left() + (i as f32 + 0.5) * w;
            let prev = samples[i.saturating_sub(1)];
            let next = samples[(i + 1).min(samples.len() - 1)];
            let smooth = |k: usize| (f32::from(prev[k]) + 4.0 * f32::from(c[k]) + f32::from(next[k])) / 6.0;
            let start = mesh.vertices.len() as u32;
            let shades: [_; THUMB_SHADES] = std::array::from_fn(|j| {
                let [r, g, b, a] = std::array::from_fn(|k| smooth(9 + j * 4 + k).round() as u8);
                Color32::from_rgba_premultiplied(r, g, b, a)
            });
            let edge = THUMB_SHADES as i32;
            for row in -edge - 1..=edge + 1 {
                let d = row.unsigned_abs() as usize;
                let shade = shades.get(d.saturating_sub(1)).copied().unwrap_or(Color32::TRANSPARENT);
                let dy = (d as f32 - 0.5).clamp(0.0, THUMB_SHADES as f32);
                let scale = half / (THUMB_SHADES as f32 + 0.5);
                mesh.colored_vertex(Pos2::new(x, mid + row.signum() as f32 * dy * scale), shade);
            }
            if start > 0 {
                for j in start..start + ROWS - 1 {
                    mesh.add_triangle(j - ROWS, j - ROWS + 1, j);
                    mesh.add_triangle(j - ROWS + 1, j, j + 1);
                }
            }
        }
        p.add(egui::Shape::mesh(mesh));
        return;
    }
    // BLUE: one smooth mirrored outline, the colour of each point taken over its neighbours.
    let cols: Vec<_> = cols.collect();
    let n = cols.len();
    let pts = (0..n).map(|i| {
        let (a, b) = (i.saturating_sub(1), (i + 2).min(n));
        let white = cols[a..b].iter().map(|c| f32::from(c[5])).sum::<f32>() / (b - a) as f32 / 7.0;
        let h = crate::wave::height(f32::from(cols[i][4]), 31.0);
        let col = overview_mix(WaveColor::Blue, white_rel(white));
        // Thin, as rekordbox's list draws it: the loudest parts fill about two thirds.
        (r.left() + (i as f32 + 0.5) * w, h.powf(2.5) * half * 0.6, col)
    });
    envelope(p, mid, pts);
}

/// A track's frequency colour from its list thumbnail: the RGB waveform's colour over the
/// whole track, weighted by loudness (rekordbox's SAMPLER color › Sync with Frequency).
pub fn thumb_color(t: &[u8]) -> Option<Color32> {
    use rekordcraft_core::analysis::{THUMB_COLS, THUMB_STRIDE};
    if t.len() < THUMB_COLS * THUMB_STRIDE {
        return None;
    }
    let (mut rel, mut w) = ([0f32; 3], 0f32);
    for c in t.as_chunks::<THUMB_STRIDE>().0 {
        let h = f32::from(c[0]);
        for j in 0..3 {
            rel[j] += h * f32::from(c[1 + j]) / 100.0;
        }
        w += h;
    }
    (w > 0.0).then(|| overview_mix(WaveColor::Rgb, rel.map(|v| (v / w).powi(4))))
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

/// Points of a vocal strip, with the black line over it.
pub const VOCAL_H: f32 = 7.0;

/// Whether a strip with the vocals goes over a waveform.
pub fn has_vocal(a: Option<&Analysis>) -> bool {
    a.is_some_and(|a| !a.vocal.is_empty())
}

/// Where the vocals are between two times (seconds), as rekordbox shows them over its
/// waveforms: a blue band, the brighter the surer.
pub fn vocal_strip(p: &egui::Painter, rect: Rect, a: &Analysis, from: f64, to: f64) {
    use rekordcraft_core::vocal::{MAX, STEP_S};
    p.rect_filled(rect, 0.0, Color32::BLACK);
    let (top, bottom) = (Color32::from_rgb(0, 0x7d, 0xe1), Color32::from_rgb(0x32, 0xb4, 0xc8));
    let band = rect.with_min_y(rect.top() + 1.5).with_max_y(rect.bottom() - 0.5);
    let per_px = (to - from) / f64::from(rect.width().max(1.0));
    let mut mesh = egui::Mesh::default();
    let mut block = |x0: f32, x1: f32, level: f32| {
        if level > 0.0 {
            let i = mesh.vertices.len() as u32;
            for (x, y, c) in [(x0, band.top(), top), (x1, band.top(), top), (x0, band.bottom(), bottom), (x1, band.bottom(), bottom)] {
                mesh.colored_vertex(Pos2::new(x, y), c.gamma_multiply(level / f32::from(MAX)));
            }
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 2, i + 3);
        }
    };
    // The mean of the levels under each point; a run of equal ones is one block.
    let mean = |px: usize| {
        let t = from + px as f64 * per_px;
        let (i0, i1) = ((t / STEP_S).floor(), ((t + per_px) / STEP_S).ceil());
        if i1 <= 0.0 || t < 0.0 {
            return 0.0;
        }
        let v = a.vocal.get(i0 as usize..(i1 as usize).min(a.vocal.len())).unwrap_or_default();
        v.iter().map(|l| f32::from(*l)).sum::<f32>() / v.len().max(1) as f32
    };
    let n = rect.width().ceil().max(0.0) as usize;
    let x = |px: usize| (rect.left() + px as f32).min(rect.right());
    let (mut start, mut level) = (0, 0.0);
    for px in 0..=n {
        let l = if px < n { mean(px) } else { -1.0 };
        if l != level {
            block(x(start), x(px), level);
            (start, level) = (px, l);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// The phrases of the whole track as rekordbox shows them under the overview: a block per
/// phrase in its colour, named in capitals (shortened with "…" when the block is narrow).
pub fn phrase_strip(p: &egui::Painter, rect: Rect, a: &Analysis) {
    let Some(ph) = a.phrases.as_ref() else { return };
    if a.duration_s <= 0.0 {
        return;
    }
    let x_of = |ms: f64| rect.left() + (ms / 1000.0 / a.duration_s) as f32 * rect.width();
    let font = egui::FontId::new(rect.height() * 0.72, egui::FontFamily::Proportional);
    let names = phrase_names(p, rect);
    for (phrase, t0, t1) in ph.spans(a) {
        let block = Rect::from_min_max(Pos2::new(x_of(t0), rect.top()), Pos2::new(x_of(t1) - 1.0, rect.bottom()));
        if block.width() < 1.0 {
            continue;
        }
        p.rect_filled(block, 0.0, phrase_color(phrase.kind));
        let room = block.width() - 5.0;
        let name = phrase.label(ph.mood).to_uppercase();
        let fits = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x <= room;
        let mut text = name.clone();
        if !fits(&text) {
            let chars: Vec<char> = name.chars().collect();
            text = (0..chars.len()).rev().map(|n| format!("{}…", chars[..n].iter().collect::<String>())).find(|t| fits(t)).unwrap_or_default();
        }
        if names && !text.is_empty() && room > 4.0 {
            p.with_clip_rect(block).text(Pos2::new(block.left() + 3.0, block.center().y), egui::Align2::LEFT_CENTER, text, font.clone(), Color32::WHITE);
        }
    }
}

/// Full-track overview. Returns a seek target (seconds) when clicked or dragged.
/// A playing loop is orange; an exited one, still there for RELOOP, grey (as rekordbox).
fn loop_fill(on: bool, alpha: u8) -> Color32 {
    if on {
        Color32::from_rgba_unmultiplied(255, 170, 0, alpha)
    } else {
        Color32::from_rgba_unmultiplied(170, 170, 170, alpha)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn overview(
    ui: &mut egui::Ui,
    size: Vec2,
    a: Option<&Analysis>,
    position_s: f64,
    cues: &[Cue],
    looping: Option<(f64, f64, bool)>,
    color: WaveColor,
    wave: Option<&crate::wave::WaveData>,
) -> Option<f64> {
    let three_band = color == WaveColor::ThreeBand;
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, BG);
    let Some(a) = a.filter(|a| a.color_preview.len() >= 6 && a.duration_s > 0.0) else {
        // An empty deck stays blank, as rekordbox's.
        if wave.is_some() {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "not analyzed", egui::FontId::proportional(12.0), Color32::from_gray(90));
        }
        return None;
    };
    let dur = a.duration_s;
    let x_of = |t: f64| rect.left() + (t / dur) as f32 * rect.width();
    let cols = a.color_preview.len() / 6;
    // As rekordbox: cue flags along the top, the waveform, a grey time line at the bottom.
    let wave_rect = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 7.0), Pos2::new(rect.right(), rect.bottom() - 6.0));
    // rekordbox has only the half one for 3Band.
    let (mid, half) = base_line(wave_rect, three_band || LOOK.get().half);
    let whole = p;
    let p = whole.with_clip_rect(wave_rect.intersect(whole.clip_rect()));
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
            // RGB: the colour waveform's colours, as on the detail view (rekordbox's overview
            // is red where the bass leads, green and blue in the breaks).
            let mut c = if color == WaveColor::Rgb { rgb_span(a, t0, t0 + span) } else { overview_mix(color, rel_bands(wd, bands)) };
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
        let h = f32::from(Analysis::preview_level(c)) / 255.0 * half;
        let [r, g, b] = Analysis::preview_color(c, means);
        let mut color = Color32::from_rgb(r, g, b);
        let x = rect.left() + i as f32 * w;
        if x < played_x {
            color = color.gamma_multiply(0.45);
        }
        p.rect_filled(Rect::from_min_max(Pos2::new(x, mid - h), Pos2::new(x + w.max(1.0), mid + h)), 0.0, color);
    }
    }
    let p = whole;
    // The time line, with a tick every minute below it.
    let ty = rect.bottom() - 4.0;
    p.line_segment([Pos2::new(rect.left(), ty), Pos2::new(rect.right(), ty)], Stroke::new(2.0, Color32::from_gray(0x48)));
    let mut m = 60.0;
    while m < dur {
        let x = x_of(m);
        p.line_segment([Pos2::new(x, ty + 1.0), Pos2::new(x, ty + 3.0)], Stroke::new(1.0, Color32::from_gray(0xb0)));
        m += 60.0;
    }
    if let Some((s, e, on)) = looping {
        p.rect_filled(Rect::from_min_max(Pos2::new(x_of(s), rect.top()), Pos2::new(x_of(e), rect.bottom())), 0.0, loop_fill(on, 50));
    }
    // A mark at the very start or end reaches past the waveform.
    let marks = p.with_clip_rect(rect.expand2(Vec2::new(7.0, 0.0)).intersect(ui.clip_rect()));
    for c in flag_order(cues) {
        let x = x_of(f64::from(c.time_ms) / 1000.0);
        if let Some(col) = overview_line(c) {
            p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, ty)], Stroke::new(1.5, col));
        }
        draw_cue_flag(&marks, x, Rect::from_min_max(rect.min, Pos2::new(rect.right(), ty)), c, true, false, FlagPlace::Centred);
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
    /// Clicked without a drag.
    Click,
    /// The right button went down on it, and is held there.
    RightPressed,
    RightHeld,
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
    /// Preferences › View › Layout: phrases on the enlarged waveform (shown in GRID mode).
    pub phrases: bool,
    /// Performance mode: hot cue flags beside their lines.
    pub perf: bool,
    /// The playhead's place across the width (0.5: the middle); with `still`, where the
    /// view's position stands (0: the left edge).
    pub at: f32,
    /// MIX POINT LINK: the view stands still and the deck's position (seconds) moves across it
    /// as a thin line, with the bar counter in the middle (rekordbox).
    pub still: Option<f64>,
    /// Without the beat grid (MIX POINT LINK's setting).
    pub no_beats: bool,
    /// Click on the waveform for PLAY and CUE.
    pub clicks: bool,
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
    looping: Option<(f64, f64, bool)>,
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
        return DetailInput::None;
    };
    let px_per_s = rect.width() / visible_s;
    // The view moves in whole physical pixels, as the players' screens do. Moved by fractions,
    // the 1-pixel columns, grid lines and markers land differently on the pixels every frame and
    // shimmer; worst at Windows' 125 % and 150 % scaling, where a point is not a whole pixel.
    let ppp = ui.ctx().pixels_per_point();
    let step = 1.0 / f64::from(px_per_s * ppp);
    // The counter needs the exact position: rounded to just before a beat it would count it as
    // not reached, and show nothing at the first one.
    let count_s = grid.still.unwrap_or(position_s);
    let position_s = (position_s / step).round() * step;
    let x_of = |t: f64| rect.left() + rect.width() * grid.at + ((t - position_s) as f32) * px_per_s;
    let mid = rect.center().y;
    let half = rect.height() / 2.0 - 3.0;

    // Waveform columns: one per pixel, using the loudest detail column under it.
    let cols_per_px = WAVE_FPS as f32 / px_per_s;
    let start_t = position_s - f64::from(visible_s * grid.at);
    let tb = &a.three_band;
    if let Some(wd) = wave.filter(|_| !three_band) {
        signal(&p, rect, mid, half, wd, a, start_t, visible_s, color, ppp);
    } else if !three_band {
        // Until the audio is loaded: the stored 150/s waveform.
        data_columns(&p, rect, mid, half, a, start_t, visible_s, color);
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

    // Phrases (Preferences › View › Layout), as rekordbox shows them: a band along the bottom
    // in the colour of each phrase, named in capitals at its start (kept in view while it scrolls).
    if let Some(ph) = a.phrases.as_ref().filter(|_| grid.phrases) {
        let h = (rect.height() * 0.12).clamp(9.0, 16.0);
        let font = egui::FontId::proportional(h * 0.75);
        let names = phrase_names(&p, Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - h), rect.max));
        for (phrase, t0, t1) in ph.spans(a) {
            let (x0, x1) = (x_of(t0 / 1000.0), x_of(t1 / 1000.0));
            if x1 < rect.left() || x0 > rect.right() {
                continue;
            }
            let band = Rect::from_min_max(Pos2::new(x0, rect.bottom() - h), Pos2::new(x1, rect.bottom()));
            p.rect_filled(band, 0.0, phrase_color(phrase.kind));
            if !names {
                continue;
            }
            let tx = x0.max(rect.left()).min(x1 - 50.0).max(x0) + 4.0;
            p.with_clip_rect(band).text(Pos2::new(tx, band.center().y), egui::Align2::LEFT_CENTER, phrase.label(ph.mood).to_uppercase(), font.clone(), Color32::WHITE);
        }
    }

    // The beat grid. While it is edited: a blue line on every beat with small marks at the
    // edges, red with triangles on every bar.
    for b in a.beats.iter().filter(|_| !grid.no_beats) {
        let x = x_of(f64::from(b.time_ms) / 1000.0);
        if x < rect.left() || x > rect.right() {
            continue;
        }
        let down = b.number == 1;
        if !grid.editing {
            // As rekordbox in both modes: a grey line with small grey triangles on every
            // beat, a white one with red triangles on every bar.
            // Zoomed far out (MIX POINT LINK's panel) the beats keep only their marks.
            let wide = visible_s > 40.0;
            let (line, mark, w) = if down { (Color32::from_gray(0xe8), Color32::from_rgb(0xe8, 0x2a, 0x2a), if wide { 1.0 } else { 1.6 }) } else { (Color32::from_gray(0x80), Color32::from_gray(0x80), 1.0) };
            if down || !wide {
                p.line_segment([Pos2::new(x, rect.top() + 3.0), Pos2::new(x, rect.bottom() - 3.0)], Stroke::new(w, line));
            }
            let t = if down { 4.0 } else { 3.0 };
            for (y, dy) in [(rect.top(), t * 1.2), (rect.bottom(), -t * 1.2)] {
                p.add(egui::Shape::convex_polygon(vec![Pos2::new(x - t, y), Pos2::new(x + t, y), Pos2::new(x, y + dy)], mark, Stroke::NONE));
            }
            continue;
        }
        let c = if down { Color32::from_rgb(0xe0, 0x30, 0x30) } else { Color32::from_rgb(0x6c, 0xa8, 0xe0) };
        p.line_segment([Pos2::new(x, rect.top() + 3.0), Pos2::new(x, rect.bottom() - 3.0)], Stroke::new(1.0, c.gamma_multiply(0.95)));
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
    if let Some((s, e, on)) = looping {
        p.rect_filled(Rect::from_min_max(Pos2::new(x_of(s).max(rect.left()), rect.top()), Pos2::new(x_of(e).min(rect.right()), rect.bottom())), 0.0, loop_fill(on, 45));
    }
    let place = if grid.perf { FlagPlace::Right } else { FlagPlace::Rows };
    for c in flag_order(cues) {
        let x = x_of(f64::from(c.time_ms) / 1000.0);
        if let Some(end) = c.loop_end_ms {
            let xe = x_of(f64::from(end) / 1000.0);
            let color = cue_color(c);
            p.rect_filled(Rect::from_min_max(Pos2::new(x, rect.bottom() - 4.0), Pos2::new(xe, rect.bottom())), 0.0, color.gamma_multiply(0.7));
        }
        if x >= rect.left() - 12.0 && x <= rect.right() + 7.0 {
            draw_cue_flag(&p, x, rect, c, half_of != Some(Half::Bottom), true, place);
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
    let cx = rect.left() + rect.width() * grid.at;
    if let Some(t) = grid.still {
        let x = x_of(t);
        if rect.x_range().contains(x) {
            p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0, Color32::from_gray(0xa0)));
        }
    } else {
        // In 2 PLAYER the painter is clipped to this deck's half, so each deck draws its own.
        p.line_segment([Pos2::new(cx, rect.top()), Pos2::new(cx, rect.bottom())], Stroke::new(1.0, PLAYHEAD));
    }
    // The bar counter by the playhead (deck B: at the bottom).
    if let Some(text) = grid.count.text(a, cues, count_s) {
        let (pos, align) = match half_of {
            _ if grid.still.is_some() => (Pos2::new(rect.center().x, rect.top() + 1.0), egui::Align2::CENTER_TOP),
            Some(Half::Bottom) => (Pos2::new(cx - 7.0, rect.bottom() - 1.0), egui::Align2::RIGHT_BOTTOM),
            _ => (Pos2::new(cx - 7.0, rect.top() + 1.0), egui::Align2::RIGHT_TOP),
        };
        p.text(
            pos,
            align,
            text,
            crate::theme::bold(13.0),
            Color32::from_rgb(0x2a, 0x7d, 0xff),
        );
    }

    if let Some(click) = click_on(&resp).filter(|_| grid.clicks && !grid.editing) {
        return click;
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

/// Click on the waveform for PLAY and CUE: a click, or the right button on it. Dragging with
/// the left button still moves the waveform.
fn click_on(resp: &egui::Response) -> Option<DetailInput> {
    let (pressed, held, left) = resp.ctx.input(|i| (i.pointer.secondary_pressed(), i.pointer.secondary_down(), i.pointer.primary_down()));
    if held && !left && resp.is_pointer_button_down_on() {
        Some(if pressed { DetailInput::RightPressed } else { DetailInput::RightHeld })
    } else {
        resp.clicked().then_some(DetailInput::Click)
    }
}

/// One lane of rekordbox's Vertical layouts: the track runs top to bottom (what is coming
/// below the playhead, which sits in the middle), the waveform mirrored across the lane from
/// the stored 150/s data. Beats are grey lines with grey marks at the edges, bars white with
/// red marks, the cue point an orange mark on the left, memory cues red marks on the right and
/// hot cues their lettered tags on the right, as rekordbox's.
#[allow(clippy::too_many_arguments)]
pub fn vertical(ui: &mut egui::Ui, rect: Rect, id: egui::Id, a: Option<&Analysis>, position_s: f64, visible_s: f32, cues: &[Cue], cue_point_s: Option<f64>, looping: Option<(f64, f64, bool)>, color: WaveColor, clicks: bool) -> DetailInput {
    let resp = ui.interact(rect, id, egui::Sense::click_and_drag());
    let p = ui.painter_at(rect);
    let Some(a) = a.filter(|a| !a.color_detail.is_empty()) else {
        return DetailInput::None;
    };
    let px_per_s = rect.height() / visible_s;
    let ppp = ui.ctx().pixels_per_point();
    // Moved in whole physical pixels, so rows do not shimmer (as the horizontal close-up).
    let step = 1.0 / f64::from(px_per_s * ppp);
    let position_s = (position_s / step).round() * step;
    let mid_y = rect.center().y;
    let y_of = |t: f64| mid_y + ((t - position_s) as f32) * px_per_s;
    let cx = rect.center().x;
    let half = rect.width() / 2.0 - 1.0;
    let fps = f64::from(WAVE_FPS);
    let start_t = position_s - f64::from(visible_s / 2.0);
    let row = 1.0 / ppp;
    let span = f64::from(row / px_per_s).max(1.0 / fps);
    let tb = &a.three_band;
    let mut mesh = egui::Mesh::default();
    // Rows of the BLUE / RGB waveform, filled in after the loop: a row lower than both
    // neighbours is raised to their mean, so the shape is solid as rekordbox's.
    let mut rows: Vec<(f32, f32, f32, Color32)> = Vec::new();
    for k in (start_t / span).floor() as i64..=((start_t + f64::from(visible_s)) / span).ceil() as i64 {
        let t0 = k as f64 * span;
        let i0 = (t0 * fps).floor();
        if i0 < 0.0 {
            continue;
        }
        let i0 = i0 as usize;
        let (y0, y1) = (y_of(t0), y_of(t0 + span).max(y_of(t0) + row));
        if color == WaveColor::ThreeBand && tb.len() >= 3 {
            let n = tb.len() / 3;
            if i0 >= n {
                continue;
            }
            let i1 = (((t0 + span) * fps).floor() as usize).clamp(i0 + 1, n);
            let mut b = [0f32; 3];
            for i in i0..i1 {
                for (j, v) in b.iter_mut().enumerate() {
                    *v = v.max(f32::from(tb[i * 3 + j]) / 127.0);
                }
            }
            for (j, c) in [(0usize, LOW), (1, MID), (2, HIGH)] {
                let w = b[j] * half * [0.95, 0.75, 0.5][j];
                if w > 0.0 {
                    mesh.add_colored_rect(Rect::from_min_max(Pos2::new(cx - w, y0), Pos2::new(cx + w, y1)), c);
                }
            }
            continue;
        }
        let n = if color == WaveColor::Blue { a.detail.len() } else { a.color_detail.len() };
        if i0 >= n {
            continue;
        }
        let i1 = (((t0 + span) * fps).floor() as usize).clamp(i0 + 1, n);
        let (h, c) = if color == WaveColor::Blue {
            let byte = *a.detail[i0..i1].iter().max_by_key(|b| *b & 31).unwrap();
            let (h, white) = mono(byte);
            (drawn((h * 31.0).round() as u16), band_mix(WaveColor::Blue, white_rel(white)))
        } else {
            let word = *a.color_detail[i0..i1].iter().max_by_key(|w| (*w >> 2) & 31).unwrap();
            (drawn((word >> 2) & 31), rgb_of(word))
        };
        rows.push((y0, y1, h / 0.75 * half, c));
    }
    for j in 0..rows.len() {
        let (y0, y1, mut w, c) = rows[j];
        if j > 0 && j + 1 < rows.len() {
            w = w.max(0.5 * (rows[j - 1].2 + rows[j + 1].2));
        }
        if w > 0.0 {
            mesh.add_colored_rect(Rect::from_min_max(Pos2::new(cx - w, y0), Pos2::new(cx + w, y1)), c);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    if let Some((s, e, on)) = looping {
        p.rect_filled(Rect::from_min_max(Pos2::new(rect.left(), y_of(s).max(rect.top())), Pos2::new(rect.right(), y_of(e).min(rect.bottom()))), 0.0, loop_fill(on, 45));
    }
    // The grid: beats grey, bars white, each with marks at both edges pointing in.
    for b in &a.beats {
        let y = y_of(f64::from(b.time_ms) / 1000.0);
        if y < rect.top() - 4.0 || y > rect.bottom() + 4.0 {
            continue;
        }
        let down = b.number == 1;
        let (line, mark, w) = if down { (Color32::from_gray(0xe8), Color32::from_rgb(0xe8, 0x2a, 0x2a), 1.4) } else { (Color32::from_gray(0x80), Color32::from_gray(0x80), 1.0) };
        p.line_segment([Pos2::new(rect.left() + 2.0, y), Pos2::new(rect.right() - 2.0, y)], Stroke::new(w, line));
        let t = if down { 3.0 } else { 2.2 };
        for (x, dx) in [(rect.left(), t * 1.3), (rect.right(), -t * 1.3)] {
            p.add(egui::Shape::convex_polygon(vec![Pos2::new(x, y - t), Pos2::new(x, y + t), Pos2::new(x + dx, y)], mark, Stroke::NONE));
        }
    }
    let mark = (rect.width() * 0.16).clamp(4.0, 8.0);
    for c in cues {
        let y = y_of(f64::from(c.time_ms) / 1000.0);
        if y < rect.top() - 12.0 || y > rect.bottom() + 12.0 {
            continue;
        }
        let x = rect.right();
        if c.hot_cue > 0 {
            let r = Rect::from_min_size(Pos2::new(x - 9.0, y - 5.0), Vec2::new(9.0, 10.0));
            p.rect_filled(r, 1.0, cue_color(c));
            p.text(r.center(), egui::Align2::CENTER_CENTER, hot_cue_letter(c.hot_cue).to_string(), egui::FontId::monospace(8.0), Color32::BLACK);
        } else {
            p.add(egui::Shape::convex_polygon(vec![Pos2::new(x, y - mark), Pos2::new(x, y + mark), Pos2::new(x - mark * 1.1, y)], cue_color(c), Stroke::NONE));
        }
    }
    if let Some(cp) = cue_point_s {
        let y = y_of(cp);
        let m = mark * 0.75;
        p.add(egui::Shape::convex_polygon(vec![Pos2::new(rect.left(), y - m), Pos2::new(rect.left(), y + m), Pos2::new(rect.left() + m * 1.3, y)], Color32::from_rgb(0xff, 0xa0, 0x00), Stroke::NONE));
    }
    if let Some(click) = click_on(&resp).filter(|_| clicks) {
        return click;
    }
    // Grab and drag like a platter: dragging up moves forward in the track.
    if resp.drag_started() {
        return DetailInput::ScrubStart;
    }
    if resp.drag_stopped() {
        return DetailInput::ScrubEnd;
    }
    if resp.dragged() {
        let dy = resp.drag_delta().y;
        return if dy != 0.0 { DetailInput::ScrubBy(-f64::from(dy / px_per_s)) } else { DetailInput::None };
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.5 {
            return DetailInput::Zoom(if scroll > 0.0 { 0.9 } else { 1.0 / 0.9 });
        }
    }
    DetailInput::None
}

/// The bar counter's text for a deck (rekordbox's Beat Count Display).
pub fn count_text(count: BeatCount, a: &Analysis, cues: &[Cue], position_s: f64) -> Option<String> {
    count.text(a, cues, position_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_cues_take_the_chosen_colours_and_loops_stay_amber() {
        let mut cue = Cue::point(1, 0);
        assert_eq!((cue_color(&cue), cue_color(&Cue::point(0, 0))), (Color32::from_rgb(0x2c, 0xd8, 0x2c), MEMORY));
        set_look(Look { hot_cue: HotCueColor::Colorful, ..Default::default() });
        assert_eq!(cue_color(&cue), Color32::from_rgb(0xff, 0x37, 0x6f));
        assert_eq!(hot_cue_color(9), hot_cue_color(1), "I as A");
        cue.loop_end_ms = Some(1000);
        assert_eq!(cue_color(&cue), HOT_LOOP);
        // A colour of its own goes before all of these.
        cue.color = 42;
        assert_eq!(cue_color(&cue), Color32::from_rgb(0xe6, 0x28, 0x28));
        assert_eq!(cue_color(&Cue { color: 7, ..Cue::point(0, 0) }), crate::theme::track_color(7));
        assert_ne!(HotCueColor::Cdj.color(9), HotCueColor::Cdj.color(8));
    }

    #[test]
    fn the_waveform_plays_on_a_click_and_cues_on_the_right_button_when_set() {
        use egui::{Event, PointerButton};
        let a = Analysis { color_detail: vec![0xffff; 1500], detail: vec![31; 1500], duration_s: 10.0, ..Default::default() };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        let at = rect.center();
        for lane in [false, true] {
            // What each frame gives for these presses and releases.
            let run = |clicks: bool, button: PointerButton| {
                let ctx = egui::Context::default();
                let mut got = String::new();
                for (k, down) in [None, Some(true), None, Some(false), None].into_iter().enumerate() {
                    let mut events = vec![Event::PointerMoved(at)];
                    events.extend(down.map(|pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }));
                    let input = egui::RawInput { screen_rect: Some(rect), time: Some(k as f64 * 0.02), events, ..Default::default() };
                    ctx.run_ui(input, |ui| {
                        let input = if lane {
                            vertical(ui, rect, egui::Id::unique("lane"), Some(&a), 1.0, 4.0, &[], None, None, WaveColor::Rgb, clicks)
                        } else {
                            let grid = GridView { editing: false, marker: None, area: Some((rect, Half::Top)), count: BeatCount::Position, phrases: false, perf: false, at: 0.5, still: None, no_beats: false, clicks };
                            detail(ui, rect.size(), Some(&a), 1.0, 4.0, &[], None, None, WaveColor::Rgb, &grid, None)
                        };
                        got.push(match input {
                            DetailInput::Click => 'c',
                            DetailInput::RightPressed => 'P',
                            DetailInput::RightHeld => 'h',
                            _ => '.',
                        });
                    }).textures_delta.clear();
                }
                got
            };
            let at = if lane { "a lane" } else { "the enlarged waveform" };
            assert_eq!(run(true, PointerButton::Primary), "...c.", "{at}");
            assert_eq!(run(true, PointerButton::Secondary), ".Ph..", "{at}");
            assert!(![PointerButton::Primary, PointerButton::Secondary].iter().any(|b| run(false, *b).contains(['c', 'P', 'h'])), "off: {at}");
        }
    }

    /// The tops and bottoms of what a list preview draws, by its vertices.
    fn thumb_extent(half: bool, color: WaveColor) -> (Rect, Rect) {
        use rekordcraft_core::analysis::{THUMB_COLS, THUMB_STRIDE};
        set_look(Look { half, ..Default::default() });
        let r = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(200.0, 20.0));
        let ctx = egui::Context::default();
        let out = ctx.run_ui(Default::default(), |ui| list_thumb(ui.painter(), r, &[200; THUMB_COLS * THUMB_STRIDE], color));
        let mesh = out.shapes.iter().find_map(|s| match &s.shape { egui::Shape::Mesh(m) => Some((m.calc_bounds(), s.clip_rect)), _ => None }).expect("a waveform");
        (mesh.0, mesh.1)
    }

    #[test]
    fn a_half_waveform_stands_on_the_bottom_and_is_twice_as_high() {
        for color in [WaveColor::Rgb, WaveColor::Blue] {
            let (full, _) = thumb_extent(false, color);
            let (half, clip) = thumb_extent(true, color);
            assert!((full.center().y - 20.0).abs() < 0.1, "{color:?}: mirrored about the middle");
            assert!((half.center().y - 30.0).abs() < 0.1 && (half.height() - 2.0 * full.height()).abs() < 0.1, "{color:?}: {half:?}");
            assert!(clip.bottom() <= 30.0, "nothing under the edge");
        }
    }

    #[test]
    fn only_the_active_loop_draws_a_line_through_the_overview_as_rekordbox() {
        let mut c = Cue::point(0, 69_256);
        assert_eq!(overview_line(&c), None);
        c.loop_end_ms = Some(71_100);
        assert_eq!(overview_line(&c), None);
        c.active_loop = true;
        assert_eq!(overview_line(&c), Some(MEMORY));
        let mut hot = Cue::point(1, 1_000);
        hot.loop_end_ms = Some(2_000);
        assert_eq!(overview_line(&hot), None);
    }

    #[test]
    fn export_wave_shows_the_counter_grey_beats_and_centred_flags() {
        use rekordcraft_core::analysis::Beat;
        let a = Analysis {
            duration_s: 60.0,
            color_detail: vec![0; 9000],
            beats: (0..100).map(|i| Beat { number: (i % 4) as u16 + 1, tempo: 11_700, time_ms: 74 + i * 513 }).collect(),
            ..Default::default()
        };
        let cues = [Cue::point(1, 74), Cue::point(0, 74)];
        let ctx = egui::Context::default();
        let draw = |at: f64| {
            let grid = GridView { editing: false, marker: None, area: None, count: BeatCount::Position, phrases: false, perf: false, at: 0.5, still: None, no_beats: false, clicks: false };
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(820.0, 200.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                // 40 pixels a second: 74 ms is rounded to 75, 587 ms down to 575.
                detail(ui, Vec2::new(800.0, 130.0), Some(&a), at, 20.0, &cues, None, None, WaveColor::Rgb, &grid, None);
            });
            out.textures_delta.clear();
            out.shapes
        };
        let text = |shapes: &[egui::epaint::ClippedShape], s: &str| {
            shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == s => Some(t.visual_bounding_rect()),
                _ => None,
            })
        };
        let shapes = draw(0.074);
        assert!(text(&shapes, "1.1Bars").is_some(), "paused on the first beat");
        assert!(text(&draw(0.587), "1.2Bars").is_some(), "paused on the second beat");
        assert!(text(&draw(0.0), "0.4Bars").is_some(), "before the first beat");
        let lines: Vec<(f32, Color32)> = shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::LineSegment { points, stroke } if points[0].x == points[1].x => Some((points[0].x, stroke.color)),
                _ => None,
            })
            .collect();
        assert!(lines.iter().any(|l| l.1 == Color32::from_gray(0x80)));
        assert!(!lines.iter().any(|l| l.1.b() > l.1.r()), "no blue beat lines");
        // The flag is centred on the cue's own line.
        let x = lines.iter().find(|l| l.1 == hot_cue_color(1).gamma_multiply(0.7)).expect("the cue's line").0;
        let flag = text(&shapes, "A").expect("the flag's letter");
        assert!((flag.center().x - x).abs() < 1.0, "{flag:?} on {x}");
    }
}

#[test]
fn a_vocal_strip_covers_only_the_vocals_and_nothing_outside_the_track() {
    let step = rekordcraft_core::vocal::STEP_S;
    let mut vocal = vec![0; 100];
    vocal[40..60].fill(4);
    let a = Analysis { vocal, ..Default::default() };
    let ctx = egui::Context::default();
    let drawn = |from: f64, to: f64| {
        let mut out = ctx.run_ui(Default::default(), |ui| vocal_strip(ui.painter(), Rect::from_min_size(Pos2::new(10.0, 0.0), Vec2::new(100.0, VOCAL_H)), &a, from * step, to * step));
        out.textures_delta.clear();
        let v = out.shapes.into_iter().filter_map(|s| if let egui::Shape::Mesh(m) = s.shape { Some(m) } else { None }).flat_map(|m| m.vertices.iter().map(|v| v.pos.x).collect::<Vec<_>>());
        v.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)))
    };
    let near = |(lo, hi): (f32, f32), want: (f32, f32)| assert!((lo - want.0).abs() <= 1.0 && (hi - want.1).abs() <= 1.0, "{lo} {hi}, not {want:?}");
    near(drawn(0.0, 100.0), (50.0, 70.0));
    // Enlarged, from before the track's start and past its end.
    near(drawn(-50.0, 50.0), (100.0, 110.0));
    near(drawn(50.0, 150.0), (10.0, 20.0));
    assert_eq!(drawn(60.0, 300.0), (f32::MAX, f32::MIN));
}
