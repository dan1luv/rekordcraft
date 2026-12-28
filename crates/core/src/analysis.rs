//! Audio analysis: decoding, waveforms in the player formats, tempo and beat grid.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::{FORMAT_ID_AIFF, FORMAT_ID_CAF, FORMAT_ID_WAVE};
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Waveform frames per second in the detailed waveforms (fixed by the player format).
pub const WAVE_FPS: u32 = 150;
/// Onset-envelope rate used for tempo detection.
const ONSET_FPS: u32 = 600;
const SUB: u32 = ONSET_FPS / WAVE_FPS;
/// Approximate sample rate of the signal used for key detection.
const KEY_RATE: f32 = 11_025.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Beat {
    /// Position in the bar, 1–4.
    pub number: u16,
    /// BPM × 100.
    pub tempo: u16,
    pub time_ms: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Analysis {
    pub duration_s: f64,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub bpm: f32,
    pub beats: Vec<Beat>,
    /// 400 columns, `height(5) | whiteness(3) << 5`.
    pub preview: Vec<u8>,
    /// 100 columns, height 0–15.
    pub tiny_preview: Vec<u8>,
    /// 150 columns per second, same byte format as `preview`.
    pub detail: Vec<u8>,
    /// 150 columns per second, `r(3) g(3) b(3) height(5) 00`.
    pub color_detail: Vec<u16>,
    /// 1200 columns × 6 bytes.
    pub color_preview: Vec<u8>,
    /// Detected key in classic notation (`Am`, `F#`), if any.
    #[serde(default)]
    pub key: Option<String>,
    /// 3-band detail waveform: 150 columns per second, bytes `low, mid, high` (0–127).
    #[serde(default)]
    pub three_band: Vec<u8>,
    /// 3-band preview: 1200 columns × `low, mid, high`, each band normalised on its own.
    #[serde(default)]
    pub three_band_preview: Vec<u8>,
    /// Phrase analysis (Intro, Up, Down, Chorus, Outro …) on the beat grid.
    #[serde(default)]
    pub phrases: Option<crate::phrase::Phrases>,
    /// Timeline the analysis was made on: 0 = MP3s trimmed of their encoder delay (before
    /// v0.7), 1 = rekordbox's timeline ([`TIMELINE`]).
    #[serde(default)]
    pub timeline: u8,
    /// Version of the detail waveforms (`detail`, `color_detail`): 0 = before they were fitted
    /// to rekordbox's, [`WAVE`] = current. Older ones are recomputed from the audio.
    #[serde(default)]
    pub wave: u8,
    /// Low, mid and high gain of the 3-band waveforms in percent (`PWVC`), as rekordbox
    /// computes it; `None` in analyses made before [`WAVE`] 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wave_gain: Option<[u16; 3]>,
    /// Auto gain in dB ([`crate::loudness`]); `None` in analyses made before it was measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_gain: Option<f32>,
    /// Where the vocals are ([`crate::vocal`]): a level of 0–4 per step; empty when the track
    /// was not analysed for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vocal: Vec<u8>,
}

/// The current [`Analysis::timeline`].
pub const TIMELINE: u8 = 1;

/// The current [`Analysis::wave`]: 3 = every waveform computed as rekordbox computes it
/// ([`crate::wave_creator`]).
pub const WAVE: u8 = 3;

/// Columns of [`Analysis::list_thumb`].
pub const THUMB_COLS: usize = 200;
/// Bytes per column of [`Analysis::list_thumb`].
pub const THUMB_STRIDE: usize = 9 + 4 * THUMB_SHADES;
/// Samples from the centre to one edge of the mirrored RGB preview.
pub const THUMB_SHADES: usize = 6;

impl Analysis {
    /// The grid's tempo as rekordbox shows it: the tempo stored with the beats (the most
    /// common one), else the average over the grid, else the analysed BPM. Not the beat
    /// spacing, whose whole milliseconds would show 151.13 for a 151.00 grid.
    pub fn grid_bpm(&self) -> f64 {
        let mut count = std::collections::HashMap::<u16, usize>::new();
        for b in self.beats.iter().filter(|b| b.tempo > 0) {
            *count.entry(b.tempo).or_default() += 1;
        }
        if let Some((t, _)) = count.into_iter().max_by_key(|(t, n)| (*n, *t)) {
            return f64::from(t) / 100.0;
        }
        match (self.beats.first(), self.beats.last()) {
            (Some(a), Some(b)) if b.time_ms > a.time_ms => 60_000.0 * (self.beats.len() - 1) as f64 / f64::from(b.time_ms - a.time_ms),
            _ => f64::from(self.bpm),
        }
    }

    /// Time of the first downbeat (beat number 1), or the first beat.
    /// Move the waveforms of an analysis made on the old timeline `lead_s` seconds later.
    /// The grid stays: grids from rekordbox were on its timeline already, and a detected
    /// one is better detected again.
    pub fn move_to_timeline(&mut self, lead_s: f64) {
        let n = (lead_s * f64::from(WAVE_FPS)).round() as usize;
        if n > 0 {
            self.detail.splice(0..0, std::iter::repeat_n(0, n));
            self.color_detail.splice(0..0, std::iter::repeat_n(0, n));
            if !self.three_band.is_empty() {
                self.three_band.splice(0..0, std::iter::repeat_n(0, 3 * n));
            }
            self.duration_s += lead_s;
        }
        self.timeline = TIMELINE;
    }

    pub fn grid_anchor_ms(&self) -> f64 {
        self.beats
            .iter()
            .find(|b| b.number == 1)
            .or(self.beats.first())
            .map(|b| f64::from(b.time_ms))
            .unwrap_or(0.0)
    }

    /// Rebuild the beat grid at one tempo so that a downbeat falls on `anchor_ms`.
    pub fn regrid(&mut self, anchor_ms: f64, bpm: f32) {
        self.set_sections(&[GridSection { start_ms: anchor_ms, bpm, number: 1 }]);
    }

    /// Move the whole grid by `delta_ms`.
    pub fn shift_grid(&mut self, delta_ms: f64) {
        self.edit_sections(|s| shift_sections(s, 0, delta_ms));
    }

    /// Make the beat nearest to `time_ms` a downbeat (and snap the grid to it).
    pub fn set_downbeat_at(&mut self, time_ms: f64) {
        let nearest = self.snap_to_beat(time_ms);
        self.edit_sections(|s| {
            let k = section_at(s, nearest);
            set_downbeat(s, k, nearest);
        });
    }

    /// The grid as tempo sections. A new section starts wherever the tempo changes or the
    /// beats stop following the previous section (a shifted or re-numbered part).
    pub fn sections(&self) -> Vec<GridSection> {
        let mut out: Vec<GridSection> = Vec::new();
        let mut count = 0i64;
        for b in &self.beats {
            let t = f64::from(b.time_ms);
            let bpm = f32::from(b.tempo) / 100.0;
            let fits = out.last().is_some_and(|s| {
                let expect = s.start_ms + count as f64 * s.period_ms();
                (s.bpm - bpm).abs() < 0.005 && (t - expect).abs() <= 2.0 && b.number == s.number_of(count)
            });
            if fits {
                count += 1;
            } else {
                out.push(GridSection { start_ms: t, bpm, number: b.number });
                count = 1;
            }
        }
        out
    }

    /// Rebuild the beats from tempo sections (sorted by start). The first section also
    /// extends back to the start of the track.
    pub fn set_sections(&mut self, secs: &[GridSection]) {
        let mut secs: Vec<GridSection> = secs.to_vec();
        secs.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));
        let duration_ms = self.duration_s * 1000.0;
        self.beats.clear();
        for (k, s) in secs.iter().enumerate() {
            let s = GridSection { bpm: round_bpm(s.bpm), ..*s };
            let period = s.period_ms();
            let end = secs.get(k + 1).map_or(duration_ms, |n| n.start_ms - period * 0.5).min(duration_ms);
            let tempo = (s.bpm * 100.0).round() as u16;
            let mut i: i64 = if k == 0 { -(s.start_ms / period).floor() as i64 } else { 0 };
            loop {
                let t = s.start_ms + i as f64 * period;
                if t >= end {
                    break;
                }
                if t >= 0.0 && self.beats.last().is_none_or(|b| f64::from(b.time_ms) < t.round()) {
                    self.beats.push(Beat { number: s.number_of(i), tempo, time_ms: t.round() as u32 });
                }
                i += 1;
            }
        }
        if let Some(s) = secs.first() {
            self.bpm = round_bpm(s.bpm);
        }
        // Phrases sit on bars, so they follow the grid.
        self.phrases = detect_phrases(self);
    }

    /// Edit the grid as sections and rebuild the beats.
    pub fn edit_sections(&mut self, f: impl FnOnce(&mut Vec<GridSection>)) {
        let mut secs = self.sections();
        if secs.is_empty() {
            secs.push(GridSection { start_ms: 0.0, bpm: if self.bpm > 0.0 { self.bpm } else { 120.0 }, number: 1 });
        }
        f(&mut secs);
        self.set_sections(&secs);
    }

    /// The level of one colour-preview (PWV4) column, 0–255: its upper peak plus the size of
    /// its lower one. The lower peak is signed, so a quiet column has it close to 0xff; read
    /// unsigned, quiet would look loud.
    pub fn preview_level(c: &[u8]) -> u8 {
        (u16::from(c[0]) + u16::from((c[1] as i8).unsigned_abs())).min(255) as u8
    }

    /// Mean low, mid and high energy of the colour preview, for normalising its colours.
    pub fn band_means(&self) -> [f32; 3] {
        let mut m = [0f32; 3];
        let mut n = 0f32;
        for c in self.color_preview.as_chunks::<6>().0.iter().filter(|c| Self::preview_level(&c[..]) > 8) {
            for k in 0..3 {
                m[k] += f32::from(c[3 + k]);
            }
            n += 1.0;
        }
        m.map(|x| (x / n.max(1.0)).max(1.0))
    }

    /// Display colour of one colour-preview column: each band against its own track-wide
    /// mean, so the colour shows where the sound changes (bass red, mids green, highs blue)
    /// instead of bass always winning.
    pub fn preview_color(c: &[u8], means: [f32; 3]) -> [u8; 3] {
        let v = [f32::from(c[3]) / means[0], f32::from(c[4]) / means[1], f32::from(c[5]) / means[2]];
        let top = v[0].max(v[1]).max(v[2]).max(0.01);
        let ch = |x: f32| (10.0 + 245.0 * (x / top).powf(3.0)) as u8;
        [ch(v[0]), ch(v[1]), ch(v[2])]
    }

    /// A small waveform for track lists, in every colour mode: [`THUMB_COLS`] columns ×
    /// `height, low, mid, high` (RGB: mean PWV4 band peaks), `height, whiteness` (BLUE, from `preview`, height 0–31,
    /// whiteness 0–7) and `low, mid, high` (3Band, 0–255 against the loudest; all zero when
    /// the analysis has no 3-band data), followed by the premultiplied RGBA profile.
    pub fn list_thumb(&self) -> Vec<u8> {
        const N: usize = THUMB_COLS;
        let cols = self.color_preview.len() / 6;
        if cols == 0 {
            return Vec::new();
        }
        let range = |i: usize, cols: usize| (i * cols / N, ((i + 1) * cols / N).max(i * cols / N + 1).min(cols));
        let tb = &self.three_band_preview;
        let tb_cols = tb.len() / 3;
        let tb_top = f32::from(tb.iter().copied().max().unwrap_or(0)).max(1.0);
        let band_peak = |c: &[u8; 6]| c[3].max(c[4]).max(c[5]);
        let peak = self.color_preview.as_chunks::<6>().0.iter().map(band_peak).max().unwrap_or(0).max(1);
        let mut out = Vec::with_capacity(N * THUMB_STRIDE);
        for i in 0..N {
            let (a, b) = range(i, cols);
            // PWV4 starts with signed upper and lower peaks. A quiet negative
            // peak is close to 0xff. Reading it unsigned reverses the dynamics.
            let mut sum = [0u32; 4];
            let mut shades = [[0.0; 4]; THUMB_SHADES];
            for c in self.color_preview[a * 6..b * 6].as_chunks::<6>().0 {
                let span = u32::from(Self::preview_level(c));
                // Emphasise the bass envelope while retaining treble-only attacks.
                sum[0] += (span + 4 * u32::from(c[2])) / 3;
                // Rasterise each PWV4 sample before shrinking it horizontally.
                // Brief transients then leave faint edges instead of collapsing
                // to the same solid shape as a sustained, quieter passage.
                let level = f32::from(band_peak(c));
                let height = 0.7 + (THUMB_SHADES as f32 - 0.2) * level / f32::from(peak);
                let rgb = if level < 2.0 {
                    [105.0; 3]
                } else {
                    [c[3], c[4], c[5]].map(|v| 20.0 + 230.0 * f32::from(v) / level)
                };
                for (j, shade) in shades.iter_mut().enumerate() {
                    let coverage = (height - j as f32).clamp(0.0, 1.0);
                    let intensity = coverage * (1.0 - 0.52 * j as f32 / height);
                    for k in 0..3 {
                        shade[k] += intensity * rgb[k];
                    }
                    shade[3] += intensity * 255.0;
                }
                for k in 1..4 {
                    sum[k] += u32::from(c[k + 2]);
                }
            }
            out.extend(sum.map(|v| (v / (b - a) as u32).min(255) as u8));
            // BLUE: the tallest column of the mono preview, and its mean whiteness.
            let (mut bh, mut white, mut wn) = (0u8, 0f32, 0f32);
            if !self.preview.is_empty() {
                let (a, b) = range(i, self.preview.len());
                for &byte in &self.preview[a..b] {
                    bh = bh.max(byte & 31);
                    white += f32::from(byte >> 5);
                    wn += 1.0;
                }
            }
            out.extend_from_slice(&[bh, (white / wn.max(1.0)).round() as u8]);
            // 3Band: each band's peak over the span.
            let mut band = [0u8; 3];
            if tb_cols > 0 {
                let (a, b) = range(i, tb_cols);
                for c in tb[a * 3..b * 3].as_chunks::<3>().0 {
                    for k in 0..3 {
                        band[k] = band[k].max((f32::from(c[k]) / tb_top * 255.0) as u8);
                    }
                }
            }
            out.extend_from_slice(&band);
            out.extend(shades.into_iter().flatten().map(|v| (v / (b - a) as f32).round() as u8));
        }
        out
    }

    /// Tempo at `time_ms`.
    pub fn bpm_at(&self, time_ms: f64) -> f32 {
        let i = self.beats.partition_point(|b| f64::from(b.time_ms) <= time_ms);
        self.beats.get(i.saturating_sub(1)).map_or(self.bpm, |b| f32::from(b.tempo) / 100.0)
    }

    /// Bar and beat at `time_ms`, counted from the first downbeat as bar 1 (`(1, 1)` there).
    /// Before the first beat the grid is carried on backwards at its tempo.
    pub fn bar_beat_at(&self, time_ms: f64) -> Option<(i64, u16)> {
        let i = self.beats.partition_point(|b| f64::from(b.time_ms) <= time_ms + 0.5);
        if i == 0 {
            let first = self.beats.first().filter(|b| b.tempo > 0)?;
            let first_down = self.beats.iter().position(|b| b.number == 1)? as i64;
            let before = ((f64::from(first.time_ms) - time_ms - 0.5) * f64::from(first.tempo) / 6_000_000.0).ceil() as i64;
            let from_down = -before - first_down;
            return Some((from_down.div_euclid(4) + 1, from_down.rem_euclid(4) as u16 + 1));
        }
        let b = self.beats.get(i.checked_sub(1)?)?;
        let first_down = self.beats.iter().position(|b| b.number == 1)? as i64;
        let idx = i as i64 - 1;
        // Bar of beat `idx`: bars start at downbeats, numbered from the first one.
        let downs_before = self.beats[..=idx as usize].iter().filter(|b| b.number == 1).count() as i64;
        let bar = if idx >= first_down { downs_before } else { 0 };
        Some((bar, b.number))
    }

    /// The nearest multiple of `unit` beats (1, or a part of one) to `time_ms`.
    pub fn snap_to_part(&self, time_ms: f64, unit: f64) -> f64 {
        if unit >= 1.0 || self.beats.len() < 2 {
            return self.snap_to_beat(time_ms);
        }
        let at = |i: usize| f64::from(self.beats[i].time_ms);
        let i = self.beats.partition_point(|b| f64::from(b.time_ms) <= time_ms).clamp(1, self.beats.len() - 1);
        let (a, len) = (at(i - 1), (at(i) - at(i - 1)).max(1.0));
        a + ((time_ms - a) / len / unit).round() * unit * len
    }

    /// Nearest beat time to `time_ms` (for quantised cue placement).
    pub fn snap_to_beat(&self, time_ms: f64) -> f64 {
        self.beats
            .iter()
            .map(|b| f64::from(b.time_ms))
            .min_by(|a, b| (a - time_ms).abs().total_cmp(&(b - time_ms).abs()))
            .unwrap_or(time_ms)
    }
}

