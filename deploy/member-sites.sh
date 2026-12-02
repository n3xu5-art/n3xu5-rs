#!/usr/bin/env bash
# Serve members' pages at <handle>.n3xu5.art: Caddy with a wildcard certificate, and n3xu5d's
# user_pages switched on. Run from the laptop, in the repo.
#
#   deploy/member-sites.sh build   build the Caddy image on the box. Live is untouched.
#   deploy/member-sites.sh go      swap Caddy, get the certificate, turn on user_pages. Stops first
#                                  unless /opt/caddy/cloudflare.env holds the token. Puts Caddy back
#                                  by itself if the new one doesn't answer.
#   deploy/member-sites.sh dns     Nova: point *.n3xu5.art at the box. Do this after go.
#   deploy/member-sites.sh sites   member sites (MEMBER-SITES §2, RS-124): a DNS-01 wildcard for
#                                  *.drafts.n3xu5.art, and on-demand certificates for
#                                  <name>.<handle>.n3xu5.art that n3xu5d's /tls/ask says are live.
#                                  A graceful reload; puts the old Caddyfile back by itself if
#                                  n3xu5.art, sso or headscale stop answering. Needs the deploy
#                                  that has /tls/ask (66b1ac8 or later) live first. DNS needs no
#                                  change: *.n3xu5.art already answers for the deeper names.
#
# The token belongs to Caddy alone: Cloudflare, DNS edit, this zone only.
set -Eeuo pipefail
umask 077
cd "$(dirname "$0")/.."
VPS=n3xu5-box
IP=9.247.136.78
APEX=n3xu5.art
TOKEN=$HOME/.config/n3xu5/cloudflare-dns.token
API=https://api.cloudflare.com/client/v4
cmd=${1:?usage: $0 build|go|dns|sites}

cf() { # method path [json]
  local h; h=$(mktemp); chmod 600 "$h"
  printf 'Authorization: Bearer %s\n' "$(cat "$TOKEN")" >"$h"
  curl -s -H @"$h" -H 'Content-Type: application/json' -X "$1" "$API$2" ${3:+-d "$3"}
  shred -u "$h"
}

case $cmd in
build)
  ssh "$VPS" bash -s <<'REMOTE'
set -Eeuo pipefail
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
cat >"$d/Dockerfile" <<'DOCKER'
FROM caddy:2.11.8-builder AS build
RUN xcaddy build v2.11.8 --with github.com/caddy-dns/cloudflare
FROM caddy:2.11.8-alpine
COPY --from=build /usr/bin/caddy /usr/bin/caddy
DOCKER
docker build -q -t localhost/caddy:cloudflare "$d"
docker run --rm localhost/caddy:cloudflare caddy list-modules | grep dns.providers.cloudflare
REMOTE
  ;;
go)
  ssh "$VPS" bash -s <<'REMOTE'
set -Eeuo pipefail
ENVF=/opt/caddy/cloudflare.env
FILE=/opt/caddy/Caddyfile
CFG=/opt/n3xu5d/config.toml
fail() { echo "FAIL: $*" >&2; exit 1; }
[ -s "$ENVF" ] || fail "no token at $ENVF"
grep -q '^CLOUDFLARE_API_TOKEN=.' "$ENVF" || fail "$ENVF needs CLOUDFLARE_API_TOKEN=..."
chmod 600 "$ENVF"
stamp=$(date -u +%Y%m%dT%H%M%SZ)
cp -p "$FILE" "$FILE.before-$stamp"
cp -p "$CFG" "$CFG.before-$stamp"
if ! grep -q '^\*\.n3xu5\.art {' "$FILE"; then
  cat >>"$FILE" <<'SITE'

# Members' pages. Named sites above win over this one.
*.n3xu5.art {
	tls {
		dns cloudflare {env.CLOUDFLARE_API_TOKEN}
	}
	encode zstd gzip
	reverse_proxy n3xu5d:8080
}
SITE
fi
start() { # image [env file]
  docker rm -f caddy >/dev/null 2>&1 || true
  docker run -d --name caddy --restart unless-stopped --log-opt max-size=5m --log-opt max-file=2 --network headscale-net \
    -p 80:80 -p 443:443 -p 443:443/udp \
    -v /opt/caddy/Caddyfile:/etc/caddy/Caddyfile -v /opt/caddy/data:/data -v /opt/caddy/config:/config \
    ${2:+--env-file "$2"} "$1" >/dev/null
}
answers() { curl -s -o /dev/null -m 5 -w '%{http_code}' --resolve "$1:443:127.0.0.1" "https://$1/" | grep -q '^[23]'; }
old=$(docker inspect caddy -f '{{.Config.Image}}')
docker run --rm --env-file "$ENVF" -v "$FILE:/etc/caddy/Caddyfile:ro" localhost/caddy:cloudflare \
  caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile 2>&1 | tail -1 | cut -c1-100
docker tag "$old" localhost/caddy:before-wildcard
start localhost/caddy:cloudflare "$ENVF"
ok=""
for _ in $(seq 1 30); do
  answers n3xu5.art && answers sso.n3xu5.art && answers headscale.n3xu5.art && { ok=1; break; }
  sleep 1
done
if [ -z "$ok" ]; then
  docker logs caddy 2>&1 | tail -8 | cut -c1-200
  cp -p "$FILE.before-$stamp" "$FILE"
  start localhost/caddy:before-wildcard
  fail "the new Caddy didn't answer; the old one is back"
fi
echo "Caddy swapped"
for _ in $(seq 1 90); do
  docker logs caddy 2>&1 | grep -q '"identifier":"\*.n3xu5.art".*certificate obtained successfully\|"msg":"certificate obtained successfully","identifier":"\*.n3xu5.art"' && { echo "wildcard certificate obtained"; break; }
  sleep 2
