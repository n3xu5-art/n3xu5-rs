#!/usr/bin/env bash
# n3xu5d backup (installed on the VPS as /usr/local/sbin/n3xu5d-backup.sh, run nightly by
# n3xu5d-backup.timer). Same shape as gitea-backup.sh: one archive, age-encrypted to the
# recipient in /etc/gitea-backup/age-recipient.pub (its private half isn't on this box), uploaded
# to B2 under daily/ (and weekly/ on Sundays, monthly/ on the 1st), then verified.
#
# The archive holds everything a restore needs:
#   n3xu5.db     a consistent copy of the database
#   objects/     the stored objects (mail, files, pages: already ciphertext where members' data is)
#   keys/        oidc.jwk and seal.key (without seal.key, authenticator codes can't be checked)
#   config.toml  the live config
#   MANIFEST     date, image id, and how many migrations the database has
# Members' files that are in a bucket (docs/design/STORAGE.md) aren't in it, but the only keys to them
# are: in the database, sealed with seal.key. After the upload, `n3x store check` compares that bucket
# with the database. Its result is a line in the log, which n3xu5d-watch.sh reads: a file that is missing
# there must not hide that a later backup failed.
#
#   n3xu5d-backup.sh              nightly: hot snapshot inside the running container
#   n3xu5d-backup.sh --stopped    before a deploy, with the container already stopped: a cold
#                                 copy, also kept unencrypted in /opt/n3xu5d/snapshots so a
#                                 rollback doesn't need the age key
#
# Once a backup is safely in B2, whatever in /opt/n3xu5d/snapshots is over two weeks old goes,
# copies made by hand included: they hold members' data in the open, deleted data with it.
set -Eeuo pipefail
umask 077
ROOT=/opt/n3xu5d
CONTAINER=n3xu5d
LOG=/var/log/n3xu5d-backup.log
RECIPIENT_FILE=/etc/gitea-backup/age-recipient.pub
SNAPDIR=$ROOT/snapshots
LOCK=/run/n3xu5d-backup.lock
MODE=hot
[ "${1:-}" = --stopped ] && MODE=cold

log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*" | tee -a "$LOG" >&2; }
fail() { log "ERROR: $*"; exit 1; }
exec 9>"$LOCK"
flock -n 9 || fail "another backup is running"

STAMP=$(date -u +%Y%m%dT%H%M%SZ)
TMP=$(mktemp -d /var/tmp/n3xu5d-backup.XXXXXX)
HOTCOPY=$ROOT/data/.snapshot-$STAMP.db
cleanup() { rm -rf "$TMP"; rm -f "$HOTCOPY"; }
trap 'rc=$?; [ $rc -ne 0 ] && log "FAILED (exit $rc)"; cleanup; exit $rc' EXIT
log "start $MODE $STAMP"

# The objects: not what is still being written (`<object>#<n>`), nor unsent letters' attachments: their
# keys are only in the server's memory. A file that goes while this reads is no failure (tar's exit 1).
copy_objects() {
  { tar -C "$ROOT/data" --exclude='*#[0-9]*' --exclude='objects/stash/*' --numeric-owner "$@" -cf - objects \
      || [ $? -eq 1 ]; } | tar -C "$TMP/n3xu5d" --numeric-owner -xpf -
}

# How many files the copied database has that are neither in the copied objects nor in the bucket.
unkept() {
  python3 -I - "$TMP/n3xu5d" <<'PY'
import os, sqlite3, sys
at = sys.argv[1]
db = sqlite3.connect(f"file:{at}/n3xu5.db?mode=ro", uri=True)
tables = {n for (n,) in db.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}
moved = set()
if "remote_objects" in tables:
    moved = {k for (k,) in db.execute("SELECT store_key FROM remote_objects WHERE state != 'gone'")}
files = [k for t in ("user_files", "group_files") if t in tables for (k,) in db.execute(f"SELECT r2_key FROM {t}")]
print(sum(k not in moved and not os.path.exists(f"{at}/objects/files/{k}") for k in files))
PY
}

