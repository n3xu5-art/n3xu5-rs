Checked 2026-12-02 against CHECK-2026-12-02.md: facts hold; changed to a craft-contrib issue (not an RFC edit), relay policy completed, craft-libs#1220 described as a PR.
Not posted. Post as a human, who is accountable for it (app-agents rule 2).

**Destination: issue in storytold/craft-contrib (plain issue, no template; titles there are "Proposal: ..." style). Cross-link in a short comment on storytold/craft-libs#123 afterwards if you like.**

**Title:** Proposal: a reference for RFC-0024's open web question, how one host runs web builds

RFC-0024 boundary 4 says a web build gets file access "through its hosting gateway", and its last section lists "The web gateway's hosting and session model" as an open question. RFC-0025 puts web sessions out of scope for the same reason. I run a small co-op, n3xu5 (self-hosted, end-to-end-encrypted services), that already hosts the Craft web builds through `craft-web-host`. I'd like to offer how we do it as a reference for whoever writes the later proposal. I'm not asking for a change, and I'm not proposing an RFC unless you'd like one.

**One difference first.** RFC-0023 uses "gateway" for a `craft-cloud` HTTP server that the app's runtime talks to, with provider secrets kept on the server. Our design is different: the app talks to no server at all. It only talks to the host page by `postMessage`, and the host page does the storage. This may or may not be what the RFC means by a gateway, so I'd value your view.

**1. The host page holds the session and the keys.** The page that lists a member's files decrypts a file in the tab and opens the app in an iframe. After `<app>:ready` it sends `<app>:open` with the bytes. Every `<app>:save` comes back as bytes. The page encrypts them, uploads them with its own session, then answers `<app>:saved`. The messages are the ones in craft-libs `crates/web-host/README.md`. The session cookie, the API and the keys never leave the host page.

**2. The app gets bytes only.** The app is served from a separate origin with no cookies, no sessions and no API. Its response carries this policy: `default-src 'none'; script-src 'self' 'wasm-unsafe-eval' <hashes of the page's inline scripts>; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; worker-src 'self' blob:; frame-ancestors 'self' <host origin>; base-uri 'none'; form-action 'none'`. `connect-src 'self'` lets the app load its own WebAssembly and nothing else. A compromised build could see the one document it was handed and return a wrong save, but it could not reach the host's session or other files.

**3. A small relay, because the bridge answers only a same-origin parent.** The bridge README and each app's HOSTING.md ("The parent bridge") say only a parent on the app's own origin is answered. So the app's origin also serves a 32-line relay page that we wrote (it is host-side code, not part of any app). It frames the app with `?host=parent` and copies messages whose type starts with `<app>:` in both directions. It accepts a message from the host only if `event.source` is the host window and `event.origin` is the host origin, and from the app only if `event.origin` is its own. The host origin comes from server configuration, never from the URL. The relay keeps no state and no secrets. Its own policy is `default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; frame-src 'self'; frame-ancestors <host origin>; base-uri 'none'; form-action 'none'`.

**Contract guard.** The host reads `version` from `<app>:ready`. For an unknown contract version it sends nothing, stores nothing the app sends, says why on the page and offers a download. We did this so a weekly bump of a pinned build can't silently stop saves from working.

**What this is not.** It is one host's design for end-to-end-encrypted files. It says nothing about how a CollabCraft-style gateway should authenticate, and it needs no change in the apps.

**What would simplify it.** craft-libs#1220 (open pull request) lets the app's served page name framing origins with `data-host-origins`. That should cover our cross-origin case and remove the relay hop, if we added the attribute when serving each app's page. I have not tested it against a real build. Separately, a stated compatibility policy for the contract version would help hosts.

**What I have checked.** GridCraft 0.19.1 and DeckCraft 0.18.1 opened a file from the encrypted drive, saved, and replaced it in place, on a local test setup on 2026-11-18. I have not checked this on a deployed host, or with FigCraft, FilmCraft, PdfCraft, CADCraft or WordCraft on the current builds.

If this is useful I'm happy to turn it into a short doc or a follow-up RFC, or to answer questions here.

(An AI agent helped me draft this.)