/// Where the sound starts: the first moment the track is louder than `db` (dBFS), from the
/// 3-band detail waveform (150 columns a second, each band 0–127), else the detail heights.
/// For rekordbox's Auto Cue. The bands' resolution puts levels quieter than about −42 dB at the
/// first moment that is not silent.
pub fn first_sound_s(a: &Analysis, db: f32) -> Option<f64> {
    let threshold = 10f32.powf(db / 20.0);
    let col = if !a.three_band.is_empty() {
        a.three_band.chunks(3).position(|c| f32::from(*c.iter().max().unwrap_or(&0)) / 127.0 >= threshold.max(1.0 / 127.0))
    } else {
        a.detail.iter().position(|b| f32::from(b & 0x1f) / 31.0 >= threshold.max(1.0 / 31.0))
    }?;
    Some(col as f64 / 150.0)
}

/// One part of the beat grid at a steady tempo: the beat at `start_ms` has bar position
/// `number`, and beats follow every `60 / bpm` seconds until the next section.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GridSection {
    pub start_ms: f64,
    pub bpm: f32,
    pub number: u16,
}

impl GridSection {
    pub fn period_ms(&self) -> f64 {
        60_000.0 / f64::from(round_bpm(self.bpm))
    }

    /// Bar position (1–4) of beat `i` of this section.
    pub fn number_of(&self, i: i64) -> u16 {
        ((i64::from(self.number) - 1 + i).rem_euclid(4) + 1) as u16
    }

