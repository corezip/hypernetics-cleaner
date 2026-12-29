#!/bin/bash
# Genera dist/Hypernetics Cleaner.app (Apple Silicon e Intel) y su instalador .dmg.
# Firma local, sin certificar por Apple. Requiere: rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
export MACOSX_DEPLOYMENT_TARGET=13.0
# Sin rutas de quien compila dentro del binario.
export RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=."
cargo build --release -p cleaner-app --target aarch64-apple-darwin --target x86_64-apple-darwin
app="dist/Hypernetics Cleaner.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create target/{aarch64,x86_64}-apple-darwin/release/hypernetics-cleaner -output "$app/Contents/MacOS/hypernetics-cleaner"
cp crates/app/assets/icon.icns "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Hypernetics Cleaner</string>
<key>CFBundleDisplayName</key><string>Hypernetics Cleaner</string>
<key>CFBundleIdentifier</key><string>mx.com.hypernetics.cleaner</string>
<key>CFBundleExecutable</key><string>hypernetics-cleaner</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleDevelopmentRegion</key><string>es</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppleEventsUsageDescription</key><string>Hypernetics Cleaner pide a Finder que vacíe la Papelera cuando tú lo confirmas.</string>
</dict></plist>
PLIST
codesign --force --sign - "$app"
codesign --verify --strict "$app"
dmg="dist/Hypernetics-Cleaner-$version.dmg"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -ov -volname "Hypernetics Cleaner" -srcfolder "$stage" -format UDZO "$dmg"
echo "Lista: $PWD/$app"
echo "Instalador: $PWD/$dmg"
