#!/usr/bin/env bash
# Hand one or more briefed tasks to OpenCode in a scratch worktree, and bring back each result as
# a patch. The main tree is never touched, so other work can go on in it meanwhile.
#
#   scripts/oc-run.sh RS-103              # one task
#   scripts/oc-run.sh RS-103 RS-104       # one after the other, each from a clean tree
#   OC_CAP=45m scripts/oc-run.sh RS-103   # passed through to scripts/oc-task.sh
#
# Before: the brief is in tasks/TASKS.md and COMMITTED (the worktree is cut from HEAD).
# After, for each task, one line:   RS-103: guard ok · check ok · target/oc-patches/RS-103.patch
# Then: read the patch, `scripts/oc-apply.sh RS-103`, `scripts/gate.sh`, review, commit.
# A green line means "worth reviewing". It never means done (AGENTS.md).
#
# The worktree lives at $OC_WORKTREE (default ~/.cache/n3xu5-rs-oc) and is reused: its build stays
# warm, about 23 GB. Whatever a run left there is stashed, not deleted, before the next one.
# Takes 15 to 25 minutes a task. Run it in the background.
set -uo pipefail
[ $# -ge 1 ] || { sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
main=$(cd "$(dirname "$0")/.." && pwd)
wt="${OC_WORKTREE:-$HOME/.cache/n3xu5-rs-oc}"
head=$(git -C "$main" rev-parse HEAD)
for t in "$@"; do
  [[ "$t" =~ ^RS-[0-9]+$ ]] || { echo "not a task id: $t" >&2; exit 2; }
  # Not `git show | grep -q`: grep leaving early breaks the pipe, and pipefail calls that a failure.
  briefs=$(git -C "$main" show "HEAD:tasks/TASKS.md") || { echo "can't read tasks/TASKS.md at HEAD" >&2; exit 2; }
  grep -q "^### $t\b" <<<"$briefs" \
    || { echo "$t has no brief in the COMMITTED tasks/TASKS.md: commit the brief first" >&2; exit 2; }
done
pgrep -f "^(timeout [^ ]+ )?opencode run --dir" >/dev/null && { echo "an OpenCode run is already going: one at a time" >&2; exit 2; }

fresh() { # leave the worktree clean at main's HEAD; anything there is stashed, never dropped
  if [ ! -d "$wt" ]; then
    git -C "$main" worktree add -q --detach "$wt" "$head" || exit 1
  else
    git -C "$wt" add -A
    git -C "$wt" diff --cached --quiet || git -C "$wt" stash push -q -m "oc-run: before $1"
    git -C "$wt" checkout -q --detach "$head" || exit 1
  fi
}

mkdir -p "$main/target/oc-patches"
fresh "$1"
echo "worktree $wt at $(git -C "$wt" log -1 --format='%h %s')"
(cd "$wt" && just ref-sync >/dev/null) || { echo "just ref-sync failed in the worktree" >&2; exit 1; }
# A cold build is silent for minutes, which the watchdog in oc-task.sh would take for a stall.
echo "warming the build…"
(cd "$wt" && cargo clippy --workspace --all-targets -q >/dev/null 2>&1; cargo nextest run --workspace --no-run >/dev/null 2>&1)

summary=()
for t in "$@"; do
  fresh "$t"
  echo "════ $t"
  out=$(cd "$wt" && scripts/oc-task.sh "$t" 2>&1)
  echo "$out" | tail -14
  verdict=$(echo "$out" | grep -a "^guard: " | tail -1)
  patch="$main/target/oc-patches/$t.patch"
  git -C "$wt" add -A
  git -C "$wt" diff --cached >"$patch"
  if [ -s "$patch" ]; then
    summary+=("$t: ${verdict:-no verdict (did OpenCode start?)} · target/oc-patches/$t.patch ($(grep -c '^diff --git' "$patch") files)")
  else
    summary+=("$t: ${verdict:-no verdict} · NO CHANGES (stalled, or nothing to do): see the log under $wt/target/oc-logs/")
  fi
  # OpenCode's last message often lists what it left undone or wants decided: keep it visible.
  log=$(ls -t "$wt"/target/oc-logs/"$t"-*.log 2>/dev/null | head -1)
  [ -n "$log" ] && cp "$log" "$main/target/oc-patches/$t.log"
done
echo; echo "════ results"
printf '%s\n' "${summary[@]}"
