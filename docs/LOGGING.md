# What the logs on the server keep

Nova, 2026-11-04: *"make sure logging is minimal to zero."*

**The last look was on 2026-11-04, on the old server.** On 2026-11-05 all services moved to `n3xu5-box`. We have no record that a person looked at the logs there. So the table says "not checked here" where our own files do not make a setting.

The lines about `n3xu5d`, the forum and other files of `deploy/` are from the code of 2026-12-31. Do the steps of "How to look" on the server, change the table, and write the new date here.

## Each service

| Service | What it logs | Addresses (IP) of visitors | Limit |
|---|---|---|---|
| `n3xu5d` | Errors, and events with no name of a member. Some lines have the number of a site or a report. It writes no line for each request | No | 2 files of 5 MB. `deploy/redeploy.sh` and `deploy/n3xu5d-restore.sh` set this |
| Media links, in the database of `n3xu5d` | Bytes for each link and month, and times for each link and week. No viewer and no title (`design/MEDIA-PERF.md`) | No | The bytes stay for two months, the times for one year |
| Forum (`lemmy`, `lemmy-ui`, `lemmy-db`) | Warnings and errors | No. The log of requests is off (`RUST_LOG: warn` in `deploy/forum-compose.yml`) | 3 files of 10 MB for each |
| `element` | On the old server: nothing for a request | **Not checked here** | Not checked here |
| `gitea` | On the old server: warnings and errors | **Not checked here** | Not checked here |
| Matrix server (`tuwunel`) | Its usual messages | On the old server: no public address. Not checked here | Not checked here |
| Caddy, the web server in front | Errors, and events of TLS. No line for a request that is correct | **Yes, of a connection that fails** | 2 files of 5 MB, if `deploy/member-sites.sh` started it |
| Tor and its Caddy (`onion-tor`, `onion-web`), when they run | Their usual messages | No. A visitor who comes through Tor does not show an address | 2 files of 5 MB for each |
| Package repository (`packages`), when it runs | Errors | Caddy in front of it knows the address, and this one does not | 2 files of 5 MB |
| `journald`, the log of the system | Also each sign-in with SSH | **Yes, of each SSH connection** | On the old server: 200 MB and 7 days. Not checked here |

We do not know what the logs of these services keep: RustDesk (`hbbs`, `hbbr`), Headscale, the IRC server (`ngircd`) and the lobby of Five Dollar Wrench. RustDesk is the last way in to the server. A setting for all of Docker would restart it.

`n3xu5d` has the address of a visitor in memory for some minutes, to make guessing slow. It does not write it.

## The settings for Element, Gitea and the system log

The settings for Element and for the SSH server of Gitea are inside the container. If you make the container again, or update its image, they are gone.

1. **Element.** Turn off its log of requests:

   ```bash
   docker exec element sh -c "sed -i 's|^\(\s*\)access_log .*;|\1access_log off;|' /etc/nginx/nginx.conf && nginx -t && nginx -s reload"
   ```

2. **Gitea.** Its SSH server logs each connection. Start the container with `-e SSH_LOG_LEVEL=ERROR`. A change in `sshd_config` is not sufficient, because the image writes that file again at each start. The other setting is in the data folder, and it stays: `LEVEL = Warn` below `[log]` in `/data/gitea/conf/app.ini`.
3. For both, add `--log-opt max-size=5m --log-opt max-file=2` to `docker run`. Then Docker deletes the oldest lines.

The limit of `journald` is in `/etc/systemd/journald.conf.d/n3xu5-minimal-logs.conf`. This file stays after an update.

## The old logs

On the old server, the logs of `element`, `gitea` and Caddy had addresses. Nova turned that server off on 2026-11-27. The privacy page says that the logs of Element and Gitea can have addresses. Count them first ("How to look", step 2): possibly this server has none.

**These commands delete the logs permanently, so they need Nova's yes first:**

```bash
truncate -s 0 "$(docker inspect -f '{{.LogPath}}' element)"
truncate -s 0 "$(docker inspect -f '{{.LogPath}}' gitea)"
truncate -s 0 "$(docker inspect -f '{{.LogPath}}' caddy)"
```

Caddy has two files, and this empties only the newest one. After this, Caddy continues to write the address of a connection that fails.

The privacy page stays true with each result. If no log has an address, the page can say so. The new words need Nova's yes.

## How to look

These commands change nothing. Do them as root on the server.

1. See the limit of each container. `{}` or `null` means that there is no limit:

   ```bash
   docker ps -q | xargs docker inspect -f '{{.Name}} {{json .HostConfig.LogConfig.Config}}'
   ```

2. Count the public addresses in each log, IPv4 and IPv6. The command shows only the number, and no address:

   ```bash
   for c in $(docker ps --format '{{.Names}}'); do
     docker logs --tail 1 "$c" >/dev/null 2>&1 || { echo "$c NOT READ"; continue; }
     n=$(docker logs "$c" 2>&1 | grep -oE '\b([0-9]{1,3}\.){3}[0-9]{1,3}\b|\b2[0-9a-f]{3}:[0-9a-f:]{4,}' | grep -cvE '^(0|10|127|192\.168|172\.(1[6-9]|2[0-9]|3[01]))\.')
     echo "$c $n"
   done
   ```

   `NOT READ` is not a zero: Docker cannot read that log. A version number with four parts counts too. If a number is not zero, look at some lines of that log.
3. See the size and the limits of the system log:

   ```bash
   journalctl --disk-usage
   cat /etc/systemd/journald.conf.d/n3xu5-minimal-logs.conf
   ```

4. If something is different from the table, change the table. If it is worse for members, compare it with the privacy page, and tell Nova.

## Rules for new code and new services

- Do not write an address, a handle, an email address or a title to a log.
- Turn off the log of requests in a new service. Give its container a limit for the log.
- Add the service to the table above.
