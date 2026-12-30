#!/usr/bin/env bash
# Try the Mac download as a person does, on a Mac that did not build it: copy the app off the disk, open it some
# times, and ask the window for its words through the interface that a screen reader uses.
#
#   packaging/desktop/macos-check.sh <folder of downloads> <folder for pictures>
#
# It does not try the question that macOS asks about an app with no paid signature: only a person can answer it.
set -euo pipefail
WORK="$(mktemp -d)"
mkdir -p "$2"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$WORK/disk" "$1"/n3xu5-macos.dmg
ditto "$WORK/disk/n3xu5.app" "$WORK/n3xu5.app"
hdiutil detach "$WORK/disk"
"$WORK/n3xu5.app/Contents/MacOS/n3xu5" --version

# A Mac waits two minutes for a program that does not answer, so nothing here waits without an end.
within() { # <seconds> <command...>
  perl -e 'alarm shift; exec @ARGV or die "$!\n"' "$@"
}
words() {
  within 20 osascript <<'APPLESCRIPT'
with timeout of 10 seconds
  tell application "System Events" to tell process "n3xu5"
    set said to ""
    repeat with part in (get entire contents of window 1)
      try
        set said to said & (name of part as text) & " | "
      end try
    end repeat
    return said
  end tell
end timeout
APPLESCRIPT
}
# Where GitHub shows it beside the check, with what the app was doing.
wrong() { # <what>
  local doing
  screencapture -x "$PICTURES/macos-wrong.png" || true
  doing="$(ps axo pid,stat,etime,command | grep -i 'n3xu5\|osascript\|System Events\|UserNotificationCenter' | grep -v grep || true)
$(within 20 sample n3xu5 1 2>/dev/null | sed -n '/Call graph/,/Total number/p' | cut -c1-160 | head -70 || true)"
  echo "$1"
  echo "$doing"
  doing="${doing//'%'/%25}"
  echo "::error title=$1::${doing//$'\n'/%0A}"
  exit 1
}

PICTURES="$2"
for time in 1 2 3 4 5; do
  within 30 open -n --env N3XU5_KEEP=files "$WORK/n3xu5.app" || wrong "start $time: open did not end"
  said=""
  for _ in {1..12}; do
    sleep 2
    said="$(words 2>&1 || true)"
    [[ "$said" = *"Sign in"* ]] && break
  done
  [[ "$said" = *"Sign in"* ]] || wrong "start $time: the window does not say Sign in, but: ${said:0:200}"
  screencapture -x "$PICTURES/macos.png"
  pkill -f "$WORK/n3xu5.app"
  sleep 1
done
echo "The window says: $said"
echo "ok: the app opened $time times on $(uname -m), macOS $(sw_vers -productVersion)"
