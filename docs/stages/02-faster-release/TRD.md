# Stage 02 — Faster release — TRD

How the [PRD](PRD.md) is built.

## Release workflow (`.github/workflows/release.yml`)

Same triggers (`push` of a `v*` tag, `workflow_dispatch` for a dry run). Jobs:

| Job | Runner | Does | Cache key (`shared-key`) |
|---|---|---|---|
| `check` | ubuntu-latest | tag matches `Cargo.toml` (tag runs only) | — |
| `test` | macos-latest | `cargo test --release` | `test` |
| `macos` | macos-latest | `SKIP_TESTS=1 scripts/release-macos.sh`, upload `target/dist` | `macos` |
| `windows` | ubuntu-latest | `apt-get install gcc-mingw-w64-x86-64`, `scripts/release-windows.sh`, upload the zip | `windows` |
| `release` | ubuntu-latest | needs all above; download the files, write `SHA256SUMS`, then `gh release create … --draft` (tag) or upload `rekordcraft-dist` (manual run) | — |

`test`, `macos` and `windows` need `check`, so a wrong tag still stops everything at once.
Release jobs restore caches but do not save them (`save-if: false`): tag runs cannot share
caches with later tags anyway; caches come from `main`.

## CI workflow (`.github/workflows/ci.yml`, new)

- `pull_request` and `push` to `main`: job `test` (macos-latest, `cargo test --release`,
  `shared-key: test`).
- `push` to `main` only: jobs `macos-build` (`SKIP_TESTS=1 sh scripts/release-macos.sh`,
  `shared-key: macos`) and `windows-build` (`sh scripts/release-windows.sh`,
  `shared-key: windows`) — the same commands as the release jobs, so the caches match. They
  exist to fill the caches the release jobs read.
- Caches are saved only on `main` (`save-if: ${{ github.ref == 'refs/heads/main' }}`), so pull
  requests do not fill the 10 GB cache limit.
- `concurrency` per ref with `cancel-in-progress` for pull requests.

GitHub lets a tag run restore caches made on the default branch; that is why the caches are
filled on `main`.
 
## Scripts

- `release-macos.sh`: `cargo test --release` is skipped when `SKIP_TESTS` is set (CI runs tests
  in its own job). By hand it still runs the tests.
- `release-windows.sh`: runs on Linux (`x86_64-w64-mingw32-gcc`, `-strip`, `zip`, `shasum`
  are there). Its `SHA256SUMS` line used `*.dmg *.zip`, which fails under `set -e` when there is
  no `.dmg` (Windows on its own runner); it now sums the files that exist. By hand after
  `release-macos.sh` it still covers both.
- The `release` job writes the final `SHA256SUMS` over all three files.

## Docs

`docs/RELEASING.md`: the job layout, times, cache from `main`, the dry run; the manual release
section is unchanged. `docs/PRD.md`: stage 02 in the list.

## Test plan

Workflows cannot run locally. Checks before the push:

- `actionlint` on both workflow files if available, else a YAML parse.
- `SKIP_TESTS=1 sh scripts/release-macos.sh` locally (skips tests, builds the files).
- The Windows cross-build on Linux is checked by the first CI run.

After the push (needs your go-ahead): a dry run with
`gh workflow run release.yml --ref feat/faster-release`, then compare the artifact's files with
v0.8.1's (names, the `.exe` starts, the app opens). The cache speed-up shows only after the
change is on `main` and a tag is pushed.

## Risks

- **Windows on Linux**: `winresource` needs `x86_64-w64-mingw32-windres` (in
  `binutils-mingw-w64-x86-64`, pulled in by the gcc package); vendored OpenSSL needs `perl` and
  `make` (present on ubuntu runners). Caught by the dry run.
- **Two macOS jobs** wait in the macOS queue at the same time; the free plan allows 5 at once.
- **Cache size**: three keys of release builds, about 1–3 GB each, under the 10 GB limit;
  unused caches expire after 7 days, so a release long after the last push to `main` builds
  from scratch (still parallel).
