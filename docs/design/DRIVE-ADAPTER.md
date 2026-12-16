# The n3xu5 Drive adapter for the Craft apps (design, 2026-12-16)

The queue's "Encrypted n3xu5 Drive adapter for `craft-cloud`, with a generic OIDC sign-in" row,
`CONNECTORS.md` §2 Stage 2 and §3.2. It's crypto and sign-in, so this note comes before any code.

## 1. What it is, and what it isn't

**It is** a `craft-cloud` adapter that lets a desktop Craft app (WordCraft, SheetCraft and the rest)
open, save, list and move a member's n3xu5 Drive files directly. The app signs in once, unlocks the
member's keys on the member's own machine, and from then on reads and writes plaintext in its own
memory while the server only ever sees ciphertext. That closes the gap ledger's "plaintext copies
in Downloads" row (`CONNECTORS.md` §7): today the only way to edit a Drive file in a desktop app is
download, edit, upload, which leaves a plaintext copy behind.

**It isn't** a web feature. In the browser the host page already holds the keys and hands the app
bytes (`OFFICE.md`, the relay). RFC-0025 also puts web sessions out of scope for adapters.

**It isn't** a WebDAV view. A WebDAV client would get ciphertext it can't use (`CONNECTORS.md` §3).

## 2. What already exists (checked in this repo on 12-16)

Nearly everything the adapter needs on the client side is already in **`crates/member`**
(`n3xu5-member`), the crate `n3x me` and the desktop app share:

| Need | Where it is today |
|---|---|
| Sign-in | `SignIn::start` / `finish`: a public OIDC client (`client_id` `n3x`) with PKCE (S256), `state`, `nonce` and a loopback redirect on `127.0.0.1:<port>/callback` (RFC 8252), scope `openid profile`. The ID token is traded for an API session at `POST /auth/native` (`crates/web/src/rp.rs`), which only answers on a site whose config names a `native_client`. |
| Keeping secrets | `Keep`: the OS keychain, else mode-600 files. |
| Unlock | `Member::unlock(typed)`, `remembered()`, `lock()`, `sign_out()`. The remembered unlock is sealed under a key the server holds on the session's row, so it ends with the session. |
| List files | `Unlocked::files()`: `GET /api/files`, names opened locally with `open_blob`. |
| Read a file | `Unlocked::file(id)`: `GET /api/files/dl?id=`, opened with `open_blob`. |
| Add a file | `Unlocked::upload(name, bytes)`: name and body sealed with `seal_blob`, then `POST /api/files?name=`. |

All crypto comes from `crates/client` (`unlock`, `open_blob`, `seal_blob`, `data_private_key`,
`split_password`), the same code `BROWSER-WASM.md` moves the browser onto.

On the server:

- `POST /api/files?replace=<id>` stores a new ciphertext for one of the member's own files
  (RS-70). It's **last write wins**: there's no version check.
- `?folder=<id>` uploads into a Drive folder. Folders, rename, move, trash, restore and purge are
  `/api/drive/*` (`crates/web/src/apps/drive.rs`).
- Every upload, including a replace, writes a **new object key** (`u/<user>/<random>.bin`,
  `crates/store/src/lib.rs`) and the row points at it. So `user_files.r2_key` already changes on
  every save, which makes it a version without a migration (§5).
- Shared folders are groups. A group file has a `rev`, and a save that names an old `rev` gets a
  409 (`crates/web/src/apps/groups.rs`). `n3xu5-member` has no group calls yet.
- The IdP's `grant_types_supported` is `authorization_code` and `refresh_token`. No device flow.

## 3. The shape

Two layers, because only one of them is about n3xu5:

1. **A generic OIDC sign-in** that any adapter can use with any standard provider: discovery
   (`/.well-known/openid-configuration`), authorization code with PKCE and a loopback redirect,
   refresh tokens, and the device flow (RFC 8628) where the provider offers it. Nothing in it
   names n3xu5. It works for Nextcloud, Keycloak, Authentik, Kanidm and the rest, which is the
   "support every standard" half of D-50. It belongs upstream, next to `craft-suite-account`,
   and n3xu5's IdP is its test server.
2. **The n3xu5 adapter**: takes the ID token from layer 1, trades it at `/auth/native`, unlocks the
   keys, and implements `craft-cloud`'s `Files` over `/api/files` and `/api/drive/*`, sealing and
   opening on the member's machine.

Layer 1 is mostly a lift of `SignIn` out of `n3xu5-member` with the hard-coded `client_id`,
endpoints and scope made parameters. `n3xu5-member` then uses it too, so there's one copy.

**Where the adapter lives.** It depends on `n3xu5-member` and on `craft-cloud`. RFC-0024 allows
vendor-specific adapter crates, so it can live in this repo as `crates/craft-cloud-n3xu5`. But
`deny.toml` refuses git sources, and `craft-cloud` wasn't checked for a crates.io release here.
If it has none, either the crate lives in craft-libs (depending on `n3xu5-member` from crates.io)
or `deny.toml` needs an exception, which is Nova's call because the file is guarded.

**Secrets.** RFC-0025 keeps them in the OS keychain through `craft-suite-account`. `Keep` already
does the same thing. The adapter should store through `craft-suite-account` so the app's account
list shows n3xu5 like any other provider, and `Keep` becomes the fallback for `n3x me`. What goes in
the keychain is the same as today: the API session and the remembered unlock, never the password,
never the data key in the clear.

## 4. Mapping onto `Files` (unverified: `craft-cloud`'s trait wasn't read for this note)

