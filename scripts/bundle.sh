#!/bin/sh
# Build Clipjar.app (release) and optionally install it to ~/Applications.
# Usage: scripts/bundle.sh [--install]
set -eu
cd "$(dirname "$0")/.."

cargo build --release

APP=target/Clipjar.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp target/release/clipjar "$APP/Contents/MacOS/clipjar"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Clipjar</string>
  <key>CFBundleDisplayName</key><string>Clipjar</string>
  <key>CFBundleIdentifier</key><string>local.clipjar</string>
  <key>CFBundleExecutable</key><string>clipjar</string>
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
codesign --force --sign - --identifier local.clipjar "$APP"
echo "Built $APP"

if [ "${1:-}" = "--install" ]; then
  mkdir -p "$HOME/Applications"
  pkill -x clipjar 2>/dev/null || true
  rm -rf "$HOME/Applications/Clipjar.app"
  cp -R "$APP" "$HOME/Applications/Clipjar.app"
  open "$HOME/Applications/Clipjar.app"
  echo "Installed and launched ~/Applications/Clipjar.app"
fi
