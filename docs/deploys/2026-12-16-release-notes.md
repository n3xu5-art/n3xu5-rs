# n3xu5 release notes: week of 2026-12-16

Draft for Nova. These describe everything on `main` at `4a693bc`, plus RS-128 (#32) and
Winterfest (#42), which are merging for tonight. Cut any line whose change is held tonight (see
`docs/deploys/2026-12-16.md`). This is the first release since 12-02.

## New

- **A radial calendar.** `/cal/?view=radial` shows the year, a month, a week or a day as nested
  rings, in your own time zone.
- **Claude can use your n3xu5 calendar.** n3xu5 now offers a calendar connector at
  `https://n3xu5.art/mcp`. You choose what it may see on the consent page, and you can remove it
  at any time.
- **Each calendar event now carries your own RSVP** for apps that read your calendar.
- **MailCraft lists your n3xu5 mail.** Open MailCraft from `/apps` and it shows your mailbox.
  Messages stay encrypted; reading them inside MailCraft comes in a later release.
- **New games:** Conquest, tic-tac-toe, gomoku and Commons, a deck-builder, all on one game core
  in `/games`.
- **Delete old versions of your member site**, from `/sites`.
- **Winterfest.** A seasonal look you can pick on `/settings`: midnight blue, snow-white text,
  ice-cyan links and candle-gold buttons. Nothing changes unless you choose it.

## Better

- **Drive won't lose a save.** If a file in My Drive changed since you opened it, Save asks
  whether to keep yours as a separate copy instead of overwriting the newer one.
- **Large uploads** go straight to storage as they arrive, so big files use far less of the
  server's memory.
- **Folders work the same in My Drive and in group drives**: move, trash, restore and delete
  forever.
- **The office apps** are each one release newer, every download checked against its published
  checksum.
- **Fairer mail limits.** On a busy day each member keeps a share of the day's outgoing mail.

## Sign-in and safety

- **Sign-in through another provider (groundwork).** n3xu5 can now let you sign in, make an
  account, or link your account through another provider such as GitHub. Nothing is switched on
  yet: no provider is configured, so you won't see any change.
- **Forms are checked more carefully** when a browser doesn't say where a form came from.
- **A safety report holds exactly what it was about**, and no more.
- Limits so a member site can't flood its owners or fill the disk.
- Security updates to the JSON libraries.

## For admins

- One shared check now guards every admin action.
- **Unclaimed uploads are cleaned up:** files uploaded to a draft that no note uses are removed
  after a day.
- Two optional rate-limit settings: `RL_DOORBELL` and `RL_SITE_READ` (defaults apply if unset).
- One database migration, `0036_oidc_refresh`, which only adds.

## Licence

n3xu5's code is now MIT OR Apache-2.0, and its specs and docs are CC0.
