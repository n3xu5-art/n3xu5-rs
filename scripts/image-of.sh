#!/usr/bin/env bash
# The image GitHub built from a commit, as `ghcr.io/…/n3xu5d@sha256:…` (docs/design/BUILD-AWAY.md).
#
#   scripts/image-of.sh <commit>
#
# It is read from what the build itself stated, not from the package's tag, which could be moved.
set -euo pipefail
repo=n3xu5-art/n3xu5-rs
sha=${1:?usage: image-of.sh <commit>}
runs=$(gh api "repos/$repo/commits/$sha/check-runs?check_name=image&filter=all&per_page=100" --jq '
  [.check_runs[] | select(.app.slug == "github-actions" and .conclusion == "success")] | sort_by(-.id) | .[].id')
image=""
for run in $runs; do
  # A trial run on a pull request succeeds without publishing, so it states none.
  image=$(gh api "repos/$repo/check-runs/$run/annotations" --jq '.[] | select(.title == "n3xu5d image") | .message')
  [ -z "$image" ] || break
done
if ! [[ $image =~ ^ghcr\.io/n3xu5-art/n3xu5d@sha256:[0-9a-f]{64}$ ]]; then
  {
    echo "GitHub has no image of $sha. To have it made, once its checks have passed:"
    echo "  gh workflow run image.yml -R $repo --ref <the branch it's on>"
    echo "Or build it on this computer: BUILD=here deploy/redeploy.sh"
  } >&2
  exit 1
fi
echo "$image"
