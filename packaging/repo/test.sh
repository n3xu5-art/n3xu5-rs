#!/usr/bin/env bash
# Our package repository from end to end, with throwaway keys and nothing outside this computer: make the keys, make
# the packages, publish, and use it on clean systems. Then break it in each way that a bad server could.
#
#   packaging/repo/test.sh                     all systems
#   packaging/repo/test.sh debian:13-slim      only this one
#   REAL_DEPS=1 packaging/repo/test.sh …       also get the libraries that the app needs from the system itself
#
# Needs Docker, nfpm, and what publish.sh needs. APP=<a real .deb of the app> uses that and not a small stand-in, and
# SWARM=<a real .deb of the add-on> does the same for the add-on.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SYSTEMS=("$@")
[[ $# -gt 0 ]] || SYSTEMS=(debian:12-slim debian:13-slim ubuntu:22.04 ubuntu:24.04 kalilinux/kali-rolling
  fedora:43 almalinux:10 opensuse/leap:16.0 archlinux:base)
T="$(mktemp -d)"
finish() {
  docker ps -aq --filter "label=n3xu5-test=$$" | xargs -r docker rm -f >/dev/null 2>&1 || true
  docker network ls -q --filter "name=n3xu5-test-$$-" | xargs -r docker network rm >/dev/null 2>&1 || true
  chmod -R u+w "$T"; rm -rf -- "${T:?}"
}
trap finish EXIT
die() { echo "FAIL: $*" >&2; exit 1; }
refuses() { # <words that it must say> <command…>
  local words="$1" out; shift
  if out="$("$@" 2>&1)"; then die "this must stop: $*"; fi
  grep -q "$words" <<<"$out" || die "it stopped, but not for \"$words\": $out"
}

export N3XU5_PACKAGES="$T/signer" KEYS="$T/keys" ADDRESS=http://packages.test:8080
mkdir -p "$T"/{bin,stick,releases,site,states,github}

# The .deb of the first public release. The first people installed it by hand, and our repository must update it.
touch "$T/first.deb"
if [[ -n "${REAL_DEPS:-}" ]]; then
  curl -fsSL -o "$T/first.deb" https://github.com/n3xu5-art/n3xu5-rs/releases/download/desktop-2026.12.30/n3xu5-linux-x86_64.deb
  sha256sum --quiet -c <<<"a95cbb88b47b6091a28a61050212269fddc6d35a7a2a000c9cf512cedf3a0094  $T/first.deb"
fi

# ── A pretend GitHub: a release is a folder, and the proof says yes to files that "GitHub built". ──
cat >"$T/bin/gh" <<'S'
#!/usr/bin/env bash
case "$1 $2" in
  "api repos/n3xu5-art/n3xu5-rs") [[ -z "${GH_OUT:-}" ]] ;;
  "api "*) [[ -e "$T/releases/${2##*/}" ]] && { [[ -e "$T/releases/${2##*/}/DRAFT" ]] && echo true || echo false; } ;;
  "release download") mkdir -p "$7"; cp "$T/releases/$3"/n3xu5* "$7/" ;;
  "attestation verify") [[ "$3" != --help ]] || { echo "${GH_HELP:---source-ref}"; exit; }; [[ "$*" == *"--source-ref refs/heads/main"*"/desktop.yml"* ]] && ! cmp -s "$3" "$T/forged" ;;
esac
S
chmod +x "$T/bin/gh"
export T PATH="$T/bin:$PATH" SEND_TO="$T/site/"

