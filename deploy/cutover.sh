#!/usr/bin/env bash
# Move the platform from beta.n3xu5.art to n3xu5.art (tasks/PLAN-2026-11.md §6). Nova runs this,
# from the laptop, in the repo. docs/RUNBOOK-cutover.md says when.
#
#   deploy/cutover.sh check      read-only: is everything ready? Changes nothing. (the default)
#   deploy/cutover.sh rehearse   the whole build and a boot test, using the test dump, on the box.
#                                Live is untouched. REAL=1 uses a fresh export of the live data.
#   deploy/cutover.sh go         the real thing: asks you to type CUT OVER first.
#   deploy/cutover.sh rollback <stamp>   back to beta, DNS included.
set -Eeuo pipefail
umask 077
cd "$(dirname "$0")/.."
VPS=n3xu5-box
IP=9.247.136.78
APEX=n3xu5.art
LOCAL=$HOME/.local/share/n3xu5-cutover
TOKEN=$HOME/.config/n3xu5/cloudflare-dns.token
WORKER=$HOME/DevOps/WebDev/n3xu5/workers/auth
API=https://api.cloudflare.com/client/v4
cmd=${1:-check}
say() { printf '\n── %s\n' "$*"; }
box() { ssh "$VPS" bash -s -- "$@" < deploy/cutover-box.sh; }
no=0
ok() { printf '  ok    %s\n' "$*"; }
bad() { printf '  STOP  %s\n' "$*"; no=$((no + 1)); }
warn() { printf '  note  %s\n' "$*"; }

