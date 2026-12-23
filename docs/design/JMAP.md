# JMAP on n3xu5d, for MailCraft (D-51, step 2): design note

**Status: proposed 2026-11-27; token, session, mail methods and downloads built 11-27; the office host script, relay, co-op page and CSP (§4, §6) built 12-16 (#35). Deployed: the 11-27 parts on 2026-12-02 (`a624eb8`), #35 on 2026-12-16 (`9fa86c4`); was "none deployed". The browser check on live isn't recorded. Still to do: the conformance test against `mailcraft-jmap` and the browser check (§7).** This is step 2 of `MAILCRAFT.md` §5: MailCraft's
browser build lists a member's n3xu5 mail. It can't open that mail yet, because opening needs the
page key holder (step 3). The note covers three things:

- the JMAP endpoint;
- the sign-in token MailCraft is handed;
- how MailCraft's page gets that token.

The token is sign-in work, so it's written and reviewed by the strongest model (`WORKFLOW.md`
§3). The rest can be built by Sonnet from this note, with the strongest model reviewing.

Read with `MAILCRAFT.md` (§3.1 is the summary this expands), `OFFICE.md` (the office host and its
relay) and MailCraft's own `docs/jmap.md` (what its client needs, last updated 11-14).

## 1. The shape

```
co-op page (n3xu5.art, has the session cookie)
  └─ iframe: office relay (office.n3xu5.art/relay.html, no cookies)
       └─ iframe: MailCraft 0.15.x (office.n3xu5.art/mailcraft/<v>/index.html)
            ├─ /host/mailcraft.js sets window.mailcraftJmap before MailCraft starts
            ├─ secret() → postMessage up the relay → the co-op page mints a token → back down
            └─ fetch https://n3xu5.art/jmap/…  (Authorization: Bearer <token>, no cookies)
```

The three origins stay separate as `OFFICE.md` set them up:

- **The co-op origin** holds the member's session and the unlocked data key.
- **The office origin** holds MailCraft and, for one job at a time, a token that only reads mail
  metadata and ciphertext.
- **The JMAP endpoint** sits on the co-op origin. It accepts only that token and ignores cookies.

## 2. Where the endpoint lives

The session resource is `https://<coop>/jmap/session`. The API, download and upload URLs sit
beside it under `/jmap/`.

**Bearer only:** handlers under `/jmap/` read the `Authorization` header and nothing else. They
never call the cookie path in `session.rs`, so a page on another origin can't ride the member's
cookie. CSRF has nothing to work with.

**CORS:** CORS headers go out only to the office origin that's configured for this co-op (the office
tenant's `parent`, read in reverse). Each request gets three headers:

- `Access-Control-Allow-Origin: <office origin>`;
- `Access-Control-Expose-Headers: Retry-After`;
- `Vary: Origin`.

A preflight is answered for `GET` and `POST`, allowing `Authorization`, `Content-Type` and
`Accept`. `Access-Control-Allow-Credentials` is never sent. Other origins get no CORS headers at
all: a desktop or command-line client needs none, and a browser page elsewhere gets none.

**No redirects:** MailCraft follows none. `/.well-known/jmap` therefore answers with the session
itself (RFC 8620 §2.2 allows this) rather than a 301.

**Why not a host of its own** (`jmap.n3xu5.art`): a new host means new DNS and a new tenant, both
production changes. The path gives the same separation, because nothing under `/jmap/` reads
cookies. The session URL is config in the host script (§4), so moving the endpoint later changes
one line. *This is the agent's default; Nova can pick the host instead.*

## 3. The token (strongest model)

**What it is:** an ordinary OIDC access token, a row in `oidc_tokens`:

| Field | Value |
|---|---|
| `client_id` | `office-mailcraft` |
| `scope` | `jmap` |
| expiry | 10 minutes |

`/jmap/` accepts nothing else:

- a token whose scope list lacks `jmap` is refused;
- a session token, as a bearer or a cookie, is refused;
- an expired token is refused.

Every refusal is the same `401` with `WWW-Authenticate: Bearer error="invalid_token"`, as
`oidc.rs`'s `userinfo` answers. The lookup is the one `userinfo` already does (`token_hash`,
`expires_at > unixepoch()`). The IdP and the co-op share one process and one database, so no
introspection call is needed.

**How the hosted page gets one:** `POST /api/jmap/token` on the co-op origin. The handler:

1. requires a full-stage session and `origin_ok`, like the co-op's other POST APIs;
2. mints a token with `idp::new_token()`;
3. stores its `sha256` with the scope and client above;
4. returns `{"token": "...", "expires_in": 600}` with `Cache-Control: no-store`.