release() { # <tag> <version of the app>
  mkdir "$T/releases/$1"
  for arch in amd64:x86_64 arm64:aarch64; do
    local tree="$T/tree"
    rm -rf "$tree"; mkdir -p "$tree/DEBIAN" "$tree/usr/bin"
    [[ -z "${APP:-}" || "$arch" != amd64* ]] || dpkg-deb -x "$APP" "$tree"
    [[ -e "$tree/usr/bin/n3xu5" ]] || printf '#!/bin/sh\necho "n3xu5 %s"\n' "$2" >"$tree/usr/bin/n3xu5"
    chmod 755 "$tree/usr/bin/n3xu5"
    printf 'Package: n3xu5\nVersion: %s\nArchitecture: %s\nMaintainer: n3xu5\nDepends: libc6\nDescription: test\n' "$2" "${arch%:*}" >"$tree/DEBIAN/control"
    dpkg-deb -Zgzip --root-owner-group --build "$tree" "$T/releases/$1/n3xu5-linux-${arch#*:}.deb" >/dev/null
    tree="$T/addon"; rm -rf "$tree"; mkdir -p "$tree/DEBIAN" "$tree/usr/lib/n3xu5/addons/swarm"
    [[ -z "${SWARM:-}" || "$arch" != amd64* ]] || dpkg-deb -x "$SWARM" "$tree"
    [[ -e "$tree/usr/lib/n3xu5/addons/swarm/n3xu5-swarm" ]] || printf '#!/bin/sh\necho "n3xu5-swarm %s"\n' "$2" >"$tree/usr/lib/n3xu5/addons/swarm/n3xu5-swarm"
    chmod 755 "$tree/usr/lib/n3xu5/addons/swarm/n3xu5-swarm"
    install -m755 "$HERE/../swarm/after-install.sh" "$tree/DEBIAN/postinst"
    install -m755 "$HERE/../swarm/after-remove.sh" "$tree/DEBIAN/postrm"
    printf 'Package: n3xu5-swarm\nVersion: %s\nArchitecture: %s\nMaintainer: n3xu5\nDepends: n3xu5\nDescription: test\n' "$2" "${arch%:*}" >"$tree/DEBIAN/control"
    dpkg-deb -Zgzip --root-owner-group --build "$tree" "$T/releases/$1/n3xu5-swarm-linux-${arch#*:}.deb" >/dev/null
    printf 'the image of %s' "$2" >"$T/releases/$1/n3xu5-linux-${arch#*:}.AppImage"
  done
  printf 'the installer of %s' "$2" >"$T/releases/$1/n3xu5-windows-setup.exe"
  head -c 1500000 /dev/zero >"$T/releases/$1/n3xu5-macos.dmg"
  "$HERE/build.sh" "$T/releases/$1" >/dev/null
}
state() { rm -rf "${T:?}/states/$1"; cp -a "$T/site" "$T/states/$1"; } # keep what the server has now
# As a password manager makes them: with spaces, quotes and letters of all kinds.
ONE=' 1 "a\$b'"'"' ü% ' TWO='2-other' THREE='3' PASS="$ONE"
lines() { printf '%s\n' "$@"; }
publish() { lines "$PASS" "${2:-y}" | "$HERE/publish.sh" "$1"; }

# ── The server, as in deploy/packages: one for each system, because each goes through the states at its own speed. ──
IMAGE="$(sed -n 's/^    image: //p' "$HERE/../../deploy/packages/compose.yml")"
serve() { # <name> <folder>
  docker network create --internal "$1" >/dev/null
  docker run -d --name "$1" --network "$1" --network-alias packages.test --network-alias moved.test \
    --user 10003:10003 --cap-drop ALL --security-opt no-new-privileges --read-only \
    --tmpfs /config:uid=10003 --tmpfs /data:uid=10003 --label n3xu5-test="$$" \
    -v "$HERE/../../deploy/packages/Caddyfile:/etc/caddy/Caddyfile:ro" -v "$2:/site:ro" "$IMAGE" >/dev/null
}
show() { rsync -a --delete "$T/states/$1/" "$2/"; }

