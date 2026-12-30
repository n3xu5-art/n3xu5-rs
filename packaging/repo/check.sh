#!/usr/bin/env bash
# Look at our package repository from outside, as a new computer does: is all that it gives signed by our keys, is
# the first package that a person gets the one in the signed list, and is the signature good for two more weeks?
#
#   packaging/repo/check.sh
#
# It needs only the public keys in keys/<channel>, so it runs on any computer that is not the server.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
CHANNEL="${CHANNEL:-stable}"
KEYS="${KEYS:-$HERE/keys/$CHANNEL}"
ADDRESS="${ADDRESS:-$(cat "$HERE/address")}"
WORK="$(mktemp -d)"
trap 'rm -rf -- "${WORK:?}"' EXIT
cd "$WORK"
fail() { echo "BAD: $*" >&2; exit 1; }
get() { curl -fsSL -m 60 -o "$2" "$ADDRESS/$1" || fail "$ADDRESS/$1 does not answer"; }
signed() { gpgv --quiet --keyring ./keys.gpg "$@" 2>/dev/null || fail "our keys did not sign ${*: -1}"; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
for key in "$KEYS"/?.asc; do gpg --dearmor <"$key"; done >keys.gpg

get "apt/dists/$CHANNEL/InRelease" InRelease
signed --output Release InRelease
end="$(sed -n 's/^Valid-Until: //p' Release)"
(( $(date -d "$end" +%s) > $(date -d "+14 days" +%s) )) || fail "apt stops on $end. Run: packaging/repo/publish.sh --again"
get "apt/dists/$CHANNEL/main/binary-amd64/Packages" Packages
grep -q " $(sum Packages) .* main/binary-amd64/Packages$" Release || fail "the list of apt is not the signed one"
get n3xu5-repo.deb n3xu5-repo.deb
grep -qx "SHA256: $(sum n3xu5-repo.deb)" Packages || fail "n3xu5-repo.deb is not in the signed list"

for arch in aarch64 x86_64; do # the last one is also used below
  get "rpm/$CHANNEL/$arch/repodata/repomd.xml" repomd.xml
  get "rpm/$CHANNEL/$arch/repodata/repomd.xml.asc" repomd.xml.asc
  signed repomd.xml.asc repomd.xml
  get "arch/$CHANNEL/$arch/n3xu5.db" n3xu5.db
  get "arch/$CHANNEL/$arch/n3xu5.db.sig" n3xu5.db.sig
  signed n3xu5.db.sig n3xu5.db
done
get n3xu5-repo.rpm n3xu5-repo.rpm
list="$(sed -n 's/.*href="\(repodata\/[^"]*primary.xml.gz\)".*/\1/p' repomd.xml)"
get "rpm/$CHANNEL/x86_64/$list" primary.gz
grep -q "$(sum primary.gz)" repomd.xml || fail "the list of dnf is not the signed one"
gunzip -c primary.gz | grep -q "$(sum n3xu5-repo.rpm)" || fail "n3xu5-repo.rpm is not in the signed list"
get n3xu5-repo.pkg.tar.zst n3xu5-repo.pkg.tar.zst
bsdtar -xOf n3xu5.db | grep -qx "$(sum n3xu5-repo.pkg.tar.zst)" || fail "n3xu5-repo.pkg.tar.zst is not in the signed list"
echo "ok: $ADDRESS gives what we signed, until $end"
