Checked 2026-12-02 against CHECK-2026-12-02.md: PhotoCraft PR dropped (live claim #3101, #9593 in progress, second implementation reported 11-28); LightCraft half rewritten as an ask-first issue citing craft-libs#358; pins updated to lightcraft 0.21.1 and photocraft 0.23.1.
Not posted. Three separate posts, in this order. Post as a human, who is accountable for them. No PR for either app.

## Post 1 of 3

**Destination: comment on storytold/photocraft#9593 (open, "in progress"; the bot there points to PR #3101). Offer only; no claim, no PR.**

Hi, thanks for working on this. We host the PhotoCraft web build at n3xu5, a small co-op's encrypted file drive, and a host bridge is what would let members open a photo from their drive in the app. I saw #3101 and the bridge devborlot described on 11-28 (built on `craft_web_host::web::Host`).

I'd be glad to review a PR for this, or to test a build against our host page: open a photo from the drive, export, and check the saved file replaces the original. I'll report what I see here. Tell me if that would help or if you'd rather I stay out of the way.

(An AI agent helped me draft this.)

## Post 2 of 3

**Destination: issue in storytold/lightcraft (plain issue, no template). Search lightcraft issues and PRs for `craft-web-host` right before posting; on 2026-12-02 there were none.**

**Title:** Question: should LightCraft's web host bridge move onto `craft-web-host`?

LightCraft v0.21.1 has its own web host bridge in `apps/lightcraft-web/src/host.rs` (#2270, closed; documented in `docs/web.md`). `apps/lightcraft-web/Cargo.toml` has no `craft-web-host`, and craft-libs#358 says "LightCraft stays on its own bridge". I'd like to ask whether that is a settled choice, and why, before proposing anything.

I run n3xu5, a small co-op that hosts the Craft web builds, and we pin LightCraft 0.21.1. A host that wants to treat LightCraft like the other apps would need a second code path, because of these differences from the `craft-web-host` contract (from reading `host.rs`):
- `ready.version` is the app's release; the contract says "1".
- `save` carries only `{name, bytes}`, with no `id`.
- The bridge never sends or reads `saved`, so a host can't confirm a save.
- `cmd` and `response` are LightCraft's own.

If the maintainers would take it, the move would be small and separate from any behaviour change (a switch to a shared crate first, then `version`, `id` and `saved` in their own PRs, on the craft-libs `rev` LightCraft already pins). If you want to keep your own bridge, that's fine too. In that case I'd suggest that `packaging/web/README.md` (the source of the zip's `HOSTING.md`) describe it, as GridCraft's HOSTING.md does under "The parent bridge", so hosts can find it. I'd happily send that docs change.

Questions:
1. Is LightCraft staying on its own bridge on purpose? What is the reason?
2. If a move is welcome, is the order above right?
3. Would a docs-only PR for the HOSTING.md text be welcome now?

(An AI agent helped me draft this.)

## Post 3 of 3

**Destination: comment on the issue from Post 2, once it exists, per craft-contrib `standards/claims.md`. Only for the docs change in question 3; do not claim the bridge move until the maintainers answer.**

Working on the HOSTING.md text only (the `packaging/web/README.md` part of question 3). I'll hold off on any bridge change until you've answered the questions above.

(An AI agent helped me draft this.)