echo "── keys"
keys() { "$HERE/keys.sh" "$@"; }
nothing() { [[ -z "$(find "$T/stick" "$T/run" -mindepth 1)" && ! -e "$N3XU5_PACKAGES/stable/gnupg" && ! -e "$T/keys/1.asc" ]] || die "it left something: $1"; }
export XDG_RUNTIME_DIR="$T/run"; mkdir -m 700 "$T/run"
# It stops at a password, then when a part is in its place and the next one cannot go: nothing stays.
refuses "there was no password" keys "$T/stick" < <(lines "$ONE" "$ONE" "$TWO"); nothing "no password"
mkfifo "$T/fifo"; "$HERE/keys.sh" "$T/stick" <"$T/fifo" 2>/dev/null & pid=$!
exec 9>"$T/fifo"; lines "$ONE" >&9; sleep 1; [[ -n "$(ls -A "$T/run")" ]] || die "it did not wait for a password"
kill "$pid"; wait "$pid" || true; exec 9>&-; nothing "a person stops it"
touch "$T/file"
KEYS="$T/file/keys" refuses "all is as it was before" keys "$T/stick" < <(lines "$ONE" "$ONE" "$TWO" "$TWO"); nothing "no place for the public parts"
# A run that lost its power leaves a key that nobody trusts. The next run puts it to one side and goes on.
# Here gpg made key 1 and its public part, and stopped at the spare.
mkdir -p "$N3XU5_PACKAGES/stable/gnupg" "$T/keys"; touch "$T/stick/n3xu5-packages-stable-key-2.asc" "$T/keys/1.asc"
# No password, a Ctrl+V that the terminal did not paste, two that differ, and the same one for both keys: it asks again each time.
lines "" $'\x16' "$ONE" wrong "$ONE" "$ONE" "$ONE" "$ONE" "$TWO" "$TWO" | keys "$T/stick" >"$T/out" 2>&1 || die "keys.sh: $(cat "$T/out")"
[[ "$(find "$N3XU5_PACKAGES" "$T/stick" -name '*-unfinished-*' | wc -l)" = 2 ]] || die "it did not keep the unfinished keys"
[[ -z "$(ls -A "$T/run")" ]] || die "a key stays in memory"
grep -qF -e "$ONE" -e "$TWO" "$T/out" && die "it shows a password"
opens() { # <gpg home> <password>
  gpgconf --homedir "$1" --kill all
  gpg --homedir "$1" --batch --quiet --yes --pinentry-mode loopback --passphrase-fd 3 -o "$T/try" --detach-sign "$T/out" 3< <(printf '%s' "$2") 2>/dev/null
}
cheap() { # <gpg home> <password>: a real password costs half a second for each signature, and the test makes hundreds
  local gpg=(gpg --batch --quiet --yes --pinentry-mode loopback --passphrase-fd 3)
  "${gpg[@]}" --homedir "$1" -o "$T/key" --export-secret-keys 3< <(printf '%s' "$2")
  gpgconf --homedir "$1" --kill all; rm -r "$1"; mkdir -m 700 "$1"
  echo "s2k-count 65536" >"$1/gpg-agent.conf"
  "${gpg[@]}" --homedir "$1" --import "$T/key" 3< <(printf '%s' "$2")
  opens "$1" "$2"; gpgconf --homedir "$1" --kill all; rm "$T/key"
}
opens "$N3XU5_PACKAGES/stable/gnupg" "$ONE" || die "key 1 does not open"
! opens "$N3XU5_PACKAGES/stable/gnupg" "" || die "key 1 opens without its password"
gpgconf --homedir "$N3XU5_PACKAGES/stable/gnupg" --kill all
rm -- "$T"/stick/*-unfinished-*
refuses "there are keys already" keys "$T/stick"
mv "$T/keys" "$T/keys-on-a-branch"
refuses "there are two good keys" keys "$T/stick"
mv "$T/keys-on-a-branch" "$T/keys"
[[ "$(cat "$T/keys/"?.asc | grep -c 'BEGIN PGP PUBLIC')" = 2 ]] || die "two public keys"
grep -rq "PRIVATE KEY" "$T/keys" && die "a secret key is in the public folder"
[[ "$(gpg --homedir "$N3XU5_PACKAGES/stable/gnupg" -K --with-colons 2>/dev/null | grep -c ^sec)" = 1 ]] || die "the spare key stayed on this computer"

echo "── publish"
"$HERE/publish.sh" --ready | grep -q ^READY || die "this computer is not ready"
GH_OUT=1 refuses "gh auth login" "$HERE/publish.sh" --ready
GH_HELP=old refuses "gh is too old" "$HERE/publish.sh" --ready
mkdir "$T/few" "$T/other-keys"; ln -s /usr/bin/* "$T/few/"; rm "$T/few/createrepo_c"; cp "$T/bin/gh" "$T/few/gh"
PATH="$T/few" refuses "has no createrepo_c" "$HERE/publish.sh" --ready
cp "$T/keys/2.asc" "$T/other-keys/1.asc"
KEYS="$T/other-keys" refuses "is not the public part" "$HERE/publish.sh" --ready
release first 2027.1.6
release second 2027.1.13
publish first n >"$T/out" 2>&1
grep -qF "$ONE" "$T/out" && die "it shows a password"
refuses "not the password of key 1" "$HERE/publish.sh" --again < <(lines a b c)
cheap "$N3XU5_PACKAGES/stable/gnupg" "$ONE"
[[ -z "$(ls "$T/site")" ]] || die "it sent without a yes"

# This computer looks at the server by its number, because "packages.test" is a name inside the test only.
chmod 755 "$T"
serve "n3xu5-test-$$-host" "$T/site"
number="$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "n3xu5-test-$$-host")"
export CURL_HOME="$T"
printf 'noproxy = "*.test"\nresolve = "packages.test:8080:%s"\n' "$number" >"$T/.curlrc"
publish first >"$T/out" || die "publish: $(cat "$T/out")"
grep -q "^ok: " "$T/out" || die "no check after it sent"
state first
[[ "$(sed -n 's/^{"name":"\([^"]*\)".*/\1/p' "$T/site/app/list.asc" | xargs)" = "n3xu5-linux-aarch64.AppImage n3xu5-linux-x86_64.AppImage n3xu5-macos.dmg n3xu5-windows-setup.exe" ]] || die "the list of the apps"
[[ "$(rpm -qp --qf '%{BUILDHOST}' "$T/releases/first/n3xu5-repo.rpm" 2>/dev/null)" = n3xu5 ]] || die "the name of this computer is in a package"

