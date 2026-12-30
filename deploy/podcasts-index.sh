#!/usr/bin/env bash
# The index for the search of podcasts (docs/design/PODCASTS.md §3), made new once a week. Installed on
# the VPS as /usr/local/sbin/podcasts-index.sh, run by podcasts-index.timer.
#
# It gets the public file of Podcast Index and makes a small one of it, in data/podcasts/index.db. The
# server takes the new one by itself. The file is what strangers wrote, so a container with no network,
# no keys and no database of ours unpacks and reads it. It sees one folder: data/podcasts.
#
# If something goes wrong, the old index stays and the operator gets a message.
set -Eeuo pipefail
umask 022
ROOT=${ROOT:-/opt/n3xu5d}
IMAGE=${IMAGE:-localhost/n3xu5d:test}
URL=${PODCASTS_URL:-https://public.podcastindex.org/podcastindex_feeds.db.tgz}
NTFY_ENV=${NTFY_ENV:-/etc/gitea-backup/ntfy.env}
BACKUP_LOCK=${BACKUP_LOCK:-/run/n3xu5d-backup.lock}
MAX_BYTES=$((1 << 30))      # our index
MIN_FREE=$((3 << 30))       # the uploads stop at 2 GiB
NEED=$((MIN_FREE + (7 << 30) + 2 * MAX_BYTES)) # theirs, packed and not, and our new index
DIR=$ROOT/data/podcasts

# Only the names that this script makes itself.
clean() { rm -f -- "$DIR/feeds.db.tgz" "$DIR/feeds.db" "$DIR/index.new"; }
tell() {
  echo "podcasts-index: $1" >&2
  # shellcheck disable=SC1090
  [ -r "$NTFY_ENV" ] && . "$NTFY_ENV"
  [ -z "${NTFY_URL:-}" ] || curl -fsS -o /dev/null -m 20 -H "Title: n3xu5: podcast search not renewed" -d "$1" "$NTFY_URL" || true
}
step="to start"
trap 'rc=$?; clean; [ $rc -eq 0 ] || tell "It failed at this step: $step. The old index stays."; exit $rc' EXIT

step="to wait for the backup"
exec 9>"$BACKUP_LOCK"
flock -w 7200 9

step="to make the folder"
install -d -o 10001 -g 10001 "$DIR"
clean

step="to find $((NEED >> 30)) GiB of free disk"
[ "$(df --output=avail -B1 "$DIR" | tail -1)" -ge "$NEED" ]

step="to get the file"
curl -fsS --proto '=https' --retry 3 --limit-rate 20M --max-filesize $((3 << 30)) -m 7200 -o "$DIR/feeds.db.tgz" "$URL"
chown 10001:10001 "$DIR/feeds.db.tgz"

step="to read the file"
nice -n 19 docker run --rm --name n3xu5d-podcasts-index --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --memory 1g --cpus 1 --cpu-shares 128 --tmpfs /tmp:size=256m \
  -v "$DIR:/work" --entrypoint bash "$IMAGE" -euo pipefail -c "
    tar -xzOf /work/feeds.db.tgz --wildcards '*podcastindex_feeds.db' | head -c $((7 << 30)) > /work/feeds.db
    rm /work/feeds.db.tgz
    n3x podcasts index --from /work/feeds.db --out /work/index.db --max-bytes $MAX_BYTES --min-free $MIN_FREE"