mkdir -p "$TMP/n3xu5d"
# Before the database, and what came meanwhile after it: a file that moves to the bucket while this runs
# is then in the objects or, by its row, in the database. The other way round it could be in neither.
STARTED=$(date -u -d '-10 minutes' +'%F %T UTC') # an upload that ends now may have written its last byte before
copy_objects
if [ "$MODE" = hot ]; then
  docker inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null | grep -qx true \
    || fail "$CONTAINER isn't running (use --stopped for a cold copy)"
  # Twice at most: a file that came after the first copy and moved to the bucket after the database's is
  # in neither, and the second database knows where it went.
  for _ in 1 2; do
    # Written by n3xu5d's own user inside its own data mount, so nothing on the host can end up
    # owning the database's files.
    out=$(docker exec "$CONTAINER" n3x db snapshot --db /data/n3xu5.db --out "/data/.snapshot-$STAMP.db") \
      || fail "n3x db snapshot failed"
    MIGRATIONS=${out#ok }
    mv "$HOTCOPY" "$TMP/n3xu5d/n3xu5.db"
    copy_objects --newer-mtime="$STARTED"
    [ "$(unkept)" != 0 ] || break
  done
  IMAGE=$(docker inspect -f '{{.Image}}' "$CONTAINER")
else
  if docker inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null | grep -qx true; then
    fail "--stopped, but $CONTAINER is running"
  fi
  [ ! -e "$ROOT/data/n3xu5.db-wal" ] || [ ! -s "$ROOT/data/n3xu5.db-wal" ] \
    || fail "a non-empty WAL is left over: the database wasn't closed cleanly; not copying it cold"
  cp -p "$ROOT/data/n3xu5.db" "$TMP/n3xu5d/n3xu5.db"
  MIGRATIONS=$(python3 -I -c 'import sqlite3,sys
c=sqlite3.connect("file:"+sys.argv[1]+"?mode=ro",uri=True)
assert c.execute("PRAGMA integrity_check").fetchone()[0]=="ok","integrity check failed"
print(c.execute("SELECT COUNT(*) FROM _sqlx_migrations WHERE success").fetchone()[0])' "$TMP/n3xu5d/n3xu5.db") \
    || fail "the cold copy failed its integrity check"
  IMAGE=$(docker inspect -f '{{.Image}}' "$CONTAINER" 2>/dev/null || echo unknown)
fi

UNKEPT=$(unkept)
[ "$UNKEPT" = 0 ] || log "WARNING: $UNKEPT files have a row, but aren't on the disk or in the bucket"
cp -a "$ROOT/keys" "$TMP/n3xu5d/keys"
cp -p "$ROOT/config.toml" "$TMP/n3xu5d/config.toml"
printf 'date %s\nmode %s\nimage %s\nmigrations %s\n' "$STAMP" "$MODE" "$IMAGE" "$MIGRATIONS" \
  >"$TMP/n3xu5d/MANIFEST"

NAME=n3xu5d-$STAMP.tar
tar -C "$TMP" --numeric-owner -cf "$TMP/$NAME" n3xu5d
log "archive ok: $NAME $(stat -c %s "$TMP/$NAME") bytes, $MIGRATIONS migrations, image ${IMAGE:7:12}"

if [ "$MODE" = cold ]; then
  mkdir -p "$SNAPDIR"
  cp "$TMP/$NAME" "$SNAPDIR/pre-deploy-$NAME"
  log "kept $SNAPDIR/pre-deploy-$NAME"
fi

age -R "$RECIPIENT_FILE" -o "$TMP/$NAME.age" "$TMP/$NAME"
rm -f "$TMP/$NAME"
[ -s "$TMP/$NAME.age" ] || fail "encrypted file empty"

set -a; . /etc/gitea-backup/env; set +a
: "${B2_KEY_ID:?}" "${B2_APP_KEY:?}" "${B2_BUCKET:?}" "${B2_ENDPOINT:?}"
export RCLONE_CONFIG_B2S3_TYPE=s3 RCLONE_CONFIG_B2S3_PROVIDER=Other \
       RCLONE_CONFIG_B2S3_ACCESS_KEY_ID="$B2_KEY_ID" \
       RCLONE_CONFIG_B2S3_SECRET_ACCESS_KEY="$B2_APP_KEY" \
       RCLONE_CONFIG_B2S3_ENDPOINT="https://$B2_ENDPOINT"
unset B2_KEY_ID B2_APP_KEY
RC=(rclone --s3-no-check-bucket --quiet)
tiers=(daily)
[ "$(date -u +%u)" = 7 ] && tiers+=(weekly)
[ "$(date -u +%d)" = 01 ] && tiers+=(monthly)
for t in "${tiers[@]}"; do
  "${RC[@]}" copyto "$TMP/$NAME.age" "B2S3:$B2_BUCKET/$t/$NAME.age" || fail "upload to $t/ failed"
  "${RC[@]}" check "$TMP" "B2S3:$B2_BUCKET/$t" --include "$NAME.age" --one-way || fail "verification of $t/$NAME.age failed"
  log "uploaded+verified $t/$NAME.age"
done
if [ -d "$SNAPDIR" ]; then
  find "$SNAPDIR" -mindepth 1 -maxdepth 1 -type f -mtime +13 -print -delete \
    | while read -r old; do log "pruned $old"; done
fi
log "success"
if [ "$MODE" = hot ] && grep -q '^\[files\.remote\]' "$ROOT/config.toml"; then
  if checked=$(docker exec "$CONTAINER" n3x store check 2>&1); then went=ok; else went=FAILED; fi
  log "bucket $went: $(head -1 <<<"$checked")"
fi
