#!/usr/bin/env bash
# Make the two keys of our package repository. Run it one time, on the computer that signs, with a USB stick.
#
#   packaging/repo/keys.sh <folder on the USB stick>
#
#   key 1   signs each release. Its secret part stays on this computer.
#   key 2   is the spare. Its secret part goes to the stick and nowhere else.
#
# Each computer that uses our repository trusts both from the first day. Thus a lost key 1 stops nobody.
# The public parts go to keys/<channel>/ in the repository. docs/RUNBOOK-packages.md has all the steps.
set -euo pipefail
umask 077
STICK="${1:?usage: keys.sh <folder on the USB stick>}"
CHANNEL="${CHANNEL:-stable}"
KEYS="${KEYS:-$(cd "$(dirname "$0")" && pwd)/keys/$CHANNEL}"
HOME1="${N3XU5_PACKAGES:-$HOME/.n3xu5-packages}/$CHANNEL/gnupg"
SPARE="$STICK/n3xu5-packages-$CHANNEL-spare-key.asc"
fail() { echo "STOPPED: $*" >&2; exit 1; }

[[ -d "$STICK" ]] || fail "there is no folder $STICK"
[[ ! -e "$HOME1" && ! -e "$KEYS/1.asc" && ! -e "$SPARE" ]] || fail "there are keys already: look in $HOME1, $KEYS and $STICK"
HOME2="$(mktemp -d -p "${XDG_RUNTIME_DIR:-/dev/shm}")" # memory, not the disk
trap 'gpgconf --homedir "$HOME2" --kill all; rm -rf -- "${HOME2:?}"' EXIT
read -ra gpg <<<"${GPG:-gpg}"
make() { # <gpg home> <name>
  mkdir -p "$1"
  # The name on a key is public for always: no name of a person and no mail address.
  "${gpg[@]}" --homedir "$1" --quiet --quick-gen-key "n3xu5 packages, $CHANNEL, $2" ed25519 sign never
}
echo "Key 1 of 2: choose a password for the key that signs each release."
make "$HOME1" "key 1"
echo "Key 2 of 2: choose a different password for the spare key."
make "$HOME2" "key 2"
"${gpg[@]}" --homedir "$HOME2" --armor --export-secret-keys >"$SPARE"
sync "$SPARE"
# The copy on the stick is the only one, so read it back before the original goes.
gpg --show-keys --with-colons "$SPARE" | grep -q '^sec:' || fail "the stick does not have the spare key"
umask 022
mkdir -p "$KEYS"
gpg --homedir "$HOME1" --armor --export >"$KEYS/1.asc"
gpg --homedir "$HOME2" --armor --export >"$KEYS/2.asc"
echo "Done. The spare key is $SPARE. Keep the stick away from this computer."
gpg --show-keys "$KEYS/1.asc" "$KEYS/2.asc"
