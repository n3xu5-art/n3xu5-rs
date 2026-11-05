#!/usr/bin/env bash
# Forum backup (installed on the box as /usr/local/sbin/lemmy-backup.sh, run nightly by
# lemmy-backup.timer). Same shape as n3xu5d-backup.sh: one archive, age-encrypted to the recipient
# in /etc/gitea-backup/age-recipient.pub (its private half isn't on this box), uploaded to B2 under
# daily/ (and weekly/ on Sundays, monthly/ on the 1st), then verified.
#
# The archive holds what a restore needs:
#   lemmy.dump   pg_dump custom format; restore with pg_restore into an empty database
#   lemmy.hjson, compose.yml, secrets/   the config, and the keys that keep sessions and SSO working
set -Eeuo pipefail
umask 077
ROOT=/opt/lemmy
LOG=/var/log/lemmy-backup.log
RECIPIENT_FILE=/etc/gitea-backup/age-recipient.pub
LOCK=/run/lemmy-backup.lock

log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*" | tee -a "$LOG" >&2; }
fail() { log "ERROR: $*"; exit 1; }
exec 9>"$LOCK"
flock -n 9 || fail "another backup is running"

STAMP=$(date -u +%Y%m%dT%H%M%SZ)
TMP=$(mktemp -d /var/tmp/lemmy-backup.XXXXXX)
trap 'rc=$?; [ $rc -ne 0 ] && log "FAILED (exit $rc)"; rm -rf "$TMP"; exit $rc' EXIT
log "start $STAMP"

mkdir -p "$TMP/lemmy"
docker exec lemmy-db pg_dump -U lemmy -d lemmy -Fc >"$TMP/lemmy/lemmy.dump" || fail "pg_dump failed"
docker exec -i lemmy-db pg_restore --list <"$TMP/lemmy/lemmy.dump" >/dev/null \
  || fail "the dump isn't readable"
cp -a "$ROOT/lemmy.hjson" "$ROOT/compose.yml" "$ROOT/secrets" "$TMP/lemmy/"

NAME=lemmy-$STAMP.tar
tar -C "$TMP" --numeric-owner -cf "$TMP/$NAME" lemmy
log "archive ok: $NAME $(stat -c %s "$TMP/$NAME") bytes"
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
log "success"
