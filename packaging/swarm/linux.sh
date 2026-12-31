#!/usr/bin/env bash
# Build the swarm add-on for Linux, for this machine's kind of processor. It needs packaging/desktop/linux.sh first.
#
#   dist-swarm/n3xu5-swarm-linux-<arch>.deb             the add-on for the package n3xu5
#   dist-swarm/n3xu5-with-swarm-linux-<arch>.AppImage   the app with the add-on in it
#
#   packaging/swarm/linux.sh <version>
set -euo pipefail
VERSION="${1:?usage: linux.sh <version>}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/packaging/swarm"
APP="$ROOT/target/desktop-package"
WORK="$ROOT/target/swarm-package"
DIST="$ROOT/dist-swarm"
ARCH="$(uname -m)"
[[ -d "$APP/n3xu5.AppDir" ]] || { echo "error: run packaging/desktop/linux.sh first" >&2; exit 1; }
rm -rf "$WORK"
mkdir -p "$WORK" "$DIST"

# Not in one command with the app: cargo would then give the app the parts of libraries that only swarm needs.
(cd "$ROOT" && N3XU5_APP_VERSION="$VERSION" cargo build --release --locked -p n3xu5-swarm -p n3xu5-swarm-window)
(cd "$ROOT" && python3 packaging/desktop/licences.py "$WORK/LICENSES.txt" n3xu5-swarm n3xu5-swarm-window)

TREE="$WORK/tree"
ADDON="$TREE/usr/lib/n3xu5/addons/swarm"
for program in n3xu5-swarm n3xu5-swarm-window; do
  install -Dm755 -t "$ADDON" "$ROOT/target/release/$program"
  # The package n3xu5 brings the libraries, so here is no list. A new one needs its package.
  NEEDS="$(objdump -p "$ADDON/$program" | awk '$1 == "NEEDED" && $2 !~ /^(ld-.*|libc\.so\.6|libm\.so\.6|libgcc_s\.so\.1|libssl\.so\.3|libcrypto\.so\.3)$/ { print $2 }' | xargs)"
  [[ -z "$NEEDS" ]] || { echo "error: $program needs other libraries than before: $NEEDS" >&2; exit 1; }
done
"$HERE/addon.sh" "$VERSION" '"image":"n3xu5-with-swarm"' >"$ADDON/addon.json"
install -Dm644 -t "$TREE/usr/share/doc/n3xu5-swarm" "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$WORK/LICENSES.txt"

# ── .deb ──
DEB="$WORK/deb"
cp -R "$TREE" "$DEB"
install -Dm755 "$HERE/after-install.sh" "$DEB/DEBIAN/postinst"
install -Dm755 "$HERE/after-remove.sh" "$DEB/DEBIAN/postrm"
cat >"$DEB/DEBIAN/control" <<CONTROL
Package: n3xu5-swarm
Version: $VERSION
Architecture: $(dpkg --print-architecture)
Maintainer: n3xu5 <n0v4@n3xu5.art>
Section: net
Priority: optional
Depends: n3xu5
Homepage: https://n3xu5.art
Description: Help n3xu5 with this computer, if you want to
 An add-on for n3xu5. It sends n3xu5's own signed files to other members, and
 nothing of yours. It is off until you turn it on in its window.
CONTROL
dpkg-deb --root-owner-group --build "$DEB" "$DIST/n3xu5-swarm-linux-$ARCH.deb"

# ── AppImage ── with the tool that packaging/desktop/linux.sh examined.
APPDIR="$WORK/n3xu5.AppDir"
cp -R "$APP/n3xu5.AppDir" "$APPDIR"
cp -R "$TREE/." "$APPDIR/"
ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$APP/appimagetool" --no-appstream --runtime-file "$APP/runtime" \
  "$APPDIR" "$DIST/n3xu5-with-swarm-linux-$ARCH.AppImage"
ls -lh "$DIST"
