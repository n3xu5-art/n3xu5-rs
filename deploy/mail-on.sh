#!/usr/bin/env bash
# HISTORICAL (ran 2026-11-07): the Worker now lives in workers/email-gate/ and is deployed from
# there (its README). Kept as the record of how the bridge was switched on; do not run it again.
# Turn on members' mail. Nova runs this, from the laptop, in the repo, after n3xu5d has the
# /internal/mail/rcpt route. It makes email-gate's signing key, gives n3xu5d the public half,
# patches email-gate in WebDev/n3xu5, sets its secret and deploys it.
set -Eeuo pipefail
umask 077
cd "$(dirname "$0")/.."
VPS=n3xu5-box
WORKER=$HOME/DevOps/WebDev/n3xu5
KEY=$HOME/.config/n3xu5/mail-bridge.jwk
[ ! -e "$KEY" ] || { echo "$KEY already exists: delete it to make a new key" >&2; exit 1; }
git -C "$WORKER" apply --check "$PWD/deploy/email-gate-bridge.patch"

public=$(cargo run -q -p n3x -- mail-bridge keygen --out "$KEY" 2>/dev/null | sed -n 's/.*public_key = "\(.*\)".*/\1/p')
[ -n "$public" ] || { echo "no public key came back" >&2; exit 1; }

ssh "$VPS" bash -s -- "$public" <<'REMOTE'
set -Eeuo pipefail
CFG=/opt/n3xu5d/config.toml
grep -q '^\[mail_bridge\]' "$CFG" && { echo "[mail_bridge] is already set" >&2; exit 1; }
cp -p "$CFG" "$CFG.before-mail"
python3 -I - "$CFG" "$1" <<'PY'
import sys
path, public = sys.argv[1:]
s = open(path).read()
a = "\n[[tenant]]\n"
i = s.index(a)
open(path, "w").write(s[:i] + f'\n# email-gate\'s public key (RS-41).\n[mail_bridge]\npublic_key = "{public}"\n' + s[i:])
PY
docker restart n3xu5d >/dev/null
REMOTE

git -C "$WORKER" apply "$PWD/deploy/email-gate-bridge.patch"
cd "$WORKER/workers/email-gate"
# -c matters: without it wrangler finds the homepage's wrangler.jsonc at the repo root first.
# The deploy goes first because a deploy can drop a secret set before it.
npx --yes wrangler@4 deploy -c wrangler.toml --var N3XU5D_MAIL_URL:https://n3xu5.art/internal/mail
npx --yes wrangler@4 secret put MAIL_BRIDGE_KEY -c wrangler.toml <"$KEY"
echo "Done. Send a test message to your n3xu5.art address."
