#!/usr/bin/env bash
# EngineX-<version>-macos.pkg: for every Mac from macOS 11, with Apple or Intel chips. Runs on a Mac.
#
# macOS warns about programs from people it does not know. With an Apple Developer account it does not:
#   APP_IDENTITY="Developer ID Application: ..."  INSTALLER_IDENTITY="Developer ID Installer: ..."  NOTARY_PROFILE=<name>
. "$(dirname "$0")/common.sh"
cd "$ROOT"
export MACOSX_DEPLOYMENT_TARGET=11.0
TARGETS="${CARGO_TARGET_DIR:-$ROOT/target}"
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin
WORK="$DIST/macos"; rm -rf "$WORK"
APP="$WORK/root/Applications/EngineX.app/Contents"
mkdir -p "$APP/MacOS" "$APP/Resources" "$WORK/scripts"
lipo -create -output "$APP/MacOS/enginex" "$TARGETS/aarch64-apple-darwin/release/enginex" "$TARGETS/x86_64-apple-darwin/release/enginex"
ffmpeg_for darwin-arm64 "$WORK/ffmpeg-arm64"
ffmpeg_for darwin-x64 "$WORK/ffmpeg-x64"
if [ -z "${FFMPEG:-}" ]; then lipo -create -output "$APP/MacOS/ffmpeg" "$WORK/ffmpeg-arm64" "$WORK/ffmpeg-x64"; else cp "$WORK/ffmpeg-arm64" "$APP/MacOS/ffmpeg"; fi
papers "$APP/Resources/licences" darwin-arm64 darwin-x64
server_file "$APP/Resources"

SET="$WORK/icon.iconset"; mkdir -p "$SET"
for n in 16 32 128 256 512; do
  sips -z $n $n "$PACKAGING/icon.png" --out "$SET/icon_${n}x${n}.png" >/dev/null
  sips -z $((n * 2)) $((n * 2)) "$PACKAGING/icon.png" --out "$SET/icon_${n}x${n}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o "$APP/Resources/icon.icns"

cat > "$APP/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>org.enginex.app</string>
  <key>CFBundleName</key><string>EngineX</string>
  <key>CFBundleExecutable</key><string>enginex</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
</dict></plist>
PLIST

# A Mac with an Apple chip runs only signed programs. "-" is a signature without a name.
ID="${APP_IDENTITY:--}"; MORE=()
[ "$ID" = "-" ] || MORE=(--options runtime --timestamp)
for f in "$APP/MacOS/ffmpeg" "$APP/MacOS/enginex" "${APP%/Contents}"; do codesign --force "${MORE[@]+"${MORE[@]}"}" --sign "$ID" "$f"; done
codesign --verify --strict "${APP%/Contents}"

cat > "$WORK/scripts/postinstall" <<'SCRIPT'
#!/bin/sh
mkdir -p /usr/local/bin && ln -sf /Applications/EngineX.app/Contents/MacOS/enginex /usr/local/bin/enginex
# The installer works as root, and the app belongs to the person at the screen.
person="$(stat -f %Su /dev/console)"
if [ -n "$person" ] && [ "$person" != root ] && [ -z "$COMMAND_LINE_INSTALL" ]; then sudo -u "$person" open /Applications/EngineX.app || true; fi
exit 0
SCRIPT
chmod +x "$WORK/scripts/postinstall"
# Without this, macOS puts a new version where it finds an old copy of the app, wherever that is.
pkgbuild --analyze --root "$WORK/root" "$WORK/parts.plist" >/dev/null
plutil -replace 0.BundleIsRelocatable -bool NO "$WORK/parts.plist"
OUT="$DIST/EngineX-$VERSION-macos.pkg"
SIGN=(); [ -z "${INSTALLER_IDENTITY:-}" ] || SIGN=(--sign "$INSTALLER_IDENTITY" --timestamp)
pkgbuild --root "$WORK/root" --component-plist "$WORK/parts.plist" --scripts "$WORK/scripts" --identifier org.enginex.app --version "$VERSION" \
  --install-location / "${SIGN[@]+"${SIGN[@]}"}" "$OUT"
if [ -n "${NOTARY_PROFILE:-}" ]; then
  xcrun notarytool submit "$OUT" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$OUT"
fi
finished "$OUT"
