# n3xu5 release notes: week of 2026-12-23

Draft for Nova. These describe what ships on 12-23 if the window runs; cut any line whose change is
held (see `docs/deploys/2026-12-23.md`). A quiet week: fixes only.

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
