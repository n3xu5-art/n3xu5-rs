# Logging on the VPS: what's kept (2026-11-04)

Nova, 2026-11-04: *"make sure logging is minimal to zero."* Audit and changes, per service.
RustDesk (`hbbs`, `hbbr`) and Headscale, and the Caddy in front of Headscale, were **not
touched**: RustDesk is the remote lifeline, and a Docker-wide log setting would restart them.

| Service | Before | Now | Survives a recreate? |
|---|---|---|---|
| n3xu5d | no IPs, no access log; Docker log uncapped | same; log capped at 2 × 5 MB | yes (`deploy/redeploy.sh`, `n3xu5d-restore.sh` pass `--log-opt`) |
| n3xu5d's media links | bytes by link and month | plus timings by link and week, no viewer or title (`design/MEDIA-PERF.md`) | yes (database) |
| Element (`element`) | nginx access log with visitors' forwarded IPs (~8.9k public) | `access_log off;` in `/etc/nginx/nginx.conf` | **no**: re-apply after any recreate or image update (below) |
| Gitea (`gitea`) | level `info` (router lines), and its SSH server logging every connection (~39k public IPs, mostly scanners) | `[log] LEVEL = Warn` in `/data/gitea/conf/app.ini`; SSH `LogLevel ERROR` | app.ini **yes**; SSH level **no**: the image rewrites `sshd_config` from `SSH_LOG_LEVEL` at start, so a recreate should pass `-e SSH_LOG_LEVEL=ERROR` |
| tuwunel (Matrix) | no public IPs | unchanged | — |
| Caddy (`headscale-caddy`) | errors and TLS events with public IPs (~900) | **unchanged** (fronts Headscale) | — |
| journald | 1.0 GB, SSH login IPs | capped: 200 MB, 7 days (`/etc/systemd/journald.conf.d/n3xu5-minimal-logs.conf`); now 87 MB | yes |

**Still holding old IPs:** the existing Docker log files of `element` and `gitea` (and Caddy's)
keep what they logged before. Clearing them deletes those logs for good, so it's Nova's call:
`truncate -s 0 $(docker inspect -f '{{.LogPath}}' element)`, and the same for `gitea`.

**Re-applying the Element edit after a recreate:**
```
docker exec element sh -c "sed -i 's|^\(\s*\)access_log .*;|\1access_log off;|' /etc/nginx/nginx.conf && nginx -t && nginx -s reload"
```
