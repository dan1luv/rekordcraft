<p align="center">
  <img src="assets/rekordcraft.png" width="96" alt="">
</p>

<h1 align="center">rekordcraft</h1>

<p align="center">
  An open-source DJ app modelled on rekordbox, written in Rust: prepare USB drives for Pioneer DJ players (CDJ / XDJ) in Export mode, or play with decks, a mixer and your DJ controller in Performance mode.
</p>

<p align="center">
  <a href="https://github.com/dan1luv/rekordcraft/releases/latest"><img src="https://img.shields.io/github/v/release/dan1luv/rekordcraft?include_prereleases&label=download" alt="Download"></a>
  <img src="https://img.shields.io/badge/macOS-11%2B-black?logo=apple" alt="macOS 11+">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?logo=windows" alt="Windows 10/11">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/dan1luv/rekordcraft" alt="GPL-3.0 license"></a>
</p>

<p align="center">
  <b>English</b> · <a href="README.ru.md">Русский</a>
</p>

![rekordcraft: the deck with the colour waveform above the track list, with the Related Tracks panel on the right](docs/screenshots/main.png)

> [!WARNING]
> **Pre-release.** Exports match rekordbox's byte for byte and read back with an independent parser, but have **not yet been played on a real CDJ/XDJ**. Use a spare drive for now.

## What it does

