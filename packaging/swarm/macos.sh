#!/usr/bin/env bash
# Build the swarm add-on for the Mac, for Apple silicon and Intel. It needs packaging/desktop/macos.sh first.
#
#   dist-swarm/n3xu5-swarm-macos.dmg        "n3xu5 swarm.app", to drag to Applications beside n3xu5
#   dist-swarm/n3xu5-with-swarm-macos.dmg   the two apps
#
#   packaging/swarm/macos.sh <version>
set -euo pipefail
VERSION="${1:?usage: macos.sh <version>}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/packaging/swarm"
PLAIN="$ROOT/target/desktop-package/disk/n3xu5.app"
WORK="$ROOT/target/swarm-package"
DIST="$ROOT/dist-swarm"
APP="$WORK/swarm/n3xu5 swarm.app"
[[ -d "$PLAIN" ]] || { echo "error: run packaging/desktop/macos.sh first" >&2; exit 1; }
rm -rf "$WORK"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$WORK/both" "$DIST"

export MACOSX_DEPLOYMENT_TARGET=11.0 N3XU5_APP_VERSION="$VERSION"
(cd "$ROOT" && cargo build --release --locked -p n3xu5-swarm -p n3xu5-swarm-window --target aarch64-apple-darwin --target x86_64-apple-darwin)
for program in n3xu5-swarm n3xu5-swarm-window; do
  lipo -create -output "$APP/Contents/MacOS/$program" "$ROOT"/target/{aarch64,x86_64}-apple-darwin/release/"$program"
done
RESOURCES="$APP/Contents/Resources"
cp "$PLAIN/Contents/Resources/n3xu5.icns" "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$RESOURCES/"
(cd "$ROOT" && python3 packaging/desktop/licences.py "$RESOURCES/LICENSES.txt" n3xu5-swarm n3xu5-swarm-window)
"$HERE/addon.sh" "$VERSION" '"file":"n3xu5-swarm-macos.dmg"' >"$RESOURCES/addon.json"
INFO="$APP/Contents/Info.plist"
cp "$PLAIN/Contents/Info.plist" "$INFO"
plutil -replace CFBundleName -string "n3xu5 swarm" "$INFO"
plutil -replace CFBundleDisplayName -string "n3xu5 swarm" "$INFO"
plutil -replace CFBundleExecutable -string n3xu5-swarm-window "$INFO"
plutil -replace CFBundleIdentifier -string art.n3xu5.swarm "$INFO"
codesign --force --sign - --timestamp=none "$APP/Contents/MacOS/n3xu5-swarm"
codesign --force --sign - --timestamp=none "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

ditto "$PLAIN" "$WORK/both/n3xu5.app"
ditto "$APP" "$WORK/both/n3xu5 swarm.app"
image() { # <folder> <name of the disk> <file>
  ln -s /Applications "$1/Applications"
  # hdiutil says "Resource busy" now and then on a busy machine.
  for try in 1 2 3 4 5; do
    hdiutil create -ov -volname "$2" -srcfolder "$1" -format UDZO "$DIST/$3" && return
    [[ "$try" != 5 ]] || exit 1
    sleep 15
  done
}
image "$WORK/swarm" "n3xu5 swarm" n3xu5-swarm-macos.dmg
image "$WORK/both" "n3xu5 with swarm" n3xu5-with-swarm-macos.dmg
ls -lh "$DIST"
