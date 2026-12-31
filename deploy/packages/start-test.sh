#!/usr/bin/env bash
# start.sh against a pretend box on this computer: the real Caddy and Docker, with a pretend n3xu5d and pretend certificates.
# It breaks each step, and each time all must be as it was before. It needs Docker and port 443, and no container "caddy".
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
IMAGE="$(sed -n 's/^    image: //p' "$HERE/compose.yml")"
[[ -z "$(docker ps -aq --filter name='^(caddy|packages|n3xu5d)$')" ]] || { echo "this computer has a container with one of our names" >&2; exit 1; }
T="$(mktemp -d)"
finish() { docker rm -f caddy packages n3xu5d >/dev/null 2>&1 || true; docker network rm headscale-net >/dev/null 2>&1 || true; rm -rf -- "${T:?}"; }
trap finish EXIT
export T REAL_DOCKER REAL_CURL OPT="$T/opt" CURL_HOME="$T"
REAL_DOCKER="$(command -v docker)" REAL_CURL="$(command -v curl)"
mkdir -p "$T/bin" "$OPT"/{caddy,n3xu5d/data}
printf 'insecure\nnoproxy = "n3xu5.art"\n' >"$T/.curlrc"
cat >"$OPT/caddy/Caddyfile" <<'C'
{
	local_certs
}
n3xu5.art, sso.n3xu5.art, headscale.n3xu5.art {
	respond "a main site"
}
*.n3xu5.art {
	reverse_proxy n3xu5d:8080
}
https:// {
	tls {
		on_demand
	}
	reverse_proxy n3xu5d:8080
}
C
sed -i 's/local_certs/&\n\ton_demand_tls {\n\t\task http:\/\/n3xu5d:8080\/ask\n\t}/' "$OPT/caddy/Caddyfile"
members() { rm -f "$OPT/n3xu5d/data/n3xu5.db"*; python3 -c 'import os, sqlite3, sys
db = sqlite3.connect(sys.argv[1]); db.execute("PRAGMA journal_mode = WAL"); db.execute("CREATE TABLE users (handle TEXT)")
db.executemany("INSERT INTO users VALUES (?)", [(h,) for h in sys.argv[2:]]); db.commit(); os._exit(0)' "$OPT/n3xu5d/data/n3xu5.db" "$@"; }
members nova packages2

# ssh runs the command here. docker and curl can fail at one step, and then a person can also stop the script.
cat >"$T/bin/ssh" <<'S'
#!/bin/bash
exec bash -c "$2"
S
cat >"$T/bin/getent" <<'S'
#!/bin/bash
[[ "$FAIL" = dns ]] && echo "192.0.2.1 STREAM" || echo "9.247.136.78 STREAM"
S
cat >"$T/bin/docker" <<'S'
#!/bin/bash
case "$FAIL $*" in
  "compose compose version" | "up compose"*" up "* | "validate "*" validate "*) exit 1 ;;
  "reload "*" reload "*) [[ -e "$T/failed" ]] || { touch "$T/failed"; exit 1; } ;;
  "stop "*" reload "*) "$REAL_DOCKER" "$@"; kill -HUP "$PPID"; exit ;; # also while it puts all back
  "bad "*" reload "*) touch "$T/failed" ;;
  "container "*" wget "*) echo "wget: bad address" >&2; exit 1 ;;
esac
exec "$REAL_DOCKER" "$@"
S
cat >"$T/bin/curl" <<'S'
#!/bin/bash
case "$FAIL ${*: -1}" in
  "certificate https://packages."*) echo 000; exit 35 ;;
  "site https://sso."*) grep -q packages "$OPT/caddy/Caddyfile" && { echo 502; exit; } ;;
  "down https://sso."*) echo 502; exit ;;
  "bad https://sso."*) [[ ! -e "$T/failed" ]] || { echo 502; exit; } ;;
  "slow https://sso."*) grep -q packages "$OPT/caddy/Caddyfile" && [[ "$(wc -l <"$T/failed" 2>/dev/null || echo 0)" -lt 5 ]] && { echo >>"$T/failed"; echo 502; exit; } ;;
esac
exec "$REAL_CURL" "$@"
S
printf '#!/bin/bash\n' >"$T/bin/sleep" # nobody waits
chmod +x "$T/bin/"*
slow() { env PATH="${PATH#"$T/bin:"}" sleep "$1"; }

docker network create headscale-net >/dev/null
docker run -d --name n3xu5d --network headscale-net "$IMAGE" caddy respond --listen :8080 "a member's page" >/dev/null
docker run -d --name caddy --network headscale-net -p 127.0.0.1:443:443 -v "$OPT/caddy/Caddyfile:/etc/caddy/Caddyfile" "$IMAGE" >/dev/null
export PATH="$T/bin:$PATH" FAIL=""
page() { "$REAL_CURL" -s -m 5 --resolve "$1:443:127.0.0.1" "https://$1/${2:-}"; }
for _ in {1..30}; do [[ "$(page packages.n3xu5.art)" != "a member's page" ]] || break; slow 1; done
cp "$OPT/caddy/Caddyfile" "$T/before"

