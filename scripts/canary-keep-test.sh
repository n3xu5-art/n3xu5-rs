#!/usr/bin/env bash
# canary-keep.sh with a real gpg, the test canaries of the archive page, and a folder in place of the site.
set -euo pipefail
cd "$(dirname "$0")/.."
from=$PWD/crates/web/tests/canary-archive
t=$(mktemp -d)
trap 'rm -rf -- "${t:?}"' EXIT
mkdir -p "$t/site" "$t/a/keys"
cp "$from/one.pub.asc" "$t/a/keys/"
keep() { code=0; out=$(scripts/canary-keep.sh "file://$t/site" "$t/a" 2>&1) || code=$?; }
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
site 2026-05-10.asc; keep; is 1 "no key in the archive" 2 "a key that is not in the archive"
sed 's/have not handed/have handed/' "$from/2026-03-30.asc" >"$t/site/canary.asc"; keep; is 1 "no key in the archive" 2 "a changed text"
{ cat "$from/2026-03-30.asc"; echo "and more"; } >"$t/site/canary.asc"; keep; is 1 "more or less than one" 2 "text after the signature"
{ cat "$from/2026-03-30.asc" "$from/2026-03-30.asc"; } >"$t/site/canary.asc"; keep; is 1 "more or less than one" 2 "two of them"
rm "$t/site/canary.asc"; keep; is 1 "does not give its canary" 2 "no canary on the site"
rm "$t/a/2026-02-01T120000Z.asc"; site 2026-02-01.asc; keep; is 1 "it is older than" 1 "an old one that the archive lost"
echo "canary-keep: ok"
