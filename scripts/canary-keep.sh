#!/usr/bin/env bash
# Copy the canary that the site shows now into the archive in this repository, if a key in the archive signed it
# (static/canary/README.md). The canary-archive workflow runs it each day. It changes no file that is there.
#
#   scripts/canary-keep.sh [site] [archive folder]
set -euo pipefail
site=${1:-https://n3xu5.art}
dir=${2:-$(dirname "$0")/../static/canary}
stop() { echo "FAIL: $1" >&2; exit 1; }
work=$(mktemp -d)
trap 'gpgconf --homedir "$work" --kill all; rm -rf -- "${work:?}"' EXIT
got=$work/canary.asc
curl -fsS -m 30 --retry 4 --retry-connrefused --max-filesize 100000 -o "$got" "$site/canary.asc" || stop "$site does not give its canary"

newest=$(find "$dir" -maxdepth 1 -name '*.asc' | sort | tail -n1)
for old in "$dir"/*.asc; do
  cmp -s "$old" "$got" || continue
  [ "$old" = "$newest" ] || stop "the site shows an old canary, $(basename "$old"), and the archive has $(basename "$newest")"
  echo "ok: the archive has it, $(basename "$old")"
  exit 0
done

# Only the signed text and its signature: nothing before, after or between them that nobody signed.
[ "$(head -n1 "$got")" = "-----BEGIN PGP SIGNED MESSAGE-----" ] && [ "$(tail -n1 "$got")" = "-----END PGP SIGNATURE-----" ] &&
  [ "$(grep -c '^-----' "$got")" = 3 ] && [ -z "$(grep -A1 '^-----BEGIN PGP SIGNATURE' "$got" | tail -n1)" ] ||
  stop "the file is more or less than one signed text"
gpg --homedir "$work" --batch --quiet --import "$dir"/keys/*.asc
said=$(gpg --homedir "$work" --batch --status-fd 1 --verify "$got" 2>/dev/null) || said=
# gpg also accepts a key that expired or that is revoked, but it does not say GOODSIG then.
grep -q '^\[GNUPG:\] GOODSIG ' <<<"$said" || stop "no key in the archive made a good signature on it"
# The title is the first paragraph of the signed text, as the page reads it.
title=$(gpg --homedir "$work" --batch --quiet --decrypt "$got" 2>/dev/null | awk 'NF { $1 = $1; t = t " " $0; next } t { exit } END { print t }')
[[ "$title" != *"canary note"* ]] || stop "the file is a note, not a canary"
at=$(awk '$2 == "VALIDSIG" { print $5; exit }' <<<"$said")
[ "$at" -le "$(date +%s)" ] || stop "its date is still to come: $(date -u -d "@$at")"
new=$dir/$(date -u -d "@$at" +%Y-%m-%dT%H%M%SZ).asc
[ ! -e "$new" ] || stop "the archive has a different $(basename "$new")"
[[ "$new" > "$newest" ]] || stop "it is older than $(basename "$newest"), which the archive has"
cp "$got" "$new"
echo "new: $(basename "$new")"
