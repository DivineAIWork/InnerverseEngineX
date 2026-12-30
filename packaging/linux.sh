#!/usr/bin/env bash
# EngineX-<version>-linux-<chip>.deb, .rpm and .tar.gz for the chip of this computer (x64 or arm64).
# Build it on an older system than the ones it is for, because a program needs the C library it was built with, or a newer one.
. "$(dirname "$0")/common.sh"
cd "$ROOT"
case "$(uname -m)" in x86_64) CHIP=x64; DEB=amd64 ;; aarch64) CHIP=arm64; DEB=arm64 ;; *) echo "EngineX is not made for $(uname -m)" >&2; exit 1 ;; esac
cargo build --release --locked
WORK="$DIST/linux"; rm -rf "$WORK"
FILES="$WORK/files"; OPT="$FILES/opt/enginex"
mkdir -p "$OPT" "$FILES/usr/bin" "$FILES/usr/share/applications" "$FILES/usr/share/icons/hicolor/512x512/apps"
install -m 755 "${CARGO_TARGET_DIR:-$ROOT/target}/release/enginex" "$OPT/enginex"
ffmpeg_for "linux-$CHIP" "$OPT/ffmpeg"
papers "$OPT/licences" "linux-$CHIP"
server_file "$OPT"
ln -s /opt/enginex/enginex "$FILES/usr/bin/enginex"
install -m 644 "$PACKAGING/icon.png" "$FILES/usr/share/icons/hicolor/512x512/apps/enginex.png"
cat > "$FILES/usr/share/applications/enginex.desktop" <<'TEXT'
[Desktop Entry]
Type=Application
Name=EngineX
Comment=Makes videos on this computer
Exec=/opt/enginex/enginex
Icon=enginex
Terminal=true
Categories=AudioVideo;Video;
TEXT
# Newer Ubuntu lets a browser build its own safe room only when it is named in a profile, as Chrome's own package does.
cat > "$OPT/apparmor" <<'TEXT'
abi <abi/4.0>,
include <tunables/global>
profile enginex-browser @{HOME}/.local/share/enginex/browser/*/chrome-headless-shell flags=(unconfined) {
  userns,
}
TEXT
AFTER='if [ -e /etc/apparmor.d/abi/4.0 ]; then cp /opt/enginex/apparmor /etc/apparmor.d/enginex && (apparmor_parser -r /etc/apparmor.d/enginex || true) >/dev/null 2>&1; fi
(update-desktop-database -q || true) 2>/dev/null
exit 0'
BEFORE_REMOVE='if [ -e /etc/apparmor.d/enginex ]; then (apparmor_parser -R /etc/apparmor.d/enginex || true) >/dev/null 2>&1; rm -f /etc/apparmor.d/enginex; fi
exit 0'
NAME="$DIST/EngineX-$VERSION-linux-$CHIP"

# For every other system: unpack it anywhere and start ./enginex.
tar -C "$FILES/opt" --owner=0 --group=0 -czf "$NAME.tar.gz" enginex
finished "$NAME.tar.gz"

mkdir -p "$FILES/DEBIAN"
cat > "$FILES/DEBIAN/control" <<TEXT
Package: enginex
Version: $VERSION
Architecture: $DEB
Maintainer: The EngineX authors <noreply@github.com>
Section: video
Priority: optional
Depends: libc6, libnss3, libnspr4, libdbus-1-3, libatk1.0-0t64 | libatk1.0-0, libatk-bridge2.0-0t64 | libatk-bridge2.0-0, libatspi2.0-0t64 | libatspi2.0-0, libgbm1, libasound2t64 | libasound2, libx11-6, libxcomposite1, libxdamage1, libxext6, libxfixes3, libxrandr2, libxkbcommon0, libxcb1, libexpat1, fonts-liberation | fonts-dejavu-core
Description: Makes videos from web pages on this computer
TEXT
printf '#!/bin/sh\n%s\n' "$AFTER" > "$FILES/DEBIAN/postinst"
printf '#!/bin/sh\n[ "$1" = remove ] || exit 0\n%s\n' "$BEFORE_REMOVE" > "$FILES/DEBIAN/prerm"
chmod 755 "$FILES/DEBIAN/postinst" "$FILES/DEBIAN/prerm"
dpkg-deb --root-owner-group --build "$FILES" "$NAME.deb" >/dev/null
rm -r "$FILES/DEBIAN"
finished "$NAME.deb"

if command -v rpmbuild >/dev/null; then
  cat > "$WORK/enginex.spec" <<TEXT
Name: enginex
Version: $VERSION
Release: 1
Summary: Makes videos from web pages on this computer
License: Apache-2.0 AND GPL-3.0-or-later
AutoReqProv: no
Requires: glibc, nss, nspr, dbus-libs, atk, at-spi2-atk, at-spi2-core, mesa-libgbm, alsa-lib, libX11, libXcomposite, libXdamage, libXext, libXfixes, libXrandr, libxkbcommon, libxcb, expat
%global debug_package %{nil}
%global __os_install_post %{nil}
%description
Makes videos from web pages on this computer.
%install
cp -a "$FILES/." "%{buildroot}/"
%files
/opt/enginex
/usr/bin/enginex
/usr/share/applications/enginex.desktop
/usr/share/icons/hicolor/512x512/apps/enginex.png
%post
$AFTER
%preun
[ "\$1" = 0 ] || exit 0
$BEFORE_REMOVE
TEXT
  rpmbuild -bb --quiet --define "_topdir $WORK/rpm" "$WORK/enginex.spec"
  mv "$WORK"/rpm/RPMS/*/*.rpm "$NAME.rpm"
  finished "$NAME.rpm"
fi
