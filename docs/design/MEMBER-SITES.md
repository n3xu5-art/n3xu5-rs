# Member sites: publishing from WebCraft (design, D-53, 2026-11-28)

**Status (2026-12-23):** built (RS-118 to RS-123, 2026-11-30 to 12-01) and live since the
2026-12-02 deploy (`a624eb8`): `deploy/member-sites.sh sites` ran and WebCraft was registered as a
client (`docs/TEST-DEPLOY.md`). Was: not deployed, RS-124 waiting on the window. How the build differs from the text
below: the fresh sign-in is OIDC `prompt=login` through `/sites/login?fresh=1&return=…` (stricter
than `max_age=600`); a session keeps its sign-in's `amr` (migration 0034) so an approval records
it; the approval page doesn't link to the draft itself, since only the draft's hash is kept (the
person opens the link WebCraft gave them). Was: design, not built. Nothing here deploys before a Wednesday window with Nova's go
(AGENTS.md rule 3). Sign-in, migrations and the approval gate are strongest-model work
(WORKFLOW §3). Briefs RS-118 to RS-124 in `tasks/TASKS.md`.

**Why:** WebCraft carries a site from the designer to the client and keeps it (WebCraft
`docs/design.md` §14). Its `Host` interface (§14.5: `draft`, `promote`, `versions`, `restore`,
`notes`) needs an n3xu5 provider (brief WC-16g), and that provider needs this API. The first
clients are Nova's parents' sites, now drafts on a Cloudflare Worker in `WebDev/p0rkch0p`.

**What it must give WebCraft:**

- upload a site's files as a private draft at an unguessable address that serves the review
  layer;
- make a draft the live site, which only a person can do;
- list versions, and put an old one back;
- take review-note snapshots from reviewers and list them for the site's people;
- sign in with n3xu5 (the existing OIDC provider), with a token for one site only.

## 1. What exists today, and what this adds

- **Member pages** (`crates/web/src/user_pages.rs`, RS-32):
  - one Markdown or HTML file per slug, at `<handle>.n3xu5.art` (the homepage) and
    `/p/<slug>` (three more);
  - written through the account page and `/api/account/page`, kept in the `pages` store
    namespace;
  - served cookie-free, under `member_csp`'s sandbox (scripts run, nothing reaches past the
    page);
  - publishing is **by request** (11-06): an account made without an invite can't publish while
    `[pages] open_signup_publish` is off, because there is no abuse-image matching yet;
  - a CP-11 hold freezes a page and serves `451`.
- **TLS:** Caddy holds one wildcard certificate, `*.n3xu5.art`, through DNS-01 with a Cloudflare
  token of its own (`deploy/member-sites.sh`).
- **This adds sites:** many files (pages, styles, scripts, pictures, fonts), versions, drafts,
  review notes, and more than one person per site. Member pages stay as they are. A later step
  may let a member serve one of their sites at `<handle>.n3xu5.art` instead of their pages; it
  isn't part of this build.

## 2. Names and addresses

**Decided 2026-12-01 (Nova: "Keep those addresses"):** `<name>.<handle>.n3xu5.art` for sites and
`<secret>.drafts.n3xu5.art` for drafts.

- **A site** has a name, the same rules as a slug (lowercase `a-z 0-9 -`, 1 to 32 characters),
  unique per member. It belongs to one member, its **host**: the site's storage counts against
  the host's quota, and the host's handle is in its address.
- **The live site:** `https://<name>.<handle>.n3xu5.art/`.
  - D-41 already gave a member `media.<handle>.n3xu5.art`, so `media` is a reserved site name.
  - A site's own domain (Doug's, say) comes later, through `DOMAINS.md` §2, on the same
    certificate path as below.
- **A draft:** `https://<secret>.drafts.n3xu5.art/`.
  - `<secret>` is 26 characters of base32 (128 random bits). Its own host means the site's
    absolute links (`/style.css`) work unchanged, and a draft's scripts and storage are apart
    from the live site's.
  - `drafts` joins `RESERVED_HANDLES`. The weekly runbook first checks that no live member holds
    it.
  - The secret is the only key. WebCraft's gate page (a shared word) stays what §14.4 calls it:
    theater.
