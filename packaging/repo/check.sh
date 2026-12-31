#!/usr/bin/env bash
# Look at our package repository from outside, as a new computer does: did our keys sign each list, is the first
# package that a person gets the one in the signed list, and are the lists good for two more weeks?
#
#   packaging/repo/check.sh
#   ALL=1 packaging/repo/check.sh             also get each package, and compare it with the signed list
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
get() { curl -fsSL -m 600 -o "$2" "$ADDRESS/$1" || fail "$ADDRESS/$1 does not answer"; }
signed() { gpgv --quiet --keyring ./keys.gpg "$@" 2>/dev/null || fail "our keys did not sign ${*: -1}"; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
is() { # <address> <sha256>
  get "$1" file
  [[ "$(sum file)" = "$2" ]] || fail "$1 is not the one in the signed list"
}
each() { # <folder> < lines with a sha256 and a path: the packages of a signed list
  while read -r sha path; do [[ -z "${ALL:-}" ]] || is "$1/$path" "$sha"; done
}
for key in "$KEYS"/?.asc; do gpg --dearmor <"$key"; done >keys.gpg
is n3xu5.asc "$(sum "$KEYS/1.asc")"

# apt
dist="apt/dists/$CHANNEL"
get "$dist/InRelease" InRelease
signed --output Release InRelease
end="$(sed -n 's/^Valid-Until: //p' Release)"
(( $(date -d "$end" +%s) > $(date -d "+14 days" +%s) )) || fail "apt stops on $end. Run: packaging/repo/publish.sh --again"
while read -r sha _ path; do
  is "$dist/$(dirname "$path")/by-hash/SHA256/$sha" "$sha" # apt gets this one, and other tools the next one
  is "$dist/$path" "$sha"
  [[ "$path" != */Packages ]] || cat file >>Packages
done < <(sed -n '/^SHA256:/,$s/^ //p' Release)
[[ -s Packages ]] || fail "the list of apt is empty"
fields() { awk -v RS= -v want="$1" -F'\n' '{ delete v; for (i = 1; i <= NF; i++) { split($i, p, ": "); v[p[1]] = p[2] } }
  want == "" || v["Package"] == want { print v["SHA256"], v["Filename"] }' Packages | sort -u; }
is n3xu5-repo.deb "$(fields n3xu5-repo | cut -d' ' -f1)"
fields "" | each apt

for arch in aarch64 x86_64; do # the last one is also used below
  # dnf and zypper
  from="rpm/$CHANNEL/$arch"
  get "$from/repodata/repomd.xml" repomd.xml
  get "$from/repodata/repomd.xml.asc" repomd.xml.asc
  signed repomd.xml.asc repomd.xml
  while read -r sha path; do
    is "$from/$path" "$sha"
    [[ "$path" != *primary.xml.gz ]] || gunzip -c file | tr -d '\n' | sed 's/<package /\n&/g' |
      sed -nE 's|.*<name>([^<]*)</name>.*<checksum[^>]*>([0-9a-f]*)</checksum>.*<location href="([^"]*)".*|\2 \3 \1|p' >rpms
  done < <(tr -d '\n' <repomd.xml | sed 's/<data /\n&/g' | sed -nE 's|.*<checksum type="sha256">([0-9a-f]*)</checksum>.*<location href="([^"]*)".*|\1 \2|p')
  cut -d' ' -f1,2 rpms | each "$from"
  # pacman
  from="arch/$CHANNEL/$arch"
  get "$from/n3xu5.db" n3xu5.db
  get "$from/n3xu5.db.sig" n3xu5.db.sig
  signed n3xu5.db.sig n3xu5.db
  bsdtar -xOf n3xu5.db '*/desc' | awk 'p == "%FILENAME%" { f = $0 } p == "%NAME%" { n = $0 } p == "%SHA256SUM%" { print $0, f, n } { p = $0 }' >pkgs
  # pacman gets a signature beside each package.
  cut -d' ' -f1,2 pkgs | each "$from"
  [[ -z "${ALL:-}" ]] || while read -r _ path _; do get "$from/$path" package; get "$from/$path.sig" package.sig; signed package.sig package; done <pkgs
done
is n3xu5-repo.rpm "$(sed -n 's/ .* n3xu5-repo$//p' rpms)"
is n3xu5-repo.pkg.tar.zst "$(sed -n 's/ .* n3xu5-repo$//p' pkgs)"

# What the apps on Windows, Mac and AppImage get by themselves.
if curl -fsSL -m 600 -o list.asc "$ADDRESS/app/list.asc" 2>/dev/null; then
  signed --output list list.asc
  until="$(sed -n '1s/.*"until":\([0-9]*\).*/\1/p' list)"
  (( until > $(date -d "+14 days" +%s) )) || fail "the list of the apps is too old. Run: packaging/repo/publish.sh --again"
  from="app/$(sed -n '1s/.*"version":"\([^"]*\)".*/\1/p' list)"
  sed -nE 's/^\{"name":"([^"]*)","size":[0-9]+,"sha256":"([0-9a-f]*)".*/\2 \1/p' list | each "$from"
else
  echo "There is no list for the apps on Windows and Mac."
fi
echo "ok: $ADDRESS gives what we signed, until $end"
