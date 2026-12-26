#!/usr/bin/env bash
# Builds the release binary and installs it as ~/Applications/PadLab.app.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
APP="$HOME/Applications/PadLab.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/padlab "$APP/Contents/MacOS/padlab"
cp assets/icon/icon.icns "$APP/Contents/Resources/icon.icns"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>PadLab</string>
<key>CFBundleIdentifier</key><string>local.padlab</string>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleLocalizations</key><array><string>en</string><string>es</string></array>
<key>NSMicrophoneUsageDescription</key><string>To dictate in any app and answer your Claude Code sessions by voice.</string>
<key>NSLocalNetworkUsageDescription</key><string>To find and control your TV, when you turn TV control on.</string>
<key>CFBundleExecutable</key><string>padlab</string>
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
codesign --force -s - -r='designated => identifier "local.padlab"' "$APP"
echo "installed $APP"