- **Builds a library** from your files (mp3, m4a/mp4/aac, flac, wav, aiff) or from a rekordbox collection (xml): tags, artwork, playlists and folders, My Tag, ratings, colours.
- **Shares one library with rekordbox**: shows rekordbox's own collection (master.db) without an XML export, and writes changes back to it while rekordbox is closed: ratings, colours, comments, tags and My Tags, cues, beat grids, good matches and the playlist tree. A backup of master.db is made before the first write.
- **A browser like rekordbox's**: click a field of the selected track to edit it (BPM too), choose from rekordbox's columns, and use the side panels on the right for My Tag, Related Tracks (BPM + KEY, or the good matches you marked yourself) and track Information.
- **Analyses tracks** on all cores: BPM and beat grid (the BPM agrees with rekordbox's on 91 % of 120 test tracks), key (Classic or Camelot), RGB / 3-band / blue waveforms and phrases (Intro, Up, Chorus …).
- **Plays them** in a deck laid out like rekordbox's: hot cues A–H, memory cues, loops, quantize, beat jump, CDJ-style CUE, vinyl-style scrubbing. 2 PLAYER puts two tracks side by side with BEAT SYNC, and DUAL PLAYER adds gain, a 3-band EQ and key shift for trying out a mix.
- **Edits grids and phrases**: GRID EDIT and PHRASE EDIT as in rekordbox, tempo changes included.
- **Performance mode** (early): two or four decks laid out like rekordbox's.
  - Mixer with EQ or isolator, filter, headphones and crossfader; SYNC, keylock, slip, quantize settings.
  - Pads: hot cue, loop, beat jump, key shift, slicer and slicer loop, sampler, PAD FX with effects you choose for each pad, and ACTIVE CENSOR, which covers marked sections of a track with an effect.
  - Effects: Sound Color FX, BEAT FX with three effects or one of 34 with its own knobs, and MERGE FX, one button to get out of a track. They follow rekordbox's lists, but the sounds are rekordcraft's own.
  - A 16-slot sampler with a sequencer: CAPTURE takes loops and slices from a deck, SEQUENCE LOAD puts the pattern on a deck, SAMPLE SCRATCH scratches a sample from a controller.
  - Automix plays a list by itself, fading each track into the next, and MIX POINT LINK starts the next track where you marked it.
  - Split screen (new in 0.15) moves the browser to a window of its own, for a second display.
  - Recording the mix to WAV, started and ended by the sound, split at silences if you like.
- **STEMS** (off by default): mute or solo the vocal, instruments, bass and drums on every deck, mix them with the EQ knobs, put effects on chosen parts only, and swap a track's drums for loops with GROOVE CIRCUIT. The parts are separated on your computer by [Stemd](https://github.com/NTSR-Division/stemd), a free program rekordcraft offers to download (Macs with Apple silicon, Windows).
- **DJ controllers**: runs [Mixxx](https://mixxx.org)'s own MIDI and HID mappings unchanged, so the controllers Mixxx supports work here too (about 160 mappings). A controller is picked up when it is plugged in, and the MIDI setting window (as rekordbox's MIDI LEARN, reads its files too) puts any function, STEMS included, on any button; see [docs/controllers.md](docs/controllers.md) (in Russian).
- **Keyboard**: without a controller the decks are played with rekordbox's "Performance 1" keys. Every key can be changed in Preferences › Keyboard.
- **Exports to USB** in the players' own format: `export.pdb`, `exportExt.pdb` and the ANLZ files with grids, waveforms, cues, loops and phrases, plus your DJ System settings. Exporting again adds to the drive; Sync brings the drive in line with your playlists. Two drives can be written at once, and an export can be stopped. A drive rekordbox prepared keeps its library. Each drive has its own settings, in the same six tabs as rekordbox (background colour, waveform, key format, jog image, browse categories and sorting, colour names, player and mixer settings); they are written straight to the drive and kept by later exports.
- **Reads drives back**: Update Collection brings home the cues, grids and ratings changed on a player, and Import Playlist copies playlists with their tracks from someone else's drive.
- **Keeps the library tidy**: missing files found again, also when a whole folder has moved, duplicates merged without losing their places in playlists (new in 0.15), a lock against accidental edits, daily backups, history from the players.

Every feature in detail: **[docs/FEATURES.md](docs/FEATURES.md)**.

## Screenshots

<sub>The tracks, artists and covers in the screenshots are invented.</sub>

<p align="center"><img src="docs/screenshots/performance.png" alt="Performance mode: two decks, the mixer and FX above the browser; the PAD FX of deck 2 are being edited"><br><sub>Performance mode: two decks, the mixer and FX above the browser; the PAD FX of deck 2 are being edited</sub></p>

<p align="center"><img src="docs/screenshots/performance-4deck.png" alt="Four decks with the sampler and its sequencer; deck 2 is on the slicer"><br><sub>Four decks with the sampler and its sequencer; deck 2 is on the slicer</sub></p>

<p align="center"><img src="docs/screenshots/dual-player.png" alt="DUAL PLAYER: two tracks side by side in Export mode, with gain, EQ mutes and key shift"><br><sub>DUAL PLAYER: two tracks side by side in Export mode, with gain, EQ mutes and key shift</sub></p>

<p align="center"><img src="docs/screenshots/device-settings.png" alt="A USB drive's settings, in the same tabs as rekordbox"><br><sub>A USB drive's settings, in the same tabs as rekordbox</sub></p>

<p align="center"><img src="docs/screenshots/deck-grid.png" alt="GRID EDIT and PHRASE EDIT under the deck"><br><sub>GRID EDIT and PHRASE EDIT under the deck</sub></p>

<p align="center"><img src="docs/screenshots/preferences.png" width="420" alt="Preferences › Controller: what quantize does in Performance mode"><br><sub>Preferences › Controller: what quantize does in Performance mode</sub></p>

## Install

Download from the **[latest release](https://github.com/dan1luv/rekordcraft/releases/latest)** and check the files against `SHA256SUMS`. After that the app updates itself: it looks for new versions at start and in Help › Check for Updates…, and checks each download against `SHA256SUMS`.

<details open>
<summary><b>macOS</b> 11 or later, Apple silicon or Intel</summary>

Open `rekordcraft-<version>-macos.dmg` and drag rekordcraft onto Applications.

The app is not notarized by Apple, so the first start is blocked with "rekordcraft cannot be opened". Do one of these once:
- right-click rekordcraft in Applications, choose Open, then Open again;
- or System Settings › Privacy & Security › "Open Anyway";
- or in Terminal: `xattr -dr com.apple.quarantine /Applications/rekordcraft.app`.

The library is kept in `~/Library/Application Support/rekordcraft/`.
</details>

<details open>
<summary><b>Windows</b> 10 or 11, 64-bit</summary>

Unpack `rekordcraft-<version>-windows-x64.zip` anywhere and run `rekordcraft.exe`; there is no installer. The program is not signed, so SmartScreen may say "Windows protected your PC": choose More info, then Run anyway.

USB drives show under Devices by their letter (every drive except the system drive). The library is kept in `%APPDATA%\rekordcraft`.

The Windows build is cross-compiled with mingw-w64 and has been checked on a Windows laptop. Reports are welcome.
</details>

## Before you export to a drive

- **Test on a spare drive first** (see the warning above).
- **Export writes into the drive's `PIONEER` folder.** On a drive rekordcraft exported before, it adds to what is there. On a drive that holds a rekordbox library, it **keeps that library** and adds rekordcraft's tracks to it. Before the first write it copies rekordbox's databases to `PIONEER/rekordbox/backup-<time>/`. A few fields of rekordbox's tracks are not carried over (My Tag, mix name, release date, play count), and rekordbox may no longer treat the drive as its own, so copy the `PIONEER` folder somewhere first if the library matters to you.
- Preferences › DJ System (waveform colour and position, divisions) and the key notation are the defaults for a new drive. After that, each drive keeps its own settings: select the drive under Devices to change them.

## Status

Not done yet:
- **Testing on a real CDJ/XDJ** — the next step. The place of the waveform divisions setting in `MYSETTING2.DAT` comes from a public description and has not been seen on a player.
- The tag-to-track row of `exportExt.pdb` (table 4) is a guess: the reference export has none. Tag categories and tags match byte for byte.
- No Sync Manager, LINK EXPORT or Ableton Link.
- Performance mode has had little testing with real controllers, and most of what 0.14 and 0.15 add has not been compared with rekordbox by ear. Still missing: a microphone, separate outputs for an external mixer, DVS, DRUM pads for GROOVE CIRCUIT, FLAC recording and hot cue colours. The plan is in [docs/PERFORMANCE.md](docs/PERFORMANCE.md) (in Russian).

What is left to match rekordbox's look and behaviour is tracked in [docs/rekordbox-diff.md](docs/rekordbox-diff.md) (in Russian).

## Build from source

Needs Rust (stable). On macOS also the Xcode command line tools.

```sh
cargo run --release -p rekordcraft          # run it from the source tree
cargo test --release                        # tests, see docs/FEATURES.md › Verification
```

macOS app bundle and release downloads:

```sh
scripts/install-macos.sh                    # build and copy rekordcraft.app to /Applications
scripts/release-macos.sh                    # target/dist: universal .dmg, .zip and SHA256SUMS
scripts/release-windows.sh                  # adds the Windows .zip (needs: brew install mingw-w64)
```

Under Wine or CrossOver, start the Windows build with `WGPU_BACKEND=vulkan`: Wine cannot compile Direct3D 12 shaders.

The version is set once, in the workspace `Cargo.toml`. Releases are built by GitHub Actions from a version tag: see [docs/RELEASING.md](docs/RELEASING.md).

### Layout

- `crates/core` — the library, analysis and export, no UI:
  - `pdb.rs` export.pdb writer · `anlz.rs` ANLZ writer · `export.rs` the export pipeline;
  - `analysis.rs` decoding and waveforms · `beat.rs` tempo, grid and bars · `phrase.rs` phrases and `PSSI`;
  - `library.rs` the collection · `rbxml.rs` rekordbox xml import and export.
- `crates/engine` — the audio engine: decks, mixer, effects, sampler and sequencer, one lock-free audio thread; controls are named as in Mixxx.
- `crates/control` — MIDI and HID controllers: Mixxx's XML mappings and their JS on QuickJS.
- `crates/app` — the egui interface.
- `assets/controllers` — the mappings from Mixxx 2.5.6 (`scripts/sync-mixxx-controllers.sh`).
- `docs/re-notes` — notes on the formats, from studying rekordbox 7 and the public specifications. No rekordbox code or graphics are copied; the formats are reimplemented from these descriptions.

## Thanks

The format work stands on the public research of [Deep Symmetry (dysentery, crate-digger)](https://djl-analysis.deepsymmetry.org/), [rekordcrate](https://github.com/Holzhaus/rekordcrate) (also used in the tests) and [pyrekordbox](https://github.com/dylanljones/pyrekordbox).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). Version 0.9 moved from MIT to the GPL so that rekordcraft can use [Mixxx](https://mixxx.org)'s controller mappings and code (GPL-2.0-or-later). Releases up to 0.8.1 stay available under MIT; that licence text is kept in [docs/LICENSE-MIT-0.8.txt](docs/LICENSE-MIT-0.8.txt).

rekordcraft is an independent project. It is not made by, endorsed by or connected with AlphaTheta or Pioneer DJ; rekordbox, CDJ and XDJ are their trademarks.