    /// Index (relative to the start) and time of the section's beat nearest to `t`.
    fn nearest_beat(&self, t: f64, backwards: bool) -> (i64, f64) {
        let mut j = ((t - self.start_ms) / self.period_ms()).round() as i64;
        if !backwards {
            j = j.max(0);
        }
        (j, self.start_ms + j as f64 * self.period_ms())
    }
}

/// A tempo as grids hold it: 40–300 BPM, to a hundredth.
pub fn round_bpm(bpm: f32) -> f32 {
    (bpm.clamp(40.0, 300.0) * 100.0).round() / 100.0
}

/// Index of the section playing at `t`.
pub fn section_at(secs: &[GridSection], t: f64) -> usize {
    secs.iter().rposition(|s| s.start_ms <= t + 1.0).unwrap_or(0)
}

/// The section starting at the beat nearest to `t`, split off from the one playing there if
/// no section starts within half a beat of it. Returns its index.
pub fn section_from(secs: &mut Vec<GridSection>, t: f64) -> usize {
    let k = section_at(secs, t);
    let s = secs[k];
    let half = s.period_ms() * 0.5;
    if let Some(i) = secs.iter().position(|x| (x.start_ms - t).abs() < half) {
        return i;
    }
    let (j, at) = s.nearest_beat(t, k == 0);
    if (at - s.start_ms).abs() < 1.0 {
        return k;
    }
    secs.insert(k + 1, GridSection { start_ms: at, bpm: s.bpm, number: s.number_of(j) });
    k + 1
}

