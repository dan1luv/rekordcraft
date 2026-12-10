#!/bin/sh
# Copy Mixxx's controller mappings (res/controllers: *.midi.xml, *.hid.xml, *.bulk.xml and their
# JS) into assets/controllers, unchanged. They are Mixxx's work, GPL-2.0-or-later.
#
#   scripts/sync-mixxx-controllers.sh [tag]        # default: the tag in MIXXX_VERSION
#   MIXXX_SRC=/path/to/mixxx scripts/sync-mixxx-controllers.sh   # use a checkout you have
set -e
cd "$(dirname "$0")/.."
DEST=assets/controllers
TAG=${1:-$(cat "$DEST/MIXXX_VERSION" 2>/dev/null || echo 2.5.6)}

if [ -n "$MIXXX_SRC" ]; then
  SRC=$MIXXX_SRC
  TAG=$(git -C "$SRC" describe --tags --exact-match 2>/dev/null || echo "$TAG")
else
  TMP=$(mktemp -d)
  trap 'rm -rf "$TMP"' EXIT
  git clone --quiet --depth 1 --branch "$TAG" --filter=blob:none --sparse \
    https://github.com/mixxxdj/mixxx.git "$TMP/mixxx"
  git -C "$TMP/mixxx" sparse-checkout set res/controllers
  SRC=$TMP/mixxx
fi

# rekordcraft's own mappings (listed in REKORDCRAFT_OWN) survive the refresh.
KEEP=$(mktemp -d)
if [ -f "$DEST/REKORDCRAFT_OWN" ]; then
  cp "$DEST/REKORDCRAFT_OWN" "$KEEP/"
  while IFS= read -r f; do
    [ -n "$f" ] && [ -f "$DEST/$f" ] && cp "$DEST/$f" "$KEEP/"
  done < "$DEST/REKORDCRAFT_OWN"
fi
rm -rf "$DEST"
mkdir -p "$DEST"
cp -R "$SRC/res/controllers/." "$DEST/"
cp -R "$KEEP/." "$DEST/"
rm -rf "$KEEP"
echo "$TAG" > "$DEST/MIXXX_VERSION"
cat > "$DEST/ORIGIN.md" <<EOF
# Controller mappings from Mixxx

These files are copied unchanged from Mixxx $TAG (\`res/controllers\`,
https://github.com/mixxxdj/mixxx) by \`scripts/sync-mixxx-controllers.sh\`.
They are the work of Mixxx's contributors, licensed GPL-2.0-or-later; some bundled
JavaScript libraries carry their own compatible licences in their headers.
rekordcraft runs them with its own implementation of Mixxx's controller engine.
EOF
echo "Mixxx $TAG: $(ls "$DEST" | wc -l | tr -d ' ') files in $DEST"
