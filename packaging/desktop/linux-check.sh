#!/usr/bin/env bash
# Try the Linux downloads as a person does, on a machine that did not build them: install one, run the other,
# and look at the window of each.
#
#   packaging/desktop/linux-check.sh <folder of downloads> <folder for pictures>
#
# Needs xvfb, xdotool, xclip, imagemagick and a software graphics driver.
set -euo pipefail
DOWNLOADS="$(cd "$1" && pwd)"
mkdir -p "$2"
PICTURES="$(cd "$2" && pwd)"
if [[ -z "${INSIDE:-}" ]]; then
  INSIDE=1 exec xvfb-run -a -s "-screen 0 1280x800x24" "$0" "$DOWNLOADS" "$PICTURES"
fi
sudo apt-get install -y --no-install-recommends "$DOWNLOADS"/n3xu5-*.deb
grep -q "SIL OPEN FONT" /usr/share/doc/n3xu5/LICENSES.txt # the licences of the libraries and fonts inside
HOME="$(mktemp -d)"
export HOME N3XU5_KEEP=files
# "Sign in" opens the browser, and a browser that comes up takes the keyboard from the app.
printf '#!/bin/sh\n' >"$HOME/xdg-open"
chmod +x "$HOME/xdg-open"
export PATH="$HOME:$PATH"
unset WAYLAND_DISPLAY

opens() { # <name> <command>
  local window="" pid colours copied=""
  "$2" --version
  "$2" &
  pid=$!
  for _ in {1..60}; do
    kill -0 "$pid" || { echo "error: $1 stopped before it showed a window" >&2; return 1; }
    window="$(xdotool search --onlyvisible --name '^n3xu5$' | head -1 || true)"
    [[ -n "$window" ]] && break
    sleep 1
  done
  [[ -n "$window" ]] || { echo "error: $1 showed no window in a minute" >&2; return 1; }
  sleep 5
  kill -0 "$pid" || { echo "error: $1 stopped after it showed its window" >&2; return 1; }
  import -window root "$PICTURES/$1.png"
  # The clipboard is the system's: "Sign in", then "Copy the address", and another program has it.
  xdotool windowfocus --sync "$window" key Tab key Return sleep 3 key Tab key Return
  for _ in {1..20}; do
    sleep 1
    copied="$(timeout 5 xclip -selection clipboard -o 2>/dev/null || true)"
    [[ -z "$copied" ]] || break
  done
  [[ "$copied" == https://* ]] || {
    import -window root "$PICTURES/$1-copy.png"
    echo "error: what $1 copied is not on the clipboard" >&2
    return 1
  }
  kill "$pid"
  wait "$pid" 2>/dev/null || true
  # A window that draws nothing is one or two flat colours.
  colours="$(identify -format %k "$PICTURES/$1.png")"
  (( colours > 50 )) || { echo "error: $1 drew an empty window ($colours colours)" >&2; return 1; }
  echo "ok: $1 opened ($colours colours)"
}

opens deb /usr/bin/n3xu5
APPIMAGE="$(echo "$DOWNLOADS"/n3xu5-*.AppImage)"
chmod +x "$APPIMAGE"
[[ -e /dev/fuse ]] || export APPIMAGE_EXTRACT_AND_RUN=1
opens appimage "$APPIMAGE"
