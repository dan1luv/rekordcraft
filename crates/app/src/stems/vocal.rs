//! Track analysis › Vocal: where a track has vocals ([`rekordcraft_core::vocal`]), from its
//! vocal part as the STEMS engine separates it. A track takes as long as on a deck, so this
//! runs behind the rest of the analysis, one track at a time.

use super::{ensure, separate, Config, MAX_MINUTES};
use rekordcraft_core::vocal::{levels, Power};
use rekordcraft_engine::stems::Stems;
use std::path::Path;
use std::sync::Arc;

/// Behind the tracks on the decks (Stemd's priorities end at 99, and [`separate`] adds up to 60).
const LATER: u32 = 30;

#[derive(Debug)]
pub enum Failed {
    /// Only this track.
    Track(String),
    /// The engine: no other track would do better.
    Engine(String),
}

/// The vocal levels of a file; `None` when it was no longer `wanted`.
pub fn find(path: &Path, config: &Config, wanted: &dyn Fn() -> bool) -> Result<Option<Vec<u8>>, Failed> {
    let (mut samples, mut rate, mut long) = (Vec::<f32>::new(), 0, false);
    rekordcraft_core::analysis::decode_file(path, |block, channels, r| {
        rate = r;
        long |= samples.len() / 2 > (MAX_MINUTES * 60 * r) as usize;
        if !long && wanted() {
            // Mono on both sides, only the front of more channels.
            samples.extend(block.chunks_exact(channels).flat_map(|f| [f[0], f[1.min(channels - 1)]]));
        }
    })
    .map_err(|e| Failed::Track(format!("{e:#}")))?;
    if long {
        return Err(Failed::Track(format!("Tracks longer than {MAX_MINUTES} minutes are not separated")));
    }
    if !wanted() {
        return Ok(None);
    }
    let port = match ensure(config, false, wanted) {
        Ok(p) => p,
        Err(_) if !wanted() => return Ok(None),
        Err(e) => return Err(Failed::Engine(e)),
    };
    let samples = Arc::new(samples);
    let stems = Stems::new(samples.len() / 2, false);
    match separate(port, samples.clone(), rate, &stems, LATER, wanted, &|| ()) {
        Err(e) if wanted() => return Err(Failed::Track(e)),
        _ if !wanted() || stems.done() < 1.0 => return Ok(None),
        _ => {}
    }
    Ok(Some(levels_of(&stems, &samples, rate)))
}

/// From a track that is wholly separated.
fn levels_of(stems: &Stems, samples: &[f32], rate: u32) -> Vec<u8> {
    let (mut vocal, mut track) = (Power::new(2, rate), Power::new(2, rate));
    for k in 0..stems.pieces() {
        if let Some(p) = stems.part(k, 0) {
            vocal.add(p);
        }
    }
    track.add(samples.iter().copied());
    levels(&vocal.finish(), &track.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_engine::stems::PIECE;

    #[test]
    fn the_vocal_part_gives_the_levels() {
        let n = PIECE * 3;
        let stems = Stems::new(n, false);
        stems.set_scale(1.0 / 32_767.0);
        // The voice sings in the middle piece; the instruments never count.
        for k in 0..3 {
            let v = if k == 1 { 6_000 } else { 20 };
            assert!(stems.set(k, vec![vec![v; PIECE * 2], vec![9_000; PIECE * 2]]));
        }
        let l = levels_of(&stems, &vec![0.3; n * 2], 44_100);
        let per_piece = PIECE as f64 / 44_100.0 / rekordcraft_core::vocal::STEP_S;
        assert_eq!(l.len(), (per_piece * 3.0).ceil() as usize);
        let at = |piece: f64| l[(piece * per_piece) as usize];
        assert_eq!([at(0.3), at(1.5), at(2.7)], [0, 4, 0], "{l:?}");
    }

    #[test]
    fn a_file_that_is_no_track_or_not_wanted_never_starts_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.mp3");
        std::fs::write(&f, b"not a track").unwrap();
        let config = Config { path: Some(dir.path().join("none")), ..Default::default() };
        assert!(matches!(find(&f, &config, &|| true), Err(Failed::Track(_))));
    }

    /// With a real Stemd: `STEMD=<program> VOCAL_TRACKS=<files, one per line>`.
    #[test]
    #[ignore = "needs Stemd"]
    fn live() {
        let config = Config { path: Some(std::env::var_os("STEMD").unwrap().into()), ..Default::default() };
        for (i, f) in std::env::var("VOCAL_TRACKS").unwrap().lines().enumerate() {
            let t = std::time::Instant::now();
            let l = find(Path::new(f), &config, &|| true).unwrap().unwrap();
            if let Some(d) = std::env::var_os("VOCAL_OUT") {
                std::fs::write(Path::new(&d).join(format!("{i}.levels")), &l).unwrap();
            }
            let line: String = l.chunks(l.len().div_ceil(120).max(1)).map(|c| char::from(b"_.:+#"[(c.iter().map(|x| *x as usize).sum::<usize>() as f32 / c.len() as f32).round() as usize])).collect();
            println!("{i} {:5.1} s {line}", t.elapsed().as_secs_f32());
        }
        super::super::shutdown();
    }
}
