#!/usr/bin/env bash
# Run the gate and say plainly whether it passed. Use this, not `just check | tail`: a pipe hides
# the exit code (2026-11-11: a failing test was committed and pushed that way).
#
#   scripts/gate.sh            # just check   (skips page parity when no page can change)
#   scripts/gate.sh full       # just check-full
#
# Prints one last line, `GATE PASS` or `GATE FAIL`, and exits 0 or 1. The whole output is in the
# log it names. A pass means "safe to commit", not "reviewed": read the diff too.
set -uo pipefail
cd "$(dirname "$0")/.."
recipe=check
[ "${1:-}" = full ] && recipe=check-full
mkdir -p target/gate-logs
log="target/gate-logs/$(date +%Y%m%d-%H%M%S)-$recipe.log"
echo "gate: just $recipe, log: $log"
# One full build at a time on the laptop (~/DevOps/bin/build-turn.sh): several at once filled the disk 12-01 and 12-02.
turn=()
[ -x "$HOME/DevOps/bin/build-turn.sh" ] && turn=("$HOME/DevOps/bin/build-turn.sh")
"${turn[@]}" just "$recipe" >"$log" 2>&1
rc=$?
# Who read the WORKFLOW §3 changes (critique ruling 21). Here, not in `just check`: OpenCode runs that.
scripts/review-check.sh >>"$log" 2>&1 || { [ "$rc" = 0 ] && rc=1; }
grep -a -E "Summary \[|parity skipped|^parity:|passed, [0-9]+ failed|ROUTES-RS.md is|advisories (ok|FAILED)|^review:|^dependency trees|desktop-only|tree (grew|matches|shrank)|^scenarios" "$log" | sed 's/^ */  /'
if [ "$rc" = 0 ]; then
  echo "GATE PASS"
else
  echo "── first failures"
  grep -a -n -E "FAIL \[|^error|panicked at|GUARD FAIL|recipe .* failed|review: unreviewed" "$log" | head -15
  echo "GATE FAIL (exit $rc): read $log"
fi
exit "$rc"
