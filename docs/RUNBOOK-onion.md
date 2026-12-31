# The onion address of n3xu5

**State:** drafted, and tested away from the server, on 2026-12-24. Nothing is installed. **Each step that changes the server needs Nova's yes on the day,** in a
Wednesday window ([`RUNBOOK-weekly-deploy.md`](RUNBOOK-weekly-deploy.md)).

An onion address is a second address for the public pages of n3xu5. Nobody sells it, renews it or can take it back: the person who has the key has the name (decision D-12,
[`design/PROTECTION-MODES.md`](design/PROTECTION-MODES.md) §4a). If the usual domain of n3xu5 changes, the onion address stays the same. So it can come first, and help people to find the new
domain.

## When

1. **Wednesday 2027-01-06** (Nova, 2026-12-24): steps 1 to 3. The address works, and only Nova knows it.
2. **Wednesday 2027-06-30** (Nova, 2026-12-24): step 4. It is ready for the birthday of n3xu5 on July 1, together with the move of the domain.

## What it does

```
Tor Browser, Brave ── Tor ── onion-tor ── a socket ── onion-web ── n3xu5d
```

- **It shows public pages only:** the home page, `/news`, `/learn`, `/games`, `/sneakernet`, `/finances`, `/terms`, `/privacy`, `/credits`, the canary and its archive. For all other pages, it gives the
  usual address. The list is in `deploy/onion/Caddyfile`. A new public page is not on the onion address until you add it there.
- **People can only read.** Only `GET` and `HEAD` go through. It removes cookies in the two directions, so nobody is signed in.
- **It is separate.** The live Caddy does not change, no port opens, and `n3xu5d` needs no new build. The container of Tor shares one socket with `onion-web`. It cannot reach `n3xu5d` or other things on the
  server.
- **All onion visitors share one rate limit,** with the name `onion`. If many requests come from there, the game pages can become slow for onion visitors, and not for other people.

**It does not hide the server.** The address of the server is public already.

**Sign-in is not possible there yet.** The cookies need HTTPS, and a passkey belongs to one domain. So the two need their own design.

## Before you start

1. On the laptop, run `python3 -I deploy/onion/test.py`. The last line must be `all passed`. It needs Docker, or Podman with the command `docker`. If you have neither, CI or a cloud computer can run it.
2. Install Tor on the laptop. Only the program is necessary, so stop the service:

   ```bash
   sudo apt install tor
   sudo systemctl disable --now tor
   ```

3. Look at the free memory of the server: `ssh n3xu5-box free -m`. The two containers use 400 MB at most. If the column `available` does not show more than 400, stop.

## 1. Make the key (on the laptop, one time)

```bash
deploy/onion/onion.sh key
```

The script makes the key in the memory of the laptop, and sends it to the server over SSH. Then it forgets the key, and prints the address. It never shows the key. If the server already has a key, the script refuses.

**An address with a start that you can read,** such as `n3xu5…`, is possible with `mkp224o`. This draft does not use it, because nobody has checked the Debian package yet. Check it before you use it: it makes the secret key. Decide before this step, because a different start is a
different address. Such a start does not prove anything: other people can make an address with the same start.

## 2. Start it

1. Start the containers:

   ```bash
   deploy/onion/onion.sh up
   ```

   The last line must be `connected:`, with the address.
2. Compare the backup script on the server with the one in the repository. Only the lines about the onion key can be different. If there are more differences, stop: a change that is only on the server would be lost.

   ```bash
   ssh n3xu5-box cat /usr/local/sbin/services-backup.sh | diff - deploy/services-backup.sh
   ```

3. Install the new backup script. It also copies the key:

   ```bash
   ssh n3xu5-box 'cat > /usr/local/sbin/services-backup.sh.new && chmod 700 /usr/local/sbin/services-backup.sh.new && mv /usr/local/sbin/services-backup.sh.new /usr/local/sbin/services-backup.sh' < deploy/services-backup.sh
   ```

4. On the next day, look at the backup of the night: `ssh n3xu5-box tail -5 /var/log/services-backup.log`. The line with `archive ok` must name `opt/onion/tor/service`, and the last line must end with `success`.

## 3. Check it

Open the address in Tor Browser, or in Brave on a computer (menu, **New private window with Tor**).

- The home page, a course and a game open. They look correct in Tor Browser at the level **Safest**.
- **sign in** shows the note with the usual address.
- `https://n3xu5.art` still answers.
- In `ssh n3xu5-box docker logs onion-tor`, the same warning does not come again and again. One warning is not a problem.

## 4. Announce it (for July 1, with its own yes)

1. Write the address in `deploy/onion/address`, and commit it. From then on, each canary names it.
2. Run `scripts/canary-sign.sh` as usual. The signature shows people that the address is ours.
3. In `/opt/caddy/Caddyfile`, add these two lines in the block of the site. Tor Browser then offers the onion address by itself.

   ```
   @onion path / /news /news/* /learn /learn/* /games /games/* /sneakernet /finances /terms /privacy /credits /canary /canary/archive
   header @onion Onion-Location http://<the address>{uri}
   ```

   Change the file **in place**. Then compare the two checksums, validate the file, and reload Caddy, as step 4 of [`deploys/2026-12-24-jellyfin.md`](deploys/2026-12-24-jellyfin.md) describes.
4. **If the domain moves on the same day:** set `SITE` for `onion-web` in `deploy/onion/compose.yml` (`environment: { SITE: <new domain> }`), and run `deploy/onion/onion.sh up`. The onion address stays the same.

## Go back

- **To stop it:** run `deploy/onion/onion.sh off`. Nothing else changes. `up` brings the same address back.
- **To remove the announcement:** remove the two lines from the Caddyfile, and reload Caddy. Also remove the address from `deploy/onion/address`, because each new canary names the address in it.
- **If the key is lost,** first look for it in the backup of the services. With the old key, the address stays the same.
- **If somebody else has the key, or no backup has it:**
  1. Run `off`.
  2. Move `/opt/onion/tor/service` to a different place.
  3. Make a new key with step 1.
  4. Run `deploy/onion/onion.sh up`.
  5. If the old address was announced, write the new address in `deploy/onion/address` and in the Caddyfile. Reload Caddy.
  6. Announce the new address in a signed canary. Nobody can cancel the old address. A person with the old key can still use it.

## Keep it safe

Tor needs its security updates. Build the containers again each month, and when Tor announces an update:

```bash
ssh n3xu5-box 'cd /opt/onion && docker compose build --pull --no-cache && docker compose up -d'
```

## What the tests covered

**Tested** on a cloud computer on 2026-12-24:

- the filter of the pages. Each rule was removed one time, and its test then failed
- the two containers, with the limits in `compose.yml`
- how the script makes a key and sends it to a test server
- a page through a private Tor network, from end to end. The address was the same after a restart of Tor.

**Not tested:** the real server, the real `n3xu5d` behind it, the public Tor network, and how the pages look there. Also not the image with the Tor of Debian 12, because the test used 0.4.9.11 from Ubuntu.
