#!/usr/bin/env bash
# Restoring an n3xu5d backup (installed on the VPS as /usr/local/sbin/n3xu5d-restore.sh).
#
#   n3xu5d-restore.sh test <archive.tar | archive.tar.age> [image]
#       Unpacks into a scratch directory, starts a throwaway container on it (never the live
#       one, never the live data), checks the database's integrity and that both sites answer,
#       then removes the throwaway. An .age archive needs AGE_IDENTITY=<private key file>.
#       On success, writes /opt/n3xu5d/.restore-test-pass with the date and archive.
#
#   n3xu5d-restore.sh canary <image>
#       Before a deploy: a fresh snapshot of the LIVE data, run under the NEW image in a
#       throwaway container (so its migrations run on the copy first), then the same checks as
#       `test` plus a few routes and a clean log. The live container and data aren't touched.
#       deploy/redeploy.sh stops if this fails.
#
#   n3xu5d-restore.sh rollback <pre-deploy-….tar> [image]
#       After a bad deploy: stops n3xu5d, moves the current data aside (nothing is deleted:
#       /opt/n3xu5d/data.replaced-<date>), puts the archive's data back, and starts [image]
#       (default localhost/n3xu5d:prev) with the usual mounts.
# Where members' files are in a bucket ([files.remote], docs/design/STORAGE.md), `test` and `canary` give
# their throwaway the key in /opt/n3xu5d/b2-read, which can only read. With the live key it would hide
# and move the live files, since its copy of the database names them.
set -Eeuo pipefail
umask 077
ROOT=/opt/n3xu5d
NET=headscale-net
cmd=${1:?usage: n3xu5d-restore.sh test|rollback <archive> [image] | canary <image>}
if [ "$cmd" != canary ]; then
  archive=${2:?archive required}
  [ -f "$archive" ] || { echo "no such file: $archive" >&2; exit 2; }
fi

SCRATCH=$(mktemp -d /var/tmp/n3xu5d-restore.XXXXXX)
TEST=n3xu5d-restoretest
COOP=$(grep -B1 'kind = "coop"' "$ROOT/config.toml" | sed -n 's/^domain = "\([^"]*\)".*/\1/p')
IDP=$(grep -B1 'kind = "idp"' "$ROOT/config.toml" | sed -n 's/^domain = "\([^"]*\)".*/\1/p' || true)
IDP=${IDP:-sso.n3xu5.art}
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

# The warrant canary and the ones before it (/canary/archive). They are public, and no backup has them.
bring_canaries() { # <from> <to>
  local f
  for f in canary.asc canary-archive; do
    [ ! -e "$1/$f" ] || cp -a "$1/$f" "$2/$f" || return 1
  done
}

answers() { # <ip> <host>: the status code n3xu5d gives that site's front page
  curl -s -o /dev/null -w '%{http_code}' -m 5 -H "Host: $2" "http://$1:8080/"
}

# The mount that gives the throwaway its read-only key; nothing without a bucket.
bucket_mount=()
read_only_bucket() {
  grep -q '^\[files\.remote\]' "$SCRATCH/restored/config.toml" || return 0
  local key=$ROOT/b2-read/key.toml
  grep -Eq '^read_only *= *true *(#.*)?$' "$key" 2>/dev/null || {
    echo "FAIL: members' files are in a bucket, and $key isn't there with read_only = true" >&2
    echo "      (docs/RUNBOOK-b2-files.md, step 2). The live key must not be used for this." >&2
    exit 1
  }
  bucket_mount=(-v "$ROOT/b2-read:/b2:ro")
}

# Start <image> as the throwaway on $SCRATCH/restored and check it; exits non-zero on failure.
boot_and_check() {
  local image=$1
  read_only_bucket
  docker rm -f "$TEST" >/dev/null 2>&1 || true # left over when the connection to the server broke
  docker run -d --name "$TEST" --network "$NET" \
    -v "$SCRATCH/restored/data:/data" -v "$SCRATCH/restored/keys:/keys:ro" -v "$ROOT/office:/office:ro" \
    -v "$SCRATCH/restored/config.toml:/app/config.toml:ro" "${bucket_mount[@]}" "$image" >/dev/null
  ip=""
  # A first start of a freshly loaded image on this one-CPU box can be slow (cold cache).
  for _ in $(seq 1 90); do
    ip=$(docker inspect -f "{{(index .NetworkSettings.Networks \"$NET\").IPAddress}}" "$TEST" 2>/dev/null || true)
    [ -n "$ip" ] && [ "$(answers "$ip" "$IDP")" != 000 ] && break
    sleep 1
  done
  [ -n "$ip" ] || { docker logs "$TEST" | tail -20; echo "FAIL: the container never came up" >&2; exit 1; }
  docker exec "$TEST" n3x db snapshot --db /data/n3xu5.db --out /data/.restore-check.db >/dev/null \
    || { echo "FAIL: the database failed its integrity check" >&2; exit 1; }
  ok=1
  for host in "$IDP" "$COOP"; do
    code=$(answers "$ip" "$host")
    echo "$host → $code"
    case $code in 2??|3??) ;; *) ok=0 ;; esac
  done
  [ $ok = 1 ] || { docker logs "$TEST" | tail -20; echo "FAIL: a site didn't answer" >&2; exit 1; }
  if [ ${#bucket_mount[@]} -gt 0 ]; then
    # An old backup may name files that were deleted since, so what it finds is for a person to read.
    docker exec "$TEST" n3x store check || echo "NOTE: some of this backup's files aren't in the bucket (above)"
  fi
}

case $cmd in
test)
  image=${3:-localhost/n3xu5d:test}
  unpack "$archive"
  layout "$SCRATCH/restored"
  boot_and_check "$image"
  printf 'restore test passed %s\narchive %s\nimage %s\n' "$(date -u +%FT%TZ)" "$(basename "$archive")" "$image" \
    >"$ROOT/.restore-test-pass"
  echo "PASS: restored, integrity ok, both sites answer"
  ;;
