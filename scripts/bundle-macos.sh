#!/bin/sh
# Build a minimal macOS app bundle: target/rekordcraft.app
set -e
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."
# UNIVERSAL=1: one binary for Apple silicon and Intel Macs (needs
# `rustup target add aarch64-apple-darwin x86_64-apple-darwin`).
if [ -n "$UNIVERSAL" ]; then
  cargo build --release -p rekordcraft --target aarch64-apple-darwin
  cargo build --release -p rekordcraft --target x86_64-apple-darwin
  mkdir -p target/universal
  lipo -create -output target/universal/rekordcraft \
    target/aarch64-apple-darwin/release/rekordcraft target/x86_64-apple-darwin/release/rekordcraft
  BIN=target/universal/rekordcraft
else
  cargo build --release -p rekordcraft
  BIN=target/release/rekordcraft
fi
APP=target/rekordcraft.app
# The version comes from the workspace Cargo.toml.
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/rekordcraft"
# The icon (redraw it with scripts/make-icon.py).
cp assets/rekordcraft.icns "$APP/Contents/Resources/rekordcraft.icns"
# Mixxx's controller mappings (scripts/sync-mixxx-controllers.sh).
cp -R assets/controllers "$APP/Contents/Resources/controllers"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>rekordcraft</string>
<key>CFBundleIdentifier</key><string>dev.rekordcraft.app</string>
<key>CFBundleExecutable</key><string>rekordcraft</string>
<key>CFBundleIconFile</key><string>rekordcraft</string>
<key>CFBundleDisplayName</key><string>rekordcraft</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>CFBundleVersion</key><string>$VERSION</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppleMusicUsageDescription</key><string>rekordcraft shows your Music library and playlists in its Apple Music section.</string>
<key>NSAppleEventsUsageDescription</key><string>rekordcraft adds, removes and reorders tracks in your Music playlists when you edit them in its Apple Music section.</string>
<key>NSMicrophoneUsageDescription</key><string>rekordcraft plays your microphone over the music when you turn on MIC ON in PERFORMANCE mode, and records the audio input you choose.</string>
<key>NSLocalNetworkUsageDescription</key><string>rekordcraft shares its tempo and beat with other apps on your network when you turn on Ableton Link.</string>
</dict></plist>
PLIST
# Ad-hoc signature over the whole bundle, so macOS sees it as one sealed app.
codesign --force --deep --sign - "$APP" >/dev/null
echo "$APP"