/// Move section `k` and everything after it by `delta_ms`.
pub fn shift_sections(secs: &mut [GridSection], k: usize, delta_ms: f64) {
    for s in &mut secs[k..] {
        s.start_ms += delta_ms;
    }
}

/// Put a downbeat exactly at `t`: section `k` and the ones after it move so its nearest beat
/// lands on `t`, and that beat becomes beat 1.
pub fn set_downbeat(secs: &mut [GridSection], k: usize, t: f64) {
    let (j, at) = secs[k].nearest_beat(t, k == 0);
    shift_sections(secs, k, t - at);
    secs[k].number = ((-j).rem_euclid(4) + 1) as u16;
}

/// Change the tempo of section `k`. The first section turns around its beat nearest to `t`
/// (so the part under the playhead stays in place); later sections keep their start.
pub fn set_section_bpm(secs: &mut [GridSection], k: usize, t: f64, bpm: f32) {
    let s = secs[k];
    let (j, pivot) = if k == 0 { s.nearest_beat(t, true) } else { (0, s.start_ms) };
    let bpm = round_bpm(bpm);
    secs[k].bpm = bpm;
    secs[k].start_ms = pivot - j as f64 * secs[k].period_ms();
}

/// Remove every section that starts after the one playing at `t`.
pub fn remove_sections_after(secs: &mut Vec<GridSection>, t: f64) {
    let k = section_at(secs, t);
    secs.truncate(k + 1);
}

/// Per onset-frame measurements.
#[derive(Default, Clone, Copy)]
pub(crate) struct Frame {
    peak: f32,
    sq: f32,
    low: f32,
    mid: f32,
    high: f32,
    /// Weighted band energies of the colour waveform's red, green and blue ([`COLOR_BANDS`]).
    rgb: [f32; 3],
    n: u32,
}

/// Two-pole band-pass (RBJ, an octave wide, 0 dB at the centre).
struct BandPass {
    b0: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl BandPass {
    fn new(f: f32, sr: f32) -> Self {
        let w = std::f32::consts::TAU * f / sr;
        let alpha = w.sin() / (2.0 * std::f32::consts::SQRT_2);
        let a0 = 1.0 + alpha;
        BandPass { b0: alpha / a0, b2: -alpha / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - alpha) / a0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        (self.x2, self.x1, self.y2, self.y1) = (self.x1, x, self.y1, y);
        y
    }
}

/// Octave bands (centre Hz) feeding the colour waveform, and how much each counts for red,
/// green and blue. Fitted to rekordbox's own colour waveforms of 60 tracks (`bench_wave`
/// example): red is the bass up to about 125 Hz, green 500 Hz to 4 kHz, blue 2 to 8 kHz.
const COLOR_BANDS: [(f32, [f32; 3]); 8] = [
    (31.25, [0.1695, 0.0, 0.0]),
    (62.5, [0.1081, 0.0, 0.0]),
    (125.0, [0.0348, 0.0, 0.0]),
    (500.0, [0.0, 0.1229, 0.0]),
    (1000.0, [0.0, 0.1145, 0.0]),
    (2000.0, [0.0, 0.1227, 0.3263]),
    (4000.0, [0.0, 0.1344, 0.6274]),
    (8000.0, [0.0, 0.0, 1.0]),
];

struct OnePole {
    a: f32,
    y: f32,
}
impl OnePole {
    fn lowpass(cutoff: f32, sr: f32) -> Self {
        OnePole { a: 1.0 - (-2.0 * std::f32::consts::PI * cutoff / sr).exp(), y: 0.0 }
    }
    fn run(&mut self, x: f32) -> f32 {
        self.y += self.a * (x - self.y);
        self.y
    }
}

struct Accumulator {
    sr: u32,
    pos: u64,
    frames: Vec<Frame>,
    lp_low: OnePole,
    lp_mid: OnePole,
    color_bands: Vec<BandPass>,
    decim: u32,
    decim_acc: f32,
    key_signal: Vec<f32>,
    nov: Option<crate::beat::Novelty>,
}

impl Accumulator {
    fn new(sr: u32) -> Self {
        Accumulator {
            sr,
            pos: 0,
            frames: Vec::new(),
            lp_low: OnePole::lowpass(150.0, sr as f32),
            lp_mid: OnePole::lowpass(2500.0, sr as f32),
            color_bands: COLOR_BANDS.iter().map(|(f, _)| BandPass::new(*f, sr as f32)).collect(),
            decim: (sr as f32 / KEY_RATE).round().max(1.0) as u32,
            decim_acc: 0.0,
            key_signal: Vec::new(),
            nov: Some(crate::beat::Novelty::new(sr)),
        }
    }

