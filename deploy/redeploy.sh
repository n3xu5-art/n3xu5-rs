#!/usr/bin/env bash
# Redeploy n3xu5d to the VPS without risking member data (run from the laptop, in this repo).
#
#   1. finds the image GitHub built from this commit (.github/workflows/image.yml): the tree must be
#      clean, committed and pushed;
#   2. has the VPS fetch exactly that image, by its digest, then runs it as a canary on a fresh copy
#      of the live data (n3xu5d-restore.sh canary): its migrations, integrity, both sites, a few routes, a clean log. A failure stops here;
#   3. stops n3xu5d and takes a cold backup (n3xu5d-backup.sh --stopped): kept on the VPS
#      unencrypted for a rollback, and uploaded to B2 encrypted. If that fails, the old
#      container starts again and nothing changes;
#   4. tags the old image :prev, starts the new one (which applies any new migrations), and
#      waits for both sites to answer.
# BUILD=here deploy/redeploy.sh builds the image on this computer and sends it from here instead.
# While something is playing from this computer's Jellyfin, uploads go slowly and step 3 waits for
# the end (scripts/watching.py; WATCHING=ignore goes ahead). Step 3 stops n3xu5d for a while, and
# films on the media links with it.
# If the new one doesn't come up, it prints the one rollback command; it doesn't restore data
# on its own.
#
# Config for a new feature goes into /opt/n3xu5d/config.toml only AFTER this succeeds: if the
# backup fails, the old build starts again, and an old build refuses config keys it doesn't
# know (2026-11-04: adding [join] first took beta and sso down for a minute).
set -euo pipefail
cd "$(dirname "$0")/.."
VPS=${VPS:-n3xu5-box}
[ -z "$(git status --porcelain)" ] || { echo "commit first: a deploy is always a known commit" >&2; exit 2; }
rev=$(git rev-parse --short HEAD)

if [ "${BUILD:-}" = here ]; then
  echo "── building $rev"
  nice -n 19 just image
  echo "── shipping"
  # Compressed: the link drops packets, and uncompressed it once stalled at 2 KB/s.
  podman save localhost/n3xu5d:test | gzip | scripts/watching.py pipe | ssh "$VPS" 'gunzip | docker load' | tail -1
else
  image=$(scripts/image-of.sh "$(git rev-parse HEAD)")
  echo "── the VPS fetches $image"
  # Docker refuses content that isn't what the digest says. The commit is on the image too: a last look
  # that this digest belongs to this commit.
  ssh "$VPS" bash -s -- "$image" "$(git rev-parse HEAD)" <<'REMOTE'
