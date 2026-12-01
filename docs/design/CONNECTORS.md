# Connectors: keeping pace with ArtCraft, opening desktop apps, and reaching other clouds

**Started 2026-11-26** from Nova's request. Read with `UPSTREAM.md` (D-24, bridge before build),
`OFFICE.md` §7 (the pinned Craft apps), `WEBCRAFT.md`, and `SLIM.md` (D-50: one way inside, every
standard at the edges).

**The premise, in Nova's words (11-26):** n3xu5 is "mostly one available connective-tissue
solution, a standards and collaboration body", and uses and contributes to ArtCraft and other open
projects "as user-facing solutions". It "exists to find gaps and tech debt, bridge them, then
slowly reduce the size of the gaps to near seamless; we sell temporary stopgaps and a method to
make them more permanent."

**D-51 (same day) sharpens it:** ArtCraft's community "has really become very close to what I
wanted n3xu5 to be", so n3xu5 focuses on the decentralized backend and adopts Craft apps as its
front ends, starting with **MailCraft in place of our own mail client** (§6).

So every section below has the same shape: **the gap, the stopgap n3xu5 runs today, the
permanent fix and whose code it lands in** (almost always upstream's). §7 collects them in one
ledger, which is also the list of what n3xu5 can honestly offer to others.

## 1. Keeping pace with ArtCraft's releases

**Measured 11-26** with `scripts/office-drift.sh` (new, read-only): of the 15 pinned apps, 11 are
behind their newest stable release, **38 releases in all**. CADCraft, FigCraft, FilmCraft and
GridCraft are current. The worst are EffectCraft (6 behind) and DesignCraft (5). Every app ships
roughly weekly; WordCraft and DeckCraft had releases the day before.

Our pins were last moved on 11-18 (OFFICE.md §7) and haven't been deployed. At upstream's pace,
hand-bumping is what made us fall behind, so the method changes:

1. **A weekly bump, tied to the weekly deploy.** Each Monday or Tuesday,
   `scripts/office-drift.sh --behind` lists what moved. For each, `scripts/fetch-office.sh <app>
   <version>` (checksums verified, as now). The browser check is the one in OFFICE.md §7: the app
   draws, and for bridged apps a file opens from Drive and saves back. What passes ships on
   Wednesday with everything else (`RUNBOOK-weekly-deploy.md`). What fails keeps its old pin and
   gets an upstream issue. This fits AGENTS.md rule 12: no timer of ours, the check rides the
   weekly runbook and the session brief.
2. **Who does it:** the drift report and the fetches are mechanical (OpenCode or Haiku). Reading
   each release's `HOSTING.md` for bridge changes, and the browser check, are Sonnet's.
3. **Guard the contract, not the version.** `craft-web-host` announces `version: "1"` in
   `<app>:ready`. `office.mjs` should accept a contract major it knows and, for any other, open
   the app without Drive (download-only) and say why, instead of breaking. Then a bump can never
   silently break saving. *(Queue row, small, Sonnet.)*
4. **Keep the previous version for an undo window.** OFFICE.md already floats this. With weekly
   bumps it becomes worth it: the last good folder stays one release, so a bad bump is reverted by
   a manifest edit, not a fetch.
5. **Upstream can make this cheaper for everyone.** Each release already has a `SHA256SUMS.txt` (and `.asc`). A
   small, stable `release.json` beside it (version, contract version, bridge yes/no, file types)
   would let any host, not just us, pin and check automatically, and would replace reading
   `HOSTING.md` by eye. That's a proposal for `craft-contrib` (`upstream/artcraft/`), Nova posts.

**Not yet decided:** whether the photo and audio apps that have no Drive bridge (§4) are worth
bumping weekly at all, since members can only open local files in them. The default here is yes,
because `/apps` lists them and an old build is a worse first impression than none.

## 2. "Open in the desktop app" from the browser

Members who have a Craft app (or LibreOffice, Krita) installed should be able to choose it from
Drive instead of the in-browser build. Three stages, each usable on its own.

### Stage 0: works today, no upstream change (the stopgap)

OFFICE.md §8's **Open in LibreOffice** is already the shape: the file is decrypted in the tab and
downloaded, the member edits it locally, and **upload edited version** encrypts it in the tab and
replaces the original. Generalising it is a label change, not new code (one way: `openLocally` in
`office.mjs`):

- The ⋯ menu offers **Open in desktop app** for any type a Craft desktop app, LibreOffice or Krita
  opens. The member's operating system picks the app by file association, which the Craft apps
  already register (`MimeType=` in their Linux desktop entries; checked in WordCraft and
  FilmCraft packaging).
- **A per-device preference:** "I have the desktop apps" (and which), kept in the browser's local
  storage, since it's a fact about this computer, not about the account. With it on, the desktop
  choice is listed first; off, the in-browser app is.
- The gap it leaves: a decrypted copy sits on the member's disk until they delete it, and the
  round trip is manual.

### Stage 1: a link the desktop app answers

**FigCraft already does this** for invite links: `figcraft://` is registered per user on Windows
(no admin rights), declared in `CFBundleURLTypes` on macOS and as `x-scheme-handler/figcraft` on
Linux (`figcraft/crates/collab-net/src/links.rs`). The Craft launcher deep-links too.

The upstream proposal: move that registrar into `craft-libs` so every app can declare
`<app>://open?…`, and agree what an `open` link may carry. Our position for that discussion:

- **A link never carries a credential, a key or file bytes.** It names a provider (an origin) and
  a document id. The app resolves it through `craft-cloud` (§3) with the account the member
  already set up (RFC-0025), and asks before contacting an origin it hasn't seen.
- A browser can't tell whether a scheme handler is installed. The page fires the link and, if the
  tab is still focused a moment later, offers "Didn't open? Get the app" (the launcher's
  download page). The Stage 0 preference decides which is offered first.

Stage 1 closes the gap fully for **unencrypted** providers (a group's WebDAV or Nextcloud folder)
as soon as those adapters land (§3). For n3xu5 Drive it needs Stage 2.

### Stage 2: the desktop app speaks n3xu5 Drive itself

A `craft-cloud` adapter for n3xu5 Drive that decrypts on the member's machine, so nothing
plaintext ever touches the server or sits in Downloads. It signs in with OIDC (§3) and unwraps the
member's keys locally, reusing n3xu5-rs's own Rust crypto (the same code as the web client's
WASM where possible).

**This is cryptography and sign-in, so it's the strongest model's to design and review**
(WORKFLOW.md §3), and a design note comes before code. It's also the biggest single step toward
"near seamless": the same adapter would let any Craft app, web or native, open encrypted files.

## 3. Cloud connectors: what upstream already decided

The most important finding of this survey: **ArtCraft has already designed the connector layer,
and it's vendor-neutral.** n3xu5 doesn't need its own; it needs to fit into theirs.

- **RFC-0024, "Cloud documents across the suite"** (merged 11-13) and **`craft-cloud`**
  (craft-libs#160, merged 11-17): traits for files, sharing, contacts, calendars and mail, built on
  WebDAV, CardDAV and CalDAV, "no type here names a vendor". Native apps talk to providers
  directly through adapters; CollabCraft is one optional hosted backend; `craft-cloud-local` is the
  reference adapter. Conflict handling is an acceptance test every adapter must pass (`If-Match`
  where the protocol has it).
- **RFC-0025, "Suite accounts and tokens"** (merged 11-13) and **`craft-suite-account`**
  (craft-libs#665, merged 11-18): one account list per computer, secrets in the OS keychain. Each
  provider adapter owns its own sign-in flow. Web builds are out of scope: "web sessions belong to
  the hosting gateway".
- Already merged: **`craft-dav`** (WebDAV/CalDAV/CardDAV responses, from MailCraft, #975).
- **Open, not merged:** `craft-nextcloud` (#54), **`craft-cloud-google-drive`** (#2452, 11-21),
  synced cloud folders as places (#243). The plain WebDAV adapter and the bridge from `Files` to
  the pages' `CloudBackend` are named in RFC-0024 as the next step, with no PR found yet.
- **Left open by RFC-0024:** "the web gateway's hosting and session model" (its boundary 4).

**Where n3xu5 fits, in order of how much it helps others:**

1. **The web gateway is the gap we've already filled.** n3xu5's Drive bridge (`office.mjs` over
   `craft-web-host`) is a working web gateway: the host page holds the session and the keys, the
   app gets bytes and hands bytes back. Writing up how it works (origins, the relay, the CSP,
   what the app is never given) as an input to that open question is the most useful thing we
   can send upstream, and it's documentation, not code. Draft in `upstream/artcraft/`; Nova posts.
2. **A generic OIDC sign-in for adapters.** RFC-0025 leaves each provider's sign-in to its
   adapter. An adapter that signs in with any standard OIDC provider (device flow for desktop,
   authorization code with PKCE elsewhere) works for n3xu5, Nextcloud, Keycloak, Authentik,
   Kanidm and every other OIDC server at once. It's the "support every standard" half of D-50,
   and n3xu5's own IdP is the test server. Sign-in work: strongest model.
3. **Help land the WebDAV adapter, don't duplicate it.** wdunn001 holds that track (RFC-0024).
   Our part is testing it against n3xu5's WebDAV (if we expose one, see below) and filing what
   breaks.
4. **The n3xu5 Drive adapter** (§2, Stage 2), last because it's the hardest and only helps n3xu5
   members until other encrypted hosts copy the pattern.

**Should n3xu5 Drive speak WebDAV?** For *encrypted* files, a plain WebDAV view would serve
ciphertext, which no ordinary client can use, so no. For a **group's or site's public files**
(SITES.md, members' pages) it would make every WebDAV client, every Craft app and every file
manager a way in, at little cost. Worth a short design note before anything is built.

## 4. Photos: Google Photos, self-hosted libraries, and LightCraft

**What LightCraft and PhotoCraft can do from n3xu5 today:** run in the browser and open local
files only. Neither is wired to Drive here yet (newest releases checked 11-26: LightCraft
0.21.1, PhotoCraft 0.23.1). **Corrected 11-27:** LightCraft 0.21.1 *does* have a bridge of its own
(`apps/lightcraft-web/src/host.rs`, lightcraft#2270, closed), documented in that tag's `docs/web.md`
rather than `HOSTING.md`, which is why the 11-26 check missed it; PhotoCraft's is in progress
upstream (photocraft#9593, PR #13515 with an `?embed=<origin>` gate). LightCraft has a
catalog (`crates/catalog`, `faces`, `geocode`, `scenes`), so it's a photo-library app at heart,
and an earlier PR wiring it to CollabCraft (lightcraft#2060) was closed on 11-04 to come back
against `craft-cloud`. So the upstream ask is to move LightCraft's own bridge onto `craft-web-host`, and
for PhotoCraft to review the work already open rather than duplicate it (`upstream/artcraft/0008`). For
us: try pinning LightCraft 0.21.1 against its own bridge (PLAN-2026-11 row 0.8, step 2).

**Google Photos is the hard case, by Google's choice.** Since 31 March 2025 the Library API only
reaches media the calling app uploaded itself; the read-all scopes were removed. To let a person
pick from their whole library, an app uses the **Picker API**: the person selects items in
Google's own picker, and the app gets just those. Uploads still work (`photoslibrary.appendonly`).
For a whole library, the route is **Google Takeout**, a zip export.

That doesn't fit `craft-cloud`'s browsable `Files` well. So the bridge splits by direction:

| Want | How | Where it lives |
|---|---|---|
| Pick a few photos from Google Photos into LightCraft | Picker API, run by the **host page** (the web gateway), bytes passed over the bridge | n3xu5's host page; native apps get it through a Google adapter beside #2452 |
| Move a whole Google library out | Takeout zip, unpacked in the browser (`craft-zip`), encrypted into Drive with its JSON sidecars (dates, places, albums) kept | n3xu5 Drive import, the same as any other import |
| Send edited photos back to Google | Upload (append-only scope) | adapter |

Offered **beside** the self-hosted options, not instead of them (D-49, "beside the mainstream").

**Self-hosted photo libraries, and how each maps onto `craft-cloud`:**

| Library | Licence, shape | Way in | Fit |
|---|---|---|---|
| **Immich** | AGPL, the most active self-hosted Google Photos replacement | REST API with scoped API keys; **OIDC sign-in** (so n3xu5's IdP can sign people in); "external libraries" index a folder on disk | An adapter implementing `Files`: albums as folders, originals as documents, `create` as upload. No WebDAV in core (only third-party wrappers) |
| **Ente** | AGPL, **end-to-end encrypted**, self-hostable server | Its own E2EE API | The closest to our privacy bar (`feedback`: Signal-level). Its encryption means an adapter must decrypt client-side, like ours, so it's a natural partner for the encrypted-adapter pattern in §2 Stage 2 |
| **Nextcloud** (Photos, Memories) | AGPL | WebDAV | Covered by `craft-nextcloud` (#54) with no photo-specific work |
| **PhotoPrism** | AGPL (with a paid tier) | REST API, a built-in WebDAV server, OIDC in recent versions *(from memory, not checked)* | Covered by the generic WebDAV adapter |
| **Piwigo, LibrePhotos** | GPL / MIT | REST APIs | Lower priority; their communities are smaller |

**Recommendation:** lead with **Immich** (biggest user base, OIDC, a clean API) and **Ente**
(the privacy match), reach everything WebDAV-speaking through the generic adapter, and treat
Google Photos as import and pick, never as a sync. Each adapter is an upstream PR to `craft-libs`
under RFC-0024's rules (vendor-specific crates are allowed; the shared contract stays neutral),
not n3xu5 code.

**Jellyfin** (D-41) is the same question for video and music: its API and OIDC (through a plugin)
would let FilmCraft and SoundCraft open media from it. Not surveyed here.

## 5. WebCraft as a dashboard for web admins

Nova's aim: WebCraft can become "a web dashboard for all web admins across services small and
large, or clearnet, Tor, I2P". The way to get there without writing a connector per service is to
pick **a few standard protocols that reach most services**, and to use `craft-cloud`'s `Files`
for every one that's a file store (one way: SLIM.md).

### Publishing a site (where the files go)

| Target | Standard | Reaches | Notes |
|---|---|---|---|
| Any WebDAV server | WebDAV (RFC 4918) | Nextcloud, ownCloud, Apache/nginx DAV, many hosts | The `craft-cloud` adapter (§3) |
| Git | git over HTTPS or SSH | GitHub Pages, Codeberg Pages, GitLab Pages, Gitea, Cloudflare Pages and Netlify (both deploy from git) | The largest reach for the least code; a Rust git library, not a shell-out |
| Object storage | S3 API | Cloudflare R2, Backblaze B2, MinIO, Garage, AWS | One adapter covers all; R2 and B2 are already ours |
| SFTP (and FTPS) | SSH File Transfer / RFC 4217 | Shared hosting, which the Dreamweaver request (#2220) asks for most | FTP without TLS: read-only import at most |
| n3xu5 sites | our host bridge | members' pages (SITES.md) | What WEBCRAFT.md §5 already plans |
| **Tor onion service** | a folder served by Arti | `.onion` | Arti (Tor in Rust) has hosted onion services since 1.2 (2024); Tor still hadn't called it production-ready in what was found. Start with "export a folder for your onion service" and the C tor setup, offer Arti when it is |
| **I2P** | SAM v3 bridge to a router | eepsites | No Rust router checked; i2pd's SAM interface is the standard way in. Export-a-folder first, like Tor |
| IPFS | CAR files, the Kubo RPC API | IPFS gateways, pinning services | A content-addressed export; pinning services speak a common Pinning Service API |
| Gemini, Gopher | plain files | small-web capsules | A different export format (gemtext), not a connector |

### Running a site (the "admin dashboard" half)

These read state rather than push files. Each is a standard many services already speak:

- **DNS:** RFC 2136 dynamic updates (BIND, Knot, PowerDNS) plus the big providers' APIs. Prior
  art to borrow from rather than rewrite: octoDNS and DNSControl's provider lists.
- **TLS:** ACME (RFC 8555), for showing certificate state and renewing it.
- **Uptime and health:** plain HTTP checks, and reading Prometheus or OpenTelemetry endpoints
  where a service exposes them. ArtCraft's roadmap index (#2174) already names Upptime as a part to
  borrow for its site-builder request.
- **Privacy-respecting analytics:** the APIs of Plausible, Umami and GoatCounter (all open). Not
  session recording (WEBCRAFT.md §1 explains why we'd stay clear of that).
- **Content:** Micropub and Webmention (IndieWeb), the WordPress REST API, and ActivityPub
  for publishing to the fediverse.
- **Agents and the long tail: MCP.** Many services now publish an MCP server. ArtCraft apps
  already *serve* MCP (`craft-mcp-server`); WebCraft as an MCP **client** would reach any of them
  without a connector of ours. This is the strongest "every standard" lever, and the riskiest: an
  MCP server is someone else's code, so each one needs the member's explicit go and a narrow
  permission, like AutoCraft's per-repo write approval (WEBCRAFT.md §7).

**What this is not:** a hosting control panel with root on anyone's server. WebCraft reads and
publishes through each service's own front door with the member's own credentials (RFC-0025's
keychain), and nothing goes through n3xu5's server unless the member chose n3xu5 as the host.

**Where it lands:** the publish targets are craft-libs material (every Craft app that exports
files benefits), so they're upstream PRs once WebCraft is a candidate app. The dashboard half is
WebCraft's own. Neither starts before WebCraft's MVP (its `docs/gaps.md`).

## 6. Are we supporting as many standards as we can?

A short audit against D-50. ✅ supported, ◐ partly, ✗ not yet.

| Area | Standard | n3xu5 today |
|---|---|---|
| Sign-in | OIDC provider | ✅ (`SSO.md`) |
| Sign-in | accepting outside sign-ins (D-49) | ◐ in progress |
| Files | WebDAV | ✗ (§3: for public files only) |
| Files | S3 | ◐ we use it (R2, B2), we don't offer it |
| Office formats | OOXML, ODF, PDF | ✅ through the Craft apps and LibreOffice; ODS write is upstream's gap (`0003-gridcraft-ods.md`) |
| Contacts, calendars | CardDAV, CalDAV | ✗ (upstream has `craft-dav`, `craft-ical`, `craft-vcard`) |
| Mail | JMAP, IMAP | ◐ (the mail bridge). **D-51:** MailCraft becomes the client; its browser build speaks JMAP, so n3xu5 serving JMAP is what lets it read our mail |
| Encryption | OpenPGP (RFC 9580) | ✅ (rPGP) |
| Chat | Matrix | ✅ bridged |
| Forum | ActivityPub (Lemmy) | ◐ spike |
| Photos | Immich API, Google Picker, Takeout | ✗ (§4) |
| Overlay networks | Tor onion, I2P | ✗ for n3xu5 itself (a separate decision, it changes the threat model) |
| Agents | MCP | ◐ ArtCraft apps serve it; we don't host or bridge it |

The biggest cheap wins are the ones where **upstream already wrote the parser** and only the
bridge is missing: CardDAV and CalDAV (`craft-dav` is merged), and JMAP.

## 7. The gap ledger (stopgap → permanent)

This is the "sell stopgaps and the method to make them permanent" list. Each row is something
n3xu5 runs or can run now, and where the permanent fix belongs.

| Gap | Stopgap n3xu5 runs | Permanent fix | Lands in | State |
|---|---|---|---|---|
| Hosts fall behind weekly Craft releases | `office-drift.sh` + weekly bump | a machine-readable `release.json` per release | craft-contrib proposal | drift script written 11-26 |
| A contract change could break saving | contract-major guard in `office.mjs` | a stated compatibility policy for `craft-web-host` | craft-libs | proposed |
| No desktop handoff | download → edit → upload edited version | `<app>://open` links + `craft-cloud` adapters | craft-libs (from FigCraft's registrar) | Stage 0 exists (LibreOffice) |
| Web builds have no gateway model | n3xu5's host bridge | RFC-0024 boundary 4, informed by our write-up | craft-contrib | to draft |
| Each adapter brings its own sign-in | n3xu5's OIDC IdP | a generic OIDC adapter sign-in | craft-libs | proposed |
| Photo apps can't open from Drive | local files only | `craft-web-host` in LightCraft and PhotoCraft | those repos | PLAN 0.8 step 2 |
| Google Photos API closed to third parties | Takeout import; Picker in the host page | nothing we can fix; Google's choice | — | — |
| Self-hosted photo libraries unreachable | none | Immich and Ente adapters | craft-libs | proposed |
| Our own mail client duplicates MailCraft (D-51) | our client, until MailCraft reads encrypted mail | JMAP on n3xu5d; OpenPGP encrypt/decrypt in MailCraft (its #30) | n3xu5-rs + MailCraft | decided 11-26 |
| Plaintext copies in Downloads | "delete the copy" instruction | encrypted Drive adapter (Stage 2) | craft-libs + n3xu5-rs | design first, strongest model |

## 8. Next steps (queue rows added 11-26)

1. **Weekly Craft bump** into `RUNBOOK-weekly-deploy.md`, first run for 12-02: drift report,
   fetches, browser checks (H for the fetches, S for the checks).
2. **Contract-major guard** in `office.mjs` (S, reviewed by C).
3. **Stage 0 "Open in desktop app"**: generalise Open in LibreOffice's label and list, add the
   per-device preference (S, reviewed by C).
4. **Upstream drafts, Nova posts each:** the web-gateway write-up (§3.1), the `release.json`
   proposal (§1.5), `<app>://open` links (§2 Stage 1), `craft-web-host` for LightCraft and
   PhotoCraft (§4). Drafts by S or C into `upstream/artcraft/`.
5. **Design notes before code** (C): the encrypted Drive adapter and its OIDC sign-in (§2 Stage
   2, §3.2); WebDAV for public files (§3).
6. **MailCraft (D-51):** survey what our mail client does that MailCraft doesn't; design JMAP on
   n3xu5d (C, it touches sign-in and encrypted mail); offer rPGP-based encrypt and decrypt to
   MailCraft's #30 (draft by C, Nova posts); then pin its web build like the others.
7. **Surveys left:** Jellyfin for FilmCraft and SoundCraft; whether n3xu5 itself should be
   reachable over Tor or I2P (a threat-model decision for Nova, not a connector).

## Not verified

- Upstream's state was read through the GitHub API on 11-26 (RFC texts, `craft-cloud`'s
  `lib.rs`, PR states, release lists, `HOSTING.md` at each newest tag). Nothing was built or run.
  Checked 11-27 (row 36): neither LightCraft's nor PhotoCraft's `main` depends on `craft-web-host` in
  the files read.
- Google Photos: Google's developer blog and updates page. Immich OIDC and API keys: Immich's docs.
  Arti: Tor Project release posts. PhotoPrism's OIDC, Ente's self-hosting and the I2P notes are
  from memory and need a check before anything is built on them.
- The Stage 0 claim that Craft apps register file associations was seen in Linux packaging for
  WordCraft and FilmCraft only.