In spirit this is OAuth token exchange (RFC 8693, session for narrower token), without the wire
format, because nothing outside n3xu5d calls it.

The client needs no `sso_clients` row, because `oidc_tokens.client_id` has no foreign key and
nothing redirects. So this registers no client, which is one of the production changes `AGENTS.md`
rule 3 lists.

**Why an OIDC access token, and not the session itself:**

- **The scope is narrow.** A session token is the whole account; this token reads mail metadata
  and ciphertext.
- **Other clients can use the same path later.** A desktop client, MailCraft's desktop once it
  speaks JMAP, or any other JMAP client gets the same kind of token through a normal OIDC flow:
  a public client with PKCE asking for scope `jmap`. That keeps one way in (SLIM.md). Adding
  `jmap` to the scopes a public client may ask for is a later step and goes through the strongest
  model.

**What it can't do:** it decrypts nothing. Everything it reaches is what `/api/mail/list` already
shows the member's own browser: arrival times, sizes, read marks, whether there are attachments,
and ciphertext.

**Signing out:** `oidc_tokens` doesn't record which session minted a token, so a member who signs
out leaves a token valid for at most 10 minutes. That's the bound for now. A `session_hash`
column, deleted with the session, would close it, but it's a migration; do it with the write
methods in step 4, when the token can also move and mark mail.

**Where the token goes:** it travels from the co-op page into the relay frame, then into
MailCraft's frame, and MailCraft keeps it only for the job (`docs/jmap.md`, "For a site that
serves MailCraft"). The office CSP for MailCraft adds the co-op's `/jmap/` path and nothing else
(§6). So even a bug in MailCraft that leaks the token can only send it to our own JMAP endpoint.
A CSP source with a path matches only that path prefix, and there are no redirects to escape it.

**Logs:** the token is never logged. A refused request logs the reason, not the header.

## 4. Handing the token to MailCraft

**The host script.** MailCraft reads `window.mailcraftJmap` once, before it starts, so the object
has to be set inside MailCraft's own page, on the office origin:

- The office host serves one file of ours, `/host/mailcraft.js`.
- When it loads MailCraft's `index.html` (`OfficeSite::load`), it inserts
  `<script src="/host/mailcraft.js"></script>` as the first element of `<head>`.
- That's a same-origin file, so `script-src 'self'` already allows it. The inline-script hashes
  are computed after the insert and are unchanged.
- Only apps with a host script get the insert. The table for that is code, not config: one entry,
  `mailcraft`.

**What the script does:**

1. **Leave a standalone open alone.** If `window.parent === window`, or the relay passed no
   account, it does nothing, and MailCraft opens as it does today: local files and the sample
   mailbox.
2. **Read the member's address** from the frame's URL fragment (`#account=<handle>@<domain>`).
   The relay copies its own fragment onto the frame it creates (a two-line change in
   `relay.js`), and the co-op page sets it. Fragments never reach a server. The address isn't
   secret, and a wrong one does no harm: the JMAP session names the account the token belongs
   to.
3. **Take the session URL from config, never from the URL:** a `<meta name="n3xu5-jmap">` that
   the office host writes from the parent origin, as `relay.html` gets `n3xu5-parent`. A crafted
   link therefore can't point the token at another server.
4. **Set `window.mailcraftJmap`:**
   - `accounts: [{ email, session, bearer: true, name: "n3xu5" }]`;
   - `secret()`, which posts `{ type: "mailcraft:n3xu5-token-request", id }` to `window.parent`
     at `location.origin` and resolves with the token from the matching
     `mailcraft:n3xu5-token` reply, or rejects after 25 seconds (MailCraft waits 30).

   The names carry `n3xu5-` so they can't collide with MailCraft's own `mailcraft:` bridge
   messages.

**The relay** already passes `mailcraft:` messages both ways, and checks the source and origin of
each one. It needs only the fragment copy.

**The co-op page** (the MailCraft opener in `apps/craft.rs`) listens for
`mailcraft:n3xu5-token-request`. It answers only when `e.origin` is the office origin and
`e.source` is its own relay frame. To answer, it calls `POST /api/jmap/token` and posts the reply
back to the relay frame at the office origin. It mints a fresh token on each request.
MailCraft asks at every Send/Receive and download, but a run is a handful of requests. If that
proves too many, the page reuses an unexpired token for up to five minutes. As built (12-16) the page
does reuse one for five minutes, because `MAX_LIVE` is 20 and a mailbox's downloads could pass that
in one run; measuring may still change it.

