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
case "$FAIL $3" in "scp "* | "scp-signer "*signer*) false ;; esac || { echo "Connection closed" >&2; exit 255; }
cp "$2" "$T/box/$(basename "$3")"
S
cat >"$t/bin/ssh" <<'S'
#!/bin/sh
[ "$1" = -o ] && shift 2
echo "ssh $1" >>"$T/hosts"
case "$2" in
  test) [ "$FAIL" != reach ] || { echo "Connection closed" >&2; exit 255; } ;;
  cat) [ "$FAIL" = other ] && echo something else || cat "$T/box/canary.asc" ;;
  *canary-signer*) [ "$FAIL" != signer ] ;;
  *canary-archive*)
    [ "$FAIL" != keep ] || exit 1
    sh -c "chown() { :; }; $(echo "$2" | sed "s|/opt/n3xu5d/data|$T/box|")"
    ;;
  *)
    [ "$FAIL" != move ] || exit 1
    [ "$FAIL" != slow ] || { echo moving; sleep 5; }
    mv "$T/box/canary.asc.new" "$T/box/canary.asc"
    [ "$FAIL" != lost ] || exit 255
    ;;
esac
S
# The real gpg, and a record of what other programs on the computer can see of it.
cat >"$t/bin/gpg" <<S
#!/bin/sh
{ echo "\$@"; env; } >>"\$T/seen"
exec $(command -v gpg) "\$@"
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
  rm -rf "$t"/box/*
  [ -z "${OLD:-}" ] || cp -p "$OLD" "$t/box/canary.asc"
  gpgconf --kill gpg-agent # it forgets the password
  code=0
  out=$(printf "$2" | env -u VPS FAIL="$1" scripts/canary-sign.sh "${3:-$KEY}" ${4:+"$4"} 2>&1) || code=$?
  [ ! -e "$t/window" ] || die "gpg opened a window"
  ! grep -qF "$PASS" <<<"$out" || die "the password is in the output"
  ! grep -qF "$PASS" "$t/seen" || die "other programs can see the password"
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

# Ctrl+C in a real terminal: it says what happened, and the terminal shows again what a person types.
stopped() { # <what fails> <stop when it shows this>
  : >"$t/hosts"
  rm -f "$t"/box/*
  gpgconf --kill gpg-agent
  code=0
  out=$(FAIL="$1" timeout 60 python3 - "$KEY" "$2" "$PASS" <<'PY'
import os, pty, select, sys, termios, time
key, stop_at, password = sys.argv[1], *map(str.encode, sys.argv[2:])
keep, tty = pty.openpty()  # ours stays open, so that we can look at the terminal after the script
if (pid := os.fork()) == 0:
    os.close(keep)
    os.login_tty(tty)
    os.execv("scripts/canary-sign.sh", ["scripts/canary-sign.sh", key])
answers = [] if stop_at == b"password of" else [(b"password of", password + b"\n"), (b"[y/N]", b"y\n")]
seen = b""
while True:
    quiet = not select.select([keep], [], [], 1)[0]
    if not quiet:
        seen += os.read(keep, 4096)
    if (done := os.waitpid(pid, os.WNOHANG))[0]:
        break
    if quiet and stop_at in seen:
        os.write(keep, b"half")
        time.sleep(0.2)
        os.write(keep, b"\x03")  # again if the first came before bash listened
    elif quiet and answers and answers[0][0] in seen:
        os.write(keep, answers.pop(0)[1])
while select.select([keep], [], [], 0.2)[0]:
    seen += os.read(keep, 4096)
print(seen.decode().replace("\r", "").strip())
if not termios.tcgetattr(tty)[3] & termios.ECHO:
    print("the terminal does not show what a person types")
sys.exit(os.waitstatus_to_exitcode(done[1]))
PY
  ) || code=$?
}
stopped none "password of"
last 1 "NOT UPLOADED: you stopped it" "Ctrl+C at the password"
! grep -q half <<<"$out" || die "the terminal showed the password"
nothing_sent "Ctrl+C at the password"
stopped slow moving
last 1 "NOT SURE: you stopped it" "Ctrl+C during the upload"

run reach "$P\ny\n"
last 1 "NOT UPLOADED: cannot reach" "a dead server"
! grep -q password <<<"$out" || die "a dead server, before the password"
run block "$P\ny\n"
last 1 "NOT UPLOADED: could not get" "no block hash"
for what in scp scp-signer signer; do
  run $what "$P\ny\n" "$KEY" --first-time
  last 1 "NOT UPLOADED: " "$what fails"
done
for what in move other; do
  run $what "$P\ny\n"
  last 1 "NOT SURE: " "$what: a different canary is there"
done
run lost "$P\ny\n"
last 0 UPLOADED "the connection stops after the canary is in place"

# The canary before this one stays, under the time of its upload. If that fails, the new one still goes up.
[ ! -e "$t/box/canary-archive" ] && ! grep -q NOTE <<<"$out" || die "there was no canary before"
OLD=$t/old.asc
echo "the old one" >"$OLD"
touch -d 2026-11-04T12:34:56Z "$OLD"
run none "$P\ny\n"
last 0 UPLOADED "with a canary before"
cmp "$OLD" "$t/box/canary-archive/2026-11-04T123456Z.asc" && ! grep -q NOTE <<<"$out" || die "the old one stays"
gpg --verify "$t/box/canary.asc" 2>/dev/null || die "the new one is in its place"
run keep "$P\ny\n"
last 0 UPLOADED "the server cannot keep the old one"
grep -q '^NOTE: the server did not keep' <<<"$out" && gpg --verify "$t/box/canary.asc" 2>/dev/null || die "it says so"

# canary-note.sh signs a note with the same prompt, and sends nothing.
note() { # <what the person types> [text file]
  : >"$t/hosts"; rm -rf "$t/home"; mkdir "$t/home"
  gpgconf --kill gpg-agent
  code=0
  out=$(printf "$1" | HOME="$t/home" scripts/canary-note.sh "$KEY" "${2:-static/canary/notes/2026-12-30.txt}" 2>&1) || code=$?
  [ ! -e "$t/window" ] && ! grep -qF "$PASS" <<<"$out" && ! grep -qF "$PASS" "$t/seen" && [ ! -s "$t/hosts" ] || die "a note: a window, the password, or the server"
}
signed=$t/home/n3xu5-canary-note-2026-12-30.asc
note "y\nwrong\n$P\n"
last 0 "SIGNED: it is in $signed" "a note, after a wrong password"
gpg --verify "$signed" 2>/dev/null && grep -qF -- "$(tail -n4 "$signed")" <<<"$out" || die "the signed note"
diff <(gpg --decrypt "$signed" 2>/dev/null) static/canary/notes/2026-12-30.txt || die "the text of the note"
password=old
export password
note "y\n$P\n"
last 0 "SIGNED" "the shell exports a variable with the same name"
unset password
note "n\n"
last 1 "NOT SIGNED: you did not" "a note, and the answer is no"
note "y\nwrong\n"
last 1 "NOT SIGNED: there was no password" "a note with no password"
note "y\n$P\n" static/canary/README.md
last 1 "NOT SIGNED: the first line" "a text that is not a note"
[ -z "$(ls "$t/home")" ] || die "a file stays after no signature"

# The words are the ones of the newest canary in the archive. A change of the words is a signal to readers, so it is
# never an accident: Nova approves it, and this line changes with it.
words() { sed '1,/^$/d; /^-----BEGIN PGP SIGNATURE/,$d; s/^\(n3xu5 warrant canary\), .*/\1/; /^Latest Bitcoin block/d' "$1" | tr -s '[:space:]' ' '; }
newest=$(find static/canary -maxdepth 1 -name '2*.asc' | sort | tail -n1)
diff <(words "$newest") <(words "$t/box/canary.asc") || die "the words are not the same as in $newest"
echo "canary-sign: ok"
