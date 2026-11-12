#!/usr/bin/env bash
# Apply an OpenCode result (from scripts/oc-run.sh) to the main tree, after you've read it.
#   scripts/oc-apply.sh RS-103
# It refuses a patch that doesn't apply cleanly, and one that touches guarded files. It doesn't
# commit. Next: scripts/gate.sh, read the diff once more, then commit and push.
set -euo pipefail
cd "$(dirname "$0")/.."
t="${1:?usage: scripts/oc-apply.sh RS-NN}"
p="target/oc-patches/$t.patch"
[ -s "$p" ] || { echo "no patch at $p" >&2; exit 2; }
guarded='^(Cargo\.toml|opencode\.json|AGENTS\.md|justfile|deny\.toml|typos\.toml|rust-toolchain\.toml|\.gitignore|tasks/|deploy/|crates/db/migrations/|scripts/(oc-task|oc-run|oc-apply|gate|canary-sign)\.sh)'
bad=$(grep '^diff --git' "$p" | sed 's#^diff --git a/\([^ ]*\) .*#\1#' | grep -E "$guarded" || true)
[ -z "$bad" ] || { echo "the patch touches guarded files, which OpenCode may not change:"; echo "$bad"; exit 1; }
git apply --check "$p" || { echo "it doesn't apply to this tree (has main moved? rerun the task)" >&2; exit 1; }
git apply "$p"
echo "applied $t:"; git status --short
echo "next: scripts/gate.sh"
