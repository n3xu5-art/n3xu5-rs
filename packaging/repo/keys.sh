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
#
# It asks for passwords in the terminal, so you can go to a password manager and paste. It writes nothing until it has all
# of them. If it stops before the end, it puts all back as it was, and you can run it again.
set -euo pipefail
umask 077
STICK="${1:?usage: keys.sh <folder on the USB stick> [--replace]}"
CHANNEL="${CHANNEL:-stable}"
KEYS="${KEYS:-$(cd "$(dirname "$0")" && pwd)/keys/$CHANNEL}"
SIGNER="${N3XU5_PACKAGES:-$HOME/.n3xu5-packages}/$CHANNEL"
HOME1="$SIGNER/gnupg"
OLD="$HOME1-old-$(date +%s)"
fail() { echo "STOPPED: $*" >&2; exit 1; }
number() { gpg --show-keys --with-colons "$1" | awk -F: '$1 == "fpr" { print $10; exit }'; }
file() { echo "$STICK/n3xu5-packages-$CHANNEL-key-$1.asc"; }
[[ -d "$STICK" ]] || fail "there is no folder $STICK"

WORK="$(mktemp -d -p "${XDG_RUNTIME_DIR:-/dev/shm}")" # memory, not the disk
SPARE="" HAD="" # SPARE has a value while the files go to their places
ASIDE=() LATER="-unfinished-$(date +%s)"
finish() {
  set +e # do all of it, whatever fails
  for home in "$WORK/1" "$WORK/2"; do gpgconf --homedir "$home" --kill all 2>/dev/null; done
  if [[ -n "$SPARE" ]]; then
    rm -f -- "$SPARE"
    if [[ -z "$HAD" ]]; then rm -rf -- "${HOME1:?}"; elif [[ -e "$OLD" ]]; then rm -rf -- "${HOME1:?}"; mv "$OLD" "$HOME1"; fi
    rm -rf -- "$KEYS/1.asc" "$KEYS/2.asc" "$KEYS/revoked"
    [[ ! -d "$WORK/before" ]] || cp -R "$WORK/before/." "$KEYS/"
    echo "It did not finish, so all is as it was before. You can run it again." >&2
  fi
  for left in "${ASIDE[@]}"; do mv "$left$LATER" "$left"; done
  rm -rf -- "${WORK:?}"
}
trap finish EXIT
# Without this, a second Ctrl+C can end bash before it puts all back.
trap 'trap "" INT TERM HUP; exit 1' INT TERM HUP

ask() { # <variable> <question>
  local again
  while :; do
    IFS= read -rsp "$2: " "$1" || fail "there was no password"
    echo >&2
    [[ -n "${!1}" ]] || { echo "Without a password, a copy of the file is enough to sign. Try again." >&2; continue; }
    [[ ! "${!1}" =~ [[:cntrl:]] ]] || { echo "That has a control key in it. In a terminal, paste with Ctrl+Shift+V. Try again." >&2; continue; }
    [[ "$(printf '%s' "${!1}" | wc -c)" -le 200 ]] || { echo "gpg takes 200 characters at most. Try again." >&2; continue; }
    IFS= read -rsp "The same password again: " again || fail "there was no password"
    echo >&2
    [[ "${!1}" != "$again" ]] || return 0
    echo "The two are different. Try again." >&2
  done
}
with() { # <password> <gpg home> <what gpg must do…>: gpg gets the password from us, and opens no window
  gpg --batch --quiet --pinentry-mode loopback --passphrase-fd 3 --homedir "$2" "${@:3}" 3< <(printf '%s' "$1")
}
make() { # <password> <gpg home> <number>
  mkdir "$2"
  # The name on a key is public for always: no name of a person and no mail address.
  with "$1" "$2" --quick-gen-key "n3xu5 packages, $CHANNEL, key $3" ed25519 sign never || fail "gpg did not make key $3"
}
# All is ready in memory: $WORK/1 is the gpg home of the key that signs, and $WORK/2 that of the spare.
place() { # <password of the spare> <number of the spare>
  with "$1" "$WORK/2" --armor --export-secret-keys >"$WORK/spare.asc"
  gpg --homedir "$WORK/1" --armor --export >"$WORK/keys/1.asc"
  gpg --homedir "$WORK/2" --armor --export >"$WORK/keys/2.asc"
  [[ "$(number "$WORK/spare.asc")" = "$(number "$WORK/keys/2.asc")" ]] || fail "gpg did not give the spare key"
  gpgconf --homedir "$WORK/1" --kill all
  [[ ! -d "$KEYS" ]] || cp -R "$KEYS" "$WORK/before"
  [[ ! -e "$HOME1" ]] || HAD=1
  [[ ! -e "$(file "$2")" ]] || fail "$(file "$2") is there now: does a second run go at the same time?"

  SPARE="$(file "$2")"
  cp "$WORK/spare.asc" "$SPARE"
  sync "$SPARE"
  cmp "$WORK/spare.asc" "$SPARE" # the stick has the only copy
  [[ -z "$HAD" ]] || mv "$HOME1" "$OLD"
  mkdir -p "$SIGNER"
  cp -R "$WORK/1" "$HOME1"
  install -Dm644 -t "$KEYS" "$WORK/keys/"*
  SPARE="" ASIDE=()
}

