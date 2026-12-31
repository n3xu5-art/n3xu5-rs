#!/usr/bin/env bash
# Make the packages that the .deb of the desktop app does not cover. It needs nfpm, dpkg-deb and readelf.
#
#   packaging/repo/build.sh <folder with n3xu5-linux-*.deb>     adds these to the folder:
#
#   n3xu5-linux-<arch>.rpm, n3xu5-linux-<arch>.pkg.tar.zst      the app, from the files in the .deb
#   n3xu5-swarm-linux-<arch>.rpm and .pkg.tar.zst, and          the swarm add-on, if its .deb is there, and one name for
#   n3xu5-with-swarm.deb, .rpm and .pkg.tar.zst                 the app with it
#   n3xu5-repo.deb, n3xu5-repo.rpm, n3xu5-repo.pkg.tar.zst      the address and keys of our repository
#
# The same source always gives the same bytes. Without public keys in keys/<channel>, it makes no n3xu5-repo.
set -euo pipefail
OUT="$(cd "${1:?usage: build.sh <folder>}" && pwd)"
HERE="$(cd "$(dirname "$0")" && pwd)"
CHANNEL="${CHANNEL:-stable}"
KEYS="${KEYS:-$HERE/keys/$CHANNEL}"
ADDRESS="${ADDRESS:-$(cat "$HERE/address")}"
WORK="$(mktemp -d)"
trap 'rm -rf -- "${WORK:?}"' EXIT
shopt -s nullglob

for deb in "$OUT"/n3xu5-linux-*.deb "$OUT"/n3xu5-swarm-linux-*.deb; do
  dir="$WORK/$(basename "$deb" .deb)" name="$(dpkg-deb -f "$deb" Package)"
  mkdir "$dir"
  dpkg-deb -x "$deb" "$dir/tree"
  # A library that the app names and that n3xu5.yaml does not: the app would not start on a small system.
  { readelf -d "$dir/tree/usr/bin/n3xu5" 2>/dev/null || true; } | sed -nE '/lib[cm]\.so\.6/d; s/.*\(NEEDED\).*\[(lib[^]]*)\]/\1/p' |
    while read -r lib; do grep -qF -- "- $lib(" "$HERE/n3xu5.yaml" || { echo "n3xu5.yaml does not name $lib" >&2; exit 1; }; done
  VERSION="$(dpkg-deb -f "$deb" Version)" ARCH="$(dpkg-deb -f "$deb" Architecture)"
  cp "$HERE"/../swarm/after-*.sh "$dir/"
  SOURCE_DATE_EPOCH="$(stat -c %Y "$(find "$dir/tree" -type f -perm /100 | sort | head -1)")"
  export VERSION ARCH SOURCE_DATE_EPOCH
  for kind in rpm:rpm archlinux:pkg.tar.zst; do
    (cd "$dir" && nfpm package -f "$HERE/$name.yaml" -p "${kind%%:*}" -t "${deb%.deb}.${kind#*:}")
  done
done
if [[ "${name:?no packages in $OUT}" = n3xu5-swarm ]]; then
  for kind in deb:deb rpm:rpm archlinux:pkg.tar.zst; do
    nfpm package -f "$HERE/n3xu5-with-swarm.yaml" -p "${kind%%:*}" -t "$OUT/n3xu5-with-swarm.${kind#*:}"
  done
fi

[[ -e "$KEYS/1.asc" ]] || { echo "no keys in $KEYS: no n3xu5-repo"; exit 0; }
mkdir "$WORK/repo"
cd "$WORK/repo"
cp -R "$HERE/client" "$HERE/n3xu5-repo.yaml" .
sed -i "s|@ADDRESS@|$ADDRESS|; s|@CHANNEL@|$CHANNEL|" client/*
mkdir keys
cp "$KEYS/1.asc" "$KEYS/2.asc" keys/
for key in keys/?.asc; do
  gpg --dearmor <"$key" >>keys.gpg
  gpg --show-keys --with-colons "$key" | awk -F: '$1 == "fpr" { print $10 ":4:"; exit }' >>trusted
done
# pacman has one key list for all repositories, so an old key goes only by name: keys/<channel>/revoked, one for each line.
cat "$KEYS/revoked" >revoked 2>/dev/null || true
for kind in deb:deb rpm:rpm archlinux:pkg.tar.zst; do
  nfpm package -f n3xu5-repo.yaml -p "${kind%%:*}" -t "$OUT/n3xu5-repo.${kind#*:}"
done
