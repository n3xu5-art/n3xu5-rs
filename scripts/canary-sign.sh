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
# Re-run before every_days runs out. If you ever can't truthfully sign it, don't: let it go stale.
# Not legal advice: canaries are untested in court in most places; check before relying on one.
set -euo pipefail
key=${1:?usage: scripts/canary-sign.sh <signing key fingerprint> [--first-time]}
first=${2:-}
VPS=${VPS:-n3xu5-box}
stop() { echo "NOT UPLOADED: $1. The site still shows the canary it had before." >&2; exit 1; }
# Before the signature, so that a wrong or dead server costs nothing.
ssh -o ConnectTimeout=15 "$VPS" test -d /opt/n3xu5d/data || stop "cannot reach n3xu5d's folder on $VPS"
work=$(mktemp -d)
trap 'rm -rf -- "${work:?}"' EXIT

today=$(date -u +%Y-%m-%d)
# Proof the text wasn't written in advance: the newest Bitcoin block at signing time.
tip=$(curl -fsS -m 20 https://mempool.space/api/blocks/tip/hash) || { echo "couldn't fetch the latest block hash" >&2; exit 1; }
height=$(curl -fsS -m 20 https://mempool.space/api/blocks/tip/height) || { echo "couldn't fetch the block height" >&2; exit 1; }

cat >"$work/canary.txt" <<TEXT
n3xu5 warrant canary, $today

As of the date above, the operator of n3xu5 states:

1. We have not received any order, letter or request that came with an instruction to keep
   it secret (such as a gag order or a National Security Letter).
2. We have not been asked or required to change our software or systems to watch members, or
   to weaken their encryption.
3. To our knowledge, no one has searched or seized our servers or our keys.
4. We have not handed member data to a government or anyone else in response to a legal
   demand.

This statement is re-signed at least every 30 days. If it goes stale, disappears, or stops
verifying, assume something here is no longer true and we can't tell you.

Latest Bitcoin block at signing: height $height, hash $tip
TEXT
# Once the onion address is announced (docs/RUNBOOK-onion.md), every canary vouches for it.
onion=$(dirname "$0")/../deploy/onion/address
[ ! -s "$onion" ] || printf '\nOur onion address: %s\n' "$(cat "$onion")" >>"$work/canary.txt"

echo "── the canary:"; cat "$work/canary.txt"; echo
gpg --local-user "$key" --clearsign --output "$work/canary.asc" "$work/canary.txt"
gpg --verify "$work/canary.asc"
read -r -p "Upload this canary to $VPS? [y/N] " ok
[ "$ok" = y ] || { echo "not uploaded"; exit 0; }

if [ "$first" = --first-time ]; then
  gpg --armor --export "$key" >"$work/canary-signer.asc"
  scp -q "$work/canary-signer.asc" "$VPS:/opt/n3xu5d/keys/canary-signer.asc" || stop "the public key did not go up"
  ssh "$VPS" 'chown 10001:10001 /opt/n3xu5d/keys/canary-signer.asc && chmod 0644 /opt/n3xu5d/keys/canary-signer.asc' \
    || stop "the server did not take the public key"
fi
scp -q "$work/canary.asc" "$VPS:/opt/n3xu5d/data/canary.asc.new" || stop "the canary did not go up"
ssh "$VPS" 'cd /opt/n3xu5d/data && chown 10001:10001 canary.asc.new && chmod 0644 canary.asc.new && mv canary.asc.new canary.asc' \
  || stop "the server did not put the canary in place"
ssh "$VPS" cat /opt/n3xu5d/data/canary.asc | cmp -s - "$work/canary.asc" \
  || { echo "NOT SURE: the canary on $VPS is not the one you signed. Run this again." >&2; exit 1; }
echo "UPLOADED: $VPS has the canary you signed. Check that https://n3xu5.art/canary says Current."
