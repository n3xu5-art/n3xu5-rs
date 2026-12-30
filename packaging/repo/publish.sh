#!/usr/bin/env bash
# Put a release in our package repository, for apt, dnf, zypper and pacman. Run it on the computer that has the key.
#
#   packaging/repo/publish.sh <tag of a public release, for example desktop-2027.1.6>
#   packaging/repo/publish.sh --again         sign again what is there: do this before 180 days are over
#
# It gets the packages from GitHub, makes sure that GitHub built them from main, makes and signs the lists, and
# asks before it sends. The server gets only finished files, never a key. docs/RUNBOOK-packages.md
#
# Debian needs: apt-utils createrepo-c rpm pacman-package-manager makepkg libarchive-tools rsync gh
set -euo pipefail
WHAT="${1:?usage: publish.sh <release tag> | --again}"
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO=n3xu5-art/n3xu5-rs
CHANNEL="${CHANNEL:-stable}"
TREE="${N3XU5_PACKAGES:-$HOME/.n3xu5-packages}/$CHANNEL"
SEND_TO="${SEND_TO:-${VPS:-n3xu5-box}:/opt/packages/site/}"
SITE="$TREE/site"
APT="$SITE/apt/pool/$CHANNEL" RPM="$SITE/rpm/$CHANNEL" ARCH="$SITE/arch/$CHANNEL"
KEEP=3        # versions of each package
VALID="${VALID:-$((180 * 24 * 3600))}" # seconds: apt refuses the lists after this
fail() { echo "NOT SENT: $*" >&2; exit 1; }

export GNUPGHOME="${KEYRING:-$TREE/gnupg}" LC_ALL=C.UTF-8
KEY="$(gpg --list-secret-keys --with-colons 2>/dev/null | awk -F: '$1 == "fpr" { print $10; exit }')"
[[ -n "$KEY" ]] || fail "there is no key in $GNUPGHOME"
[[ ! -t 0 ]] || { GPG_TTY="$(tty)"; export GPG_TTY; } # so that rpmsign can ask for the password
WORK="$(mktemp -d)"
trap 'rm -rf -- "${WORK:?}"' EXIT
mkdir -p "$APT" "$RPM"/{x86_64,aarch64} "$ARCH"/{x86_64,aarch64}

# ── The packages ── A version that is there already stays as it is: two different files with one version are a
# fault in the build, and computers that have the first would never get the second.
same() { # <file> <file>
  case "$1" in
    *.rpm) [[ "$(rpm -qp --qf '%{SHA256HEADER}' "$1" 2>/dev/null)" = "$(rpm -qp --qf '%{SHA256HEADER}' "$2" 2>/dev/null)" ]] ;; # ours has a signature now
    *) cmp -s "$1" "$2" ;;
  esac
}
add() { # <file> <folder> <name>
  if [[ -e "$2/$3" ]]; then
    same "$1" "$2/$3" || fail "$3 is there already, and the new one is different. Give it a new version."
    return
  fi
  cp "$1" "$2/$3"
  echo "new: $3"
}
each_arch() { # <file> <folder> <name> <processor>: a package for all kinds of processor goes in both folders
  for a in x86_64 aarch64; do
    [[ "$4" != "$a" && "$4" != any && "$4" != noarch ]] || add "$1" "$2/$a" "$3"
  done
}
if [[ "$WHAT" != --again ]]; then
  gh attestation verify --help 2>/dev/null | grep -q -- --source-ref || fail "this gh is too old: get the one from https://cli.github.com"
  [[ "$(gh api "repos/$REPO/releases/tags/$WHAT" --jq .draft)" = false ]] || fail "$WHAT is not a public release"
  gh release download "$WHAT" -R "$REPO" -D "$WORK/in" -p '*.deb' -p '*.rpm' -p '*.pkg.tar.zst'
  for file in "$WORK"/in/*; do
    gh attestation verify "$file" -R "$REPO" --source-ref refs/heads/main \
      --signer-workflow "$REPO/.github/workflows/desktop.yml" >/dev/null || fail "GitHub did not build $(basename "$file") from main"
  done
  for file in "$WORK"/in/*; do
    case "$file" in
      *.deb) add "$file" "$APT" "$(dpkg-deb -W --showformat '${Package}_${Version}_${Architecture}.deb' "$file")" ;;
      *.rpm)
        IFS=' ' read -r name arch <<<"$(rpm -qp --qf '%{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}.rpm %{ARCH}' "$file")"
        each_arch "$file" "$RPM" "$name" "$arch" ;;
      *.zst)
        IFS=' ' read -r name arch <<<"$(bsdtar -xOf "$file" .PKGINFO | awk -F' = ' '{ v[$1] = $2 } END { print v["pkgname"] "-" v["pkgver"], v["arch"] }')"
        each_arch "$file" "$ARCH" "$name-$arch.pkg.tar.zst" "$arch" ;;
    esac
  done
fi
old() { # the files in this folder that are not one of the newest versions of their package
  find . -maxdepth 1 -type f \( -name '*.deb' -o -name '*.rpm' -o -name '*.zst' \) -printf '%f\n' | sort -rV |
    awk -v keep="$KEEP" '{ k = $0; if (/\.deb$/) { n = split($0, p, "_"); k = p[1] "_" p[n] } else sub(/-[0-9][^-]*-[^-]*(-[^-]*)?$/, "", k) } ++seen[k] > keep'
}
for folder in "$APT" "$RPM"/* "$ARCH"/*; do
  (cd "$folder" && old | while read -r file; do rm -f -- "$file" "$file.sig"; echo "gone: $file"; done)
done
newest() { find "$1" -name "n3xu5-repo[-_]*.$2" | sort -V | tail -1; }

# ── Signatures ── dnf and pacman also want one on each package. A package from before a change of key gets a new one.
for file in "$RPM"/*/*.rpm; do
  rpm -qp --qf '%{RSAHEADER:pgpsig} %{DSAHEADER:pgpsig}' "$file" 2>/dev/null | grep -qi "${KEY: -16}" ||
    rpmsign --define "_gpg_name $KEY" --resign "$file" >/dev/null
