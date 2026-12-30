#!/usr/bin/env bash
# EngineX-<version>-windows.exe: one double click installs EngineX for this person, without a password, and opens it.
# Runs in Git Bash and needs NSIS. SIGN is a command that signs the file it is given (none: the installer is not signed).
. "$(dirname "$0")/common.sh"
export PYTHON="${PYTHON:-python}"
cd "$ROOT"
cargo build --release --locked
BUILT="$(cygpath -u "${CARGO_TARGET_DIR:-$ROOT/target}")/release"
IN="$DIST/windows"; rm -rf "$IN"; mkdir -p "$IN"
cp "$BUILT/enginex.exe" "$BUILT/enginex-window.exe" "$IN/"; cp "$PACKAGING/icon.ico" "$IN/"
papers "$IN/licences"
no_ffmpeg "$IN"
if [ -n "${SIGN:-}" ]; then for f in enginex enginex-window; do $SIGN "$(cygpath -w "$IN/$f.exe")"; done; fi
OUT="$DIST/EngineX-$VERSION-windows.exe"
makensis -V2 -INPUTCHARSET UTF8 ${SIGN:+"-DSIGN=$SIGN"} "-DVERSION=$VERSION" "-DIN=$(cygpath -w "$IN")" "-DOUT=$(cygpath -w "$OUT")" "$(cygpath -w "$PACKAGING/windows.nsi")"
if [ -n "${SIGN:-}" ]; then $SIGN "$(cygpath -w "$OUT")"; fi
finished "$OUT"
