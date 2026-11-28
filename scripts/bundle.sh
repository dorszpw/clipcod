#!/bin/sh
# Build Clipcod.app (release) and optionally install it to ~/Applications.
# Usage: scripts/bundle.sh [--install]
set -eu
cd "$(dirname "$0")/.."

cargo build --release

APP=target/Clipcod.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp target/release/clipcod "$APP/Contents/MacOS/clipcod"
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
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Ad-hoc signature so macOS can remember the Accessibility permission.
codesign --force --sign - --identifier local.clipcod "$APP"
echo "Built $APP"

if [ "${1:-}" = "--install" ]; then
  mkdir -p "$HOME/Applications"
  pkill -x clipcod 2>/dev/null || true
  rm -rf "$HOME/Applications/Clipcod.app"
  cp -R "$APP" "$HOME/Applications/Clipcod.app"
  open "$HOME/Applications/Clipcod.app"
  echo "Installed and launched ~/Applications/Clipcod.app"
fi
