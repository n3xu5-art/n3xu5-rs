#!/usr/bin/env bash
# Turn on outbound mail through Resend. Nova runs this, from the laptop, in the repo. It waits
# silently for the API key, stores it on the box, adds [mail] to the config and restarts n3xu5d.
set -Eeuo pipefail
umask 077
FROM=${1:-noreply@n3xu5.art}
printf 'Paste the Resend API key, then press Enter (nothing will show): '
read -rs key; echo
case $key in re_*) ;; *) echo "that doesn't look like a Resend key" >&2; exit 1 ;; esac
printf '%s\n' "$key" | ssh n3xu5-box 'umask 077; cat > /opt/n3xu5d/keys/resend.key; chown 10001:10001 /opt/n3xu5d/keys/resend.key'
unset key
ssh n3xu5-box bash -s -- "$FROM" <<'REMOTE'
set -Eeuo pipefail
CFG=/opt/n3xu5d/config.toml
if ! grep -q '^\[mail\]' "$CFG"; then
  cp -p "$CFG" "$CFG.before-send"
  python3 -I - "$CFG" "$1" <<'PY'
import sys
path, sender = sys.argv[1:]
s = open(path).read()
a = "\n[[tenant]]\n"
i = s.index(a)
block = f'\n# Outbound mail through the relay (RS-33).\n[mail]\nrelay = "resend"\napi_key_file = "/keys/resend.key"\nfrom = "{sender}"\n'
open(path, "w").write(s[:i] + block + s[i:])
PY
fi
docker restart n3xu5d >/dev/null
sleep 3
docker ps --format '{{.Names}} {{.Status}}' | grep '^n3xu5d '
docker logs --since 1m n3xu5d 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | grep -E ' (ERROR|WARN) ' | tail -3 || true
REMOTE
echo "Done. Send a test from https://n3xu5.art/mail/compose"
