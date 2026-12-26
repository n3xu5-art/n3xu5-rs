#!/usr/bin/env bash
# Everything on the box that the other nightly backups don't cover: Matrix (stopped briefly, for a
# consistent copy of its database), Element's config, ngircd, Five Dollar Wrench's lobby records, Headscale and RustDesk (their private
# keys: without them every device has to pair again), the onion address's key (losing it loses the
# address), and Caddy's config. Installed as
# /usr/local/sbin/services-backup.sh, run by services-backup.timer. Same shape as n3xu5d-backup.sh:
# age-encrypted to /etc/gitea-backup/age-recipient.pub, uploaded to B2, then verified.
set -Eeuo pipefail
umask 077
LOG=/var/log/services-backup.log
LOCK=/run/services-backup.lock
log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*" | tee -a "$LOG" >&2; }
fail() { log "ERROR: $*"; exit 1; }
exec 9>"$LOCK"
flock -n 9 || fail "another backup is running"
STAMP=$(date -u +%Y%m%dT%H%M%SZ)
TMP=$(mktemp -d /var/tmp/services-backup.XXXXXX)
restart_matrix() { docker start tuwunel >/dev/null 2>&1 || true; }
trap 'rc=$?; restart_matrix; [ $rc -ne 0 ] && log "FAILED (exit $rc)"; rm -rf "$TMP"; exit $rc' EXIT
log "start $STAMP"
NAME=services-$STAMP.tar
paths=()
for p in opt/element/config.json etc/ngircd opt/caddy/Caddyfile; do [ -e "/$p" ] && paths+=("$p"); done
for p in opt/headscale opt/onion/tor/service root/rustdesk-data var/lib/5dw-lobby; do [ -e "/$p" ] && paths+=("$p"); done
docker stop tuwunel >/dev/null || fail "couldn't stop tuwunel"
tar -C / --numeric-owner -cf "$TMP/$NAME" opt/tuwunel "${paths[@]}"
restart_matrix
log "archive ok: $NAME $(stat -c %s "$TMP/$NAME") bytes: opt/tuwunel ${paths[*]}"
age -R /etc/gitea-backup/age-recipient.pub -o "$TMP/$NAME.age" "$TMP/$NAME"
rm -f "$TMP/$NAME"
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
