# rekordcraft

## Delegation

The main session (Opus) plans, decides and reviews; routine work goes to cheaper agents.

- Searches and reading many files, grepping logs or test output: delegate to the `scout` agent (Haiku).
- Mechanical edits with a clear spec, tests from a given spec, clippy fixes, docs updates: delegate to the `implementer` agent (Sonnet).
- Keep in the main session: rekordbox reverse engineering (Ghidra, decompiled notes in docs/re-notes), the audio engine (crates/engine), controller logic (crates/control, assets/controllers), design decisions, changes that span several subsystems, and reviewing every subagent result before reporting it.
- Do it yourself instead of delegating when it takes only a few tool calls: a subagent starts without context.

## Rules

Project hard rules (branches and PRs, licence, checks before a PR, how to fix bugs) are in `AGENTS.md`; they apply here too.

## Commands

```sh
cargo run --release -p rekordcraft            # run the app
cargo test --release --workspace              # all tests (CI runs `cargo test --release` on macOS)
cargo test --release -p rekordcraft-core      # one crate
cargo test --release -p rekordcraft-core --test export_roundtrip   # one integration test file
cargo test --release -p rekordcraft-engine <name_filter>           # one test by name
cargo clippy --workspace --all-targets        # no new warnings; the binrw future-incompat note is known
```

CI (`.github/workflows/ci.yml`) runs only the tests; there is no clippy or fmt gate. Run `cargo fmt` only on files you changed.

Benchmarks and tools are examples in `crates/*/examples/`, e.g.:

```sh
cargo run --release -p rekordcraft-core --example bench_grid -- 120   # BPM/grid vs rekordbox's ANLZ under ~/Library/Pioneer/rekordbox/share
cargo run --release -p rekordcraft-core --example bench_key -- 1200   # key detection vs library keys
cargo run -p rekordcraft-core --example dump_pdb -- /Volumes/USB/PIONEER/rekordbox/export.pdb
cargo run --release -p rekordcraft-engine --example smoke
cargo run -p rekordcraft-control --example devices                    # list MIDI/HID controllers
```

Packaging: `scripts/install-macos.sh` (build + copy to /Applications), `scripts/release-macos.sh` (universal .dmg/.zip in `target/dist`; `SKIP_TESTS=1` skips tests), `scripts/release-windows.sh` (cross-build with mingw-w64). Under Wine use `WGPU_BACKEND=vulkan`. The version lives only in the workspace `Cargo.toml`; releases are tag-driven, see `docs/RELEASING.md`.

## Architecture

Workspace of four crates:

- **`crates/core` (`rekordcraft-core`)**: no UI. Library, analysis, import, export.
  - `library.rs`: the collection, stored as `library.json` (atomic write via `.tmp` + rename) and per-track `analysis/<id>.json` in the app data dir (`~/Library/Application Support/rekordcraft/`, `%APPDATA%\rekordcraft`).
  - `analysis.rs` (decode with symphonia, waveforms) → `beat.rs` (tempo/grid/downbeat), `key.rs`, `phrase.rs` (phrases + `PSSI`). Algorithms are documented in each module's `//!` header.
  - Device formats: `pdb.rs` (`export.pdb` / `exportExt.pdb`, DeviceSQL pages), `anlz.rs` (`ANLZ0000.DAT/.EXT`), `onelib.rs` (`exportLibrary.db`, SQLCipher, for newer players), `mp3.rs` (track length the way rekordbox measures it). Byte layouts are in `docs/re-notes/` (`pdb.md`, `anlz.md`).
  - `export.rs`: the export/sync pipeline. Keeps a manifest `PIONEER/rekordcraft.json` on the drive so later exports add to it; a drive written by rekordbox is handled specially (see `docs/stages/01-keep-rekordbox-library/`).
  - Import/interop: `rbxml.rs` (rekordbox xml), `tags.rs` (write edits back to file tags, keeping frames lofty does not know).
- **`crates/engine` (`rekordcraft-engine`)**: real-time audio. A control registry using **Mixxx control names** (`[Channel1],play`, `[Master],crossfader`) shared by the GUI, the controller crate and the audio thread. `Engine` is the app-side handle; `Core` runs on the audio thread and must never lock or allocate (atomics + lock-free queues; freed memory is handed back as `Garbage`). Output via cpal, time-stretch via signalsmith-stretch. Plan in `docs/PERFORMANCE.md` (Russian).
- **`crates/control` (`rekordcraft-control`)**: DJ controllers. Runs Mixxx's controller mappings (`*.midi.xml` / `*.hid.xml` + JS, from `assets/controllers/`) unchanged on the engine's controls: `mapping.rs` reads the XML, `script.rs` is a QuickJS runtime with Mixxx's script API (`prelude.js`), `manager.rs` opens MIDI (midir) and HID (hidapi) devices on one thread, `surface.rs` adds the Mixxx controls the engine does not register (library/app actions go to the app as `AppAction`).
- **`crates/app` (`rekordcraft`, binary)**: the eframe/egui UI. `main.rs` holds the app state and `mod` list; `jobs.rs` runs background work (analysis on a worker pool, export on its own thread) and reports back through `Msg` over an mpsc channel that the UI polls each frame. `deck.rs`/`deck/` and `perform.rs`/`perform/` drive the engine; `browser.rs`, `sidebar.rs`, `device.rs`, `preferences.rs` are the main views.

Correctness reference: generated files are compared **byte for byte** with real rekordbox exports, and `crates/core/tests/export_roundtrip.rs` reads exports back with the independent `rekordcrate` parser. Keep those tests green when touching `pdb.rs`, `anlz.rs` or `export.rs`.

## Docs

- `docs/PRD.md` and `docs/stages/NN-<slug>/{PRD,TRD,RESULT}.md`: per-stage specs; update them with the stage's work.
- `docs/FEATURES.md`: every user-facing feature; update it when behaviour changes.
- `docs/rekordbox-diff.md` (Russian): what still differs from rekordbox.
