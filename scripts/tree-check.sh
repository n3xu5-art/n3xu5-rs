#!/usr/bin/env bash
# How big is each binary's dependency tree, and is the server's still free of desktop-only crates?
# (docs/design/SLIM.md §1, §3). Part of the gate. The numbers are printed so growth shows in review;
# the check fails if a desktop toolkit or keychain crate reaches the server, or (D-38) if the
# server's tree grows past the count recorded in SLIM.md without a new line saying why, which runs with
# members' data and should carry nothing it doesn't use.
set -euo pipefail
cd "$(dirname "$0")/.."
# The onion address's key never enters the repository (docs/RUNBOOK-onion.md).
if leaked=$(git grep -l -a 'ed25519v1-secre[t]: type'); then echo "FAIL: a Tor key file is tracked: $leaked"; exit 1; fi
tree() { cargo tree -p "$1" -e normal --prefix none --locked 2>/dev/null | sed 's/ (.*//' | sort -u; }
server=$(tree n3xu5d)
echo "dependency trees: n3xu5d $(echo "$server" | wc -l) · n3x $(tree n3x | wc -l) · n3xu5-app $(tree n3xu5-app | wc -l) · locked $(grep -c '^name = ' Cargo.lock)"
bad=$(echo "$server" | grep -E '^(eframe|egui|egui_[a-z_]+|egui-[a-z]+|epaint|glow|rfd|wgpu|winit|zbus|keyring|secret-service|smithay-client-toolkit) ' || true)
if [ -n "$bad" ]; then
  echo "FAIL: desktop-only crates in the server's tree:"; echo "$bad"; exit 1
fi
echo "ok: no desktop-only crate in the server's tree"
# Swarm is an add-on (SWARM.md §16): the server and the apps have none of its connections. `n3xu5-meet` and `n3xu5-swarm` do.
for one in n3xu5d n3x n3xu5-app n3xu5-link; do
  # First the tree and then the search: a tree that cargo cannot make is a failure, not "nothing found".
  all=$(tree "$one"); [ -n "$all" ] || { echo "FAIL: no tree for $one"; exit 1; }
  bad=$(echo "$all" | grep -E '^(n3xu5-swarm|n3xu5-meet|quinn|rcgen|netdev|landlock|seccompiler)' || true)
  # The server makes the pass of a member, which is in the base. `n3x` has the code of the server in it.
  if [ "$one" = n3xu5d ] || [ "$one" = n3x ]; then bad=$(echo "$bad" | grep -v '^n3xu5-swarm-base ' || true); fi
  if [ -n "$bad" ]; then echo "FAIL: swarm crates in $one:"; echo "$bad"; exit 1; fi
done
echo "ok: no swarm crate in the server and in the apps"
# D-38: growth must be explained. The record is the last "- Server tree: N · date · why" line in SLIM.md.
have=$(echo "$server" | wc -l)
rec=$(grep -E '^- Server tree: [0-9]+ · ' docs/design/SLIM.md | tail -1 | sed -E 's/^- Server tree: ([0-9]+).*/\1/')
[ -n "$rec" ] || { echo "FAIL: no '- Server tree: N · date · why' line in docs/design/SLIM.md"; exit 1; }
if [ "$have" -gt "$rec" ]; then
  echo "FAIL: n3xu5d's tree grew from $rec to $have; add '- Server tree: $have · <date> · <why>' to docs/design/SLIM.md"; exit 1
elif [ "$have" -lt "$rec" ]; then
  echo "ok: n3xu5d's tree shrank from $rec to $have (record the new count in SLIM.md when convenient)"
else
  echo "ok: n3xu5d's tree matches its record ($rec)"
fi
