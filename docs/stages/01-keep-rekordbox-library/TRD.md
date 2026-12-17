# Stage 01 — Keep the rekordbox library — TRD

How the [PRD](PRD.md) is built. Format notes: [docs/re-notes/pdb.md](../../re-notes/pdb.md).

## Already done (first part of the stage)

- `export::list_devices` keeps only `is_user_volume` paths on macOS: `statfs` says the path is
  itself a mount point (`f_mntonname == path`) and the volume is not `MNT_DONTBROWSE`.
  `libc` is a macOS-only dependency of `core` (it was already in `Cargo.lock`).
- `pdb::read_tracks` reads title, artist, album, key, tempo and length of each track row.
- `export::device_library(root)`: the manifest if rekordcraft wrote the drive, else a manifest
  built from `export.pdb`. The app's device cache and `device_history` use it.
- A temporary guard in `remove_from_device` refuses to write a drive with no manifest. This
  stage replaces it (see Removal).

## Architecture

The manifest stays the single source of truth for the drive: every write rebuilds
`export.pdb`, `exportExt.pdb`, `exportLibrary.db` and `exportSyncCore.db` from it
(`write_device` → `build_database` / `build_ext_database` → `onelib::build`). A rekordbox
drive is **adopted**: its library is read into a manifest once, with each item marked
`from_rekordbox`, and then written like any rekordcraft drive.

```
export.pdb (rekordbox) ──read──▶ DeviceManifest (from_rekordbox items) ──┐
library tracks ──export_track──▶ DeviceManifest (rekordcraft items) ─────┴─▶ write_device
```

## Data model (`core/src/export.rs`)

Add to `DeviceTrack`, `DevicePlaylist` and `DeviceBank`:

```rust
/// Read from a library rekordbox wrote; Sync never removes it.
#[serde(default)]
pub from_rekordbox: bool,
```

Old manifests read with `false`. A rekordbox track's `source` and `meta.path` are its file on
the drive (`on_device(root, device_path)`), so `file_type_code()` and `display_title()` work.

## Reading (`core/src/pdb.rs`)

`TrackInfo` grows to every field `build_database` writes back:

| Field | Row offset / string index |
|---|---|
| genre, label (names) | ids at 0x3c, 0x28 → `Genres`, `Labels` (`id_name_row`: id at 0, name at 4) |
| composer, original artist, remixer | ids at 0x0c, 0x24, 0x2c → `Artists` |
| album artist | album row's artist id (offset 8) → `Artists` |
| artwork path | id at 0x1c → `Artwork` (`id_name_row`) |
| sample rate, file size, bitrate, track no. | u32 at 0x08, 0x10, 0x30, 0x34 |
| disc, year, sample depth | u16 at 0x4c, 0x50, 0x52 |
| colour, rating | u8 at 0x58, 0x59 |
| isrc, date added, analyze path, comment | strings 0, 10, 14, 16 |

`read_named` (artists, albums) is reused; a small `read_id_names(file, kind)` covers the
`id_name_row` tables (genres, labels, artwork).

## Adoption (`core/src/export.rs`)

- `device_library(root)` fills every field above into `DeviceTrack { meta, bpm, analyze_path,
  artwork, from_rekordbox: true, .. }`, playlists (`from_rekordbox: true`, folder path from
  `DeviceContents::folder_path`), and Hot Cue Bank Lists from `DeviceContents::banks`
  (`DeviceBankEntry { track: path, time_ms, loop_end_ms }`). History is still read by
  `history_on_device` in `write_device`.
- `export_to_device`, `sync_plan`, `sync_device` and `remove_from_device` load the drive with
  `device_library` instead of `DeviceManifest::load`. So any first write adopts the library.
- **Backup**: in `write_device`, before writing, if the drive has no manifest and
  `export.pdb` exists, copy `export.pdb`, `exportExt.pdb`, `exportLibrary.db`,
  `exportSyncCore.db` (those present) into `PIONEER/rekordbox/backup-<YYYY-MM-DD HH-MM-SS>/`.
  A failed copy stops the write (error), so the library is never rewritten without a backup.

## Export of library tracks (`export_track`)

