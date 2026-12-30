#!/usr/bin/env bash
# EngineX-<version>-windows.exe: one double click installs EngineX for this person, without a password, and opens it.
# Runs in Git Bash and needs NSIS. SIGN is a command that signs the file it is given (none: the installer is not signed).
. "$(dirname "$0")/common.sh"
export PYTHON="${PYTHON:-python}"
cd "$ROOT"
cargo build --release --locked
BUILT="$(cygpath -u "${CARGO_TARGET_DIR:-$ROOT/target}")/release/enginex.exe"
IN="$DIST/windows"; rm -rf "$IN"; mkdir -p "$IN"
cp "$BUILT" "$IN/"; cp "$PACKAGING/icon.ico" "$IN/"
ffmpeg_for win32-x64 "$IN/ffmpeg.exe"
papers "$IN/licences" win32-x64
server_file "$IN"
if [ -n "${SIGN:-}" ]; then $SIGN "$(cygpath -w "$IN/enginex.exe")"; fi
OUT="$DIST/EngineX-$VERSION-windows.exe"
makensis -V2 -INPUTCHARSET UTF8 "-DVERSION=$VERSION" "-DIN=$(cygpath -w "$IN")" "-DOUT=$(cygpath -w "$OUT")" "$(cygpath -w "$PACKAGING/windows.nsi")"
if [ -n "${SIGN:-}" ]; then $SIGN "$(cygpath -w "$OUT")"; fi
finished "$OUT"
