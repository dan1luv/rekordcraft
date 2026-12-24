//! Update Collection: what a player changed on a drive comes back into the collection.

use rekordcraft_core::analysis::{Analysis, GridSection};
use rekordcraft_core::anlz::{build_dat, build_ext, Cue};
use rekordcraft_core::device_update::{apply, compare, mark_taken, DeviceUpdate};
use rekordcraft_core::export::{export_to_device, DeviceManifest, ExportRequest};
use rekordcraft_core::library::{Library, Track};
use std::path::{Path, PathBuf};

struct Bench {
    _tmp: tempfile::TempDir,
    lib: Library,
    ids: Vec<u32>,
    drive: PathBuf,
}

fn analysis(bpm: f32) -> Analysis {
    let mut a = Analysis { duration_s: 60.0, sample_rate: 44_100, bit_depth: 16, ..Default::default() };
    a.set_sections(&[GridSection { start_ms: 100.0, bpm, number: 1 }]);
    a.three_band = vec![1; 60 * 150 * 3];
    a.detail = vec![1; 60 * 150];
    a.color_detail = vec![1; 60 * 150];
    a.preview = vec![1; 400];
    a.wave = rekordcraft_core::analysis::WAVE;
    a.timeline = rekordcraft_core::analysis::TIMELINE;
    a
}

fn hot(n: u32, ms: u32, name: &str) -> Cue {
    Cue { comment: name.into(), ..Cue::point(n, ms) }
}

/// Three tracks with cues, grid, rating, colour and comment, exported to a folder.
fn bench() -> Bench {
    let tmp = tempfile::tempdir().unwrap();
    let mut lib = Library::open(&tmp.path().join("lib")).unwrap();
    let mut ids = Vec::new();
    for n in 0..3u32 {
        let path = tmp.path().join(format!("Song {n}.wav"));
        std::fs::write(&path, vec![n as u8; 1000 + n as usize]).unwrap();
        let id = lib.add_track(Track {
            path,
            title: format!("Song {n}"),
            artist: "Someone".into(),
            duration_s: 60.0,
            file_size: 1000 + u64::from(n),
            rating: 2,
            color: 3,
            comment: "Тёплый — warm".into(),
            cues: vec![
                hot(1, 1000, "Intro"),
                hot(5, 9000, "Drop"),
                Cue { loop_end_ms: Some(4000), active_loop: true, ..Cue::point(0, 2000) },
                Cue::point(0, 5000),
            ],
            ..Default::default()
        });
        let a = analysis(120.0);
        lib.store_analysis(id, &a).unwrap();
        lib.apply_analysis(id, &a);
        ids.push(id);
    }
    let drive = tmp.path().join("USB");
    let r = export_to_device(&lib, &drive, &ExportRequest { track_ids: ids.clone(), ..Default::default() }, |_, _, _| {}).unwrap();
    assert_eq!((r.exported, r.errors.len()), (3, 0), "{:?}", r.errors);
    Bench { _tmp: tmp, lib, ids, drive }
}

impl Bench {
    fn look(&self) -> DeviceUpdate {
        compare(&self.lib, &self.drive, |_, _, _| true).unwrap()
    }

    /// Write a track's analysis files as a player would after `cues` and `bpm` were set on it.
    fn play(&self, n: usize, cues: &[Cue], bpm: f32, newer: bool) {
        let m = rekordcraft_core::export::device_library(&self.drive);
        let t = &m.tracks[n];
        let dat = self.drive.join(t.analyze_path.trim_start_matches('/'));
        std::fs::write(&dat, build_dat(&t.device_path, &analysis(bpm), cues, 0)).unwrap();
        if newer {
            std::fs::write(dat.with_extension("EXT"), build_ext(&t.device_path, &analysis(bpm), cues)).unwrap();
        }
    }

