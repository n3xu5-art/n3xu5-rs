#!/usr/bin/env bash
# Read-only security audit of n3xu5-box, for an incident record. CHANGES NOTHING on the box: it
# only reads, and writes its findings to a new folder under /root, then packs them into one
# tarball (mode 600) and prints where it is and its SHA-256.
#
# Run from the laptop, in this repo (nothing to install on the box):
#   ssh n3xu5-box 'sudo bash -s -- <ip> [<ip> ...]' < ops/incident/vps-audit.sh
#   scp 'n3xu5-box:/root/incident-audit-*.tar.gz' ~/incident/      # then keep it off the box too
#
# Arguments: IP addresses to look for everywhere (the ones named in the incident). The script also
# picks out the addresses that fail SSH sign-in most often and looks for those.
#
# What it can't see: anything that never reached this box (a registrar or email account's own
# sign-in history), and anything older than the logs keep. journald here is capped at 7 days and
# 200 MB, Docker logs at 2 × 5 MB per container, and several services log no IPs on purpose
# (docs/LOGGING.md). So run it early, and treat "not found" as "not in what's kept".
#
# The output holds IP addresses and account names: keep the tarball private (laptop, encrypted
# drive). It never copies private keys, secrets files, password hashes or session tokens.
set -uo pipefail
umask 077
export LC_ALL=C
[ "$(id -u)" = 0 ] || { echo "run as root (sudo bash -s …)" >&2; exit 2; }

WATCH_IPS=("$@")
DAYS=${AUDIT_DAYS:-14}
STAMP=$(date -u +%Y%m%dT%H%M%SZ)
OUT=/root/incident-audit-$STAMP
mkdir -p "$OUT"/{system,accounts,ssh,network,docker,apps,files,hunt}
cd "$OUT" || exit 1
LOG="$OUT/audit-run.log"

# run <file> <command...>: one section; a failure is noted and the audit goes on.
run() {
  local file=$1; shift
  { printf '### %s\n### %s\n\n' "$(date -u +%FT%TZ)" "$*"; timeout 300 "$@" 2>&1; echo "### exit $?"; } >"$file"
  echo "ok   $file" >>"$LOG"
}
# sh_run <file> <shell snippet>
sh_run() { local file=$1; shift; run "$file" bash -c "$1"; }
have() { command -v "$1" >/dev/null 2>&1; }

echo "n3xu5-box audit $STAMP → $OUT" | tee "$LOG"

# ── the system
run system/date.txt date -u
run system/uname.txt uname -a
run system/os-release.txt cat /etc/os-release
run system/uptime.txt uptime
sh_run system/boots.txt 'journalctl --list-boots --no-pager | tail -20; who -b'
sh_run system/journal-limits.txt 'journalctl --disk-usage; echo "oldest entry:"; journalctl -o short-iso --no-pager | sed -n 2p; cat /etc/systemd/journald.conf.d/*.conf 2>/dev/null'
sh_run system/processes.txt 'ps auxwwf'
sh_run system/deleted-binaries.txt 'ls -l /proc/*/exe 2>/dev/null | grep -F "(deleted)" || echo "none"'
sh_run system/timers.txt 'systemctl list-timers --all --no-pager'
sh_run system/units-enabled.txt 'systemctl list-unit-files --state=enabled --no-pager'
sh_run system/units-failed.txt 'systemctl --failed --no-pager'
sh_run system/cron.txt 'for u in $(cut -d: -f1 /etc/passwd); do c=$(crontab -l -u "$u" 2>/dev/null) && printf "== crontab %s\n%s\n" "$u" "$c"; done; ls -la /etc/cron.* /var/spool/cron/crontabs 2>/dev/null; echo "== /etc/crontab"; cat /etc/crontab; for f in /etc/cron.d/*; do echo "== $f"; cat "$f"; done'
sh_run system/apt-history.txt 'zcat -f /var/log/apt/history.log* 2>/dev/null | tail -400'
sh_run system/apt-upgradable.txt 'apt list --upgradable 2>/dev/null'
sh_run system/dpkg-verify.txt 'dpkg --verify 2>/dev/null | grep -vE " c /etc/" || echo "no changed package files outside /etc conffiles"'
sh_run system/kernel-modules.txt 'lsmod'

