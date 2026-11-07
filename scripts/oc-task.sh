#!/usr/bin/env bash
# Run one O task from tasks/TASKS.md through OpenCode, then the checks Claude would run first.
#
#   scripts/oc-task.sh RS-82            # free model pinned, 90-minute cap
#   OC_CAP=25m scripts/oc-task.sh RS-93 # a shorter cap
#   OC_MODEL=opencode/glm-5.3-flash-free scripts/oc-task.sh RS-83
#
# It never commits or pushes. The log goes to target/oc-logs/ (ignored by git). Afterwards a
# green summary means "worth reviewing", not "done": Claude still reads the diff and re-runs
# the task's own Done-when commands before anything is committed.
set -uo pipefail

task="${1:?usage: scripts/oc-task.sh RS-NN}"
[[ "$task" =~ ^RS-[0-9]+$ ]] || { echo "not a task id: $task" >&2; exit 2; }
cd "$(dirname "$0")/.."
grep -q "^### $task\b" tasks/TASKS.md || { echo "$task isn't in tasks/TASKS.md" >&2; exit 2; }
[ -z "$(git status --porcelain)" ] || { echo "the tree isn't clean; commit or stash first" >&2; exit 2; }

model="${OC_MODEL:-opencode/deepseek-v4.1-flash-free}"
mkdir -p target/oc-logs
log="target/oc-logs/$task-$(date +%Y%m%d-%H%M%S).log"
echo "running $task on $model, log: $log"

timeout "${OC_CAP:-90m}" opencode run --dir . -m "$model" \
  "Do task $task from tasks/TASKS.md. Read tasks/00-RESTACK.md first. Stop when its Done-when commands pass; do not start another task." \
  >"$log" 2>&1
rc=$?
[ "$rc" = 124 ] && echo "opencode hit the ${OC_CAP:-90m} cap (stalled?)"
echo "opencode exit: $rc"

echo; echo "── changed files"; git status --short
echo; echo "── just guard (protected files and reference untouched)"
just guard && guard=ok || guard=FAILED
echo; echo "── just check"
just check >>"$log" 2>&1 && check=ok || check=FAILED
echo "guard: $guard · check: $check · full output in $log"
[ "$guard" = ok ] && [ "$check" = ok ]
