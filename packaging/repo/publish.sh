#!/usr/bin/env bash
# Put a release in our package repository, for apt, dnf, zypper and pacman. Run it on the computer that has the key.
#
#   packaging/repo/publish.sh <tag of a public release, for example desktop-2027.1.6>
#   packaging/repo/publish.sh --ready         only look if this computer has all that it needs
#   packaging/repo/publish.sh --again         sign again what is there: do this before 180 days are over
#
# It gets the packages from GitHub, makes sure that GitHub built them from main, makes and signs the lists, and
# asks before it sends. The server gets only finished files, never a key. docs/RUNBOOK-packages.md
#
set -euo pipefail
WHAT="${1:?usage: publish.sh <release tag> | --again | --ready}"
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO=n3xu5-art/n3xu5-rs
CHANNEL="${CHANNEL:-stable}"
KEYS="${KEYS:-$HERE/keys/$CHANNEL}"
TREE="${N3XU5_PACKAGES:-$HOME/.n3xu5-packages}/$CHANNEL"
SEND_TO="${SEND_TO:-${VPS:-n3xu5-box}:/opt/packages/site/}"
SITE="$TREE/site"
APT="$SITE/apt/pool/$CHANNEL" RPM="$SITE/rpm/$CHANNEL" ARCH="$SITE/arch/$CHANNEL"
FILES="$SITE/app" # what the apps on Windows, Mac and AppImage get by themselves
KEEP=3        # versions of each app
VALID="${VALID:-$((180 * 24 * 3600))}" # seconds: apt refuses the lists after this
fail() { echo "NOT SENT: $*" >&2; exit 1; }

export GNUPGHOME="$TREE/gnupg" LC_ALL=C.UTF-8
KEY="$(gpg --list-secret-keys --with-colons 2>/dev/null | awk -F: '$1 == "fpr" { print $10; exit }' || true)"
[[ -n "$KEY" ]] || fail "there is no key in $GNUPGHOME"
[[ "$(gpg --show-keys --with-colons "$KEYS/1.asc" 2>/dev/null)" = *":$KEY:"* ]] || fail "$KEYS/1.asc is not the public part of the key in $GNUPGHOME. Get the new main from GitHub."
for tool in apt-ftparchive createrepo_c rpmsign repo-add bsdtar rsync gh curl; do
  command -v "$tool" >/dev/null || fail "this computer has no $tool. Run:
sudo apt install apt-utils createrepo-c rpm pacman-package-manager makepkg libarchive-tools rsync gh curl"
done
if [[ "$WHAT" != --again ]]; then
  gh attestation verify --help 2>/dev/null | grep -- --source-ref >/dev/null || fail "this gh is too old. docs/RUNBOOK-packages.md says how to get a new one."
  gh api "repos/$REPO" --jq .name >/dev/null || fail "gh is not signed in. Run: gh auth login"
fi
[[ "$WHAT" != --ready ]] || { echo "READY: this computer has all that it needs."; exit 0; }
WORK="$(mktemp -d)"
trap 'gpgconf --kill gpg-agent; rm -rf -- "${WORK:?}"' EXIT # the agent forgets the password
mkdir -p "$APT" "$RPM"/{x86_64,aarch64} "$ARCH"/{x86_64,aarch64}

info() { # <package file> → name, processor, version
  case "$1" in
    *.deb) dpkg-deb -W --showformat '${Package} ${Architecture} ${Version}\n' "$1" ;;
    *.rpm) rpm -qp --qf '%{NAME} %{ARCH} %{VERSION}-%{RELEASE}\n' "$1" 2>/dev/null ;;
    *.zst) bsdtar -xOf "$1" .PKGINFO | awk -F' = ' '{ v[$1] = $2 } END { print v["pkgname"], v["arch"], v["pkgver"] }' ;;
  esac
}

