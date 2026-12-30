#!/usr/bin/env bash
# deploy/podcasts-index.sh with a pretend network and a pretend docker, which runs the container's own
# command here: what it asks for, that nothing of its work stays behind, and that a failure keeps the
# old index and tells the operator which step it was.
set -euo pipefail
cd "$(dirname "$0")/.."
t=$(mktemp -d)
trap 'rm -rf -- "${t:?}"' EXIT
mkdir -p "$t/bin" "$t/root/data" "$t/src" "$t/locks"
head -c 300000 /dev/urandom >"$t/src/podcastindex_feeds.db"
echo "of a Mac" >"$t/src/._podcastindex_feeds.db"
tar -C "$t/src" -czf "$t/theirs.tgz" ./._podcastindex_feeds.db ./podcastindex_feeds.db

cat >"$t/bin/curl" <<'S'
#!/bin/bash
case "$*" in *ntfy*) echo "$*" >>"$T/told"; exit 0 ;; esac
echo "$* limit=$(ulimit -f)" >"$T/curl"
[ "$FAIL" = net ] && exit 22
[ "$FAIL" = slow ] && { echo $$ >"$T/slow"; exec sleep 30; }
while [ "$1" != -o ]; do shift; done
if [ "$FAIL" = cut ]; then head -c 200000 "$T/theirs.tgz" >"$2"; else cp "$T/theirs.tgz" "$2"; fi
S
cat >"$t/bin/docker" <<'S'
#!/bin/bash
[ "$1" = rm ] && { echo rm >>"$T/docker-rm"; exit 0; }
echo "$*" >"$T/docker"
while [ "$1" != --entrypoint ]; do shift; done
run=("$2" "${@:4}") last=$((${#@} - 3))
run[last]=$(printf '%s' "${run[last]}" | sed "s#/in/#$WORK/#g; s#/unpacked/#$WORK/unpacked/#g; s#/podcasts/#$ROOT/data/podcasts/#g")
"${run[@]}"
S
cat >"$t/bin/n3x" <<'S'
#!/bin/bash
[ "$FAIL" = build ] && exit 2
cp "$4" "$6"
S
# The owner 10001 needs root.
cat >"$t/bin/install" <<'S'
#!/bin/bash
echo "$*" >>"$T/install"
mkdir -p "${@: -1}"
S
cat >"$t/bin/df" <<'S'
#!/bin/sh
echo Avail; [ "$FAIL" = disk ] && echo 16000000000 || echo 17000000000
S
printf '#!/bin/sh\nexit 9\n' >"$t/bin/chown"
chmod +x "$t"/bin/*
echo NTFY_URL=https://ntfy.example/x >"$t/ntfy.env"
export T="$t" ROOT="$t/root" WORK="$t/work" LOCKS="$t/locks" PATH="$t/bin:$PATH" NTFY_ENV="$t/ntfy.env"
index=$ROOT/data/podcasts/index.db

no() { echo "podcasts-index: $*"; cat "$t/out" "$t/told" 2>/dev/null; exit 1; }
run() { rm -f "$t/told"; FAIL=$1 deploy/podcasts-index.sh >"$t/out" 2>&1; }
# The index is theirs, whole, and nothing else is left.
good() {
  cmp -s "$index" "$t/src/podcastindex_feeds.db" || no "$1: the index is not the right one"
  [ -z "$(find "$WORK" -type f)" ] || no "$1: left $(find "$WORK" -type f)"
  [ "$(find "$ROOT/data/podcasts" -mindepth 1 | wc -l)" = 1 ] || no "$1: more than the index is there"
}
fails() { # <fault> <what the operator reads>
  run "$1" && no "$1 did not fail"
  grep -qF "failed at this step: $2" "$t/told" || no "$1: not told"
}

# The folder is made by hand, and a link in its place is refused.
fails none "to find the folder"
ln -s "$t/src" "$ROOT/data/podcasts"
fails none "to find the folder"
rm "$ROOT/data/podcasts"
mkdir "$ROOT/data/podcasts"

run none || no "a good run failed"
good "a good run"
[ ! -e "$t/told" ] || no "told about a good run"
for need in "--network none" "--read-only" "--cap-drop ALL" "no-new-privileges" "--memory 1g" "feeds.db.tgz:ro" \
  "-k 10 7200 bash -euo pipefail" "head -c 7516192768" "--max-bytes 1073741824 --min-free 3221225472"; do
  grep -qF -- "$need" "$t/docker" || no "the container has no $need"
done
[ "$(grep -o -- ' -v ' "$t/docker" | wc -l)" = 3 ] || no "the container sees other folders"
for need in "--proto =https" "--max-filesize 3221225472" "--retry-max-time" "limit=3145728"; do
  grep -qF -- "$need" "$t/curl" || no "curl has no $need"
done
if grep -qF "$ROOT/data" "$t/install"; then no "root makes something in the server's folder"; fi

fails net "to get the file"; good net
fails disk "to find 15 GiB of free disk"; good disk
fails cut "to read the file"; good cut
fails build "to read the file"; good build

# Another run is refused and leaves the files of the first one alone. A stop cleans up and is told.
(FAIL=slow exec deploy/podcasts-index.sh >"$t/first" 2>&1) &
first=$!
for _ in $(seq 100); do [ -s "$t/slow" ] && break; sleep 0.1; done
echo half >"$WORK/feeds.db.tgz"
fails none "to be the only one"
[ -e "$WORK/feeds.db.tgz" ] || no "the second run removed the file of the first"
# A backup can start while this runs.
flock -n "$LOCKS/n3xu5d-backup.lock" true || no "the lock of the backup is held"
rm -f "$t/told"
kill -TERM "$first" "$(cat "$t/slow")" # systemd sends it to all of them
wait "$first" && no "a stopped run says that it is good"
grep -qF "to get the file" "$t/told" || no "a stop is not told"
good "a stop"

# It waits for a backup that runs.
flock "$LOCKS/n3xu5d-backup.lock" sh -c "sleep 1; touch '$t/backup'" &
sleep 0.2
run none || no "a run after a backup failed"
wait
[ "$t/curl" -nt "$t/backup" ] || no "it did not wait for the backup"
good "after a backup"
echo "ok: podcasts-index.sh"
