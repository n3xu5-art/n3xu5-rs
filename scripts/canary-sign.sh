#!/usr/bin/env bash
# Write, sign and publish the warrant canary (D-29). Run by the operator on their own machine:
# the signing key never goes near the server.
#
#   scripts/canary-sign.sh <signing key fingerprint>            sign and upload
#   scripts/canary-sign.sh <fingerprint> --first-time           also upload the public key
#
# Then the live config needs, once:
#   [canary]
#   signed = "/data/canary.asc"
#   signer = "/keys/canary-signer.asc"
#   every_days = 30
#
# It asks for the password of the key in the terminal, so you can go to a password manager and paste. The last line is
# UPLOADED, NOT UPLOADED or NOT SURE.
#
# Re-run before every_days runs out. If you ever can't truthfully sign it, don't: let it go stale.
# Not legal advice: canaries are untested in court in most places; check before relying on one.
set -euo pipefail
key=${1:?usage: scripts/canary-sign.sh <signing key fingerprint> [--first-time]}
first=${2:-}
VPS=${VPS:-n3xu5-box}
stop() { echo "NOT UPLOADED: $1. The site still shows the canary it had before." >&2; exit 1; }
trap 'echo >&2; stop "you stopped it"' INT
gpg --batch --list-secret-keys "$key" >/dev/null 2>&1 || stop "this computer does not have the secret part of the key $key"
# Before the signature, so that a wrong or dead server costs nothing.
ssh -o ConnectTimeout=15 "$VPS" test -d /opt/n3xu5d/data || stop "cannot reach n3xu5d's folder on $VPS"
work=$(mktemp -d) || stop "there is no place for temporary files"
trap 'rm -rf -- "${work:?}"' EXIT

today=$(date -u +%Y-%m-%d)
# Proof the text wasn't written in advance: the newest Bitcoin block at signing time.
tip=$(curl -fsS -m 20 https://mempool.space/api/blocks/tip/hash) || stop "could not get the latest block hash"
height=$(curl -fsS -m 20 https://mempool.space/api/blocks/tip/height) || stop "could not get the block height"

# Each paragraph is one line, so that it fits each screen. /canary/archive shows each change in the words.
cat >"$work/canary.txt" <<TEXT
n3xu5 warrant canary, $today

As of the date above, the operator of n3xu5 states:

1. We have not received any order, letter or request that came with an instruction to keep it secret (such as a gag order or a National Security Letter).

2. We have not been asked or required to change our software or systems to watch members, or to weaken their encryption.

3. To our knowledge, no one has searched or seized our servers or our keys.

4. We have not handed member data to a government or anyone else in response to a legal demand.

This statement is re-signed at least every 30 days. If it goes stale, disappears, or stops verifying, assume something here is no longer true and we can't tell you.

Latest Bitcoin block at signing: height $height, hash $tip
TEXT
# Once the onion address is announced (docs/RUNBOOK-onion.md), every canary vouches for it.
onion=$(dirname "$0")/../deploy/onion/address
[ ! -s "$onion" ] || printf '\nOur onion address: %s\n' "$(cat "$onion")" >>"$work/canary.txt"

echo "── the canary:"; fold -s -w 90 "$work/canary.txt"; echo
# gpg's own window can hold the keyboard and the mouse, and then a person cannot get to a password manager. So gpg never
# opens one: it uses a password that it has already, or the one we ask for here.
sign() {
  LC_ALL=C gpg --batch --quiet --yes --local-user "$key" --output "$work/canary.asc" "$@" --clearsign "$work/canary.txt" 2>"$work/why"
}
if ! sign --pinentry-mode error; then
  while :; do
    IFS= read -rsp "The password of the signing key: " password || stop "there was no password"
    echo >&2
    if [[ -z "$password" || "$password" =~ [[:cntrl:]] ]]; then
      echo "That is empty or has a control key in it. In a terminal, paste with Ctrl+Shift+V. Try again." >&2
      continue
    fi
    ! sign --pinentry-mode loopback --passphrase-fd 3 3< <(printf '%s' "$password") || break
    grep -qi 'bad passphrase' "$work/why" || { cat "$work/why" >&2; stop "gpg did not sign it"; }
    echo "That is not the password. Try again, or stop with Ctrl+C." >&2
  done
  unset password
fi
gpg --verify "$work/canary.asc" || stop "the signature is not good"
read -r -p "Upload this canary to $VPS? [y/N] " ok || true
[ "$ok" = y ] || stop "you did not answer y"
trap 'echo >&2; echo "NOT SURE: you stopped it during the upload. Run this again." >&2; exit 1' INT

if [ "$first" = --first-time ]; then
  gpg --armor --export "$key" >"$work/canary-signer.asc" || stop "gpg did not give the public key"
  scp -q "$work/canary-signer.asc" "$VPS:/opt/n3xu5d/keys/canary-signer.asc" || stop "the public key did not go up"
  ssh "$VPS" 'chown 10001:10001 /opt/n3xu5d/keys/canary-signer.asc && chmod 0644 /opt/n3xu5d/keys/canary-signer.asc' \
    || stop "the server did not take the public key"
fi
# The canary that goes keeps a name in the archive. The new one is more important, so this stops nothing.
kept=yes
ssh "$VPS" 'cd /opt/n3xu5d/data && if [ -e canary.asc ]; then
  mkdir -p canary-archive && chown 10001:10001 canary-archive && old=canary-archive/$(date -u -r canary.asc +%Y-%m-%dT%H%M%SZ).asc &&
    { [ -e "$old" ] || ln canary.asc "$old"; }
fi' || kept=no
[ $kept = yes ] || echo "NOTE: the server did not keep the canary before this one. Tell Claude: a copy must be on GitHub, in the branch canaries."
scp -q "$work/canary.asc" "$VPS:/opt/n3xu5d/data/canary.asc.new" || stop "the canary did not go up"
ssh "$VPS" 'cd /opt/n3xu5d/data && chown 10001:10001 canary.asc.new && chmod 0644 canary.asc.new && mv canary.asc.new canary.asc' \
  || true # a lost connection can come after the move, so the next line looks at what is there
ssh "$VPS" cat /opt/n3xu5d/data/canary.asc | cmp -s - "$work/canary.asc" \
  || { echo "NOT SURE: could not see the canary you signed on $VPS. Run this again." >&2; exit 1; }
echo "UPLOADED: $VPS has the canary you signed. Check that https://n3xu5.art/canary says Current."