# Somebody has a copy of key 1 from now on. While it is good, all systems believe it: that is why it can go.
cp -a "$T/keys" "$T/old-keys"
mkdir -p "$T/thief/stable"; cp -a "$N3XU5_PACKAGES/stable/gnupg" "$T/thief/stable/"
thief() { # <release> <state>
  (export N3XU5_PACKAGES="$T/thief" KEYS="$T/old-keys" SEND_TO="$T/states/$2/" PASS="$ONE"; publish "$1" >/dev/null 2>&1 || true)
  [[ -n "$(find "$T/states/$2" -name "n3xu5_$3_amd64.deb")" ]] || die "no $2 to try"
}
release early 2027.1.7
thief early stolen-key-good 2027.1.7
sleep 1 # the date of a list has seconds, and apt keeps the newer list

publish second >/dev/null; state second
publish first >/dev/null # a second time: nothing changes
[[ "$(cd "$T/states/second" && find . -name '*2027*' | sort)" = "$(cd "$T/site" && find . -name '*2027*' | sort)" ]] || die "the same release again changed something"

echo "── what publish.sh and check.sh refuse"
mkdir "$T/releases/draft"; touch "$T/releases/draft/DRAFT"
refuses "not a public release" "$HERE/publish.sh" draft
refuses "not a public release" "$HERE/publish.sh" nothing
release forged 2027.1.14; cp "$T/releases/forged/n3xu5-linux-x86_64.deb" "$T/forged"
refuses "did not build n3xu5-linux-x86_64.deb" "$HERE/publish.sh" forged
[[ -z "$(find "$N3XU5_PACKAGES" -name '*2027.1.14*')" ]] || die "it kept a forged package"
release same 2027.1.13 # the version is there, with other content
echo changed >"$T/tree/usr/bin/n3xu5"
dpkg-deb -Zgzip --root-owner-group --build "$T/tree" "$T/releases/same/n3xu5-linux-aarch64.deb" >/dev/null
refuses "Give it a new version" "$HERE/publish.sh" same
mkdir "$T/releases/path"
printf 'name: ../../../../../../../../../../../..%s/ESCAPED\nversion: "1"\narch: all\ndescription: x\n' "$T" >"$T/path.yaml"
nfpm package -f "$T/path.yaml" -p rpm -t "$T/releases/path/n3xu5-path.rpm" >/dev/null
refuses "not a name of a package" "$HERE/publish.sh" path
[[ -z "$(find "$T" -name 'ESCAPED*')" ]] || die "a package chose its own path"
mkdir -p "$T/empty/stable"; cp -a "$N3XU5_PACKAGES/stable/gnupg" "$T/empty/stable/"
N3XU5_PACKAGES="$T/empty" refuses "there is no n3xu5-repo here" "$HERE/publish.sh" --again <<<"$PASS"
file="$(find "$N3XU5_PACKAGES" -name 'n3xu5_2027.1.13_amd64.deb')"
echo x >>"$file"
refuses "is not the one in the signed list\|is there already" "$HERE/publish.sh" second <<<"$PASS"
truncate -s -2 "$file"

