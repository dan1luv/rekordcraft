#!/bin/sh
# Cross-build the Windows download on a Mac into target/dist:
#   rekordcraft-<version>-windows-x64.zip  (rekordcraft.exe, README, LICENSE)
# Needs the mingw-w64 toolchain: brew install mingw-w64 (macOS) or
# apt-get install gcc-mingw-w64-x86-64 (Linux, as in CI).
# By hand, run it after release-macos.sh (which empties target/dist); SHA256SUMS then covers both.
set -e
cd "$(dirname "$0")/.."
TARGET=x86_64-pc-windows-gnu
rustup target add "$TARGET" >/dev/null
command -v x86_64-w64-mingw32-gcc >/dev/null || { echo "x86_64-w64-mingw32-gcc not found: brew install mingw-w64" >&2; exit 1; }
# Static C runtime: the .exe needs no DLLs beside Windows' own.
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static"
cargo build --release --target "$TARGET" -p rekordcraft
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
NAME="rekordcraft-$VERSION-windows-x64"
DIST=target/dist
STAGE="$DIST/$NAME"
rm -rf "$STAGE" "$DIST/$NAME.zip"
mkdir -p "$STAGE"
cp "target/$TARGET/release/rekordcraft.exe" "$STAGE/"
x86_64-w64-mingw32-strip "$STAGE/rekordcraft.exe"
cp LICENSE "$STAGE/LICENSE.txt"
cp README.md "$STAGE/README.md"
(cd "$DIST" && zip -qr "$NAME.zip" "$NAME")
rm -rf "$STAGE"
# Sums of what is there: the macOS files too when release-macos.sh ran first (CI builds
# Windows on its own runner and writes the final sums later).
(cd "$DIST" && ls *.dmg *.zip 2>/dev/null | xargs shasum -a 256 > SHA256SUMS)
ls -l "$DIST"
