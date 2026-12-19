#!/usr/bin/env bash
# Builds the release binary and installs it as ~/Applications/Probador de control.app.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
APP="$HOME/Applications/Probador de control.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/probador-control "$APP/Contents/MacOS/probador-control"
cp assets/icon/icon.icns "$APP/Contents/Resources/icon.icns"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Probador de control</string>
<key>CFBundleIdentifier</key><string>local.probador-control</string>
<key>CFBundleExecutable</key><string>probador-control</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundleShortVersionString</key><string>VERSION</string>
<key>NSHighResolutionCapable</key><true/>
<key>GCSupportsControllerUserInteraction</key><true/>
</dict></plist>
PLIST
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sed -i '' "s/VERSION/$VERSION/" "$APP/Contents/Info.plist"
# A fixed designated requirement (the bundle id) lets macOS keep the Accessibility grant across
# rebuilds; a plain ad-hoc signature ties it to each build's hash.
codesign --force -s - -r='designated => identifier "local.probador-control"' "$APP"
echo "installed $APP"