`CONNECTORS.md` §3 read `craft-cloud`'s `lib.rs` on 11-26 but didn't record its method names, so
this table is by meaning, not by signature. It needs a check against the trait before any code.

| `Files` operation | n3xu5 call | Done on the member's machine |
|---|---|---|
| List a folder | `GET /api/drive/list` | open each `name_ct` |
| Read | `GET /api/files/dl?id=` | `open_blob` |
| Create | `POST /api/files?name=&folder=` | `seal_blob` the name and body |
| Overwrite | `POST /api/files?replace=<id>&if=<version>` (§5, new) | `seal_blob` |
| Rename | `POST /api/drive/rename` | seal the new name |
| Move | `POST /api/drive/move` | none |
| Delete | `POST /api/drive/trash` | none (restore stays in the web Drive) |
| Version / ETag | the `version` field (§5, new) | none |

A file's name is ciphertext on the server, so a path like `/Reports/q4.docx` only exists after the
adapter has listed and opened the folder. The adapter keeps a small in-memory map from path to id
while it's unlocked and drops it at lock.

**Shared folders come second.** They need the group key: list the member's groups, unwrap each
group key with the member's private key, then the same calls against the group routes with the
`rev` check that already exists. `n3xu5-member` has none of that yet, so the first version shows
My Drive only and says so.

## 5. The one server change: conditional replace

`craft-cloud` makes conflict handling an acceptance test for every adapter (`If-Match` where the
protocol has it). Personal files are last write wins today, so two devices saving the same file
would silently lose one save. The fix needs no migration:

- **The version** is an opaque string derived from `r2_key`, for example the first 16 bytes of
  `SHA-256(r2_key)` in base64url. It changes on every save because every save writes a new key,
  and it doesn't reveal the storage path. `/api/drive/list` and the replace reply carry it as
  `version`. `/api/files` and the new-upload reply stay as they are, because they match the
  reference byte for byte; the adapter lists through `/api/drive/list` anyway.
- **`?if=<version>`** on a replace makes it conditional. The `UPDATE` gains
  `AND r2_key = <the key the version was made from>` and the handler checks `rows_affected`. Zero
  rows means someone else saved first: delete the object just written and answer **409** with the
  current version, as group saves already do. Checking in the `UPDATE`, not in the earlier
  `SELECT`, closes the gap between the two.
- A replace without `?if=` keeps working as it does, so the web office's Save doesn't change.

This is the only change outside the adapter, it's small, and it's useful to the web office too
(a second tab's save would stop overwriting the first). It doesn't touch any path in
`scripts/review-check.sh`'s list, so it isn't under the sign-in freeze.

## 6. What the server learns, and what the member's machine holds

- **The server** sees the same thing it sees from the web Drive: ciphertext names and bodies,
  sizes, times, folder ids, and now which session saved. Nothing new.
- **The member's machine** holds the data key in the adapter's memory while unlocked, and plaintext
  in the app's memory while a file is open. The remembered unlock in the keychain is useless
  without the session row on the server, as today.
- **The app's own temp and autosave files** are outside the adapter's reach. If an app writes
  recovery copies to disk, the plaintext problem moves from Downloads to the app's cache. Each
  app's behaviour needs a check, and an upstream ask may follow (a `Files` hint that a document is
  sensitive). Not verified for any app.
- **Lock** drops the data key, the path map and any cached plaintext the adapter holds, and the
  adapter answers "locked" until the member unlocks again.

## 7. Tests

- **Layer 1:** sign-in against n3xu5's IdP in the test server, building on what's there today
  (`n3xu5-member`'s unit tests start a loopback sign-in, and `crates/web/tests/native_signin.rs`
  covers `/auth/native`), plus discovery parsing against saved documents from two other providers.
- **Conditional replace:** a save with the current version succeeds and changes the version; a
  save with an old version gets 409, changes nothing and leaves no orphan object; a save without
  `?if=` still overwrites; another member's id is 404 either way.
- **The adapter:** `craft-cloud`'s own acceptance tests (conflict handling among them) run against
  the test server. A round trip of a file through create, read, overwrite and rename checks that
  the server only ever stored bytes that don't contain the plaintext.
- **Lock:** after `lock()`, every call answers locked and no key material is left in the adapter.

## 8. Steps

| Step | What | Who | Touches sign-in (WORKFLOW §3)? |
|---|---|---|---|
| A1 | Conditional replace and the `version` field (§5), with tests | C | No |
| A2 | Read `craft-cloud`'s `Files` trait and correct §4 | C | No |
| A3 | Lift `SignIn` into a generic OIDC crate; `n3xu5-member` uses it | C | Treat as yes: it's sign-in, though `crates/member` isn't in the §3 path list |
| A4 | `craft-cloud-n3xu5`, My Drive only | C | Yes (it unlocks keys) |
| A5 | Device flow on the IdP (RFC 8628) | C | **Yes** (`crates/web/src/oidc.rs`) |
| A6 | Shared folders (group keys) | C | Yes |
| A7 | Offer layer 1 upstream to craft-libs | draft by C, Nova posts | n/a |

A1 is built (`crates/web/src/apps/files.rs`, test
`a_replace_that_names_an_old_version_is_refused_and_leaves_nothing_behind`). A2 can go now. A3 onward wait until after the 12-16 deploy window and Nova's review, and
A4 also waits on where the crate can live (§3).

## Not verified

- `craft-cloud`'s trait methods, its crates.io status, and `craft-suite-account`'s API: none were
  read for this note (§3, §4).
- Whether any Craft app writes plaintext recovery files (§6).
- That other providers' discovery documents parse the way §7 assumes.