echo "── the states of the server"
again() { publish --again; }
show second "$T/site" # after the refusals, the server has what it had
if VALID=1 again >"$T/out" 2>&1; then die "check.sh takes lists that are too old"; fi
grep -q "BAD: apt stops on" "$T/out" || die "$(cat "$T/out")"
sleep 2; state expired
touch -r "$T/site/n3xu5-repo.deb" "$T/time"
printf x | dd of="$T/site/n3xu5-repo.deb" bs=1 seek=300 conv=notrunc status=none; touch -r "$T/time" "$T/site/n3xu5-repo.deb"
again >/dev/null; state second # and it also repairs a file that has the correct size and time

# Somebody who has the server, but not our keys: a new version of the app, and lists that name it.
tree() { find "$1" "${@:2}"; }
( export N3XU5_PACKAGES="$T/attacker" KEYS="$T/attacker-keys" SEND_TO="$T/evil/"
  mkdir "$T/attacker-stick" "$T/evil"
  lines "$ONE" "$ONE" "$TWO" "$TWO" | keys "$T/attacker-stick" >/dev/null 2>&1
  cheap "$N3XU5_PACKAGES/stable/gnupg" "$ONE"
  release evil 9999.1.1
  publish evil >/dev/null 2>&1 || true )
mv "$T/evil" "$T/states/intruder"
cp -a "$T/states/intruder" "$T/states/unsigned"
( cd "$T/states/unsigned"
  gpg --homedir "$T/attacker/stable/gnupg" --quiet --output apt/dists/stable/Release --decrypt apt/dists/stable/InRelease 2>/dev/null
  tree . \( -name '*.sig' -o -name '*.asc' -o -name InRelease \) -delete )
cp -a "$T/states/intruder" "$T/states/old-signature"
( cd "$T/states/second"
  { sed '/^-----BEGIN PGP SIGNATURE/,$d' "$T/states/intruder/apt/dists/stable/InRelease"; sed -n '/^-----BEGIN PGP SIGNATURE/,$p' apt/dists/stable/InRelease; } >"$T/InRelease"
  tree . \( -name repomd.xml.asc -o -name '*.db*.sig' \) -print0 | rsync -a --from0 --files-from=- . "$T/states/old-signature/" )
mv "$T/InRelease" "$T/states/old-signature/apt/dists/stable/InRelease"
# The lists are ours, and the packages are not.
cp -a "$T/states/second" "$T/states/changed-package"
tree "$T/states/changed-package" -name '*2027.1.13*' ! -name '*.sig' -exec sh -c 'printf x | dd of="$1" bs=1 seek=300 conv=notrunc status=none' _ {} \;
cp -a "$T/states/second" "$T/states/changed-setup"
cp -a "$T/states/second" "$T/states/changed-app"
echo x >>"$T/states/changed-app/app/second/n3xu5-windows-setup.exe"
cp -a "$T/states/second" "$T/states/changed-app-list"
sed -i 's/"sha256":"./"sha256":"_/' "$T/states/changed-app-list/app/list.asc"
for file in "$T"/states/changed-setup/n3xu5-repo.*; do echo x >>"$file"; done
cp -a "$T/states/second" "$T/states/other-setup"
cp "$T/site/apt/pool/stable/n3xu5_2027.1.13_amd64.deb" "$T/states/other-setup/n3xu5-repo.deb" # signed, but not this one
cp -a "$T/states/second" "$T/states/changed-list"
tree "$T/states/changed-list" -path '*by-hash*' -type f -exec sh -c 'echo x >>"$1"' _ {} \;
for bad in intruder unsigned old-signature changed-setup other-setup changed-list changed-app-list; do
  show "$bad" "$T/site"
  refuses "^BAD: " "$HERE/check.sh"
