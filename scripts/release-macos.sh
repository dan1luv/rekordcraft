#!/bin/sh
# Build the release downloads for macOS into target/dist:
#   rekordcraft-<version>-macos.dmg  (drag the app onto Applications)
#   rekordcraft-<version>-macos.zip
# One universal app for Apple silicon and Intel Macs.
# The app is ad-hoc signed, not notarized: see "Install" in the README.
set -e
cd "$(dirname "$0")/.."
# CI runs the tests in a job of their own and sets SKIP_TESTS.
[ -n "$SKIP_TESTS" ] || cargo test --release
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
UNIVERSAL=1 sh scripts/bundle-macos.sh
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
NAME="rekordcraft-$VERSION-macos"
DIST=target/dist
rm -rf "$DIST"
mkdir -p "$DIST/dmg"
cp -R target/rekordcraft.app "$DIST/dmg/"
ln -s /Applications "$DIST/dmg/Applications"
hdiutil create -quiet -volname "rekordcraft $VERSION" -srcfolder "$DIST/dmg" -format UDZO "$DIST/$NAME.dmg"
rm -rf "$DIST/dmg"
ditto -c -k --keepParent target/rekordcraft.app "$DIST/$NAME.zip"
(cd "$DIST" && shasum -a 256 *.dmg *.zip > SHA256SUMS)
ls -l "$DIST"
