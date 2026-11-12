#!/usr/bin/env bash
# Run one O task from tasks/TASKS.md through OpenCode, then the checks Claude would run first.
#
#   scripts/oc-task.sh RS-82            # free model pinned, 90-minute cap
#   OC_CAP=25m scripts/oc-task.sh RS-93 # a shorter cap
#   OC_MODEL=opencode/glm-5.3-flash-free scripts/oc-task.sh RS-83
#   OC_START_WAIT=120 OC_IDLE=900 OC_FALLBACK=opencode/glm-5.3-flash-free   # the watchdog's defaults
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
fallback="${OC_FALLBACK:-opencode/glm-5.3-flash-free}"
cap="${OC_CAP:-90m}"
start_wait="${OC_START_WAIT:-120}"   # seconds for a session to appear in the log
idle_max="${OC_IDLE:-900}"           # seconds the log may stay silent once it has (a quiet test run is ~5 min)
mkdir -p target/oc-logs

# The prompt's middle sentences come from RS-107 (2026-11-12): a refused `ls && sed` call ended the
# run with nothing changed.
# One OpenCode run under a watchdog. The free tier stalls about one run in three, and used to burn the
# whole cap first. Two signs, both read from the log: no "> build · model" line (no session ever
# started), or a started session whose log stops growing. Returns 0 done, 124 cap, 125 never started,
# 126 went silent, else opencode's own exit code.
run_once() {
  local m="$1" log="$2" t0 last size prev=-1 why=""
  echo "running $task on $m, log: $log"
  timeout "$cap" opencode run --dir . -m "$m" \
    "Do task $task from tasks/TASKS.md. Read tasks/00-RESTACK.md first. Read files with your read tool, not sed or awk, and run one shell command per call, no && or pipes. A refused command is not the end of the task: do it another allowed way and carry on. Stop when its Done-when commands pass; do not start another task." \
    >"$log" 2>&1 &
  local pid=$!
  t0=$(date +%s); last=$t0
  while kill -0 "$pid" 2>/dev/null; do
    sleep 5
    local now; now=$(date +%s)
    size=$(stat -c %s "$log" 2>/dev/null || echo 0)
    [ "$size" != "$prev" ] && { prev=$size; last=$now; }
    if ! grep -qa '^> [a-z]* · ' "$log"; then
      [ $((now - t0)) -ge "$start_wait" ] && why=125
    elif [ $((now - last)) -ge "$idle_max" ]; then
      why=126
    fi
    if [ -n "$why" ]; then
      # timeout forwards TERM to opencode; KILL follows if it ignores that.
      kill "$pid" 2>/dev/null; sleep 3; kill -9 "$pid" 2>/dev/null
      wait "$pid" 2>/dev/null
      return "$why"
    fi
  done
  wait "$pid"
}

log="target/oc-logs/$task-$(date +%Y%m%d-%H%M%S).log"
run_once "$model" "$log"; rc=$?
if [ "$rc" = 125 ] && [ -z "$(git status --porcelain)" ] && [ "$fallback" != "$model" ]; then
  echo "no session after ${start_wait}s on $model; one retry on $fallback"
  log="target/oc-logs/$task-$(date +%Y%m%d-%H%M%S)-retry.log"
  run_once "$fallback" "$log"; rc=$?
fi
case "$rc" in
  124) echo "opencode hit the $cap cap" ;;
  125) echo "opencode never started a session (free tier stall)" ;;
  126) echo "opencode went silent for ${idle_max}s and was stopped" ;;
esac
echo "opencode exit: $rc"

echo; echo "── changed files"; git status --short
echo; echo "── just guard (protected files and reference untouched)"
just guard && guard=ok || guard=FAILED
echo; echo "── just check"
just check >>"$log" 2>&1 && check=ok || check=FAILED
echo "guard: $guard · check: $check · full output in $log"
[ "$guard" = ok ] && [ "$check" = ok ]