Before choosing a device path for a library track not yet on the drive: look for a
`from_rekordbox` track with the same file name (last path component, case-insensitive), the
same size as the source file and the same contents (`same_contents`: whole up to 2 MiB, else 16
blocks of 64 KiB spread over the file, both ends included; 1 MiB read per file, as this runs on
every export to the drive). If found, map `source → that device path` in
`source_to_device` and return `Ok(false)` (nothing copied, no ANLZ written, the manifest entry
untouched). Playlists and banks then point to it through the usual mapping.

## Sync (`sync_plan`)

- A `from_rekordbox` playlist is never put in `remove_playlists` (it is not in the collection).
- A `from_rekordbox` track is always in `keep`.

## Removal

`remove_from_device` loads with `device_library`; the temporary guard is removed. Removing a
rekordbox item works as for any item (files deleted by `remove_inner`). Because the first
removal is also a first write, the backup is made then too.

## Check (`check_device`)

For each track, check the file its `analyze_path` names and the `.EXT` next to it, instead of
`anlz_dir(device_path)/ANLZ0000.*`: rekordbox puts analysis under `/PIONEER/USBANLZ/…` and may
name it `ANLZ0001.*` (see below). A track with an empty `analyze_path` (never analysed by
rekordbox) is not checked for analysis.

## Analysis files sharing a folder (added during the stage)

`anlz_dir` hashes the device path into about 200 000 folders, as rekordbox does, so two tracks
can land in one folder; rekordbox then names the second one's files `ANLZ0001.*` (found on a
real drive). Before this stage rekordcraft always wrote `ANLZ0000.*` and deleted whole folders,
which would overwrite or delete a rekordbox track's analysis.

- `free_analyze_path(manifest, device_path)`: the track's folder and the first `ANLZnnnn.DAT`
  no other track in the manifest uses; `export_track` writes `.DAT/.EXT/.2EX` there.
- `remove_analysis(root, analyze_path)`: deletes only that track's three files, then the folder
  if empty. Used by `remove_inner` and when a track moves (`export_track`), replacing
  `remove_dir_all(anlz_dir(..))`.

## App (`app/src/device.rs`)

- Warning text: "This drive holds a rekordbox library. Exports add rekordcraft's tracks to it;
  its databases are backed up on the drive before the first write."
- Shown while the drive has no manifest (as now). After the first write the warning goes away.

## Test plan (TDD, `core/tests/export_roundtrip.rs`)

A helper makes a "rekordbox drive": export a small library, then delete `rekordcraft.json`.

1. `adopts_rekordbox_library_on_export` — rekordbox drive + export of a new track → read back
   with `pdb::read_contents` / `read_tracks`: old tracks with the same fields and analyze paths,
   old playlist and bank in order, new track added; history kept; backup folder holds the old
   `export.pdb` byte for byte; `check_device` has no problems.
2. `same_song_is_not_copied_again` — library track with the same file name and size as a
   rekordbox track → `report.copied == 0`, the playlist points to the rekordbox path.
   `same_name_and_size_with_other_contents_is_copied`: the same name and size with other bytes
   → copied as a track of its own.
3. `sync_keeps_rekordbox_items` — after adoption, `sync_plan` with an empty `add` lists no
   rekordbox playlist or track.
4. `remove_works_on_rekordbox_items` — replaces the current refuse test: removing a rekordbox
   track deletes it from the manifest and the file; backup made.
5. Unit: `read_tracks` returns genre, label, colour, rating, analyze path, artwork of a
   written row.
6. Manual: run the export on a copy of a real rekordbox drive's `PIONEER` + `Contents`
   (in the scratchpad, not in git) and compare `dump_pdb` before/after; then play on a CDJ.

Coverage target: 70 %+ of the changed code (core).

## Risks

- **Unknown fields**: rekordbox rows may hold data we do not write back (see Known losses in
  the PRD). Mitigation: the backup, and the field-by-field test.
- **Long rows**: real rekordbox artist/album rows with far offsets — handled by `read_named`.
- **rekordbox desktop**: may not treat the rewritten drive as its own (out of scope).
- **Duplicate detection** by name + size + sampled contents can miss a re-encoded copy (then it
  is copied, as before); a change only between the compared blocks would go unseen.