- **Certificates:**
  - Drafts get one more DNS-01 wildcard, `*.drafts.n3xu5.art`, like the one already held. A
    draft's name never reaches a certificate log.
  - Live sites and later custom domains get **on-demand TLS**, one certificate per name. Caddy
    first asks n3xu5d (`GET http://127.0.0.1:<port>/tls/ask?domain=`), which says yes only for a
    site that exists and isn't held. Live names are public anyway.
  - On-demand is a second way of getting certificates. Its reason (standard: a custom domain
    can't use our DNS token) goes into `SLIM.md` when RS-124 builds it.

## 3. People and roles

- **owner:** approves going live, puts an old version back, adds and removes people, deletes the
  site. The host is always an owner. The client becomes one at handover.
- **editor:** uploads drafts, reads notes, and asks for a version to go live. The designer is an
  editor once she hands the site over.
- Every person is a n3xu5 account. Under D-49 that can be one opened with Google or GitHub, so a
  client needs no new password.
- An owner adds someone by handle. The person accepts on their own `/sites` page, so nobody is
  added without knowing.
- Since 2026-12-30, owners do this on the site's share sheet, `/share/site/{id}` (SHARING.md §11). An owner
  can also take the site offline there. The versions stay.
- Roles are read **on every request**: removing someone ends their token's use at once.

## 4. Sign-in and the site token

**WebCraft is a public native client** (SSO.md "Native apps and games": system browser, PKCE
S256, loopback redirect `http://127.0.0.1/callback`). It is registered `webcraft`, `--public
--first-party`. Registering it is a production step (RS-124).

**Scopes:**

| Scope | Meaning |
|---|---|
| `site:<id>` | this site only, with the caller's role on it |
| `site:pick` | at the authorize step, the person picks one of their sites, or makes a new one if they may publish (§7). The token comes back with `site:<id>`, and the token response's `scope` says which (RFC 6749 §5.1) |

- **The authorize endpoint** refuses `site:<id>` with `invalid_scope` when the person isn't on
  that site.
- **Being first-party**, WebCraft gets no consent page for `site:<id>`. With a live sign-in at
  `sso.n3xu5.art`, the browser comes straight back. The picker is a page only for `site:pick`.
- **A token carries one site scope at most.** A designer with ten sites holds ten tokens, so a
  leaked token reaches one site.
- **Tokens are the ordinary ones:** a row in `oidc_tokens` with the `site:<id>` scope, one hour,
  no refresh token (SSO.md). When one expires, WebCraft opens the browser again, which is one
  redirect while the IdP session lasts. A refresh token for native clients is a separate
  question, for whoever writes D-49's design; this design doesn't need one.
- **WebCraft keeps the token in the keychain** (§14.5). Its MCP tools never see it. An agent
  asks WebCraft to make a draft, and WebCraft calls the API.
- **Each API request checks**, in this order, all with the same `401` (`WWW-Authenticate: Bearer
  error="invalid_token"`, as JMAP.md §3): the bearer's hash is in `oidc_tokens` and not expired;
  its client is `webcraft`; its scope holds `site:<id>` for the `{id}` in the path. Then, with
  fixed `403` text: the member isn't disabled; they are on the site; their role allows the
  action. Between the first two of these, the server answers `401` if the member may not use the
  client any more (`oidc::may_use`). A held site answers `451` to everything except reading notes and versions.
- **A session cookie is never accepted on the token API, and a token never on the pages of §5.3.**
  Each surface takes one kind of credential.

## 5. Endpoints

All JSON replies and errors follow D-43 (`ApiError`, `{"error": …}`). Times are Unix seconds.
`{id}` is a site's number, `{v}` a version's, `{n}` a note's.

### 5.1 The API WebCraft calls (on the co-op origin, `Authorization: Bearer`)

| Method and path | Role | Does |
|---|---|---|
| `GET /api/sites/{id}` | editor | name, live address, the caller's role, the limits of §7, the quota left, and `"can": ["draft","promote","versions","restore","notes"]` for the `Host` provider |
| `POST /api/sites/{id}/drafts` | editor | body: `{"label": "…", "files": [{"path", "sha256", "size"}], "review": [{"path", "sha256", "size"}]}`. `files` is what goes live; `review` (optional) is the review build's files, served only on the draft host (§6, "the review layer"). Checks every path and type (§6) and the totals against quota, and makes an open draft. Answers `{"version": v, "missing": ["<sha256>", …]}`: the blobs the site doesn't hold yet |
| `PUT /api/sites/{id}/blobs/{sha256}` | editor | the raw bytes of one missing blob, with `Content-Length`. Refused before reading on a size the draft didn't declare, a full quota or disk (D-47). The hash is checked as it's written, and a mismatch keeps nothing |
| `POST /api/sites/{id}/drafts/{v}/finish` | editor | refused while a blob is missing. Makes the draft reachable and answers `{"url": "https://<secret>.drafts.n3xu5.art/", "expires": t}`. **The secret is shown this once**; the database keeps its SHA-256 |
| `POST /api/sites/{id}/drafts/{v}/link` | editor | a new secret for the draft. All the old links of the draft die, also those from its share sheet |
| `POST /api/sites/{id}/drafts/{v}/close` | editor | the link dies. The version and its notes stay |
| `GET /api/sites/{id}/versions` | editor | every version: `kind` (`draft`, `live`, `past`), label, who made it, when, files, bytes, `live_from` and `live_until`. Newest first, 100 a page (`?before=v`) |
| `GET /api/sites/{id}/versions/{v}/files` | editor | the version's manifest, so WebCraft can compare or download |
| `POST /api/sites/{id}/golive` | editor | body: `{"version": v}`, a finished draft (promote) or a past version (restore). **Goes live: nothing.** Makes a request, emails every owner, and answers `{"request": r, "approve": "https://n3xu5.art/sites/{id}/approve/{r}"}`. A newer request for the same site supersedes an older pending one |
| `GET /api/sites/{id}/golive/{r}` | editor | `pending`, `approved`, `declined`, `superseded` or `expired` (after 14 days). WebCraft opens the approve link in the browser and checks this every few seconds while that window is open; nothing waits on it |
| `GET /api/sites/{id}/notes?since=n` | editor | snapshots, oldest first, 50 a page: each with the version it came on, when, and the JSON as received |
| `GET /api/sites/{id}/uploads/{key}` | editor | streams one file a reviewer sent, by the `key` the draft host gave it (§5.2), as `application/octet-stream` with `Content-Disposition: attachment` |
| `POST /api/sites/{id}/notes/{n}/done` | editor | marks a snapshot handled (WebCraft's Notes list hides handled ones by default) |

The upload is the shape Netlify's deploy API made common (a manifest, then only the missing
files). A new draft that changes one picture uploads one picture.

### 5.2 The draft host (anyone with the link)

| Method and path | Does |
|---|---|
| `GET /…` | the draft's files, served as §6 says |
| `PUT /_n3xu5/uploads?name=<file>&note=<text>` | a file from a reviewer (a photo for a slot), raw body. `note` is at most 300 characters. Answers `{"key": "<opaque id>"}` |
| `POST /_n3xu5/notes` | a snapshot (§8). Answers `{"ok": true}` and emails the site's people that notes came, with no content in the mail. A read-only link (made on the draft's share sheet) gets 403 here and for uploads |

