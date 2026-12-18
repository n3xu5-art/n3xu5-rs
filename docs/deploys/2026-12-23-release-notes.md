# n3xu5 release notes: week of 2026-12-23

Draft for Nova. These describe what ships on 12-23 if the window runs; cut any line whose change is
held (see `docs/deploys/2026-12-23.md`). A quiet week: fixes only.

## New: Sneakernet

- **Sealed messages without the internet.** Sneakernet carries messages and files on a USB stick,
  on paper, by QR code or by radio, sealed so whoever carries them can't tell who wrote them, who
  they're for, or what they say. `/sneakernet` says how to start in five steps, and where to get
  `sn`, the program.
- **n3xu5 is a drop too.** Members can leave bundles at `/sneakernet/drop` and take everything
  there, for when one end of the trip has the internet and the other doesn't. n3xu5 can't open
  them and keeps no record of who left or took what.

## Games

- **Conquest has a map.** Click a territory to place troops, attack or move.

## Privacy

- **Your new pages start private.** Saving a page no longer publishes it. Your account page shows
  who can read each page, and a Publish button makes it public when you're ready. Pages you have
  already published stay published.
- **Your calendar feed link is shown once.** n3xu5 now keeps only a fingerprint of the link, so a
  copy of the database can't open anyone's feed. Links already in your calendar app keep working.
  If you lose yours, make a new one on `/cal`; the old one then stops working.

## Better

- **Events shared with you behave like your own.** They show on every calendar view and in your
  private feed, and you can answer them and download them.
- **Claude's calendar connector** now calls a private event private every time, as the list
  always did.