    fn edit_manifest(&self, f: impl FnOnce(&mut DeviceManifest)) {
        let mut m = DeviceManifest::load(&self.drive);
        f(&mut m);
        std::fs::write(self.drive.join("PIONEER/rekordcraft.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    }

    /// Set a track's rating in its row of `export.pdb`.
    fn rate(&self, n: u32, rating: u8) {
        self.rate_from(n, 2, rating);
    }

    fn rate_from(&self, n: u32, was: u8, rating: u8) {
        let path = self.drive.join("PIONEER/rekordbox/export.pdb");
        let mut b = std::fs::read(&path).unwrap();
        // The row: a file path only this row has; its fixed part starts with 0x24 0x00.
        let name = format!("Song {n}.wav");
        let at = b.windows(name.len()).position(|w| w == name.as_bytes()).unwrap();
        let row = (0..at).rev().find(|i| b[*i..*i + 2] == [0x24, 0] && b.get(i + 0x58) == Some(&3) && b[i + 0x59] == was).unwrap();
        b[row + 0x59] = rating;
        std::fs::write(path, b).unwrap();
    }
}

#[test]
fn a_fresh_export_has_nothing_to_bring_back() {
    let mut b = bench();
    let u = b.look();
    assert_eq!((u.tracks.len(), u.compared, u.unknown, u.unread), (0, 3, 0, 0), "{:?}", u.tracks);
    // Edits made in the collection since are not the drive's changes.
    let t = b.lib.track_mut(b.ids[0]).unwrap();
    t.cues.clear();
    t.rating = 5;
    t.comment = "New".into();
    let mut a = b.lib.load_analysis(b.ids[0]).unwrap();
    a.set_sections(&[GridSection { start_ms: 0.0, bpm: 99.0, number: 1 }]);
    b.lib.store_analysis(b.ids[0], &a).unwrap();
    assert_eq!(b.look().tracks, []);
}

#[test]
fn cues_grid_and_rating_set_on_a_player_come_back_once() {
    let mut b = bench();
    let cues = vec![hot(1, 1500, "Intro"), hot(2, 3000, "Vocal")];
    b.play(0, &cues, 121.0, true);
    b.rate(1, 4);
    let u = b.look();
    assert_eq!(u.tracks.len(), 2, "{:?}", u.tracks);
    let (one, two) = (&u.tracks[0], &u.tracks[1]);
    assert_eq!((one.track_id, one.cues.as_ref().map(Vec::len), one.grid.as_ref().map(|g| g[0].bpm)), (b.ids[0], Some(2), Some(121.0)));
    assert_eq!((one.rating, one.color, &one.comment, one.changed_on_player, one.changed_here), (None, None, &None, true, false));
    assert_eq!((two.track_id, two.rating, &two.cues, &two.grid), (b.ids[1], Some(4), &None, &None));

    assert_eq!(apply(&mut b.lib, &u.tracks), b.ids[..2]);
    let mut got = b.lib.track(b.ids[0]).unwrap().cues.clone();
    got.sort_by_key(|c| c.hot_cue);
    assert_eq!(got, cues);
    assert_eq!(b.lib.track(b.ids[0]).unwrap().bpm, 121.0);
    assert_eq!(b.lib.load_analysis(b.ids[0]).unwrap().sections()[0].bpm, 121.0);
    assert_eq!(b.lib.track(b.ids[1]).unwrap().rating, 4);
    mark_taken(&b.drive, &u.tracks).unwrap();
    assert_eq!(b.look().tracks, []);
    // Changed in the collection afterwards: the drive does not take it back.
    b.lib.track_mut(b.ids[0]).unwrap().cues.clear();
    b.lib.track_mut(b.ids[1]).unwrap().rating = 1;
    assert_eq!(b.look().tracks, []);
    // Rated once more on a player, back to what it was exported with.
    b.rate_from(1, 4, 2);
    assert_eq!(b.look().tracks.iter().map(|u| (u.track_id, u.rating)).collect::<Vec<_>>(), [(b.ids[1], Some(2))]);
    // An export writes both databases anew: nothing old comes back.
    export_to_device(&b.lib, &b.drive, &ExportRequest { track_ids: b.ids[2..].to_vec(), ..Default::default() }, |_, _, _| {}).unwrap();
    assert_eq!(b.look().tracks, []);
}

#[test]
fn an_older_player_changes_only_the_old_cue_lists() {
    let b = bench();
    let mut cues = b.lib.track(b.ids[0]).unwrap().cues.clone();
    cues[0].time_ms = 1200;
    cues.push(Cue::point(0, 30_000));
    b.play(0, &cues, 120.0, false);
    let u = b.look();
    assert_eq!(u.tracks.len(), 1);
    let got = u.tracks[0].cues.as_ref().unwrap();
    assert!(got.iter().any(|c| c.hot_cue == 1 && c.time_ms == 1200), "{got:?}");
    assert!(got.iter().any(|c| c.hot_cue == 0 && c.time_ms == 30_000));
    assert!(got.iter().any(|c| c.hot_cue == 0 && c.active_loop && c.loop_end_ms == Some(4000)));
    // The names the older player does not know stay.
    assert!(got.iter().any(|c| c.hot_cue == 5 && c.comment == "Drop"));
}

#[test]
fn deleted_cues_are_told_from_lost_files() {
    let b = bench();
    b.play(0, &[], 120.0, true);
    let m = DeviceManifest::load(&b.drive);
    let dat = b.drive.join(m.tracks[1].analyze_path.trim_start_matches('/'));
    std::fs::remove_file(&dat).unwrap();
    std::fs::write(dat.with_extension("EXT"), b"PMAI").unwrap();
    let u = b.look();
    assert_eq!((u.tracks.len(), u.unread), (1, 1));
    assert_eq!((u.tracks[0].track_id, u.tracks[0].cues.as_deref()), (b.ids[0], Some(&[][..])));
}

#[test]
fn both_sides_changed_and_a_locked_grid() {
    let mut b = bench();
    b.play(0, &[hot(1, 1500, "")], 121.0, true);
    let t = b.lib.track_mut(b.ids[0]).unwrap();
    t.cues.pop();
    t.grid_locked = true;
    let u = b.look();
    assert_eq!((u.tracks.len(), u.tracks[0].changed_here, &u.tracks[0].grid), (1, true, &None));
}

#[test]
fn a_manifest_without_grid_marks_says_nothing_about_grids() {
    let b = bench();
    b.play(0, &b.lib.track(b.ids[0]).unwrap().cues, 121.0, true);
    b.edit_manifest(|m| m.tracks.iter_mut().for_each(|t| t.grid = None));
    assert_eq!(b.look().tracks, []);
}

/// A drive rekordbox wrote: no record of what was exported, the collection's track is found by
/// its name, and what the drive lacks is not a deletion.
#[test]
fn a_rekordbox_drive_is_compared_with_the_collection() {
    let mut b = bench();
    std::fs::remove_file(b.drive.join("PIONEER/rekordcraft.json")).unwrap();
    assert_eq!(b.look().tracks, []);
    assert_eq!(b.look().compared, 3);
    b.play(0, &[], 120.0, true);
    b.play(1, &[hot(1, 1500, "")], 121.0, true);
    b.lib.track_mut(b.ids[2]).unwrap().rating = 5;
    b.lib.track_mut(b.ids[2]).unwrap().comment.clear();
    let u = b.look();
    assert_eq!(u.tracks.iter().map(|u| (u.track_id, u.changed_on_player)).collect::<Vec<_>>(), [(b.ids[1], false), (b.ids[2], false)]);
    assert!(u.tracks[0].cues.is_some() && u.tracks[0].grid.is_some());
    assert_eq!((u.tracks[1].rating, u.tracks[1].comment.as_deref()), (Some(2), Some("Тёплый — warm")));
    // Nothing is written to such a drive.
    mark_taken(&b.drive, &u.tracks).unwrap();
    assert!(!Path::new(&b.drive.join("PIONEER/rekordcraft.json")).exists());
    // Another track of the same name is no match.
    b.lib.track_mut(b.ids[0]).unwrap().duration_s = 200.0;
    assert_eq!((b.look().compared, b.look().unknown), (2, 1));
}
