#!/usr/bin/env bash
# n3xu5's onion address (docs/RUNBOOK-onion.md). Run from the laptop, in the repo.
#
#   deploy/onion/onion.sh key    make the address's key here and send it to the box, once
#   deploy/onion/onion.sh up     copy the files, build, start, wait until Tor is connected
#   deploy/onion/onion.sh off    stop it. The key stays, so `up` brings the same address back
#
# The live Caddy and n3xu5d are never touched.
set -Eeuo pipefail
umask 077
cd "$(dirname "$0")"
VPS=${VPS:-n3xu5-box}
fail() { echo "FAIL: $*" >&2; exit 1; }

case ${1:-} in
key)
  command -v tor >/dev/null || fail "Tor isn't on this machine: sudo apt install tor"
  ssh "$VPS" 'test ! -e /opt/onion/tor/service/hs_ed25519_secret_key' || fail "the box already has a key, or can't be reached; nothing sent"
  d=$(mktemp -d -p "${XDG_RUNTIME_DIR:?}") # memory, never the disk
  trap 'rm -rf -- "${d:?}"' EXIT
  # Tor writes the key as it starts; with its network off, it reaches nobody.
  touch "$d/torrc"
  timeout 20 tor -f "$d/torrc" --defaults-torrc "$d/torrc" --quiet --DisableNetwork 1 --SocksPort 0 \
    --DataDirectory "$d/data" --HiddenServiceDir "$d/service" --HiddenServicePort 80 &
  for _ in $(seq 1 50); do [ -s "$d/service/hostname" ] && break; sleep 0.2; done
  kill %1 2>/dev/null || true; wait 2>/dev/null || true
  [ -s "$d/service/hostname" ] || fail "Tor made no key"
  tar -C "$d" -cf - service/hostname service/hs_ed25519_public_key service/hs_ed25519_secret_key |
    ssh "$VPS" 'umask 077 && install -d -m 700 -o 10002 -g 10002 /opt/onion/tor && tar -C /opt/onion/tor -xf - && chown -R 10002:10002 /opt/onion/tor/service && chmod 700 /opt/onion/tor/service'
  echo "sent. The address: $(cat "$d/service/hostname")"
  ;;
up)
  ssh "$VPS" 'test -s /opt/onion/tor/service/hs_ed25519_secret_key' || fail "no key on the box yet: run '$0 key' first"
  tar -cf - --mode=u=rwX,go=rX Dockerfile torrc Caddyfile compose.yml | ssh "$VPS" 'tar -C /opt/onion --no-same-owner -xpf -'
  ssh "$VPS" bash -s <<'REMOTE'
set -Eeuo pipefail
cd /opt/onion
install -d -m 700 -o 10002 -g 10002 run
docker compose up -d --build --force-recreate
for _ in $(seq 1 90); do
  docker logs onion-tor 2>&1 | grep -q 'Bootstrapped 100%' && { echo "connected: $(cat tor/service/hostname)"; exit 0; }
  sleep 1
done
docker logs --tail 5 onion-tor; echo "FAIL: Tor didn't connect in 90 seconds" >&2; exit 1
REMOTE
  ;;
off) ssh "$VPS" 'cd /opt/onion && docker compose down' ;;
*) fail "usage: $0 key|up|off" ;;
esac
