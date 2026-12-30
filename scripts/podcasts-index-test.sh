#!/usr/bin/env bash
# deploy/podcasts-index.sh with a pretend network and a pretend docker: what it asks for, that nothing of
# its work stays behind, and that a failure keeps the old index and tells the operator which step it was.
set -euo pipefail
cd "$(dirname "$0")/.."
t=$(mktemp -d)
trap 'rm -rf -- "${t:?}"' EXIT
mkdir -p "$t/bin" "$t/root/data" "$t/src"
echo "their file" >"$t/src/podcastindex_feeds.db"
tar -C "$t/src" -czf "$t/theirs.tgz" ./podcastindex_feeds.db

cat >"$t/bin/curl" <<'S'
#!/bin/sh
case "$*" in *ntfy*) echo "$*" >>"$T/told"; exit 0 ;; esac
[ "$FAIL" = net ] && exit 22
while [ "$1" != -o ]; do shift; done
cp "$T/theirs.tgz" "$2"
S
# The command of the container, run here with /work in its place.
cat >"$t/bin/docker" <<'S'
#!/bin/bash
echo "$*" >"$T/docker"
work=$ROOT/data/podcasts
eval "$(printf '%s' "${@: -1}" | sed "s#/work#$work#g")"
S
cat >"$t/bin/n3x" <<'S'
#!/bin/bash
[ "$FAIL" = build ] && { echo half >"$ROOT/data/podcasts/index.new"; exit 2; }
cp "$ROOT/data/podcasts/feeds.db" "$ROOT/data/podcasts/index.db"
S
cat >"$t/bin/install" <<'S'
#!/bin/bash
mkdir -p "${@: -1}"
S
cat >"$t/bin/df" <<'S'
#!/bin/sh
echo Avail; [ "$FAIL" = disk ] && echo 1000 || echo 99000000000
S
printf '#!/bin/sh\n' >"$t/bin/chown"
chmod +x "$t"/bin/*
echo NTFY_URL=https://ntfy.example/x >"$t/ntfy.env"
export T="$t" ROOT="$t/root" PATH="$t/bin:$PATH" NTFY_ENV="$t/ntfy.env" BACKUP_LOCK="$t/lock"

run() { FAIL=$1 deploy/podcasts-index.sh >"$t/out" 2>&1; }
left() { find "$ROOT/data/podcasts" -mindepth 1 -printf '%f '; }

run none || { cat "$t/out"; exit 1; }
[ "$(cat "$ROOT/data/podcasts/index.db")" = "their file" ]
[ "$(left)" = "index.db " ]
[ ! -e "$t/told" ]
for need in "--network none" "--read-only" "--cap-drop ALL" "-v $ROOT/data/podcasts:/work"; do
  grep -qF -- "$need" "$t/docker" || { echo "the container has no $need"; exit 1; }
done
[ "$(grep -o -- '-v ' "$t/docker" | wc -l)" = 1 ]

for fail in "net:to get the file" "disk:to find 12 GiB of free disk" "build:to read the file"; do
  rm -f "$t/told"
  if run "${fail%%:*}"; then echo "${fail%%:*} did not fail"; exit 1; fi
  grep -qF "${fail#*:}" "$t/told" || { echo "${fail%%:*} said:"; cat "$t/told" "$t/out"; exit 1; }
  [ "$(cat "$ROOT/data/podcasts/index.db")" = "their file" ]
  [ "$(left)" = "index.db " ] || { left; exit 1; }
done
echo "ok: podcasts-index.sh"
