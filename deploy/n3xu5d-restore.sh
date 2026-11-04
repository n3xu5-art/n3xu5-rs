#!/usr/bin/env bash
# Restoring an n3xu5d backup (installed on the VPS as /usr/local/sbin/n3xu5d-restore.sh).
#
#   n3xu5d-restore.sh test <archive.tar | archive.tar.age> [image]
#       Unpacks into a scratch directory, starts a throwaway container on it (never the live
#       one, never the live data), checks the database's integrity and that both sites answer,
#       then removes the throwaway. An .age archive needs AGE_IDENTITY=<private key file>.
#       On success, writes /opt/n3xu5d/.restore-test-pass with the date and archive.
#
#   n3xu5d-restore.sh rollback <pre-deploy-….tar> [image]
#       After a bad deploy: stops n3xu5d, moves the current data aside (nothing is deleted:
#       /opt/n3xu5d/data.replaced-<date>), puts the archive's data back, and starts [image]
#       (default localhost/n3xu5d:prev) with the usual mounts.
set -Eeuo pipefail
umask 077
ROOT=/opt/n3xu5d
NET=headscale-net
cmd=${1:?usage: n3xu5d-restore.sh test|rollback <archive> [image]}
archive=${2:?archive required}
[ -f "$archive" ] || { echo "no such file: $archive" >&2; exit 2; }

SCRATCH=$(mktemp -d /var/tmp/n3xu5d-restore.XXXXXX)
TEST=n3xu5d-restoretest
cleanup() {
  docker rm -f "$TEST" >/dev/null 2>&1 || true
  rm -rf -- "${SCRATCH:?}"
}
trap cleanup EXIT

unpack() {
  local a=$1
  if [[ $a == *.age ]]; then
    [ -n "${AGE_IDENTITY:-}" ] || { echo "an .age archive needs AGE_IDENTITY=<key file>" >&2; exit 2; }
    age -d -i "$AGE_IDENTITY" -o "$SCRATCH/archive.tar" "$a"
    a=$SCRATCH/archive.tar
  fi
  tar -C "$SCRATCH" --numeric-owner -xf "$a"
  [ -f "$SCRATCH/n3xu5d/n3xu5.db" ] || { echo "not an n3xu5d backup (no n3xu5d/n3xu5.db)" >&2; exit 1; }
  cat "$SCRATCH/n3xu5d/MANIFEST"
}

# The layout the live container expects: data/{n3xu5.db,objects}, keys/, config.toml.
layout() {
  local d=$1
  mkdir -p "$d/data"
  mv "$SCRATCH/n3xu5d/n3xu5.db" "$d/data/n3xu5.db"
  mv "$SCRATCH/n3xu5d/objects" "$d/data/objects"
  mv "$SCRATCH/n3xu5d/keys" "$d/keys"
  mv "$SCRATCH/n3xu5d/config.toml" "$d/config.toml"
  chown -R 10001:10001 "$d/data" "$d/keys"
}

answers() { # <ip> <host>: the status code n3xu5d gives that site's front page
  curl -s -o /dev/null -w '%{http_code}' -m 5 -H "Host: $2" "http://$1:8080/"
}

case $cmd in
test)
  image=${3:-localhost/n3xu5d:test}
  unpack "$archive"
  layout "$SCRATCH/restored"
  docker run -d --name "$TEST" --network "$NET" \
    -v "$SCRATCH/restored/data:/data" -v "$SCRATCH/restored/keys:/keys:ro" \
    -v "$SCRATCH/restored/config.toml:/app/config.toml:ro" "$image" >/dev/null
  ip=""
  for _ in $(seq 1 30); do
    ip=$(docker inspect -f "{{(index .NetworkSettings.Networks \"$NET\").IPAddress}}" "$TEST" 2>/dev/null || true)
    [ -n "$ip" ] && [ "$(answers "$ip" sso.n3xu5.art)" != 000 ] && break
    sleep 1
  done
  [ -n "$ip" ] || { docker logs "$TEST" | tail -20; echo "FAIL: the restored container never came up" >&2; exit 1; }
  docker exec "$TEST" n3x db snapshot --db /data/n3xu5.db --out /data/.restore-check.db >/dev/null \
    || { echo "FAIL: the restored database failed its integrity check" >&2; exit 1; }
  ok=1
  for host in sso.n3xu5.art beta.n3xu5.art; do
    code=$(answers "$ip" "$host")
    echo "$host → $code"
    case $code in 2??|3??) ;; *) ok=0 ;; esac
  done
  [ $ok = 1 ] || { docker logs "$TEST" | tail -20; echo "FAIL: a restored site didn't answer" >&2; exit 1; }
  printf 'restore test passed %s\narchive %s\nimage %s\n' "$(date -u +%FT%TZ)" "$(basename "$archive")" "$image" \
    >"$ROOT/.restore-test-pass"
  echo "PASS: restored, integrity ok, both sites answer"
  ;;
rollback)
  image=${3:-localhost/n3xu5d:prev}
  unpack "$archive"
  docker stop n3xu5d >/dev/null 2>&1 || true
  docker rm n3xu5d >/dev/null 2>&1 || true
  aside=$ROOT/data.replaced-$(date -u +%Y%m%dT%H%M%SZ)
  mv "$ROOT/data" "$aside"
  echo "the data that was live is kept at $aside"
  mkdir -p "$ROOT/data"
  mv "$SCRATCH/n3xu5d/n3xu5.db" "$ROOT/data/n3xu5.db"
  mv "$SCRATCH/n3xu5d/objects" "$ROOT/data/objects"
  chown -R 10001:10001 "$ROOT/data"
  docker run -d --name n3xu5d --restart unless-stopped --network "$NET" \
    -v "$ROOT/data:/data" -v "$ROOT/keys:/keys:ro" -v "$ROOT/config.toml:/app/config.toml:ro" \
    "$image" >/dev/null
  echo "n3xu5d is back on $image with the archive's data"
  ;;
*) echo "unknown command: $cmd" >&2; exit 2 ;;
esac
