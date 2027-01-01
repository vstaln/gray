#!/bin/bash
set -euo pipefail

gui=$1 gray=$2 out=$3 version=$4
root=$(cd "$(dirname "$0")/../.." && pwd)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app=$stage/Gray.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$stage/icon.iconset"

cp "$gui" "$app/Contents/MacOS/gray-gui"
cp "$gray" "$app/Contents/MacOS/gray"
chmod 755 "$app/Contents/MacOS/gray-gui" "$app/Contents/MacOS/gray"
cp "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$app/Contents/Resources/"

for size in 16 32 128 256 512; do
    sips -z $size $size "$root/crates/gray-gui/assets/app-icon.png" --out "$stage/icon.iconset/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$root/crates/gray-gui/assets/app-icon.png" --out "$stage/icon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns -o "$app/Contents/Resources/Gray.icns" "$stage/icon.iconset"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Gray</string>
    <key>CFBundleIdentifier</key><string>id.alignment.gray</string>
    <key>CFBundleExecutable</key><string>gray-gui</string>
    <key>CFBundleIconFile</key><string>Gray</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version%%-*}</string>
    <key>CFBundleVersion</key><string>${version%%-*}</string>
    <key>CFBundleURLTypes</key>
    <array><dict>
        <key>CFBundleURLName</key><string>id.alignment.gray</string>
        <key>CFBundleURLSchemes</key><array><string>gray</string></array>
    </dict></array>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"

identity=-
options=()
if [ -n "${MACOS_CERT_P12:-}" ]; then
    keychain=$stage/sign.keychain-db
    password=$(uuidgen)
    echo "$MACOS_CERT_P12" | base64 --decode > "$stage/cert.p12"
    security create-keychain -p "$password" "$keychain"
    security set-keychain-settings -lut 3600 "$keychain"
    security unlock-keychain -p "$password" "$keychain"
    security import "$stage/cert.p12" -k "$keychain" -P "$MACOS_CERT_PASSWORD" -T /usr/bin/codesign
    security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
    security list-keychains -d user -s "$keychain" $(security list-keychains -d user | tr -d '"')
    identity=$(security find-identity -v -p codesigning "$keychain" | awk '/Developer ID Application/ {print $2; exit}')
    [ -n "$identity" ] || { echo "the certificate is not a Developer ID Application identity" >&2; exit 1; }
    options=(--options runtime --timestamp)
fi
codesign --force --sign "$identity" ${options[@]+"${options[@]}"} "$app/Contents/MacOS/gray"
codesign --force --sign "$identity" ${options[@]+"${options[@]}"} "$app"
codesign --verify --deep --strict "$app"

if [ "$identity" != - ] && [ -n "${APPLE_ID:-}" ]; then
    ditto -c -k --keepParent "$app" "$stage/notarize.zip"
    xcrun notarytool submit "$stage/notarize.zip" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" --wait
    xcrun stapler staple "$app"
    xcrun stapler validate "$app"
fi

ditto -c -k --keepParent "$app" "$out"
