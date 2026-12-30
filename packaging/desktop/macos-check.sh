#!/usr/bin/env bash
# Try the Mac download as a person does, on a Mac that did not build it: copy the app off the disk, open it, and
# ask the window for its words through the interface that a screen reader uses.
#
#   packaging/desktop/macos-check.sh <folder of downloads> <folder for pictures>
#
# It does not try the question that macOS asks about an app with no paid signature: only a person can answer it.
set -euo pipefail
WORK="$(mktemp -d)"
mkdir -p "$2"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$WORK/disk" "$1"/n3xu5-*-macos.dmg
ditto "$WORK/disk/n3xu5.app" "$WORK/n3xu5.app"
hdiutil detach "$WORK/disk"
"$WORK/n3xu5.app/Contents/MacOS/n3xu5" --version

open -n --env N3XU5_KEEP=files "$WORK/n3xu5.app"
words() {
  osascript <<'APPLESCRIPT'
tell application "System Events" to tell process "n3xu5"
  set said to ""
  repeat with part in (get entire contents of window 1)
    try
      set said to said & (name of part as text) & " | "
    end try
  end repeat
  return said
end tell
APPLESCRIPT
}
said=""
for _ in {1..20}; do
  sleep 3
  said="$(words 2>&1 || true)"
  [[ "$said" = *"Sign in"* ]] && break
done
screencapture -x "$2/macos.png"
echo "The window says: $said"
[[ "$said" = *"Sign in"* ]] || { echo "error: the window does not say Sign in" >&2; exit 1; }
pkill -f "$WORK/n3xu5.app"
echo "ok: the app opened on $(uname -m), macOS $(sw_vers -productVersion)"
