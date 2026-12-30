# Shared by windows.sh, macos.sh and linux.sh. Not run by itself.
#
#   SERVER=https://video.example   the installed EngineX connects to this server when it is opened
#   FFMPEG=/path/to/ffmpeg         puts this ffmpeg in, and downloads none (for trying things out)
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PACKAGING="$ROOT/packaging"
DIST="$ROOT/dist"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
FFMPEG_FROM="https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1"
mkdir -p "$DIST"

sum_of() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

# fetch <name> <out>: one file of the ffmpeg release. The sums are in this repository, so another file is never packed.
fetch() {
  local want; want="$(awk -v n="$1" '$2 == n { print $1 }' "$PACKAGING/ffmpeg.sums")"
  [ -n "$want" ] || { echo "No sum for $1" >&2; exit 1; }
  curl -fsSL --retry 3 -o "$2" "$FFMPEG_FROM/$1"
  [ "$(sum_of "$2")" = "$want" ] || { echo "$1 is not the file it should be" >&2; exit 1; }
}

# ffmpeg_for <system> <out>
ffmpeg_for() {
  if [ -n "${FFMPEG:-}" ]; then cp -L "$FFMPEG" "$2"; else fetch "ffmpeg-$1.gz" "$2.gz"; gunzip -f "$2.gz"; fi
  chmod +x "$2"
}

# What the licences ask for: their words, and where the source is. papers <folder> <system>...
papers() {
  local to="$1" s; shift
  mkdir -p "$to"
  cp "$ROOT/LICENSE" "$ROOT/NOTICE" "$to/"
  (cd "$ROOT" && "${PYTHON:-python3}" packaging/licences.py > "$to/LIBRARIES.txt")
  cat > "$to/FFMPEG.txt" <<TEXT
EngineX starts ffmpeg as a separate program, and this package has a copy of it. ffmpeg is free software under the GNU General
Public License, version 3 or later, because it was built with x264. Its words are in FFMPEG-LICENSE.txt.

The copy is ffmpeg 6.1.1 from $FFMPEG_FROM
Its source is at https://ffmpeg.org/releases/ffmpeg-6.1.1.tar.xz, and the source of x264 is at https://code.videolan.org/videolan/x264.
FFMPEG-BUILD files say how it was built and with what. You may put another ffmpeg with x264 in its place.
TEXT
  if [ -z "${FFMPEG:-}" ]; then
    fetch linux-x64.LICENSE "$to/FFMPEG-LICENSE.txt"
    for s in "$@"; do fetch "$s.README" "$to/FFMPEG-BUILD-$s.txt"; done
  fi
}

server_file() {
  [ -z "${SERVER:-}" ] && return 0
  case "$SERVER" in https://*[!A-Za-z0-9.:/-]*) echo "SERVER is not an address" >&2; exit 1 ;; https://?*) ;; *) echo "SERVER has to start with https://" >&2; exit 1 ;; esac
  printf '{ "server": "%s" }\n' "$SERVER" > "$1/enginex.json"
}

finished() { echo "$1  $(du -h "$1" | cut -f1)"; }
