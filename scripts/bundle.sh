#!/bin/sh
# Build "Rusty Notepad.app" in dist/.
set -eu
cd "$(dirname "$0")/.."

cargo build --release

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
APP="dist/Rusty Notepad.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/rusty-notepad "$APP/Contents/MacOS/rusty-notepad"
# Cursor and info bar images used by Scintilla's Cocoa backend; like its
# Xcode project, combine the 1x/2x PNGs into multi-resolution TIFFs.
for img in mac_cursor_busy mac_cursor_flipped info_bar_bg; do
    tiffutil -cathidpicheck "vendor/scintilla/cocoa/res/$img.png" "vendor/scintilla/cocoa/res/$img@2x.png" \
        -out "$APP/Contents/Resources/$img.tiff" >/dev/null 2>&1
done
cp resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
sed "s/__VERSION__/$VERSION/g" scripts/Info.plist > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"
# Ad-hoc signature so Gatekeeper accepts the locally built bundle.
codesign --force --sign - "$APP" >/dev/null 2>&1 || true

echo "Built $APP"
