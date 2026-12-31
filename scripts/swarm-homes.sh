#!/usr/bin/env bash
# The swarm between two homes with routers, on one computer: the real programs, and a record of each packet
# (docs/design/SWARM.md S-3 to S-5). It uses network namespaces, so it needs root. It touches nothing
# outside them but /etc/netns, where `ip` finds the name server of each one, and cleans that at the end.
#
#   scripts/swarm-homes.sh [folder with n3xu5-swarm and n3xu5-meet, target/debug if not given]
#
#      server 11.0.0.1      router A 11.0.0.2 ── home A 192.168.1.10 (the node), a printer 192.168.1.20
#            └── internet ──router B 11.0.0.3 ── home B 192.168.1.10 (wants a file)
#                           vpn      11.0.0.4 ── home A 10.8.0.2
#
# The two homes have the same private addresses, as in life. The routers let in only answers.
# Needs: ip, nft, ping, tcpdump, gpg, jq, openssl, python3, xxd.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$(cd "${1:-$ROOT/target/debug}" && pwd)"
[[ "$(id -u)" = 0 ]] || { echo "this needs root, for network namespaces" >&2; exit 1; }
T="$(mktemp -d)"
P="n3sw$$"
finish() {
  for n in $(ip netns list | awk -v p="$P-" 'index($1, p) == 1 { print $1 }'); do
    ip netns pids "$n" | xargs -r kill -9 2>/dev/null || true
    ip netns del "$n"
    rm -rf -- "/etc/netns/${n:?}"
  done
  rm -rf -- "${T:?}"
}
trap finish EXIT
die() { echo "FAIL: $*" >&2; tail -n 20 "$T"/*.log >&2 || true; exit 1; }
in_() { ip netns exec "$P-$1" "${@:2}"; }
until_() { # <what> <command…>
  local what="$1"; shift
  for _ in {1..100}; do ! "$@" >/dev/null 2>&1 || return 0; sleep 0.1; done
  die "not in 10 seconds: $what"
}

# ── the network ──
for n in net server ra rb vpn a b; do ip netns add "$P-$n"; in_ "$n" ip link set lo up; done
in_ net ip link add br0 type bridge
in_ net ip link set br0 up
wire() { # <namespace> <name> <address> <namespace> <name> [address]
  ip -n "$P-$1" link add "$2" type veth peer name "$5" netns "$P-$4"
  [[ -z "$3" ]] || in_ "$1" ip addr add "$3" dev "$2"
  [[ -z "${6:-}" ]] || in_ "$4" ip addr add "$6" dev "$5"
  in_ "$1" ip link set "$2" up; in_ "$4" ip link set "$5" up
}
i=0
for n in server ra rb vpn; do i=$((i + 1)); wire "$n" wan "11.0.0.$i/24" net "$n"; in_ net ip link set "$n" master br0; done
router() { # <namespace>
  in_ "$1" sysctl -qw net.ipv4.ip_forward=1
  in_ "$1" nft add table ip nat
  in_ "$1" nft 'add chain ip nat post { type nat hook postrouting priority 100; }'
  in_ "$1" nft add rule ip nat post oifname wan masquerade
  in_ "$1" nft 'add chain ip nat door { type filter hook forward priority 0; }'
  in_ "$1" nft add rule ip nat door iifname wan ct state != '{ established, related }' drop
  # A home router drops these without a word. If it does not, the first knock takes the port, and Linux gives the home
  # another one for its answer: then no two homes can meet.
  in_ "$1" nft 'add chain ip nat self { type filter hook input priority 0; }'
  in_ "$1" nft add rule ip nat self iifname wan ct state != '{ established, related }' drop
}
for r in ra rb vpn; do router "$r"; done
wire a wlan0 192.168.1.10/24 ra lan 192.168.1.1/24
wire b wlan0 192.168.1.10/24 rb lan 192.168.1.1/24
wire a vpn0 10.8.0.2/24 vpn tun 10.8.0.1/24
in_ a ip link set vpn0 down
for h in a b; do in_ "$h" ip route add default via 192.168.1.1; in_ "$h" ping -qc1 -W2 11.0.0.1 >/dev/null || die "home $h has no internet"; done

# ── our server: a signed list, two files, the meeting point ──
mkdir -p "$T"/{gpg,keys,site/app/2027.1.6,meet,a,b}
for h in a b; do mkdir -p "/etc/netns/$P-$h"; echo "nameserver 11.0.0.1" >"/etc/netns/$P-$h/resolv.conf"; done
mkdir "$T"/{a,b}/work
chmod 700 "$T/gpg" "$T/a" "$T/b"
export GNUPGHOME="$T/gpg"
for n in 1 2; do
  gpg --batch --quiet --passphrase= --quick-gen-key "$n" ed25519 cert,sign never 2>/dev/null
  gpg --armor --export "$n" >"$T/keys/$n.asc"
done
FILE=n3xu5-macos.dmg
head -c 9000000 /dev/urandom >"$T/site/app/2027.1.6/$FILE"
"$ROOT/packaging/repo/list.sh" "$T/site/app/2027.1.6" "$T/keys" 9000 >"$T/list"
gpg --batch --quiet --passphrase= --local-user 1 -o "$T/site/app/list.asc" --clearsign "$T/list"
gpgconf --kill all
cat >"$T/server.py" <<'S'
import http.server, os, re, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = sys.argv[1] + self.path
        if ".." in path or not os.path.isfile(path):
            return self.send_error(404)
        all, r = open(path, "rb").read(), re.match(r"bytes=(\d+)-(\d+)", self.headers.get("Range", ""))
        body = all[int(r[1]):int(r[2]) + 1] if r else all
        self.send_response(206 if r else 200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, form, *a):
        print(self.client_address[0], self.headers.get("Range", "-"), self.path, flush=True)
http.server.ThreadingHTTPServer(("11.0.0.1", 80), H).serve_forever()
S
cat >"$T/names.py" <<'S'
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.bind(("11.0.0.1", 53))
while True:
    q, who = s.recvfrom(512)
    end = q.index(0, 12) + 5
    a = b"\xc0\x0c\0\1\0\1\0\0\0\0\0\4\x0b\0\0\1" if q[end - 3] == 1 else b""  # only IPv4: 11.0.0.1, for no time
    s.sendto(q[:2] + b"\x81\x80\0\1\0" + bytes([len(a) > 0]) + b"\0\0\0\0" + q[12:end] + a, who)
S
in_ server python3 -I "$T/names.py" >"$T/names.log" 2>&1 &
in_ server python3 -I "$T/server.py" "$T/site" >"$T/files.log" 2>&1 &
SERVER=$!
head -c 32 /dev/urandom >"$T/meet/pass-key"
: >"$T/meet/refuse"
in_ server "$BIN/n3xu5-meet" 11.0.0.1:4443 "$T/meet" >"$T/meet.log" 2>&1 &
until_ "the meeting point is ready" grep -q "Its name" "$T/meet.log"
MEET="$(sed -n 's/.*Its name: //p' "$T/meet.log")"
day=$(($(date +%s) / 86400))
mac="$(printf 'n3xu5 member pass %s' "$day" | openssl dgst -sha256 -mac HMAC -macopt "hexkey:$(xxd -p -c64 "$T/meet/pass-key")" | sed 's/.*= //')"
PASS="{\"pass\":\"$day.$mac\",\"meet\":{\"at\":\"11.0.0.1:4443\",\"id\":\"$MEET\"}}"

# ── the homes ──
home() { # <a or b> <command…>
  in_ "$1" env -i PATH="$PATH" HOME="$T/$1" N3XU5_SWARM_FOLDER="$T/$1" N3XU5_FILES=http://files.example "$BIN/n3xu5-swarm" "${@:2}"
}
mkfifo "$T/app" "$T/open"
exec 8<>"$T/open"
get() { home b get "$FILE" <&8; } # an app keeps the input open
network() { home "$1" look | sed -n 's/^ *id: "\(.*\)",/\1/p'; }
choose() { # <a or b> <network> <the switch>: what the window writes
  echo "{\"$3\":true,\"speed\":80000,\"networks\":[{\"id\":\"$2\",\"name\":\"x\"}]}" >"$T/$1/settings.json"
}
for h in a b; do
  jq -n --rawfile a "$T/keys/1.asc" --rawfile b "$T/keys/2.asc" \
    --argjson built "$(for k in 1 2; do gpg --show-keys --with-colons "$ROOT/packaging/repo/keys/stable/$k.asc" 2>/dev/null | awk -F: '$1 == "fpr" { print $10; exit }'; done | jq -R . | jq -s .)" \
    '{number: 0, until: 0, keys: [$a, $b], built: $built}' >"$T/$h/work/trust.json"
done
record() { in_ a tcpdump -i "$1" -nn -U -w "$T/$2.pcap" 2>"$T/tcpdump-$2.log" 7>&- & until_ "the record starts" grep -q listening "$T/tcpdump-$2.log"; }
hosts() { sleep 0.3; tcpdump -r "$T/$1.pcap" -nn ip 2>/dev/null | sed -E 's/^[^ ]+ IP ([0-9.]+) > ([0-9.]+):.*/\1\n\2/' | cut -d. -f1-4 | sort -u | xargs; }
waits() { grep -q "\"waits\":$1" "$T/a/status.json"; }
workers() { in_ a pgrep -f "^n3xu5-swarm work" >/dev/null; }
no_workers() { ! workers; }

echo "── nothing is on at the start"
[[ -n "$(network a)" && "$(network a)" != "$(network b)" ]] || die "two homes are one network"
record wlan0 quiet
home a stay <"$T/app" >"$T/a.log" 2>&1 &
exec 7>"$T/app"
echo "$PASS" >&7
sleep 2
[[ -z "$(hosts quiet)" ]] || die "a packet before the owner turned it on: $(hosts quiet)"
[[ "$(ls "$T/a" "$T/a/work" | xargs)" = "$T/a: work $T/a/work: trust.json" ]] || die "it wrote something before the owner turned it on: $(ls "$T/a")"

echo "── a file goes from home A to home B"
record wlan0 home
choose a "$(network a)" help
until_ "the node keeps the file" grep -q '"kept":9000000' "$T/a/status.json"
sleep 1
for p in $(in_ a pgrep -f "^n3xu5-swarm work"); do grep -Eq '^Seccomp:\s*2' "/proc/$p/status" || die "the worker is not in its box"; done
choose b "$(network b)" get
! get || die "it got a file without a pass"
echo "$PASS" >"$T/b/pass.json"
got="$(get)" || die "home B got nothing"
cmp "$got" "$T/site/app/2027.1.6/$FILE" || die "the file is not the same"
! grep -q "^11.0.0.3 bytes" "$T/files.log" || die "our server gave pieces to home B: $(grep -c '^11.0.0.3 bytes' "$T/files.log")"
[[ "$(hosts home)" = "11.0.0.1 11.0.0.3 192.168.1.10" ]] || die "home A talked to: $(hosts home)"
sleep 2 # the worker says each second what moved
used="$(jq .bytes "$T/a/month.json")"
(( used > 18000000 && used < 20000000 )) || die "the month has $used bytes"

echo "── the computer goes to another network"
in_ ra ip link set lan address 02:00:00:00:00:99
in_ a ip neigh flush all
in_ a ping -qc1 -W2 192.168.1.1 >/dev/null
until_ "the node stops" waits '"Network"'
no_workers || die "a worker runs in a network that the owner did not choose"

echo "── a VPN that stops"
in_ a ip link set vpn0 up
in_ a ip route replace default via 10.8.0.1 dev vpn0
in_ a ping -qc1 -W2 11.0.0.1 >/dev/null
VPN="$(network a)"
[[ -n "$VPN" ]] || die "the VPN has no name"
choose a "$VPN" help
until_ "the node uses the VPN" workers
sleep 2
record wlan0 after-vpn
got="$(get)" # through the VPN
cmp "$got" "$T/site/app/2027.1.6/$FILE" || die "the file is not the same"
grep -q "^11.0.0.4 " "$T/files.log" || die "the node did not use the VPN"
get >"$T/got" & busy=$!
sleep 0.3
in_ a ip route replace default via 192.168.1.1 dev wlan0
in_ a ip link set vpn0 down
until_ "the node stops" no_workers
sleep 2
# Our server can still send to the worker that went away: only what home A sends counts, not the system's "nobody is here".
out="$(tcpdump -r "$T/after-vpn.pcap" -nn "ip src 192.168.1.10 and not icmp" 2>/dev/null)"
[[ -z "$out" ]] || die "home A sent on the normal connection: $out"
wait "$busy" || die "home B did not get its file from our server"
cmp "$(cat "$T/got")" "$T/site/app/2027.1.6/$FILE" || die "the file is not the same"

echo "── the operator refuses home A"
choose a "$(network a)" help
until_ "the node is back" workers
sleep 2
echo "11.0.0.2 # a test" >"$T/meet/refuse"
sleep 11
: >"$T/files.log"
get >/dev/null
[[ "$(grep -c '^11.0.0.3 bytes' "$T/files.log")" = 9 ]] || die "a refused node still helps"

echo "── the owner stops while a file comes"
kill -STOP "$(pgrep -P "$SERVER" || echo "$SERVER")"
for how in settings app; do
  mkfifo "$T/until-$how"
  choose b "$(network b)" get
  home b get "$FILE" <"$T/until-$how" >"$T/got" & busy=$!
  exec 9>"$T/until-$how"
  sleep 1
  kill -0 "$busy" 2>/dev/null || die "it did not wait for our server"
  if [[ "$how" = app ]]; then exec 9>&-; else rm "$T/b/settings.json"; fi
  sleep 1.5
  ! kill -0 "$busy" 2>/dev/null || die "it goes on after the end of: $how"
  ! wait "$busy" && [[ ! -s "$T/got" ]] || die "it says that it has the file"
  exec 9>&-
done
kill -CONT "$(pgrep -P "$SERVER" || echo "$SERVER")"

echo "── the app closes"
exec 7>&-
nothing() { ! in_ a pgrep -f "n3xu5-swarm (stay|work)"; }
until_ "nothing runs" nothing
[[ "$(wc -l <"$T/meet.log")" = 1 ]] || die "the meeting point said more than its name"
! grep -rqs -e "$(printf '%s' "$PASS" | jq -r .pass)" "$T/meet" || die "the meeting point wrote a pass"
[[ "$(ls "$T/meet" | xargs)" = "identity pass-key refuse" ]] || die "the meeting point wrote: $(ls "$T/meet")"
echo "ok: the swarm between two homes"
