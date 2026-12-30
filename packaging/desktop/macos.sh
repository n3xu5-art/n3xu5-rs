#!/usr/bin/env bash
# Build the Mac download, one for Apple silicon and Intel:
#
#   dist/n3xu5-macos.dmg   n3xu5.app, to drag to Applications
#
#   packaging/desktop/macos.sh <version>
#
# The app is signed with no name ("ad hoc"), because a signature that Apple accepts needs a legal name and a
# fee. So a Mac asks its owner one time, in System Settings, before it opens the app.
set -euo pipefail
VERSION="${1:?usage: macos.sh <version>}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/packaging/desktop"
WORK="$ROOT/target/desktop-package"
DIST="$ROOT/dist"
APP="$WORK/disk/n3xu5.app"
rm -rf "$WORK"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$DIST"

export MACOSX_DEPLOYMENT_TARGET=11.0 N3XU5_APP_VERSION="$VERSION"
(cd "$ROOT" && cargo build --release --locked -p n3xu5-app --target aarch64-apple-darwin --target x86_64-apple-darwin)
lipo -create -output "$APP/Contents/MacOS/n3xu5" \
  "$ROOT/target/aarch64-apple-darwin/release/n3xu5-app" "$ROOT/target/x86_64-apple-darwin/release/n3xu5-app"
lipo -info "$APP/Contents/MacOS/n3xu5"

ICONS="$WORK/n3xu5.iconset"
mkdir "$ICONS"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" "$HERE/icon.png" --out "$ICONS/icon_${s}x${s}.png" >/dev/null
  sips -z "$((s * 2))" "$((s * 2))" "$HERE/icon.png" --out "$ICONS/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns -o "$APP/Contents/Resources/n3xu5.icns" "$ICONS"
cp "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$APP/Contents/Resources/"
(cd "$ROOT" && python3 "$HERE/licences.py" "$APP/Contents/Resources/LICENSES.txt")
sed "s/@VERSION@/$VERSION/" "$HERE/Info.plist" >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$APP"
codesign --verify --strict --verbose=2 "$APP"

ln -s /Applications "$WORK/disk/Applications"
# hdiutil says "Resource busy" now and then on a busy machine.
for try in 1 2 3 4 5; do
  hdiutil create -ov -volname n3xu5 -srcfolder "$WORK/disk" -format UDZO "$DIST/n3xu5-macos.dmg" && break
  [[ "$try" != 5 ]] || exit 1
  sleep 15
done
ls -lh "$DIST"
