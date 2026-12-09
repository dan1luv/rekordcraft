# Stage 02 — Faster release — RESULT

Status: done; dry run passed on GitHub (no cache yet). The cached speed-up shows after merge.

## What was done

- `release.yml`: jobs `check` → `test` (macOS) + `macos` + `windows` (Linux, mingw-w64) in
  parallel → `release` (checksums, draft or dry-run artifact). Rust caches restored with
  `Swatinem/rust-cache@v2`, not saved.
- `ci.yml` (new): tests on pull requests and pushes to `main`; on `main` also the macOS and
  Windows release builds, saving the caches the release reads.
- `release-macos.sh`: `SKIP_TESTS` skips the tests (CI only).
- `release-windows.sh`: `SHA256SUMS` sums the files that exist, so it runs alone on Linux.
- `docs/RELEASING.md`: the new job layout, cache and times.

## Deviations from PRD / TRD

- `ci.yml` builds with the release scripts themselves rather than bare `cargo build`, so the
  commands, and with them the caches, match the release jobs exactly.
- `release-windows.sh` needed a fix not foreseen in the TRD: its checksum line failed under
  `set -e` without a `.dmg`.
- The branch starts from `main`, not from stage 01's branch, so stage 02 is not yet in the
  stage list of `docs/PRD.md` (that file arrives with stage 01's pull request); add it after
  that merge.

## How it was checked

- Both workflow files parse as YAML (Ruby); `actionlint` is not installed, so not run.
- The checksum line run under `sh` with and without a `.dmg`.
- `SKIP_TESTS=1 sh scripts/release-macos.sh` locally: the `.dmg` and `.zip` built, tests
  skipped (2.5 min on an M-series Mac with a warm local cache).
- `cargo test --workspace` passes.
- **Dry run** from the branch (run 48295776061, 2026-12-09, empty caches): all jobs passed,
  **9 min** from start to the artifact (v0.8.1: 1 h 18 min, of which 28 min queue).

  | Job | Runner | Time |
  |---|---|---|
  | check | Linux | 3 s |
  | test | macOS | 2 min 42 s |
  | macos | macOS | 5 min 14 s |
  | windows | Linux | 8 min 37 s |
  | release | Linux | 11 s |

  No queue for the macOS runners this time. The artifact holds the same three files as
  v0.8.1 (sizes within 0.4 %), `SHA256SUMS` checks out, the app is universal
  (`x86_64 arm64`), and `rekordcraft.exe` is a PE32+ GUI binary that names only Windows'
  own DLLs (no mingw runtime DLLs).

## Known issues and debt

- The macOS runner queue (up to ~30 min seen) is outside our control.
- Caches unused for 7 days expire; a release after a quiet week builds from scratch.

## Next steps

1. After merge to `main`, the first CI run fills the caches; the next tag shows the cached
   time (the Windows job is now the longest, so it gains most).
2. Start the Windows `.exe` once on a real Windows machine before publishing the next release.