# ── accounts and privilege
sh_run accounts/login-shells.txt 'awk -F: '"'"'$7 !~ /(nologin|false|sync|halt|shutdown)$/ {print}'"'"' /etc/passwd'
sh_run accounts/uid0.txt 'awk -F: '"'"'$3 == 0 {print $1}'"'"' /etc/passwd'
sh_run accounts/groups.txt 'getent group sudo adm docker wheel root systemd-journal'
sh_run accounts/password-status.txt 'passwd -S -a 2>/dev/null'
sh_run accounts/sudoers.txt 'ls -la /etc/sudoers /etc/sudoers.d; cat /etc/sudoers; for f in /etc/sudoers.d/*; do echo "== $f"; cat "$f"; done'
sh_run accounts/identity-files-mtime.txt 'stat -c "%y %U:%G %a %n" /etc/passwd /etc/shadow /etc/group /etc/gshadow /etc/sudoers'
run accounts/who.txt w
sh_run accounts/last.txt 'last -Faiw -n 300 2>/dev/null || last -n 300'
sh_run accounts/lastb.txt '[ -s /var/log/btmp ] && lastb -Faiw -n 1000 || echo "no /var/log/btmp entries"'
run accounts/lastlog.txt lastlog

# ── SSH
run ssh/sshd-effective.txt sshd -T
sh_run ssh/sshd-config-files.txt 'ls -la /etc/ssh /etc/ssh/sshd_config.d; grep -vE "^\s*(#|$)" /etc/ssh/sshd_config; for f in /etc/ssh/sshd_config.d/*; do echo "== $f"; cat "$f"; done'
sh_run ssh/host-key-fingerprints.txt 'for k in /etc/ssh/ssh_host_*_key.pub; do ssh-keygen -lf "$k"; done'
sh_run ssh/authorized-keys.txt 'for d in /root $(awk -F: '"'"'$6 ~ /^\/home\// {print $6}'"'"' /etc/passwd); do for f in "$d"/.ssh/authorized_keys "$d"/.ssh/authorized_keys2; do [ -f "$f" ] || continue; echo "== $f"; stat -c "modified %y  owner %U  mode %a" "$f"; ssh-keygen -lf "$f" 2>&1; done; done'
sh_run ssh/journal-ssh.txt "journalctl -u ssh -u sshd --since '-${DAYS}d' -o short-iso --no-pager"
sh_run ssh/auth-log.txt 'ls /var/log/auth.log* >/dev/null 2>&1 && zcat -f /var/log/auth.log* || echo "no /var/log/auth.log (Debian 12 without rsyslog: the journal above is the record)"'
# Summaries: who got in, and who keeps trying.
sh_run ssh/accepted.txt "grep -hE 'Accepted (publickey|password|keyboard-interactive)' ssh/journal-ssh.txt ssh/auth-log.txt | sed -E 's/^([^ ]+) .*Accepted ([a-z-]+) for ([^ ]+) from ([^ ]+) port.*/\1 \2 \3 \4/' | sort"
sh_run ssh/accepted-by-ip.txt "grep -v '^###' ssh/accepted.txt | awk 'NF == 4 {print \$4, \$3, \$2}' | sort | uniq -c | sort -rn"
sh_run ssh/password-logins.txt "grep -hE 'Accepted (password|keyboard-interactive)' ssh/journal-ssh.txt ssh/auth-log.txt || echo 'none: no password sign-in succeeded in what is kept'"
sh_run ssh/failing-ips.txt "grep -hE 'Failed (password|publickey)|Invalid user|authentication failure|Disconnected from authenticating user|maximum authentication attempts' ssh/journal-ssh.txt ssh/auth-log.txt | sed -nE 's/.* ([0-9]{1,3}(\.[0-9]{1,3}){3}|[0-9a-fA-F]*:[0-9a-fA-F:]+) port [0-9]+.*/\1/p' | sort | uniq -c | sort -rn | head -100"
sh_run ssh/tried-usernames.txt "grep -hoE 'Invalid user [^ ]+' ssh/journal-ssh.txt ssh/auth-log.txt | sort | uniq -c | sort -rn | head -100"

