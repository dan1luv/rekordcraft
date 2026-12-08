# Releasing

Releases are built by GitHub Actions ([.github/workflows/release.yml](../.github/workflows/release.yml))
when a version tag is pushed. The workflow runs the same scripts as a manual release, on a macOS runner:

- `scripts/release-macos.sh`: runs `cargo test --release`, then builds the universal app
  (Apple silicon + Intel), `rekordcraft-<version>-macos.dmg` and `.zip`;
- `scripts/release-windows.sh`: cross-builds `rekordcraft-<version>-windows-x64.zip` with mingw-w64;
- `SHA256SUMS` for all three files.

It then creates a **draft pre-release** with these files attached. Nothing is public until you publish
the draft.

## Make a release

1. **Set the version** in the workspace `Cargo.toml` (`[workspace.package] version`), e.g. `0.9.0`.
   Run `cargo build` once so `Cargo.lock` picks up the new version.
2. **Commit and push** to `main`:
   ```sh
   git add Cargo.toml Cargo.lock
   git commit -m "Version 0.9.0"
   git push origin main
   ```
3. **Tag and push the tag.** The tag must be `v` + the version in `Cargo.toml`, or the workflow stops:
   ```sh
   git tag v0.9.0
   git push origin v0.9.0
   ```
4. **Wait for the build** (about 15–25 minutes): Actions tab › Release, or
   `gh run watch $(gh run list --workflow release.yml --limit 1 --json databaseId -q '.[0].databaseId')`.
5. **Edit the draft** on the Releases page: the notes are generated from merged pull requests; add what
   matters to DJs (new features, known issues, "not yet tested on a CDJ/XDJ" while that is true).
   Download the files once and start the app on macOS (and Windows, if you can).
6. **Publish** the draft. Untick "Set as a pre-release" once the build has been played on real players.

## Dry run

Actions tab › Release › **Run workflow** (pick a branch). It builds everything and keeps the files as a
workflow artifact (`rekordcraft-dist`), without making a release. Use it after changing the scripts or
the workflow.

## If something goes wrong

- **Tag does not match `Cargo.toml`:** delete the tag, fix the version, tag again:
  ```sh
  git push --delete origin v0.9.0 && git tag -d v0.9.0
  ```
- **Build failed after the tag:** fix it on `main`, then move the tag to the fixed commit (same commands
  as above, then tag and push again). Delete the draft release first if one was made.
- **A file is wrong in a published release:** do not replace files in place, people may have checked
  `SHA256SUMS`. Make a new patch version (`0.9.1`).

## Manual release (without CI)

On a Mac with Rust installed through [rustup](https://rustup.rs) (the scripts call `rustup target add`;
Homebrew's `rust` will not work) and `brew install mingw-w64`:

```sh
scripts/release-macos.sh      # empties target/dist, then builds the macOS files
scripts/release-windows.sh    # adds the Windows zip and rewrites SHA256SUMS
gh release create v0.9.0 target/dist/*.dmg target/dist/*.zip target/dist/SHA256SUMS \
  --draft --prerelease --title "rekordcraft 0.9.0 (pre-release)"
```

Run `release-windows.sh` after `release-macos.sh`, not alone: on its own it finds no `.dmg` and stops
at the `SHA256SUMS` step.

## Signing

The macOS app is ad-hoc signed and not notarized, and the Windows `.exe` is not signed. Users have to
allow them by hand (see README › Install). Notarization needs an Apple Developer account and its
certificate stored as repository secrets; it is not set up.
