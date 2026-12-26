# Office documents on n3xu5: ArtCraft's apps (RS-70, D-23)

**Status (2026-10-30):** the survey is done, and the **first slice is built and checked in a
browser** (§6). The decision is D-23 in `tasks/00-RESTACK.md`.
**Status (2026-12-23):** live. Office documents shipped on 2026-10-30 with `office.n3xu5.art`
(`docs/TEST-DEPLOY.md`, the fourth redeploy that day); 12 Craft apps one release newer went out
on 2026-12-16. (Was: not deployed.)

## 1. What the apps give us (surveyed 2026-10-30, read-only)

Surveyed by reading WordCraft's source at `5b5810f`, and the other repos and releases through
the GitHub API. Nothing was built or run.

| App | Latest release | Web build in the release | Host bridge (`?host=parent`) |
|---|---|---|---|
| WordCraft (Word) | v0.12.0 | `wordcraft-web-0.12.0.zip`, 18.6 MB | yes |
| GridCraft (Excel) | v0.13.0 | `gridcraft-web-0.13.0.zip`, 8.0 MB | yes |
| DeckCraft (PowerPoint) | v0.12.0 | `deckcraft-web-0.12.0.zip`, 11.5 MB | **no** |
| PdfCraft (Acrobat) | v0.15.0 | `pdfcraft-web-0.15.0.zip`, 17.1 MB | yes |