- **The two addresses are WebCraft's contract** (WC-16b, webcraft `9cbff98`). The provider writes
  them, and the approve link `https://n3xu5.art/sites/{id}/drafts/{v}`, into the draft when it
  builds it, so there is no discovery file.
- Both requests may carry `X-Review-Key: <gate word>`. n3xu5d ignores it (§2: the gate is
  theater).
- The draft host takes **no cookies and no sign-in**. The layer's **Approve** link goes to the
  co-op origin, where an owner is signed in (§5.3).
- Uploads and notes are `POST`/`PUT` with JSON or a raw body, from the draft's own origin. The
  handler checks `Origin` equals the draft's host, which stops another site's page posting into
  someone's draft.

### 5.3 The person's pages (on `n3xu5.art`, the session cookie)

| Path | Does |
|---|---|
| `GET /sites` | your sites, invitations to accept, and **New site** if you may publish |
| `GET /sites/{id}` | versions (with **Make live** on each, owners only), open drafts, notes, and who can see the site and each draft, with a link to the share sheet |
| `GET /sites/{id}/approve/{r}` and `GET /sites/{id}/drafts/{v}` | **the approval page:** what goes live, who asked and when, what changed against the live version (files added, changed and removed, in plain words), a link to look at the draft, and **Make this live** and **Not yet** |
| `POST` on each of those | the action, behind `origin_ok`, with fixed text on refusal |

## 6. Files and how they are served

**Paths:**

