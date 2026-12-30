#!/usr/bin/env bash
# Makes the installer of EngineX for the computer it runs on. Nothing is uploaded: the files are put into dist/.
#
#   ./build.sh                                on a Mac or on Linux (on Windows: build.cmd, or this file in Git Bash)
#   ./build.sh --skip-tests                   leaves out the tests and the example video
#
#   Windows   EngineX-<version>-windows.exe
#   Mac       EngineX-<version>-macos.pkg, for Apple and Intel chips
#   Linux     EngineX-<version>-linux-<chip>.deb, .rpm and .tar.gz, for the chip of this computer
#
# An installer can only be made on its own system. Signing is explained at the top of packaging/windows.sh and macos.sh.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
TESTS=true
while [ $# -gt 0 ]; do
  case "$1" in
    --skip-tests) TESTS=false; shift ;;
    -h|--help) sed -n '2,12s/^# \{0,1\}//p' "$0"; exit 0 ;;
    *) echo "Unknown option: $1. Try ./build.sh --help" >&2; exit 1 ;;
  esac
done
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) SYSTEM=windows; PACKED=dist/windows/enginex.exe; export PYTHON="${PYTHON:-python}" ;;
  Darwin) SYSTEM=macos; PACKED=dist/macos/root/Applications/EngineX.app/Contents/MacOS/enginex ;;
  Linux) SYSTEM=linux; PACKED=dist/linux/files/opt/enginex/enginex ;;
  *) echo "EngineX has no installer for $(uname -s)." >&2; exit 1 ;;
esac

# Everything that is missing is named at once, before the long part begins.
MISSING=()
want() { command -v "$1" >/dev/null 2>&1 || MISSING+=("  $1: $2"); }
want cargo "install Rust from https://rustup.rs"
want "${PYTHON:-python3}" "install Python 3 from https://www.python.org"
want curl "install curl"
case "$SYSTEM" in
  windows) want makensis "install NSIS from https://nsis.sourceforge.io and put its folder on the PATH" ;;
  macos) want rustup "install Rust from https://rustup.rs"; want pkgbuild "run: xcode-select --install"; want lipo "run: xcode-select --install" ;;
  linux) want cc "install a C compiler (Ubuntu: sudo apt install build-essential)"; want dpkg-deb "install dpkg"
    command -v rpmbuild >/dev/null 2>&1 || echo "There is no rpmbuild here, so no .rpm is made (Ubuntu: sudo apt install rpm)." ;;
esac
if [ ${#MISSING[@]} -gt 0 ]; then echo "This computer still needs:" >&2; printf '%s\n' "${MISSING[@]}" >&2; exit 1; fi

# The program itself is always compiled again, so that nothing from another copy of the source gets into an installer.
cargo clean --quiet -p enginex
if [ "$TESTS" = true ]; then echo "==> Tests"; cargo test --locked; fi
echo "==> Installer for $SYSTEM"
bash "packaging/$SYSTEM.sh"
# Websites look for EngineX on these ports (docs/SERVER.md), so a program with others would never be found.
"$PACKED" --help | grep -q "ports 47810 to 47819" || { echo "The packed program listens on the wrong ports." >&2; exit 1; }
if [ "$TESTS" = true ]; then
  echo "==> The example video, made with the packed program"
  rm -f dist/example.mp4
  # As on a computer where EngineX was never opened and that has no ffmpeg.
  rm -rf dist/first-start
  ENGINEX_DIR="$PWD/dist/first-start" ENGINEX_FFMPEG=download "$PACKED" render example/video.json -o dist/example.mp4
  rm -rf dist/first-start
  [ "$(wc -c < dist/example.mp4)" -gt 50000 ] || { echo "The example video is not right." >&2; exit 1; }
fi
echo "==> Ready"
(cd dist && if command -v sha256sum >/dev/null; then sha256sum EngineX-*; else shasum -a 256 EngineX-*; fi | tee SHA256SUMS)
