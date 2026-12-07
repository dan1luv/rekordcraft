//! Research helper: compare our phrase detection with rekordbox's own phrases for a track.
//!
//! `cargo run --release -p rekordcraft-core --example compare_phrases -- [rekordbox share dir]`
//!
//! Scans rekordbox's own analysis files (default `~/Library/Pioneer/rekordbox/share`) for
//! tracks with phrases (`PSSI` in `ANLZ0000.EXT`), finds the same file in the rekordcraft library
//! by name, and compares. Our detection runs twice: on our own grid, and on rekordbox's grid
//! (`PQTZ` in `ANLZ0000.DAT`), to judge the segmentation apart from grid differences.

use rekordcraft_core::analysis::{analyze_file, Analysis, Beat};
use rekordcraft_core::phrase::{self, Kind};
use std::path::Path;

fn section<'a>(file: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    // Sections follow the 0x1C-byte PMAI header; each has tag, len_header, len_tag.
    let mut i = u32::from_be_bytes(file[4..8].try_into().ok()?) as usize;
    while i + 12 <= file.len() {
        let len_tag = u32::from_be_bytes(file[i + 8..i + 12].try_into().ok()?) as usize;
        if &file[i..i + 4] == tag {
            return file.get(i..i + len_tag);
        }
        i += len_tag.max(12);
    }
    None
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

fn rb_beats(dat: &[u8]) -> Vec<Beat> {
    let s = section(dat, b"PQTZ").expect("PQTZ");
    let hl = u32::from_be_bytes(s[4..8].try_into().unwrap()) as usize;
    s[hl..].as_chunks::<8>().0.iter().map(|e| Beat { number: be16(e, 0), tempo: be16(e, 2), time_ms: u32::from_be_bytes(e[4..8].try_into().unwrap()) }).collect()
}

/// (mood, end beat, [(beat 1-based, kind code)]) from a `PSSI` section, unmasked if needed.
fn rb_phrases(ext: &[u8]) -> (u16, u16, Vec<(u16, u16)>) {
    let mut s = section(ext, b"PSSI").expect("PSSI").to_vec();
    let c = s[0x11];
    let key = b"Kanzen-niRikaishita";
    let mood = be16(&s, 0x12);
    if !(1..=3).contains(&mood) {
        for (i, b) in s[0x12..].iter_mut().enumerate() {
            *b ^= key[i % 19].wrapping_add(c) ^ 0x80;
        }
    }
    let n = be16(&s, 0x10) as usize;
    let entries = (0..n).map(|i| {
        let e = &s[0x20 + i * 24..0x20 + (i + 1) * 24];
        (be16(e, 2), be16(e, 4))
    });
    (be16(&s, 0x12), be16(&s, 0x1A), entries.collect())
}

fn rb_label(mood: u16, code: u16) -> String {
    match (mood, code) {
        (1, 1) => "Intro",
        (1, 2) => "Up",
        (1, 3) => "Down",
        (1, 5) => "Chorus",
        (1, 6) => "Outro",
        (_, 1) => "Intro",
        (2, 2..=7) => "Verse",
        (3, 2..=7) => "Verse",
        (_, 8) => "Bridge",
        (_, 9) => "Chorus",
        (_, 10) => "Outro",
        _ => "?",
    }
    .to_string()
}

fn our_label(k: Kind) -> String {
    match k {
        Kind::Verse(_) => "Verse".into(),
        k => k.label(),
    }
}

/// Phrase spans as (start ms, end ms, label).
type Spans = Vec<(f64, f64, String)>;

fn ours(a: &Analysis) -> Spans {
    let p = phrase::detect(a).expect("no phrases");
    p.spans(a).map(|(ph, t0, t1)| (t0, t1, our_label(ph.kind))).collect()
}

fn print(name: &str, spans: &Spans, beats: &[Beat]) {
    println!("{name}:");
    let bar_of = |t: f64| beats.iter().filter(|b| b.number == 1 && f64::from(b.time_ms) <= t + 1.0).count();
    for (t0, t1, l) in spans {
        println!("  bar {:>3}  {:>6.1}s – {:>6.1}s  {:>3} bars  {l}", bar_of(*t0), t0 / 1000.0, t1 / 1000.0, bar_of(*t1 - 1.0) + 1 - bar_of(*t0));
    }
}

