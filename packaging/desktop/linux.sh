#!/usr/bin/env bash
# Build the Linux downloads for this machine's kind of processor:
#
#   dist/n3xu5-linux-<arch>.AppImage   one file that runs on most systems
#   dist/n3xu5-linux-<arch>.deb        for Debian, Ubuntu, Mint and the like
#
#   packaging/desktop/linux.sh <version>
#
# Build on an old system (GitHub's is Ubuntu 22.04), so that it runs on newer ones.
set -euo pipefail
VERSION="${1:?usage: linux.sh <version>}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/packaging/desktop"
WORK="$ROOT/target/desktop-package"
DIST="$ROOT/dist"
ARCH="$(uname -m)"
rm -rf "$WORK"
mkdir -p "$WORK" "$DIST"

(cd "$ROOT" && N3XU5_APP_VERSION="$VERSION" cargo build --release --locked -p n3xu5-app)

# `Depends` below names the packages of these. A new one here needs its package there.
NEEDS="$(objdump -p "$ROOT/target/release/n3xu5-app" | awk '$1 == "NEEDED" && $2 !~ /^ld-/ { print $2 }' | sort | xargs)"
[[ "$NEEDS" == "libc.so.6 libcrypto.so.3 libgcc_s.so.1 libm.so.6 libssl.so.3" ]] || {
  echo "error: the app needs other libraries than before: $NEEDS" >&2
  exit 1
}

# The files where a Linux system expects them, the same for both downloads.
TREE="$WORK/tree"
install -Dm755 "$ROOT/target/release/n3xu5-app" "$TREE/usr/bin/n3xu5"
install -Dm644 "$HERE/n3xu5.desktop" "$TREE/usr/share/applications/art.n3xu5.desktop.desktop"
install -Dm644 "$HERE/icon.png" "$TREE/usr/share/icons/hicolor/512x512/apps/n3xu5.png"
(cd "$ROOT" && python3 "$HERE/licences.py" "$WORK/LICENSES.txt")
install -Dm644 -t "$TREE/usr/share/doc/n3xu5" "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$WORK/LICENSES.txt"
desktop-file-validate "$TREE/usr/share/applications/art.n3xu5.desktop.desktop"

# ── .deb ──
DEB="$WORK/deb"
cp -R "$TREE" "$DEB"
mkdir "$DEB/DEBIAN"
cat >"$DEB/DEBIAN/control" <<CONTROL
Package: n3xu5
Version: $VERSION
Architecture: $(dpkg --print-architecture)
Maintainer: n3xu5 <n0v4@n3xu5.art>
Section: net
Priority: optional
Depends: libc6 (>= 2.35), libgcc-s1, libssl3t64 | libssl3, libegl1, libgl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libfontconfig1
Recommends: xdg-utils, xdg-desktop-portal
Homepage: https://n3xu5.art
Description: Your n3xu5 mail, calendar and files
 One window for mail, calendar and files on n3xu5. They are opened on this
 computer, with keys that stay on it.
CONTROL
dpkg-deb --root-owner-group --build "$DEB" "$DIST/n3xu5-linux-$ARCH.deb"

# ── AppImage ── the tool, and the part that starts the app, are each checked against the file that we know.
fetch() { # <address> <sha256> <file>
  curl --retry 5 --retry-all-errors --proto '=https' -fsSL -o "$3" "$1"
  echo "$2  $3" | sha256sum -c -
}
case "$ARCH" in
  x86_64)
    TOOL_SUM=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
    RUNTIME_SUM=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
  aarch64)
    TOOL_SUM=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
    RUNTIME_SUM=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
esac
GITHUB=https://github.com/AppImage
fetch "$GITHUB/appimagetool/releases/download/1.9.1/appimagetool-$ARCH.AppImage" "$TOOL_SUM" "$WORK/appimagetool"
fetch "$GITHUB/type2-runtime/releases/download/20251108/runtime-$ARCH" "$RUNTIME_SUM" "$WORK/runtime"
chmod +x "$WORK/appimagetool"
APPDIR="$WORK/n3xu5.AppDir"
cp -R "$TREE" "$APPDIR"
cp "$HERE/n3xu5.desktop" "$APPDIR/n3xu5.desktop"
cp "$HERE/icon.png" "$APPDIR/n3xu5.png"
ln -s n3xu5.png "$APPDIR/.DirIcon"
ln -s usr/bin/n3xu5 "$APPDIR/AppRun"
ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$WORK/appimagetool" --no-appstream --runtime-file "$WORK/runtime" \
  "$APPDIR" "$DIST/n3xu5-linux-$ARCH.AppImage"
ls -lh "$DIST"
