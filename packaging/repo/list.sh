#!/usr/bin/env bash
# Write the list of the files that n3xu5's apps get by themselves (docs/design/SWARM.md S-1): the name, the size, and the
# hash of each file and of each piece of 1 MiB. publish.sh signs it. crates/release reads it.
#
#   packaging/repo/list.sh <folder of one version, for example site/app/2027.1.6> <folder with 1.asc and 2.asc> <seconds that it is good>
set -euo pipefail
FILES="${1:?usage: list.sh <folder of one version> <folder with the public keys> <seconds>}"
KEYS="${2:?}" VALID="${3:?}"
sum() { sha256sum | cut -c1-64; }
join() { paste -sd, -; }
key() { awk 'BEGIN { ORS = "\\n" } { sub(/\r$/, "") } 1' "$KEYS/$1.asc"; }
now="$(date +%s)"
printf '{"number":%s,"until":%s,"version":"%s",\n"keys":["%s",\n"%s"],\n"files":[\n' \
  "$now" "$((now + VALID))" "$(basename "$FILES")" "$(key 1)" "$(key 2)"
for file in "$FILES"/n3xu5*; do
  pieces="$(split -b 1048576 --filter='sha256sum | cut -c1-64' "$file" | sed 's/.*/"&"/' | join)"
  [[ "$pieces" =~ ^\"[0-9a-f]{64}\"(,\"[0-9a-f]{64}\")*$ ]] || { echo "no hashes for $file" >&2; exit 1; }
  printf '{"name":"%s","size":%s,"sha256":"%s","pieces":[%s]}\n' "$(basename "$file")" "$(stat -c %s "$file")" "$(sum <"$file")" "$pieces"
done | sed '$!s/$/,/'
echo ']}'
