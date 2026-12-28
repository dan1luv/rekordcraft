//! Phrase analysis: splitting a track into Intro / Up / Down / Chorus / Outro (or Verse /
//! Bridge) phrases on bar boundaries, as rekordbox's phrase analysis does, and the `PSSI`
//! section that carries them to the players.
//!
//! Detection is our own: per-bar energies of the low, mid and high bands (from the 3-band
//! waveform), boundaries where those change most on 4-bar steps, and labels from the energy
//! and kick (low band) of each part.

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;

/// Overall style of the phrase labels, as rekordbox names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mood {
    /// Electronic, kick-driven: Intro, Up, Down, Chorus, Outro.
    High,
    /// Intro, Verse 1–6, Bridge, Chorus, Outro.
    Mid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Intro,
    Up,
    Down,
    Chorus,
    Outro,
    /// Verse 1–6 (Mid mood).
    Verse(u8),
    Bridge,
}

impl Kind {
    pub fn label(self) -> String {
        match self {
            Kind::Intro => "Intro".into(),
            Kind::Up => "Up".into(),
            Kind::Down => "Down".into(),
            Kind::Chorus => "Chorus".into(),
            Kind::Outro => "Outro".into(),
            Kind::Verse(n) => format!("Verse {n}"),
            Kind::Bridge => "Bridge".into(),
        }
    }

    /// How many variants rekordbox offers of this kind in a mood (Intro 1–2, Up 1–3,
    /// Chorus 1–2 and Outro 1–2 in the High mood).
    pub fn variants(self, mood: Mood) -> u8 {
        match (mood, self) {
            (Mood::High, Kind::Up) => 3,
            (Mood::High, Kind::Intro | Kind::Chorus | Kind::Outro) => 2,
            _ => 1,
        }
    }

