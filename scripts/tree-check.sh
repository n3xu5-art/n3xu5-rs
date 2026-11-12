#!/usr/bin/env bash
# How big is each binary's dependency tree, and is the server's still free of desktop-only crates?
# (docs/design/SLIM.md §1, §3). Part of the gate. The numbers are printed so growth shows in review;
# the check fails only if a desktop toolkit or keychain crate reaches the server, which runs with
# members' data and should carry nothing it doesn't use.
set -euo pipefail
cd "$(dirname "$0")/.."
tree() { cargo tree -p "$1" -e normal --prefix none --locked 2>/dev/null | sed 's/ (.*//' | sort -u; }
server=$(tree n3xu5d)
echo "dependency trees: n3xu5d $(echo "$server" | wc -l) · n3x $(tree n3x | wc -l) · n3xu5-app $(tree n3xu5-app | wc -l) · locked $(grep -c '^name = ' Cargo.lock)"
bad=$(echo "$server" | grep -E '^(iced|iced_[a-z_]+|wgpu|winit|zbus|keyring|secret-service|smithay-client-toolkit|cosmic-text) ' || true)
if [ -n "$bad" ]; then
  echo "FAIL: desktop-only crates in the server's tree:"; echo "$bad"; exit 1
fi
echo "ok: no desktop-only crate in the server's tree"
