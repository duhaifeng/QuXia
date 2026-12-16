#!/usr/bin/env bash
set -euo pipefail
[[ $(uname -s) == Darwin ]] || { echo "macOS required" >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=11.0
source "$(dirname "$0")/native.sh"

libs=$(otool -L "$binary")
if [[ $libs == *WebKit.framework* ]]; then
    echo "Refusing to package a WebKit build: $binary" >&2
    exit 1
fi

app="$work/image/QuXia.app"
icons="$work/QuXia.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
install -m755 "$binary" "$app/Contents/MacOS/quxia"
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" packaging/icon.png --out "$icons/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" packaging/icon.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/QuXia.icns"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>QuXia</string>
    <key>CFBundleIdentifier</key><string>app.quxia.player</string>
    <key>CFBundleExecutable</key><string>quxia</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIconFile</key><string>QuXia.icns</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

dmg="QuXia_${version}_$(uname -m).dmg"
ln -s /Applications "$work/image/Applications"
hdiutil create -volname QuXia -srcfolder "$work/image" -format UDZO "$work/$dmg"

# Restore the last app if publishing is interrupted between the two renames.
if [[ -e "$out/QuXia.app" ]]; then
    trap 'if [[ -e "$work/previous.app" && ! -e "$out/QuXia.app" ]]; then
              mv "$work/previous.app" "$out/QuXia.app" || exit 1
          fi
          rm -rf "$work"' EXIT
    mv "$out/QuXia.app" "$work/previous.app"
fi
mv "$app" "$out/QuXia.app"
mv -f "$work/$dmg" "$out/$dmg"
echo "$out/QuXia.app"
echo "$out/$dmg"
