//! Export one playlist of the library to a folder standing in for a drive:
//! `cargo run --release --example export_playlist -- <playlist name> <folder>`.

use rekordcraft_core::export::{export_to_device, ExportRequest};
use rekordcraft_core::library::Library;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (name, dir) = (args.next().expect("playlist name"), args.next().expect("folder"));
    let lib = Library::open(&Library::default_root())?;
    let p = lib.playlists.iter().find(|p| p.name == name).ok_or_else(|| anyhow::anyhow!("no playlist {name}"))?;
    std::fs::create_dir_all(&dir)?;
    let req = ExportRequest { playlist_ids: vec![p.id], camelot_keys: true, ..Default::default() };
    let r = export_to_device(&lib, std::path::Path::new(&dir), &req, |_, _, _| {})?;
    println!("exported {} errors {:?} check ok {} {:?}", r.exported, r.errors, r.check.ok(), r.check.problems);
    Ok(())
}
