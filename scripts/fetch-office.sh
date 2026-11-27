#!/usr/bin/env bash
# Fetch a pinned ArtCraft web build for the office origin (RS-70, docs/design/OFFICE.md).
#
#   scripts/fetch-office.sh <app> <version>   # pin a new version: download, verify, record
#   scripts/fetch-office.sh                   # re-fetch everything static/office/MANIFEST.json pins
#
# Downloads `<app>-web-<version>.zip` and `SHA256SUMS.txt` from the app's GitHub release into a
# fresh temporary directory. Refuses unless the zip's SHA-256 matches the release's list, and,
# when re-fetching, the hash already recorded in the manifest. Unpacks into
# static/office/<app>/<version>/. The unpacked apps are build inputs (gitignored); the manifest
# is the record of what we serve. Nothing from the download is executed.
#
# Most apps are ArtCraft's (`storytold`); `owner` below names the others. Where an app signs its
# releases, `release_keys` pins its public keys and the checksum list must carry a signature by
# one of them (`SHA256SUMS.txt.sig`, ed25519 over the list's bytes), checked with openssl.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=static/office
MANIFEST=$OUT/MANIFEST.json
mkdir -p "$OUT"
[ -f "$MANIFEST" ] || echo '{"apps": {}}' > "$MANIFEST"

# The GitHub owner of an app's repository.
owner() {
  case $1 in
    mailcraft) echo UCSLabs ;;   # D-51; MailCraft isn't in storytold
    *) echo storytold ;;
  esac
}

# Base64 ed25519 release keys an app's SHA256SUMS.txt must be signed by (none: unsigned app).
# MailCraft: RELEASE_KEYS in crates/net/src/update.rs at v0.15.0, the key in use and the spare
# (its docs/releasing.md, "The release signature"). Pinned 2026-11-26.
release_keys() {
  case $1 in
    mailcraft) echo "Mu5RF5oJpFhDGfa5wpgznC39tDC8vbUbyNkiAMdluPQ= XV6WRgW06/mGhZCHhFVKMIEZDmLevQduZPLSj/UW5zI=" ;;
    *) echo "" ;;
  esac
}

# verify_sig <file> <sigfile> <base64 keys...>: succeeds when one key verifies the signature.
verify_sig() {
  local file=$1 sig=$2; shift 2
  local d k
  d=$(mktemp -d)
  base64 -d "$sig" > "$d/sig.bin" 2>/dev/null || { rm -rf "$d"; return 1; }
  for k in "$@"; do
    # An ed25519 SubjectPublicKeyInfo is this fixed 12-byte prefix plus the raw 32-byte key.
    { printf '\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00'; printf '%s' "$k" | base64 -d; } > "$d/pub.der"
    if openssl pkeyutl -verify -pubin -keyform DER -inkey "$d/pub.der" -rawin -in "$file" -sigfile "$d/sig.bin" >/dev/null 2>&1; then
      rm -rf "$d"; return 0
    fi
  done
  rm -rf "$d"; return 1
}

fetch() {
  local app=$1 version=$2 pinned=${3:-}
  [[ $app =~ ^[a-z]+craft$ ]] || { echo "app: lowercase, ending in craft" >&2; exit 2; }
  [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version: x.y.z" >&2; exit 2; }
  local zip="$app-web-$version.zip"
  local org keys
  org=$(owner "$app")
  keys=$(release_keys "$app")
  local base="https://github.com/$org/$app/releases/download/v$version"
  local tmp
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' RETURN
  curl -fsSL --proto '=https' -o "$tmp/$zip" "$base/$zip"
  curl -fsSL --proto '=https' -o "$tmp/SHA256SUMS.txt" "$base/SHA256SUMS.txt"
  if [ -n "$keys" ]; then
    curl -fsSL --proto '=https' -o "$tmp/SHA256SUMS.txt.sig" "$base/SHA256SUMS.txt.sig" ||
      { echo "$app $version: the release has no SHA256SUMS.txt.sig, and $app's releases must be signed" >&2; exit 1; }
    # shellcheck disable=SC2086 # the keys are a space-separated list
    verify_sig "$tmp/SHA256SUMS.txt" "$tmp/SHA256SUMS.txt.sig" $keys ||
      { echo "$app $version: SHA256SUMS.txt isn't signed by a pinned release key" >&2; exit 1; }
  fi
  local want got
  want=$(awk -v f="$zip" '$2 == f || $2 == "*"f {print $1}' "$tmp/SHA256SUMS.txt")
  got=$(sha256sum "$tmp/$zip" | cut -d' ' -f1)
  [ -n "$want" ] || { echo "$zip isn't in the release's SHA256SUMS.txt" >&2; exit 1; }
  [ "$want" = "$got" ] || { echo "$zip: checksum mismatch (release says $want, got $got)" >&2; exit 1; }
  if [ -n "$pinned" ] && [ "$pinned" != "$got" ]; then
    echo "$zip: the release changed since it was pinned (manifest $pinned, now $got)" >&2; exit 1
  fi
  local dest="$OUT/$app/$version"
  rm -rf "$dest"
  mkdir -p "$dest"
  python3 -I - "$tmp/$zip" "$dest" <<'PY'
import sys, zipfile, pathlib
zpath, dest = sys.argv[1], pathlib.Path(sys.argv[2]).resolve()
with zipfile.ZipFile(zpath) as z:
    names = [n for n in z.namelist() if not n.endswith('/')]
    # A release zip may wrap everything in one folder; serve that folder's contents.
    roots = {n.split('/', 1)[0] for n in names}
    strip = len(roots) == 1 and all('/' in n for n in names)
    for n in names:
        rel = n.split('/', 1)[1] if strip else n
        target = (dest / rel).resolve()
        if dest not in target.parents:
            sys.exit(f"refusing a path outside the target: {n}")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(z.read(n))
if not (dest / 'index.html').is_file():
    sys.exit("no index.html at the top of the web build")
PY
  # PhotoCraft 0.20.2 ships its loader in app/ but the loader's snippets only at the top, so the
  # app sits on "Loading" forever (a 404 on app/snippets/...). Put them where the loader looks.
  if [ -d "$dest/app" ] && [ -d "$dest/snippets" ] && [ ! -d "$dest/app/snippets" ]; then
    cp -r "$dest/snippets" "$dest/app/snippets"
  fi
  touch "$dest/.verified-$got"
  python3 -I - "$MANIFEST" "$app" "$version" "$got" "$zip" "$org" <<'PY'
import json, sys
path, app, version, sha, zip_name, org = sys.argv[1:]
m = json.load(open(path))
m.setdefault("apps", {})[app] = {"version": version, "sha256": sha, "source": f"https://github.com/{org}/{app}/releases/tag/v{version}", "zip": zip_name}
json.dump(m, open(path, "w"), indent=2, sort_keys=True)
open(path, "a").write("\n")
PY
  echo "$app $version: verified ($got), unpacked into $dest"
}

if [ $# -eq 2 ]; then
  fetch "$1" "$2"
elif [ $# -eq 0 ]; then
  python3 -I -c 'import json,sys; [print(a, v["version"], v["sha256"]) for a, v in json.load(open(sys.argv[1]))["apps"].items()]' "$MANIFEST" |
    while read -r app version sha; do
      # Already verified at this checksum: nothing to do.
      [ -e "$OUT/$app/$version/.verified-$sha" ] || fetch "$app" "$version" "$sha"
    done
else
  echo "usage: $0 [<app> <version>]" >&2; exit 2
fi
