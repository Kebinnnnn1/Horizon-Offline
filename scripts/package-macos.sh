#!/usr/bin/env bash
set -euo pipefail

# Packages a compiled macOS HorizonOffline binary into:
#   - dist/macos/Horizon Offline.app (ad-hoc signed, with AppIcon.icns + Info.plist)
#   - dist/macos/Horizon-Offline-<version>-macOS-universal.dmg (drag-to-Applications installer)
#   - dist/macos/Horizon-Offline-<version>-macOS-universal.zip
#   - dist/macos/SHA256SUMS-macos.txt

VERSION="${1:-0.1.0}"
BINARY="${2:-target/release/HorizonOffline}"
ENGINE_DIR="${3:-}"
OUT_DIR="dist/macos"
APP_NAME="Horizon Offline"
APP_BUNDLE="${OUT_DIR}/${APP_NAME}.app"
DMG_NAME="Horizon-Offline-${VERSION}-macOS-universal.dmg"
ZIP_NAME="Horizon-Offline-${VERSION}-macOS-universal.zip"

if [[ ! -f "$BINARY" ]]; then
  echo "ERROR: macOS binary not found at $BINARY" >&2
  exit 1
fi

rm -rf "$OUT_DIR"
mkdir -p "${APP_BUNDLE}/Contents/MacOS" "${APP_BUNDLE}/Contents/Resources"

cp "$BINARY" "${APP_BUNDLE}/Contents/MacOS/HorizonOffline"
chmod +x "${APP_BUNDLE}/Contents/MacOS/HorizonOffline"

# Build AppIcon.icns from assets/app_icon.png using native macOS sips + iconutil
ICONSET="${OUT_DIR}/AppIcon.iconset"
mkdir -p "$ICONSET"
for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" "assets/app_icon.png" --out "${ICONSET}/icon_${sz}x${sz}.png" >/dev/null
  sz2=$((sz * 2))
  sips -z "$sz2" "$sz2" "assets/app_icon.png" --out "${ICONSET}/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "${APP_BUNDLE}/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET"

# Optionally bundle a macOS Horizon engine into Contents/Resources/horizon
if [[ -n "$ENGINE_DIR" && -d "$ENGINE_DIR" ]]; then
  mkdir -p "${APP_BUNDLE}/Contents/Resources/horizon"
  cp -R "${ENGINE_DIR}/." "${APP_BUNDLE}/Contents/Resources/horizon/"
  for tool in horizon-client horizon-prepare horizon-server horizon-ctl; do
    if [[ -f "${APP_BUNDLE}/Contents/Resources/horizon/${tool}" ]]; then
      chmod +x "${APP_BUNDLE}/Contents/Resources/horizon/${tool}"
    fi
  done
  echo "Bundled macOS Horizon engine into ${APP_BUNDLE}/Contents/Resources/horizon"
fi

cat > "${APP_BUNDLE}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Horizon Offline</string>
  <key>CFBundleExecutable</key>
  <string>HorizonOffline</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>com.kebinnnnn1.horizon-offline</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Horizon Offline</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.games</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
EOF

# Ad-hoc sign so Apple Silicon macOS executes the bundle cleanly
codesign --force --deep --sign - "$APP_BUNDLE"

# Create drag-to-Applications DMG
DMG_STAGE="${OUT_DIR}/dmg-stage"
mkdir -p "$DMG_STAGE"
cp -R "$APP_BUNDLE" "${DMG_STAGE}/"
ln -s /Applications "${DMG_STAGE}/Applications"
hdiutil create \
  -volname "Horizon Offline" \
  -srcfolder "$DMG_STAGE" \
  -ov \
  -format UDZO \
  "${OUT_DIR}/${DMG_NAME}" >/dev/null
rm -rf "$DMG_STAGE"

# Also produce a direct .zip of Horizon Offline.app
(cd "$OUT_DIR" && ditto -c -k --sequesterRsrc --keepParent "${APP_NAME}.app" "$ZIP_NAME")

# Generate SHA-256 checksums
(cd "$OUT_DIR" && shasum -a 256 "$DMG_NAME" "$ZIP_NAME" > SHA256SUMS-macos.txt)
cat "${OUT_DIR}/SHA256SUMS-macos.txt"