die() { echo "FAIL: $*"; cat "$T/out"; exit 1; }
start() { code=0; rm -f "$T/failed"; FAIL="${1:-}" "$HERE/start.sh" >"$T/out" 2>&1 || code=$?; }
as_before() { # <what failed>
  cmp "$T/before" "$OPT/caddy/Caddyfile" || die "$1: the Caddyfile changed"
  [[ -z "$(docker ps -aq --filter name='^packages$')" && ! -e "$OPT/packages" ]] || die "$1: the container or its folder stays"
  [[ "$(page sso.n3xu5.art)" = "a main site" ]] || die "$1: a main site is gone"
  [[ "$(page packages.n3xu5.art)" = "a member's page" ]] || die "$1: Caddy still has our block"
}
stops() { # <what fails> <words that it must say>
  start "$1"
  [[ "$code" != 0 ]] && grep -q "$2" "$T/out" && grep -q "^NOTHING CHANGED" "$T/out" && ! grep -q "^ON" "$T/out" || die "$1"
  as_before "$1"
}
stops dns "does not point to"
stops compose "no docker compose"
stops down "sso.n3xu5.art does not answer"
members nova Packages; stops "" "a member has the name packages"
rm "$OPT/n3xu5d/data/n3xu5.db"; stops "" "the list of members does not open"
members nova packages2
sed -i 's/a main site/another/' "$OPT/caddy/Caddyfile" # in a new file, which Caddy does not see
cp "$OPT/caddy/Caddyfile" "$T/new"
start; [[ "$code" != 0 ]] && grep -q "does not use the file" "$T/out" && cmp "$T/new" "$OPT/caddy/Caddyfile" || die "Caddy uses a different file"
cp "$T/before" "$OPT/caddy/Caddyfile"; docker restart caddy >/dev/null
for _ in {1..30}; do [[ "$(page sso.n3xu5.art)" != "a main site" ]] || break; slow 1; done
stops up ""
stops container "the container does not answer"
stops validate "the new Caddyfile is not good"
stops reload "Caddy did not take"
stops certificate "packages.n3xu5.art does not give our repository"
stops site "a site stopped"
stops stop ""
mkdir "$T/few"; ln -s /usr/bin/* "$T/few/"; rm "$T/few/rsync" "$T/few/flock"
PATH="$T/bin:$T/few" stops "" "the box does not have: flock rsync\."
exec 8<"$OPT/caddy/Caddyfile"; flock 8; stops "" "runs already"; exec 8<&-
for lines in 0 1 2 3; do # nobody reads the output from here on, as when the connection stops
  FAIL=certificate "$HERE/start.sh" 2>&1 | head -n "$lines" >"$T/out" || true
  as_before "no reader after $lines lines"
done
{ cat "$T/before"; printf 'https://packages.n3xu5.art {\n\trespond "a page"\n}\n'; } >"$OPT/caddy/Caddyfile"
docker exec caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile 2>/dev/null
start; [[ "$code" != 0 ]] && ! grep -q ^ON "$T/out" || die "a different block has our name"
cat "$T/before" >"$OPT/caddy/Caddyfile"
docker exec caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile 2>/dev/null
start bad; [[ "$code" != 0 && "$(tail -n1 "$T/out")" = BAD:* ]] && cmp "$T/before" "$OPT/caddy/Caddyfile" || die "Caddy does not come back"
docker rm -f packages >/dev/null; rm -r "$OPT/packages"

works() {
  [[ "$code" = 0 && "$(tail -n1 "$T/out")" = "ON: https://packages.n3xu5.art answers"* ]] || die "$1"
  [[ "$(grep -c '^packages.n3xu5.art {' "$OPT/caddy/Caddyfile")" = 1 ]] || die "$1: one block"
  [[ "$(page packages.n3xu5.art index.html)" = hello && "$(page sso.n3xu5.art)" = "a main site" && "$(page nova.n3xu5.art)" = "a member's page" ]] || die "$1: the sites"
}
mkdir -p "$T/site"
start slow; [[ "$code" = 0 ]] || die "a good start, with a site that needs a moment"
echo hello >"$OPT/packages/site/index.html"; chmod -R a+rX "$T" "$OPT/packages"
works "a good start"
ls "$OPT"/caddy/Caddyfile.before-packages-* | tail -n1 | xargs cmp "$T/before" || die "the copy of the Caddyfile"
start; works "a second time"
start container; [[ "$code" != 0 && "$(tail -n1 "$T/out")" = STOPPED:* ]] || die "a second time, with a fault"
[[ "$(page packages.n3xu5.art index.html)" = hello ]] || die "a fault the second time stops a repository that is on"
echo "start.sh: ok"
