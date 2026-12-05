#!/bin/sh
# Build a universal Clipcod.app and wrap it in a drag-to-Applications disk image.
# Output: target/Clipcod-<version>.dmg
set -eu
cd "$(dirname "$0")/.."
scripts/bundle.sh --universal

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
STAGE=target/dmg-stage
DMG=target/Clipcod-$VERSION.dmg
rm -rf "$STAGE" "$DMG"
mkdir -p "$STAGE"
cp -R target/Clipcod.app "$STAGE/"
ln -s /Applications "$STAGE/Applications"
cp LICENSE "$STAGE/LICENSE.txt"
cp target/Clipcod.app/Contents/Resources/THIRD_PARTY_LICENSES.txt "$STAGE/"
hdiutil create -volname "Clipcod $VERSION" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"
echo "Built $DMG"