    fn push(&mut self, x: f32) {
        let idx = (self.pos * u64::from(ONSET_FPS) / u64::from(self.sr)) as usize;
        if idx >= self.frames.len() {
            self.frames.resize(idx + 1, Frame::default());
        }
        let low = self.lp_low.run(x);
        let lm = self.lp_mid.run(x);
        let mid = lm - low;
        let high = x - lm;
        let f = &mut self.frames[idx];
        f.peak = f.peak.max(x.abs());
        f.sq += x * x;
        f.low += low * low;
        f.mid += mid * mid;
        f.high += high * high;
        for (bp, (_, w)) in self.color_bands.iter_mut().zip(COLOR_BANDS) {
            let y = bp.run(x);
            let e = y * y;
            for k in 0..3 {
                f.rgb[k] += w[k] * e;
            }
        }
        f.n += 1;
        self.decim_acc += x;
        if let Some(n) = &mut self.nov {
            n.push(x);
        }
        self.pos += 1;
        if self.pos.is_multiple_of(u64::from(self.decim)) {
            self.key_signal.push(self.decim_acc / self.decim as f32);
            self.decim_acc = 0.0;
        }
    }
}

fn is_mp3(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3"))
}

/// Samples of silence before the decoded audio on rekordbox's timeline (see [`decode_file`]).
fn lead_samples(path: &Path, delay: Option<u32>) -> usize {
    match is_mp3(path) {
        true => delay.unwrap_or(0) as usize + lame_info_frame(path).unwrap_or(0),
        false => 0,
    }
}

/// How much later a file's audio runs on the current timeline than on the trimmed timeline
/// rekordcraft used before (s): the shift for analyses made then.
pub fn timeline_lead_s(path: &Path) -> f64 {
    let probe = || -> Option<f64> {
        let mss = MediaSourceStream::new(Box::new(File::open(path).ok()?), Default::default());
        let mut hint = Hint::new();
        hint.with_extension(path.extension()?.to_str()?);
        let format = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()?;
        let track = format.default_track(TrackType::Audio)?;
        let rate = track.codec_params.as_ref()?.audio()?.sample_rate?;
        Some(lead_samples(path, track.delay) as f64 / f64::from(rate))
    };
    probe().unwrap_or(0.0)
}

/// Samples in the first MP3 frame when it is an info frame (`Xing`/`Info`) written by LAME
/// itself; rekordbox plays such a frame as silence. Other encoders' info frames (ffmpeg's
/// `Lavc`, `Lame` spelt so) it skips.
fn lame_info_frame(path: &Path) -> Option<usize> {
    use std::io::Read;
    let mut head = vec![0u8; 64 * 1024];
    let mut f = File::open(path).ok()?;
    let n = f.read(&mut head).ok()?;
    head.truncate(n);
    let mut i = 0usize;
    if head.starts_with(b"ID3") && head.len() >= 10 {
        let size = head[6..10].iter().fold(0usize, |a, b| (a << 7) | usize::from(b & 0x7f));
        i = 10 + size + if head[5] & 0x10 != 0 { 10 } else { 0 };
        if i + 4 > head.len() {
            // A large tag (cover art): read the frame after it.
            let mut f = File::open(path).ok()?;
            std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(i as u64)).ok()?;
            head = vec![0u8; 4096];
            let n = f.read(&mut head).ok()?;
            head.truncate(n);
            i = 0;
        }
    }
    let start = (i..head.len().saturating_sub(4)).take(4096).find(|&j| head[j] == 0xff && head[j + 1] & 0xe0 == 0xe0)?;
    let frame = &head[start..(start + 400).min(head.len())];
    let tag = frame.windows(4).position(|w| w == b"Xing" || w == b"Info")?;
    // The encoder string follows the optional fields the flags announce.
    let flags = u32::from_be_bytes(frame.get(tag + 4..tag + 8)?.try_into().ok()?);
    let off = tag + 8 + [(1, 4), (2, 4), (4, 100), (8, 4)].iter().filter(|(b, _)| flags & b != 0).map(|(_, n)| n).sum::<usize>();
    let enc = frame.get(off..off + 4)?;
    // MPEG-1 frames hold 1152 samples, MPEG-2/2.5 576.
    let samples = if frame[1] & 0x18 == 0x18 { 1152 } else { 576 };
    (enc == b"LAME").then_some(samples)
}

/// Decode a file, calling `sink(interleaved, channels, sample_rate)` for every block.
/// Returns the bits per sample reported by the codec.
pub fn decode_file(path: &Path, mut sink: impl FnMut(&[f32], usize, u32)) -> Result<u16> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| anyhow!("unsupported audio format: {e}"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| anyhow!("no audio track"))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| anyhow!("no audio codec parameters"))?
        .clone();
    let track_id = track.id;
    // These demuxers can report EOF as an I/O error for streams without a declared length.
    let streaming_container = track.num_frames.is_none()
        && matches!(
            format.format_info().format,
            FORMAT_ID_AIFF | FORMAT_ID_CAF | FORMAT_ID_WAVE
        );
    // rekordbox (and the players) never trim an MP3's encoder delay, and they play a LAME
    // info frame as a frame of silence. Grids and cues are only portable on their timeline,
    // so put back what the demuxer trimmed and add that frame.
    // The same goes for the encoder padding at the end: rekordbox decodes it, so the
    // waveforms keep their length (rekordbox's are ceil(frames · 150 / rate) points).
    let mp3 = is_mp3(path);
    let mut lead = lead_samples(path, track.delay);
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| anyhow!("no decoder: {e}"))?;
    let bit_depth = params.bits_per_sample.unwrap_or(16) as u16;
    let mut buf: Vec<f32> = Vec::new();
    let mut any = false;
    loop {
        let mut packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(e))
                if streaming_container && e.kind() == ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(e) => return Err(anyhow!("read error: {e}")),
        };
        if packet.track_id != track_id {
            continue;
        }
        if mp3 {
            packet.trim_end = Default::default();
        }
        let audio = match decoder.decode(&packet) {
            Ok(a) => a,
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(anyhow!("decode error: {e}")),
        };
        let channels = audio.spec().channels().count().max(1);
        let rate = audio.spec().rate();
        if lead > 0 {
            sink(&vec![0.0; lead * channels], channels, rate);
            lead = 0;
        }
        buf.resize(audio.samples_interleaved(), 0.0);
        audio.copy_to_slice_interleaved(&mut buf);
        sink(&buf, channels, rate);
        any = true;
    }
    if !any {
        return Err(anyhow!("no audio decoded"));
    }
    Ok(bit_depth)
}

/// Whether analysis detects the key (rekordbox's "Key" analysis setting).
pub static ANALYZE_KEY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Detect phrases when analysing (Preferences › Analysis › Phrase). Off: no phrases, and none are exported.
pub static ANALYZE_PHRASE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Phrases for an analysis, or none when phrase analysis is off.
pub fn detect_phrases(a: &Analysis) -> Option<crate::phrase::Phrases> {
    if ANALYZE_PHRASE.load(std::sync::atomic::Ordering::Relaxed) {
        crate::phrase::detect(a)
    } else {
        None
    }
}

