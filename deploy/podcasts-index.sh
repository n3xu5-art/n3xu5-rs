#!/usr/bin/env bash
# The index for the search of podcasts (docs/design/PODCASTS.md §3), made new once a week. Installed on
# the VPS as /usr/local/sbin/podcasts-index.sh, run by podcasts-index.timer.
#
# It gets the public file of Podcast Index and makes a small one of it, in data/podcasts/index.db. The
# server takes the new one by itself. The file is what strangers wrote, so a container with no network,
# no keys and no database of ours unpacks and reads it, and it stops after two hours.
#
# Root writes nothing in data/podcasts, because the server's own user could put a link there that leads
# somewhere else. Make the folder by hand, one time:
#   install -d -o 10001 -g 10001 -m 755 /opt/n3xu5d/data/podcasts
#
# If something goes wrong, the old index stays and the operator gets a message.
set -Eeuo pipefail
umask 022
DIR=${ROOT:-/opt/n3xu5d}/data/podcasts
IMAGE=${IMAGE:-localhost/n3xu5d:test}
WORK=${WORK:-/var/lib/n3xu5d-podcasts} # only root can write here
URL=${PODCASTS_URL:-https://public.podcastindex.org/podcastindex_feeds.db.tgz}
NTFY_ENV=${NTFY_ENV:-/etc/gitea-backup/ntfy.env}
LOCKS=${LOCKS:-/run}
NAME=n3xu5d-podcasts-index
GIB=$((1 << 30))
PACKED=3 UNPACKED=7 INDEX=1 FREE=3 # GiB: the most of each, and what stays free (the uploads stop at 2)

ours=no step="to start"
clean() { # what this run made, and only that
  docker rm -f "$NAME" >/dev/null 2>&1 || true
  rm -f -- "$WORK/feeds.db.tgz" "$WORK/unpacked/feeds.db"
}
end() {
  rc=$?
  trap - EXIT
  [ "$ours" = no ] || clean
  [ "$rc" = 0 ] && exit 0
  echo "podcasts-index: failed at the step: $step" >&2
  # shellcheck disable=SC1090
  [ ! -r "$NTFY_ENV" ] || . "$NTFY_ENV"
  [ -z "${NTFY_URL:-}" ] || curl -fsS -o /dev/null -m 20 -H "Title: n3xu5: podcast search not renewed" \
    -d "It failed at this step: $step. The old index stays." "$NTFY_URL" || true
  exit "$rc"
}
trap end EXIT
trap 'exit 143' TERM INT HUP

step="to be the only one"
exec 9>"$LOCKS/podcasts-index.lock"
flock -n 9
step="to wait for the backup"
# Only until it is free: a backup that starts later doesn't wait for this, and copies none of it.
exec 8>"$LOCKS/n3xu5d-backup.lock"
flock -w 7200 8
exec 8>&-

step="to find the folder $DIR"
[ -d "$DIR" ]
[ ! -L "$DIR" ]
install -d -m 755 "$WORK"
install -d -m 700 -o 10001 -g 10001 "$WORK/unpacked"
ours=yes
clean

need=$((PACKED + UNPACKED + 2 * INDEX + FREE)) # an index is up to two times its size while it is made
step="to find $need GiB of free disk"
[ "$(df --output=avail -B1 "$DIR" | tail -1)" -ge $((need * GIB)) ]

step="to get the file"
# ulimit, because curl before 8.4 ignores --max-filesize if the server doesn't say the size.
(
  ulimit -f $((PACKED << 20))
  curl -fsS --proto '=https' --retry 3 --retry-max-time 7200 -m 7200 --limit-rate 20M \
    --max-filesize $((PACKED * GIB)) -o "$WORK/feeds.db.tgz" "$URL"
)

step="to read the file"
docker run --rm --name "$NAME" --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --memory 1g --cpus 1 --cpu-shares 128 --tmpfs /tmp:size=256m \
  -v "$WORK/feeds.db.tgz:/in/feeds.db.tgz:ro" -v "$WORK/unpacked:/unpacked" -v "$DIR:/podcasts" \
  --entrypoint timeout "$IMAGE" -k 10 7200 bash -euo pipefail -c "
    tar -xzOf /in/feeds.db.tgz --wildcards --exclude '._*' '*podcastindex_feeds.db' | head -c $((UNPACKED * GIB)) > /unpacked/feeds.db
    nice -n 19 n3x podcasts index --from /unpacked/feeds.db --out /podcasts/index.db --max-bytes $((INDEX * GIB)) --min-free $((FREE * GIB))"
