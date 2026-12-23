#!/usr/bin/env bash
# Hardening for n3xu5-box, one step at a time, safest first. Run as root on the box. Every step
# that changes something backs up what it touches first and prints the line that undoes it.
#
# Copy it up, then run steps one at a time over SSH:
#   scp ops/incident/vps-harden.sh n3xu5-box:/root/vps-harden.sh
#   ssh n3xu5-box 'sudo bash /root/vps-harden.sh plan'
#
# Steps (see ops/incident/README.md for the order and who runs what):
#   plan              read-only: what's in place and what each step would change          [safe]
#   backup            copy every config the other steps touch to /root/hardening-backups  [safe]
#   updates-check     read-only: pending updates, security ones marked                    [safe]
#   docker-ports      read-only: ports Docker publishes past ufw, and the rules that would close them [safe]
#   ssh-apply         keys only, no passwords, fewer tries; with a 10-minute automatic undo [HUMAN]
#   ssh-confirm       keep the SSH change (cancels the automatic undo)                     [HUMAN]
#   ssh-revert        undo the SSH change now                                              [HUMAN]
#   fail2ban-apply    install fail2ban with an SSH jail that never bans your own address   [HUMAN]
#   fail2ban-revert   remove that jail and stop fail2ban                                   [HUMAN]
#   unattended-apply  install automatic security updates, Docker excluded, no reboots      [HUMAN]
#   journal-keep      keep 30 days of system log during the incident (Nova's call)         [HUMAN]
#   journal-revert    back to the minimal 7 days                                           [HUMAN]
#
# [HUMAN] steps can lock someone out, install software or change what's logged, so a person runs
# them with a second terminal open, never an agent on its own.
set -Eeuo pipefail
umask 077
export LC_ALL=C
[ "$(id -u)" = 0 ] || { echo "run as root" >&2; exit 2; }
BK=/root/hardening-backups
SSH_DROPIN=/etc/ssh/sshd_config.d/00-n3xu5-hardening.conf
F2B_JAIL=/etc/fail2ban/jail.d/n3xu5.local
F2B_CONF=/etc/fail2ban/fail2ban.d/n3xu5.local
JOURNAL_DROPIN=/etc/systemd/journald.conf.d/zz-n3xu5-incident.conf
DEADMAN=n3xu5-ssh-undo
die() { echo "STOP: $*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }
# The address this SSH session comes from, so nothing here bans or locks it out. sudo drops
# SSH_CLIENT, so when you're not signed in as root pass it on:  sudo ME="${SSH_CLIENT%% *}" bash …
sc=${SSH_CLIENT:-}
me=${ME:-${sc%% *}}

backup() {
  mkdir -p "$BK"
  local stamp t paths=()
  stamp=$(date -u +%Y%m%dT%H%M%SZ)
  t=$BK/pre-$stamp
  mkdir -p "$t"
  for p in /etc/ssh /etc/ufw /etc/fail2ban /etc/sudoers /etc/sudoers.d /etc/systemd/journald.conf.d \
           /etc/apt/apt.conf.d /opt/caddy/Caddyfile /root/.ssh /etc/crontab /etc/cron.d /var/spool/cron; do
    [ -e "$p" ] && paths+=("${p#/}")
  done
  for h in /home/*/.ssh; do [ -d "$h" ] && paths+=("${h#/}"); done
  # Host private keys stay where they are; the backup holds only their public halves.
  tar -C / --exclude='etc/ssh/ssh_host_*_key' -cpf "$t/configs.tar" "${paths[@]}"
  iptables-save >"$t/iptables.rules" 2>/dev/null || true
  ip6tables-save >"$t/ip6tables.rules" 2>/dev/null || true
  have nft && nft list ruleset >"$t/nft.rules" 2>/dev/null || true
  have ufw && ufw status verbose >"$t/ufw-status.txt" 2>/dev/null || true
  echo "backed up to $t"
  echo "undo any file from it:  tar -C / -xpf $t/configs.tar <path, without the leading />"
}

need_keys() {
  # Refuse to turn passwords off unless the account(s) that sign in have keys.
  local n=0 f
  for f in /root/.ssh/authorized_keys /home/*/.ssh/authorized_keys; do
    [ -s "$f" ] && n=$((n + $(ssh-keygen -lf "$f" 2>/dev/null | wc -l)))
  done
  [ "$n" -gt 0 ] || die "no authorized_keys anywhere: turning passwords off would lock everyone out"
  echo "authorized keys found: $n"
  grep -qE '^\s*Include\s+/etc/ssh/sshd_config\.d/\*\.conf' /etc/ssh/sshd_config \
    || die "sshd_config doesn't include sshd_config.d; edit by hand instead"
}

case ${1:-plan} in
plan)
  set +e  # read-only: show what can be shown
  echo "== this session comes from: ${me:-unknown (not over SSH?)}"
  echo "== SSH, effective"
  sshd -T 2>/dev/null | grep -E '^(port|permitrootlogin|passwordauthentication|kbdinteractiveauthentication|pubkeyauthentication|maxauthtries|logingracetime|x11forwarding|allowagentforwarding|allowtcpforwarding|allowusers|permitemptypasswords) '
  [ -f "$SSH_DROPIN" ] && echo "   our drop-in is in place: $SSH_DROPIN"
  systemctl is-active --quiet "$DEADMAN.timer" && echo "   !! an automatic SSH undo is armed: run ssh-confirm or ssh-revert"
  echo "== ufw"; have ufw && ufw status verbose || echo "no ufw"
  echo "== fail2ban"; if have fail2ban-client; then fail2ban-client status; else echo "not installed (fail2ban-apply)"; fi
  echo "== automatic security updates"; dpkg -s unattended-upgrades >/dev/null 2>&1 && echo "installed" || echo "not installed (unattended-apply)"
  echo "== journal"; journalctl --disk-usage; cat /etc/systemd/journald.conf.d/*.conf 2>/dev/null
  echo "== Docker ports on all interfaces (ufw doesn't apply)"; have docker && docker ps --format '{{.Names}} {{.Ports}}' | grep -E '0\.0\.0\.0|:::' || true
  echo
  echo "Order: backup → updates-check → docker-ports → [human] ssh-apply/ssh-confirm → fail2ban-apply → unattended-apply"
  ;;
backup) backup ;;
updates-check)
  set +e
  apt-get update -qq
  echo "== pending (security ones marked by their origin):"
  apt list --upgradable 2>/dev/null | sed 1d | sed -E 's/^/  /' | sed -E '/-security/s/^  /S /'
  echo
  echo "Upgrading is a human step: 'apt-get upgrade' can restart Docker (containerd, docker-ce), which"
  echo "stops every container for a moment, Headscale and RustDesk included. Do it with the laptop on"
  echo "the tailnet AND RustDesk open, or upgrade only what isn't Docker:"
  echo "  apt-mark hold docker-ce docker-ce-cli containerd.io && apt-get upgrade && apt-mark unhold docker-ce docker-ce-cli containerd.io"
  ;;
docker-ports)
  have docker || die "no docker"
  echo "Published on all interfaces (reachable from the internet whatever ufw says):"
  docker ps --format '{{.Names}}\t{{.Ports}}' | grep -E '0\.0\.0\.0|:::' || echo "  none"
  echo
  echo "ufw doesn't filter these because Docker writes its own iptables rules. To limit one without"
  echo "touching Docker's config, a rule in the DOCKER-USER chain (NOT applied by this script):"
  echo "  iptables -I DOCKER-USER -i <public-iface> -p tcp --dport <port> -j DROP    # undo: same with -D"
  echo "Caddy's 80/443 must stay open. Gitea's SSH (2222) could move to the tailnet only; that's Nova's call."
  ;;
ssh-apply)
  [ -n "$me" ] || die "run this over SSH (as root, or with ME=<your address> after sudo), so there's a session to keep"
  need_keys
  systemctl is-active --quiet "$DEADMAN.timer" && die "an undo is already armed; ssh-confirm or ssh-revert first"
  backup
  cat >"$SSH_DROPIN" <<'CONF'
# n3xu5 hardening (ops/incident/vps-harden.sh). First match wins, so this file (00-) beats later ones.
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitEmptyPasswords no
PermitRootLogin prohibit-password
MaxAuthTries 3
LoginGraceTime 30
X11Forwarding no
AllowAgentForwarding no
CONF
  chmod 644 "$SSH_DROPIN"
  if ! sshd -t; then rm -f "$SSH_DROPIN"; die "sshd rejected the config; removed it, nothing changed"; fi
  # The automatic undo: in 10 minutes, unless ssh-confirm cancels it, the change is removed.
  systemd-run --quiet --unit "$DEADMAN" --on-active=10min \
    /bin/sh -c "rm -f '$SSH_DROPIN'; systemctl reload ssh" >/dev/null
  # reload, not restart: sessions already open (this one) stay open.
  systemctl reload ssh
  cat <<MSG

Applied, and reloaded. THIS session stays open; don't close it.
Now, in a NEW terminal on the laptop:   ssh n3xu5-box true && echo SECOND-LOGIN-OK
  - It prints SECOND-LOGIN-OK:  back here, run  bash $0 ssh-confirm
  - It fails or hangs:          run  bash $0 ssh-revert  here (or do nothing: it undoes itself in 10 minutes)
MSG
  ;;
ssh-confirm)
  systemctl stop "$DEADMAN.timer" 2>/dev/null || true
  systemctl reset-failed "$DEADMAN.service" "$DEADMAN.timer" 2>/dev/null || true
  [ -f "$SSH_DROPIN" ] || die "the change isn't there (it may already have undone itself); run ssh-apply again"
  echo "kept: $SSH_DROPIN. Undo later: bash $0 ssh-revert"
  ;;
ssh-revert)
  systemctl stop "$DEADMAN.timer" 2>/dev/null || true
  rm -f "$SSH_DROPIN"
  sshd -t && systemctl reload ssh
  echo "SSH settings are back to how they were"
  ;;
fail2ban-apply)
  [ -n "$me" ] || die "run this over SSH (as root, or with ME=<your address> after sudo), so your own address stays off the ban list"
  backup
  apt-get update -qq
  DEBIAN_FRONTEND=noninteractive apt-get install -y -q fail2ban python3-systemd
  mkdir -p /etc/fail2ban/jail.d /etc/fail2ban/fail2ban.d
  # Never ban: this machine, the tailnet (Headscale hands out 100.64.0.0/10), and the address this
  # session comes from. Add more with IGNORE="a.b.c.d e.f.g.h".
  cat >"$F2B_JAIL" <<CONF
[DEFAULT]
backend   = systemd
bantime   = 1h
findtime  = 10m
maxretry  = 5
ignoreip  = 127.0.0.1/8 ::1 100.64.0.0/10 fd7a:115c:a1e0::/48 $me ${IGNORE:-}

[sshd]
enabled = true
CONF
  # Minimal logging (docs/LOGGING.md): fail2ban's own record goes to the capped journal, and its
  # database forgets bans after a day.
  cat >"$F2B_CONF" <<'CONF'
[Definition]
logtarget = SYSTEMD-JOURNAL
dbpurgeage = 1d
CONF
  fail2ban-client -t >/dev/null || { rm -f "$F2B_JAIL" "$F2B_CONF"; die "fail2ban rejected the config; removed it"; }
  systemctl enable --now fail2ban
  systemctl restart fail2ban
  sleep 2
  fail2ban-client status sshd
  echo "Never banned: $me ${IGNORE:-} and the tailnet. Undo: bash $0 fail2ban-revert"
  echo "Unban an address: fail2ban-client set sshd unbanip <ip>"
  ;;
fail2ban-revert)
  rm -f "$F2B_JAIL" "$F2B_CONF"
  systemctl disable --now fail2ban 2>/dev/null || true
  echo "fail2ban stopped and its n3xu5 settings removed (the package stays; apt-get remove fail2ban to drop it)"
  ;;
unattended-apply)
  backup
  apt-get update -qq
  DEBIAN_FRONTEND=noninteractive apt-get install -y -q unattended-upgrades
  # Security updates only; never Docker (a Docker update restarts every container, Headscale and
  # RustDesk included); never reboot on its own.
  cat >/etc/apt/apt.conf.d/52n3xu5-unattended <<'CONF'
Unattended-Upgrade::Origins-Pattern { "origin=Debian,codename=${distro_codename}-security,label=Debian-Security"; };
Unattended-Upgrade::Package-Blacklist { "docker-ce"; "docker-ce-cli"; "containerd.io"; "docker-buildx-plugin"; "docker-compose-plugin"; "docker.io"; "containerd"; "runc"; };
Unattended-Upgrade::Automatic-Reboot "false";
CONF
  cat >/etc/apt/apt.conf.d/20auto-upgrades <<'CONF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
CONF
  unattended-upgrade --dry-run --debug 2>&1 | tail -5
  echo "On. Undo: rm /etc/apt/apt.conf.d/52n3xu5-unattended /etc/apt/apt.conf.d/20auto-upgrades"
  ;;
journal-keep)
  # Against the minimal-logging rule (docs/LOGGING.md), for the incident only: Nova decides.
  backup
  mkdir -p /etc/systemd/journald.conf.d
  printf '[Journal]\nSystemMaxUse=500M\nMaxRetentionSec=30day\n' >"$JOURNAL_DROPIN"
  systemctl restart systemd-journald
  echo "Keeping 30 days (up to 500 MB) until: bash $0 journal-revert"
  ;;
journal-revert)
  rm -f "$JOURNAL_DROPIN"
  systemctl restart systemd-journald
  echo "Back to the minimal journal (7 days, 200 MB)"
  ;;
*) die "unknown step '$1' (see the top of this file)" ;;
esac