done
if ! grep -q '^user_pages = true' "$CFG"; then
  python3 -I - "$CFG" <<'PY'
import sys
path = sys.argv[1]
s = open(path).read()
a = 'sso_client = "n3xu5-apex"\n'
assert s.count(a) == 1
open(path, "w").write(s.replace(a, a + "user_pages = true\n"))
PY
  docker restart n3xu5d >/dev/null
fi
echo "user_pages on"
REMOTE
  ;;
dns)
  z=$(cf GET "/zones?name=$APEX" | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"][0]["id"])')
  id=$(cf GET "/zones/$z/dns_records?type=A&name=*.$APEX" | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"][0]["id"])')
  cf PUT "/zones/$z/dns_records/$id" "{\"type\":\"A\",\"name\":\"*.$APEX\",\"content\":\"$IP\",\"ttl\":1,\"proxied\":false}" \
    | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["success"], d; print("DNS:", d["result"]["name"], d["result"]["content"])'
  ;;
sites)
  ssh "$VPS" bash -s <<'REMOTE'
set -Eeuo pipefail
FILE=/opt/caddy/Caddyfile
ENVF=/opt/caddy/cloudflare.env
fail() { echo "FAIL: $*" >&2; exit 1; }
[ -s "$ENVF" ] || fail "no token at $ENVF (run 'go' first)"
# Ask the way Caddy will: from the caddy container, over the Docker network, by the name in
# tls_ask_hosts. n3xu5d's image (debian slim) has no wget; Caddy's (Alpine) has busybox's. An
# unknown name is a 404, so a 404 means Caddy can reach the endpoint. Nothing here identifies the
# build: check /sites answers (not 404) from outside first, which shipped with 66b1ac8's round.
# wget exits 1 on a 404, which pipefail would turn into a failed pipe; take its output, not its code.
ask=$(docker exec caddy wget -q -O /dev/null -S 'http://n3xu5d:8080/tls/ask?domain=x.y.n3xu5.art' 2>&1 || true)
case $ask in
  *' 404'*) ;;
  *) printf '%s\n' "$ask" | tail -3 >&2
     fail "caddy can't reach n3xu5d's /tls/ask (is the 66b1ac8-or-later build live, and is caddy on n3xu5d's network?)" ;;
esac
stamp=$(date -u +%Y%m%dT%H%M%SZ)
cp -p "$FILE" "$FILE.before-sites-$stamp"
python3 -I - "$FILE" <<'PY'
import sys
path = sys.argv[1]
s = open(path).read()
ask = "\ton_demand_tls {\n\t\task http://n3xu5d:8080/tls/ask\n\t}\n"
if "on_demand_tls" not in s:
    lines = s.split("\n")
    first = next((i for i, l in enumerate(lines) if l.strip() and not l.strip().startswith("#")), None)
    if first is not None and lines[first].strip() == "{":
        lines.insert(first + 1, ask.rstrip("\n"))
        s = "\n".join(lines)
    else:
        s = "{\n" + ask + "}\n\n" + s
if "*.drafts.n3xu5.art {" not in s:
    s += """
# Member sites' drafts (MEMBER-SITES.md §2): one DNS-01 wildcard, so no draft's name reaches a
# certificate log.
*.drafts.n3xu5.art {
\ttls {
\t\tdns cloudflare {env.CLOUDFLARE_API_TOKEN}
\t}
\tencode zstd gzip
\treverse_proxy n3xu5d:8080
}

# Member sites live at <name>.<handle>.n3xu5.art: a certificate each, only for a name n3xu5d's
# /tls/ask says is a live, unheld site. Named sites above win over this catch-all.
https:// {
\ttls {
\t\ton_demand
\t}
\tencode zstd gzip
\treverse_proxy n3xu5d:8080
}
"""
open(path, "w").write(s)
PY
put_back() {
  cp -p "$FILE.before-sites-$stamp" "$FILE"
  docker exec caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null 2>&1 || true
}
docker run --rm --env-file "$ENVF" -v "$FILE:/etc/caddy/Caddyfile:ro" localhost/caddy:cloudflare \
  caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null 2>&1 \
  || { put_back; fail "the new Caddyfile doesn't validate; the old one is back"; }
docker exec caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null 2>&1 \
  || { put_back; fail "Caddy refused the reload; it kept the old config, and the old file is back"; }
answers() { curl -s -o /dev/null -m 5 -w '%{http_code}' --resolve "$1:443:127.0.0.1" "https://$1/" | grep -q '^[234]'; }
ok=""
for _ in $(seq 1 20); do
  answers n3xu5.art && answers sso.n3xu5.art && answers headscale.n3xu5.art && { ok=1; break; }
  sleep 1
done
[ -n "$ok" ] || { put_back; fail "a main site stopped answering; the old Caddyfile is back"; }
echo "Caddy reloaded with member sites"
probe=aaaaaaaaaaaaaaaaaaaaaaaaaa.drafts.n3xu5.art
for _ in $(seq 1 90); do
  code=$(curl -s -o /dev/null -m 5 -w '%{http_code}' --resolve "$probe:443:127.0.0.1" "https://$probe/" || true)
  [ "$code" = 404 ] && { echo "drafts wildcard certificate in place (an unknown draft is n3xu5d's 404)"; exit 0; }
  sleep 2
done
echo "WARN: the drafts certificate isn't there yet; Caddy keeps trying. Check: docker logs caddy 2>&1 | grep drafts | tail" >&2
REMOTE
  ;;
*) echo "usage: $0 build|go|dns|sites" >&2; exit 2 ;;
esac
