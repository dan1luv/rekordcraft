//! How close our waveforms come to the ones rekordbox wrote for the same files, section by
//! section (`PWAV`, `PWV2` in `.DAT`; `PWV3`, `PWV4`, `PWV5` in `.EXT`; `PWV6`, `PWV7`, `PWVC`
//! in `.2EX`), from rekordbox's local analysis files under `~/Library/Pioneer/rekordbox/share`
//! matched to library tracks by file name.
//!
//! `cargo run --release -p rekordcraft-core --example bench_rbwave -- [tracks]`
//!
//! Each line is a section: the share of values equal to rekordbox's and within one (`PWAV` and
//! `PWV3` bytes count as height and whiteness apart, `PWV5` and `PWVC` as 16-bit words). Tracks
//! whose audio is at another level than rekordbox analysed (changed since, e.g. made louder)
//! are left out and counted. `TRACKS=1` also lists each track's `PWV5` share; `STORED=1`
//! compares the analyses stored in the library instead of analysing the files again.

#[path = "common/rb.rs"]
mod rb;

use rb::{ppth_name, section};
use rekordcraft_core::analysis::Analysis;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const TAGS: [(&str, &[&str]); 3] = [("DAT", &["PWAV", "PWV2"]), ("EXT", &["PWV3", "PWV4", "PWV5"]), ("2EX", &["PWV6", "PWV7", "PWVC"])];

fn body<'a>(file: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let s = section(file, tag)?;
    let hl = u32::from_be_bytes(s[4..8].try_into().ok()?) as usize;
    Some(&s[hl..])
}

/// rekordbox's sections of one track, as (tag, payload).
fn rb_sections(dat: &Path) -> Vec<(&'static str, Vec<u8>)> {
    let mut out = Vec::new();
    for (ext, tags) in TAGS {
        let Ok(bytes) = std::fs::read(dat.with_extension(ext)) else { continue };
        for &t in tags {
            if let Some(b) = body(&bytes, t.as_bytes().try_into().unwrap()) {
                out.push((t, b.to_vec()));
            }
        }
    }
    out
}

/// Our payload for a section, from the analysis fields of the same format.
fn ours(a: &Analysis, tag: &str) -> Vec<u8> {
    match tag {
        "PWAV" => a.preview.clone(),
        "PWV2" => a.tiny_preview.clone(),
        "PWV3" => a.detail.clone(),
        "PWV4" => a.color_preview.clone(),
        "PWV5" => a.color_detail.iter().flat_map(|v| v.to_be_bytes()).collect(),
        "PWV6" => a.three_band_preview.clone(),
        "PWV7" => a.three_band.clone(),
        "PWVC" => a.wave_gain.unwrap_or_default().iter().flat_map(|v| v.to_be_bytes()).collect(),
        _ => Vec::new(),
    }
}

fn values(tag: &str, b: &[u8]) -> Vec<i32> {
    match tag {
        "PWAV" | "PWV3" => b.iter().flat_map(|x| [i32::from(x & 31), 100 + i32::from(x >> 5)]).collect(),
        "PWV5" | "PWVC" => b.as_chunks::<2>().0.iter().map(|&c| i32::from(u16::from_be_bytes(c))).collect(),
        _ => b.iter().map(|&x| i32::from(x)).collect(),
    }
}

/// The sum of the waveform tops in a `PWV4` payload: how loud the audio was.
fn level(pwv4: &[u8]) -> f64 {
    pwv4.iter().step_by(6).map(|&x| f64::from(x as i8)).sum()
}

#[derive(Default)]
struct Stat {
    values: u64,
    exact: u64,
    near: u64,
    other_length: u64,
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let list = std::env::var("TRACKS").is_ok();
    let lib = rekordcraft_core::library::Library::open(&rekordcraft_core::library::Library::default_root()).unwrap();
    let mut dats = Vec::new();
    rb::walk(&rb::share_dir(), "ANLZ0000.DAT", &mut dats);
    dats.sort();
    let mut work: Vec<(PathBuf, PathBuf)> = Vec::new();
    for d in dats.iter().filter(|d| d.with_extension("2EX").is_file()) {
        let Ok(bytes) = std::fs::read(d) else { continue };
        let Some(name) = ppth_name(&bytes) else { continue };
        if let Some(t) = lib.tracks.iter().find(|t| t.path.file_name().is_some_and(|f| f.to_string_lossy() == name) && t.path.is_file()) {
            work.push((t.path.clone(), d.clone()));
        }
    }
    let step = (work.len() as f64 / n as f64).max(1.0);
    let picked: Vec<_> = (0..n.min(work.len())).map(|i| work[(i as f64 * step) as usize].clone()).collect();
    eprintln!("{} matched; comparing {}", work.len(), picked.len());
    let stats: Mutex<BTreeMap<&str, Stat>> = Mutex::default();
    let (left_out, failed, next) = (Mutex::new(0usize), Mutex::new(0usize), Mutex::new(0usize));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let i = {
                    let mut g = next.lock().unwrap();
                    *g += 1;
                    *g - 1
                };
                let Some((path, dat)) = picked.get(i) else { break };
                let stored = std::env::var("STORED").is_ok().then(|| lib.tracks.iter().find(|t| &t.path == path).and_then(|t| lib.load_analysis(t.id))).flatten();
                let mut a = stored.clone().unwrap_or_default();
                if stored.is_none() && rekordcraft_core::analysis::fill_three_band(path, &mut a).is_err() {
                    *failed.lock().unwrap() += 1;
                    continue;
                }
                let sections = rb_sections(dat);
                let other = stored.is_none() && sections.iter().find(|(t, _)| *t == "PWV4").is_some_and(|(_, rbb)| !(0.8..=1.25).contains(&(level(&a.color_preview) / level(rbb).max(1.0))));
                if other {
                    *left_out.lock().unwrap() += 1;
                    continue;
                }
                let mut st = stats.lock().unwrap();
                for (tag, rbb) in sections {
                    let (x, y) = (values(tag, &ours(&a, tag)), values(tag, &rbb));
                    let e = st.entry(tag).or_default();
                    e.other_length += u64::from(x.len() != y.len());
                    let same = x.iter().zip(&y).filter(|(p, q)| p == q).count();
                    e.values += x.len().min(y.len()) as u64;
                    e.exact += same as u64;
                    e.near += x.iter().zip(&y).filter(|(p, q)| (*p - *q).abs() <= 1).count() as u64;
                    if list && tag == "PWV5" {
                        eprintln!("{:6.2} % {}", 100.0 * same as f64 / x.len().max(1) as f64, path.display());
                    }
                }
            });
        }
    });
    println!("{} left out (audio at another level than rekordbox analysed), {} not decoded", left_out.into_inner().unwrap(), failed.into_inner().unwrap());
    for (tag, e) in stats.into_inner().unwrap() {
        let pct = |k: u64| 100.0 * k as f64 / e.values.max(1) as f64;
        println!("{tag}: {:6.2} % exact, {:6.2} % within one, {} of another length", pct(e.exact), pct(e.near), e.other_length);
    }
}
