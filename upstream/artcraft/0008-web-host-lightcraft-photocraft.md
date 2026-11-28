# 0008: one host bridge for LightCraft and PhotoCraft, on `craft-web-host`  (project: storytold/lightcraft and storytold/photocraft, shape: two small PRs, after checking the open ones)

**State:** drafted (2026-11-27, CONNECTORS.md §4); not posted. **Written against newer facts than CONNECTORS.md §4, which says neither app has a bridge: see "What happens".**
**Noticed:** 2026-11-26, when n3xu5's photo apps could only open local files.

## What happens
n3xu5's pinned LightCraft 0.18.1 has a `HOSTING.md` that says nothing about a bridge (`static/office/lightcraft/0.18.1/HOSTING.md`), and PhotoCraft 0.20.2's doesn't mention one either (`static/office/photocraft/0.20.2/HOSTING.md`). Reading upstream on 2026-11-27 shows more:

- **LightCraft v0.21.1 does have a bridge**, its own: `apps/lightcraft-web/src/host.rs` (issue #2270, closed), documented in that tag's `docs/web.md`. It speaks `lightcraft:ready`, `open`, `save`, `dirty`, `failed`, plus `cmd` and `response`, in both `?host=parent` and `data-host="page"` modes. Neither that file nor `apps/lightcraft-web/Cargo.toml` mentions `craft-web-host` at that tag, so it is a hand-written copy of the protocol. *(Not verified: that `save` carries the optional `id`, or that it answers `saved`, which `craft-web-host` defines.)* The packaged `HOSTING.md` source, `packaging/web/README.md` at that tag, doesn't mention it.
- **PhotoCraft** has no bridge in v0.23.1 (its issue #9593 says so, and PhotoCraft's tree at that tag has no host file *(checked by file name only)*). Open work: photocraft#9593 ("a host bridge for embedding pages", labelled in progress) and photocraft#1614 with PR #13515, which uses a different gate, `?embed=<origin>`, and its own messages. Both viewed 2026-11-27.

## What we propose
Make both apps speak the shared contract, so a host needs one code path for them as for WordCraft and GridCraft:

1. **PhotoCraft:** build the bridge on `craft-web-host` (`Host::connect("photocraft", &canvas)`, as in the crate's README) instead of a second protocol. This fits #9593 as written, with `photocraft:ready|open|save|dirty|failed` and both transports. We'd review rather than duplicate, and offer to test it against n3xu5's host.
2. **LightCraft:** move `host.rs` onto `craft-web-host`, keeping `cmd` and `response` (or moving them to `craft-web-api`'s page API, their call). The gains are the contract's `version: "1"`, `saved`, file-by-`Blob` opening for large photos, and one place to fix.
3. **Both:** have the packaged `HOSTING.md` describe the bridge, as GridCraft's does ("The parent bridge"), so hosts can find it.

The photo apps don't need a particular host to use this. n3xu5 is one consumer.

## Fits their rules because
`craft-web-host` was written to be the one bridge (craft-libs#420), and PhotoCraft's open issue already asks for the same messages. It adds no dependency outside their workspace. For LightCraft it removes code.

## Proof (their gate; n3xu5 check)
To do: `cargo xtask ci` in each repo; on n3xu5, pin the release, open a photo from the encrypted drive in each, export, and check the saved file replaces the original.

## Open questions
Who is already writing the PhotoCraft bridge (the author of #9593 says a PR is coming); whether LightCraft's maintainers want the move or consider theirs done; whether a cross-origin parent (draft 0001) lands first.

## Log
- 2026-11-27: drafted from CONNECTORS.md §4, corrected against upstream.