/// Decode a file and analyse it. `known_bpm` (e.g. from tags) skips tempo detection.
pub fn analyze_file(path: &Path, known_bpm: Option<f32>) -> Result<Analysis> {
    let mut acc: Option<Accumulator> = None;
    let mut waves = RbWaves::default();
    let mut loudness = crate::loudness::Meter::default();
    let mut sample_rate = 44_100;
    let bit_depth = decode_file(path, |buf, channels, rate| {
        sample_rate = rate;
        let acc = acc.get_or_insert_with(|| Accumulator::new(rate));
        for frame in buf.chunks_exact(channels) {
            acc.push(frame.iter().sum::<f32>() / channels as f32);
        }
        waves.push(buf, channels, rate);
        loudness.push(buf, channels, rate);
    })?;
    let acc = acc.ok_or_else(|| anyhow!("no audio decoded"))?;
    let duration_s = acc.pos as f64 / f64::from(sample_rate);
    let mut a = build(&acc, duration_s, known_bpm);
    waves.store(&mut a);
    a.auto_gain = Some(loudness.auto_gain().unwrap_or(0.0));
    if ANALYZE_KEY.load(std::sync::atomic::Ordering::Relaxed) {
        a.key = crate::key::detect_key(&acc.key_signal, sample_rate as f32 / acc.decim as f32);
    }
    a.sample_rate = sample_rate;
    a.bit_depth = bit_depth;
    a.phrases = detect_phrases(&a);
    Ok(a)
}

/// Every waveform of a file as rekordbox computes it, fed the decoded audio as it comes.
#[derive(Default)]
struct RbWaves(Option<crate::wave_creator::WaveCreator>, Vec<[i16; 2]>);

impl RbWaves {
    fn push(&mut self, buf: &[f32], channels: usize, rate: u32) {
        let creator = self.0.get_or_insert_with(|| crate::wave_creator::WaveCreator::new(rate));
        // rekordbox's analyser takes 16-bit samples; truncating matches its bytes best.
        let s16 = |x: f32| (f64::from(x) * 32768.0).trunc().clamp(-32768.0, 32767.0) as i16;
        let right = usize::from(channels > 1);
        self.1.clear();
        self.1.extend(buf.chunks_exact(channels).map(|f| [s16(f[0]), s16(f[right])]));
        creator.push(&self.1);
    }

    /// Put the waveforms into `a`, in the fields of the same format.
    fn store(self, a: &mut Analysis) {
        let Some(creator) = self.0 else { return };
        let w = creator.finish();
        a.preview = w.pwav;
        a.tiny_preview = w.pwv2;
        a.detail = w.pwv3;
        a.color_detail = w.pwv5.as_chunks::<2>().0.iter().map(|&b| u16::from_be_bytes(b)).collect();
        a.color_preview = w.pwv4;
        a.three_band = w.pwv7;
        a.three_band_preview = w.pwv6;
        a.wave_gain = Some(w.pwvc);
        a.wave = WAVE;
    }
}

/// Waveform columns at 150/s, each made of SUB onset frames.
fn columns(frames: &[Frame]) -> Vec<Frame> {
    frames.chunks(SUB as usize).map(merge).collect()
}

/// Compute only the waveforms of a file into an existing analysis (keeps grid edits).
pub fn fill_three_band(path: &Path, a: &mut Analysis) -> Result<()> {
    let mut waves = RbWaves::default();
    decode_file(path, |buf, channels, rate| waves.push(buf, channels, rate))?;
    if waves.0.is_none() {
        return Err(anyhow!("no audio decoded"));
    }
    waves.store(a);
    if a.phrases.is_none() {
        a.phrases = detect_phrases(a);
    }
    Ok(())
}

/// Research: per 150/s column of a file, its peak and the RMS of nine octave bands
/// (centres 31 Hz … 8 kHz, two-pole band-passes).
#[doc(hidden)]
pub fn octave_columns(path: &Path) -> Result<Vec<[f32; 10]>> {
    let mut state: Option<(Vec<BandPass>, f64)> = None;
    let mut out = Vec::new();
    let (mut acc, mut peak, mut n, mut next, mut pos) = ([0f32; 9], 0f32, 0u32, 0f64, 0u64);
    decode_file(path, |buf, channels, rate| {
        let (bps, hop) = state.get_or_insert_with(|| ((0..9).map(|k| BandPass::new(31.25 * 2f32.powi(k), rate as f32)).collect(), f64::from(rate) / f64::from(WAVE_FPS)));
        if next == 0.0 {
            next = *hop;
        }
        for frame in buf.chunks_exact(channels) {
            let x = frame.iter().sum::<f32>() / channels as f32;
            peak = peak.max(x.abs());
            for (k, bp) in bps.iter_mut().enumerate() {
                let y = bp.run(x);
                acc[k] += y * y;
            }
            n += 1;
            pos += 1;
            if pos as f64 >= next {
                let mut c = [0f32; 10];
                c[0] = peak;
                for k in 0..9 {
                    c[k + 1] = (acc[k] / n.max(1) as f32).sqrt();
                }
                out.push(c);
                (acc, peak, n) = ([0f32; 9], 0.0, 0);
                next += *hop;
            }
        }
    })?;
    Ok(out)
}

/// Research: per 150/s column of a file, its peak, RMS and low / mid / high band RMS.
#[doc(hidden)]
pub fn wave_columns(path: &Path) -> Result<Vec<[f32; 5]>> {
    let mut acc: Option<Accumulator> = None;
    decode_file(path, |buf, channels, rate| {
        let acc = acc.get_or_insert_with(|| Accumulator { nov: None, ..Accumulator::new(rate) });
        for frame in buf.chunks_exact(channels) {
            acc.push(frame.iter().sum::<f32>() / channels as f32);
        }
    })?;
    let acc = acc.ok_or_else(|| anyhow!("no audio decoded"))?;
    Ok(columns(&acc.frames)
        .iter()
        .map(|c| {
            let [l, m, h] = band_rms(c);
            [c.peak, (c.sq / c.n.max(1) as f32).sqrt(), l, m, h]
        })
        .collect())
}