set -euo pipefail
docker pull -q "$1"
made=$(docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1")
[ "$made" = "$2" ] || { echo "WRONG IMAGE: it was made from $made, not $2; nothing has changed" >&2; exit 1; }
docker tag "$1" localhost/n3xu5d:test
docker rmi "$1" >/dev/null
REMOTE
fi

echo "── the Craft apps (mounted at /office, only new versions travel)"
ssh "$VPS" mkdir -p /opt/n3xu5d/office
python3 -I -c 'import json; [print(a, v["version"]) for a, v in json.load(open("static/office/MANIFEST.json"))["apps"].items()]' |
  while read -r app version; do
    if ! ssh -n "$VPS" test -e "/opt/n3xu5d/office/$app/$version/index.html"; then
      echo "   $app $version"
      [ -e "static/office/$app/$version/index.html" ] || scripts/fetch-office.sh </dev/null
      tar -C static/office -cz "$app/$version" | scripts/watching.py pipe | ssh "$VPS" tar -xz -C /opt/n3xu5d/office
    fi
  done
scp -q static/office/MANIFEST.json "$VPS:/opt/n3xu5d/office/MANIFEST.json"

echo "── canary: the new build on a fresh copy of live data (nothing live is touched)"
ssh "$VPS" /usr/local/sbin/n3xu5d-restore.sh canary localhost/n3xu5d:test \
  || { echo "CANARY FAILED: the live server and data are untouched; fix the build first" >&2; exit 1; }

scripts/watching.py wait || { echo "NOT SWAPPED: the live server and data are untouched" >&2; exit 1; }
echo "── backing up, then swapping"
ssh "$VPS" bash -s -- "$rev" <<'REMOTE'
set -euo pipefail
rev=$1
old=$(docker inspect -f '{{.Image}}' n3xu5d)
new=$(docker image inspect -f '{{.Id}}' localhost/n3xu5d:test)
[ "$old" != "$new" ] || { echo "the running image is already this build; nothing to do"; exit 0; }
docker stop n3xu5d >/dev/null
# A build from before the shutdown fix can leave a WAL behind. With the server stopped, this is
# what its own close would have done: move those writes into the database.
python3 -I -c 'import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print("wal", c.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()); c.close()' /opt/n3xu5d/data/n3xu5.db \
  || { docker start n3xu5d >/dev/null; echo "CHECKPOINT FAILED: the old n3xu5d is running again" >&2; exit 1; }
chown --reference=/opt/n3xu5d/data/n3xu5.db /opt/n3xu5d/data/n3xu5.db-* 2>/dev/null || true
if ! /usr/local/sbin/n3xu5d-backup.sh --stopped; then
  docker start n3xu5d >/dev/null
  echo "BACKUP FAILED: the old n3xu5d is running again and nothing changed" >&2
  exit 1
fi
snap=$(ls -t /opt/n3xu5d/snapshots/pre-deploy-n3xu5d-*.tar | head -1)
docker tag "$old" localhost/n3xu5d:prev
docker rm n3xu5d >/dev/null
bucket_mount=() # the key to the bucket with members' files (docs/RUNBOOK-b2-files.md)
[ ! -d /opt/n3xu5d/b2 ] || bucket_mount=(-v /opt/n3xu5d/b2:/b2:ro)
docker run -d --name n3xu5d --restart unless-stopped --log-opt max-size=5m --log-opt max-file=2 --network headscale-net \
  -v /opt/n3xu5d/data:/data -v /opt/n3xu5d/keys:/keys:ro -v /opt/n3xu5d/office:/office:ro \
  -v /opt/n3xu5d/config.toml:/app/config.toml:ro "${bucket_mount[@]}" localhost/n3xu5d:test >/dev/null
coop=$(grep -B1 'kind = "coop"' /opt/n3xu5d/config.toml | sed -n 's/^domain = "\([^"]*\)".*/\1/p')
idp=$(grep -B1 'kind = "idp"' /opt/n3xu5d/config.toml | sed -n 's/^domain = "\([^"]*\)".*/\1/p' || true)
idp=${idp:-sso.n3xu5.art}
ip=""
for _ in $(seq 1 30); do
  ip=$(docker inspect -f '{{(index .NetworkSettings.Networks "headscale-net").IPAddress}}' n3xu5d 2>/dev/null || true)
  if [ -n "$ip" ]; then
    a=$(curl -s -o /dev/null -w '%{http_code}' -m 5 -H "Host: $idp" "http://$ip:8080/" || true)
    b=$(curl -s -o /dev/null -w '%{http_code}' -m 5 -H "Host: $coop" "http://$ip:8080/" || true)
    case "$a$b" in [23]??[23]??) echo "deployed $rev: $idp $a, $coop $b; pre-deploy backup $snap"; exit 0 ;; esac
  fi
  sleep 1
done
docker logs n3xu5d 2>&1 | tail -20
echo "THE NEW BUILD DIDN'T COME UP. To go back to the previous build and the data as it was:" >&2
echo "  ssh $HOSTNAME sudo /usr/local/sbin/n3xu5d-restore.sh rollback $snap" >&2
exit 1
REMOTE
