#!/usr/bin/env bash
# How far each pinned Craft app (static/office/MANIFEST.json) is behind its newest
# upstream release. Read-only: it changes nothing and downloads nothing.
# Pre-releases (rc, beta) are skipped; pass --pre to count them.
#
#   scripts/office-drift.sh          table of every app
#   scripts/office-drift.sh --behind only the apps with a newer release
#
# Bumping a pin is still scripts/fetch-office.sh <app> <version>, then a browser
# check (OFFICE.md §7), then the Wednesday deploy (RUNBOOK-weekly-deploy.md).
set -euo pipefail
cd "$(dirname "$0")/.."
command -v gh >/dev/null || { echo "office-drift: needs gh" >&2; exit 2; }
exec python3 -I - "$@" <<'EOF'
import json, subprocess, sys
pre = "--pre" in sys.argv
behind_only = "--behind" in sys.argv
apps = json.load(open("static/office/MANIFEST.json"))["apps"]
total = 0
def repo_of(app, pin):
    # The manifest's source is https://github.com/<owner>/<app>/releases/tag/v<version>.
    parts = pin.get("source", "").split("/")
    return f"{parts[3]}/{parts[4]}" if len(parts) > 4 and parts[2] == "github.com" else f"storytold/{app}"
print(f"{'app':14} {'pinned':10} {'newest':12} {'released':10} behind")
for app, pin in sorted(apps.items()):
    r = subprocess.run(
        ["gh", "release", "list", "-R", repo_of(app, pin), "-L", "60",
         "--json", "tagName,publishedAt,isPrerelease"],
        capture_output=True, text=True)
    if r.returncode:
        print(f"{app:14} {pin['version']:10} error: {r.stderr.strip()[:60]}")
        continue
    rels = [x for x in json.loads(r.stdout) if pre or not x["isPrerelease"]]
    tags = [x["tagName"].lstrip("v") for x in rels]
    if not tags:
        print(f"{app:14} {pin['version']:10} no releases")
        continue
    n = tags.index(pin["version"]) if pin["version"] in tags else None
    shown = str(n) if n is not None else ">60 or unlisted"
    total += n or 0
    if behind_only and n == 0:
        continue
    print(f"{app:14} {pin['version']:10} {tags[0]:12} {rels[0]['publishedAt'][:10]} {shown}")
print(f"releases behind, all apps: {total}")
EOF
