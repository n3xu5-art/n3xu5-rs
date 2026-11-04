# 0001: cross-origin parents for the web host bridge  (project: storytold/craft-contrib, shape: RFC)

**State:** drafted (2026-10-30, OFFICE.md §5); re-checked 2026-11-04 against WordCraft 0.15.1,
GridCraft 0.16.0 and PdfCraft 0.18.1 (all three still accept only a same-origin parent).
**Noticed:** 2026-10-30, while embedding WordCraft in n3xu5's encrypted files page.

## What happens
Each app's `?host=parent` bridge only answers a parent page on its own origin. A host that keeps
the editor on a separate origin (so it can't reach the host's sessions or keys) has to add a
same-origin relay page in between. n3xu5 does: `office.<coop>/relay.html`.

## How to see it
Frame `https://<other origin>/wordcraft/<v>/index.html?host=parent` from a page on a different
origin: no `wordcraft:ready` arrives (`host.rs` checks `event.origin` against its own).

## What we propose (the RFC text)
**Title:** Let the web apps' host bridge talk to a parent on another origin

**Motivation.** WordCraft, GridCraft and PdfCraft can be embedded by a page that keeps their
files (`?host=parent`), but only by a page on the app's own origin. A host that serves the
editor from a separate origin, so the editor can't reach the host's sessions, APIs or keys
(a file server with end-to-end encryption, for example), has to add a same-origin relay page
in between today.

**Proposal.** Add an optional `parent=<origin>` query parameter. When it's present, and the
page is framed:
- the bridge posts every message with `targetOrigin` set to that origin;
- it accepts only messages whose `event.origin` equals it;
- `parent` must be an `https://` origin (scheme, host, optional port, nothing more) or the
  bridge refuses to start (`<app>:failed`);
- without `parent`, behaviour is exactly as today.

The messages themselves don't change. A malicious parent gains nothing new: it can already
hand the app any file and receive what the app saves.

**Scope.** The three apps with a bridge, plus DeckCraft's new one. Shared parsing and
validation could live in a small `craft-libs` crate.

**Prior use.** n3xu5 (a co-op's self-hosted, end-to-end-encrypted services) embeds the apps
this way and would contribute the implementation.

## Fits their rules because
It changes behaviour shared by several apps, which RFC-0000 routes through an RFC in
craft-contrib; 3-day comment period. It adds no CI, no assets, and keeps today's behaviour
without the new parameter.

## Proof (their gate; n3xu5 check)
To do, after the RFC is accepted: implement in each app's `host.rs`/`main.rs` (or a shared
crate), `cargo xtask ci` in each; on n3xu5, drop the relay hop and check open/save end to end.

## Log
- 2026-10-30: drafted (OFFICE.md §5).
- 2026-11-04: moved into the upstream pipeline; re-checked against the current releases.