# ── fail2ban, if there is one
if have fail2ban-client; then
  sh_run network/fail2ban.txt 'fail2ban-client status; for j in $(fail2ban-client status | sed -n "s/.*Jail list:\s*//p" | tr "," " "); do fail2ban-client status "$j"; done'
else
  echo "fail2ban is not installed" >network/fail2ban.txt
fi

# ── network and firewall
run network/listening.txt ss -tulpn
run network/established.txt ss -tnp state established
run network/addresses.txt ip addr
run network/routes.txt ip route
sh_run network/ufw.txt 'have(){ command -v "$1" >/dev/null; }; have ufw && ufw status verbose numbered || echo "no ufw"'
sh_run network/iptables.txt 'iptables-save 2>/dev/null; echo; ip6tables-save 2>/dev/null'
sh_run network/nft.txt 'nft list ruleset 2>/dev/null || echo "no nft"'
sh_run network/resolv.txt 'cat /etc/resolv.conf; cat /etc/hosts'

# ── Docker: what runs, what's published past ufw, and each container's log
if have docker; then
  run docker/ps.txt docker ps -a --no-trunc --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}\t{{.CreatedAt}}'
  sh_run docker/published-ports.txt "docker ps --format '{{.Names}} {{.Ports}}' | grep -E '0\.0\.0\.0|:::' || echo 'no container publishes a port on all interfaces'"
  run docker/images.txt docker images --digests
  run docker/networks.txt docker network ls
  sh_run docker/events-recent.txt "timeout 20 docker events --since $((DAYS * 24))h --until 0s --format '{{.Time}} {{.Type}} {{.Action}} {{.Actor.Attributes.name}}' 2>/dev/null | tail -500"
  for c in $(docker ps -a --format '{{.Names}}'); do
    docker logs --timestamps --since "$((DAYS * 24))h" "$c" >"docker/log-$c.txt" 2>&1
    echo "ok   docker/log-$c.txt" >>"$LOG"
  done
else
  echo "no docker" >docker/ps.txt
fi

# ── the apps' own records (read-only; never key material, hashes or tokens)
# Caddy: the sites it serves, and whether anything was added in front of auth.
[ -f /opt/caddy/Caddyfile ] && { cp /opt/caddy/Caddyfile apps/Caddyfile; stat -c "%y %n" /opt/caddy/Caddyfile >>apps/Caddyfile.mtime; }
sh_run apps/caddy-auth-hooks.txt 'grep -rnE "forward_auth|auth_request|basicauth|basic_auth" /opt/caddy 2>/dev/null || echo none'

# n3xu5d: new accounts, roles, sessions and clients, from the live database opened read-only.
if [ -f /opt/n3xu5d/data/n3xu5.db ]; then
  python3 -I - /opt/n3xu5d/data/n3xu5.db "$DAYS" >apps/n3xu5d-db.txt 2>&1 <<'PY'
