# Stage 01 — Keep the rekordbox library — RESULT

Status: code done and tested on a copy of a real rekordbox drive; **not yet played on a CDJ**.

## What was done

- Devices lists only real, visible drives (`is_user_volume`, macOS).
- A rekordbox drive is browsed from its `export.pdb` (`device_library`, `pdb::read_tracks`).
- The first write to a rekordbox drive (export, Sync or removal) backs up its databases into
  `PIONEER/rekordbox/backup-<date time>/` and adopts its library: tracks, playlists and Hot Cue
  Bank Lists go into the manifest marked `from_rekordbox`; their audio, analysis and artwork stay.
- A library track with the same file name, size and contents as a rekordbox track is not
  copied; the rekordbox copy is used. Contents: files up to 2 MiB compared whole, larger ones at
  16 blocks of 64 KiB spread over the file (both ends included), so a file with tags edited in
  place or another master of the same size is copied as its own track.
- Sync never plans to remove `from_rekordbox` items; Remove from Device works on them.
- rekordbox's keys are written back as they were (not converted to Classic/Camelot).
- The check after export finds analysis where each track's row says.
- The device view's warning text says exports add to the rekordbox library.

## Deviations from PRD / TRD

- **Analysis files sharing a folder** (added, see TRD): the folder hash collides on real drives
  (`ANLZ0001.DAT` found on the test drive). New tracks now take the first free `ANLZnnnn`, and
  removing or moving a track deletes only its own analysis files. Without this, exporting about
  100 tracks to a 400-track rekordbox drive had roughly an 18 % chance to overwrite one
  rekordbox track's analysis. This also fixes the same clash between two rekordcraft tracks.
- The check skips tracks with no analysis path (rekordbox tracks it never analysed).
- "Check drive" in the app reads the drive with `device_library` too.

## How it was checked

- `cargo test --workspace`: all pass. New tests in `crates/core/tests/export_roundtrip.rs`:
  browse, adopt on export (every track field, playlists, banks, backup made once, check clean),
  same song not copied, Sync keeps rekordbox items, removal (keeps a neighbour's analysis),
  check by analyze path (`ANLZ0001`), analysis folder clash. Unit: `plain_folder_is_not_a_drive`.
- Each core fix was broken on purpose (sync guard, same-song reuse, backup, key, folder clash)
  and a test failed each time.
- `cargo clippy --workspace --all-targets`: clean.
- Coverage: not measured (no `cargo-llvm-cov` on the machine); every new core function is
  called by the tests above.
- Manual, on a copy of a real rekordbox drive (`PIONEER` copied, audio replaced by empty files
  of the same size): 396 tracks, 26 playlists and 4 histories kept; 394 track rows identical
  field by field, 2 differ only by a trailing space in the artist name; check clean; one backup;
  a second export changes nothing.

## Known issues and debt

- Trailing spaces in artist / album / genre names are trimmed on rewrite (old behaviour of
  `build_database`).
- Sync's "new tracks" count includes library tracks that will reuse a rekordbox copy (none is
  copied, the number is only too high).
- Lost for rekordbox tracks: My Tag, mix name, release date, play count; analysis date becomes
  the export date.
- rekordbox desktop may not treat the rewritten drive as its own.
- Not yet played on a real player.

## What the next stage must know

- The manifest is still the single source of truth; `device_library` is the one loader for
  writes and browsing. `DeviceManifest::load` alone ignores rekordbox drives.
- `from_rekordbox` items have `source` = their file on the drive, not a collection file.
- A track's analysis location is `DeviceTrack::analyze_path`, never `anlz_dir(device_path)`
  alone.
