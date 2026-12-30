#!/usr/bin/env bash
# canary-keep.sh with a real gpg, the test canaries of the archive page, and a folder in place of the site.
set -euo pipefail
cd "$(dirname "$0")/.."
from=$PWD/crates/web/tests/canary-archive
t=$(mktemp -d)
trap 'rm -rf -- "${t:?}"' EXIT
mkdir -p "$t/site" "$t/a/keys" "$t/bin"
cp "$from/one.pub.asc" "$t/a/keys/"
export GPG NOW=20260407T120000 # the test keys and canaries are of 2026
GPG=$(command -v gpg)
printf '#!/bin/sh\nexec "$GPG" --faked-system-time "$NOW" "$@"\n' >"$t/bin/gpg"
chmod +x "$t/bin/gpg"
keep() { code=0; out=$(PATH="$t/bin:$PATH" scripts/canary-keep.sh "file://$t/site" "$t/a" 2>&1) || code=$?; }
die() { echo "FAIL: $1"; echo "$out"; ls "$t/a"; exit 1; }
is() { # <code> <what it says> <files in the archive> <name of the test>
  [ "$code" = "$1" ] && grep -qF "$2" <<<"$out" && [ "$(find "$t/a" -maxdepth 1 -name '*.asc' | wc -l)" = "$3" ] || die "$4"
}
site() { cp "$from/$1" "$t/site/canary.asc"; }

site 2026-02-01.asc; keep; is 0 "new: 2026-02-01T120000Z.asc" 1 "the first one"
cmp "$from/2026-02-01.asc" "$t/a/2026-02-01T120000Z.asc" || die "byte for byte"
keep; is 0 "ok: the archive has it" 1 "the same one again"
site 2026-03-01.asc; keep; is 0 "new: 2026-03-01T120000Z.asc" 2 "the next one"
site 2026-02-01.asc; keep; is 1 "the site shows an old canary" 2 "an old one is back"

no="no key in the archive made a good signature"
site 2026-05-10.asc; keep; is 1 "$no" 2 "a key that is not in the archive"
site 2026-03-30.asc
NOW=20260501T120000 keep; is 1 "$no" 2 "a key that expired"
cp "$from/one.revoked.asc" "$t/a/keys/one.pub.asc"; NOW=20260412T120000 keep; is 1 "$no" 2 "a key that is revoked"
cp "$from/one.pub.asc" "$t/a/keys/"
sed 's/have not handed/have handed/' "$from/2026-03-30.asc" >"$t/site/canary.asc"; keep; is 1 "$no" 2 "a changed text"

more="more or less than one signed text"
{ cat "$from/2026-03-30.asc"; echo "and more"; } >"$t/site/canary.asc"; keep; is 1 "$more" 2 "text after the signature"
{ cat "$from/2026-03-30.asc" "$from/2026-03-30.asc"; } >"$t/site/canary.asc"; keep; is 1 "$more" 2 "two of them"
site 2026-03-07.asc; keep; is 1 "$more" 2 "a comment that nobody signed"
rm "$t/site/canary.asc"; keep; is 1 "does not give its canary" 2 "no canary on the site"

cp "$from/two.pub.asc" "$t/a/keys/"
site 2030-01-01.asc; NOW=20300102T120000 keep; is 1 "its date is still to come" 2 "a date in the future"
site note-2026-05-12.asc; NOW=20260513T120000 keep; is 1 "is a note, not a canary" 2 "a note"
sed '3s/^$/ /' "$from/note-2026-05-12.asc" >"$t/site/canary.asc"; NOW=20260513T120000 keep; is 1 "is a note, not a canary" 2 "a note with a space before its title"
site 2026-03-30.asc; keep; is 0 "new: 2026-03-30T120000Z.asc" 3 "and a good one still goes in"
rm "$t/a/2026-02-01T120000Z.asc"; site 2026-02-01.asc; keep; is 1 "it is older than" 2 "an old one that the archive lost"
echo "canary-keep: ok"