## 5. n3xu5 mail as JMAP

n3xu5 mail today is two places: the inbox (`deleted_at IS NULL`) and the trash. Everything below
maps that onto RFC 8620 (core) and RFC 8621 (mail). Only top-level messages count; attachment rows
(`parent_id` set) belong to their message.

### Session object

- **`capabilities`:** `urn:ietf:params:jmap:core` and `urn:ietf:params:jmap:mail`. No
  `submission` until step 4: MailCraft then holds sent mail in its Outbox and says why, which is
  the behaviour we want.
- **One account per member.**
  - Its name is the member's address, and `isPersonal` is true.
  - `isReadOnly` is false, because the two existing marks are writable (below).
  - `primaryAccounts` points `mail` at it.
- **Core limits:**

  | Limit | Value | Why |
  |---|---|---|
  | `maxSizeRequest` | 1 MB | |
  | `maxCallsInRequest` | 16 | |
  | `maxConcurrentRequests` | 4 | |
  | `maxObjectsInGet` | 500 | MailCraft reads up to 500 per folder |
  | `maxObjectsInSet` | 500 | |
  | `maxSizeUpload` | 0 | uploads are refused for now |
  | `maxConcurrentUpload` | 1 | |

  The mail capability also says `maxMailboxesPerEmail: 1`, `mayCreateTopLevelMailbox: false` and
  `emailQuerySortOptions: ["receivedAt"]`.
- **URLs:**
  - `apiUrl`: `/jmap/api`;
  - `downloadUrl`: `/jmap/download/{accountId}/{blobId}/{name}?accept={type}`;
  - `uploadUrl`: `/jmap/upload/{accountId}`, which answers `403` until step 4. The field is
    required either way.
  - `eventSourceUrl`: present, but push comes later; for now it answers `404`.
- **`state`:** a digest of the rest of the session object, so it changes only when the session
  does (RFC 8620 §2). *(Corrected 11-27: the first draft reused the Email state, which would
  make clients fetch the session again at every new message.)*

### Identifiers

- **Account id:** `a` followed by the first 20 hex digits of
  `sha256("n3xu5-jmap-account\0" || user_id)`. It's stable and not the row id.
- **Email id:** the random UUID that's already in each message's storage key (`r2_key` is
  `<user_id>/<uuid>`). It's stable, per message, and unguessable. Using it means no new column,
  and it doesn't reveal the global row counter, which would hint at how much mail the whole
  server handles.
  - The lookup is `user_id = ? AND r2_key = ?`. That uses `idx_mail_user` and then filters one
    member's rows, which is fine at our sizes. An index on `r2_key` is a migration for later, if
    a profile asks for it.
- **Thread id:** the same as the email id, so each message is its own thread. Real threading
  needs `References`, which only whole messages keep (step 4).
- **Blob id:** `m` followed by the email id, for the whole message as §5's builder makes it.
  Attachments have no blob ids of their own in step 2; they're parts of that message.

### Mailbox

Two mailboxes, with fixed ids:

| | `inbox` | `trash` |
|---|---|---|
| Name | Inbox | Trash |
| `role` | `inbox` | `trash` |
| `sortOrder` | 0 | 1 |
| `isSubscribed` | true | true |

- **Counts:** `totalEmails` and `unreadEmails` come from one grouped query; thread counts equal
  email counts.
- **`myRights`:**
  - true: `mayReadItems`, `mayRemoveItems` (a move out), `mayAddItems` (a move in) and
    `maySetSeen`;
  - false: `maySetKeywords`, `mayCreateChild`, `mayRename`, `mayDelete` and `maySubmit`.

**Methods:** `Mailbox/get` and `Mailbox/query`. `Mailbox/changes` answers
`cannotCalculateChanges`.

### Email

**Methods:**

- **`Email/query`:**
  - filters: `inMailbox` and an empty filter;
  - sort: `receivedAt`, either direction;
  - paging: `position`, `limit`, `anchor` and `anchorOffset`;
  - `calculateTotal` is supported;
  - `collapseThreads` is accepted and changes nothing, since threads are single.
  - Any other filter or sort gets `unsupportedFilter` or `unsupportedSort`.
- **`Email/get`:** the properties below. Back-references (`#ids` from a query, RFC 8620 §3.7)
  must work: every client uses them.
- **`Thread/get`:** each thread lists its one email.
- **`Email/changes` and `Email/queryChanges`:** `cannotCalculateChanges`, which every client must
  handle by reading again (RFC 8620 §5.2). MailCraft reads the newest messages of each mailbox at
  each run anyway. A real modification sequence needs a column and a tombstone table. That's a
  migration, so it goes in step 4 with the writes that need it.
