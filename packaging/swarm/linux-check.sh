#!/usr/bin/env bash
# Try the swarm add-on on Linux as a person does, on a machine that did not build it. packaging/desktop/linux-check.sh
# runs first and installs the app.
#
#   packaging/swarm/linux-check.sh <folder with the downloads of the app and of the add-on> <folder for pictures>
#
# packaging/repo/test.sh does the same for the packages of each system, with an update, and with no real node.
set -euo pipefail
DOWNLOADS="$(cd "$1" && pwd)"
mkdir -p "$2"
PICTURES="$(cd "$2" && pwd)"
if [[ -z "${INSIDE:-}" ]]; then
  INSIDE=1 exec xvfb-run -a -s "-screen 0 1280x900x24" "$0" "$DOWNLOADS" "$PICTURES"
fi
HOME="$(mktemp -d)"
export HOME
unset WAYLAND_DISPLAY XDG_DATA_HOME
die() { echo "error: $*" >&2; exit 1; }
node() { pgrep -xa n3xu5-swarm | grep -w work || true; }

runs() { # <folder of the programs> <folder of the data>: the node runs, in its closed box
  local status waits=""
  "$1/n3xu5-swarm" --version
  # Nobody permitted anything, so an app that starts it changes nothing.
  sleep 3 | "$1/n3xu5-swarm" stay
  [[ ! -e "$2" ]] || die "it made $2, and nobody turned it on"
  (umask 077 && mkdir -p "$2")
  "$1/n3xu5-swarm" look | jq -c '{help: true, networks: [.network], battery: true, metered: true}' >"$2/settings.json"
  # This day's pass, and a meeting point at an address that no computer has.
  { printf '{"pass":"%s.x","meet":{"at":"192.0.2.1:4443","id":"%064d"}}\n' "$(($(date +%s) / 86400))" 0; exec sleep 300; } |
    "$1/n3xu5-swarm" stay &
  for _ in {1..60}; do
    sleep 1
    status="$(cat "$2/status.json" 2>/dev/null || true)"
    waits="$(jq -r '.waits // "nothing"' <<<"${status:-null}" 2>/dev/null || true)"
    # Our server has no list yet, or it has one. Both are after the box.
    [[ -n "$(node)" && "$waits" =~ ^(Server|nothing)$ ]] && return
  done
  die "the node does not run: $status, and this computer is $("$1/n3xu5-swarm" look)"
}
stops() { # <what a person did>
  for _ in {1..10}; do [[ -n "$(node)" ]] || return 0; sleep 1; done
  die "the node still runs after $1"
}
window() { # <name> <program>
  local window="" pid
  "$2" &
  pid=$!
  for _ in {1..60}; do
    kill -0 "$pid" || die "$1 stopped before it showed a window"
    window="$(xdotool search --onlyvisible --name '^n3xu5 swarm$' | head -1 || true)"
    [[ -z "$window" ]] || break
    sleep 1
  done
  [[ -n "$window" ]] || die "$1 showed no window in a minute"
  sleep 3
  import -window root "$PICTURES/$1.png"
  kill "$pid"
  wait "$pid" 2>/dev/null || true
  (($(identify -format %k "$PICTURES/$1.png") > 50)) || die "$1 drew an empty window"
}

ADDON=/usr/lib/n3xu5/addons/swarm DATA="/var/lib/n3xu5-swarm/$(id -u)"
[[ -x /usr/bin/n3xu5 && ! -e /usr/lib/n3xu5 ]] || die "the app is not here, or it brought an add-on"
sudo apt-get install -y --no-install-recommends "$DOWNLOADS"/n3xu5-swarm-*.deb
window swarm "$ADDON/n3xu5-swarm-window"
runs "$ADDON" "$DATA"
sudo apt-get remove -y n3xu5-swarm
stops "the package is removed"
[[ -z "$(ls -d /var/lib/n3xu5-swarm* /usr/lib/n3xu5 2>/dev/null)" ]] || die "something stays"
[[ -z "$(find "$HOME" -name '*swarm*')" ]] || die "something is in the home folder"
/usr/bin/n3xu5 --version
kill %1 2>/dev/null || true

# The AppImage has the two, and its data is in the home folder.
IMAGE="$(echo "$DOWNLOADS"/n3xu5-with-swarm-*.AppImage)"
chmod +x "$IMAGE"
cd "$HOME"
if [[ -e /dev/fuse ]]; then
  "$IMAGE" --appimage-mount >mount &
  until [[ -s mount ]]; do sleep 0.2; done
  inside="$(cat mount)"
else
  "$IMAGE" --appimage-extract >/dev/null
  inside="$HOME/squashfs-root"
fi
"$inside/usr/bin/n3xu5" --version
runs "$inside/usr/lib/n3xu5/addons/swarm" "$HOME/.local/share/n3xu5-swarm"
rm "$HOME/.local/share/n3xu5-swarm/settings.json" # as its owner turns it off
stops "it is off"
echo "ok: the add-on installs, runs in its box and goes away"
jobs -p | xargs -r kill 2>/dev/null || true
