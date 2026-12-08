//! Musical key detection (bass and treble chroma + key weights fitted on labelled tracks)
//! and key notation.

use rustfft::{num_complex::Complex, FftPlanner};

const MAJOR_NAMES: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
const MINOR_NAMES: [&str; 12] = ["Cm", "C#m", "Dm", "Ebm", "Em", "Fm", "F#m", "Gm", "G#m", "Am", "Bbm", "Bm"];

/// Key weights over the 24 features of [`key_features`] turned to a candidate tonic (bass
/// chroma, then treble), and a bias per mode. Fitted, as a softmax over the 24 keys, on the
/// keys of 1192 tracks (Mixed In Key / rekordbox), the few major ones weighted ×3 so that the
/// mostly-minor training set does not turn every major key minor: 75 % right on held-out
/// halves (major keys: 29 of 55). Their shape
/// is the familiar one: tonic, fifth and the mode's third up; notes out of the key down.
const MAJOR_WEIGHTS: [f32; 24] = [
    3.6, -0.6586, -1.157, -1.283, -1.312, 1.346, -1.55, 0.6113, -2.892, -0.852, -1.537, -0.02367, //
    10.63, -8.157, 4.031, -12.41, 10.31, -0.7301, -9.25, 11.57, -7.767, -2.796, -1.781, 0.6428,
];
const MINOR_WEIGHTS: [f32; 24] = [
    6.6, -1.539, -0.8259, 1.147, -0.7491, -0.2716, -1.859, 6.309, 0.05249, -1.196, -0.3338, -1.625, //
    11.26, -1.359, 2.087, 2.958, 2.18, -2.848, -4.532, 8.071, -2.36, -9.215, 4.81, -5.344,
];
const MAJOR_BIAS: f32 = 0.2142;
const MINOR_BIAS: f32 = -0.2142;

/// Detect the key of a mono signal sampled at `rate` (about 11 kHz is enough).
pub fn detect_key(signal: &[f32], rate: f32) -> Option<String> {
    let mut f = key_features(signal, rate)?;
    // Each chroma to a sum of 1, then the whole to unit length.
    for half in [0, 12] {
        let t: f32 = f[half..half + 12].iter().sum();
        f[half..half + 12].iter_mut().for_each(|v| *v /= t.max(1e-9));
    }
    let len = f.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    f.iter_mut().for_each(|v| *v /= len);
    let mut best = (f32::MIN, String::new());
    for tonic in 0..12 {
        for (w, bias, names) in [(&MAJOR_WEIGHTS, MAJOR_BIAS, &MAJOR_NAMES), (&MINOR_WEIGHTS, MINOR_BIAS, &MINOR_NAMES)] {
            let score = bias + (0..FEATURES).map(|i| w[i] * f[(i / 12) * 12 + (i % 12 + tonic) % 12]).sum::<f32>();
            if score > best.0 {
                best = (score, names[tonic].to_string());
            }
        }
    }
    Some(best.1)
}

/// Length of [`key_features`]: bass chroma, then treble chroma.
pub const FEATURES: usize = 24;

/// Lowest and highest notes looked at (MIDI): C2 – C7; bass is below E3.
const LOW_NOTE: i32 = 36;
const HIGH_NOTE: i32 = 96;
const BASS_TOP: i32 = 52;

/// Pitch-class profile of a track: per frame, the energy of each semitone, with the broadband
/// part (drums, noise) removed by subtracting the semitone's neighbourhood, folded into a
/// bass and a treble chroma and summed over the track.
pub fn key_features(signal: &[f32], rate: f32) -> Option<[f32; FEATURES]> {
    const N: usize = 8192;
    const HOP: usize = 4096;
    if signal.len() < N * 4 {
        return None;
    }
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    let window: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos()).collect();
    let notes = (HIGH_NOTE - LOW_NOTE) as usize;
    let spectrum = |start: usize, buf: &mut Vec<Complex<f32>>| {
        for i in 0..N {
            buf[i] = Complex::new(signal[start + i] * window[i], 0.0);
        }
        fft.process(buf);
    };
    let midi_of = |k: f32| 69.0 + 12.0 * (k * rate / N as f32 / 440.0).log2();
    let mut buf = vec![Complex::new(0.0, 0.0); N];
    // Semitone of each FFT bin.
    let bin_note: Vec<Option<usize>> = (0..N / 2)
        .map(|k| {
            if k == 0 {
                return None;
            }
            let m = midi_of(k as f32).round() as i32;
            (LOW_NOTE..HIGH_NOTE).contains(&m).then(|| (m - LOW_NOTE) as usize)
        })
        .collect();
    let mut sum = [0f32; FEATURES];
    let mut semis = vec![0f32; notes];
    let mut start = 0;
    while start + N <= signal.len() {
        spectrum(start, &mut buf);
        semis.iter_mut().for_each(|v| *v = 0.0);
        for (k, n) in bin_note.iter().enumerate() {
            if let Some(n) = n {
                semis[*n] = semis[*n].max(buf[k].norm());
            }
        }
        let log: Vec<f32> = semis.iter().map(|v| (1.0 + v).ln()).collect();
        let mut frame = [0f32; FEATURES];
        for n in 0..notes {
            let (a, b) = (n.saturating_sub(WHITEN), (n + WHITEN + 1).min(notes));
            let local = (a..b).map(|i| log[i]).sum::<f32>() / (b - a) as f32;
            let v = (log[n] - local).max(0.0);
            let midi = n as i32 + LOW_NOTE;
            let half = if midi < BASS_TOP { 0 } else { 12 };
            frame[half + midi.rem_euclid(12) as usize] += v;
        }
        // Frames add up as they are: tonal passages weigh more than drums alone.
        for (s, f) in sum.iter_mut().zip(frame) {
            *s += f;
        }
        start += HOP;
    }
    (sum.iter().sum::<f32>() > 0.0).then_some(sum)
}