- **`Email/set`, updates only:**
  - `keywords/$seen` sets `read`.
  - `mailboxIds/inbox` ↔ `mailboxIds/trash` sets or clears `deleted_at`, the same effect as
    `/mail`'s trash and restore.
  - Every other update, each `create` and each `destroy` gets a per-item `forbidden` naming what
    isn't supported yet. MailCraft then puts the change back and says so once (`docs/jmap.md`).
    That includes a deletion for good, and flags (`$flagged` has no column yet).

**State:** a hex digest over one aggregate of the member's rows. The aggregate is the count, the
max id, the read count, the trash count and the max `deleted_at`. Any change that matters changes
the digest. It's cheap and needs no migration.

**Properties, all served from the row with nothing decrypted:**

| Property | Value |
|---|---|
| `id`, `blobId`, `threadId` | as above |
| `mailboxIds` | `{inbox: true}` or `{trash: true}` |
| `keywords` | `{"$seen": true}` when read |
| `receivedAt` | `received_at` |
| `size` | the exact size of the message the builder serves, from a pure function of the stored sizes, so no object is read for a list |
| `hasAttachment` | whether child rows exist |
| `subject` | the fixed placeholder `(encrypted)` |
| `from` | an empty group, `Encrypted:;` |
| `to`, `cc`, `sentAt` | null |
| `preview` | `""` |
| `messageId` | `["<uuid>@<domain>"]` |
| `bodyStructure`, `textBody`, `attachments` | describe the built message's parts |
| `bodyValues` | the armored text, when asked for; it's ciphertext either way |

The real subject and sender are inside the encryption (`enc_meta`) and stay there. After the page
key holder opens a message, the decrypted text begins with its Subject, From and Date lines: that's
how email-gate normalized it (`MAILCRAFT.md` §1). How MailCraft might show protected headers in its
list is a question for upstream with step 3, not something the server can answer.

### The message the server builds (`blobId` m…)

A pure function, unit-tested on its own, turns one stored message into RFC 5322 bytes. It takes the
row, the binary OpenPGP body and any attachment objects:

```
Date: <received_at, RFC 5322>
From: Encrypted:;
Subject: (encrypted)
Message-ID: <uuid@domain>
MIME-Version: 1.0
Content-Type: text/plain; charset=us-ascii
Content-Transfer-Encoding: 7bit

-----BEGIN PGP MESSAGE-----
…the stored body, ASCII-armored…
-----END PGP MESSAGE-----
```

- **This is inline PGP.** PR #1115 opens it, and so does `gpg -d` on a saved copy. Armoring is
  base64 encoding, not cryptography; the server already holds these bytes.
- **The empty group in `From`** is valid since RFC 6854.
- **With attachments,** it's `multipart/mixed`: the armored text first, then each attachment as
  `application/octet-stream; name="part-<n>.pgp"`, base64, still encrypted.
- **Same row, same bytes, every time.** That's what makes `size` exact without reading anything,
  and it needs a test.

**Download** (`/jmap/download/…`) returns those bytes with the `accept` type,
`Content-Disposition: attachment` and `Cache-Control: no-store`.

### Errors and rate

- **Request-level errors** are RFC 7807 problem JSON (RFC 9457 has since replaced 7807 with the same format), as RFC 8620 §3.6.1 lists them. Method-level
  errors go in the method response.
- **No per-account rate limit** (D-52, 11-27: limits protect security, not usage). A member
  whom others report gets slowed by the abuse-report slow-down (queue row 39), which answers
  `429` with `Retry-After`; CORS already exposes that header, so MailCraft can read it.

## 6. The office CSP

`app_csp` (`crates/web/src/office.rs`) gets an optional extra `connect-src` per app. For MailCraft
it becomes `connect-src 'self' https://<coop>/jmap/`. The co-op origin is the configured parent,
not anything from the request. Every other app keeps `connect-src 'self'`.

The test that checks the headers on `/apps` gets a sibling that checks both cases:

- MailCraft's CSP names `/jmap/`;
- FigCraft's still names only `'self'`.

## 7. Building it

**Types.** MailCraft's `mailcraft-jmap-types` holds the JMAP request, response and object types
for serde. It has no I/O, depends only on `serde` and `serde_json`, and is licensed
MIT OR Apache-2.0. Its own description calls it "reusable outside the client". Using it means our
server and MailCraft's client agree by construction, which is a D-50 reason (it helps an upstream
we like).