/// Share of time with the same label, and how many of rekordbox's boundaries we have
/// within one beat.
fn score(rb: &Spans, us: &Spans, beat_ms: f64) -> (f64, usize, usize) {
    let end = rb.last().map_or(0.0, |s| s.1).min(us.last().map_or(0.0, |s| s.1));
    let start = rb[0].0.max(us[0].0);
    let label = |s: &Spans, t: f64| s.iter().find(|x| t >= x.0 && t < x.1).map(|x| x.2.clone());
    let (mut same, mut all) = (0usize, 0usize);
    let mut t = start;
    while t < end {
        all += 1;
        if label(rb, t).is_some() && label(rb, t) == label(us, t) {
            same += 1;
        }
        t += 50.0;
    }
    let hits = rb.iter().skip(1).filter(|r| us.iter().skip(1).any(|u| (u.0 - r.0).abs() <= beat_ms)).count();
    (same as f64 / all.max(1) as f64, hits, rb.len() - 1)
}

/// The track path stored in an ANLZ file's `PPTH` section.
fn ppth(file: &[u8]) -> Option<String> {
    let s = section(file, b"PPTH")?;
    let hl = u32::from_be_bytes(s[4..8].try_into().ok()?) as usize;
    let u: Vec<u16> = s[hl..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&u))
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.file_name().is_some_and(|n| n == "ANLZ0000.EXT") {
            out.push(p);
        }
    }
}

fn main() {
    let share = std::env::args().nth(1).map(std::path::PathBuf::from).unwrap_or_else(|| dirs_home().join("Library/Pioneer/rekordbox/share"));
    let lib = rekordcraft_core::library::Library::open(&rekordcraft_core::library::Library::default_root()).unwrap();
    let mut exts = Vec::new();
    walk(&share, &mut exts);
    let mut totals = (0.0, 0usize, 0usize, 0usize);
    for ext_path in exts {
        let ext = std::fs::read(&ext_path).unwrap();
        if section(&ext, b"PSSI").is_none() {
            continue;
        }
        let Some(name) = ppth(&ext).and_then(|p| p.rsplit('/').next().map(str::to_string)) else { continue };
        let Some(track) = lib.tracks.iter().find(|t| t.path.file_name().is_some_and(|n| n.to_string_lossy() == name)) else {
            println!("{name}: not in the rekordcraft library");
            continue;
        };
        println!("\n=== {name}");
        let (same, hits, n) = compare(ext_path.parent().unwrap(), &track.path);
        totals.0 += same;
        totals.1 += hits;
        totals.2 += n;
        totals.3 += 1;
    }
    if totals.3 == 0 {
        println!("No rekordbox phrases found: enable phrase analysis in rekordbox and analyse some tracks.");
    } else {
        println!("\n{} tracks: same label {:.0}% of the time on average, {}/{} rekordbox boundaries matched", totals.3, totals.0 / totals.3 as f64 * 100.0, totals.1, totals.2);
    }
}

fn dirs_home() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

/// Print both phrase lists for one track; returns the score on rekordbox's grid.
fn compare(dir: &Path, audio: &Path) -> (f64, usize, usize) {

    let dat = std::fs::read(dir.join("ANLZ0000.DAT")).unwrap();
    let ext = std::fs::read(dir.join("ANLZ0000.EXT")).unwrap();
    let beats = rb_beats(&dat);
    let (mood, end_beat, list) = rb_phrases(&ext);
    let t_of = |b: u16| beats.get(usize::from(b).saturating_sub(1)).map_or(0.0, |x| f64::from(x.time_ms));
    let rb: Spans = list
        .iter()
        .enumerate()
        .map(|(i, (b, k))| (t_of(*b), list.get(i + 1).map_or(t_of(end_beat), |n| t_of(n.0)), rb_label(mood, *k)))
        .collect();
    println!("rekordbox mood {mood}, {} phrases, {} beats", rb.len(), beats.len());
    print("rekordbox", &rb, &beats);

    let mut a = analyze_file(audio, None).unwrap();
    let ours_own = ours(&a);
    print("rekordcraft (own grid)", &ours_own, &a.beats);
    a.beats = beats.clone();
    let ours_rb = ours(&a);
    print("rekordcraft (rekordbox grid)", &ours_rb, &beats);
    let beat_ms = 60_000.0 / (f64::from(beats[0].tempo) / 100.0);
    for (name, s) in [("own grid", &ours_own), ("rekordbox grid", &ours_rb)] {
        let (same, hits, n) = score(&rb, s, beat_ms);
        println!("{name}: same label {:.0}% of the time, {hits}/{n} rekordbox boundaries matched", same * 100.0);
    }
    score(&rb, &ours_rb, beat_ms)
}
