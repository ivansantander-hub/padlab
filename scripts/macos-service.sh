#!/usr/bin/env bash
# install: runs `probador-control daemon` at login so Xbox 360 clones wake on every plug-in.
# uninstall: removes it.
set -euo pipefail
cd "$(dirname "$0")/.."
LABEL=local.probador-control.wake
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
BIN="$HOME/Library/Application Support/ProbadorControl/probador-control"
case "${1:-install}" in
  install)
    cargo build --release
    mkdir -p "$(dirname "$BIN")"
    cp target/release/probador-control "$BIN"
    cat > "$PLIST" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>$LABEL</string>
<key>ProgramArguments</key><array><string>$BIN</string><string>daemon</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>
<key>StandardOutPath</key><string>$HOME/Library/Logs/probador-control.log</string>
<key>StandardErrorPath</key><string>$HOME/Library/Logs/probador-control.log</string>
</dict></plist>
PL
    launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
    launchctl bootstrap "gui/$(id -u)" "$PLIST"
    echo "service running; log: ~/Library/Logs/probador-control.log"
    ;;
  uninstall)
    launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
    rm -f "$PLIST" "$BIN"
    echo "service removed"
    ;;
  *) echo "usage: $0 [install|uninstall]"; exit 1 ;;
esac