# ── The packages ── A version that is there already stays as it is: two different files with one version are a
# fault in the build, and computers that have the first would never get the second.
same() { # <file> <file>
  case "$1" in
    *.rpm) [[ "$(rpm -qp --qf '%{SHA256HEADER}' "$1" 2>/dev/null)" = "$(rpm -qp --qf '%{SHA256HEADER}' "$2" 2>/dev/null)" ]] ;; # ours has a signature now
    *) cmp -s "$1" "$2" ;;
  esac
}
new=()
add() { # <file> <folder> <name>
  if [[ ! -e "$2/$3" ]]; then
    new+=("$1" "$2/$3")
  else
    same "$1" "$2/$3" || fail "$3 is there already, and the new one is different. Give it a new version."
  fi
}
if [[ "$WHAT" != --again ]]; then
  [[ "$(gh api "repos/$REPO/releases/tags/$WHAT" --jq .draft)" = false ]] || fail "$WHAT is not a public release"
  gh release download "$WHAT" -R "$REPO" -D "$WORK/in" -p '*.deb' -p '*.rpm' -p '*.pkg.tar.zst' -p '*.exe' -p '*.dmg' -p '*.AppImage'
  for file in "$WORK"/in/*; do
    gh attestation verify "$file" -R "$REPO" --source-ref refs/heads/main \
      --signer-workflow "$REPO/.github/workflows/desktop.yml" >/dev/null || fail "GitHub did not build $(basename "$file") from main"
  done
  for file in "$WORK"/in/*.{exe,dmg,AppImage}; do
    [[ ! -e "$file" ]] || add "$file" "$FILES/${WHAT#desktop-}" "$(basename "$file")"
  done
  for file in "$WORK"/in/*.{deb,rpm,zst}; do
    [[ -e "$file" ]] || continue
    IFS=' ' read -r name arch version < <(info "$file") || true
    for word in "$name" "$arch" "$version"; do # they become a path
      [[ "$word" =~ ^[A-Za-z0-9][A-Za-z0-9._+~-]*$ ]] || fail "$(basename "$file") has a name that is not a name of a package"
    done
    case "$file" in
      *.deb) add "$file" "$APT" "${name}_${version}_$arch.deb"; continue ;;
      *.rpm) to="$RPM" full="$name-$version.$arch.rpm" ;;
      *.zst) to="$ARCH" full="$name-$version-$arch.pkg.tar.zst" ;;
    esac
    for a in x86_64 aarch64; do # a package for all kinds of processor goes in both folders
      [[ "$arch" != "$a" && "$arch" != any && "$arch" != noarch ]] || add "$file" "$to/$a" "$full"
    done
  done
  # Nothing is copied until each file is good.
  for ((i = 0; i < ${#new[@]}; i += 2)); do mkdir -p "$(dirname "${new[i + 1]}")"; cp "${new[i]}" "${new[i + 1]}"; done
fi

versions() { # <folder> → name, processor, version and file, the newest version first
  find "$1" -maxdepth 1 -type f \( -name '*.deb' -o -name '*.rpm' -o -name '*.zst' \) |
    while read -r file; do echo "$(info "$file") $file"; done | sort -k1,2 -k3,3Vr
}
# Of n3xu5-repo only the newest stays, because an old one can hold a key that we do not trust now.
for folder in "$APT" "$RPM"/* "$ARCH"/*; do
  versions "$folder" | awk -v keep="$KEEP" '++seen[$1, $2] > ($1 == "n3xu5-repo" ? 1 : keep) { print $4 }' |
    while read -r file; do rm -f -- "$file" "$file.sig"; echo "gone: $(basename "$file")"; done
done

# One older version stays for an app that gets it at this moment.
kept="$(ls "$FILES" 2>/dev/null | grep -v '^list' | sort -Vr || true)"
while read -r old; do [[ -z "$old" ]] || rm -r -- "${FILES:?}/$old"; done < <(sed 1,2d <<<"$kept")
fresh="$(head -1 <<<"$kept")"

# ── What a person gets first ── One name for each kind of system.
setup() { # <folder> <ending>
  local file
  file="$(versions "$1" | awk '$1 == "n3xu5-repo" { print $4 }')"
  [[ -n "$file" ]] || fail "there is no n3xu5-repo here. Publish a release that has it."
  cp "$file" "$SITE/n3xu5-repo.$2"
}

# ── The password ── We ask for it here, one time. gpg's own window can hold the keyboard and the mouse, and then a person
# cannot get to a password manager. The agent keeps it for gpg, rpmsign and the end of this script.
try() { gpg --batch --quiet --yes --local-user "$KEY" -o "$WORK/try" --detach-sign "$@" "$HERE/address" 2>/dev/null; }
for ((i = 0; ; i++)); do
  ! try --pinentry-mode error || break
  ((i < 3)) || fail "that is not the password of key 1"
  IFS= read -rsp "The password of key 1: " password || fail "there was no password"
  echo >&2
  try --pinentry-mode loopback --passphrase-fd 3 3< <(printf '%s' "$password") || echo "That is not the password." >&2
done
unset password

# ── Signatures ── dnf and pacman also want one on each package. A package from before a change of key gets a new one.
while read -r file; do
  rpm -qp --qf '%{RSAHEADER:pgpsig} %{DSAHEADER:pgpsig}' "$file" 2>/dev/null | grep -qi "${KEY: -16}" ||
    rpmsign --define "_gpg_name $KEY" --define "_gpg_sign_cmd_extra_args --pinentry-mode error" --resign "$file" >/dev/null
done < <(find "$RPM" -name '*.rpm')
sign() { gpg --quiet --yes --pinentry-mode error --local-user "$KEY" --detach-sign "$@"; } # never a window
while read -r file; do
  gpgv --quiet --keyring <(gpg --export "$KEY") "$file.sig" "$file" 2>/dev/null || sign "$file"
done < <(find "$ARCH" -name '*.zst')
setup "$APT" deb
setup "$RPM/x86_64" rpm
setup "$ARCH/x86_64" pkg.tar.zst
cp "$HERE/index.html" "$SITE/"
cp "$KEYS/1.asc" "$SITE/n3xu5.asc" # zypper wants the key before the first package

# ── The lists, each with a signature ──
cd "$SITE/apt"
for a in amd64 arm64; do
  list="dists/$CHANNEL/main/binary-$a"
  mkdir -p "$list"
  apt-ftparchive --arch "$a" packages "pool/$CHANNEL" >"$list/Packages"
  gzip -9nkf "$list/Packages"
done
o=APT::FTPArchive
apt-ftparchive -o $o::MD5=false -o $o::SHA1=false -o $o::SHA512=false -o $o::Release::Origin=n3xu5 -o $o::Release::Label=n3xu5 \
  -o $o::Release::Suite="$CHANNEL" -o $o::Release::Codename="$CHANNEL" -o $o::Release::Components=main \
  -o $o::Release::Architectures="amd64 arm64" -o $o::Release::ValidTime="$VALID" -o $o::DoByHash=true -o $o::Release::Acquire-By-Hash=yes \
  release "dists/$CHANNEL" >"$WORK/Release"
gpg --quiet --yes --pinentry-mode error --local-user "$KEY" --clearsign -o "dists/$CHANNEL/InRelease" "$WORK/Release"
for a in x86_64 aarch64; do
  createrepo_c --quiet --no-database --general-compress-type=gz "$RPM/$a"
  sign --armor "$RPM/$a/repodata/repomd.xml"
  cd "$ARCH/$a"
  rm -f n3xu5.db* n3xu5.files*
  mapfile -t files < <(versions . | tac | cut -d' ' -f4)
  repo-add --quiet n3xu5.db.tar.gz "${files[@]}" >/dev/null
  sign n3xu5.db.tar.gz
  ln -s n3xu5.db.tar.gz.sig n3xu5.db.sig
done

if [[ -n "$fresh" ]]; then
  "$HERE/list.sh" "$FILES/$fresh" "$KEYS" "$VALID" >"$WORK/list"
  gpg --quiet --yes --pinentry-mode error --local-user "$KEY" --clearsign -o "$FILES/list.asc" "$WORK/list"
fi

# ── Look at all of it, ask, and send ──
[[ "$VALID" -lt 1209600 ]] || ALL=1 ADDRESS="file://$SITE" "$HERE/check.sh" || fail "the check on this computer failed"
cd "$SITE"
echo "In the repository now:"
find . -name '*.deb' -path './apt/*' -printf '  %f\n' | sort -V
du -sh . | cut -f1
read -r -p "Send it to $SEND_TO? [y/N] " ok
[[ "$ok" = y ]] || { echo "not sent"; exit 0; }
rsync -rlt --checksum --chmod=D755,F644 --delay-updates --delete-delay "$SITE/" "$SEND_TO" || fail "rsync stopped. Run the same command again."
"$HERE/check.sh" || { echo "SENT, but the check from outside failed. Look at the line above." >&2; exit 1; }
