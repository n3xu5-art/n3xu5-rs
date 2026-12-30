#!/usr/bin/env bash
# canary-sign.sh with a real gpg and a throwaway key, against a pretend server and block hash. It goes to the right host,
# and says so plainly when the canary did not arrive (2026-12-30: "Connection closed" was all it said). It asks for the
# password in the terminal and never opens gpg's window (2026-12-30: the window kept a person from KeePass).
set -euo pipefail
cd "$(dirname "$0")/.."
t=$(mktemp -d)
trap 'gpgconf --kill all; rm -rf -- "${t:?}"' EXIT
mkdir -m 700 "$t/bin" "$t/box" "$t/gnupg"
export GNUPGHOME="$t/gnupg" T="$t"
cat >"$t/bin/curl" <<'S'
#!/bin/sh
[ "$FAIL" != block ] || exit 22
case "$*" in *height*) echo 930000 ;; *) echo 0000abc ;; esac
S
cat >"$t/bin/scp" <<'S'
#!/bin/sh
echo "scp ${3%%:*}" >>"$T/hosts"
[ "$FAIL" = scp ] && { echo "Connection closed" >&2; exit 255; }
cp "$2" "$T/box/$(basename "$3")"
S
cat >"$t/bin/ssh" <<'S'
#!/bin/sh
[ "$1" = -o ] && shift 2
echo "ssh $1" >>"$T/hosts"
case "$2" in
  test) [ "$FAIL" != reach ] || { echo "Connection closed" >&2; exit 255; } ;;
  cat) [ "$FAIL" = other ] && echo something else || cat "$T/box/canary.asc" ;;
  *canary-signer*) ;;
  *) [ "$FAIL" != move ] && mv "$T/box/canary.asc.new" "$T/box/canary.asc" ;;
esac
S
cat >"$t/bin/pinentry" <<'S'
#!/bin/sh
touch "$T/window"
S
chmod +x "$t"/bin/*
echo "pinentry-program $t/bin/pinentry" >"$t/gnupg/gpg-agent.conf"
# shellcheck disable=SC2016
PASS='a "good" pass\word $1 ' # each character must arrive
new_key() { # <password> → its fingerprint
  gpg --batch --quiet --pinentry-mode loopback --passphrase "$1" --quick-gen-key "canary test ${#1}" ed25519 sign never 2>/dev/null
  gpg --list-secret-keys --with-colons "canary test ${#1}" | awk -F: '$1 == "fpr" { print $10; exit }'
}
KEY=$(new_key "$PASS")
OPEN=$(new_key "")

export PATH="$t/bin:$PATH"
run() { # <what fails> <what the person types> [key] [option] → its output in $out, its exit code in $code
  : >"$t/hosts"
  rm -f "$t"/box/*
  gpgconf --kill gpg-agent # it forgets the password
  code=0
  out=$(printf "$2" | env -u VPS FAIL="$1" scripts/canary-sign.sh "${3:-$KEY}" ${4:+"$4"} 2>&1) || code=$?
  [ ! -e "$t/window" ] || die "gpg opened a window"
  ! grep -qF "$PASS" <<<"$out" || die "the password is in the output"
}
die() { echo "FAIL: $1"; echo "$out"; exit 1; }
last() { [ "$code" = "$1" ] && [[ "$(tail -n1 <<<"$out")" = "$2"* ]] || die "$3"; }
nothing_sent() { ! grep -q ^scp "$t/hosts" && [ -z "$(ls "$t/box")" ] || die "$1: something went to the server"; }
P=${PASS//\\/\\\\}

run none "$P\ny\n"
last 0 "UPLOADED: n3xu5-box" "a good upload"
[ "$(cut -d' ' -f2 "$t/hosts" | sort -u)" = n3xu5-box ] || die "the default host"
grep -q "n3xu5 warrant canary" "$t/box/canary.asc" && gpg --verify "$t/box/canary.asc" 2>/dev/null || die "what arrived"
run none "$P\ny\n" "$KEY" --first-time
last 0 UPLOADED "the first time"
gpg --show-keys --with-colons "$t/box/canary-signer.asc" | grep -q "$KEY" || die "the public key"
! gpg --list-packets "$t/box/canary-signer.asc" | grep -q secret || die "a secret key went up"

run none "wrong\n\n\x16\nwrong again\nand again\nand again\n$P\ny\n"
last 0 UPLOADED "the right password after wrong ones"
[ "$(grep -c 'That is not the password' <<<"$out")" = 4 ] && [ "$(grep -c 'Ctrl+Shift+V' <<<"$out")" = 2 ] || die "what it says of a wrong password"
run none "y\n" "$OPEN"
last 0 UPLOADED "a key with no password needs none"
run none "wrong\n"
last 1 "NOT UPLOADED: there was no password" "no password"
nothing_sent "no password"
for answer in "n\n" ""; do
  run none "$P\n$answer"
  last 1 "NOT UPLOADED: you did not" "the answer '$answer'"
  nothing_sent "the answer '$answer'"
done
run none "$P\ny\n" 0123456789012345678901234567890123456789
last 1 "NOT UPLOADED: this computer does not have" "a key that is not here"
[ ! -s "$t/hosts" ] || die "a key that is not here, before the server"
echo no-allow-loopback-pinentry >>"$t/gnupg/gpg-agent.conf"
run none "$P\ny\n"
last 1 "NOT UPLOADED: gpg did not sign it" "gpg refuses for a different reason"
nothing_sent "gpg refuses"
sed -i '$d' "$t/gnupg/gpg-agent.conf"

# Ctrl+C at the password, in a real terminal: it says so, and the terminal shows again what a person types.
gpgconf --kill gpg-agent
: >"$t/hosts"
rm -f "$t"/box/*
out=$(FAIL=none python3 - "$KEY" <<'PY'
import os, pty, sys, termios, time
pid, fd = pty.fork()
if pid == 0:
    os.execv("scripts/canary-sign.sh", ["scripts/canary-sign.sh", sys.argv[1]])
seen, sent = b"", False
while True:
    try:
        more = os.read(fd, 4096)
    except OSError:
        break
    if not more:
        break
    seen += more
    if not sent and b"The password of the signing key" in seen:
        while termios.tcgetattr(fd)[3] & termios.ECHO:
            time.sleep(0.05)
        os.write(fd, b"half\x03")
        sent = True
code = os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
print(seen.decode().replace("\r", "").strip())
sys.exit(code)
PY
) && code=0 || code=$?
last 1 "NOT UPLOADED: you stopped it" "Ctrl+C"
! grep -q half <<<"$out" || die "the terminal showed the password"
nothing_sent "Ctrl+C"

run reach "$P\ny\n"
last 1 "NOT UPLOADED: cannot reach" "a dead server"
! grep -q password <<<"$out" || die "a dead server, before the password"
run block "$P\ny\n"
last 1 "NOT UPLOADED: could not get" "no block hash"
for what in scp move; do
  run $what "$P\ny\n"
  last 1 "NOT UPLOADED: " "$what fails"
  ! grep -q '^UPLOADED' <<<"$out" || die "$what fails, and it says UPLOADED"
done
run other "$P\ny\n"
last 1 "NOT SURE: " "another canary is there"
echo "canary-sign: ok"