    /// Phrase kind code in `PSSI` for a mood.
    fn code(self, mood: Mood) -> u16 {
        match (mood, self) {
            (Mood::High, Kind::Intro) => 1,
            (Mood::High, Kind::Up | Kind::Verse(_)) => 2,
            (Mood::High, Kind::Down | Kind::Bridge) => 3,
            (Mood::High, Kind::Chorus) => 5,
            (Mood::High, Kind::Outro) => 6,
            (Mood::Mid, Kind::Intro) => 1,
            (Mood::Mid, Kind::Verse(n)) => 1 + u16::from(n.clamp(1, 6)),
            (Mood::Mid, Kind::Up) => 2,
            (Mood::Mid, Kind::Bridge | Kind::Down) => 8,
            (Mood::Mid, Kind::Chorus) => 9,
            (Mood::Mid, Kind::Outro) => 10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Phrase {
    /// Index (0-based) of the beat the phrase starts on.
    pub beat: usize,
    pub kind: Kind,
    /// High mood: which Intro, Up, Chorus or Outro (rekordbox's "Up 3", "Chorus 1"); 0 or 1
    /// is the first.
    #[serde(default)]
    pub variant: u8,
}

impl Phrase {
    /// The name rekordbox shows, with the variant number where the mood has variants.
    pub fn label(&self, mood: Mood) -> String {
        if self.kind.variants(mood) > 1 {
            format!("{} {}", self.kind.label(), self.variant.max(1))
        } else {
            self.kind.label()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Phrases {
    pub mood: Mood,
    pub phrases: Vec<Phrase>,
    /// Index (0-based) of the beat where the last phrase ends.
    pub end_beat: usize,
}

impl Phrases {
    /// The phrases with their start and end times (ms) on the analysis's grid.
    pub fn spans<'a>(&'a self, a: &'a Analysis) -> impl Iterator<Item = (Phrase, f64, f64)> + 'a {
        let t = |b: usize| a.beats.get(b).map_or(a.duration_s * 1000.0, |x| f64::from(x.time_ms));
        self.phrases.iter().enumerate().map(move |(i, p)| {
            let end = self.phrases.get(i + 1).map_or(self.end_beat, |n| n.beat);
            (*p, t(p.beat), t(end))
        })
    }
}

/// Per-bar band levels.
#[derive(Clone, Copy, Default)]
struct Bar {
    low: f32,
    mid: f32,
    high: f32,
}

impl Bar {
    fn energy(&self) -> f32 {
        0.5 * self.low + 0.3 * self.mid + 0.2 * self.high
    }
}

/// Find the phrases of an analysed track. None without a grid, 3-band data or enough bars.
pub fn detect(a: &Analysis) -> Option<Phrases> {
    let cols = a.three_band.len() / 3;
    if cols == 0 || a.beats.len() < 16 {
        return None;
    }
    // Bars start on beat 1.
    let starts: Vec<usize> = a.beats.iter().enumerate().filter(|(_, b)| b.number == 1).map(|(i, _)| i).collect();
    if starts.len() < 8 {
        return None;
    }
    let col_of = |ms: f64| ((ms / 1000.0 * 150.0) as usize).min(cols);
    let beat_ms = |i: usize| a.beats.get(i).map_or(a.duration_s * 1000.0, |b| f64::from(b.time_ms));
    let mut bars: Vec<Bar> = starts
        .iter()
        .enumerate()
        .map(|(k, &b)| {
            let end = starts.get(k + 1).copied().unwrap_or(a.beats.len());
            let (c0, c1) = (col_of(beat_ms(b)), col_of(beat_ms(end)));
            let n = (c1.saturating_sub(c0)).max(1) as f32;
            let mut s = [0f32; 3];
            for c in c0..c1.max(c0 + 1).min(cols) {
                for (j, v) in s.iter_mut().enumerate() {
                    *v += f32::from(a.three_band[c * 3 + j]);
                }
            }
            Bar { low: s[0] / n, mid: s[1] / n, high: s[2] / n }
        })
        .collect();
    // Each band against its own loud level.
    let norm = |get: fn(&Bar) -> f32| {
        let mut v: Vec<f32> = bars.iter().map(get).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() * 9 / 10].max(1e-3)
    };
    let (nl, nm, nh) = (norm(|b| b.low), norm(|b| b.mid), norm(|b| b.high));
    for b in &mut bars {
        b.low = (b.low / nl).min(1.5);
        b.mid = (b.mid / nm).min(1.5);
        b.high = (b.high / nh).min(1.5);
    }

    let bounds = boundaries(&bars);
    let segs: Vec<(usize, usize)> = bounds.windows(2).map(|w| (w[0], w[1])).collect();
    let mean = |s: (usize, usize)| {
        let n = (s.1 - s.0).max(1) as f32;
        let mut m = Bar::default();
        for b in &bars[s.0..s.1] {
            m.low += b.low / n;
            m.mid += b.mid / n;
            m.high += b.high / n;
        }
        m
    };
    let means: Vec<Bar> = segs.iter().map(|s| mean(*s)).collect();
    let top = means.iter().map(Bar::energy).fold(0.0, f32::max).max(1e-3);
    let kick_bars = bars.iter().filter(|b| b.low > 0.55).count() as f32 / bars.len() as f32;
    let mood = if kick_bars >= 0.35 { Mood::High } else { Mood::Mid };

    // Main parts first, then the edges.
    let n = segs.len();
    let mut kinds: Vec<Kind> = means
        .iter()
        .map(|m| {
            let kick = m.low > 0.55;
            if kick && m.energy() >= 0.82 * top {
                Kind::Chorus
            } else if kick {
                Kind::Up
            } else {
                Kind::Down
            }
        })
        .collect();
    // A quiet part that rises into a chorus is its build-up.
    for i in 0..n.saturating_sub(1) {
        if kinds[i] == Kind::Down && kinds[i + 1] == Kind::Chorus {
            let (s0, s1) = segs[i];
            let half = s0 + (s1 - s0) / 2;
            let first = mean((s0, half.max(s0 + 1)));
            let second = mean((half, s1));
            if second.energy() > first.energy() * 1.15 {
                kinds[i] = Kind::Up;
            }
        }
    }
    // Intro: the opening part, and what follows it up to 32 bars while no chorus has come.
    kinds[0] = Kind::Intro;
    for i in 1..n {
        if segs[i].1 - segs[0].0 > 32 || kinds[i] == Kind::Chorus || i + 1 >= n {
            break;
        }
        if kinds[i] == Kind::Up && kinds.get(i + 1) != Some(&Kind::Chorus) {
            kinds[i] = Kind::Intro;
        } else {
            break;
        }
    }
    // Outro: everything after the last chorus that is not a chorus; the last part always.
    if let Some(last_chorus) = kinds.iter().rposition(|k| *k == Kind::Chorus) {
        for k in kinds.iter_mut().skip(last_chorus + 1) {
            *k = Kind::Outro;
        }
    }
    if n > 1 {
        kinds[n - 1] = Kind::Outro;
    }
    if mood == Mood::Mid {
        let mut verse = 0u8;
        for k in &mut kinds {
            *k = match *k {
                Kind::Up => {
                    verse = (verse + 1).min(6);
                    Kind::Verse(verse)
                }
                Kind::Down => Kind::Bridge,
                other => other,
            };
        }
    }

    let phrases = segs.iter().zip(&kinds).map(|(s, k)| Phrase { beat: starts[s.0], kind: *k, variant: 1 }).collect();
    Some(Phrases { mood, phrases, end_beat: a.beats.len() - 1 })
}

/// Bar indices where parts begin (the first is 0, the last is the bar count): the 4-bar steps
/// where the music changes most, at least 8 bars apart.
fn boundaries(bars: &[Bar]) -> Vec<usize> {
    let n = bars.len();
    let window = |a: usize, b: usize| {
        let k = (b - a).max(1) as f32;
        bars[a..b].iter().fold([0f32; 3], |s, x| [s[0] + x.low / k, s[1] + x.mid / k, s[2] + x.high / k])
    };
    let mut cand: Vec<(f32, usize)> = (1..n / 4)
        .map(|j| j * 4)
        .filter(|&b| b >= 4 && b + 4 <= n)
        .map(|b| {
            let (x, y) = (window(b - 4, b), window(b, b + 4));
            let d = 1.4 * (x[0] - y[0]).abs() + (x[1] - y[1]).abs() + 0.8 * (x[2] - y[2]).abs();
            // Phrases in dance music come in 8s and 16s: favour those.
            let w = if b % 16 == 0 { 1.15 } else if b % 8 == 0 { 1.05 } else { 1.0 };
            (d * w, b)
        })
        .collect();
    cand.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut picked: Vec<usize> = Vec::new();
    for (d, b) in cand {
        if d < 0.18 {
            break;
        }
        if b >= 8 && b + 8 <= n && picked.iter().all(|p| p.abs_diff(b) >= 8) {
            picked.push(b);
        }
    }
    picked.push(0);
    picked.push(n);
    picked.sort_unstable();
    picked
}

/// The phrase key rekordbox masks `PSSI` with: "Kanzen-niRikaishita", each byte with its top
/// bit flipped and the entry count added.
pub(crate) const MASK_KEY: &[u8; 19] = b"Kanzen-niRikaishita";

/// The `PSSI` section body after its 0x0C-byte common header: entry size, count, mood, the
/// end beat, bank, then 24-byte entries; masked from the mood on, as rekordbox writes it.
pub fn pssi_payload(p: &Phrases) -> Vec<u8> {
    let n = p.phrases.len() as u16;
    let mut b = Vec::new();
    b.extend(24u32.to_be_bytes());
    b.extend(n.to_be_bytes());
    let masked_from = b.len();
    b.extend((if p.mood == Mood::High { 1u16 } else { 2u16 }).to_be_bytes());
    b.extend([0u8; 6]);
    b.extend((p.end_beat as u16 + 1).to_be_bytes());
    b.extend([0u8; 2]);
    b.push(0); // bank: default
    b.push(0);
    for (i, ph) in p.phrases.iter().enumerate() {
        let mut e = [0u8; 24];
        e[0..2].copy_from_slice(&(i as u16 + 1).to_be_bytes());
        e[2..4].copy_from_slice(&(ph.beat as u16 + 1).to_be_bytes());
        e[4..6].copy_from_slice(&ph.kind.code(p.mood).to_be_bytes());
        // High-mood variant flags, as rekordbox writes them: k1 set for Intro 1, Chorus 1 and
        // Outro 1 (clear for the 2s); for Up, k3 marks Up 2 and k2 Up 3.
        if p.mood == Mood::High {
            match (ph.kind, ph.variant.max(1)) {
                (Kind::Intro | Kind::Chorus | Kind::Outro, v) => e[7] = u8::from(v != 2),
                (Kind::Up, 2) => e[19] = 1,
                (Kind::Up, 3) => e[9] = 1,
                _ => {}
            }
        }
        b.extend(e);
    }
    let c = n as u8;
    for (i, byte) in b[masked_from..].iter_mut().enumerate() {
        *byte ^= MASK_KEY[i % 19].wrapping_add(c) ^ 0x80;
    }
    b
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Variant flags as rekordbox writes them (seen in its own analysis: Intro 2 has k1 clear,
    /// Chorus 1 k1 set, Up 3 k2 set).
    #[test]
    fn pssi_variant_flags() {
        let ph = |kind, variant| Phrase { beat: 0, kind, variant };
        let p = Phrases {
            mood: Mood::High,
            phrases: vec![ph(Kind::Intro, 2), ph(Kind::Chorus, 1), ph(Kind::Up, 3), ph(Kind::Up, 2), ph(Kind::Up, 1), ph(Kind::Outro, 1)],
            end_beat: 64,
        };
        let mut b = pssi_payload(&p);
        let c = p.phrases.len() as u8;
        for (i, byte) in b[6..].iter_mut().enumerate() {
            *byte ^= MASK_KEY[i % 19].wrapping_add(c) ^ 0x80;
        }
        let flags: Vec<(u8, u8, u8)> = (0..p.phrases.len()).map(|k| {
            let e = &b[20 + 24 * k..44 + 24 * k];
            (e[7], e[9], e[19])
        }).collect();
        assert_eq!(flags, vec![(0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1), (0, 0, 0), (1, 0, 0)]);
        assert_eq!(p.phrases[2].label(Mood::High), "Up 3");
        assert_eq!(ph(Kind::Down, 0).label(Mood::High), "Down");
    }
    use crate::analysis::{Analysis, Beat};

    /// A 128 BPM track built from sections of (bars, low, mid, high) levels.
    pub fn sectioned(parts: &[(usize, u8, u8, u8)]) -> Analysis {
        let bars: usize = parts.iter().map(|p| p.0).sum();
        let period = 60_000.0 / 128.0;
        let beats: Vec<Beat> = (0..bars * 4)
            .map(|i| Beat { number: (i % 4) as u16 + 1, tempo: 12800, time_ms: (i as f64 * period).round() as u32 })
            .collect();
        let duration_s = bars as f64 * 4.0 * period / 1000.0;
        let cols = (duration_s * 150.0).ceil() as usize;
        let mut three_band = Vec::with_capacity(cols * 3);
        for c in 0..cols {
            let bar = ((c as f64 / 150.0 * 1000.0) / (4.0 * period)) as usize;
            let mut acc = 0;
            let mut part = parts[parts.len() - 1];
            for p in parts {
                if bar < acc + p.0 {
                    part = *p;
                    break;
                }
                acc += p.0;
            }
            three_band.extend([part.1, part.2, part.3]);
        }
        Analysis { duration_s, bpm: 128.0, beats, three_band, ..Default::default() }
    }

    #[test]
    fn finds_dance_structure() {
        let a = sectioned(&[(16, 70, 30, 40), (16, 5, 60, 50), (32, 110, 90, 90), (16, 5, 50, 40), (32, 110, 90, 90), (16, 70, 30, 30)]);
        let p = detect(&a).unwrap();
        assert_eq!(p.mood, Mood::High);
        let kinds: Vec<Kind> = p.phrases.iter().map(|p| p.kind).collect();
        let starts: Vec<usize> = p.phrases.iter().map(|p| p.beat / 4).collect();
        assert_eq!(starts, [0, 16, 32, 64, 80, 112]);
        assert_eq!(kinds, [Kind::Intro, Kind::Down, Kind::Chorus, Kind::Down, Kind::Chorus, Kind::Outro]);
        assert_eq!(p.end_beat, 128 * 4 - 1);
    }

    #[test]
    fn pssi_reads_back_with_rekordcrate() {
        use binrw::BinRead;
        let mut a = sectioned(&[(16, 70, 30, 40), (16, 5, 60, 50), (32, 110, 90, 90), (16, 70, 30, 30)]);
        a.phrases = detect(&a);
        let bytes = crate::anlz::build_ext("/Contents/a.mp3", &a, &[]);
        let parsed = rekordcrate::anlz::ANLZ::read(&mut std::io::Cursor::new(&bytes)).expect("parse");
        let s = parsed
            .sections
            .iter()
            .find_map(|s| match &s.content {
                rekordcrate::anlz::Content::SongStructure(s) => Some(s),
                _ => None,
            })
            .expect("PSSI section");
        let dbg = format!("{s:?}");
        assert!(dbg.contains("mood: High"), "{dbg}");
        assert!(dbg.contains("index: 4, beat: 257, kind: 6"), "{dbg}");
        assert!(dbg.contains("end_beat: 320"), "{dbg}");
    }
}
