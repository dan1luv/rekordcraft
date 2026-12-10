# rekordcraft — Project PRD

Written on 2026-12-09 from what the project already is (version 0.8.1), before the first
documented stage. Details of every existing feature: [FEATURES.md](FEATURES.md).

## Goal

An open-source app, modelled on rekordbox's Export mode, that prepares USB drives for Pioneer DJ
players (CDJ / XDJ): build a library from audio files or a rekordbox xml, analyse tracks (BPM,
grid, key, waveforms, phrases), play and edit them in a rekordbox-like deck, and export them in
the players' own format.

## Audience

DJs who play Pioneer DJ players and want a free, open tool to prepare their drives on macOS or
Windows, next to (or instead of) rekordbox.

## Problem it solves

rekordbox is the only tool that writes a drive the players read fully (playlists, grids, cues,
waveforms, phrases). rekordcraft does the same with an open implementation of the formats.

## Scope

- Collection: import files, folders and rekordbox xml; tags, artwork, playlists, My Tag.
- Analysis: BPM and grid, key, waveforms (blue, RGB, 3-band), phrases.
- Deck: rekordbox-like players, cues, loops, grid and phrase editing.
- Export: `export.pdb`, `exportExt.pdb`, `exportLibrary.db`, ANLZ files, player settings;
  export again adds to the drive, Sync follows the collection's playlists.
- Devices: browse the drives, remove tracks and playlists, import players' history.

## Non-goals

- Streaming services, cloud sync. (DJ performance is now planned: see [PERFORMANCE.md](PERFORMANCE.md).)
- Writing to rekordbox's own desktop database (`master.db`).

## Decisions and constraints

- Rust workspace: `crates/core` (formats, analysis, export), `crates/app` (egui UI).
- Platforms: macOS 11+ (universal), Windows 10/11 x64.
- Exports must match rekordbox's format byte for byte where known, and read back with an
  independent parser (`rekordcrate`, dev-dependency).
- The drive's own state is kept in `PIONEER/rekordcraft.json` (the manifest); the databases on
  the drive are rebuilt from it on every write.

## Deployment

- GitHub Actions ([release.yml](../.github/workflows/release.yml)) builds a draft pre-release
  on a version tag: macOS dmg/zip, Windows zip, `SHA256SUMS`. See [RELEASING.md](RELEASING.md).
- Local install for testing: `scripts/install-macos.sh` (builds `rekordcraft.app` into
  `/Applications`).

## Makefile

None. Builds and releases go through `cargo` and `scripts/*.sh`.

## Open questions

- Exports have not yet been played on a real CDJ/XDJ (see the README warning).

## Stages

Work before 2026-12-09 (up to 0.8.1) is not split into stages; it is described in
FEATURES.md and the git log.

1. **01-keep-rekordbox-library** — drives written by rekordbox.
   - Goal: a drive rekordbox wrote is shown in Devices, and exporting to it keeps
     rekordbox's tracks, playlists, Hot Cue Bank Lists and history next to rekordcraft's.
   - In it: only real drives in Devices; browse a rekordbox drive; adopt its library on the
     first write, with a backup of its databases; reuse rekordbox's copy of the same song;
     Sync never removes rekordbox's items.
   - Done when: the stage's acceptance criteria pass in tests and on a copy of a real
     rekordbox drive.
   - Depends on: nothing.
2. **02-faster-release** — a release build in about 10 minutes instead of an hour.
   - In it: parallel CI jobs, the Windows build on Linux, a Rust build cache, a CI workflow
     for pull requests.
   - Done when: a dry run of the release workflow builds both platforms in parallel.
   - Depends on: nothing.
3. **03-remove-stub-ui** — every visible control does something.
   - In it: stub sections, buttons, menu items and padlocked settings are removed; old
     saved settings still load.
   - Done when: no stub control is left and old prefs load in tests.
   - Depends on: nothing.
4. **04-apple-music** — Apple Music (Music.app) library in rekordcraft, read and write.
   - Goal: browse Music's playlists, bring their tracks into the collection, export them to
     USB, and edit Music's playlists (add, remove, reorder tracks) from rekordcraft.
   - Done when: the stage's acceptance criteria pass in tests and by hand on the owner's
     library.
   - Depends on: 03 (the Apple Music strip slot was removed there and comes back).
