#!/usr/bin/env bash
# Sign a note about a gap between two canaries. Run by the operator on their own machine, as canary-sign.sh.
#
#   scripts/canary-note.sh <signing key fingerprint> <text, for example static/canary/notes/2026-12-30.txt>
#
# It sends nothing. It saves the signed note in the home folder and shows it. The signed file goes into static/canary/notes/
# in a pull request. The archive page then shows it at the gap, if the text names the three days: the canary before the gap,
# the day that the next one was due, and the day that it came. A note never counts as a canary.
# The last line is SIGNED or NOT SIGNED.
set -euo pipefail
. "$(dirname "$0")/canary-gpg.sh"
key=${1:?usage: scripts/canary-note.sh <signing key fingerprint> <text file>}
text=${2:?usage: scripts/canary-note.sh <signing key fingerprint> <text file>}
stop() { echo "NOT SIGNED: $1. Nothing changed." >&2; exit 1; }
trap 'echo >&2; stop "you stopped it"' INT
head -n1 "$text" 2>/dev/null | grep -q 'canary note' || stop "the first line of $text does not say that it is a canary note"
gpg --batch --list-secret-keys "$key" >/dev/null 2>&1 || stop "this computer does not have the secret part of the key $key"
work=$(mktemp -d) || stop "there is no place for temporary files"
trap 'rm -rf -- "${work:?}"' EXIT

echo "── the note:"; fold -s -w 90 "$text"; echo
read -r -p "Is each sentence true, and do you want to sign it? [y/N] " ok || true
[ "$ok" = y ] || stop "you did not answer y"
sign_text "$key" "$text" "$work/note.asc"
gpg --verify "$work/note.asc" || stop "the signature is not good"
saved=$HOME/n3xu5-canary-note-$(basename "$text" .txt).asc
cp "$work/note.asc" "$saved" || stop "could not save $saved"
echo
cat "$saved"
echo
echo "SIGNED: it is in $saved, and it is not public yet. Copy the lines from BEGIN PGP SIGNED MESSAGE to END PGP SIGNATURE, and paste them in the chat with Claude."
