# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

rekordcraft is a Rust desktop app (egui) that prepares USB drives for Pioneer DJ players (CDJ/XDJ), modelled on rekordbox's Export mode, plus a Performance mode (decks, mixer) built on its own audio engine. Targets macOS 11+ and Windows 10/11. License GPL-3.0-or-later.

## Commands

```sh
cargo run --release -p rekordcraft            # run the app
cargo test --release                          # all tests (what CI runs, on macOS)
cargo test --release -p rekordcraft-core      # one crate
cargo test --release -p rekordcraft-core --test export_roundtrip   # one integration test file
cargo test --release -p rekordcraft-engine <name_filter>           # one test by name
cargo clippy --workspace --all-targets
```

The README and CI use `--release` for tests (analysis tests decode and analyse synthetic audio). CI (`.github/workflows/ci.yml`) runs only `cargo test --release`; there is no clippy or fmt gate.

Benchmarks and tools are examples in `crates/core/examples/` and `crates/engine/examples/`, e.g.:

```sh
cargo run --release -p rekordcraft-core --example bench_grid -- 120   # BPM/grid vs rekordbox's ANLZ under ~/Library/Pioneer/rekordbox/share
cargo run --release -p rekordcraft-core --example bench_key -- 1200   # key detection vs library keys
cargo run -p rekordcraft-core --example dump_pdb -- /Volumes/USB/PIONEER/rekordbox/export.pdb
cargo run --release -p rekordcraft-engine --example smoke
```

Packaging: `scripts/install-macos.sh` (build + copy to /Applications), `scripts/release-macos.sh` (universal .dmg/.zip in `target/dist`; `SKIP_TESTS=1` skips tests), `scripts/release-windows.sh` (cross-build with mingw-w64). Under Wine use `WGPU_BACKEND=vulkan`. The version lives only in the workspace `Cargo.toml`; releases are tag-driven, see `docs/RELEASING.md`.

## Architecture

Workspace of three crates:

- **`crates/core` (`rekordcraft-core`)** — no UI. Library, analysis, import, export.
  - `library.rs`: the collection, stored as `library.json` (atomic write via `.tmp` + rename) and per-track `analysis/<id>.json` in the app data dir (`~/Library/Application Support/rekordcraft/`, `%APPDATA%\rekordcraft`).
  - `analysis.rs` (decode with symphonia, waveforms) → `beat.rs` (tempo/grid/downbeat), `key.rs`, `phrase.rs` (phrases + `PSSI`). Algorithms are documented in each module's `//!` header.
  - Device formats: `pdb.rs` (`export.pdb` / `exportExt.pdb`, DeviceSQL pages), `anlz.rs` (`ANLZ0000.DAT/.EXT`), `onelib.rs` (`exportLibrary.db`, SQLCipher, for newer players), `mp3.rs` (track length the way rekordbox measures it). Byte layouts are in `docs/re-notes/` (`pdb.md`, `anlz.md`).
  - `export.rs`: the export/sync pipeline. Keeps a manifest `PIONEER/rekordcraft.json` on the drive so later exports add to it; a drive written by rekordbox is handled specially (see stage 01 docs).
  - Import/interop: `rbxml.rs` (rekordbox xml), `tags.rs` (write edits back to file tags, preserving unknown frames), `applemusic/` (macOS only: read via iTunesLibrary.framework through objc2, edit via AppleScript).
- **`crates/engine` (`rekordcraft-engine`)** — real-time audio. A control registry using **Mixxx control names** (`[Channel1],play`, `[Master],crossfader`) shared by GUI, controller mappings and the audio thread. `Engine` is the app-side handle; `Core` runs on the audio thread and must never lock or allocate (atomics + lock-free queues; freed memory is handed back as `Garbage`). Output via cpal, time-stretch via signalsmith-stretch. Plan in `docs/PERFORMANCE.md` (Russian).
- **`crates/app` (`rekordcraft`, binary)** — the eframe/egui UI. `main.rs` holds the app state and `mod` list; `jobs.rs` runs background work (analysis on a worker pool, export on its own thread) and reports back through `Msg` over an mpsc channel that the UI polls each frame. `deck.rs`/`deck/` is the player UI driving the engine; `browser.rs`, `sidebar.rs`, `device.rs`, `preferences.rs` are the main views.

Correctness reference: generated files are compared **byte for byte** with real rekordbox exports, and `crates/core/tests/export_roundtrip.rs` reads exports back with the independent `rekordcrate` parser. Keep those tests green when touching `pdb.rs`, `anlz.rs` or `export.rs`. No rekordbox code is copied; formats come from public research (Deep Symmetry, rekordcrate, pyrekordbox).

## Docs

- `docs/PRD.md` and `docs/stages/NN-<slug>/{PRD,TRD,RESULT}.md` — per-stage specs; update them with the stage's work.
- `docs/FEATURES.md` — every user-facing feature; update it when behaviour changes.
- `docs/rekordbox-diff.md` (Russian) — what still differs from rekordbox.
- Task history: `.claude/history/`.
