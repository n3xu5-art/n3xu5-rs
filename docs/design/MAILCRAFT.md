# MailCraft in place of n3xu5's mail client (D-51): the survey

**Queue row 37, done 2026-11-26.** This doc is read-only research. It changes nothing, and each
design it proposes still needs the strongest model's design note before any code (sign-in and
encrypted mail, WORKFLOW.md §3). Read with `00-RESTACK.md` D-51 and `CONNECTORS.md`.

**MailCraft:** `UCSLabs/mailcraft` (its README points to the earlier name `UCS-Care-Group`),
MIT OR Apache-2.0, pure Rust, built the way the Craft apps are. v0.15.0 came out on 11-22, and it
ships a release every three or four days, each with `mailcraft-web-<v>.zip`, `SHA256SUMS.txt` and
a signature. Desktop accounts are IMAP/SMTP, Microsoft 365 (EWS/Graph) and Google; the browser
build speaks **JMAP** (RFC 8620/8621, and RFC 9610 for contacts). It reads `.eml`, `.mbox`, `.ics`,
`.vcf` and `.pst`, and has rules, a calendar and tasks. An MCP server and a CLI drive every
command. It uses **rPGP**, the same OpenPGP (RFC 9580) library as `n3xu5-pgp`.

## 1. What n3xu5's mail is today

It's mostly a **server**, with a thin web client on top:

| Part | Where | What it does |
|---|---|---|
| Inbound encryption | `workers/email-gate` (Cloudflare) → `/internal/mail` (`mail_bridge.rs`) | Each message is encrypted to the member's key on arrival. The server stores only ciphertext, and `{from, subject, date}` goes in a separately encrypted `enc_meta`. The operator sees times and sizes |
| Addresses | `mail_bridge.rs` | `<handle>@<domain>` for every member, crew addresses, **group aliases** that fan out to each member, optional `forward_to` |
| Crew policy | email-gate | Mail between authenticated crew must already be encrypted to the recipient's current key, or it's refused |
| Reading | `apps/mail.rs` + `/mail.mjs` | Inbox with paging, unread filter, trash, sort, bulk actions with undo; decrypted in the browser with the data key the shared unlock opened (`/unlock.mjs`, openpgp.js); attachments are their own encrypted objects; a `.gpg` download for `gpg -d` off-line |
| Sending | `apps/mail_send.rs` | Compose, preview, send through the one relay. Mail to a recipient with a key (their record, or **WKD**) is encrypted to it before the relay; crew mail without a key is refused. Markdown bodies get a styled HTML part. **The server sees the plaintext in passing** |

**The finding that matters most:** email-gate doesn't keep the original message. It encrypts a
normalized text made from the PostalMime parse (Subject, From, Date and the plain-text body;
`plaintextBody()`, with its reasoning in the worker's comments). So a stored message has lost its
HTML, its `Message-ID`, `In-Reply-To` and `References` (threading), `Cc`, `Reply-To` and the rest
of its headers. No standard client, MailCraft or any other, can rebuild a real email from it.

## 2. Side by side

| | n3xu5 today | MailCraft 0.15 | What it means for D-51 |
|---|---|---|---|
| Reading UI | a basic inbox | a full client: conversations, search language, rules, categories, flags, reading pane | MailCraft is far ahead; nothing of ours is worth porting |
| Calendar, contacts, tasks | none | yes, with CalDAV/CardDAV and JMAP Contacts | a gain |
| Protocol to the server | n3xu5's own JSON API | IMAP/SMTP (desktop), JMAP (browser) | **n3xu5 has to speak a standard** (§3.1) |
| Stored form | encrypted plain text + encrypted meta | expects RFC 5322 messages | **email-gate has to keep the whole message** (§3.2) |
| Opening encrypted mail | in the browser, with the unlocked data key | **not yet**: #30, part 6 is PR #1115 (open), and only on the desktop, through gpg-agent | **the browser build needs a key holder** (§3.3) |
| Signing and encrypting what you send | the server encrypts to the recipient's key | not yet: #30, part 7 is PR #1116 (open) | until it lands, n3xu5 keeps encrypting on submission (§3.4) |
| Checking signatures | no | yes (OpenPGP and S/MIME) | a gain |
| Sign-in | n3xu5's OIDC session | password or bearer token; a hosting page can supply the token | fits our OIDC directly (§3.1) |
| Markdown compose, `.gpg` download | yes | no | small; offer upstream or let them go |
| Group aliases, crew policy, WKD lookup, `forward_to` | yes | n/a (server features) | stay ours, on the server |

So D-51's split holds up: **everything the member sees moves to MailCraft, everything that's
server and policy stays n3xu5**, and four pieces of bridge are missing between them.

## 3. The four missing pieces

### 3.1 JMAP on n3xu5d (ours)

MailCraft's browser build reads any JMAP server, with three requirements spelled out in its
`docs/jmap.md`: an `https://` session URL with no redirect, CORS for the page's origin (the
`Authorization`, `Content-Type` and `Accept` headers allowed, and `Retry-After` exposed), and
every URL the session names on that same origin. It sends no cookies.

- **Sign-in comes almost free.** A page that serves MailCraft can set `window.mailcraftJmap`
  before it starts, naming the member's account and giving a `secret()` callback that returns a
  bearer token. MailCraft asks for it at each run and keeps none of it. Our host page would return
  a short-lived OIDC access token from `sso.n3xu5.art`, so the member never types a password.
- **Scope of a first JMAP:** the session resource, `Mailbox/get`, `Email/query`, `Email/get`,
  `Email/changes` (state strings from the mail rows), blob download, and `Email/set` for keywords
  and moves. Submission (`EmailSubmission/set`) next. Push (EventSource) later.
