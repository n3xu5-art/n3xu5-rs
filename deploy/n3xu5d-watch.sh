#!/usr/bin/env bash
# n3xu5d watch (installed on the VPS as /usr/local/sbin/n3xu5d-watch.sh, every 5 minutes by
# n3xu5d-watch.timer). Alerts through the same ntfy topic as the backups, once when a check
# starts failing and once when it recovers, never every run.
#
# Checks: both sites answer over HTTPS (through Caddy, the way members reach them); free disk
# for the data directory stays above 3 GiB (the upload guard refuses below 2 GiB); the last
# n3xu5d backup succeeded within 30 hours, and found members' files in their bucket; the warrant canary isn't overdue.
#
# What it can't see: the whole VPS being down. That needs a check from outside this box.
set -uo pipefail
STATE=/var/lib/n3xu5d-watch
mkdir -p "$STATE"
set -a; . /etc/gitea-backup/ntfy.env; set +a

alert() { # <check> <ok|fail> <message>
  local f="$STATE/$1" was=ok
  [ -f "$f" ] && was=$(cat "$f")
  [ "$was" = "$2" ] && return
  echo "$2" >"$f"
  local title="n3xu5: $1 $([ "$2" = fail ] && echo FAILING || echo recovered)"
  curl -fsS -o /dev/null -m 20 -H "Title: $title" \
    -H "Priority: $([ "$2" = fail ] && echo high || echo default)" -d "$3" "${NTFY_URL:?}" || true
}

coop=$(grep -B1 'kind = "coop"' /opt/n3xu5d/config.toml | sed -n 's/^domain = "\([^"]*\)".*/\1/p')
idp=$(grep -B1 'kind = "idp"' /opt/n3xu5d/config.toml | sed -n 's/^domain = "\([^"]*\)".*/\1/p')
for site in "${idp:-sso.n3xu5.art}" "$coop"; do
  code=$(curl -s -o /dev/null -w '%{http_code}' -m 15 "https://$site/")
  case $code in
    2??|3??) alert "site-$site" ok "https://$site/ answers again ($code)" ;;
    *) alert "site-$site" fail "https://$site/ answered $code" ;;
  esac
done

free=$(df --output=avail -B1 /opt/n3xu5d/data | tail -1)
if [ "$free" -lt $((3 * 1024 * 1024 * 1024)) ]; then
  alert disk fail "only $((free / 1024 / 1024)) MiB free for /opt/n3xu5d/data; uploads stop below 2048 MiB"
else
  alert disk ok "disk has $((free / 1024 / 1024 / 1024)) GiB free again"
fi

last=$(grep -h " success$" /var/log/n3xu5d-backup.log 2>/dev/null | tail -1 | cut -d' ' -f1)
age=$(( $(date -u +%s) - $(date -u -d "${last:-1970-01-01T00:00:00Z}" +%s) ))
if [ "$age" -gt $((30 * 3600)) ]; then
  alert backup fail "the last successful n3xu5d backup was ${last:-never} ($((age / 3600)) h ago)"
else
  alert backup ok "n3xu5d backups are succeeding again (last $last)"
fi

# What the last backup found when it compared the bucket of members' files with the database, if there is one.
bucket=$(grep -hE " bucket (ok|FAILED): " /var/log/n3xu5d-backup.log 2>/dev/null | tail -1 | cut -d' ' -f2-)
case $bucket in
  "bucket ok"*) alert bucket ok "$bucket" ;;
  "bucket FAILED"*) alert bucket fail "$bucket (docs/RUNBOOK-b2-files.md)" ;;
esac

page=$(curl -s -m 15 "https://$coop/canary")
if printf '%s' "$page" | grep -q -E "Overdue|does not verify|can.t be read"; then
  alert canary fail "the warrant canary is overdue or doesn't verify: https://$coop/canary"
elif printf '%s' "$page" | grep -q "Current"; then
  alert canary ok "the warrant canary is current again"
fi