done
show changed-package "$T/site"
ALL=1 refuses "^BAD: .*2027.1.13" "$HERE/check.sh"
show changed-app "$T/site"
ALL=1 refuses "^BAD: app/second/n3xu5-windows-setup.exe" "$HERE/check.sh"

# One empty package that has the names of all the libraries.
{ printf 'name: test-system\nversion: "1"\nvendor: the system\narch: all\ndescription: x\nprovides:\n'
  sed -n '/^  rpm:/,/recommends/s/^      - //p' "$HERE/n3xu5.yaml" | sed 's/^/  - /'; } >"$T/system-rpm.yaml"
nfpm package -f "$T/system-rpm.yaml" -p rpm -t "$T/system.rpm" >/dev/null
{ printf 'name: test-system\nversion: "1"\narch: all\ndescription: x\nprovides: '
  sed -n '/^  archlinux:/,$s/^    depends: //p' "$HERE/n3xu5.yaml"; } >"$T/system.yaml"
nfpm package -f "$T/system.yaml" -p archlinux -t "$T/system.pkg.tar.zst" >/dev/null

# Our own key signs a part of the system: a mistake, or a stolen key with a careless owner.
( cp -a "$N3XU5_PACKAGES" "$T/careless"
  export N3XU5_PACKAGES="$T/careless" SEND_TO="$T/states/foreign/"
  mkdir "$T/releases/foreign" "$T/tree2"; mkdir "$T/tree2/DEBIAN"
  printf 'Package: base-files\nVersion: 9999\nArchitecture: all\nMaintainer: x\nDescription: x\n' >"$T/tree2/DEBIAN/control"
  dpkg-deb -Zgzip --build "$T/tree2" "$T/releases/foreign/n3xu5-foreign.deb" >/dev/null
  nfpm package -f <(sed 's/^version: .*/version: "9999"/; s/^vendor: .*/vendor: n3xu5/' "$T/system-rpm.yaml") -p rpm -t "$T/releases/foreign/n3xu5-foreign.rpm" >/dev/null
  # Two apps in one folder, and one name is the start of the other: each keeps its own versions.
  for v in 1 2 3; do
    mkdir "$T/releases/3d-$v"
    printf 'name: n3xu5-3d\nversion: "2027.1.%s"\narch: amd64\ndescription: x\n' "$v" >"$T/3d.yaml"
    nfpm package -f "$T/3d.yaml" -p rpm -t "$T/releases/3d-$v/n3xu5-3d.rpm" >/dev/null
    publish "3d-$v" n >/dev/null 2>&1
  done
  [[ "$(find "$T/careless" -name 'n3xu5-*2027*.x86_64.rpm' | wc -l)" = 7 ]] || die "one app removes the versions of the other"
  publish foreign >/dev/null 2>&1 || true
  [[ "$(find "$T/states/foreign" -name 'base-files_9999_all.deb' -o -name 'test-system-9999*' | wc -l)" = 3 ]] || die "no foreign package to try" )

# Key 1 is lost. The stick has the spare, and nobody has to do anything. The steps are those of the runbook.
release third 2027.1.20
all() { (cd "$T" && find stick keys signer/stable/gnupg* -type f ! -name '*.lock' ! -name random_seed ! -name '*trustdb*' -exec sha256sum {} + | sort -k2); }
all >"$T/before"
refuses "not the password of key 2" keys "$T/stick" --replace <<<"$ONE"
mkdir "$T/keys/revoked" # the last step cannot finish
refuses "all is as it was before\|Is a directory" keys "$T/stick" --replace < <(lines "$TWO" "$THREE" "$THREE")
rmdir "$T/keys/revoked"
all | diff "$T/before" - || die "a --replace that stopped changed something"
# A person stops it two times while the files go to their places.
printf '#!/bin/sh\ntouch "$T/placing"\nsleep 1\n' >"$T/bin/sync"; chmod +x "$T/bin/sync"
"$HERE/keys.sh" "$T/stick" --replace < <(lines "$TWO" "$THREE" "$THREE") >/dev/null 2>&1 & pid=$!
until [[ -e "$T/placing" ]]; do sleep 0.1; done
kill "$pid"; kill "$pid"; wait "$pid" && die "it did not stop"
rm "$T/bin/sync"
all | diff "$T/before" - || die "a --replace that a person stopped changed something"
lines "$TWO" "$THREE" "$THREE" | keys "$T/stick" --replace >/dev/null 2>&1 || die "keys.sh --replace"
PASS="$TWO"
cheap "$N3XU5_PACKAGES/stable/gnupg" "$PASS"
grep -rq "PRIVATE KEY" "$T/keys" && die "a secret key is in the public folder"
refuses "newer key on the stick\|not on this stick" env KEYS="$T/old-keys" "$HERE/keys.sh" "$T/stick" --replace
publish third >/dev/null; state spare
release forgot 2027.1.21
refuses "n3xu5-repo.*Give it a new version" "$HERE/publish.sh" forgot

