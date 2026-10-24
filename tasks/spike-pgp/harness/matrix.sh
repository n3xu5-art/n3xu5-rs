#!/usr/bin/env bash
# rPGP <-> openpgp.js 5.11.3 <-> gpg 2.4.7 interop matrix. Test keys only, generated here.
set -u
H=$(cd "$(dirname "$0")" && pwd); W=$H/work; rm -rf "$W"; mkdir -p "$W"; cd "$W"
RS=$H/../target/release/pgp-spike; JS="node $H/js.mjs"; P=correct-horse
export GNUPGHOME=$W/gnupg; mkdir -m700 "$GNUPGHOME"
G="gpg --batch --quiet --pinentry-mode loopback --passphrase $P"
pass=0; fail=0
t() { local name=$1; shift; if out=$("$@" 2>&1); then pass=$((pass+1)); echo "PASS  $name"; else fail=$((fail+1)); echo "FAIL  $name"; echo "$out" | head -4 | sed 's/^/        /'; fi; }
same() { cmp -s "$1" "$2"; }
printf 'Subject: hi\n\nunicode ✓ ünïcödé — line2\r\ncrlf line\n' > mail.txt
head -c 32 /dev/urandom > udk.bin
head -c 1000000 /dev/urandom | base64 > big.txt

# keys
$JS gen $P kjs; $RS gen 'rs <rs@n3xu5.test>' $P krs >/dev/null
$G --quick-gen-key 'gpg <gpg@n3xu5.test>' default default never
$G --quick-gen-key 'rsa <rsa@n3xu5.test>' rsa3072 cert never
$G --quick-add-key $($G --with-colons -k rsa@n3xu5.test | awk -F: '/^fpr/{print $10; exit}') rsa3072 encr never
$G --armor --export gpg@n3xu5.test > kgpg.pub.asc; $G --armor --export-secret-keys gpg@n3xu5.test > kgpg.sec.asc
$G --armor --export rsa@n3xu5.test > krsa.pub.asc; $G --armor --export-secret-keys rsa@n3xu5.test > krsa.sec.asc
$G --import krs.sec.asc kjs.sec.asc 2>/dev/null

echo "== key parsing / fingerprints"
for k in kjs krs kgpg krsa; do t "fpr $k rust==js" bash -c "[ \"\$($RS fpr $k.pub.asc)\" = \"\$($JS fpr $k.pub.asc)\" ]"; done
echo "== email-gate path: encrypt mail text"
for k in kjs kgpg krsa; do for m in binary armor; do
  t "rust enc($m) -> js dec  [$k]" bash -c "$RS enc mail.txt e.$k.$m $m $k.pub.asc && $JS dec $k.sec.asc $P e.$k.$m > o && cmp o mail.txt"
  t "js enc($m) -> rust dec  [$k]" bash -c "$JS enc mail.txt j.$k.$m $m $k.pub.asc && $RS dec $k.sec.asc $P j.$k.$m > o && $JS dec $k.sec.asc $P j.$k.$m | cmp - o"
done; done
for k in kgpg krsa kjs krs; do
  t "rust enc -> gpg dec     [$k]" bash -c "$RS enc mail.txt g.$k binary $k.pub.asc && $G -d g.$k > o && cmp o mail.txt"
  t "gpg enc -> rust dec     [$k]" bash -c "$G --trust-model always -e -r \$($RS fpr $k.pub.asc) -o h.$k mail.txt && $RS dec $k.sec.asc $P h.$k > o && cmp o mail.txt"
done
echo "== key made by rust, used by js (browser path)"
t "js enc -> rust dec      [krs]" bash -c "$JS enc mail.txt x binary krs.pub.asc && $RS dec krs.sec.asc $P x > o && $JS dec krs.sec.asc $P x | cmp - o"
t "rust enc -> js dec      [krs] (js unlocks rust-made secret)" bash -c "$RS enc mail.txt y armor krs.pub.asc && $JS dec krs.sec.asc $P y > o && cmp o mail.txt"
echo "== multi-recipient (deliver() with PGP key + data key)"
t "rust enc to kjs+kgpg -> js dec + gpg dec" bash -c "$RS enc mail.txt mr binary kjs.pub.asc kgpg.pub.asc && $JS dec kjs.sec.asc $P mr > o1 && $G -d mr > o2 && cmp o1 mail.txt && cmp o2 mail.txt"
t "js enc to kjs+krs -> rust dec as krs" bash -c "$JS enc mail.txt mj binary kjs.pub.asc krs.pub.asc && $RS dec krs.sec.asc $P mj > o && $JS dec kjs.sec.asc $P mj | cmp - o"
echo "== recipient key ids (stale-key check)"
t "recips rust==js on js msg" bash -c "[ \"\$($RS recips mj | sort)\" = \"\$($JS recips mj | sort)\" ]"
t "recips rust==js on rust msg" bash -c "[ \"\$($RS recips mr | sort)\" = \"\$($JS recips mr | sort)\" ]"
t "rust recips are real subkeys" bash -c "for id in \$($RS recips mr); do cat <($JS keyids kjs.pub.asc) <($JS keyids kgpg.pub.asc) | grep -qx \$id || exit 1; done"
echo "== UDK wrap/unwrap (binary payload)"
t "js wrap -> rust unwrap" bash -c "$JS wrap udk.bin u1 kjs.pub.asc && $RS dec kjs.sec.asc $P u1 > o && cmp o udk.bin"
t "rust wrap -> js unwrap" bash -c "$RS enc udk.bin u2 armor kjs.pub.asc && $JS dec kjs.sec.asc $P u2 > o && cmp o udk.bin"
echo "== negative"
t "rust rejects wrong passphrase" bash -c "! $RS dec kjs.sec.asc wrong e.kjs.binary >/dev/null 2>&1"
t "rust rejects tampered ciphertext" bash -c "cp e.kjs.binary bad; printf '\\x00' | dd of=bad bs=1 seek=200 conv=notrunc 2>/dev/null; ! $RS dec kjs.sec.asc $P bad >/dev/null 2>&1"
echo "== 1.3 MB body timing"
time1() { local s=$(date +%s%N); "$@" >/dev/null 2>&1; echo $(( ($(date +%s%N)-s)/1000000 ))ms; }
echo "  rust enc $(time1 $RS enc big.txt b1 binary kjs.pub.asc)  rust dec $(time1 $RS dec kjs.sec.asc $P b1)"
echo "  js   enc $(time1 $JS enc big.txt b2 binary kjs.pub.asc)  js   dec $(time1 $JS dec kjs.sec.asc $P b2)  (includes node startup)"
t "big body roundtrip rust->js" bash -c "$JS dec kjs.sec.asc $P b1 | cmp - big.txt"
echo; echo "TOTAL: $pass pass, $fail fail"
