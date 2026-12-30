#!/usr/bin/env bash
# canary-sign.sh against a pretend server, key and block hash: it goes to the right host, and says so
# plainly when the canary did not arrive (2026-12-30: "Connection closed" was all it said).
set -euo pipefail
cd "$(dirname "$0")/.."
t=$(mktemp -d)
trap 'rm -rf -- "${t:?}"' EXIT
mkdir "$t/bin" "$t/box"
cat >"$t/bin/curl" <<'S'
#!/bin/sh
case "$*" in *height*) echo 930000 ;; *) echo 0000abc ;; esac
S
cat >"$t/bin/gpg" <<'S'
#!/bin/sh
[ "$1" = --verify ] && { echo verified >>"$T/signed"; exit 0; }
cp "$6" "$5"
S
cat >"$t/bin/scp" <<'S'
#!/bin/sh
echo "scp ${3%%:*}" >>"$T/hosts"
[ "$FAIL" = scp ] && { echo "Connection closed" >&2; exit 255; }
cp "$2" "$T/box/new"
S
cat >"$t/bin/ssh" <<'S'
#!/bin/sh
[ "$1" = -o ] && shift 2
echo "ssh $1" >>"$T/hosts"
case "$2" in
  test) [ "$FAIL" != reach ] || { echo "Connection closed" >&2; exit 255; } ;;
  cat) [ "$FAIL" = other ] && echo something else || cat "$T/box/canary.asc" ;;
  *) [ "$FAIL" != move ] && mv "$T/box/new" "$T/box/canary.asc" ;;
esac
S
chmod +x "$t"/bin/*
run() { # <what fails> → its output in $out, its exit code in $code
  : >"$t/hosts"; : >"$t/signed"
  code=0
  out=$(echo y | env -u VPS T="$t" FAIL="$1" PATH="$t/bin:$PATH" scripts/canary-sign.sh KEY 2>&1) || code=$?
}
die() { echo "FAIL: $1"; echo "$out"; exit 1; }
run none
[ $code = 0 ] && grep -q '^UPLOADED: n3xu5-box' <<<"$out" || die "a good upload"
[ "$(cut -d' ' -f2 "$t/hosts" | sort -u)" = n3xu5-box ] || die "the default host"
grep -q "n3xu5 warrant canary" "$t/box/canary.asc" || die "what arrived"
run reach
[ $code = 1 ] && grep -q '^NOT UPLOADED: cannot reach' <<<"$out" && [ ! -s "$t/signed" ] || die "a dead server, before the signature"
for what in scp move; do
  run $what
  [ $code = 1 ] && grep -q '^NOT UPLOADED: ' <<<"$out" && ! grep -q '^UPLOADED' <<<"$out" || die "$what fails"
done
run other
[ $code = 1 ] && grep -q '^NOT SURE: ' <<<"$out" || die "another canary is there"
echo "canary-sign: ok"