done
for file in "$ARCH"/*/*.zst; do
  gpgv --quiet --keyring <(gpg --export "$KEY") "$file.sig" "$file" 2>/dev/null ||
    gpg --quiet --yes --local-user "$KEY" --detach-sign "$file"
done

# ── The lists, each with a signature ──
cd "$SITE/apt"
for a in amd64 arm64; do
  list="dists/$CHANNEL/main/binary-$a"
  mkdir -p "$list"
  apt-ftparchive --arch "$a" packages "pool/$CHANNEL" >"$list/Packages"
  gzip -9nkf "$list/Packages"
done
o=APT::FTPArchive
apt-ftparchive -o $o::MD5=false -o $o::SHA1=false -o $o::Release::Origin=n3xu5 -o $o::Release::Label=n3xu5 \
  -o $o::Release::Suite="$CHANNEL" -o $o::Release::Codename="$CHANNEL" -o $o::Release::Components=main \
  -o $o::Release::Architectures="amd64 arm64" -o $o::Release::ValidTime="$VALID" -o $o::DoByHash=true -o $o::Release::Acquire-By-Hash=yes \
  release "dists/$CHANNEL" >"$WORK/Release"
gpg --quiet --yes --local-user "$KEY" --clearsign -o "dists/$CHANNEL/InRelease" "$WORK/Release"
for a in x86_64 aarch64; do
  createrepo_c --quiet --no-database --general-compress-type=gz "$RPM/$a"
  gpg --quiet --yes --local-user "$KEY" --armor --detach-sign "$RPM/$a/repodata/repomd.xml"
  cd "$ARCH/$a"
  rm -f n3xu5.db* n3xu5.files*
  mapfile -t files < <(find . -maxdepth 1 -name '*.zst' | sort -V)
  [[ ${#files[@]} = 0 ]] || repo-add --quiet --sign --key "$KEY" n3xu5.db.tar.gz "${files[@]}" >/dev/null
done

# ── What a person gets first ── One name for each kind of system, always the newest.
cp "$(newest "$APT" deb)" "$SITE/n3xu5-repo.deb"
cp "$(newest "$RPM/x86_64" rpm)" "$SITE/n3xu5-repo.rpm"
cp "$(newest "$ARCH/x86_64" pkg.tar.zst)" "$SITE/n3xu5-repo.pkg.tar.zst"
cp "$HERE/index.html" "$SITE/"

cd "$SITE"
echo "In the repository now:"
find . -name '*.deb' -path './apt/*' -printf '  %f\n' | sort -V
du -sh . | cut -f1
read -r -p "Send it to $SEND_TO? [y/N] " ok
[[ "$ok" = y ]] || { echo "not sent"; exit 0; }
rsync -rlt --chmod=D755,F644 --delay-updates --delete-delay "$SITE/" "$SEND_TO" || fail "rsync stopped. Run the same command again."
"$HERE/check.sh" || fail "the files are on the server, but the check from outside failed"