import sqlite3, sys, time
db, days = sys.argv[1], int(sys.argv[2])
c = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
since = int(time.time()) - days * 86400
fmt = lambda t: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(t)) if t else "-"
tables = [r[0] for r in c.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")]
cols = {t: [r[1] for r in c.execute(f"PRAGMA table_info('{t}')")] for t in tables}
SECRET = ("hash", "secret", "token", "key", "wrapped", "seed", "nonce", "pass", "code", "salt")
print(f"== rows created in the last {days} days, per table with a created_at")
for t in tables:
    if "created_at" in cols[t]:
        n = c.execute(f"SELECT count(*) FROM '{t}' WHERE created_at >= ?", (since,)).fetchone()[0]
        if n: print(f"{t}: {n}")
print("\n== admins and crew")
for r in c.execute("SELECT id, handle, role, created_at, disabled FROM users WHERE role IN ('admin','crew') ORDER BY id"):
    print(r[0], r[1], r[2], fmt(r[3]), "disabled" if r[4] else "")
print(f"\n== accounts made in the last {days} days")
for r in c.execute("SELECT id, handle, role, created_at, disabled FROM users WHERE created_at >= ? ORDER BY created_at", (since,)):
    print(r[0], r[1], r[2], fmt(r[3]), "disabled" if r[4] else "")
if "sessions" in cols:
    print(f"\n== sessions started in the last {days} days, per account (counts only)")
    for r in c.execute("SELECT u.handle, u.role, count(*), max(s.created_at) FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.created_at >= ? GROUP BY s.user_id ORDER BY 3 DESC", (since,)):
        print(r[0], r[1], r[2], "latest", fmt(r[3]))
print("\n== client and key tables (secret-looking columns left out)")
for t in tables:
    if any(w in t for w in ("client", "apikey", "api_key", "upstream", "instance_keys")):
        keep = [x for x in cols[t] if not any(s in x.lower() for s in SECRET)]
        if not keep: continue
        print(f"-- {t}: {', '.join(keep)}")
        for r in c.execute(f"SELECT {', '.join(chr(34)+k+chr(34) for k in keep)} FROM '{t}'"):
            print("  ", " | ".join(str(v) for v in r))
PY
  echo "ok   apps/n3xu5d-db.txt" >>"$LOG"
  sh_run apps/n3xu5d-log-events.txt "grep -hiE 'password reset|recovery|upstream sign-in|refused|rate.?limit|disabled|admin|ERROR|WARN' docker/log-n3xu5d.txt | tail -500"
  stat -c "%y %n" /opt/n3xu5d/config.toml /opt/n3xu5d/keys/* >apps/n3xu5d-keys-mtime.txt 2>&1
fi

# Gitea: its accounts (who could push to the origin), read through its own CLI.
g=$(docker ps --format '{{.Names}} {{.Image}}' 2>/dev/null | awk '$2 ~ /gitea/ {print $1; exit}')
[ -n "$g" ] && sh_run apps/gitea-users.txt "docker exec -u git '$g' gitea admin user list 2>&1 || docker exec '$g' su git -c 'gitea admin user list' 2>&1"
# Headscale: every device on the tailnet, and its users. (Pre-auth keys aren't listed here on
# purpose: the list can print the keys themselves. The checklist covers them.)
h=$(docker ps --format '{{.Names}} {{.Image}}' 2>/dev/null | awk '$2 ~ /headscale\/headscale|headscale:/ {print $1; exit}')
if [ -n "$h" ]; then
  sh_run apps/headscale-nodes.txt "docker exec '$h' headscale nodes list 2>&1"
  sh_run apps/headscale-users.txt "docker exec '$h' headscale users list 2>&1"
elif have headscale; then
  sh_run apps/headscale-nodes.txt 'headscale nodes list'
  sh_run apps/headscale-users.txt 'headscale users list'
fi
# RustDesk: the lifeline. Who connected, as far as its log keeps.
for c in hbbs hbbr; do [ -f "docker/log-$c.txt" ] && grep -hiE 'connect|punch|relay|login|refuse' "docker/log-$c.txt" | tail -300 >"apps/rustdesk-$c.txt"; done

# ── files changed lately where an intruder would leave something
sh_run files/changed-config.txt "find /etc /usr/local /opt/caddy /root /home /var/spool/cron -xdev -type f -newermt '-$DAYS days' \
  -not -path '/root/incident-audit-*' -not -path '/root/hardening-backups/*' -not -path '*/.cache/*' -printf '%TY-%Tm-%TdT%TH:%TM %u %m %p\n' 2>/dev/null | sort"
sh_run files/changed-units.txt "find /etc/systemd /lib/systemd/system -xdev -newermt '-$DAYS days' -printf '%TY-%Tm-%TdT%TH:%TM %p\n' 2>/dev/null | sort"
sh_run files/tmp-executables.txt "find /tmp /var/tmp /dev/shm -xdev -type f \\( -perm -u+x -o -name '.*' \\) -printf '%TY-%Tm-%TdT%TH:%TM %u %m %s %p\n' 2>/dev/null | sort"
sh_run files/setuid-recent.txt "find / -xdev -type f -perm /6000 -newermt '-30 days' -printf '%TY-%Tm-%TdT%TH:%TM %u %m %p\n' 2>/dev/null"
sh_run files/ld-preload.txt 'cat /etc/ld.so.preload 2>/dev/null || echo "no /etc/ld.so.preload"'
sh_run files/shell-histories.txt "for f in /root/.bash_history /home/*/.bash_history; do [ -f \"\$f\" ] && stat -c '%y %s bytes %n' \"\$f\"; done"

# ── the hunt: every watched address, and the busiest failing ones, across everything collected
top=$(awk '$1 ~ /^[0-9]+$/ && $2 ~ /^([0-9.]+|[0-9a-f:]+)$/ && $2 ~ /[.:]/ {print $2}' ssh/failing-ips.txt 2>/dev/null | head -10)
{
  echo "watched: ${WATCH_IPS[*]:-(none given)}"
  echo "busiest failing SSH addresses: $(echo $top)"
  echo
  for ip in "${WATCH_IPS[@]}" $top; do
    n=$(grep -rlwF -- "$ip" --exclude-dir=hunt . 2>/dev/null | wc -l)
    echo "== $ip: in $n file(s)"
    grep -rnwF -- "$ip" --exclude-dir=hunt . 2>/dev/null | cut -c1-300 | head -50
    echo
  done
} >hunt/ip-hits.txt
echo "ok   hunt/ip-hits.txt" >>"$LOG"

# ── a one-page summary to read first
{
  echo "n3xu5-box audit, $STAMP (UTC), looking back $DAYS days"
  echo
  echo "Watched addresses found:"
  for ip in "${WATCH_IPS[@]}"; do grep -A0 "^== $ip:" hunt/ip-hits.txt; done
  echo
  echo "Successful SSH sign-ins by address (count, address, user, method):"; cat ssh/accepted-by-ip.txt 2>/dev/null | sed -n '4,30p'
  echo
  echo "Password sign-ins that succeeded:"; sed -n '4,20p' ssh/password-logins.txt
  echo
  echo "Top failing SSH addresses:"; sed -n '4,13p' ssh/failing-ips.txt
  echo
  echo "Ports published by Docker on all interfaces (ufw doesn't apply to these):"; sed -n '4,30p' docker/published-ports.txt 2>/dev/null
  echo
  echo "Effective SSH settings that matter:"; grep -E '^(port|permitrootlogin|passwordauthentication|kbdinteractiveauthentication|pubkeyauthentication|maxauthtries|allowusers|x11forwarding) ' ssh/sshd-effective.txt
  echo
  echo "uid 0 accounts:"; sed -n '4,10p' accounts/uid0.txt
  echo
  echo "Config files changed in the last $DAYS days: $(grep -c '^[0-9]' files/changed-config.txt) (see files/changed-config.txt)"
  echo "Processes running a deleted binary:"; sed -n '4,10p' system/deleted-binaries.txt
  echo "/etc/ld.so.preload:"; sed -n '4,6p' files/ld-preload.txt
  echo
  echo "The journal's oldest entry (what's older is gone):"; grep -A1 'oldest entry' system/journal-limits.txt | tail -1
} >SUMMARY.txt 2>&1

TAR=/root/incident-audit-$STAMP.tar.gz
tar -C /root -czf "$TAR" "$(basename "$OUT")"
chmod 600 "$TAR"
echo
cat SUMMARY.txt
echo
echo "tarball: $TAR"
sha256sum "$TAR"
echo "Copy it off the box: scp 'n3xu5-box:$TAR' ~/incident/"
