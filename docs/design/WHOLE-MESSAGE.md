# email-gate keeps the whole message (D-51, MAILCRAFT.md §3.2): design note

**Status: proposed 2026-12-16 by C, design only, nothing built.** This is step 4 of
`MAILCRAFT.md` §5, the first half of it: store each arriving email whole, so that a standard
client (MailCraft through JMAP, or `gpg -d`) gets a real message back. JMAP writes and
submission (§3.4 there) are the second half and get their own note. `workers/email-gate/`,
`mail_bridge.rs` and the migration are all on the review list, so the strongest model writes and
reviews every step; deploying the worker is Nova's (`workers/email-gate/README.md`).

Read with `MAILCRAFT.md` (§1 says what's lost today), `JMAP.md` §5 (what JMAP serves now) and
`KEYS.md` (which keys mail is encrypted to).

## 1. What happens today

`workers/email-gate/src/index.js`, `deliver()`:

- **The body** is `plaintextBody()`: a made-up `Subject:`/`From:`/`Date:` header and the parsed
  plain text (or the HTML with its tags stripped), encrypted as OpenPGP text. HTML, `Message-ID`,
  `In-Reply-To`, `References`, `Cc`, `Reply-To` and every other header are gone. The worker's
  comment gives the reason: the 11-09 reader and `gpg -d` both showed raw MIME as a wall of text.
- **Each attachment** is its own encrypted object under the message (`parent` in the bridge
  payload), with its name and type sealed in its own `enc_meta`.
- **`enc_meta`** holds `{from, subject, date, pgp}`, encrypted, for `/mail`'s list.
- Everything is encrypted to the member's PGP key and, when they have one, their data key.

So the server stores ciphertext only, but it can see how many attachments a message has and the
size of each.

## 2. What's stored instead

- **One object per message:** an OpenPGP message (binary literal data) whose plaintext is
  `message.raw`, the bytes Email Routing handed the worker, unchanged. Same keys as now, same
  storage key shape (`<user>/<uuid>`), same signed bridge call.
- **No attachment objects** for new mail. The attachments are inside the message. The server stops
  learning their count and sizes, which is a privacy gain, not only a format change.
- **`enc_meta` stays as it is** for as long as anything reads it (`/mail`'s list, and any client
  that can't yet read the headers inside the encryption).
- **Size:** Email Routing's limit is 25 MiB; base64 and JSON bring that to about 34 MiB, under the
  bridge's `MAX_BODY` of 40 MiB.

Nothing else in the worker changes: the address lookup, the crew policy, `forward_to` and the
fan-out all call `deliver()` as before.

## 3. Telling the two forms apart

The server has to know which form a row holds, because it builds a different message for each
(§4), and it can't look inside. So:

- **A column, `mail_objects.form`:** `'text'` (every existing row, the default) or `'mime'`. It
  says only whether a message arrived before or after the switch.
- **The bridge payload gains `"form": "mime"`.** `Delivery` refuses unknown fields
  (`deny_unknown_fields`), so n3xu5d has to understand the field before the worker sends it:
  n3xu5d ships first, the worker after.
- An attachment row can't be `'mime'`, and a `'mime'` message can't have attachment rows: the
  bridge refuses both.

## 4. What JMAP serves

- **`'text'` rows:** unchanged (`jmap/message.rs`: the body as an inline-PGP `text/plain` part,
  each attachment as its own part). Old mail needs no migration.
- **`'mime'` rows:** a PGP/MIME message (RFC 3156), built the same way, deterministically and sized
  from the stored size alone:
  - the outer header as today: `Date` from `received_at`, the placeholder `Subject` and `From`
    (`message.rs` `SUBJECT`, `FROM`), a `Message-ID` from the email id;
  - `Content-Type: multipart/encrypted; protocol="application/pgp-encrypted"`, with the
    `application/pgp-encrypted` part (`Version: 1`) and an `application/octet-stream` part holding
    the stored message, armored.
- **`hasAttachment`** is `false` for `'mime'` rows, because the server can't tell. A client learns
  the truth when it opens the message.
- **Threading:** the real `Message-ID`, `In-Reply-To` and `References` are inside, so a client
  threads only after decrypting. The server's `threadId` stays one per message, as now.

The decrypted part is the whole original message, its own headers included. That's how the IETF
header-protection work carries protected headers, but whether MailCraft's decryption (PR #1115)
shows the inner `Subject` and `From` in place of the outer placeholders hasn't been checked. It's
the question to ask upstream alongside the key holder (`MAILCRAFT.md` §3.3).

## 5. When it can ship

`/mail`'s reader (`/mail.mjs` `openMsg()`) expects the `plaintextBody()` shape, and it would show a
`'mime'` body as raw MIME, the 11-09 problem again. Two ways out:

1. **Keep `MAILCRAFT.md`'s order** (recommended): the switch ships after MailCraft can open
   n3xu5 mail (step 3) and `/mail`'s reader retires. Nothing is built twice.
2. **Ship earlier,** with `/mail`'s reader taught to read MIME. In JavaScript that's another
   vendored parser. In Rust it waits on the browser module (`BROWSER-WASM.md`) and a MIME
   crate, a new dependency to explain under D-38. Only worth it if step 3 stalls for months.

The `.gpg` download returns the whole message either way, so `gpg -d` shows MIME again. When
this ships, `/mail`'s "download .gpg" link should say so.

## 6. Tests

- **The bridge** (`tests/mail_bridge.rs`): a `'mime'` delivery is stored with its form; an
  attachment under it is refused; a `'mime'` attachment row is refused; an old worker's payload
  without `form` still gives `'text'`.
- **JMAP** (`tests/jmap_mail.rs`): a `'mime'` row comes back as `multipart/encrypted` with exact
  sizes (`message.rs`'s `layout_sizes_match_what_build_writes` gets the second form), and the
  armored part decrypts, with the test key through `n3xu5-pgp`, to the original bytes exactly.
- **The worker end to end** (`mail_bridge::the_patched_reference_email_gate_delivers_end_to_end`,
  laptop only, since it needs the reference's packages): a message with HTML, a `Cc` and an
  attachment arrives as one object whose plaintext is the input, byte for byte.

## 7. Build order

| Step | What | Who | Ships when |
|---|---|---|---|
| G1 | Migration (`form`), the bridge field and its refusals, JMAP's PGP/MIME form | C | any window; nothing sends `'mime'` yet |
| G2 | `deliver()` stores `message.raw`; the payload says `form`; no attachment objects | C writes, Nova deploys the worker | after G1 is live and after `/mail`'s reader retires (§5) |
| G3 | Stop writing `enc_meta` | C | when the clients members use show the protected headers |

Rolling back G2 is redeploying the previous worker. Mail that arrived in between stays `'mime'`
and JMAP keeps serving it.

## Not verified

Read on 12-16: `workers/email-gate/src/index.js` and its README, `mail_bridge.rs`'s module docs and
`Delivery`, `jmap/message.rs`'s module docs and types, `MAILCRAFT.md` and `JMAP.md` §5. Not read:
MailCraft's PR #1115 code, and whether Email Routing's `message.raw` is the bytes exactly as
received (assumed from its documentation's name, not checked).