It isn't on crates.io, and `deny.toml` refuses git sources, so:

1. Ask MailCraft to publish it: one issue, which Nova posts.
2. If it isn't published by the time building starts, use a git dependency pinned to the tag of
   the release we host. That needs one `allow-git` line in `deny.toml`, a guarded file.

Writing our own copy of the types would be the second way, so don't.

**The modules:**

| Module | What | Who writes it |
|---|---|---|
| `crates/web/src/jmap/token.rs` | mint and verify (§3) | strongest model; **built 11-27**, with `tests/jmap_token.rs`, and the IdP's userinfo now answers only `openid` tokens |
| `crates/web/src/jmap/session.rs` | session resource, `/.well-known/jmap`, CORS | Sonnet, strongest model reviews; **built 11-27** by the strongest model, with `tests/jmap_session.rs` |
| `crates/web/src/jmap/api.rs` | the request dispatcher, back-references, limits | Sonnet, strongest model reviews; **built 11-27** by the strongest model, with `tests/jmap_mail.rs` |
| `crates/web/src/jmap/mail.rs` | Mailbox, Email and Thread from the rows | Sonnet, strongest model reviews; **built 11-27** by the strongest model, with `tests/jmap_mail.rs` |
| `crates/web/src/jmap/message.rs` | the pure builder and its size function | Sonnet, strongest model reviews; **built 11-27** by the strongest model, with `tests/jmap_mail.rs` |
| office host insert, `/host/mailcraft.js`, relay fragment, CSP, co-op opener | §4 and §6 | Sonnet, strongest model reviews (it carries the token); **built 12-16** by the strongest model: `office.rs` `HOST_SCRIPTS`, `static-pages/mailcraft-host.js`, `relay.js`, `/apps/mailcraft` in `apps/craft.rs` with `static-pages/mailcraft.mjs`, tests in `tests/office.rs` and `static-pages/mailcraft.test.mjs` |

Add `crates/web/src/jmap/token.rs` to the path lists in `WORKFLOW.md` §3 and
`scripts/review-check.sh` in the same commit that creates it.

**Tests:**

- **Unit:** the builder, the size function, the CORS answers (office origin, another origin,
  preflight) and the token refusals (wrong scope, session token, expired, cookie only).
- **Conformance:** MailCraft's own client crate `mailcraft-jmap`, as a dev-dependency from the same
  source, runs a Send/Receive against our router in-process. That's the reverse of their stand-in
  server, and the best evidence their browser build will work.
- **In a browser:** the hosted build, signed in with a seeded session (`WORKFLOW.md` §6), lists the
  seeded mail, marks one read, moves one to the trash, and shows no CSP violations.

**Shipping:** none of it ships until a Wednesday deploy with Nova's go. Nothing here needs DNS or a
client registration.

## 8. Not in step 2

- Submission and uploads (step 4).
- Push (EventSource).
- Flags, Sent and Drafts.
- Deletion for good.
- A real change log (Email/changes).
- Revoking a token at sign-out (a migration, with step 4).
- `jmap` for public OIDC clients.
- IMAP.
- JMAP for Calendars and Contacts. n3xu5 has a calendar (`apps/calendar.rs`, with `.ics` feeds);
  serving it to MailCraft by CalDAV or JMAP Calendars is its own note.

## Questions for Nova (defaults hold until she says otherwise)

1. **Where the endpoint lives:** `/jmap/` on the co-op origin (default), or its own host.
2. **Token lifetime:** 10 minutes (default).
3. **The placeholder subject:** `(encrypted)` (default).

## Not verified

**Read on 11-27:**

- MailCraft's `docs/jmap.md` in full;
- the file lists and `Cargo.toml` of its `jmap` and `jmap-types` crates, but none of their code.

So it's unchecked whether `mailcraft-jmap` handles `cannotCalculateChanges`, `Encrypted:;` as a
sender and an empty preview without trouble. The conformance test is what answers that, and it
comes first in the build.

**Read on our side:**

- `session.rs`'s module doc;
- the token issue and lookup in `oidc.rs`;
- the `mail_objects` and `oidc_tokens` schemas, and the mail indexes;
- `relay.js`;
- `app_csp`.

**Not checked:**

- that browsers match a CSP `connect-src` path prefix for `fetch`, as the CSP spec says;
- what a `cannotCalculateChanges` answer costs MailCraft at 500 messages;
- whether the attachment rows' metadata holds a filename we could reveal. It's encrypted, so we
  wouldn't, but `part-<n>.pgp` hides it either way.
