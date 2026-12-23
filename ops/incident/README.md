# Security incident runbook: audit first, then harden

For when someone is probing n3xu5 or the accounts around it (registrar, DNS, mail). Two scripts,
both run against `n3xu5-box` from the laptop, plus the hand checks no script can do.

| Script | Changes anything? | Who runs it |
|---|---|---|
| `vps-audit.sh` | **No.** Reads logs and settings, packs them into one tarball under `/root` | an agent or Nova |
| `vps-harden.sh plan`, `backup`, `updates-check`, `docker-ports` | No (`backup` only writes copies under `/root/hardening-backups`) | an agent or Nova |
| `vps-harden.sh ssh-apply`, `fail2ban-apply`, `unattended-apply`, `journal-keep` | **Yes** | **Nova, at the keyboard**, with a second terminal |

Agents never deploy, never rotate keys, never restart a live service and never run a step that
could lock Nova out. Those are on the human list below.

## 1. Audit (do this first: the logs are short)

journald keeps 7 days and Docker logs 2 × 5 MB per container (`docs/LOGGING.md`), so evidence
ages out. From the repo on the laptop, signed in to the box as root (as `deploy/redeploy.sh` is):

```bash
mkdir -p ~/incident && chmod 700 ~/incident
ssh n3xu5-box 'bash -s -- <ip-to-look-for> [<ip> ...]' < ops/incident/vps-audit.sh | tee ~/incident/audit-run.txt
scp 'n3xu5-box:/root/incident-audit-*.tar.gz' ~/incident/ && sha256sum ~/incident/incident-audit-*.tar.gz
```

Read `SUMMARY.txt` in the tarball first. Signs of someone inside, any one of which means **stop and
don't fix anything yet** (fixing destroys evidence; decide with a person first):

- a successful SSH sign-in from an address you don't know (`ssh/accepted-by-ip.txt`), or any
  password sign-in at all (`ssh/password-logins.txt`);
- a key in an `authorized_keys` you don't recognise, or one changed recently (`ssh/authorized-keys.txt`);
- a uid-0 account other than root, a sudoers change, a new cron job or timer;
- `/etc/ld.so.preload` existing, a process running a deleted binary, executables in `/tmp`;
- a tailnet node you don't know (`apps/headscale-nodes.txt`), a Gitea or n3xu5 admin you don't know,
  an OIDC client you didn't add (`apps/n3xu5d-db.txt`).

The output holds IP addresses and account names: keep it on the laptop, not in a repo.

## 2. Harden, safest first

```bash
scp ops/incident/vps-harden.sh n3xu5-box:/root/vps-harden.sh
ssh n3xu5-box 'bash /root/vps-harden.sh plan'
```

| # | Step | What it changes | Undo |
|---|---|---|---|
| 1 | `backup` | nothing live; copies SSH, ufw, fail2ban, sudoers, journald, apt, Caddy and cron config | `tar -C / -xpf /root/hardening-backups/pre-<stamp>/configs.tar <path>` |
| 2 | `updates-check` | nothing; lists pending updates | — |
| 3 | `docker-ports` | nothing; shows ports Docker publishes past ufw, with the rule that would close each | — |
| 4 | `ssh-apply` **(human)** | `sshd_config.d/00-n3xu5-hardening.conf`: keys only, root by key only, 3 tries, 30 s to sign in. `sshd -t` first; **reload**, not restart, so open sessions stay; **undoes itself in 10 minutes** unless confirmed | `ssh-revert`, or wait 10 minutes |
| 5 | `ssh-confirm` **(human)** | keeps step 4, after a **second** connection worked | `ssh-revert` |
| 6 | `fail2ban-apply` **(human)** | installs fail2ban; SSH jail, 5 tries in 10 min → 1 h ban; never bans your address or the tailnet; logs only to the capped journal | `fail2ban-revert` |
| 7 | `unattended-apply` **(human)** | automatic Debian security updates, **Docker excluded** (an update restarts every container, Headscale and RustDesk too), no reboots | the `rm` line it prints |
| 8 | `apt-get upgrade` **(human)** | pending updates; can restart Docker, so have RustDesk open and the laptop on the tailnet | — |
| 9 | `journal-keep` **(human, a choice)** | 30 days of system log during the incident, against the minimal-logging rule | `journal-revert` |

**The SSH rule:** keep the current session open, open a second terminal and run
`ssh n3xu5-box true` before confirming anything that touches SSH or the firewall. If the second
connection fails, `ssh-revert` in the first one. RustDesk (own ports, not behind Caddy) is the
lifeline if both fail.

Not scripted on purpose (decide by hand): moving SSH or Gitea's SSH (2222) to the tailnet only,
`DOCKER-USER` firewall rules, and rotating secrets. Rotate a secret only with a reason from the
audit, and never the sealing key (`/opt/n3xu5d/keys/seal.key`): a new one locks out every member
with an authenticator app or email codes (`docs/RUNBOOK-weekly-deploy.md`, "the sealing key").

## 3. Hand checks outside the box

Sign in by typing each site's address, never from a link in an alert mail.

- **Registrar:** two-factor on (a security key or app, not SMS); a unique password; any sign-in
  history it shows, saved as screenshots; registrar lock on every domain; API access off and unused
  API keys deleted; nameservers for each domain unchanged; contact email unchanged; no forwarding you
  didn't set; DNSSEC state noted.
- **DNS host:** two-factor; its audit log for record changes; API tokens (Caddy's should be the only
  DNS-edit token, one zone); records match the last zone backup.
- **The mail account alerts go to:** two-factor; signed-in sessions; recovery address and phone;
  forwarding and filter rules. Whoever holds that inbox can reset the registrar.
- Save each alert mail with full headers (`.eml`) for the record.
