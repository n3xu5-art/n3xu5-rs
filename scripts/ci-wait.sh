#!/usr/bin/env bash
# Wait for CI on one exact commit and say whether it is green. For agents that would otherwise stop
# and come back: one call blocks until every check on the commit has finished, or until --timeout.
#
#   scripts/ci-wait.sh <PR number | commit SHA> [--repo owner/name] [--timeout SECONDS] [--interval SECONDS]
#
# Given a PR number it checks the PR's current head commit, and prints that SHA first: merge only
# that SHA (the merge API's `sha` field), so a push that lands while you wait can't ride along.
# It counts every check run and commit status on the commit, the newest of each name. It uses only
# `gh api` REST calls, which work in cloud sessions where `gh pr checks` (GraphQL) is refused.
#
# Exit codes:
#   0  every check finished and passed (success, skipped or neutral)
#   1  a check failed, was cancelled or timed out on GitHub's side (each is listed)
#   2  still running when --timeout ran out: call it again
#   3  no check appeared within 3 minutes of starting (is CI set up for this branch?)
#   4  usage or API error
# The default timeout (540 s) fits inside a 10-minute tool call; CI here takes about 5 to 12 minutes.
set -euo pipefail

target="" repo="" timeout=540 interval=30
while [ $# -gt 0 ]; do
  case "$1" in
    --repo) repo="$2"; shift 2 ;;
    --timeout) timeout="$2"; shift 2 ;;
    --interval) interval="$2"; shift 2 ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    *) target="$1"; shift ;;
  esac
done
[ -n "$target" ] || { echo "usage: $0 <PR number | commit SHA> [--repo owner/name] [--timeout s]" >&2; exit 4; }
if [ -z "$repo" ]; then
  url=$(git remote get-url origin 2>/dev/null || true)
  repo=$(printf '%s' "$url" | sed -E 's#^(https://[^/]+/|git@[^:]+:)##; s#\.git$##')
fi
[ -n "$repo" ] || { echo "ci-wait: can't tell the repository; pass --repo owner/name" >&2; exit 4; }

if [[ "$target" =~ ^[0-9]+$ ]]; then
  sha=$(gh api "repos/$repo/pulls/$target" --jq .head.sha) || exit 4
  echo "ci-wait: $repo PR #$target head $sha"
else
  sha=$(gh api "repos/$repo/commits/$target" --jq .sha) || exit 4
  echo "ci-wait: $repo commit $sha"
fi

start=$(date +%s)
while :; do
  # Newest check run of each name (a rerun or an `edited` description makes a second one), then
  # commit statuses (newest first from the API, so the first of each context is current).
  runs=$(gh api "repos/$repo/commits/$sha/check-runs?per_page=100" \
    --jq '.check_runs | group_by(.name) | map(max_by(.id)) | .[] | "\(.name)\t\(.status)\t\(.conclusion // "")"') || exit 4
  stats=$(gh api "repos/$repo/commits/$sha/statuses?per_page=100" \
    --jq 'unique_by(.context) | .[] | "\(.context)\t\(if .state == "pending" then "in_progress" else "completed" end)\t\(.state)"') || exit 4
  # A workflow that has been triggered but hasn't created its jobs yet shows only as a check suite;
  # count those as still running so a fast check can't read as "all green" on its own.
  suites=$(gh api "repos/$repo/commits/$sha/check-suites?per_page=100" \
    --jq '.check_suites[] | select(.app.slug == "github-actions" and .status != "completed" and .latest_check_runs_count == 0) | "workflow \(.id) (not started)\tqueued\t"') || exit 4
  all=$(printf '%s\n%s\n%s\n' "$runs" "$stats" "$suites" | grep -v '^$' || true)
  now=$(date +%s); waited=$((now - start))

  if [ -z "$all" ]; then
    if [ "$waited" -ge 180 ]; then echo "ci-wait: no checks on $sha after ${waited}s"; exit 3; fi
  else
    pending=$(printf '%s\n' "$all" | awk -F'\t' '$2 != "completed"' || true)
    if [ -z "$pending" ]; then
      bad=$(printf '%s\n' "$all" | awk -F'\t' '$3 !~ /^(success|skipped|neutral)$/' || true)
      printf '%s\n' "$all" | awk -F'\t' '{ printf "  %-60s %s\n", $1, $3 }'
      if [ -n "$bad" ]; then echo "ci-wait: NOT GREEN on $sha"; exit 1; fi
      echo "ci-wait: GREEN on $sha"; exit 0
    fi
  fi
  if [ "$waited" -ge "$timeout" ]; then
    printf '%s\n' "${pending:-}" | awk -F'\t' 'NF { printf "  still running: %s\n", $1 }'
    echo "ci-wait: still running after ${waited}s; run it again"; exit 2
  fi
  sleep "$interval"
done
