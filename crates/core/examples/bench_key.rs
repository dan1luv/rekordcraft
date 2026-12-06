//! Research helper: our key features and detected key for library tracks that have a key
//! (from rekordbox or the tags), for measuring and fitting the key profiles.
//!
//! `cargo run --release -p rekordcraft-core --example bench_key -- [tracks] [features out file]`
use rekordcraft_core::key;
use rekordcraft_core::library::Library;
fn main() {
    let lib = Library::open(&Library::default_root()).unwrap();
    let all: Vec<_> = lib.tracks.iter().filter(|t| key::parse_key(&t.key).is_some() && t.path.is_file()).collect();
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(400);
    let step = (all.len() as f64 / n as f64).max(1.0);
    let picked: Vec<_> = (0..n.min(all.len())).map(|i| all[(i as f64 * step) as usize]).collect();
    let out = std::sync::Mutex::new(Vec::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some(t) = picked.get(i) else { break };
                let (mut sig, mut acc, mut k, mut rate) = (Vec::new(), 0.0f32, 0usize, 0u32);
                let mut d = 1;
                if rekordcraft_core::analysis::decode_file(&t.path, |buf, ch, r| {
                    rate = r;
                    d = (r as f32 / 11_025.0).round().max(1.0) as usize;
                    for f in buf.chunks_exact(ch) {
                        acc += f.iter().sum::<f32>() / ch as f32;
                        k += 1;
                        if k % d == 0 {
                            sig.push(acc / d as f32);
                            acc = 0.0;
                        }
                    }
                })
                .is_err()
                {
                    continue;
                }
                let r = rate as f32 / d as f32;
                let (Some(f), Some(found)) = (key::key_features(&sig, r), key::detect_key(&sig, r)) else { continue };
                out.lock().unwrap().push((key::classic(&t.key), found, f));
            });
        }
    });
    let v = out.into_inner().unwrap();
    let same = v.iter().filter(|(a, b, _)| a == b).count();
    let rel = v.iter().filter(|(a, b, _)| a != b && (key::camelot(a)[..key::camelot(a).len() - 1] == key::camelot(b)[..key::camelot(b).len() - 1])).count();
    // Harmonically compatible: same Camelot number, or a neighbour with the same letter.
    let cam = |k: &str| {
        let c = key::camelot(k);
        let (n, l) = c.split_at(c.len() - 1);
        (n.parse::<i32>().unwrap_or(0), l.to_string())
    };
    let near = v
        .iter()
        .filter(|(a, b, _)| {
            let ((na, la), (nb, lb)) = (cam(a), cam(b));
            na == nb || (la == lb && ((na - nb).rem_euclid(12) == 1 || (nb - na).rem_euclid(12) == 1))
        })
        .count();
    println!("compatible (same or neighbouring Camelot key): {} ({:.0}%)", near, near as f64 / v.len().max(1) as f64 * 100.0);
    println!("{} tracks: same key {} ({:.0}%), relative major/minor {}", v.len(), same, same as f64 / v.len().max(1) as f64 * 100.0, rel);
    if let Some(path) = std::env::args().nth(2) {
        let mut s = String::new();
        for (truth, found, f) in &v {
            s += &format!("{truth} {found}");
            for x in f {
                s += &format!(" {x:.5}");
            }
            s += "\n";
        }
        std::fs::write(path, s).unwrap();
    }
}
