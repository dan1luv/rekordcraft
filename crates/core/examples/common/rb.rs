//! Shared by the research examples: reading rekordbox's own ANLZ files.
#![allow(dead_code)]

use rekordcraft_core::analysis::Beat;
use std::path::{Path, PathBuf};

pub fn section<'a>(file: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let mut i = u32::from_be_bytes(file.get(4..8)?.try_into().ok()?) as usize;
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

/// The `PQTZ` beat grid of a `.DAT` file.
pub fn rb_beats(dat: &[u8]) -> Option<Vec<Beat>> {
    let s = section(dat, b"PQTZ")?;
    let hl = u32::from_be_bytes(s[4..8].try_into().ok()?) as usize;
    Some(s[hl..].as_chunks::<8>().0.iter().map(|e| Beat { number: be16(e, 0), tempo: be16(e, 2), time_ms: u32::from_be_bytes(e[4..8].try_into().unwrap()) }).collect())
}

/// File name of the track a `PPTH` section names.
pub fn ppth_name(file: &[u8]) -> Option<String> {
    let s = section(file, b"PPTH")?;
    let hl = u32::from_be_bytes(s[4..8].try_into().ok()?) as usize;
    let u: Vec<u16> = s[hl..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u).rsplit('/').next().map(str::to_string)
}

pub fn walk(dir: &Path, name: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, name, out);
        } else if p.file_name().is_some_and(|n| n == name) {
            out.push(p);
        }
    }
}

pub fn share_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/Pioneer/rekordbox/share")
}

/// (track name, audio path in the rekordcraft library, rekordbox beats) for every rekordbox grid
/// whose file is in the library.
pub fn matched_grids() -> Vec<(String, PathBuf, Vec<Beat>)> {
    let lib = rekordcraft_core::library::Library::open(&rekordcraft_core::library::Library::default_root()).unwrap();
    let mut dats = Vec::new();
    walk(&share_dir(), "ANLZ0000.DAT", &mut dats);
    dats.sort();
    let mut out = Vec::new();
    for d in &dats {
        let Ok(bytes) = std::fs::read(d) else { continue };
        let (Some(name), Some(beats)) = (ppth_name(&bytes), rb_beats(&bytes)) else { continue };
        if beats.len() < 32 {
            continue;
        }
        if let Some(t) = lib.tracks.iter().find(|t| t.path.file_name().is_some_and(|f| f.to_string_lossy() == name) && t.path.is_file()) {
            out.push((name, t.path.clone(), beats));
        }
    }
    out
}