- **It replaces** `/api/mail/*` and, once MailCraft is hosted, `/mail`'s pages. JMAP is the one way
  (SLIM.md); IMAP is the second, and only if desktop MailCraft still has no JMAP when members
  want it (D-50: a second way is fine when it adds a standard).
- **What n3xu5 can't put in a JMAP response:** the subject and sender, which are encrypted.
  `Email/get` would return a placeholder subject until the client decrypts. How MailCraft shows a
  message whose real headers are inside the encryption (the IETF LAMPS "header protection"
  work) is a question to ask upstream; until then the message list shows placeholders.

### 3.2 Keep the whole message (ours, email-gate)

For a standard client the stored object has to be a real email. The proposal: email-gate encrypts
the **raw MIME** as a PGP/MIME message (RFC 3156, `multipart/encrypted`), with a minimal outer
header (date, a placeholder subject), and keeps `enc_meta` for our own list. The worker comment
explains why raw bytes were dropped (they showed as a wall of MIME in our reader and in `gpg -d`);
a client that parses MIME fixes that, and the `.gpg` download can still offer the text.

**Old mail needs no migration:** each old body is an OpenPGP message of plain text, which JMAP can
serve as a `text/plain` email whose body is that message ("inline PGP"). PR #1115 opens inline
OpenPGP as well as PGP/MIME. Old messages just look plainer.

### 3.3 A key holder for the browser build (upstream, with our part)

PR #1115's design is the opening we need: **MailCraft never runs a private-key operation in its
own process.** It hands the encrypted session key to a holder (gpg-agent's `PKDECRYPT`, a system
store, a smartcard) and gets the session key back, through a host job (`begin_decrypt` /
`finish_decrypt`). The browser has no gpg-agent, so the browser build opens nothing yet.

The proposal to MailCraft: a **page key holder**, shaped like `window.mailcraftJmap.secret`, where
the hosting page answers "decrypt this session key" and the private key never enters MailCraft.
n3xu5's host page already holds the unlocked data key (`/unlock.mjs`), so it would answer with
openpgp.js today and with the Rust/WASM crypto later (PLAN 4.1). Other hosts could answer with a
WebAuthn-unlocked key or a hardware token. This is the same pattern as the Drive bridge (the host
holds the keys and the app gets bytes), so it pairs with the web-gateway write-up in
`CONNECTORS.md` §3.

**Before posting:** read #30's outline in full and PR #1115's host-job types, and make sure a
page holder fits the maintainers' plan. Then comment on #30 (claiming per their CONTRIBUTING) or
open an issue. Nova posts; it's cryptography, so the strongest model drafts it.

### 3.4 Sending (ours now, upstream later)

Through JMAP, MailCraft uploads the finished `message/rfc822` and submits it. n3xu5d can keep
doing what `mail_send.rs` does now: on submission, encrypt to the recipient's key (their record or
WKD), refuse crew mail without one, and relay. When PR #1116 lands, MailCraft encrypts before
upload and n3xu5d passes already-encrypted mail through. The server stops seeing plaintext, which
closes a gap we have today.

## 4. Hosting the web build

- **Pinning:** `scripts/fetch-office.sh` and `office-drift.sh` assume the `storytold` owner. They
  need an owner per app (MailCraft is `UCSLabs`). It's a small change. The release also carries
  `SHA256SUMS.txt.sig`, which is worth verifying too.
- **CSP:** the office host's `connect-src 'self'` (`crates/web/src/office.rs`) has to allow the
  co-op origin's JMAP endpoint for MailCraft, and only for MailCraft.
- **Cadence:** a release every three or four days. The weekly bump (`CONNECTORS.md` §1) covers it.
- **Not checked:** the zip's size, whether it draws under the strict CSP, and how it stores the
  mailbox in the browser (its threat model says the web build "inherits the browser's
  security"; a mailbox cache of decrypted mail in browser storage would need a look against our
  privacy bar).

## 5. Order, and what retires when

1. ✅ **Done 11-26 (queue row 38), not deployed:** MailCraft 0.15.0 is pinned (checksum and its
   ed25519 release signature both verified by `fetch-office.sh`) and listed on `/apps` under "mail
   and calendar", with its own credit on `/apps` and `/credits`. Checked in a browser from a local
   office host: it draws its whole interface under the office CSP with no violations (WebGL2, no
   GPU in that browser). Local files only; `connect-src` is unchanged until JMAP exists.
2. **JMAP read-only** on n3xu5d, serving old mail as inline PGP, with the OIDC token through
   `mailcraftJmap.secret`. MailCraft lists the mail but can't open it yet. (Design C, build O/S.)
   Design note: `JMAP.md` (11-27).
3. **The page key holder** upstream (§3.3). Once it lands, members can read n3xu5 mail in
   MailCraft. **Our `/mail` reader retires here**, not before (D-51's default).
4. **email-gate keeps the whole message** (§3.2), then JMAP writes and submission (§3.4). The
   compose page retires.
5. **Desktop:** when MailCraft's desktop speaks JMAP, or with an IMAP front on n3xu5d if members
   ask first. Desktop decryption then goes through gpg-agent, which means a member's key in
   GnuPG. How that fits "one password" (`project_one_password`, PASSWORD-SPLIT.md) is its own
   question.

## Not verified

Read through the GitHub API on 11-26: MailCraft's README, `docs/jmap.md`, the `crates/` list,
`crates/openpgp/Cargo.toml`, issue #30 (its opening only; the outline wasn't read in full), and PR
#1115's description. Nothing was built or run, and no MailCraft code was read beyond module
comments. On our side: the module docs of `mail_bridge.rs`, `apps/mail.rs` and `apps/mail_send.rs`,
the first part of `/mail.mjs`, and email-gate's flow. Whether the IETF header-protection work is a
published RFC wasn't checked.
