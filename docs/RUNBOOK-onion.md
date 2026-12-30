# n3xu5's onion address

**Status: drafted and tested off the box, 2026-12-24. Nothing is installed. Every step that changes
the box waits for Nova's go**, in a Wednesday window (`docs/RUNBOOK-weekly-deploy.md`).

It gives n3xu5's public pages a second address that nobody sells, renews or can take back: whoever
holds the key holds the name (decision D-12, `docs/design/PROTECTION-MODES.md` §4a). The address
doesn't change when n3xu5's ordinary domain does, so it can go in first and carry people across.

## When

1. **The window of Wednesday 2027-01-06** (Nova, 2026-12-24): steps 1 to 3. The address works, and only
   Nova knows it. It isn't 2026-12-30 because that window is busy with other server changes. Going live
   still waits for Nova's yes on the day.
2. **The window of Wednesday 2027-06-30:** step 4, ready for n3xu5's birthday on July 1, together with
   the domain move (Nova, 2026-12-24).

## What it does

```
Tor Browser, Brave ── Tor ── onion-tor ── a socket ── onion-web ── n3xu5d
```

- **Public pages only:** the home page, `/learn`, `/games`, `/sneakernet`, `/finances`, `/terms`,
  `/privacy`, `/credits`, the canary and its archive. Anything else says where the ordinary address is. The list is
  in `deploy/onion/Caddyfile`; a new public page isn't on the onion until it's added there.
- **Read-only, signed out:** only `GET` and `HEAD` pass, and cookies are dropped both ways.
- **Kept apart:** the live Caddy isn't touched, no port is opened, and n3xu5d needs no new build. Tor's
  container shares one socket with `onion-web` and can't reach n3xu5d or anything else on the box.
- **One shared rate limit:** all onion visitors count as one visitor, called `onion`. A flood there can
  slow the game pages for onion visitors, never for anyone else.

**What it isn't:** a hiding place. The box's address is public already. Sign-in waits, because the
cookies need HTTPS and passkeys belong to one domain, so both need their own design.

## Before

On the laptop: `python3 -I deploy/onion/test.py` must end in `all passed`. It needs Docker or Podman's
`docker` command; without either, CI or a cloud session can run it. Tor must be installed there for
step 1 (`sudo apt install tor`, then `sudo systemctl disable --now tor`, since only the program is
needed).

On the box, about 400 MB of memory is the most both containers may use. Check there's room: `free -m`.

## 1. Make the key (laptop, once)

```bash
deploy/onion/onion.sh key
```

It makes the key in the laptop's memory, sends it to the box over SSH, forgets it, and prints the
address. It refuses if the box already has one. The key is never shown.

**A readable start** such as `n3xu5…` is possible with `mkp224o`. It isn't in this draft because Debian's
package couldn't be checked from here. Choose before this step: another start means another address. It's
decoration, too: anyone can make an address that starts the same.

## 2. Start it

```bash
deploy/onion/onion.sh up
```

It ends with `connected:` and the address. Then install the backup script that includes the key, and
check that tonight's run succeeds:

```bash
ssh n3xu5-box 'cat > /usr/local/sbin/services-backup.sh.new && chmod 700 /usr/local/sbin/services-backup.sh.new && mv /usr/local/sbin/services-backup.sh.new /usr/local/sbin/services-backup.sh' < deploy/services-backup.sh
```

First compare the box's copy with the repo's, so nothing changed only on the box is lost:
`ssh n3xu5-box cat /usr/local/sbin/services-backup.sh | diff - deploy/services-backup.sh` should show only
the onion lines.

## 3. Check it

In Brave on a computer (menu, **New private window with Tor**) or Tor Browser, open the address:

- the home page, a course and a game load, and look right with Tor Browser at **Safest**;
- **sign in** shows the note that points to the ordinary address;
- `https://n3xu5.art` still answers, and `docker logs onion-tor` shows no warnings that repeat.

## 4. Announce it (its own go, for July 1)

1. Put the address in `deploy/onion/address` and commit it. From then on every canary names it, so run
   `scripts/canary-sign.sh` as usual: the signature is how people know the address is ours.
2. In `/opt/caddy/Caddyfile`, inside the site's own block, add these two lines. Tor Browser then offers
   the onion by itself.

   ```
   @onion path / /news /news/* /learn /learn/* /games /games/* /sneakernet /finances /terms /privacy /credits /canary /canary/archive
   header @onion Onion-Location http://<the address>{uri}
   ```

   Change the file **in place**, compare the two checksums, validate and reload, as
   `docs/deploys/2026-12-24-jellyfin.md` step 4 describes.
3. **If the domain moves the same day:** set `SITE` for `onion-web` in `deploy/onion/compose.yml`
   (`environment: { SITE: <new domain> }`) and run `deploy/onion/onion.sh up`. The onion address stays the
   same.

## Going back

- **Stop it:** `deploy/onion/onion.sh off`. Nothing else notices. `up` brings the same address back.
- **Unannounce it:** take the two lines out of the Caddyfile and reload.
- **The key leaked or was lost:** `off`, move `/opt/onion/tor/service` aside, make a new key, and announce
  the new address in a signed canary. The old address can't be recovered or revoked by anyone.

## Upkeep

Tor needs its security updates. Rebuild monthly, and when Tor announces one:
`ssh n3xu5-box 'cd /opt/onion && docker compose build --pull --no-cache && docker compose up -d'`.

## What was tested, and what wasn't

Tested in a cloud session on 2026-12-24: the page filter, with each rule removed in turn to see its test
fail; both containers with the limits in `compose.yml`; making and sending a key to a stand-in box; and a
page opened end to end through a private Tor network, with the same address after Tor restarted.

**Not tested:** the real box, the real n3xu5d behind it (a stand-in answered), the image with Debian 12's
own Tor (Ubuntu's 0.4.9.11 stood in), the public Tor network, and how the pages look there.