canary)
  image=${2:?image required}
  # Every canary run is kept, so a failure can be read afterwards (2026-11-04: one failed and
  # its reason was lost).
  exec > >(tee -a /var/log/n3xu5d-canary.log) 2>&1
  echo "── canary $(date -u +%FT%TZ) image $image"
  stamp=$(date -u +%Y%m%dT%H%M%SZ)
  docker exec n3xu5d n3x db snapshot --db /data/n3xu5.db --out "/data/.canary-$stamp.db" >/dev/null \
    || { echo "FAIL: couldn't snapshot the live database" >&2; exit 1; }
  mkdir -p "$SCRATCH/restored/data"
  mv "$ROOT/data/.canary-$stamp.db" "$SCRATCH/restored/data/n3xu5.db"
  # Files come and go meanwhile, and one that goes is no failure (tar's exit 1).
  { tar -C "$ROOT/data" --numeric-owner -cf - objects || [ $? -eq 1 ]; } \
    | tar -C "$SCRATCH/restored/data" --numeric-owner -xpf -
  bring_canaries "$ROOT/data" "$SCRATCH/restored/data"
  cp -a "$ROOT/keys" "$SCRATCH/restored/keys"
  cp -p "$ROOT/config.toml" "$SCRATCH/restored/config.toml"
  chown -R 10001:10001 "$SCRATCH/restored/data" "$SCRATCH/restored/keys"
  boot_and_check "$image"
  for check in "$COOP /terms 200" "$COOP /api/files 401" "$IDP /join 200"; do
    read -r host path want <<<"$check"
    got=$(curl -s -o /dev/null -w '%{http_code}' -m 5 -H "Host: $host" "http://$ip:8080$path")
    echo "$host$path → $got"
    [ "$got" = "$want" ] || { docker logs "$TEST" | tail -20; echo "FAIL: $host$path gave $got, wanted $want" >&2; exit 1; }
  done
  # n3xu5d's log is coloured; strip the escapes before looking for levels.
  if docker logs "$TEST" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | grep -E " (ERROR|WARN) "; then
    echo "FAIL: the canary logged errors (above)" >&2; exit 1
  fi
  echo "PASS: the new build runs on a copy of live data"
  ;;
rollback)
  image=${3:-localhost/n3xu5d:prev}
  unpack "$archive"
  docker stop n3xu5d >/dev/null 2>&1 || true
  docker rm n3xu5d >/dev/null 2>&1 || true
  bucket_mount=()
  [ ! -d "$ROOT/b2" ] || bucket_mount=(-v "$ROOT/b2:/b2:ro")
  aside=$ROOT/data.replaced-$(date -u +%Y%m%dT%H%M%SZ)
  mv "$ROOT/data" "$aside"
  echo "the data that was live is kept at $aside"
  mkdir -p "$ROOT/data"
  mv "$SCRATCH/n3xu5d/n3xu5.db" "$ROOT/data/n3xu5.db"
  mv "$SCRATCH/n3xu5d/objects" "$ROOT/data/objects"
  bring_canaries "$aside" "$ROOT/data" || echo "NOTE: sign the canary again (scripts/canary-sign.sh): it is still in $aside" >&2
  chown -R 10001:10001 "$ROOT/data"
  docker run -d --name n3xu5d --restart unless-stopped --log-opt max-size=5m --log-opt max-file=2 --network "$NET" \
    -v "$ROOT/data:/data" -v "$ROOT/keys:/keys:ro" -v "$ROOT/office:/office:ro" -v "$ROOT/config.toml:/app/config.toml:ro" \
    "${bucket_mount[@]}" "$image" >/dev/null
  echo "n3xu5d is back on $image with the archive's data"
  [ ${#bucket_mount[@]} = 0 ] || echo "members' files are in a bucket: now do docs/RUNBOOK-b2-files.md, \"After a restore\""
  ;;
*) echo "unknown command: $cmd" >&2; exit 2 ;;
esac
