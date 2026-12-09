# Stage 02 — Faster release — PRD

## Why

The release workflow for v0.8.1 took 1 h 18 min: 28 min waiting for a macOS runner, 20 min
for tests and the macOS build, 30 min for the Windows build — all in one job on one Mac, every
time from scratch. Releasing often is free (public repository), but slow. There is also no check
on pull requests: tests only run when a release is built.

## User stories

1. As the maintainer, I push a version tag and get the draft release much sooner.
2. As the maintainer, every pull request and every push to `main` runs the tests, so a broken
   change is seen before a release.
3. As the maintainer, the manual release (`scripts/release-*.sh` on a Mac) still works as
   documented.

## Acceptance criteria

1. The release workflow builds macOS, Windows and runs the tests in **parallel jobs**; the
   Windows build runs on a Linux runner (mingw-w64), not on the Mac.
2. A final job makes the draft release (tag) or keeps the files as an artifact (manual run)
   only when all three jobs pass; `SHA256SUMS` covers the `.dmg` and both `.zip` files.
3. The Rust build is cached (`Swatinem/rust-cache`); a CI workflow on pushes to `main` fills the
   caches the release jobs read, and runs the tests; pull requests run the tests.
4. Release time without a cache is at most about 25 min of build time (queue not counted), and
   with a warm cache about 10 min.
5. The downloads are the same as before: the universal macOS `.dmg` and `.zip`, the Windows
   `.zip` with `rekordcraft.exe`, `LICENSE.txt`, `README.md`.
6. `scripts/release-macos.sh` and `scripts/release-windows.sh` keep working by hand as in
   `docs/RELEASING.md`; RELEASING.md describes the new jobs and times.

## Out of scope

- The macOS runner queue (GitHub's, not ours).
- Signing and notarization.
- Building the two macOS architectures on separate runners.