- UTF-8 in NFC, at most 255 bytes, made of `/`-separated segments;
- no empty, `.` or `..` segment, no backslash, no control characters;
- case-sensitive;
- nothing under `_n3xu5/`, which is reserved on every site.

**Types** come from the extension, from one fixed list (`crates/core`), never from the bytes:

- `html htm css js mjs json xml txt md webmanifest`;
- `svg png jpg jpeg gif webp avif ico`;
- `woff2 woff ttf otf`;
- `mp4 webm mp3 ogg oga wav flac`;
- `pdf wasm`.

A file of any other type is refused in the draft request, with its path named.

**The review layer** (amended 11-30 for WC-16g): a draft carries two sets of files. `files` is
what goes live; `review` is WebCraft's review build (`data-review-*` pages and `review/`), which
differs only where the review layer is. The draft host looks a path up in `review` first, then in
`files`. The live host, `golive`, the approval page's change summary and `versions/{v}/files`
use `files` only, so going live never carries the review layer. Shared blobs are stored once.

**Lookup:**

- `/a/` serves `a/index.html`;
- `/a` serves `a`, then `a.html`, then redirects `308` to `/a/` when `a/index.html` exists;
- anything else serves the version's `404.html` with status `404`, or a plain-text 404.

**Headers:**

- the type with `X-Content-Type-Options: nosniff`;
- `ETag` from the blob's hash;
- `member_csp` on HTML and SVG, so scripts follow `[pages] scripts` as on member pages;
- live: `Cache-Control: public, max-age=60`;
- drafts: `Cache-Control: private, no-store`, `X-Robots-Tag: noindex`, and `Referrer-Policy:
  no-referrer`, so a draft's link doesn't leak to what it links to.

**Range requests** stream from the store, as RS-112 does for media.

## 7. Storage, limits and quota

**Database** (one migration, RS-119; the strongest model reviews it):