/// Semitones on each side for the broadband level a note must stand above.
const WHITEN: usize = 2;

/// Pitch class (0 = C) and mode of a key name in classic notation, e.g. `F#m`, `Bb`, `A minor`.
pub fn parse_key(name: &str) -> Option<(usize, bool)> {
    let s = name.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(c) = parse_camelot(s) {
        return Some(c);
    }
    let lower = s.to_lowercase();
    let minor = lower.ends_with('m') && !lower.ends_with("maj") || lower.contains("min");
    let mut chars = s.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let base: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let accidental = match chars.next() {
        Some('#') | Some('♯') => 1,
        Some('b') | Some('♭') => -1,
        _ => 0,
    };
    Some(((base + accidental).rem_euclid(12) as usize, minor))
}

fn parse_camelot(s: &str) -> Option<(usize, bool)> {
    // Not `split_at(len - 1)`: a name may end in a multi-byte char (`B♭`).
    let (num, minor) = match s.strip_suffix(['A', 'a']) {
        Some(num) => (num, true),
        None => (s.strip_suffix(['B', 'b'])?, false),
    };
    let n: usize = num.parse().ok().filter(|n| (1..=12).contains(n))?;
    // Camelot 8B = C major; each step adds a fifth.
    let major_pc = ((n + 12 - 8) * 7) % 12;
    Some(if minor { ((major_pc + 9) % 12, true) } else { (major_pc, false) })
}

/// Classic notation for a key, normalised (`A minor` → `Am`).
pub fn classic(name: &str) -> String {
    match parse_key(name) {
        Some((pc, false)) => MAJOR_NAMES[pc].to_string(),
        Some((pc, true)) => MINOR_NAMES[pc].to_string(),
        None => name.to_string(),
    }
}

/// Camelot notation (`Am` → `8A`).
pub fn camelot(name: &str) -> String {
    match parse_key(name) {
        Some((pc, minor)) => {
            let major_pc = if minor { (pc + 3) % 12 } else { pc };
            let n = (7 * major_pc + 7) % 12 + 1;
            format!("{n}{}", if minor { 'A' } else { 'B' })
        }
        None => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notation_roundtrip() {
        assert_eq!(camelot("Am"), "8A");
        assert_eq!(camelot("C"), "8B");
        assert_eq!(camelot("F#m"), "11A");
        assert_eq!(camelot("Db"), "3B");
        assert_eq!(classic("8A"), "Am");
        assert_eq!(classic("3B"), "Db");
        assert_eq!(classic("A minor"), "Am");
        for n in MAJOR_NAMES.iter().chain(MINOR_NAMES.iter()) {
            assert_eq!(classic(&camelot(n)), *n);
        }
    }

    #[test]
    fn unicode_accidentals_do_not_panic() {
        assert_eq!(camelot("B♭"), "6B");
        assert_eq!(camelot("B♭m"), "3A");
        assert_eq!(camelot("F♯m"), "11A");
        assert_eq!(camelot("F♯"), camelot("F#"));
        assert_eq!(classic("E♭"), "Eb");
        // Unknown names ending in a multi-byte char come back unchanged.
        assert_eq!(camelot("ключ"), "ключ");
        assert_eq!(parse_key("♭"), None);
    }

    fn chord_signal(notes: &[f32], rate: f32, seconds: f32) -> Vec<f32> {
        let n = (rate * seconds) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / rate;
                notes.iter().map(|f| (2.0 * std::f32::consts::PI * f * t).sin()).sum::<f32>() * 0.2
            })
            .collect()
    }

    #[test]
    fn detects_a_minor_and_g_major() {
        let midi = |m: f32| 440.0 * 2f32.powf((m - 69.0) / 12.0);
        // Root in the bass, the triad above.
        let am = chord_signal(&[midi(45.0), midi(57.0), midi(60.0), midi(64.0), midi(69.0)], 11025.0, 20.0);
        assert_eq!(detect_key(&am, 11025.0).as_deref(), Some("Am"));
        let g = chord_signal(&[midi(43.0), midi(55.0), midi(59.0), midi(62.0), midi(67.0)], 11025.0, 20.0);
        assert_eq!(detect_key(&g, 11025.0).as_deref(), Some("G"));
    }
}
