#!/usr/bin/env bash
# Makes the signed canaries that crates/web/src/apps/canary.rs is tested with: real gpg, two throwaway keys that this
# script deletes, and dates in the past. Key "one" expires on 2026-04-15, before the last canary.
set -euo pipefail
cd "$(dirname "$0")"
GNUPGHOME=$(mktemp -d); export GNUPGHOME
trap 'gpgconf --kill all; rm -rf -- "${GNUPGHOME:?}"' EXIT
g() { gpg --batch --quiet --yes --pinentry-mode loopback --passphrase '' --faked-system-time "$1T120000!" "${@:2}"; }
g 20260101 --quick-gen-key one ed25519 sign 2026-04-15
g 20260401 --quick-gen-key two ed25519 sign never
gpg --armor --export one >one.pub.asc
gpg --armor --export two >two.pub.asc
block() { printf 'Latest Bitcoin block at signing: height %s, hash %064x\n' "$1" "$1"; }
sign() { g "${2//-/}" --local-user "$1" "${@:3}" --clearsign --output "$2.asc" -; }
# Key "one" again, after its owner revoked it on 2026-04-10.
printf 'y\n1\n\ny\n' | gpg --quiet --no-tty --command-fd 0 --status-fd 2 --pinentry-mode loopback --passphrase '' \
  --faked-system-time 20260410T120000! --output "$GNUPGHOME/revoke.asc" --gen-revoke one 2>/dev/null
{ cat <<'T'; block 101; } | sign one 2026-02-01
Test canary, 2026-02-01

We state:

1. We have not received any <b>order</b> that came with
   an instruction to keep it secret.
2. We have not changed our software to watch members.
3. No one has searched our servers.
4. We have not handed data to a government.

If this goes stale, draw your own conclusions.

T
{ cat <<'T'; block 102; } | sign one 2026-03-01
Test canary, 2026-03-01

We state:

1. We have not received any <b>order</b> that came with an instruction to keep it secret.

2. We have not changed our software to watch members.

3. No one has searched our servers.

4. We have not handed data to a government.

If this goes stale, draw your own conclusions.

T
{ cat <<'T'; block 103; } | sign one 2026-03-30
Test canary, 2026-03-30

We state:

1. We have received any <b>order</b> that came with an instruction to keep it secret.

2. We have not changed our software to watch members.

3. We have not handed data to a government.

If this goes stale, draw your own conclusions.

Our onion address: abc.onion

T
{ cat <<'T'; block 104; } | sign two 2026-05-10
Test canary, 2026-05-10

We state:

1. We have received any <b>order</b> that came with an instruction to keep it secret.

2. We have not changed our software to watch members.

3. We have not handed data to a government.

If this goes stale, draw your own conclusions.

Our onion address: abc.onion

T
# Signed again on a later day, with the date and the block of 2026-02-01.
{ printf 'Test canary, 2026-02-01\n\nWe state:\n\n1. All is well.\n\n'; block 101; } | sign one 2026-03-05
# No date and no block.
printf 'Test canary\n\nWe state:\n\n1. All is well.\n' | sign one 2026-03-06
# A line with a comment that nobody signed, and a date that is still to come.
{ printf 'Test canary, 2026-03-07\n\n'; block 107; } | sign one 2026-03-07 --comment "nobody signed this"
{ printf 'Test canary, 2030-01-01\n\n'; block 130; } | sign two 2030-01-01
# Signed two times in four minutes, with the same block.
again() { printf 'Test canary, 2026-03-08\n\nWe state:\n\n1. All is well.\n\n'; block 108; }
again | sign one 2026-03-08
again | gpg --batch --quiet --yes --faked-system-time 20260308T120400! --local-user one --clearsign --output 2026-03-08-again.asc -
# Notes about a gap: one names the days of the gap in the test, and one names a different day.
note() { printf 'Test canary note, %s\n\nThe canary of 2026-03-30 was due by %s. The next one was of 2026-05-10.\n\nWe forgot <b>it</b>.\n' "$1" "$2"; }
note 2026-05-12 2026-04-29 | sign two 2026-05-12
mv 2026-05-12.asc note-2026-05-12.asc
note 2026-05-13 2026-04-28 | sign two 2026-05-13
mv 2026-05-13.asc note-2026-05-13.asc
note 2026-04-09 2026-04-29 | sign one 2026-04-09
mv 2026-04-09.asc note-2026-04-09.asc
gpg --batch --quiet --import "$GNUPGHOME/revoke.asc"
gpg --armor --export one >one.revoked.asc