Every release has a `SHA256SUMS.txt`. Releases come every few days (alpha). All four are
MIT or Apache-2.0, so there's no CLA: contributions are ordinary pull requests, and work that
affects several apps goes through an RFC in `storytold/craft-contrib` (RFC-0000: anyone may
open one, there's a 3-day comment period, and a second maintainer approves).

**The host bridge already exists**, and it's what n3xu5 needs. An app opened in an `<iframe>`
with `?host=parent` talks to its parent page over `postMessage`:
- `<app>:ready {version}` goes up once it's listening;
- `<app>:open {name, bytes}` comes down with a document;
- `<app>:save {name, saveAs, bytes}` goes up for every file it would otherwise download
  (Save, Save As, exports);
- `<app>:dirty {dirty}` reports unsaved changes;
- `<app>:failed {error}` reports a failed start.

`&author=` names the user for comments and tracked changes. It was built for a Nextcloud app
or a personal file server, so the host keeps the files, which is exactly our case.

**One restriction:** the bridge only talks to a parent page on the **same origin** as the app.

**No network use:** there's no HTTP client in WordCraft's crates. Hyperlinks open new tabs,
and the self-updater is desktop-only. The app needs only its own files.

## 2. The design question: where the app runs

**Same origin as the co-op site (rejected).** If `n3xu5.art/office/wordcraft/` served the app
next to `/files`, the browser would treat a large third-party WebAssembly app as fully trusted
by the co-op site. It could call `/api/*` with the member's session, and read the parent
page's JavaScript, including the unlocked user data key. A compromised release, or a bug,
would reach everything. Pinning and checksums prove we got the file we meant; they don't make
it safe to trust.

**Its own origin, `office.<coop domain>` (chosen).**
- **Nothing to steal there:** no cookies, no sessions, no APIs. It serves only the pinned app
  files.
- **Locked down:**
  ```
  default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self';
  style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; font-src 'self' data:;
  worker-src 'self' blob:; frame-ancestors https://<coop domain>; form-action 'none';
  base-uri 'none'
  ```
  `connect-src 'self'` covers loading its own WebAssembly, and that origin answers nothing
  else.
- **What the app sees:** only the one document the member opened, already decrypted in the
  member's tab. It sees no keys and can't reach the co-op site's session.

### The relay that makes this work today

Because the bridge requires the same origin, the co-op page can't talk to an app on
`office.<coop>` directly yet. So `office.<coop>` also serves a **tiny relay page of our own**
(`/relay.html`, a few dozen lines that we write and review), and the chain runs:

```
n3xu5.art/files (decrypts with the UDK)  ⇄ postMessage, origin-pinned ⇄
  office.<coop>/relay.html                ⇄ postMessage, same origin  ⇄
    office.<coop>/wordcraft/0.12.0/?host=parent&author=<handle>
```

- The relay only accepts messages whose `event.origin` is the configured co-op origin, and
  only posts to that origin.
- It passes `open`, `save`, `dirty`, `ready` and `failed` through unchanged.
- This needs **no upstream change**. Upstream support for a cross-origin parent (§4) later just
  removes the middle hop.

## 3. n3xu5's side of the work

1. **An `office` tenant kind.** It serves `static/office/<app>/<version>/` with the CSP above,
   plus `relay.html`, and 404s everything else. It's configured like the others
   (`[[tenant]] kind = "office"`) and named on the co-op tenant as `office = "office.n3xu5.art"`.
   It needs a DNS record and a Caddy route (Nova's step, like `beta`).
2. **`scripts/fetch-office.sh <app> <version>`.** It downloads the release's web zip and
   `SHA256SUMS.txt`, refuses on a mismatch, unpacks into `static/office/<app>/<version>/`, and
   records the version and checksum in `static/office/MANIFEST.json`. Upgrades are deliberate:
   bump, test, commit.
3. **Files: save over a file.** `POST /api/files?replace=<id>` stores a new ciphertext for an
   existing file, owner only, inside the quota. Today a save could only add a second copy. It
   could keep the previous version for an undo window (a choice for later).
4. **`office.mjs` on the co-op site** (JavaScript path; members without JS keep downloading and
   using desktop apps or `gpg`):
   - From the files list, "edit" decrypts the file with the UDK and picks the app from the
     extension (`.docx` `.odt` `.rtf` → WordCraft, `.xlsx` → GridCraft, `.pptx` → DeckCraft,
     `.pdf` → PdfCraft).
   - It opens the relay in an iframe, sends `open` after `ready`, encrypts each `save` and uploads
     it (replacing for a Save, a new file for Save As or an export), and keeps a leave-the-page
     guard while `dirty`.
5. **Shared documents** come with group-key files (files-explorer spec, round 6). They're the
   same flow with the group key instead of the UDK, plus the apps' own comments and tracked
   changes for asynchronous review.

**First slice "done when":** a member opens a DOCX from `/files` in WordCraft, edits and saves,
and the server's copy is still ciphertext that decrypts to the edited document. The
`office.<coop>` page can't reach `/api/*` (its CSP refuses, and a test checks the header).

## 4. Upstream contributions, in order

1. **A cross-origin parent for the host bridge.** Something like `?host=parent&parent=<origin>`:
   messages go to that origin and are accepted only from it. It's small, removes our relay
   hop, and helps any host that keeps its editor on a separate origin for the same reasons we
   do. It touches WordCraft, GridCraft and PdfCraft, so it's an **RFC** (draft in §5).
2. **A host bridge for DeckCraft**, ported from the other three (a pull request to DeckCraft
   alone).
3. **End-to-end-encrypted live co-editing**, the big one, also an RFC:
   - each app's command registry (already the single path for the UI, the CLI, the JSON
     control channel and MCP) emits operations;
   - the host encrypts them with the document's group key;
   - a relay forwards ciphertext only;
   - a CRDT or operational-transform layer in a shared crate (`craft-libs`) merges them, so
     every app gets multiplayer and no server ever reads a document.
   It fits `docs/design/TIME.md` §6's object model (signed, content-addressed, mergeable). We'd
   propose it, build it with them, and run it on n3xu5 first.

Posting an RFC or opening a pull request publishes under Nova's GitHub account, so each is
**Nova's go-ahead**, with the text reviewed first.

## 5. RFC draft: cross-origin hosts for the web bridge

> **Title:** Let the web apps' host bridge talk to a parent on another origin
>
> **Motivation.** WordCraft, GridCraft and PdfCraft can be embedded by a page that keeps their
> files (`?host=parent`), but only by a page on the app's own origin. A host that serves the
> editor from a separate origin, so the editor can't reach the host's sessions, APIs or keys
> (a file server with end-to-end encryption, for example), has to add a same-origin relay page
> in between today.
>
> **Proposal.** Add an optional `parent=<origin>` query parameter. When it's present, and the
> page is framed:
> - the bridge posts every message with `targetOrigin` set to that origin;
> - it accepts only messages whose `event.origin` equals it;
> - `parent` must be an `https://` origin (scheme, host, optional port, nothing more) or the
>   bridge refuses to start (`<app>:failed`);
> - without `parent`, behaviour is exactly as today.
>
> The messages themselves don't change. A malicious parent gains nothing new: it can already
> hand the app any file and receive what the app saves.
>
> **Scope.** The three apps with a bridge, plus DeckCraft's new one. Shared parsing and
> validation could live in a small `craft-libs` crate.
>
> **Prior use.** n3xu5 (a co-op's self-hosted, end-to-end-encrypted services) embeds the apps
> this way and would contribute the implementation.

## 6. The first slice, as built (2026-10-30)

- **`scripts/fetch-office.sh`** pins WordCraft v0.12.0, verified against the release's
  `SHA256SUMS` (`4cf6808b…`) and recorded in `static/office/MANIFEST.json`. The 49 MB of unpacked
  files are gitignored; `just image` re-fetches and re-checks them.
- **`crate::office`** is the office tenant (`kind = "office"`, `[tenant.office] parent = …`).
  It serves the pinned files and our relay (`/relay.html`, `/relay.js`) and nothing else.
  - **The app's CSP** allows Trunk's inline loader by SHA-256, hashed at startup from the
    pinned `index.html`, so a version bump needs no CSP edit.
  - **Caching** and the `.wasm` MIME type follow the build's `HOSTING.md`.
- **Files:** `POST /api/files?replace=<id>` saves over a member's own file.
- **`/office.mjs` on the files page** (with JS on and an office host configured) uses the data
  key `files.mjs` unlocked, lists the documents an app can open, and runs the editor full-window.
  Each save is encrypted before upload: Save replaces the file, Save As and exports add one.
- **Found on the way:** `GET /auth/session` (`whoami`) had never been ported, and `files.mjs`,
  `mail.mjs` and `keys.mjs` all call it while unlocking the data key. So browser unlock failed on
  n3xu5d. It's ported and checked against the reference (`account-api.toml`).
- **Checked in a real browser** (local test mode on `*.localhost`, the real WordCraft build):
  - WordCraft starts under the strict CSP with no violations.
  - From the co-op files page through the relay: `ready` arrives, the document opens, an edit
    reports `dirty`, and Save returns the edited bytes to the co-op page (`saveAs: false`, the
    replace case).
  - The co-op page can't read the office frame (`SecurityError`).
- **Not yet checked in a browser:** `office.mjs`'s own encrypt and upload with a real unlocked
  key (the replace API itself is covered by `tests/office.rs`). That's for the first real test
  on the deployment.
- **To switch it on:** an `office.n3xu5.art` A record and Caddy route, then the tenant block in
  `deploy/n3xu5d.test-deploy.toml` (commented out there).

## 7. The whole suite (checked 2026-11-05)

Nova: members should be able to use *all* of the Craft apps through n3xu5. Every one has a web build
in its latest release. Host bridges, from each repo's tree and GitHub code search:

- **Bridge, so files can open from and save to Drive:** WordCraft, GridCraft, DeckCraft, PdfCraft,
  FigCraft, CADCraft, FilmCraft.
- **No bridge found, so they can run but only open and download files locally:** PhotoCraft,
  VectorCraft, DesignCraft, LightCraft, SoundCraft, EffectCraft, MaterialCraft, TextureCraft. The
  shared `craft-web-host` crate in `storytold/craft-libs` makes adding one a small upstream PR.

`/apps` lists all fifteen and runs them from the office host, with files staying on the member's
device. `/files` opens WordCraft, GridCraft, DeckCraft, PdfCraft, FigCraft and CADCraft files through
the bridge, encrypted. FilmCraft has a bridge too, but its project files aren't wired up yet.

The apps are 640 MB unpacked, so they're no longer in the image: `redeploy.sh` ships new versions to
`/opt/n3xu5d/office`, mounted read-only at `/office` (`assets = "/office"` in the tenant).

**Checked 2026-11-05 under the strict CSP, in a browser with no real GPU:** no CSP violations or
panics in any of the fifteen. Seen drawing their interface: DeckCraft, LightCraft, CADCraft,
VectorCraft (the older WordCraft, GridCraft and PdfCraft were checked earlier). EffectCraft started
and opened a project. FigCraft, FilmCraft, DesignCraft, PhotoCraft, SoundCraft, MaterialCraft and
TextureCraft didn't finish drawing in that browser, so they still need a look on a real GPU.

**Correction, same day:** a `host.rs` in a repo isn't the same as a bridge in the pinned release. Of the
bundled builds, only WordCraft, GridCraft, PdfCraft and CADCraft contain one (`<app>:ready` in the
wasm). DeckCraft's landed after v0.15.1; FigCraft and FilmCraft don't have it in their builds either.
`office.mjs` lists only those four, so `.pptx` files download from Drive for now. When a new release
has `deckcraft:ready`, pin it with `scripts/fetch-office.sh`, add its extensions back and set its flag
in `apps/craft.rs`. New Spreadsheet was checked in a browser and works, opening straight to a blank sheet.

**Checked 2026-11-11 (PLAN 0.8, step 1), nothing pinned yet.** Every app had a new release on 11-09 or
11-10 (WordCraft 0.17.0, GridCraft 0.18.0, PdfCraft 0.20.0, CADCraft 0.19.0, DeckCraft 0.17.0, FigCraft
0.17.0, FilmCraft 0.19.0, PhotoCraft 0.22.0 and the rest). From each release's own `HOSTING.md`:

- **Document the parent bridge (`?host=parent`):** WordCraft, GridCraft, PdfCraft, CADCraft, and now
  **DeckCraft, FigCraft and FilmCraft** too. So `.pptx` and FigCraft files could open from Drive once
  these are pinned and tried.
- **Don't:** PhotoCraft (so PSD still needs the upstream PR), VectorCraft, DesignCraft, SoundCraft,
  EffectCraft, MaterialCraft, TextureCraft. LightCraft's build contains `lightcraft:ready` but its
  `HOSTING.md` says nothing, so it's unknown until tried.
- **The bridge moved into the shared `craft-web-host` crate** (storytold/craft-libs#420), with a
  contract version (`version: "1"` in `<app>:ready`), a `saved` message, and a second transport: "page
  host mode" (`data-host="page"` on a canvas, DOM events instead of `postMessage`, no iframe). The
  message names are built at run time now, so **grepping the wasm for `<app>:ready` no longer proves
  anything** (it found none in WordCraft 0.17.0, which has the bridge); read `HOSTING.md` and try it
  in a browser instead.
- **Before pinning:** read craft-web-host's README for what changed against what `office.mjs` sends
  ("a host sends `bytes`, not a `File`"), pin one app (`scripts/fetch-office.sh wordcraft 0.17.0`), open
  and save a real file in a browser with an unlocked key, then do the others. The cross-origin limit
  (§5's RFC) still stands: the bridge answers only a same-origin parent.

**Pinned 2026-11-18 (queue row 2), not deployed.** WordCraft 0.18.1, GridCraft 0.19.1, PdfCraft 0.21.1,
CADCraft 0.20.1, DeckCraft 0.18.1, FigCraft 0.18.1 and FilmCraft 0.20.1, each checked against its release's
`SHA256SUMS`. LightCraft stays at 0.18.1 because its `HOSTING.md` still says nothing about a bridge. *(Stale, 11-27: 0.21.1 has a bridge of its own, documented in its `docs/web.md`; see CONNECTORS.md §4.)*

- **Contract:** checked against craft-web-host's README. `office.mjs` already matched it (`ready`, `open`
  with `bytes`, `save`, `dirty`, `failed`), except it never sent `saved`. It now answers
  `<app>:saved {id}` after a stored save that carried an `id`.
- **Drive now opens** `.pptx`, `.potx`, `.ppsx` and `.deckcraft` in DeckCraft, `.figcraft` in FigCraft and
  `.fcproj` in FilmCraft (`EXTENSIONS` in `office.mjs`, the flags in `apps/craft.rs`).
- **Checked in a browser** (local test mode: the co-op on `localhost`, the office on `127.0.0.1`, a seeded
  member whose keys were made in the browser):
  - a `.pptx` uploaded encrypted, opened from Drive in DeckCraft with both slides, edited, saved, and
    replaced in place (10 → 11 KB, no copy);
  - a new GridCraft sheet saved to Drive as `Book1.xlsx`, then reopened from Drive with its value intact.
- **Not checked:** FigCraft and FilmCraft (they need a real GPU), PdfCraft, CADCraft and WordCraft on the
  new builds. An `.xlsx` made outside the browser and pasted in by hand failed to open ("not a valid zip").
  The same path opened `Book1.xlsx`, so that's most likely a damaged test copy, but it isn't proven:
  retry with a real file on the first test after deploy.
- **Ships** with the next weekly deploy (`redeploy.sh` copies new versions to `/opt/n3xu5d/office`). The
  old version folders stay in `static/office/` until `bin/devops-clean.sh` clears them.

## 8. Open in LibreOffice (D-24, built 2026-11-18)

UPSTREAM.md §2 promised LibreOffice beside the Craft apps; this is it. GridCraft 0.19.1 opens `.ods` as
values only and can't write it (`upstream/artcraft/0003-gridcraft-ods.md`), so until upstream's ODS
work lands, Calc files need a desktop path.

- **What it does:** for `.ods`, `.odt`, `.odp`, `.xlsx`, `.docx` and `.pptx`, Drive's ⋯ menu and the
  `/files` editor panel offer **Open in LibreOffice**. The file is decrypted in the tab and downloaded
  under its own name, and a small dialog takes the edited copy back: **upload edited version**
  encrypts it in the tab and saves over the original (`POST /api/files?replace=<id>`, or a shared
  folder's revision check). A file of another type (say the member saved as `.xlsx`) becomes a new file
  beside it instead.
- **One way:** `openLocally` in `office.mjs` reads and saves through the same `io` as the in-browser
  apps (`editorIo` in Drive, `personalFile` on `/files`). No new encryption code.
- **Order:** LibreOffice is listed first. For `.ods`, GridCraft's option carries one line: "opens the
  data; formulas and formatting stay in the original; saving makes an .xlsx copy" (`caveat()`).
- **Only where an office host exists:** Drive loads `office.mjs` only when the site has one, so a site
  without an office host has no LibreOffice option either (it still has Download).

**How to, for members:**

1. In Drive, open the ⋯ menu on the file and choose **Open in LibreOffice**. Your browser downloads a
   decrypted copy.
2. Open that copy in LibreOffice, edit, and save it. Keep the same format: if LibreOffice asks, choose
   to keep the current one.
3. Back in the dialog, choose **upload edited version** and pick the saved file. It's encrypted in your
   browser and replaces the original.
4. Choose **done**, then delete the downloaded copy from your computer: it isn't encrypted.

**Checked in a browser 2026-11-18** (local test mode: the co-op on `localhost`, the office on
`127.0.0.1`, seeded `bob` with keys made in the browser). A small `.ods` made by LibreOffice (a
formula cell `=B2*2`) was uploaded through Drive's own file input; Open in LibreOffice downloaded
exactly its bytes; a copy edited by LibreOffice (headless, the input changed from 3 to 5, so the
formula reads 10) went through upload edited version as `?replace=1`. Drive still listed one file,
stored as ciphertext (28 bytes larger), which decrypted to the edited bytes. `/files` showed both
options with the caveat line.

**Not checked:** the OOXML types and `.odt`/`.odp` beyond their listing (same code path), a shared
folder's revision conflict through this dialog, and a member's real desktop LibreOffice opening the
download (headless LibreOffice stood in).

## 9. MailCraft, and apps from outside `storytold` (D-51, 2026-11-26)

MailCraft (`UCSLabs/mailcraft`) is hosted the same way. `fetch-office.sh` now takes each app's
GitHub owner from `owner()` (default `storytold`) and records it in the manifest's `source`, which
`office-drift.sh` reads. Where an app signs its releases, `release_keys()` pins its ed25519 keys and
the fetch refuses a `SHA256SUMS.txt` without a valid `.sig` (checked with openssl; MailCraft's keys
are its `RELEASE_KEYS` at v0.15.0). Pinned: MailCraft 0.15.0. Its design and the road to reading
n3xu5 mail in it: `MAILCRAFT.md`.

**Bumped 2026-11-27 for the 12-02 deploy (queue row 33, the first weekly bump).** `office-drift.sh`
found 11 apps behind by 38 releases. Each was fetched and verified: DeckCraft 0.19.1, DesignCraft 0.21.1,
EffectCraft 0.25.1, LightCraft 0.21.1, MaterialCraft 0.4.1, PdfCraft 0.22.0, PhotoCraft 0.23.1, SoundCraft
0.20.1, TextureCraft 0.6.1, VectorCraft 0.24.1 and WordCraft 0.19.1.
- **The bridge editors** (WordCraft, DeckCraft, PdfCraft): the `<app>:ready` rows and the contract version
  in `HOSTING.md` are unchanged ("1").
- **Browser check** (local test mode: the co-op on `localhost`, the office on `127.0.0.1`), under the
  office CSP:
  - WordCraft, DeckCraft, PdfCraft and VectorCraft drew their start screens with no console errors.
  - PhotoCraft, DesignCraft, SoundCraft, EffectCraft, MaterialCraft and TextureCraft loaded their wasm
    with no CSP errors. The only 404s were optional files.
  - LightCraft loaded but was too heavy to screenshot in the pane (no real GPU).
- **Not checked this time:** opening and saving a Drive file through the new WordCraft, DeckCraft and
  PdfCraft. The contract is unchanged, but retry one save with a real file on the first test after the
  deploy.
- **LightCraft 0.21.1** has a bridge of its own (CONNECTORS.md §4). It is pinned, not yet wired to Drive.
