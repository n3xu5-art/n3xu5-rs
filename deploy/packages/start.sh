#!/usr/bin/env bash
# Start the server part of our package repository (docs/RUNBOOK-packages.md §3). Run it on the laptop, in the repository:
#
#   deploy/packages/start.sh
#
# It looks first, and it changes nothing if something is not as it must be. Then it starts one container and adds one block to
# the live Caddyfile. If a check fails or a person stops it, it puts all back. The last line is ON or NOTHING CHANGED,
# or it says what a person must look at.
# To run it again does no harm.
set -Eeuo pipefail
IP=9.247.136.78
if [[ "${1:-}" != on-the-box ]]; then
  cd "$(dirname "$0")"
  NAME="$(sed 's|^https://||' ../../packaging/repo/address)"
  fail() { echo "NOTHING CHANGED: $*" >&2; exit 1; }
  [[ "$(getent ahostsv4 "$NAME" | awk '{ print $1; exit }')" = "$IP" ]] || fail "the name $NAME does not point to $IP. Add a DNS record as for the other names."
  tar -c start.sh Caddyfile compose.yml | ssh "${VPS:-n3xu5-box}" 'd=$(mktemp -d) && tar -xC "$d" && bash "$d/start.sh" on-the-box '"$NAME"'; code=$?; rm -rf "$d"; exit $code' || code=$?
  [[ "${code:-0}" != 255 ]] || echo "NOT SURE: the connection to the box stopped. Wait two minutes, and run this again." >&2
  exit "${code:-0}"
fi

# ── From here on the box ──
NAME="$2" OPT="${OPT:-/opt}" SITES="${SITES:-n3xu5.art sso.n3xu5.art headscale.n3xu5.art}"
FILE="$OPT/caddy/Caddyfile" HERE="$(cd "$(dirname "$0")" && pwd)"
COPY="$FILE.before-packages-$(date -u +%Y%m%dT%H%M%SZ)"
fail() { echo "PROBLEM: $*" >&2; exit 1; }
answers() { curl -s -o /dev/null -m 5 -w '%{http_code}' --resolve "$1:443:127.0.0.1" "https://$1/"; }
reload() { docker exec caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile; }
all_answer() { # each main site, in 20 seconds
  local site i
  for site in $SITES; do
    for i in {1..20}; do [[ "$(answers "$site")" != [234]* ]] || continue 2; sleep 1; done
    echo "$site does not answer" >&2
    return 1
  done
}
ours() { curl -s -o /dev/null -D - -m 5 --resolve "$NAME:443:127.0.0.1" "https://$NAME/" | grep -i '^x-n3xu5: packages' >/dev/null; }

LOOKED="" NEW="" ADDED="" DONE=""
exec 3>&2 # a person can stop a command whose output goes to /dev/null
finish() {
  trap '' INT TERM HUP PIPE
  [[ -z "$DONE" ]] || return 0
  set +e # do all of it, whatever fails
  if [[ -n "$ADDED" ]]; then
    cat "$COPY" >"$FILE" # Caddy has this same file open, so its content changes and not the file
    reload >/dev/null 2>&1 && all_answer || { echo "BAD: Caddy needs a person. The Caddyfile from before is $COPY" >&3; return; }
  fi
  if [[ -n "$NEW" ]]; then
    docker compose -f "$OPT/packages/compose.yml" down >/dev/null 2>&1
    rm -f "$OPT/packages/"{Caddyfile,compose.yml}
    rmdir "$OPT/packages/site" "$OPT/packages" 2>/dev/null # only if they are empty
  fi
  if [[ -n "$LOOKED" && -z "$NEW" ]]; then
    echo "STOPPED: the repository was here before, so its container stays. The Caddyfile is as it was. Look at the line above." >&3
  else
    echo "NOTHING CHANGED: all is as it was before." >&3
  fi
}
trap finish EXIT
# Without this, a second Ctrl+C can end bash before it puts all back.
trap 'trap "" INT TERM HUP PIPE; exit 1' INT TERM HUP PIPE

missing=""
for tool in flock curl python3 rsync docker; do command -v "$tool" >/dev/null || missing+=" $tool"; done
[[ -z "$missing" ]] || fail "the box does not have:$missing. For rsync, run: ssh n3xu5-box 'apt-get update && apt-get install -y rsync'"
exec 9<"$FILE"
flock -n 9 || fail "this script runs already, perhaps from a connection that stopped. Wait two minutes"
docker compose version >/dev/null 2>&1 || fail "the box has no docker compose"
docker exec caddy cat /etc/caddy/Caddyfile | cmp -s - "$FILE" || fail "Caddy does not use the file $FILE as it is now"
all_answer || fail "that was so before this script"
# Our name wins over a member's page, so a member with this name would lose it.
python3 -I - "$OPT/n3xu5d/data/n3xu5.db" "${NAME%%.*}" <<'PY' || fail "a member has the name ${NAME%%.*}, or the list of members does not open"
import sqlite3, sys
db = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
sys.exit(db.execute("SELECT count(*) FROM users WHERE handle = ? COLLATE NOCASE", (sys.argv[2],)).fetchone()[0])
PY
echo "The checks are good."

[[ -e "$OPT/packages" ]] || NEW=1
LOOKED=1
install -d "$OPT/packages/site"
install -m644 "$HERE/Caddyfile" "$HERE/compose.yml" "$OPT/packages/"
docker compose -f "$OPT/packages/compose.yml" up -d --force-recreate 2>&1 | tail -3
# An empty repository answers 404. The answer comes on the network that Caddy uses.
inside() { docker exec caddy wget -q -O /dev/null -S "http://packages:8080/" 2>&1 || true; }
for i in {1..20}; do [[ "$(inside)" != *HTTP/1.1\ [24]0* ]] || break; ((i < 20)) || fail "the container does not answer"; sleep 1; done
echo "The container answers."

if ! grep -q "^$NAME {" "$FILE"; then
  cp -p "$FILE" "$COPY"
  ADDED=1
  printf '\n# Our package repository (docs/RUNBOOK-packages.md)\n%s {\n\treverse_proxy packages:8080\n}\n' "$NAME" >>"$FILE"
  docker exec caddy caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null 2>&1 || fail "the new Caddyfile is not good"
  reload >/dev/null 2>&1 || fail "Caddy did not take the new Caddyfile"
fi
# The first time, Caddy gets a certificate for the name.
for i in {1..60}; do
  ! ours || break
  ((i < 60)) || { docker logs --since 5m caddy 2>&1 | grep -F "$NAME" | tail -3 | cut -c1-300; fail "$NAME does not give our repository"; }
  echo "Waiting for the certificate of $NAME" # and if nobody reads this line now, the script stops and puts all back
  sleep 2
done
all_answer || fail "a site stopped"
DONE=1
[[ -z "$ADDED" ]] || echo "The Caddyfile from before is $COPY"
echo "ON: https://$NAME answers. It is empty until the first publish."
