# 0005: how one host runs the web apps as a gateway, for RFC-0024's open question  (project: storytold/craft-contrib, shape: a write-up offered as input; a follow-up RFC only if the maintainers want one)

**State:** drafted (2026-11-27, CONNECTORS.md §3); not posted.
**Noticed:** 2026-11-26. RFC-0024 boundary 4 says a web build gets file access "through its hosting gateway" and lists "the web gateway's hosting and session model" as left open (`rfcs/0024-cloud-documents.md` in craft-contrib, read with `gh`, 2026-11-27).

## What happens
RFC-0024 leaves the web gateway's hosting and session requirements for later, and RFC-0025 puts web sessions out of its scope. Meanwhile a host can already run the web builds today, through `craft-web-host`. n3xu5 (a co-op's self-hosted, end-to-end-encrypted services) does, so there is a working example to read.

## What we propose
Not a change: a short reference, "one way to be a web gateway", for whoever writes the later proposal. It describes three properties and the pieces that give them.

**1. The host page holds the session and the keys.** The page that lists the member's files decrypts a file in the tab and opens the app in an iframe (`crates/web/static-pages/office.mjs`, `edit()`). After `<app>:ready` it sends `<app>:open` with the bytes. Every `<app>:save` comes back as bytes; the page encrypts them and uploads them with its own session, then answers `<app>:saved` (the host messages are in craft-libs `crates/web-host/README.md`). The session cookie, the API and the keys never leave the host page.

**2. The app gets bytes only.** The app is served from a separate origin that has no cookies, no sessions and no API. Its response carries this policy (`app_csp` in `crates/web/src/office.rs`): `default-src 'none'; script-src 'self' 'wasm-unsafe-eval' <hashes of the page's inline scripts>; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; worker-src 'self' blob:; frame-ancestors 'self' <host origin>; base-uri 'none'; form-action 'none'`. `connect-src 'self'` lets the app load its own WebAssembly and nothing else. A compromised app build can see the one document it was handed and can return a wrong save, but it cannot reach the host's session or other files.

**3. The relay works on an origin with no cookies.** The bridge answers only a parent on the app's own origin (HOSTING.md of each bridged app, "The parent bridge"; the same limit as draft 0001). So the app's origin also serves a small relay page of ours (`crates/web/static-pages/relay.js`, 32 lines). It frames the app with `?host=parent` and copies messages whose type starts with `<app>:` in both directions. It accepts a message from the host only if `event.source` is the host window and `event.origin` is the host origin, and from the app only if `event.origin` is its own. The host origin comes from the server's configuration, never from the URL. The relay holds no state and no secrets, and its own policy is `default-src 'none'; script-src 'self'; frame-src 'self'; frame-ancestors <host origin>`.

**Contract guard.** The host reads `version` from `<app>:ready`. An unknown contract major means nothing is sent and nothing the app sends is stored; the page says why and offers a download. We did this so a weekly bump of a pinned build cannot silently stop saves from working.

**What we are not claiming.** This is one host's design for end-to-end-encrypted files. It says nothing about how a CollabCraft-style gateway should authenticate, and it needs no change in the apps. Two things would simplify it: a cross-origin parent in the bridge (draft 0001; craft-libs#1220, open, proposes a way for a deployment to name other origins, *(not verified: whether it covers our case)*) would remove the relay hop, and a stated compatibility policy for the contract version.

## Fits their rules because
It changes no code and adds no dependency. It answers an open question the RFC names itself, and it describes behaviour that already exists in the shipped builds.

## Proof (n3xu5 check)
GridCraft 0.19.1 and DeckCraft 0.18.1 opened a file from the encrypted drive, saved, and replaced it in place, on a local test setup, 2026-11-18 (OFFICE.md §7). Not yet checked on a deployed host, and not checked with FigCraft, FilmCraft, PdfCraft, CADCraft or WordCraft on the current builds.

## Log
- 2026-11-27: drafted from CONNECTORS.md §3 and OFFICE.md §2.