# The new pair comes with a new version of the package n3xu5-repo. Later, a new address does the same.
bump() { sed -i "s/^version: .*/version: $1/" "$NEW/n3xu5-repo.yaml"; }
NEW="$T/new/packaging/repo"; mkdir -p "$T/new/packaging"; cp -R "$HERE" "$NEW"; cp -R "$HERE/../swarm" "$T/new/packaging/"
bump 1000
( HERE="$NEW"; release fourth 2027.1.27; publish fourth >/dev/null; state new-keys )
[[ "$(find "$T/site" -name 'n3xu5-repo?*_all.deb' | wc -l)" = 1 ]] || die "an old n3xu5-repo stays, with the old key"
(export KEYS="$T/old-keys"; release stolen 9999.1.1)
thief stolen stolen-key 9999.1.1
printf 'noproxy = "*.test"\nresolve = "packages.test:8080:%s"\nresolve = "moved.test:8080:%s"\n' "$number" "$number" >"$T/.curlrc"
bump 1001
( HERE="$NEW"; export ADDRESS=http://moved.test:8080; release fifth 2027.2.3; publish fifth >/dev/null; state moved )
[[ "$(find "$T/site/apt" -name 'n3xu5_*_amd64.deb' | wc -l)" = 3 ]] || die "it keeps three versions"

# ── Each system ──
try() { # <system>
  local system="$1" name site box out by_hand
  name="n3xu5-test-$$-$(tr -c 'a-z0-9\n' - <<<"$system")"
  site="$T/sites/$name"; mkdir -p "$site"
  box="$name-client"
  serve "$name" "$site"
  docker run -d --name "$box" --network "$name" --label n3xu5-test="$$" -v "$HERE/test-client.sh:/test/client:ro" -v "$site:/test/site:ro" \
    -v "$T/first.deb:/test/first.deb:ro" -v "$T/system.rpm:/test/system.rpm:ro" -v "$T/system.pkg.tar.zst:/test/system.pkg.tar.zst:ro" "$system" sleep 900 >/dev/null
  # With REAL_DEPS the system also needs its own repositories.
  [[ -z "${REAL_DEPS:-}" ]] || docker network connect bridge "$box"
  person() { docker exec "$box" /test/client "$ADDRESS" "$@" 2>&1; }
  must() { out="$(person "$@")" || die "$system, $*: $out"; }
  version() { docker exec "$box" /test/client "$ADDRESS" version "$1" 2>/dev/null || true; }
  has() { [[ "$(version "$2")" = "$1" ]] || die "$system has $2 $(version "$2") and not $1, after $3: $out"; }

  [[ -n "${REAL_DEPS:-}" ]] && must real || must alone
  by_hand=""
  [[ -z "${REAL_DEPS:-}" || ! "$system" =~ debian|ubuntu|kali ]] || by_hand=1
  if [[ -n "$by_hand" ]]; then must by-hand; has 2026.12.30 n3xu5 "the installation by hand"; fi
  show first "$site"; must add; must install
  has 2027.1.6 n3xu5 "the installation"
  [[ -z "$by_hand" || "$(docker exec "$box" cat /root/.config/n3xu5/test)" = mine ]] || die "$system: the update changed a person's settings"
  docker exec "$box" n3xu5 --version >/dev/null || die "$system: the app does not run"
  # The swarm add-on. The app does not bring it. An update keeps what the node of a user has, and a removal takes all of it.
  data() { docker exec "$box" sh -c 'ls -d /var/lib/n3xu5-swarm* /usr/lib/n3xu5 2>/dev/null; cat /var/lib/n3xu5-swarm/1234/settings.json 2>/dev/null' | xargs; }
  local all="/usr/lib/n3xu5 /var/lib/n3xu5-swarm mine"
  [[ -z "$(data)$(version n3xu5-swarm)" ]] || die "$system: the app has something of swarm: $(data)"
  must swarm; has 2027.1.6 n3xu5-swarm "the add-on"
  [[ "$(docker exec "$box" /usr/lib/n3xu5/addons/swarm/n3xu5-swarm --version)" = n3xu5-swarm* ]] || die "$system: the node does not run"
  docker exec -u 1234 "$box" sh -c 'umask 077; mkdir /var/lib/n3xu5-swarm/1234; echo mine >/var/lib/n3xu5-swarm/1234/settings.json' || die "$system: a user has no place"
  ! docker exec -u 1235 "$box" sh -c 'cat /var/lib/n3xu5-swarm/1234/settings.json || mv /var/lib/n3xu5-swarm/1234 /var/lib/n3xu5-swarm/x' 2>/dev/null || die "$system: another user has it"
  show stolen-key-good "$site"; must upgrade; has 2027.1.7 n3xu5-swarm "an update"
  [[ "$(data)" = "$all" ]] || die "$system: the update did not keep the data: $(data)"
  must no-swarm; has "" n3xu5-swarm "it is removed"; has 2027.1.7 n3xu5 "swarm is removed"
  [[ -z "$(data)" ]] || die "$system: swarm is removed, and there is still $(data)"
  must nothing; must with-swarm; has 2027.1.7 n3xu5 "n3xu5-with-swarm"; has 2027.1.7 n3xu5-swarm "n3xu5-with-swarm"
  must no-swarm; has "" n3xu5-swarm "it is removed again"; has "" n3xu5-with-swarm "it is removed again"
  must upgrade; has 2027.1.7 n3xu5 "a key that is still good"
  for bad in intruder unsigned old-signature expired changed-package; do
    [[ "$bad" != expired || "$system" =~ debian|ubuntu|kali ]] || continue # only apt has an end date
    show "$bad" "$site"; out="$(person upgrade)" && [[ "$bad" = changed-package ]] && die "$system takes a changed package with no word: $out"
    has 2027.1.7 n3xu5 "$bad"
  done
  show second "$site"; must upgrade; has 2027.1.13 n3xu5 "a normal update"
  show first "$site"; out="$(person upgrade)" || true; has 2027.1.13 n3xu5 "an old copy of the lists"
  if [[ "$system" != archlinux* ]]; then
    show foreign "$site"; out="$(person upgrade)" || true
    for part in base-files test-system; do [[ "$(version $part)" != 9999* ]] || die "$system takes a part of the system from us"; done
  fi
  show spare "$site"; must upgrade; has 2027.1.20 n3xu5 "the spare key"
  show new-keys "$site"; must upgrade; has 2027.1.27 n3xu5 "the new keys"; has 1000 n3xu5-repo "the new keys"
  must forget "$(tail -c 9 "$T/keys/revoked")"
  show stolen-key "$site"; out="$(person upgrade)" || true; has 2027.1.27 n3xu5 "a stolen key that we removed"
  show moved "$site"; must upgrade; has 1001 n3xu5-repo "the new address"; must upgrade; has 2027.2.3 n3xu5 "the new address"
  docker exec "$box" grep -rqs "^[A-Za-z ]*[:=].*moved.test" /etc/apt /etc/yum.repos.d /etc/pacman.d /etc/zypp/repos.d || die "$system: the old address"
  must remove
  [[ -z "$(docker exec "$box" sh -c 'ls -d /etc/*/*/n3xu5* /etc/pacman.d/n3xu5* 2>/dev/null')" ]] || die "$system: something stays after it is removed"
  echo "ok: $system"
}
echo "── clean systems"
mkdir "$T/sites"
pids=()
for system in "${SYSTEMS[@]}"; do try "$system" & pids+=($!); done
bad=0
for pid in "${pids[@]}"; do wait "$pid" || bad=1; done
[[ "$bad" = 0 ]] || die "see above"
echo "all passed"