mkdir "$WORK/keys"
one="" two=""
if [[ "${2:-}" = --replace ]]; then
  [[ -e "$KEYS/2.asc" ]] || fail "there is no $KEYS/2.asc"
  n="$(gpg --show-keys --with-colons "$KEYS/2.asc" | sed -n 's/^uid:.*, key \([0-9]*\):.*/\1/p')"
  [[ -e "$(file "$n")" && "$(number "$(file "$n")")" = "$(number "$KEYS/2.asc")" ]] || fail "the spare key is not on this stick: $(file "$n")"
  [[ ! -e "$(file $((n + 1)))" ]] || fail "there is a newer key on the stick already: $(file $((n + 1)))"
  mkdir "$WORK/1"
  gpg --homedir "$WORK/1" --batch --quiet --import "$(file "$n")"
  IFS= read -rsp "The password that key $n has as the spare: " one || fail "there was no password"
  echo >&2
  with "$one" "$WORK/1" -o "$WORK/try" --detach-sign "$KEYS/2.asc" 2>/dev/null || fail "that is not the password of key $n"
  ask two "Choose a password for the new spare key, key $((n + 1))"
  make "$two" "$WORK/2" $((n + 1))
  { cat "$KEYS/revoked" 2>/dev/null || true; number "$KEYS/1.asc"; } >"$WORK/keys/revoked"
  place "$two" $((n + 1))
  echo "Key $n signs now, with the password that it had as the spare. The new spare is $(file $((n + 1)))."
  echo "The old key 1 is in the list of keys that we do not trust."
else
  # The public part of the spare is the last file that a run writes, so it shows that the run finished.
  [[ ! -e "$KEYS/2.asc" && ! -e "$SIGNER/site" ]] || fail "there are keys already: look in $HOME1 and $KEYS"
  if [[ -s "$(file 2)" ]] && gpg --homedir "$HOME1" --list-secret-keys --with-colons 2>/dev/null | grep -q ^sec; then
    fail "there are two good keys, $HOME1 and $(file 2), but no public parts in $KEYS.
If the public parts are on a different branch or in a different folder, get them from there. If not, move the two keys away and run this again."
  fi
  ask one "Choose a password for key 1, which signs each release"
  ask two "Choose a different password for key 2, the spare"
  while [[ "$one" = "$two" ]]; do ask two "That is the password of key 1. Choose a different one"; done
  echo "Making the keys..."
  make "$one" "$WORK/1" 1
  make "$two" "$WORK/2" 2
  # What is left of a run that stopped goes to one side. Only a person deletes a key.
  gpgconf --homedir "$HOME1" --kill all 2>/dev/null || true
  for left in "$HOME1" "$(file 2)"; do
    [[ -e "$left" ]] || continue
    mv "$left" "$left$LATER"
    ASIDE+=("$left")
    echo "An earlier run did not finish. What it left is now $left$LATER"
  done
  place "$two" 2
  echo "Done. The spare key is $(file 2). Keep the stick away from this computer."
fi
gpg --show-keys "$KEYS/1.asc" "$KEYS/2.asc"