| Table | Holds |
|---|---|
| `sites` | `id`, `host_user`, `name`, `live_version` (a version of this same site, by a composite key; it can't be deleted while live), `golive_mfa` (§9.5), `created_at`. Unique (`host_user`, `name`) |
| `site_people` | (`site_id`, `user_id`), `role`, `accepted_at` (null while invited) |
| `site_versions` | `id`, `site_id`, `label`, `state` (`open`, `draft`, `closed`), `secret_hash` (null unless reachable), `expires_at`, `made_by`, `made_at`, `files`, `bytes`, `live_from` and `live_until` (its latest time live, for §5.1's list) |
| `site_files` | (`version_id`, `layer`, `path`), `sha256`, `size`. `layer` is `live` or `review` (§6) |
| `site_blobs` | (`site_id`, `sha256`), `size`, `store_key`, `created_at`. What the quota counts |
| `site_golive` | `id`, `site_id`, `version_id`, `asked_by`, `asked_at`, `state`, `decided_by`, `decided_at`, `auth_time` and `amr` (of the sign-in that approved). At most one `pending` per site (a unique index) |
| `site_notes` | `id`, `site_id`, `version_id`, `received_at`, `body` (the JSON), `done_at` |
| `site_uploads` | `id`, `site_id`, `version_id`, `note_id` (null until a snapshot names it), `key` (the reader's, unique), `name`, `size`, `store_key` |
| `site_gone` | `store_key`, `gone_at`: objects whose rows are gone, filled by triggers on `site_blobs` and `site_uploads` (cascades included), emptied by the sweep |

- **The live version and every past one** are rows in `site_versions`, so restoring is pointing
  `sites.live_version` at an older row. That's a single atomic update, and the site never serves
  half of two versions.
- **Blobs** go in the store under a new `sites` namespace, keyed `<site_id>/<sha256>-<random>`
  (`keys::site_blob`), on local disk through `object_store` (restack §5). The random part is new
  for every `site_blobs` row, so a blob swept and then uploaded again never shares an object with
  the one being deleted. Readers' uploads are `<site_id>/u/<random>.bin` (`keys::site_upload`).
  Blobs are de-duplicated within a site, not across sites.
- **Deleting is rows only:** a handler deletes rows (a site, a version), and the triggers queue
  the objects in `site_gone`. The hourly sweep (`purge::sweep_sites`) deletes those objects, so no
  handler deletes from the store itself.
- **Backups:** the store's nightly backup covers it, as it does user files.
- **Quota:**
  - a site's unique blobs and reviewer uploads count against **its host's** one member quota
    (D-47: the one quota a member has, which group files count against too);
  - versions cost only the files that changed;
  - nothing is pruned by itself: owners delete versions or the site, and the quota says how much
    is used (D-52: limits protect the machine, not usage);
  - a deleted version's blobs go when no version of the site names them, after an hour's grace
    (`purge::sweep_sites`, hourly beside the expired-row purge);
  - one function, `files::used`, counts a member's files, their groups' files and their sites'
    blobs and uploads, and every quota check reads it (RS-119).
- **What members keep (RS-137, decided 2026-12-03 by C from the 12-02 audit #3 and #8).** Nothing is
  pruned by itself (D-52), so owners must be able to delete, and the machine needs a bound:
  - an owner deletes a version on the site's page (`POST /sites/{id}/versions/{v}/delete`, confirm
    first), except the live one and anything held (CP-11); its notes and uploads go with it, and the
    sweep frees the blobs no other version names;
  - a site holds at most **200 versions**; a new draft past that is refused with "This site has 200
    versions: delete some old ones on its page first". Never deleted automatically;
  - each version's file rows count against the host's quota at 256 bytes a row, so the database
    can't grow for free (`files::used`);
  - `new_draft` passes `disk::refuse` like every other write;
  - an upload no note claims is deleted after a day (`purge`), so a draft link can't park files.
- **Limits** (machine bounds, D-47 and D-52, all in config):

  | What | Default |
  |---|---|
  | one file | 25 MiB |
  | files in a version | 10,000 |
  | open (unfinished) drafts per site | 5, each closed after a day unfinished |
  | a draft link | dies 90 days after it was made or last relinked (anonymous notes and uploads don't extend it, audit 12-02), or on `close` |
  | blob uploads in flight | one per quota owner, the D-47 rule (closes the quota race) |
  | every write | passes `disk::refuse` first |

## 8. Review notes

- **The format is WebCraft's:** `docs/schema/review-notes.schema.json` in WebCraft, version 1
  (published with WC-16b): `format`, `version`, the page, who sent it, general words, fills,
  answers, notes, and the uploads it sent first.
- **n3xu5d checks only what it must,** with no JSON Schema crate (AGENTS.md: no new crates):
  - the body is a JSON object of at most 256 KiB;
  - its `format` is `webcraft-review-notes` and its `version` one it knows (1 today);
  - every upload `key` in its `uploads` list belongs to that draft and isn't named by another
    note.

  It then stores the body as received, beside the server's own fields (when, which version).
  WebCraft validates the full schema when it reads. A copy of the schema and one example go into
  `crates/web/tests/fixtures/` when WebCraft publishes it.
- **Anonymous input**, so it has security limiters (D-52):
  - per IP, the `RL_MSG` bucket;
  - per draft: 500 snapshots and 1 GiB of uploads (the uploads also count against the host's
    quota);
  - a closed draft takes nothing.
- **Reviewer uploads are never served publicly.** Only the site's people fetch them, as an
  attachment, through §5.1.
- **The mail is a doorbell:** "New notes on *site*, from *name*", with a link to `/sites/{id}`.
  The notes themselves stay on the server. It goes through the existing mailer and counts against
  `RL_SEND_SITE`.
- **Privacy, said plainly:** notes and drafts are stored as plain data, like member pages and
  support tickets. The operator could read them. Sealing notes to the site people's keys is the
  stronger option for later. It isn't operator-blind today, and the `/sites` page says so.

## 9. Only a person can make a version live

The rule (WebCraft §14.5): an agent may make drafts and ask; it can't approve.

1. **The token can't do it.** No endpoint a bearer token reaches changes `live_version`.
   `golive` only makes a request. The only handler that changes the live version is the `POST`
   behind §5.3's approval page.
2. **That handler takes a person's session on the co-op origin:**
   - the `__Host-` session cookie (host-only, `SameSite=Strict`), which WebCraft never holds;
   - `origin_ok`;
   - the person is an **owner** of the site now;
   - a **fresh sign-in**: the session's `auth_time` is under 10 minutes old. Otherwise the page
     sends them through `sso.n3xu5.art` with `max_age=600` and back, as the account page does for
     handle changes (SSO.md). So someone's cookie left in a browser for a day can't approve.
3. **The page says what will happen** before the click: the change against what's live, and a
   link to look at it.
4. **Each approval is recorded:** who, when, and the `auth_time` and `amr` of that sign-in.
   Every owner gets a mail: "*Name* made version *n* of *site* live. To undo it, put back version
   *m*", with a link.
5. **An owner can tick "making a version live needs a second factor"** on the site. Then `amr`
   must hold `mfa`.

**What this does and doesn't stop:**

- It stops a token, a WebCraft window an agent drives, and a stolen token.
- It doesn't stop the person's own browser being driven: an agent with control of the desktop
  could click. The fresh sign-in makes that need a password or a passkey touch. The second-factor
  option makes it need one more. Beyond that, the person who owns the machine owns the choice.

**Restore is the same path,** because putting an old version back is making it live. One
handler, one rule.

## 10. Abuse and safety

- **Who may make a site:** whoever may publish a member page, the same check (`joined_open` while
  `open_signup_publish` is off). Pages by request (11-06) holds until abuse-image matching
  exists. A site carries pictures, which a page couldn't, so this matters more here, not less.
- **CP-11 holds** extend to sites:
  - `safety::held` takes a site;
  - a held site serves `451` on its live and draft hosts;
  - its versions, blobs, notes and uploads are kept unchanged (preservation);
  - nothing can be deleted or made live.
- **`/report`** accepts a site's or a draft's address. `/admin/safety` lists sites with their
  host and newest version.
- **Abuse slowdown** (D-52, `ABUSE-SLOWDOWN.md`) counts a site's host: once a host is slowed,
  their sites' uploads slow down the same way.
- **Draft links travel by hand,** like p0rkch0p's. A leaked link shows a draft and lets someone
  leave notes. It never makes anything live, and an editor can kill it with `link` or `close`.
- **Member scripts and the apps:** as member pages (`user_pages.rs`'s `member_csp` note). Session
  cookies are host-only, so neither a draft's scripts nor a live site's can read the co-op's
  answers. The separate pages domain (REVIEW-2026-11-10 §2.3) is still the fix for when sign-up
  is open. Both new hosts move with it when it comes.

## 11. How WebCraft's `Host` maps

| `Host::` | Calls |
|---|---|
| `draft(files)` | `POST drafts` → `PUT blobs` for each missing one → `finish` → the draft URL |
| `promote(draft)` | `POST golive` → opens `approve` in the browser → `GET golive/{r}` until decided |
| `versions()` | `GET versions` |
| `restore(version)` | `POST golive` with the past version, then as `promote` |
| `notes()` | `GET notes?since=`, uploads fetched as they're placed |

The client's Claude uses `make_draft` and `ask_to_publish` (§14.6). Both end in a link the person
opens, which matches this design.

## 12. Order (briefs in `tasks/TASKS.md`)

1. **RS-118:** the rules in `crates/core` (paths, types, manifest, note checks). O, reviewed by C.
2. **RS-119:** the migration, the store namespace, quota accounting, the blob sweep. C.
3. **RS-120:** the site scopes in authorize, consent and token, and the `SiteToken` extractor. C.
4. **RS-121:** the §5.1 API. S, reviewed by C. After 118 to 120.
5. **RS-122:** the draft and live hosts, notes and uploads intake, `/tls/ask`. S, reviewed by C.
6. **RS-123:** the §5.3 pages and the approval handler (§9), the mails. C.
7. **RS-124:** production, in a Wednesday window with Nova's go:
   - reserve `drafts`;
   - the `*.drafts.n3xu5.art` wildcard and on-demand TLS in Caddy;
   - register `webcraft`;
   - the runbook lines and the SLIM line.

   C prepares it; Nova says go.

Then WebCraft's WC-16g writes the provider against a local n3xu5d (`n3xu5d.test-deploy.toml`).

## 13. Questions for Nova (defaults hold until she says otherwise)

1. ~~**The addresses** (§2)~~ **Answered 2026-12-01:** keep them, `<name>.<handle>.n3xu5.art` and
   `<secret>.drafts.n3xu5.art`.
2. **Whether the client's own domain** (Doug's) should come before or after the first parents'
   site moves over. The default is after, through `DOMAINS.md`.

## Not verified

- On-demand TLS against this Caddy (2.11.8 with the Cloudflare DNS module) on the box. RS-124
  tries it on the test deploy first.
