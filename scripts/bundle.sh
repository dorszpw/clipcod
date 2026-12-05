#!/bin/sh
# Build Clipcod.app (release) and optionally install it to ~/Applications.
# Usage: scripts/bundle.sh [--install] [--universal]
#   --universal  build for Apple Silicon and Intel and merge them into one binary
set -eu
cd "$(dirname "$0")/.."

INSTALL=0; UNIVERSAL=0
for a in "$@"; do
  case "$a" in
    --install) INSTALL=1 ;;
    --universal) UNIVERSAL=1 ;;
    *) echo "unknown option $a" >&2; exit 1 ;;
  esac
done

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

if [ "$UNIVERSAL" = 1 ]; then
  cargo build --release --target aarch64-apple-darwin
  cargo build --release --target x86_64-apple-darwin
  BIN=target/clipcod-universal
  lipo -create -output "$BIN" \
    target/aarch64-apple-darwin/release/clipcod \
    target/x86_64-apple-darwin/release/clipcod
else
  cargo build --release
  BIN=target/release/clipcod
fi

APP=target/Clipcod.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$BIN" "$APP/Contents/MacOS/clipcod"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Clipcod</string>
  <key>CFBundleDisplayName</key><string>Clipcod</string>
  <key>CFBundleIdentifier</key><string>local.clipcod</string>
  <key>CFBundleExecutable</key><string>clipcod</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>__VERSION__</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
sed -i '' "s/__VERSION__/$VERSION/" "$APP/Contents/Info.plist"

# License notices for Clipcod and everything compiled into it.
mkdir -p "$APP/Contents/Resources"
cp LICENSE "$APP/Contents/Resources/LICENSE.txt"
python3 scripts/third_party_licenses.py "$APP/Contents/Resources/THIRD_PARTY_LICENSES.txt"

# Ad-hoc signature so macOS can remember the Accessibility permission.
codesign --force --sign - --identifier local.clipcod "$APP"
echo "Built $APP"

if [ "$INSTALL" = 1 ]; then
  mkdir -p "$HOME/Applications"
  pkill -x clipcod 2>/dev/null || true
  rm -rf "$HOME/Applications/Clipcod.app"
  cp -R "$APP" "$HOME/Applications/Clipcod.app"
  open "$HOME/Applications/Clipcod.app"
  echo "Installed and launched ~/Applications/Clipcod.app"
fi
