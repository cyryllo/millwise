#!/bin/sh
# Składa paczkę .deb z gotowego programu.
#
#   packaging/linux/build-deb.sh [ścieżka do programu, domyślnie target/release/millwise]
#
# Wynik: dist/millwise_<wersja>_amd64.deb. Program budować na najstarszym
# wspieranym systemie (Ubuntu 22.04, glibc 2.35) — minimalna wersja libc6 w
# Depends jest liczona z programu. Grafika (Vulkan / OpenGL), okna (X11 /
# Wayland) i dbus są ładowane w trakcie działania — dlatego w Recommends.
# Paczka nie dodaje żadnego wpisu źródła APT ani klucza.
#
# Copyright (C) 2026 Cyryl Sochacki
# Licencja GNU GPL v3 lub późniejsza (plik LICENSE).
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="${1:-$ROOT/target/release/millwise}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
PKG="$ROOT/target/deb/millwise"

rm -rf "${PKG:?}"
umask 022
mkdir -p "$PKG/DEBIAN" "$PKG/usr/bin" "$PKG/usr/share/applications" "$PKG/usr/share/metainfo" \
    "$PKG/usr/share/doc/millwise" "$PKG/usr/share/icons/hicolor/scalable/apps"
install -m 755 "$BIN" "$PKG/usr/bin/millwise"
strip "$PKG/usr/bin/millwise" 2>/dev/null || true
install -m 644 "$ROOT/packaging/linux/millwise.desktop" "$PKG/usr/share/applications/millwise.desktop"
for s in 16 32 48 64 128 256 512; do
    mkdir -p "$PKG/usr/share/icons/hicolor/${s}x${s}/apps"
    install -m 644 "$ROOT/assets/icon/millwise-$s.png" "$PKG/usr/share/icons/hicolor/${s}x${s}/apps/millwise.png"
done
install -m 644 "$ROOT/assets/icon/millwise.svg" "$PKG/usr/share/icons/hicolor/scalable/apps/millwise.svg"
sed -e "s/@VERSION@/$VERSION/" -e "s/@DATE@/$(date -u +%F)/" "$ROOT/packaging/linux/io.github.cyryllo.millwise.metainfo.xml" \
    > "$PKG/usr/share/metainfo/io.github.cyryllo.millwise.metainfo.xml"
chmod 644 "$PKG/usr/share/metainfo/io.github.cyryllo.millwise.metainfo.xml"
cat > "$PKG/usr/share/doc/millwise/copyright" <<EOF
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Millwise
Source: https://github.com/cyryllo/millwise

Files: *
Copyright: 2026 Cyryl Sochacki
License: GPL-3+
 This program is free software: you can redistribute it and/or modify it
 under the terms of the GNU General Public License as published by the Free
 Software Foundation, either version 3 of the License, or (at your option)
 any later version.
 .
 On Debian systems the full text of the GNU General Public License version 3
 is in /usr/share/common-licenses/GPL-3. Licences of the libraries built into
 the program: https://github.com/cyryllo/millwise/blob/v$VERSION/THIRD-PARTY.md
EOF
chmod 644 "$PKG/usr/share/doc/millwise/copyright"

# najnowsza wersja glibc, której program potrzebuje
GLIBC="$(objdump -T "$PKG/usr/bin/millwise" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -1)"
SIZE="$(du -sk "$PKG/usr" | cut -f1)"
cat > "$PKG/DEBIAN/control" <<EOF
Package: millwise
Version: $VERSION
Architecture: amd64
Maintainer: Cyryl Sochacki <cyrylsochacki@gmail.com>
Installed-Size: $SIZE
Depends: libc6 (>= $GLIBC), libgcc-s1
Recommends: libvulkan1, libegl1, libwayland-client0, libwayland-egl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libdbus-1-3
Suggests: xdg-desktop-portal
Section: graphics
Priority: optional
Homepage: https://cyryllo.github.io/millwise/
Description: CAM for 3-axis CNC routers: DXF, STL and photos to G-code
 Millwise turns DXF drawings, STL models and photos (as reliefs) into
 toolpaths and writes G-code for GRBL, FluidNC and LinuxCNC: profiles,
 pockets (also HSM), drilling, engraving, V-carving, 3D roughing and
 finishing, two-sided machining, with a material removal simulation.
 The user interface is in English and Polish.
 .
 Early test version: always check the G-code before running it.
EOF

mkdir -p "$ROOT/dist"
OUT="$ROOT/dist/millwise_${VERSION}_amd64.deb"
dpkg-deb --root-owner-group -Zxz -b "$PKG" "$OUT" >/dev/null
echo "Zapisano: $OUT (libc6 >= $GLIBC)"
