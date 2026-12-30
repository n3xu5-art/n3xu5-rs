#!/usr/bin/env bash
# Make the two keys of our package repository, on the computer that signs, with a USB stick.
#
#   packaging/repo/keys.sh <folder on the USB stick>               the first time
#   packaging/repo/keys.sh <folder on the USB stick> --replace     key 1 is lost or stolen
#
#   key 1   signs each release. Its secret part stays on this computer.
#   key 2   is the spare. Its secret part goes to the stick and nowhere else.
#
# Each computer that uses our repository trusts both from the first day. Thus a lost key 1 stops nobody. --replace makes
# the spare on the stick the new key 1, and makes a new spare.
# The public parts go to keys/<channel>/ in the repository. docs/RUNBOOK-packages.md has all the steps.
set -euo pipefail
umask 077
STICK="${1:?usage: keys.sh <folder on the USB stick> [--replace]}"
CHANNEL="${CHANNEL:-stable}"
KEYS="${KEYS:-$(cd "$(dirname "$0")" && pwd)/keys/$CHANNEL}"
SIGNER="${N3XU5_PACKAGES:-$HOME/.n3xu5-packages}/$CHANNEL"
HOME1="$SIGNER/gnupg"
fail() { echo "STOPPED: $*" >&2; exit 1; }
number() { gpg --show-keys --with-colons "$1" | awk -F: '$1 == "fpr" { print $10; exit }'; }
file() { echo "$STICK/n3xu5-packages-$CHANNEL-key-$1.asc"; }

[[ -d "$STICK" ]] || fail "there is no folder $STICK"
read -ra gpg <<<"${GPG:-gpg}"
HOME2="$(mktemp -d -p "${XDG_RUNTIME_DIR:-/dev/shm}")" # memory, not the disk
trap 'gpgconf --homedir "$HOME2" --kill all; rm -rf -- "${HOME2:?}"' EXIT
make() { # <gpg home> <number>
  mkdir -p "$1"
  # The name on a key is public for always: no name of a person and no mail address.
  "${gpg[@]}" --homedir "$1" --quiet --quick-gen-key "n3xu5 packages, $CHANNEL, key $2" ed25519 sign never
}
spare() { # <number>: make it, put it on the stick, and write its public part
  "${gpg[@]}" --homedir "$HOME2" --armor --export-secret-keys >"$(file "$1")"
  sync "$(file "$1")"
  # The copy on the stick is the only one, so read it back before the original goes.
  gpg --show-keys --with-colons "$(file "$1")" | grep -q '^sec:' || fail "the stick does not have the spare key"
  gpg --homedir "$HOME2" --armor --export >"$HOME2/2.asc"
  install -Dm644 "$HOME2/2.asc" "$KEYS/2.asc"
}

if [[ "${2:-}" = --replace ]]; then
  [[ -e "$KEYS/2.asc" ]] || fail "there is no $KEYS/2.asc"
  n="$(gpg --show-keys --with-colons "$KEYS/2.asc" | sed -n 's/^uid:.*, key \([0-9]*\):.*/\1/p')"
  [[ -e "$(file "$n")" && "$(number "$(file "$n")")" = "$(number "$KEYS/2.asc")" ]] || fail "the spare key is not on this stick: $(file "$n")"
  [[ ! -e "$(file $((n + 1)))" ]] || fail "there is a newer key on the stick already: $(file $((n + 1)))"
  echo "Choose a password for the new spare key, key $((n + 1))."
  make "$HOME2" "$((n + 1))"
  [[ ! -e "$HOME1" ]] || mv "$HOME1" "$HOME1-old-$(date +%s)"
  mkdir -p "$HOME1"
  "${gpg[@]}" --homedir "$HOME1" --quiet --import "$(file "$n")"
  number "$KEYS/1.asc" >>"$KEYS/revoked"
  cp "$KEYS/2.asc" "$KEYS/1.asc"
  spare "$((n + 1))"
  chmod 644 "$KEYS"/*
  echo "Key $n signs now, with the password that it had as the spare. The new spare is $(file $((n + 1)))."
  echo "The old key 1 is in the list of keys that we do not trust."
else
  [[ ! -e "$HOME1" && ! -e "$KEYS/1.asc" ]] || fail "there are keys already: look in $HOME1 and $KEYS"
  [[ ! -e "$(file 2)" ]] || fail "there is a key already: $(file 2)"
  echo "Key 1 of 2: choose a password for the key that signs each release."
  make "$HOME1" 1
  echo "Key 2 of 2: choose a different password for the spare key."
  make "$HOME2" 2
  gpg --homedir "$HOME1" --armor --export >"$HOME2/1.asc"
  install -Dm644 "$HOME2/1.asc" "$KEYS/1.asc"
  spare 2
  echo "Done. The spare key is $(file 2). Keep the stick away from this computer."
fi
gpg --show-keys "$KEYS/1.asc" "$KEYS/2.asc"
