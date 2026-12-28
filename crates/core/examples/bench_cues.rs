//! How near Intelligent Cue's places come to the hot cues DJs set themselves: the general numbers
//! against a personal trend learnt from some of the library's other tracks. Reads the library only.
//! With a number after the folder, the cues are first moved so many bars: another DJ's habit.
use rekordcraft_core::intelligent_cue::{set, Settings, Trend};
use rekordcraft_core::{analysis::Analysis, anlz::Cue, library::Library};

fn main() -> anyhow::Result<()> {
    let root = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("the library's folder?"))?;
    let lib = Library::open(std::path::Path::new(&root))?;
    let own = |c: &&Cue| c.hot_cue > 0 && !c.comment.starts_with("CUE(Auto)");
    let mine: Vec<(u32, Vec<Cue>)> = lib.tracks.iter().map(|t| (t.id, t.cues.iter().filter(own).cloned().collect())).filter(|(_, c): &(u32, Vec<Cue>)| c.len() >= 2).collect();
    let n = std::thread::available_parallelism()?.get();
    let mut all: Vec<(Analysis, Vec<Cue>)> = std::thread::scope(|s| {
        let parts: Vec<_> = mine.chunks(mine.len().div_ceil(n)).map(|c| s.spawn(|| c.iter().filter_map(|(id, cues)| Some((Library::load_analysis_at(lib.root(), *id)?, cues.clone()))).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    if let Some(shift) = std::env::args().nth(2).map(|n| n.parse::<i64>()).transpose()? {
        for (a, cues) in &mut all {
            let bars: Vec<u32> = a.beats.iter().filter(|b| b.number == 1).map(|b| b.time_ms).collect();
            cues.retain_mut(|c| {
                let k = bars.partition_point(|b| *b < c.time_ms.saturating_sub(250)) as i64 + shift;
                usize::try_from(k).ok().and_then(|k| bars.get(k)).map(|t| c.time_ms = *t).is_some()
            });
        }
        all.retain(|(_, c)| c.len() >= 2);
    }
    // Apart from their order in the library, the same every time.
    let mut x = 7u64;
    for i in (1..all.len()).rev() {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        all.swap(i, (x >> 33) as usize % (i + 1));
    }
    let score = |tracks: &[(Analysis, Vec<Cue>)], trend: Option<&Trend>| {
        let (mut hits, mut total) = (0, 0);
        for (a, cues) in tracks {
            let s = Settings { auto: true, hot: true, max_hot: cues.len().min(16) as u8, ..Default::default() };
            let mut got = Vec::new();
            set(a, &mut got, &s, trend);
            total += cues.len();
            hits += cues.iter().filter(|c| got.iter().any(|g| g.time_ms.abs_diff(c.time_ms) < 250)).count();
        }
        100.0 * hits as f64 / total as f64
    };
    let test = all.len() / 2;
    println!("{} tracks, {test} to test on; general: {:.1} %", all.len(), score(&all[..test], None));
    for n in [10, 30, 100, 300, all.len() - test] {
        let mut trend = Trend::default();
        let used = all[test..].iter().take(n).filter(|(a, c)| trend.learn(a, c)).count();
        println!("personal from {used:4}: {:.1} %", score(&all[..test], Some(&trend)));
    }
    Ok(())
}
