#!/usr/bin/env bash
# Every change under the paths only the strongest model writes or reviews (~/DevOps/WORKFLOW.md §3)
# carries a line saying who read it. Core critique ruling 21 (2026-11-12); scripts/gate.sh runs this.
#
#   scripts/review-check.sh        # list unmarked commits since the cutoff; exit 1 if any
#
# A commit marks itself with a line of its message (a trailer, by habit before Co-Authored-By):
#   Reviewed-by: C               the strongest model read every line (someone else wrote it)
#   Reviewed-by: C (author)      the strongest model wrote it, so nobody else has read it yet
#                                (ruling 22's recusal: these are listed for Nova's skim)
#   Reviewed-by: Nova
# A commit already pushed without one is marked with a note instead (never rewrite pushed history):
#   git notes --ref=review add -m "Reviewed-by: C" <commit>
#   git push origin refs/notes/review
#
# It also says when the uncommitted tree touches these paths, so the commit message gets the line.
# Commits before the cutoff were reviewed under the old habit (a sentence in the message) and are
# not checked. This list and WORKFLOW §3 must agree: change both together.
set -uo pipefail
cd "$(dirname "$0")/.."

cutoff="2026-11-18 11:10"
guarded='^(crates/(pgp|auth|client|oidc-rp)/|crates/web/src/(idp|oidc|oidc_keys|recover|passkey|email_code|split|security|session|cookies|rp|mail_bridge|jmap/token)\.rs$|clients/web/oidc-rp\.mjs$|workers/email-gate/|crates/db/migrations/|deploy/|deny\.toml$|Cargo\.toml$|crates/web/static-pages/(privacy|terms)\.html$)'
mark='^Reviewed-by: (C|C \(author\)|Nova)$'

bad=0
while read -r c; do
  git diff-tree --no-commit-id --name-only -r "$c" | grep -qE "$guarded" || continue
  if git log -1 --format=%B "$c" | grep -qE "$mark"; then continue; fi
  if git notes --ref=review show "$c" 2>/dev/null | grep -qE "$mark"; then continue; fi
  echo "review: unreviewed $(git log -1 --format='%h %s' "$c")"
  bad=1
done < <(git rev-list --no-merges --since="$cutoff" HEAD)

touched=$( { git diff --name-only HEAD; git ls-files --others --exclude-standard; } | grep -E "$guarded" | sort -u)
if [ -n "$touched" ]; then
  echo "review: the uncommitted change touches WORKFLOW §3 paths; its commit needs a Reviewed-by line:"
  sed 's/^/review:   /' <<<"$touched"
fi

if [ "$bad" = 0 ]; then
  echo "review: marks ok"
else
  echo "review: marks MISSING (scripts/review-check.sh says how to add one)"
fi
exit "$bad"
