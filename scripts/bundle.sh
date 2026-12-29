#!/bin/bash
# Genera dist/Cleaner Mac.app, firmada solo para esta Mac.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -p cleaner-app
app="dist/Cleaner Mac.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/cleaner-mac "$app/Contents/MacOS/"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Cleaner Mac</string>
<key>CFBundleDisplayName</key><string>Cleaner Mac</string>
<key>CFBundleIdentifier</key><string>local.cleaner-mac</string>
<key>CFBundleExecutable</key><string>cleaner-mac</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleDevelopmentRegion</key><string>es</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppleEventsUsageDescription</key><string>Cleaner Mac pide a Finder que vacíe la Papelera cuando tú lo confirmas.</string>
</dict></plist>
PLIST
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Lista: $PWD/$app"
