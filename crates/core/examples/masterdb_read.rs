//! Read rekordbox's library (a copy of master.db) the way the import does and summarise it.
fn main() -> anyhow::Result<()> {
    let loc = rekordcraft_core::masterdb::locate().ok_or_else(|| anyhow::anyhow!("no rekordbox library"))?;
    println!("{}", loc.db.display());
    let (rb, notes) = rekordcraft_core::masterdb::read(&loc)?;
    let t = &rb.tracks;
    let on_disk = t.iter().filter(|x| x.location.is_file()).count();
    println!("tracks {} (files found {on_disk}), playlists {}, intelligent playlists skipped {}", t.len(), rb.playlist_count(), notes.smart_playlists);
    println!(
        "with grid {}, with cues {} ({} cues, {} hot), with key {}, rated {}, coloured {}",
        t.iter().filter(|x| !x.grid.is_empty()).count(),
        t.iter().filter(|x| !x.cues.is_empty()).count(),
        t.iter().map(|x| x.cues.len()).sum::<usize>(),
        t.iter().flat_map(|x| &x.cues).filter(|c| c.hot_cue > 0).count(),
        t.iter().filter(|x| !x.key.is_empty()).count(),
        t.iter().filter(|x| x.rating > 0).count(),
        t.iter().filter(|x| x.color > 0).count(),
    );
    Ok(())
}
