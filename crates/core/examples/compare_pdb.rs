//! Research helper: compare the track rows of an `export.pdb` rekordbox wrote with the rows
//! rekordcraft writes for the same files, field by field.
//!
//! `cargo run --release -p rekordcraft-core --example compare_pdb -- <rekordbox export.pdb> <library dir> <out dir> [tracks]`
//!
//! Tracks of the library whose file name is in rekordbox's pdb are exported to `<out dir>`
//! (all non-MP3s, then MP3s up to `tracks`), both pdbs are read with rekordcrate, and each
//! field that differs is listed with how often and a few examples. Use a copy of the library:
//! exporting stores analyses into it.

use binrw::BinRead;
use rekordcrate::pdb::{Header, PageType, Row};
use rekordcraft_core::export::{export_to_device, ExportRequest};
use rekordcraft_core::library::Library;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// Track rows by file name (lower case), each as its top-level `field: value` pairs.
fn tracks(pdb: &Path) -> HashMap<String, Vec<(String, String)>> {
    let mut f = std::fs::File::open(pdb).unwrap();
    let header = Header::read(&mut f).unwrap();
    let mut out = HashMap::new();
    for table in header.tables.iter().filter(|t| t.page_type == PageType::Tracks) {
        let pages = header.read_pages(&mut f, binrw::Endian::Little, (&table.first_page, &table.last_page)).unwrap();
        for row in pages.iter().flat_map(|p| p.row_groups.iter()).flat_map(|g| g.present_rows()) {
            if let Row::Track(t) = row {
                let fields = fields(&format!("{t:?}"));
                let name = fields.iter().find(|(k, _)| k == "filename").map(|(_, v)| v.to_lowercase()).unwrap_or_default();
                out.insert(name, fields);
            }
        }
    }
    out
}

/// The top-level fields of a `Name { a: 1, b: Foo(2) }` debug string.
fn fields(debug: &str) -> Vec<(String, String)> {
    let inner = &debug[debug.find('{').unwrap() + 1..debug.rfind('}').unwrap()];
    let (mut out, mut depth, mut quoted, mut start) = (Vec::new(), 0i32, false, 0usize);
    let mut push = |s: &str| {
        if let Some((k, v)) = s.split_once(':') {
            out.push((k.trim().to_string(), clean(v.trim())));
        }
    };
    let bytes: Vec<char> = inner.chars().collect();
    let mut prev = ' ';
    for (i, &c) in bytes.iter().enumerate() {
        match c {
            '"' if prev != '\\' => quoted = !quoted,
            '{' | '(' | '[' if !quoted => depth += 1,
            '}' | ')' | ']' if !quoted => depth -= 1,
            ',' if !quoted && depth == 0 => {
                push(&bytes[start..i].iter().collect::<String>());
                start = i + 1;
            }
            _ => {}
        }
        prev = c;
    }
    push(&bytes[start..].iter().collect::<String>());
    out
}

/// A device string's text, whatever its encoding variant.
fn clean(v: &str) -> String {
    match (v.find('"'), v.rfind('"')) {
        (Some(a), Some(b)) if b > a && v.contains("DeviceSQLString") => v[a + 1..b].to_string(),
        _ => v.to_string(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rb_pdb = Path::new(&args[1]);
    let lib = Library::open(Path::new(&args[2])).unwrap();
    let out = Path::new(&args[3]);
    let n: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(40);
    let rb = tracks(rb_pdb);
    if std::env::var("ROWS").is_ok() {
        let get = |row: &Vec<(String, String)>, k: &str| row.iter().find(|(f, _)| f == k).map(|(_, v)| v.clone()).unwrap_or_default();
        for row in rb.values() {
            println!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", get(row, "unknown5"), get(row, "analyze_path"), get(row, "date_added"), get(row, "analyze_date"), get(row, "id"), get(row, "unknown_string2"), get(row, "unknown_string3"), get(row, "unknown_string4"));
        }
        return;
    }
    if let Ok(list) = std::env::var("STATS") {
        // How often each value of the listed fields occurs in rekordbox's rows, by file type.
        for field in list.split(',') {
            let mut count: BTreeMap<(String, String), usize> = BTreeMap::new();
            for (name, row) in &rb {
                let ext = name.rsplit('.').next().unwrap_or("").to_string();
                let v = row.iter().find(|(k, _)| k == field).map(|(_, v)| v.clone()).unwrap_or_default();
                *count.entry((ext, v)).or_default() += 1;
            }
            println!("{field}:");
            for ((ext, v), n) in count {
                println!("    {ext:5} {v:30} {n}");
            }
        }
        return;
    }
    let mut picked: Vec<u32> = Vec::new();
    let mut mp3 = 0;
    let mut by_ext: BTreeMap<String, usize> = BTreeMap::new();
    for t in lib.tracks.iter().filter(|t| t.path.is_file()) {
        let Some(name) = t.path.file_name().map(|f| f.to_string_lossy().to_lowercase()) else { continue };
        if !rb.contains_key(&name) {
            continue;
        }
        let ext = t.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "mp3" {
            if mp3 >= n {
                continue;
            }
            mp3 += 1;
        }
        *by_ext.entry(ext).or_default() += 1;
        picked.push(t.id);
    }
    eprintln!("exporting {} tracks: {by_ext:?}", picked.len());
    if !out.join("PIONEER/rekordbox/export.pdb").exists() {
        std::fs::create_dir_all(out).unwrap();
        let req = ExportRequest { track_ids: picked, camelot_keys: true, ..Default::default() };
        let report = export_to_device(&lib, out, &req, |_, _, _| {}).unwrap();
        eprintln!("exported {}, errors {:?}", report.exported, report.errors);
    }
    let ours = tracks(&out.join("PIONEER/rekordbox/export.pdb"));
    // field -> (differences, examples)
    let mut diff: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    let mut compared = 0;
    for (name, mine) in &ours {
        let Some(theirs) = rb.get(name) else { continue };
        compared += 1;
        let theirs: HashMap<&str, &str> = theirs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        for (k, v) in mine {
            let t = theirs.get(k.as_str()).copied().unwrap_or("<none>");
            if t != v {
                let e = diff.entry(k.clone()).or_default();
                e.0 += 1;
                if e.1.len() < 4 {
                    let ext = name.rsplit('.').next().unwrap_or("");
                    e.1.push(format!("[{ext}] ours {} | rb {}", &v[..v.len().min(60)], &t[..t.len().min(60)]));
                }
            }
        }
    }
    println!("{compared} tracks compared");
    for (k, (count, ex)) in diff {
        println!("{k}: {count} differ");
        for e in ex {
            println!("    {e}");
        }
    }
}
