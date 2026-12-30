# Shared by windows.sh, macos.sh and linux.sh. Not run by itself.
#
#
# No installer has a copy of ffmpeg in it (docs/FFMPEG.md says why). Please keep it so.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PACKAGING="$ROOT/packaging"
DIST="$ROOT/dist"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
mkdir -p "$DIST"

# The words of the licences of everything that is in the package. papers <folder>
papers() {
  mkdir -p "$1"
  cp "$ROOT/LICENSE" "$ROOT/NOTICE" "$1/"
  cp "$ROOT/docs/FFMPEG.md" "$1/FFMPEG.txt"
  (cd "$ROOT" && "${PYTHON:-python3}" packaging/licences.py > "$1/LIBRARIES.txt")
}

# The last look before a package is made: a copy of ffmpeg must not get in by mistake.
no_ffmpeg() {
  local found; found="$(find "$1" -iname 'ffmpeg' -o -iname 'ffmpeg.exe' -o -iname 'ffprobe*' -o -iname 'libav*')"
  [ -z "$found" ] || { echo "This must not be packed: $found" >&2; exit 1; }
}

finished() { echo "$1  $(du -h "$1" | cut -f1)"; }
