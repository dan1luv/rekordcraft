# Stage 02 — Faster release — RESULT

Status: written and checked locally; **waiting for the first dry run on GitHub** (needs a push).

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
- **Not yet**: the Windows build on Linux and the whole workflow — only a run on GitHub can
  check them.

## Known issues and debt

- The macOS runner queue (up to ~30 min seen) is outside our control.
- Caches unused for 7 days expire; a release after a quiet week builds from scratch.

## Next steps

1. Push the branch and run the dry run: `gh workflow run release.yml --ref feat/faster-release`.
2. Compare the `rekordcraft-dist` artifact with v0.8.1's files; record the job times here.
3. After merge to `main`, the first CI run fills the caches; the next tag shows the cached time.
