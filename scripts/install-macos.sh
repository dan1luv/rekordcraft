#!/bin/sh
# Build rekordcraft.app and install it into /Applications, so it opens from Launchpad,
# Spotlight and the Dock like any other app. Run it again after changes to update it.
set -e
cd "$(dirname "$0")/.."
sh scripts/bundle-macos.sh
DEST=/Applications/rekordcraft.app
# Quit a running copy so the new one replaces it cleanly.
pkill -x rekordcraft 2>/dev/null && sleep 1 || true
rm -rf "$DEST"
cp -R target/rekordcraft.app "$DEST"
# Tell Launch Services about the new bundle (and its icon).
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DEST"
touch "$DEST"
echo "$DEST"