fn build(acc: &Accumulator, duration_s: f64, known_bpm: Option<f32>) -> Analysis {
    let nov = acc.nov.as_ref().expect("novelty");
    let bpm = match known_bpm.filter(|b| (40.0..=300.0).contains(b)) {
        Some(b) => b,
        None => crate::beat::tempo(nov).unwrap_or(120.0),
    };
    let beats = crate::dynamic::grid_as_set(nov, bpm, duration_s);
    let bpm = if beats.windows(2).any(|w| w[0].tempo != w[1].tempo) { crate::dynamic::typical_bpm(&beats).unwrap_or(bpm) } else { bpm };

    Analysis {
        duration_s,
        sample_rate: 0,
        bit_depth: 0,
        bpm,
        beats,
        // The waveforms come from [`RbWaves`].
        key: None,
        phrases: None,
        timeline: TIMELINE,
        ..Analysis::default()
    }
}

/// RMS of the low, mid and high bands of a column.
fn band_rms(c: &Frame) -> [f32; 3] {
    let n = c.n.max(1) as f32;
    [(c.low / n).sqrt(), (c.mid / n).sqrt(), (c.high / n).sqrt()]
}

fn merge(cols: &[Frame]) -> Frame {
    let mut f = Frame::default();
    for c in cols {
        f.peak = f.peak.max(c.peak);
        f.sq += c.sq;
        f.low += c.low;
        f.mid += c.mid;
        f.high += c.high;
        for k in 0..3 {
            f.rgb[k] += c.rgb[k];
        }
        f.n += c.n;
    }
    f
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn points_snap_to_parts_of_a_beat() {
        let beats = (0..4).map(|i| Beat { number: 1, tempo: 12_000, time_ms: 1000 + i * 500 }).collect();
        let a = Analysis { beats, ..Default::default() };
        let snapped = [1.0, 0.5, 0.25, 1.0 / 16.0].map(|unit| a.snap_to_part(1660.0, unit));
        assert_eq!(snapped, [1500.0, 1750.0, 1625.0, 1656.25]);
        // Past the grid's ends it goes on.
        assert_eq!((a.snap_to_part(880.0, 0.25), a.snap_to_part(2880.0, 0.25)), (875.0, 2875.0));
    }

    #[test]
    fn preview_level_reads_the_lower_peak_signed() {
        // Quiet: tiny peaks either side of zero. Loud: large ones.
        assert!(Analysis::preview_level(&[2, 0xfe, 0, 0, 0, 0]) < 8);
        assert!(Analysis::preview_level(&[120, 0x88, 0, 0, 0, 0]) > 200);
        // Silence does not count towards the band means; a loud column does.
        let a = Analysis { color_preview: vec![2, 0xfe, 0, 200, 0, 0, 120, 0x88, 0, 40, 40, 40], ..Default::default() };
        assert_eq!(a.band_means(), [40.0, 40.0, 40.0]);
    }

    #[test]
    fn list_thumb_distinguishes_transients_from_equal_mean_levels() {
        let thumb = |pulses: [u8; 2]| {
            let mut a = Analysis::default();
            for level in pulses.repeat(THUMB_COLS) {
                a.color_preview.extend([level, 0u8.wrapping_sub(level), level, level, 0, 0]);
            }
            // Same reference peak and identical mean level in the first column.
            a.color_preview[12..18].copy_from_slice(&[120, 136, 120, 120, 0, 0]);
            a.list_thumb()
        };
        let constant = thumb([60, 60]);
        let transient = thumb([0, 120]);
        assert_eq!(&constant[..9], &transient[..9]);
        assert!(transient[THUMB_STRIDE - 1] > constant[THUMB_STRIDE - 1]);
        assert!(transient[16] < constant[16]);
    }

    #[test]
    fn list_thumb_tracks_signed_peaks_and_preserves_band_balance() {
        let thumb = |col: [u8; 6]| Analysis { color_preview: col.repeat(THUMB_COLS), ..Default::default() }.list_thumb();
        let mut a = Analysis { color_preview: vec![8, 248, 5, 5, 3, 1, 120, 128, 100, 100, 30, 20], ..Default::default() };
        let t = a.list_thumb();
        assert!(t[0] < t[t.len() - THUMB_STRIDE] / 4);
        a.color_preview = vec![0; 6];
        assert_eq!(a.list_thumb()[0], 0);
        let red = thumb([120, 136, 100, 100, 30, 20]);
        assert!(red[1] > red[2] && red[2] > red[3]);
    }

    /// A 4-on-the-floor click track at a known tempo.
    pub(crate) fn click_track(bpm: f32, seconds: f32, sr: u32) -> Vec<f32> {
        let n = (seconds * sr as f32) as usize;
        let period = (60.0 / bpm * sr as f32) as f64;
        let offset = 0.25 * sr as f64;
        let mut v = vec![0.0f32; n];
        let mut k = 0.0;
        loop {
            let start = (offset + k * period) as usize;
            if start >= n {
                break;
            }
            for i in 0..(sr as usize / 20).min(n - start) {
                let t = i as f32 / sr as f32;
                v[start + i] += (2.0 * std::f32::consts::PI * 60.0 * t).sin() * (-t * 40.0).exp();
            }
            k += 1.0;
        }
        // Some hi-hat noise in between so the waveform is not trivial.
        let mut seed = 1u32;
        for (i, x) in v.iter_mut().enumerate() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            if i % (period as usize) > period as usize / 2 {
                *x += ((seed >> 16) as f32 / 32768.0 - 1.0) * 0.05;
            }
        }
        v
    }

    pub(crate) fn analyze_samples(samples: &[f32], sr: u32, known_bpm: Option<f32>) -> Analysis {
        let mut acc = Accumulator::new(sr);
        let mut waves = RbWaves::default();
        for x in samples {
            acc.push(*x);
        }
        waves.push(samples, 1, sr);
        let mut a = build(&acc, samples.len() as f64 / f64::from(sr), known_bpm);
        waves.store(&mut a);
        a.sample_rate = sr;
        a.bit_depth = 16;
        a
    }

    pub(crate) fn synthetic_analysis() -> Analysis {
        analyze_samples(&click_track(128.0, 20.0, 44_100), 44_100, None)
    }

    #[test]
    fn rejects_truncated_wav_after_decoding_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audio.wav");
        let sample_rate = 44_100u32;
        let samples = 16_384u32;
        let data_len = samples * 2;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + data_len).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes()); // PCM
        wav.extend(1u16.to_le_bytes()); // Mono
        wav.extend(sample_rate.to_le_bytes());
        wav.extend((sample_rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(data_len.to_le_bytes());
        wav.resize(wav.len() + data_len as usize, 0);

        std::fs::write(&path, &wav).unwrap();
        let mut decoded = 0;
        let bit_depth = decode_file(&path, |buf, _, _| decoded += buf.len()).unwrap();
        assert_eq!(bit_depth, 16);
        assert_eq!(decoded, samples as usize);

        // Keep enough data for several packets while leaving the declared length intact.
        wav.truncate(wav.len() - data_len as usize / 2);
        std::fs::write(&path, &wav).unwrap();
        let mut decoded = 0;
        let result = decode_file(&path, |buf, _, _| decoded += buf.len());
        assert!(decoded > 0 && decoded < samples as usize);
        let err = result.expect_err("the decoder accepted incomplete audio");
        assert!(err.to_string().starts_with("read error:"), "{err:#}");

        // WAV written to a stream may mark the RIFF and data lengths as unknown.
        wav[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        wav[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        std::fs::write(&path, &wav).unwrap();
        let mut decoded = 0;
        let bit_depth = decode_file(&path, |buf, _, _| decoded += buf.len()).unwrap();
        assert_eq!(bit_depth, 16);
        assert_eq!(decoded, samples as usize / 2);
    }

    #[test]
    fn detects_tempo_of_click_track() {
        for bpm in [90.0, 96.0, 124.0, 128.0, 140.0, 174.0] {
            let a = analyze_samples(&click_track(bpm, 60.0, 44_100), 44_100, None);
            assert!((a.bpm - bpm).abs() < 0.3, "expected {bpm}, got {}", a.bpm);
            // The grid is calibrated on real kicks (to rekordbox's grids); a bare click's
            // attack is sharper, so allow a little more.
            let first = a.beats[0].time_ms;
            assert!((first as i32 - 250).abs() < 25, "{bpm} ({}): first beat at {first} ms", a.bpm);
        }
    }

    #[test]
    fn finds_the_bar() {
        // A chord change every bar (four beats), starting on the third beat of the grid.
        let (sr, bpm) = (44_100u32, 128.0f32);
        let beat = (60.0 / bpm * sr as f32) as usize;
        let mut v = click_track(bpm, 60.0, sr);
        let start = (0.25 * sr as f32) as usize + 2 * beat;
        for (i, x) in v.iter_mut().enumerate().skip(start) {
            let bar = (i - start) / (4 * beat);
            let hz = [220.0, 293.66, 246.94, 329.63][bar % 4];
            *x += 0.3 * (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin();
        }
        let a = analyze_samples(&v, sr, None);
        let one = a.beats.iter().find(|b| b.number == 1).unwrap();
        let expect = 250.0 + 2.0 * 60_000.0 / bpm;
        let k = ((f64::from(one.time_ms) - f64::from(expect)) / f64::from(60_000.0 / bpm)).round() as i64;
        assert_eq!(k.rem_euclid(4), 0, "bar starts at {} ms", one.time_ms);
    }

    #[test]
    fn grid_editing() {
        let mut a = synthetic_analysis();
        a.regrid(1000.0, 120.0);
        assert_eq!(a.bpm, 120.0);
        let anchor = a.beats.iter().find(|b| b.time_ms == 1000).unwrap();
        assert_eq!(anchor.number, 1);
        assert_eq!(a.beats[0].time_ms, 0);
        assert_eq!(a.beats[0].number, 3);
        a.shift_grid(10.0);
        assert_eq!(a.grid_anchor_ms(), 1010.0);
        a.set_downbeat_at(1490.0);
        assert_eq!(a.beats.iter().find(|b| b.time_ms == 1510).unwrap().number, 1);
        assert_eq!(a.snap_to_beat(1700.0), 1510.0);
    }

    #[test]
    fn grid_sections() {
        let mut a = synthetic_analysis();
        a.regrid(500.0, 120.0);
        assert_eq!(a.sections(), vec![GridSection { start_ms: 0.0, bpm: 120.0, number: 4 }]);
        // A new section from 10 s at 125 BPM; beats before it are untouched.
        a.edit_sections(|s| {
            let k = section_from(s, 10_010.0);
            set_section_bpm(s, k, 10_010.0, 125.0);
        });
        let secs = a.sections();
        assert_eq!(secs.len(), 2);
        assert_eq!(secs[1].start_ms, 10_000.0);
        assert_eq!(secs[1].bpm, 125.0);
        assert!(a.beats.iter().any(|b| b.time_ms == 9_500 && b.tempo == 12_000));
        assert!(a.beats.iter().any(|b| b.time_ms == 10_480 && b.tempo == 12_500));
        assert_eq!(a.bpm, 120.0);
        assert_eq!(a.bpm_at(12_000.0), 125.0);
        // Shifting the second section alone survives a round trip through the beats.
        a.edit_sections(|s| {
            let k = section_from(s, 10_000.0);
            shift_sections(s, k, 7.0);
        });
        assert_eq!(a.sections()[1].start_ms, 10_007.0);
        assert!(a.beats.iter().any(|b| b.time_ms == 9_500));
        // Downbeat exactly at the playhead.
        a.edit_sections(|s| {
            let k = section_at(s, 3_210.0);
            set_downbeat(s, k, 3_210.0);
        });
        assert_eq!(a.beats.iter().find(|b| b.time_ms == 3_210).unwrap().number, 1);
        assert_eq!(a.bar_beat_at(3_300.0).map(|x| x.1), Some(1));
        // Removing later sections continues the first one to the end.
        a.edit_sections(|s| remove_sections_after(s, 1_000.0));
        assert_eq!(a.sections().len(), 1);
    }

    #[test]
    fn waveform_sizes() {
        let a = synthetic_analysis();
        assert_eq!(a.preview.len(), 400);
        assert_eq!(a.tiny_preview.len(), 100);
        assert_eq!(a.color_preview.len(), 1200 * 6);
        assert_eq!(a.detail.len(), 20 * 150);
        assert_eq!(a.color_detail.len(), a.detail.len());
        assert_eq!(a.three_band.len(), 3 * a.detail.len());
        assert_eq!(a.three_band_preview.len(), 1200 * 3);
        assert!(a.wave_gain.is_some());
    }
}