cf() { # method path [json]
  local h; h=$(mktemp); chmod 600 "$h"
  printf 'Authorization: Bearer %s\n' "$(cat "$TOKEN")" >"$h"
  curl -s -H @"$h" -H 'Content-Type: application/json' -X "$1" "$API$2" ${3:+-d "$3"}
  shred -u "$h"
}
zone() { cf GET "/zones?name=$APEX" | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"][0]["id"])'; }

preflight() {
  say "Checking"
  [ -z "$(git status --porcelain)" ] && ok "this repo is committed" || bad "uncommitted changes here"
  ssh -o ConnectTimeout=10 "$VPS" true && ok "the box answers" || bad "can't reach the box"
  [ -r "$TOKEN" ] && [ "$(cf GET "/zones?name=$APEX" | python3 -c 'import json,sys; print(json.load(sys.stdin)["success"])')" = True ] \
    && ok "the DNS token works" || bad "the DNS token doesn't work"
  ssh "$VPS" 'test "$(df --output=avail -BG / | tail -1 | tr -dc 0-9)" -gt 10' && ok "over 10 GB free on the box" || bad "under 10 GB free on the box"
  ssh "$VPS" "tail -1 /var/log/n3xu5d-backup.log | grep -q success" && ok "the last n3xu5d backup succeeded" || bad "the last n3xu5d backup didn't succeed"
  ssh "$VPS" 'test -e /opt/n3xu5d/.restore-test-pass' && ok "a restore has been proven on the box" || warn "no restore-test record on the box"
  (cd "$WORKER" && timeout 60 npx --yes wrangler@4 whoami 2>&1 | grep -qi "logged in") && ok "wrangler is signed in" || bad "wrangler isn't signed in, so the live data can't be exported"
  rclone lsd r2: >/dev/null 2>&1 && ok "rclone reaches R2" || bad "no working rclone remote called r2: (the live mail and files need it; see the runbook)"
  warn "keys in browsers belong to beta.n3xu5.art and don't follow: anyone with data on beta needs a saved recovery phrase"
  warn "Drive files, boards and accounts made on beta don't move: the live site's data replaces them (beta's copy is kept)"
  warn "members' mail needs the email-gate patch, which is yours to deploy afterwards"
  warn "member sites at *.n3xu5.art still need a wildcard certificate; they stay down until then"
}

export_live() { # stamp
  local d=$LOCAL/$1 db
  mkdir -p "$d/r2"
  db=$(grep -m1 database_name "$WORKER/wrangler.toml" | cut -d'"' -f2)
  say "Exporting the live site's data to $d"
  (cd "$WORKER" && npx --yes wrangler@4 d1 export "$db" --remote --output "$d/d1.sql")
  for b in n3xu5-mail n3xu5-pages n3xu5-files; do rclone copy --transfers 4 "r2:$b" "$d/r2/$b"; done
  [ -s "$d/d1.sql" ] || { echo "the export is empty" >&2; exit 1; }
}

ship() { # stamp
  say "Sending it to the box"
  ssh "$VPS" "mkdir -p /opt/n3xu5d/cutover/$1 && chmod 700 /opt/n3xu5d/cutover"
  tar -C "$LOCAL/$1" -cz . | ssh "$VPS" "tar -C /opt/n3xu5d/cutover/$1 -xz"
}

set_dns() { # to prod
  local z r
  z=$(zone)
  cf GET "/zones/$z/dns_records?name=$APEX" >"$LOCAL/$2-dns-before.json"
  r=$(python3 -c 'import json,sys
for x in json.load(open(sys.argv[1]))["result"]:
    if x["type"] in ("A","AAAA"): print(x["id"])' "$LOCAL/$2-dns-before.json")
  for id in $r; do cf DELETE "/zones/$z/dns_records/$id" >/dev/null; done
  cf POST "/zones/$z/dns_records" "{\"type\":\"A\",\"name\":\"$APEX\",\"content\":\"$IP\",\"ttl\":1,\"proxied\":false}" \
    | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["success"], d; print("DNS:", d["result"]["name"], d["result"]["content"])'
}

restore_dns() { # stamp
  local z; z=$(zone)
  for id in $(cf GET "/zones/$z/dns_records?type=A&name=$APEX" | python3 -c 'import json,sys
for x in json.load(sys.stdin)["result"]: print(x["id"])'); do cf DELETE "/zones/$z/dns_records/$id" >/dev/null; done
  python3 -c 'import json,sys
for x in json.load(open(sys.argv[1]))["result"]:
    if x["type"] in ("A","AAAA"): print(json.dumps({k: x[k] for k in ("type","name","content","ttl","proxied")}))' "$LOCAL/$1-dns-before.json" |
    while read -r rec; do cf POST "/zones/$z/dns_records" "$rec" >/dev/null; done
  echo "DNS restored"
}

smoke() {
  say "Checking the live site"
  local code; for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do
    code=$(curl -s -o /dev/null -m 10 -w '%{http_code}' --resolve "$APEX:443:$IP" "https://$APEX/terms" || true)
    [ "$code" = 200 ] && break; sleep 10
  done
  echo "https://$APEX/terms → $code"
  [ "$code" = 200 ]
  curl -s -o /dev/null -m 10 -w "/drive %{http_code}\n" --resolve "$APEX:443:$IP" "https://$APEX/drive"
  curl -s -o /dev/null -m 10 -w "sso.n3xu5.art/join %{http_code}\n" "https://sso.n3xu5.art/join"
  curl -s -o /dev/null -m 10 -w "beta redirect %{http_code} %{redirect_url}\n" "https://beta.n3xu5.art/terms"
}

stamp=$(date -u +%Y%m%dT%H%M%SZ)
case $cmd in
check)
  preflight
  say "$no problem(s)"
  [ "$no" = 0 ]
  ;;
rehearse)
  mkdir -p "$LOCAL/$stamp"
  if [ "${REAL:-}" = 1 ]; then
    export_live "$stamp"
  else
    say "Using the test dump (REAL=1 uses the live data)"
    cp crates/db/tests/fixtures/d1-export.sql "$LOCAL/$stamp/d1.sql"
    cp -a crates/db/tests/fixtures/r2 "$LOCAL/$stamp/r2"
  fi
  ship "$stamp"
  say "Building"
  box build "$stamp"
  say "Boot test"
  box canary "$stamp"
  say "Forum accounts (nothing changed yet)"
  box links "$stamp"
  ssh "$VPS" "rm -rf /opt/n3xu5d/cutover/$stamp"
  rm -rf "${LOCAL:?}/$stamp"
  say "Rehearsal passed. Nothing live was touched."
  ;;
go)
  preflight
  [ "$no" = 0 ] || { say "$no problem(s): stopping"; exit 1; }
  printf '\nThis moves the platform to %s and retires beta. Type CUT OVER to go: ' "$APEX"
  read -r answer
  [ "$answer" = "CUT OVER" ] || { echo "Stopped. Nothing changed."; exit 1; }
  echo "$stamp" >"$LOCAL/last-stamp"
  mkdir -p "$LOCAL/$stamp"
  export_live "$stamp"
  ship "$stamp"
  say "Building"; box build "$stamp"
  say "Boot test"; box canary "$stamp"
  say "Forum accounts"; box links "$stamp"
  say "Swapping (a short outage on beta)"; box swap "$stamp"
  box links "$stamp" apply
  say "Caddy"; box caddy "$stamp"
  say "DNS"; set_dns "$APEX" "$stamp"
  if ! smoke; then
    say "The site didn't come up. Roll back with: deploy/cutover.sh rollback $stamp"
    exit 1
  fi
  say "Done. Next: docs/RUNBOOK-cutover.md, 'Straight after'."
  ;;
rollback)
  s=${2:-$(cat "$LOCAL/last-stamp")}
  say "Rolling back $s"
  restore_dns "$s"
  box undo "$s"
  say "Back on beta."
  ;;
*) echo "usage: $0 [check|rehearse|go|rollback <stamp>]" >&2; exit 2 ;;
esac
