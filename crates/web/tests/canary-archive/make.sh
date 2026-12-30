#!/usr/bin/env bash
# Makes the signed canaries that crates/web/src/apps/canary.rs is tested with: real gpg, two throwaway keys that this
# script deletes, and dates in the past. Key "one" expires on 2026-04-15, before the last canary.
set -euo pipefail
cd "$(dirname "$0")"
GNUPGHOME=$(mktemp -d); export GNUPGHOME
trap 'gpgconf --kill all; rm -rf -- "${GNUPGHOME:?}"' EXIT
g() { gpg --batch --quiet --yes --pinentry-mode loopback --passphrase '' --faked-system-time "$1T120000" "${@:2}"; }
g 20260101 --quick-gen-key one ed25519 sign 2026-04-15
g 20260401 --quick-gen-key two ed25519 sign never
gpg --armor --export one >one.pub.asc
gpg --armor --export two >two.pub.asc
block() { printf 'Latest Bitcoin block at signing: height %s, hash %064x\n' "$1" "$1"; }
sign() { g "${2//-/}" --local-user "$1" --clearsign --output "$2.asc" -; }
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
