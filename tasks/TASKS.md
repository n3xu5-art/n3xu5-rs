# Rust restack — tasks

Companion to `00-RESTACK.md`; read that first. Each task is one OpenCode run or one Claude
session. **Owner:** **C** = Claude (judgment: design, crypto, security, review), **O** = OpenCode
(mechanical: spec + tests already written), **N** = Nova (hands, money, decisions).
**Size:** S ≈ under an hour of agent work, M ≈ one sitting, L = split it before starting.

## How an O task runs

```
timeout 90m opencode run --dir ~/DevOps/Native/n3xu5-rs -m opencode/deepseek-v4.1-flash-free \
  "Do task RS-NN from tasks/TASKS.md. Read tasks/00-RESTACK.md first. Stop when its Done-when commands pass; do not start another task."
```

- **Wrap every run in `timeout`.** The RS-28 run hung for two hours with nothing written; a
  90-minute cap ends a stalled run. Afterwards: `git status --short`, `just guard`, then the
  task's Done-when commands, before believing anything it said.
- **Shortcut:** `scripts/oc-task.sh RS-NN` does the run above, then `git status`, `just guard`
  and `just check`, logging to `target/oc-logs/`. It needs a clean tree and never commits.
- **The O tasks that are ready now:** none; RS-81..83 are done. New briefs go in the "Parity
  round" section.

- A free model is pinned on every run. The allowlist `opencode.json` (RS-01) means anything
  unlisted is auto-rejected. **No `cargo add`:** dependencies are pre-declared by Claude in the
  task's prep step.
- The reference implementation is read from `reference/`, a pinned read-only export made by
  `just ref-sync`. OpenCode never reads or edits `WebDev/n3xu5` directly, and paths outside the
  repo get rejected anyway.
- **Claude verifies every O task:** re-runs its Done-when commands plus `just check`, reads the
  diff, and checks `git -C reference status` is empty, then commits only when Nova asks. A task
  OpenCode reports done but that fails re-verification goes back with the failure output, not a
  rewrite.
- O tasks in different crates can run in parallel, each in its own `git worktree`.

---

## Phase 0 — scaffold

### RS-00 — Answer D-1…D-14 · N · S
Answers go in `00-RESTACK.md` §7 (Claude records them). **Answered 10-23:** D-1 (Gitea origin),
D-2 (hybrid first), D-6 (not blocking), D-9 (SAVUG not ported). Nothing left blocks Phase 0–2;
the remaining decisions have defaults and matter from Phase 5 on.

### RS-01 — Workspace + gates · C · M
**✅ Done 2026-10-23 (uncommitted).** `just check` exit 0 on stubs; headless OpenCode checks: `cargo add` → rejected, edit root `Cargo.toml` / `reference/` → denied, `cp` → rejected, `just --list` and member-crate edits → allowed. `just guard` needs the baseline commit to exist first. Reference pinned at `2a85790`.
Create `Native/n3xu5-rs` with a `gitea` remote **as `origin`** (`git.n3xu5.art:2222`, user
`n0v4p4x`, using the existing `~/.ssh/n3xu5vps_ed25519`) and no GitHub remote. Creating the repo on
Gitea is either Nova in the UI or a short-lived token minted with `gitea admin user
generate-access-token`, which Nova then revokes. **Pushing still waits for Nova's ask.** Then the
workspace and crate stubs per §3. Add `[workspace.dependencies]` with every
library pick pre-declared (so O tasks never need `cargo add`), `justfile` (`check`, `smoke`,
`ref-sync`, `ref-serve`), `deny.toml`, `typos.toml`, `rust-toolchain.toml` (stable, pinned),
`opencode.json` (allowlist; adds `just *`, `n3x smoke*`, `node reference/workers/auth/scripts/*`,
`sqlite3 :memory:*`), `AGENTS.md`. The spec and `spike-pgp/` move into `tasks/` (one copy; the old
location keeps a pointer README).
`just ref-sync` = `git -C ~/DevOps/WebDev/n3xu5 archive <pinned sha> | tar -x -C reference/`
(gitignored), with `node_modules` symlinked from the source tree.
**Done when:** `just check` is green on the stubs; a deliberately added `cargo add` in a test
OpenCode run is auto-rejected.

### RS-02 — Reference server + scenario format + runner · C · M · needs RS-01
**✅ Done 2026-10-24.** `scripts/ref-server.mjs` (real worker @ `2a85790`, in-memory D1/R2, real rate limits, outbound fetch blocked, `POST /__test/reset`), `scenarios/README.md` + `seed.json`, `n3x smoke` (6 unit tests). 16 checks in 4 files green against the reference.
- `scripts/ref-server.mjs` (in the workspace, run against `reference/`): lift the D1/R2/DO shims
  out of `web-smoke.mjs`, serve the real `src/index.js` `fetch` over `http://127.0.0.1:8787`,
  seeded with fixed test accounts (one user, one crew, one admin; test PGP keys generated at
  seed time, never committed).
- The scenario TOML schema; `n3x smoke --base URL DIR`.
- Port the first ~10 checks from `web-smoke.mjs` as scenarios.
**Done when:** `just ref-serve & n3x smoke --base http://127.0.0.1:8787 scenarios/` is green.

### RS-03 — Stalwart spike · C · M · local only · not blocking (hybrid phase covers mail)
Run Stalwart on the laptop (binary, not on any VPS) and answer D-2's three verify questions:
community-edition licence/features, directory auth against n3xu5 (OIDC or SQL), and whether it
encrypts inbound mail to an **openpgp.js-generated** test key that the browser path can decrypt
(reuse `spike-pgp/harness`). Also check whether JMAP can hand ciphertext to `n3xu5d` unchanged.
Write `spike-stalwart/FINDINGS.md` in the same style as `spike-pgp/FINDINGS.md`.
**Done when:** findings exist and D-2 has a recommendation backed by them.

## Phase 1 — foundations

### RS-10 — `n3xu5-pgp` · C signatures + tests → O implementation · M · needs RS-01
**✅ Done 2026-10-25: API/contract by C, implementation by OpenCode (1st run, 6 non-fatal denials), reviewed line by line by C.** Contract file untouched (checksum); 9 contract + 4 interop tests (the 16-category/36-case spike matrix over every key × format × direction, line-ending parity with openpgp.js, subkey selection against openpgp.js `getEncryptionKey`). **Bug found in review and fixed by C:** a revoked or expired *primary* key was still encrypted to via its valid subkey; openpgp.js refuses (`verifyPrimaryKey`). New interop test `a_revoked_or_expired_primary_key_cannot_be_encrypted_to` failed before the fix (Rust returned the subkey id) and passes after; subkey revocations now also respect their creation time. **Deny decisions (C):** rPGP default features off (drops bzip2); `wasm` feature on for wasm32; `RUSTSEC-2026-0387` (crypto-bigint, NIST/X448 only; our keys are curve25519) and `RUSTSEC-2023-0071` (RSA Marvin, private-key ops only) ignored with reasons in `deny.toml`, revisited on rPGP releases. Uncommitted.
**C's half is done (2026-10-25):** the public API with full docs is in `crates/pgp/src/lib.rs`
(every body is `unimplemented!("RS-10")`), and the contract is `crates/pgp/tests/api.rs`: 9
tests, all currently failing at those stubs. Dependencies (`pgp` 0.21, `rand` 0.8, `thiserror`)
and the `interop` feature are declared.

**O's half:**
1. **Implement every function body in `crates/pgp/src/lib.rs`.** Don't change any signature,
   doc comment, type or error variant, and **don't edit `tests/api.rs`**. If the contract
   looks wrong, stop and report it. Start from `tasks/spike-pgp/src/main.rs`; the rPGP 0.21
   calls known to work:
   - keys: `SignedPublicKey::from_reader_single(&bytes[..])` (or `from_armor_single`) then
     `verify_bindings()`; same for `SignedSecretKey`. Wrong block type → `WrongKeyKind`.
   - encrypt: `MessageBuilder::from_bytes("", data)`; **for `Payload::Text`, first
     canonicalise line endings exactly as the crate docs say** (insert CR before every LF that
     lacks one; leave a lone CR), then `.data_mode(DataMode::Utf8)`; then
     `.seipd_v1(rand::thread_rng(), SymmetricKeyAlgorithm::AES256)`,
     `.encrypt_to_key(rand::thread_rng(), &subkey)` once per recipient,
     `.to_armored_string(rng, ArmorOptions::default())` or `.to_vec(rng)`.
   - read: `Message::from_armor(BufReader::new(bytes))` when it starts with `-----BEGIN`,
     else `Message::from_bytes(bytes)`; recipients come from `Message::Encrypted { esk, .. }`
     → `Esk::PublicKeyEncryptedSessionKey(p)` → `p.id()`.
   - decrypt: `message.decrypt(&Password::from(pass), &key)`, decompress if compressed,
     `as_data_vec()`; any failure to open → `CannotDecrypt`. `decrypt_text` then applies
     `nativeEOL` (CRLF → LF; lone CR kept).
   - **`encryption_key_id` is the security-relevant part:** binding signature verifies;
     key flags include encrypt-communications or encrypt-storage; the algorithm can
     encrypt; not expired at `now` (creation time + the binding signature's key-expiration
     subpacket, if present); not revoked (a valid subkey-revocation signature); pick the
     **most recently created** qualifying subkey; else the primary key if it qualifies the same
     way; else `NoEncryptionKey`.
2. **`crates/pgp/tests/pgp_interop.rs`, behind `#![cfg(feature = "interop")]`.** It shells out
   to `node` (openpgp.js from `reference/workers/auth/node_modules/openpgp`, via a helper
   script in `crates/pgp/tests/interop/`) and to `gpg` in a temporary `GNUPGHOME`:
   - **Port all 36 cases of `tasks/spike-pgp/harness/matrix.sh`** onto the crate's API (no
     spike binary).
   - **Line-ending parity:** for `"a\nb"`, `"a\r\nb"`, `"a\rb"`, `"a\r\r\nb"`, `"x\r"`,
     `"\n\n"`, `"tab\tline\n"`: Rust-encrypted text decrypted by openpgp.js (default
     `utf8`) equals what openpgp.js returns for its *own* encryption of the same text, and
     openpgp.js-encrypted text through `decrypt_text` gives that same string.
   - **Subkey selection against openpgp.js itself**, each comparing `encryption_key_id(now)`
     with openpgp.js `(await key.getEncryptionKey(undefined, new Date(now * 1000))).getKeyID()`:
     (a) gpg key with two encryption subkeys where the **newer one has expired** at `now` →
     the older one; (b) the **newer one revoked** → the older one; (c) **every** encryption
     subkey expired → Rust `NoEncryptionKey` and openpgp.js throws; (d) an RSA-3072 gpg key
     (primary sign/cert + encryption subkey) picks the subkey.

**Done when:** `cargo nextest run -p n3xu5-pgp` passes (the 9 contract tests); `cargo nextest
run -p n3xu5-pgp --features interop` passes (36 ported + the new ones); `cargo build -p
n3xu5-pgp --target wasm32-unknown-unknown` succeeds; `just check` passes. **C re-verifies line
by line. It's crypto.** Escalate any interop disagreement instead of adjusting a test.

### RS-11 — `n3xu5-db` baseline schema · O · S · needs RS-01
**✅ Done 2026-10-24 by OpenCode (deepseek-v4.1-flash-free, 2nd run), verified by Claude:** guarded files + reference untouched; generator byte-identical on re-run; every effect of the tolerated-skip migrations 0002/0016 present; 29 tables / 19 indexes / 1 trigger / forum seed rows; 5/5 tests, and a deliberately dropped index fails the equality test. Uncommitted.
**Decided by C, 2026-10-24:** the baseline is the **live D1 shape**. That means **skip
`0014_agent_credentials.sql`**: it's applied on staging only, nothing in the code uses its
`agent` role or `sessions.label`, and no later migration depends on it. A2 gets its own
migration in this workspace when it's designed. Also excluded: every `chat_*` table (D-8),
every `savug_*` table (D-9), and their indexes and triggers. Kept: **all other tables,
indexes and triggers**, plus the **`forum_forums` rows that `0018_forum.sql` inserts**,
since the forum depends on them (web-smoke uses forum ids 1–3).

Deliverables:
1. `scripts/build-baseline.mjs` (node, `node:sqlite`, no npm deps). In memory, apply
   `reference/workers/auth/schema.sql`, then every `reference/workers/auth/migrations/*.sql` in
   name order **except** `0014_agent_credentials.sql`, `0003_savug_tables.sql` and
   `0003_savug_seed.sql`, with web-smoke's error tolerance (a failing migration file is
   skipped). Then drop `chat_*` / `savug_*` tables plus anything attached to them. Write:
   - `crates/db/migrations/0001_baseline.sql`: a generated-file header comment (source sha from
     the `reference` symlink, date, exclusions), then every remaining `sqlite_master.sql`: tables
     first (in `rowid` order), then indexes, then triggers, each terminated with `;`, then
     `INSERT` statements for the `forum_forums` rows (explicit column list, ordered by `id`).
     **Byte-identical on a re-run**, so no timestamps beyond the date.
   - `crates/db/tests/fixtures/expected-schema.json`: built from the **node DB, not the dump**,
     holding for each table `PRAGMA table_xinfo` (name, type, notnull, dflt_value, pk) in order,
     index names with `PRAGMA index_list` uniqueness and columns, trigger names, and the
     `forum_forums` row count.
2. `crates/db`: add `sqlx` and `tokio` via `{ workspace = true }` in **its own** `Cargo.toml`.
   `pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");` and
   `pub async fn open_memory() -> sqlx::Result<SqlitePool>`, which connects with
   `foreign_keys = ON` and runs the migrator. No other public API yet.
3. `crates/db/tests/baseline.rs`: open the in-memory DB via `open_memory()` and assert the
   structure matches `expected-schema.json` exactly. Also assert directly: no table named
   `chat_*`, `savug_*` or `users_new`; the `users` CHECK constraint allows exactly
   `user`/`crew`/`admin` (no `agent`); `sessions` has no `label` column; `PRAGMA
   foreign_key_check` is empty; `forum_forums` has the expected row count.

**Done when:** `node scripts/build-baseline.mjs` run twice leaves `git status` showing no
difference between the runs; `cargo nextest run -p n3xu5-db` passes; `just check` passes. If
any migration other than 0014 fails to apply, or a kept table references an excluded one,
**stop and report it**; don't paper over it.

### RS-12 — `n3xu5-core` types · C · S · needs RS-01
**✅ Done 2026-10-25 by C (uncommitted):** `Handle` (case kept, compared `COLLATE NOCASE`-style), `GroupName`, `ProjectId`, `PageSlug`, `EmailAddress`, `Domain` (the tenant key), `Role` ladder with no path to admin, `InviteRole`/`GrantLevel`/`SessionStage`/`TicketStatus`/`Visibility`, typed ids, and `policy` (password length in **JS UTF-16 units**, PKCE, quotas). `CoreError`'s `Display` is the reference's own message. **Differential parity:** `scripts/core-parity.mjs` reads the 8 regexes verbatim from their cited reference lines and records JS verdicts on a 697-case adversarial corpus; Rust agrees on all 697, and a flipped verdict fails. **Finding:** the two group-name paths differ on the Kelvin sign `K` (admin path rejects; project path's Unicode `toLowerCase()` accepts it as `k`), so there are two constructors (`parse` / `parse_project`). Builds for wasm32.
Handle, ids, Role ordering, Email, domain error enum. Validation rules are copied from the
JS regexes and get one test per rule.

### RS-13 — `n3xu5-store` · O · S · needs RS-01
**✅ Done 2026-10-24 by OpenCode (2nd run; the 1st died reading `~/.cargo/registry` under the old `external_directory: ask`), reviewed by Claude:** API exactly as specified; guarded files, reference and registry untouched; 9/9 OpenCode tests over both backends. Claude added `tests/encoded_keys.rs`: percent-encoded dot segments (`%2E%2E`, `.%2E`, `%2F`) pass `Key::parse` but object_store 0.14 stores them literally under `root/<ns>/`, with no decode and no escape. The test pins that against future upgrades. Uncommitted.
**API decided by C, 2026-10-24.** No custom trait: `object_store::ObjectStore` already is the
seam (local disk now, S3/Garage later). Keys are stored verbatim in the DB (`r2_key` columns),
so imported data brings **existing keys**. The store must accept every legacy shape and also
build new ones identically. On local disk, **key validation is the security boundary**: media
keys come straight from a URL path.

R2 call sites in the reference, all 12 (put these in the crate docs as a table):

| Bucket → namespace | Key shape | Built at | Used by |
|---|---|---|---|
| `MAIL` → `mail` | `{user_id}/{uuid v4}` | `email-gate/src/index.js:210` | put: email-gate:211 · get: auth:661, auth:1225 |
| `PAGES` → `pages` | `{user_id}/{slug}` or `{user_id}/_home`; slug `^[a-z0-9_-]{1,32}$` | `auth/src/index.js:2271` (slug rule :2262) | put: auth:2272 · delete: auth:2285 · get: n3xu5-pages:98 |
| `FILES` → `files` | `u/{user_id}/{token}.bin`; token = 32 random bytes, base64url, unpadded (43 chars) | `auth/src/index.js:4250` (`randToken` :57) | put: auth:4251 · get: auth:4263 · delete: auth:4229 |
| `MEDIA` → `media` | the URL path after `/media/`, as-is (still percent-encoded) | `management-portal/src/index.js:90` | head :29 · get :44 · **ranged get** :63 |

Public API (`crates/store/src/lib.rs`), exactly this surface:
```rust
pub enum Namespace { Mail, Pages, Files, Media }          // as_str(): "mail" | "pages" | "files" | "media"
pub struct Key(String);                                    // validated; Display + as_str()
impl Key { pub fn parse(s: &str) -> Result<Key, StoreError> }
pub mod keys {                                             // builders for NEW objects, same shapes as above
    pub fn mail(user_id: i64, id: uuid::Uuid) -> Key;     // lowercase hyphenated uuid
    pub fn page(user_id: i64, slug: Option<&str>) -> Result<Key, StoreError>; // None → "_home"; slug rule enforced
    pub fn file(user_id: i64) -> Key;                      // fresh 43-char base64url token from the OS RNG
}
pub struct Store { /* Arc<dyn ObjectStore> */ }
impl Store {
    pub fn local(root: &std::path::Path) -> Result<Store, StoreError>; // creates root/{mail,pages,files,media}
    pub fn memory() -> Store;
    pub async fn put(&self, ns: Namespace, key: &Key, bytes: bytes::Bytes) -> Result<(), StoreError>;
    pub async fn get(&self, ns: Namespace, key: &Key) -> Result<Option<bytes::Bytes>, StoreError>;
    pub async fn get_range(&self, ns: Namespace, key: &Key, range: std::ops::Range<u64>) -> Result<Option<bytes::Bytes>, StoreError>;
    pub async fn head(&self, ns: Namespace, key: &Key) -> Result<Option<u64>, StoreError>;   // size in bytes
    pub async fn delete(&self, ns: Namespace, key: &Key) -> Result<(), StoreError>;           // missing = Ok (R2 semantics)
    pub async fn list(&self, ns: Namespace, prefix: &str) -> Result<Vec<(Key, u64)>, StoreError>; // sorted by key
}
#[derive(Debug, thiserror::Error)] pub enum StoreError { InvalidKey(String), InvalidRange, Backend(#[from] object_store::Error) }
```
Not found is `Ok(None)`, never an error. A range past the end of the object is `InvalidRange`.

**`Key::parse` rules:** 1–1024 bytes; no leading or trailing `/`; no empty segment (`//`); no
`.` or `..` segment; no `\`; no NUL or other ASCII control character. **Everything else is
accepted** (UTF-8, spaces, `%`, `+`), because legacy media keys can contain anything. Whatever the
backend does with special characters, a key must round-trip exactly: `list()` returns the same
strings that went into `put()`.

Dependencies (add with `{ workspace = true }` in `crates/store/Cargo.toml` only): `object_store`,
`bytes`, `thiserror`, `uuid`, `base64`, `getrandom`; `tokio` as a dev-dependency for tests. No new
crates (no `tempfile`): temp directories go under `std::env::temp_dir()` with a uuid name and are
removed at the end of each test.

Tests (`crates/store/tests/store.rs`), each run against **both** `memory()` and `local()`:
- put/get/head/delete/list round trip in every namespace; `delete` of a missing key is Ok;
  `get`/`head` of a missing key is `Ok(None)`.
- **Namespace isolation:** the same key in `mail` and `files` holds different bytes.
- **`get_range`:** first bytes, middle bytes, the last byte; a range past the end returns
  `InvalidRange`.
- **Legacy key shapes survive a round trip through `list()`:** one example of each table row,
  plus media keys `videos/My%20Clip.mp4`, `audio/a b.mp3`, `ünï/cödé.ogg`, `x+y.bin`.
- **Traversal and malformed keys are rejected** by `Key::parse`: `""`, `../x`, `a/../b`, `./a`,
  `/abs`, `a/`, `a//b`, `a\\b`, `a\u{0}b`, `a\nb`, and 1025 bytes of `a`.
- **Local backend only:** after `put`, the object exists under `root/<namespace>/…` and nothing
  has been written outside `root`. Check by walking the temp root's **parent** for any new entry
  besides `root` itself.
- **Builders:** `keys::mail` matches `^\d+/[0-9a-f-]{36}$`; `keys::page(7, None)` is `7/_home`;
  `keys::page(7, Some("Bad Slug"))` is an error; `keys::file` matches `^u/\d+/[A-Za-z0-9_-]{43}\.bin$`,
  and two calls differ.

**Done when:** `cargo nextest run -p n3xu5-store` passes and `just check` passes. If
`object_store` can't round-trip one of the legacy keys exactly on either backend, **stop and
report which one and why**. Don't change the validation rules to make it pass.

### RS-14 — Passwords · O · S · needs RS-12
**✅ Done 2026-10-25 by OpenCode (1st run, 3 non-fatal denials), verified by Claude:** guarded files, reference and registry untouched. `scripts/pbkdf2-vectors.mjs` evaluates the reference's own `hashPassword`/`verifyPassword` source (sliced from index.js, never re-implemented): 34 cases across every character class, a 1 000-iteration hash and all eight odd stored-value variants. Rust agrees on every case. A flipped verdict is caught by **both** the Rust test and the script's `--check`. An independent **Python `hashlib`** vector verifies too. Strict-vs-lenient base64 and non-canonical `iters` give identical verdicts because the reference compares the rebuilt canonical string. Noted, not fixed: an Argon2id hash with a huge `m` (tampered DB only) isn't capped like PBKDF2 iterations. Uncommitted.
**Sharpened by C, 2026-10-25.** Dependencies are already declared in `crates/auth/Cargo.toml`
and their APIs were compile-probed. Use exactly these (argon2 **0.6** changed its API):
`pbkdf2::pbkdf2_hmac::<sha2::Sha256>(pw, salt, iters, &mut [u8; 32])`;
`base64::engine::general_purpose::STANDARD` (padded, as the reference's `btoa`);
`argon2::{Argon2, Algorithm, Version, Params, PasswordHasher, PasswordVerifier}` with
`Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(19456, 2, 1, Some(32))?)`,
`.hash_password_with_salt(pw, &salt16)?.to_string()` and `.verify_password(pw, stored_str)`;
`getrandom::getrandom(&mut [u8; 16])`; `subtle::ConstantTimeEq`. **Don't add any crate.**

**What the reference does** (`reference/workers/auth/src/index.js:24–56`): `hashPassword` is
PBKDF2-HMAC-SHA256, 100 000 iterations, 16-byte random salt, 256-bit output, UTF-8 password,
stored as `pbkdf2$<iters>$<base64 salt>$<base64 hash>`. **`verifyPassword` doesn't parse and
compare hashes. It rebuilds the whole string** from the stored salt and `parseInt(iters)` and
compares the complete strings. So a non-canonical `iters` (`0100000`, `100000abc`), a wrong
prefix, non-canonical base64, or an empty hash all fail by not matching.

Deliverables in `crates/auth/src/password.rs` (`pub mod password;` in `lib.rs`), exactly:
```rust
pub fn hash(password: &str) -> String;                 // new hashes: Argon2id PHC, m=19456 t=2 p=1, 32-byte output, 16-byte random salt
pub fn verify(password: &str, stored: &str) -> bool;  // never panics; any malformed `stored` → false
pub fn needs_rehash(stored: &str) -> bool;            // true for every pbkdf2$… hash, and for an argon2id hash with params below the current ones
```
- **`verify` for `pbkdf2$…`:** split on `$` into exactly 4 parts; parse `iters` like the
  reference (leading decimal digits); base64-decode the salt; derive with PBKDF2; **build the
  candidate string exactly as `hashPassword` would** and compare it with `stored` using
  `subtle` over the full byte strings (length mismatch → false). It must reproduce the
  reference's verdict in every case, including the odd ones above.
- **Deliberate deviations from the reference** (put each in a doc comment): the reference
  **crashes (HTTP 500)** on a stored value that isn't a valid hash (the seed's placeholder `x`,
  bad base64, `iters` of 0 or NaN); Rust returns `false`. Rust also refuses (`false`) any
  `iters` above 2 000 000 instead of running it: stored hashes are server-written, so a huge
  count only means a tampered DB, and running it would be a denial-of-service lever.
- **`verify` for `$argon2id$…`:** `Argon2::verify_password`; any error → false.
- Anything else (neither prefix) → false.

Test vectors **from the reference's own code**, not a re-implementation:
1. `scripts/pbkdf2-vectors.mjs` (node, no deps): read
   `reference/workers/auth/src/index.js`, take the **source text** of `enc`, `b64`, `unb64`,
   `PBKDF2_ITERS`, `hashPassword` and `verifyPassword` (located by their definitions, lines
   24–56; fail loudly if they're not found), and evaluate them, so the vectors come from the
   reference's exact code. Write `crates/auth/tests/fixtures/pbkdf2-vectors.json` with, for
   each case, `password`, `stored` and the reference's `verifyPassword` verdict:
   - fresh hashes of: an ASCII password, an empty password, a 200-char password, one with `$`
     and `:`, one with non-ASCII (`pässwörd`, `日本語パスワード`), one with an emoji, one with
     a trailing space; for each, the right password (true), a wrong one (false), and a
     case-flipped one (false);
   - one hash at 1 000 iterations (verify honours the stored count);
   - **odd stored values, as variants of one real hash:** `iters` as `0100000`, `100000abc`,
     `+100000`; the prefix changed to `PBKDF2` and to `pbkdf3`; the salt re-encoded without
     padding; the hash part emptied; an extra `$x` suffix. Record whatever the reference
     returns, or `"throws"` when it throws.
   `--check` mode writes nothing: it re-runs the reference's `verifyPassword` on every recorded
   case and exits 1 if any verdict differs from the fixture. (Fresh salts make byte comparison
   meaningless, so this checks verdicts.)
2. `crates/auth/tests/password.rs`:
   - **every** fixture case: Rust's `verify` == the reference's verdict, where `"throws"`
     must become `false` in Rust;
   - `verify("x", "x")`, `verify("pw", "")`, `verify("pw", "pbkdf2$")`, `verify("pw",
     "pbkdf2$99999999$c2FsdA==$aGFzaA==")` are `false` and don't panic;
   - `hash` → `verify` round trip true; wrong password false; two `hash` calls differ (salt);
     the output starts with `$argon2id$v=19$m=19456,t=2,p=1$`;
   - `needs_rehash`: true for a fixture PBKDF2 hash, false for a fresh `hash()`, true for an
     argon2id string with `m=4096`.

**Done when:** `node scripts/pbkdf2-vectors.mjs --check` exits 0; `cargo nextest run -p
n3xu5-auth` passes; `just check` passes. If any fixture case disagrees, **stop and report
it**. Don't adjust the fixture or special-case the input to make it pass.

### RS-15 — Route inventory → `n3xu5-api` (this is A1) · O draft → C review · M · needs RS-01
**◐ O draft done + C-reviewed 2026-10-24 (1st run, 7 non-fatal denials):** 227 routes (auth 220; port: 186 yes, 18 no:D-8, 23 no:D-9), zero `"?"`. Verified: guarded files, reference and registry untouched; `routes-check` fails on a deleted route and on a source line off by 40; `IGNORED` holds only `/ws`; all 83 `switch` cases listed verbatim; declared `auth` cross-checked against each handler's own role checks (170 direct handlers; every flag explained: login/authorize entry points, ICS crew gate, the admin-only `/status` entry). **Committed `acd6cf5`.** A1 artifact = `docs/ROUTES.md` (Nova, 10-25; session map and DevOps AGENTS.md updated).
**✅ `n3xu5-api` types done by C 2026-10-25:** `ROUTES` table generated from `routes.json` (`scripts/routes-rs.mjs`, test-checked); 58 typed endpoints = every ported JSON route except the two `.zip` ones (`UNTYPED`, with reasons); lenient form/JSON fields; `Reply<T>` for the 200-with-error quirk. **26 real reference responses** round-trip unchanged (`tests/fixtures/`); a mutated fixture fails. Builds for wasm32.
**Findings for the port:**
- `guestMessage` (JSON `POST /api/messages`) **crashes with 500 in the reference since 2026-07-16**: `const { body }` shadows the `body()` helper, so the JSON path hits the TDZ. The form path works. **Port decision (C): make the JSON path work, `{ok:true}`. A crash isn't behaviour worth matching.** Its scenario asserts the form path against both servers and the JSON path against n3xu5d only.
- Six routes really answer **HTTP 200 with `{error}`** (handle, password, key rotation start/commit, page save/delete); proven on two by fixture. `Reply<T>` marks them; keep the quirk until a scenario says otherwise.
- OIDC `email` falls back to a hardcoded `{handle}@n3xu5.art`; the tenant should supply it (`federation.rs` docs).
**Sharpened by C, 2026-10-24.** O builds the inventory as **data plus two checks**, so
completeness and accuracy can be re-verified mechanically, not just eyeballed. C reviews it, then
writes the `n3xu5-api` types and copies the A1 artifact (O does neither).

**Where routing lives in `reference/workers/auth/src/index.js`** (read all five; a route can
be in any of them):
1. top-level `url.pathname === '…'` / `.startsWith('…')` checks in `handleRequest` (from ~5036);
2. per-area sub-routers that do their own path parsing: `mailWeb`, `adminWeb`, `forumWeb`,
   `chatWeb`, `accountWeb`, `fileWeb`, `ssoHub`, the calendar/project/support handlers, and the
   OIDC functions (`oidc*`), often splitting into segments or using `.match(/^\/…/)` with ids;
3. the `switch (route)` of `case 'METHOD /path':` lines (83 of them, from ~5123);
4. `ADMIN_OPS` (~4374). Those routes are **also** reachable as form POSTs that redirect to
   `/admin` (logic ~5104–5117); record that on each of them;
5. the form-vs-JSON rule at ~5103: a `POST` under the JSON API is JSON-only (415) unless it's in
   `publicForm` or `ADMIN_OPS`; record each route's accepted body type.

Plus the other workers: `n3xu5-pages` (`*.n3xu5.art` user pages), `n3xu5-home` (apex landing),
`management-portal` (Basic auth, ranged `/media/*`), `email-gate` (the `email()` handler: record it
as method `EMAIL`, path `*`).

Deliverables (all in this repo):
1. **`docs/routes.json`**: an array, one object per method+path, with keys **in this order**:
   `worker`, `method` (`GET`/`POST`/…/`ANY`/`EMAIL`), `path` (literal, or a pattern with `:name`
   for ids, e.g. `/board/t/:tid`), `handler` (function name), `auth` (`anon` · `user` · `crew` ·
   `admin` · `oidc-bearer` · `rp-secret` · `basic` · `pgp-stage` for mid-2FA), `body` (`none` ·
   `form` · `json` · `form|json` · `multipart` · `bytes`), `inputs` (`{ "query": [...], "form":
   [...], "json": [...] }` field names), `response` (`page` · `redirect` · `json` · `bytes` · `zip`
   · `module` · `none`), `rate_limit` (`RL_AUTH` · `RL_MSG` · `null`), `tables` (D1 tables the
   handler's own SQL touches, sorted), `buckets` (R2 bindings), `port` (`yes` · `no:D-8` for chat ·
   `no:D-9` for SAVUG), `source` (`<worker>/src/index.js:<line>`, the line where the route is
   matched), `notes` (string, may be empty). Sort by `worker`, then `path`, then `method`.
   **Chat and SAVUG routes are listed too**, marked `no:D-8` / `no:D-9`, not left out.
2. **`scripts/routes-check.mjs`** (node, no deps), exit 1 on any failure, printing every problem:
   - **Completeness:** extract every path literal from the reference sources (`pathname ===
     '…'`, `.startsWith('…')`, `case 'METHOD /…'`, `route === '…'`, `ADMIN_OPS` keys, and the other
     workers' path checks). Each must be covered by a `routes.json` entry, either an exact path
     or a pattern/prefix that matches it, **or** appear in an `IGNORED` list at the top of the
     script with a one-line reason per entry (e.g. a path used only as a redirect target).
   - **Accuracy:** for every entry, the cited `source` line must exist and contain the entry's
     path literal (or its static prefix), its `case` string, or its handler name.
   - **Shape:** every entry has every key, in order, with values from the allowed sets above.
3. **`scripts/routes-md.mjs`**: renders `docs/ROUTES.md` from `routes.json` (a header with
   counts per worker, per `auth` and per `port`, then one table per worker). Output is
   deterministic: running it twice gives identical bytes.

Work **one area at a time** and save `routes.json` as you go: it's long, and a crash
mid-file must not lose everything.

**Done when:** `node scripts/routes-check.mjs` exits 0; `node scripts/routes-md.mjs` run twice
gives byte-identical `docs/ROUTES.md`; `just check` passes. Anything you couldn't classify:
put `"?"` in that field plus a `notes` explanation. **Don't guess silently**; C reviews every `"?"`.
**Not O's job:** the `n3xu5-api` types, and copying the A1 artifact to `WebDev/n3xu5/docs/API-MAP.md`
or the vault (C does both after review).

## Phase 2 — server

### RS-20 — `n3xu5d` skeleton · C · M · needs RS-11, RS-12, RS-14
**✅ Done 2026-10-25 by C (uncommitted):** `n3xu5d` + `crates/web`: TOML config with tenants as data (`n3xu5d.test.toml`); `Host` → tenant (case folded, port stripped, unknown → 421); the reference's four always-on headers (set-if-absent, 101 untouched) and `htmlDoc` page headers/CSP verbatim; `{error}` responses (`internal error` 500); `bearer()`+`getSession()` session lookup; governor rate limits; browser modules served from `static/MANIFEST.json`; test mode (in-memory DB/store from `seed.json`, `POST /__test/reset`, absent outside test mode); `n3xu5-db::open_file` (WAL). `n3xu5-auth`: `Credential` seam (OPAQUE caveat documented) and ed25519 signed-request verifier (strict, skew, replay; forged requests don't burn nonces). **Parity:** new `platform/02-modules` (10) and `03-fallbacks` (3) pass on **both** servers; the 2 failures left in `platform/01-headers` need `/mail` (RS-33) and OIDC (RS-35). 6 web + 5 auth integration tests.
Config (TOML + env), AppState, error → response mapping, askama base layout ported from the
reference HTML shell, CSP and security headers matching `homepage/_headers` and the worker's
responses, session cookie middleware, `governor` limits (auth 5/min/IP, guest message 3/min/IP),
`ServeDir` for `static/`, `tracing` to stdout. **North-star constraints** (`00-RESTACK.md`):
tenant resolved from `Host` via a tenant table and config, with no hardcoded `n3xu5.art` (grep the
reference for every hostname default and list them); the password check behind a `Credential`
trait (PBKDF2/Argon2id now, OPAQUE later); an internal-request signature verifier (ed25519)
ready for RS-41.
**Done when:** the homepage and vendored `.mjs` scenarios pass on both servers, and the header
scenarios (CSP, cookies flags) pass.

### RS-21 — Extract the browser modules · O · S · needs RS-01
**✅ Done 2026-10-24 by OpenCode (1st run, 3 non-fatal denials), verified by Claude:** guarded files + reference untouched; all 10 files byte-identical to the live ref-server over HTTP (curl, independent of the extractor); `chat.mjs` correctly absent; `--check` fails on a 1-byte tamper; no script content hardcoded. Caveat: the vendor files' `text/javascript` content-type comes from the ASSETS shim, not from Cloudflare. Uncommitted.
`n3xu5d` has to serve **exactly** the browser JS the reference serves: the crypto UI depends on it
and `udk-crypto-test.mjs` pins those bodies. **The source of truth is what the reference worker
answers over HTTP**, not text copied out of `src/index.js`. Ten paths:

| Served path | Comes from | Write to |
|---|---|---|
| `/mail.mjs` `/udk.mjs` `/keys.mjs` `/login.mjs` `/rewrap.mjs` `/files.mjs` | inline `*_SCRIPT` consts | `static/js/<name>` |
| `/md.mjs` | `'export ' + renderMarkdown.toString()` | `static/js/md.mjs` |
| `/openpgp.min.mjs` `/argon2id.min.mjs` `/eff-wordlist.mjs` | `vendor/` via `env.ASSETS` | `static/vendor/<name>` |

**Not** `/chat.mjs` (D-8). Note on `/md.mjs`: production serves esbuild's reprint of the
function, so its *formatting* can differ from Node's `toString()`. Take the **Node/reference**
bytes (that's what parity is checked against) and say so in the manifest.

Deliverables:
1. `scripts/extract-browser-modules.mjs` (node, no npm deps): import the reference worker
   exactly the way `scripts/ref-server.mjs` does (same `cloudflare:workers` resolve hook), call
   `worker.fetch(new Request('https://n3xu5.art' + path), env)` for each path, with an `env` whose
   `ASSETS.fetch` reads `reference/workers/auth/vendor/`. Write each body byte for byte, then
   write `static/SHA256SUMS` (sha256sum format, paths relative to `static/`, sorted) and
   `static/MANIFEST.json`, mapping each served path to its file, its `content-type` **as the
   reference sent it**, and its source (`inline:MAIL_SCRIPT`, `function:renderMarkdown`,
   `vendor:openpgp.min.mjs`, …). Never hardcode any script content.
2. `--check` flag: re-fetch everything, compare with the files on disk and with
   `SHA256SUMS`, print each mismatch, and exit 1 if there are any (0 otherwise). Writes nothing.

**Done when:** `node scripts/extract-browser-modules.mjs` and then
`node scripts/extract-browser-modules.mjs --check` exit 0; a second extraction leaves
`git status -- static/` unchanged; the three `static/vendor/` files are byte-identical to
`reference/workers/auth/vendor/` (`diff` / `cmp`); `just check` passes. Any non-200 answer for
one of the ten paths: **stop and report it**.

### RS-22 … RS-3x — Area ports · O · M each · needs RS-20 (+ RS-10 where crypto shows up)
One task per area. For each area C first writes `scenarios/<area>/*.toml` and the routes it
covers (from ROUTES.md); O ports the handlers, queries and templates until the scenarios pass on
both servers. **Port behaviour, not structure:** match status codes, redirects, form fields and
visible text; don't transliterate the 5k-line file.

| Task | Area | Notes |
|---|---|---|
| RS-22 | login, logout, sessions, **second factors (passkeys, TOTP, recovery codes, email codes, PGP challenge; D-18 to D-21)**, **at the IdP tenant `sso.n3xu5.art`** (§ Identity, § Second factors, 10-25) | **C writes this one.** Security core; O drafts scenarios only. App `…/login` routes become redirects into the IdP. Passphrase unlock stays in each app (D-15); redirect baseline + popup with JS (D-16) |
| RS-23 | join / invites · ✅ 10-30 |  |
| RS-24 | account (+ `/api/account/keyless`, `/api/account/udk`) · ✅ 10-30 | blobs are opaque to the server; store, don't interpret  |
| RS-25 | groups / projects, crew self-admin · ✅ 10-30 |  |
| RS-26 | calendar (+ shares, events, actions) · ✅ 10-30 |  |
| RS-27 | files (`/files`, `/api/files`, `/api/files/del`) · ✅ 10-30 | ciphertext in / out only  |
| RS-28 | support tickets · ✅ 10-29 |  |
| RS-29 | finances (ledger page; donation addresses from config) · ✅ 10-29 |  |
| RS-30 | board / forum · ✅ 10-29 | encrypt-to-recipients uses `n3xu5-pgp`  |
| RS-31 | admin · ✅ 10-30 (onboard/reset open) | admin is seed-only; there must be no elevation path. Scenario asserts it  |
| RS-32 | user pages (`*.n3xu5.art`) + n3xu5-home + management-portal · ✅ 10-30 | Host dispatch from RS-20  |
| RS-33 | webmail UI (`/mail`, `/api/mail/read`) · ✅ 10-30 | reads ciphertext from wherever D-2 puts it  |
| RS-34 | **tenants + the first reusable module** | see RS-36; replaces the old SAVUG row (D-9) |
| RS-35 | **SSO + OIDC provider at `sso.n3xu5.art`**: issuer `https://sso.n3xu5.art`, first-party apps as RPs, host-only IdP cookie, back-channel logout, popup + `postMessage` callback page | **C writes this one.** Ticket SSO (`/sso/authorize`, `/sso/verify`) **retired** (D-17), so those routes aren't ported. **Also: public clients for native apps/games** (PKCE, no secret, loopback redirect per RFC 8252; the reference's token endpoint always demands a secret), with the device grant (RFC 8628) as a candidate. Integration doc: `docs/SSO.md`; Forsyth Zines and SAVUG depend on it; scenarios include the full code + PKCE flow from `tasks/2026-10-oidc-idp` |

### Test deployment prep · C · ✅ 10-30

The pre-weekend work in `docs/TEST-DEPLOY.md`:
- **Commands:** `n3x user add`, `n3x oidc client add` (the RS-35 "client register") and
  `n3x oidc keygen`. The logic is in `n3xu5_web::admin` and `OidcKeys::new_private_jwk`, with
  unit tests.
- **Image:** `deploy/Dockerfile` and `just image`, untested until Podman is installed.
- **Config:** `deploy/n3xu5d.test-deploy.toml`.
- **`scripts/deploy-check.py`** checks the deployment end to end.
- **Rehearsal:** production mode on the laptop passed all 15 checks and survived a restart.

### RS-24 — account · C · ✅ done 10-30

The identity decision applied: **no password is typed on an app**.

**At the IdP:**
- A **password change** page (`/password`): the current password plus 12+ characters,
  confirmed, rate-limited like login. On success it ends the member's other IdP sessions,
  which the reference didn't.
- **OIDC `prompt=login` and `max_age`:** the IdP session ends and the member signs in again,
  including any second factor. Neither parameter is carried into `return_to`, so it can't loop.

**App sessions** record `auth_time` from the ID token (migration 0010), and
`/<app>/login?fresh=1` asks the IdP for `prompt=login`.

**`/account`** (`apps/account.rs`) is the reference's page and POSTs, except:
- "change password" links to the IdP, and an old `POST /account/password` is sent there;
- **change handle** and **rotate PGP key** need a sign-in proven within 10 minutes, checked on
  the POST. They have no password field and offer "sign in again";
- rotation's text no longer says it changes 2FA (the PGP sign-in factor is separate, 22c).

**Two reference bugs fixed:** after the JS toggle and after storing a data key, the reference
re-rendered from the stale session, so the page showed the old state.

**Verification:**
- **Parity:** `scenarios/pages/account.toml` has 16 checks, byte-identical outside the
  intended sections and the two bug fixes, which are normalized. A full-page diff for user and
  crew showed nothing else differs.
- **Tests:** `tests/account.rs` (4: stale vs fresh, handle rename moving addresses, a real key
  rotation by decrypting the challenge, the password redirect) and `tests/fresh_signin.rs` (4:
  password change, `prompt=login`, `max_age`, app `?fresh=1` recording `auth_time`).
- **Mutation checks:** POST-side fresh checks, the 10-minute window, the current-password
  check, ending other sessions, `prompt` and `max_age`. Each is caught.
- **Not covered:** the key-verify step's own fresh check (it only matters if a rotation starts
  fresh and ends more than 10 minutes later).

**Fixed in passing:** `n3x smoke` read `scenarios/pages/*.toml` as scenarios and failed
outright after the parity commit. It now skips `pages/`. Smoke: n3xu5d 64/65 (the one failure
is `/mail` headers, which isn't ported), reference 29/29.

**JSON API (`/api/account/*`, done 10-30):** the same rules apply. `password` answers with the
IdP's password page. `handle`, `key` and `key/verify` need the fresh sign-in, and the
reference's `current` password field is ignored. `pages`, `page`, `page/delete`, `udk` and
`keyless` are the reference's: blobs are shape-checked, never opened, and the data key is
immutable once set.
- **Parity:** `scenarios/pages/account-api.toml` has 34 checks, all byte-identical. One case
  isn't listed: a page delete with no slug crashes the reference (500); n3xu5d answers `no such
  page`.
- **Tests:** `tests/account.rs` adds the JSON password, handle and rotation flows, stale versus
  fresh.

**Not yet:** the public user pages (`*.n3xu5.art`, RS-32).

### Review follow-ups — recovery, member scripts, admin levers · C · ✅ done 10-30

Nova's answers to `tasks/REVIEW-2026-10-30.md`, built the same day. Details are in that file
("Decided and built"):
- **Password recovery the member chooses** (`recover.rs`, migration 0012). Projects can limit
  the methods.
- **Member pages run scripts**, sandboxed, with `__Host-` cookies in production
  (`cookies.rs`) and `[pages]` config.
- **Admin:** the member directory, disable and enable, sign out everywhere, the invite list and
  revoke, and recovery links (`apps/admin_members.rs`, migration 0011).

**Tests:** `recover.rs` (5), `member_pages.rs` (3), `admin_members.rs` (2). Admin and account
parity normalize the new links and the scripts note.

### RS-33 — webmail · C · ✅ done 10-30

`/mail` and `/api/mail/*` (`apps/mail.rs` for reading, `apps/mail_send.rs` for sending) are the
reference's webmail. The server holds only ciphertext; reading happens in the browser or with
`gpg`.
- **Reading:** the inbox (50 a page, unread filter, trash, sort, flash with undo), bulk
  read/unread/trash/restore, the `.gpg` download (marks read), the passphrase-unlock page, and
  the JSON list, object and read routes.
- **Sending:** compose, then a preview and confirm, then send; and the JSON preview and send.
  Encryption is to the recipient's key: their member record for a crew address, else WKD. Crew
  mail without a key is refused. Unencrypted Markdown gets a styled HTML part.
- **Markdown:** the email renderer is ported with JS regex semantics. Its two negative
  lookaheads are emulated by retrying one character on. `tests/mail_markdown.rs` checks 18
  tricky inputs against the reference's own `/md.mjs` under node.

**Deliberate differences:**
- **One relay** (`[mail]`), instead of the reference's Resend-or-Brevo by domain. Members send as
  `<handle>@<relay from-domain>` (the reference: `@n3xu5.art`), Reply-To their real address.
- **WKD only for public DNS names** (dotted, no IP literal or port, HTTPS, no redirects). On the
  VPS a member-chosen domain could otherwise aim at the internal network. Test mode makes no
  lookups, as the reference harness blocks fetches.

**Plumbing:**
- The mailer's `Message` gained optional from, display name, Reply-To and HTML.
- `n3xu5_pgp::Cert::from_bytes` parses binary (WKD) keys.
- The `sha1` dependency is used for the WKD hash, checked against the spec's example.
- `seed.json` has mail fixtures (`mail`, `mail_bulk`), loaded identically by
  `scripts/ref-server.mjs` and `seed.rs`.

**Verification:**
- **Parity:** `scenarios/pages/mail.toml` has 57 checks, all byte-identical (signed-out pages
  and real sends aren't listed).
- **Tests:** `tests/mail.rs` covers multi-id bulk actions (deduplicated, other members' ids
  ignored). It also covers sends through the test outbox: encrypted to a crew key (decrypted in
  the test, no HTML part) and unencrypted Markdown (with its HTML part), the JSON send, and the
  GET bounce.

### RS-32 — public pages (user sites, apex landing, management portal) · C · ✅ done 10-30

`user_pages.rs` ports two reference workers:
- **`n3xu5-pages`:** a member's site at `<handle>.<coop domain>`, plus up to three project
  pages at `/p/<slug>`, written through `/api/account/page`.
- **`n3xu5-home`:** the apex landing page at `/` and `/index.html`, byte for byte.

Routing:
- **Config:** a `coop` tenant opts in with `user_pages = true`. A host one label under it is
  answered whole by `user_pages`, as the separate worker answered it; exact tenants such as
  `sso.` or `beta.` still win.
- **Apex fallback:** on the apex, paths outside the auth worker's route list get the home
  worker's plain-text 404.
- **The IdP's `/`** now dispatches by tenant kind.

**Markdown** is the reference's subset, with JS regex semantics (`\s`, `\d`, and `.` stopping at
`\r`). It's unit-tested against the reference's `renderMarkdown` under node, quirks included: a
link href is escaped twice, and `)` ends a URL.

**Harness:** the reference server now routes the zone as Cloudflare did (auth routes on the
apex, `n3xu5-home` for the rest of it, `n3xu5-pages` for `*.n3xu5.art`), sharing D1 and the
PAGES bucket.

**Verification:** `scenarios/pages/user-pages.toml` has 17 checks, all byte-identical (pages
saved through the account API, then served on the member's host).

**Open question for Nova:** an HTML page is served as stored, with no CSP, as the reference
does. A member's page on a same-site subdomain can run scripts. The apps' Origin checks, the
JSON-only gate and host-only `SameSite=Strict` cookies keep it from acting as the member, but a
`script-src 'none'` CSP on member pages would remove the question.

**Management portal (`portal.rs`, done 10-30):** the reference's `management-portal`:
- **Contents:** static pages plus `/media/*` streamed from the store's `media` namespace, with
  its byte-range rules.
- **Sign-in through the IdP (Nova, 10-30)**, replacing the hard-coded username and shared
  Basic-auth password. The portal is a `persona` tenant with `idp`, `sso_client` and
  `[tenant.portal]` (`assets` directory, `scope` default `portal:management`). Members holding
  that grant, and admins, get in.
- **Gate:** every request on the host is answered by the portal except `/portal/login`,
  `/portal/logout` and `/auth/callback`.
- **Static paths:** `x` also tries `x.html` and `x/index.html`, like Cloudflare's assets.
- **Media headers:** the store keeps no per-object metadata, so the content type comes from the
  file extension and there's no ETag.
- **Tests:** `tests/portal.rs`: the IdP redirect with no password field, grant/admin/none,
  asset resolution and traversal refused, ranges (exact, suffix, clamped, multi refused), full
  GET headers and `?download`, and startup refusing a misconfigured portal.
- **To switch it on** (whenever the portal moves):
  1. Register an OIDC client for `https://management.n0v4-n3xu5.art/auth/callback`.
  2. Add the tenant.
  3. Copy `public/` across and the `management-media` bucket into `media/` (RS-50).
  4. Invite its user and grant them `portal:management`.

### RS-27 — files · C · ✅ done 10-30

`/files` and `/api/files*` (`apps/files.rs`) are the reference's encrypted file store:
- the page (ciphertext list, delete form, and the unlock and upload panel when JS is on);
- list, upload, download and delete.

The server only ever holds `IV || ciphertext` and an encrypted name, in the store's `files`
namespace.

**Reference bug fixed:** its own upload never worked. `files.mjs` POSTs raw ciphertext with
no Content-Type, and the JSON-only gate answered `415 json only` (checked against the
reference). Here `POST /api/files` also accepts no Content-Type or `application/octet-stream`,
from this site's Origin, so `files.mjs` stays byte-identical. CSRF defence is unchanged: the
session cookie is `SameSite=Strict`.

**Verification:**
- **Parity:** `scenarios/pages/files.toml` has 25 checks, all byte-identical. Uploads use
  the reference's one working path, a JSON-labelled body.
- **Tests:** `tests/files.rs` covers the raw upload from this Origin and refused from another,
  other content types refused, the bytes round trip, owner-only download, deletion removing
  the stored object, the quota, and the JS page.

### RS-26 — calendar · C · ✅ done 10-30

`/cal`, the `.ics` feeds and `/api/cal/*` (`apps/calendar.rs`) are the reference's:
- **Pages:** the month grid and the list, with their create and RSVP forms and feed-link
  regeneration.
- **Feeds:** `/cal/event/<id>.ics`, `/cal/<project>.ics` and `/cal/me/<token>.ics`.
- **API:** the nine JSON routes (events, event GET/POST/PUT/DELETE, action, projects, share,
  unshare).

**JavaScript dates** (`apps/jsdate.rs`):
- `Date.UTC` with its overflow (Jan 31 plus a month is Mar 3, which recurrence depends on).
- `Date.parse` for the ISO forms V8 accepts, checked against 33 node outputs. V8's free-form
  parser (`Nov 1 2026`) isn't ported: those read as invalid.
- `parseInt`.

**API rows** (`apps/rows.rs`): `SELECT *` rows serialize in column order with each value's
stored type. Request values bind as the reference's harness binds them (numbers as REAL, so a
whole number sent to a TEXT column reads back as `"7.0"`; unverified against production D1).

**After the migration:** the time model (calendar systems, zones, operator-blind calendars,
clocks, calc) is sketched in `docs/design/TIME.md`. It includes a finding from this port: the
reference's `full-moon`/`new-moon` recurrences just step a calendar month.

**Harness:** the reference now runs with `TZ=UTC`, as Workers do. The laptop is EDT, and node
read `datetime-local` values as local time.

**Verification:**
- **Parity:** `scenarios/pages/calendar.toml` has 79 checks, all byte-identical, with feed
  tokens, UIDs, `DTSTAMP` and row timestamps normalized.
- **Coverage:** the month grid across a recurrence overflow and an out-of-range month, the list
  by month and upcoming, form errors, RSVP tallies, every feed, and the API's access rules
  (crew, public, owner, shared).

### RS-25 — projects (crew self-admin) · C · ✅ done 10-30

`/project` (`apps/project.rs`) is the reference's `projectWeb`: the index of projects you
manage, each project's page, and its seven manager forms (members, groups, group members,
aliases).

A manager holds `crew:<project>` at `manage`; admins manage every project. The boundaries hold
by construction:
- members are added at `read` or `write` only;
- a `manage` grant can't be removed here;
- nothing touches `users.role`;
- groups and aliases must be named `<project>` or `<project>-<sub>`.

`/project/login` and `/project/logout` are the IdP sign-in routes.

**Verification:**
- **Parity:** `scenarios/pages/project.toml` has 34 checks, all byte-identical (signed-out and
  crew-reauth pages are the known sign-in divergence and aren't listed).
- **Tests:** `tests/project.rs` covers what the keyless seed can't reach: a group member with a
  key, the role staying unchanged, another project's ops refused, and a `write` member not being
  a manager.

### RS-23 + RS-31 — join and admin · C · ✅ done 10-30

**Join moved to the IdP.** `sso.n3xu5.art/join` (`src/join.rs`) is the only place a new member
types a password:
- It keeps the reference's `doRegister` rules: the handle pattern, a 12+ character password,
  an unused and unexpired invite, a PGP key optional for members and required for crew, with
  an encryption subkey.
- The invite's scope becomes a `read` grant and its group a membership.
- Unlike the reference, it shares the login rate limit and is Origin-checked. The invite is
  claimed with `used_by IS NULL`, so two joins racing on one code can't both win. Joining
  doesn't sign you in.
- On an app site `/join` redirects to the IdP with its query, so links the reference minted
  still work.

**Admin** (`apps/admin.rs`) is the reference's page, the `ADMIN_OPS` (form → `303
/admin?msg=…`, JSON → JSON) and the admin ticket API, except:
- invite links point at the IdP's `/join`;
- **"onboard crew" and "reset credentials" aren't ported.** They generated the member's PGP
  private key on the server and showed the admin a temporary password. The page says so.
  Their replacement (e.g. a one-time reset link opened at the IdP) is Nova's call.

**No elevation path to admin:** an invite can't name `admin` (parity asserts the refusal), and
`elevate` only makes crew.

`/auth/ledger` moved from finances into the shared op runner, so its form path works now.

**Test seed:** n3xu5d now inserts the two rows the reference's harness gets from seed migrations
the baseline excludes (the `agents` group, the `savannah-underground` project).

**Verification:**
- **Parity:** `scenarios/pages/admin.toml` has 48 checks, all byte-identical outside the two
  normalized sections and invite codes.
- **Tests:** `tests/join.rs` (4): the full invite → join → sign-in flow, crew key rules, the
  reference's refusals plus expiry and Origin, the co-op redirect, and the admin form's link.

### RS-28 + RS-29 — support tickets and finances · O · M · brief (C, 2026-10-29) · ✅ done 10-29 by C

**OpenCode stalled:** the run read the reference and then hung until its 2-hour timeout,
with nothing written (checked against the snapshot). C ported both instead, to the same spec.
- **Parity:** `scenarios/pages/support.toml` and `finances.toml` are 22 checks, all
  byte-identical. The harness gained JSON bodies and per-server captures (each server's own
  random ticket token).
- **JS number formatting:** `apps/js.rs` has `to_fixed` (JS rounds an exact tie up, Rust rounds
  to even) and `number_to_string` (exponent form outside 1e-7…1e21), unit-tested against values
  node printed. A mutation (Rust's own float formatting) is caught by parity.
- **Shell fix:** `doc()` now escapes the page title the reference's way. askama wrote `&#38;`,
  which a ticket titled "a & b" exposed.
- **Not yet:** the admin form path of `/auth/ledger` (done with RS-31). Live block-explorer balances are
  ported but untested here; the seed sets no addresses.

Port both, **byte-identical**, in one run. They work like RS-30: read
`crates/web/src/apps/board.rs` and `crates/web/src/apps/mod.rs` for the pattern (`App`, `esc`,
`doc`, `redirect`, `json_only`, `sign_in`).

**Reference** (`reference/workers/auth/src/index.js`): `ticketForm`, `ticketSubmit`,
`ticketThreadPage`, `ticketThread`; `financialsWeb`, `cachedJsonFetch`, `btcBalance`,
`ltcBalance`, `apiFinancesLedger`, `addLedgerEntry`. The routing for these is around the
`/support`, `/finances`, `/api/finances/ledger` and `/auth/ledger` lines of the main fetch
handler.

**Routes:**
- `GET|POST /support`.
- `GET /support/t/{token}`, `POST /support/t/{token}/reply`, `POST /support/t/{token}/status`.
- `GET /finances`.
- `GET /api/finances/ledger` (admin, JSON).
- `POST /auth/ledger`, **JSON bodies only in this task**: a non-JSON POST gets
  `super::json_only`'s 415. The admin *form* path, which redirects to `/admin`, comes with RS-31.

**Notes:**
- **These pages are public.** Guests use them signed out, so don't send signed-out visitors to
  `sign_in`; the page just has no session (`app.session` is `None`). Guest tickets record the
  author as `guest`.
- **Origin:** the "submitted" page shows the site's origin. Use `https://<tenant domain>` (the
  reference test server builds `https://{host}`).
- **Rate limit:** `POST /support` spends a `Bucket::Msg` token (the reference's `RL_MSG`).
- **Ticket tokens:** random, like the reference's `randToken` (32 bytes, base64url, no
  padding). `crate::idp::new_token()` does that.
- **Finances numbers:** the formatting must match JavaScript exactly. USD uses `toFixed(2)`.
  Native amounts use `Number#toString`, which prints `1e-7` for 0.0000001. In the JSON ledger,
  whole floats print as `50`, not `50.0`, as JSON from JavaScript does. Write small helpers for
  these, with unit tests on the edge cases.
- **Donation addresses:** `BTC_DONATION_ADDRESS`, `LTC_DONATION_ADDRESS` and
  `XMR_DONATION_ADDRESS` come from `state.0.env`. When BTC or LTC is set, fetch the balance with
  `reqwest`, using the reference's URLs and `User-Agent`, and cache it in memory for 300 s. Any
  error shows `balance unavailable`. The test seed sets none, so tests make no network calls.
- **Files:** new `crates/web/src/apps/support.rs` and `crates/web/src/apps/finances.rs`. In
  `crates/web/src/apps/mod.rs` add only the two `pub mod` lines and the two `.merge(...)` calls.
  No other files, no new crates, no `unwrap()` on request data.

**Done when:**
```
PARITY_ONLY=support,finances cargo nextest run -p n3xu5-web --test parity
just check
```
both pass. **Don't edit `scenarios/pages/*`, `crates/web/tests/parity.rs`, `tasks/` or
`reference/`.** If a page genuinely can't match, stop and say which one and why.

### RS-30 — board / forum · O · M · brief (C, 2026-10-29) · ✅ done 10-29

**Verified by C:**
- **Parity:** `scenarios/pages/board.toml` is 52 checks across every route and role, all
  byte-identical to the reference (`crates/web/tests/parity.rs`).
- **Scope:** checksums taken before the run show OpenCode touched only `apps/board.rs` (new),
  the two allowed lines in `apps/mod.rs`, and `regex` in `crates/web/Cargo.toml`. Guarded
  files, specs and `reference/` are unchanged.
- **Review:** no SQL built from strings, no panics on request data, form POSTs origin-checked,
  and author/role checks as in the reference.
- **C's fix:** the reference's JSON-API gate (`415 json only` for a non-JSON `/api/*` POST, its
  CSRF stance) was missing from my spec and from the port. Now `apps::json_only` provides it,
  and two parity pages pin it (mutation-checked).
- **OpenCode's run:** it stopped correctly on a `typos` failure in my own `parity.rs`, without
  working around it.

Port the reference's board to `n3xu5d`, **byte-identical**. Read in `reference/workers/auth/src/index.js`:
`forumWeb` (from `ROLE_RANK` / `renderPost` to the end of `forumWeb`), `boardVault`, `boardPost`,
`boardList`, `apiBoardList` / `apiBoardPostH` / `apiBoardObj`, `allCrewKeys`, `memberKeys`,
`fmtTs`, `forumPaging`, `forumPager`. Also read `crates/web/src/apps/mod.rs` and
`crates/web/src/apps/hub.rs`, which show the pattern.

**Routes** (all on the co-op site, via the `App` extractor): `GET /board` and `/board/`,
`GET|POST /board/f/{fid}`, `GET|POST /board/t/{tid}`, `POST /board/t/{tid}/mod`,
`GET|POST /board/t/{tid}/delete`, `GET|POST /board/p/{pid}/edit`,
`GET|POST /board/p/{pid}/delete`, `POST /board/forum`, any other `/board/...` path → the
reference's "no such page" 404 page, `GET|POST /board/crew`, `GET /board/dl`,
`GET /api/board/list`, `POST /api/board/post`, `GET /api/board/obj`.
**Not yours:** `/board/login`, `/board/logout`, `/board/verify`. `crate::rp` already handles
login and logout, and verify is gone.

**How:**
- New file `crates/web/src/apps/board.rs`. In `crates/web/src/apps/mod.rs` add only
  `pub mod board;` and `.merge(board::routes())`.
- Build each page body as a string with `format!`, the same HTML as the reference's template
  literal, passing **every** interpolated value through `super::esc` (the reference's `escHtml`).
  Wrap it with `super::doc(title, body, status, Some(&session), "")`, the reference's
  `htmlDoc`. Its `page(...)` closure is `doc("board", "<style>.wrap{max-width:900px}</style>" + body, …)`.
  Use `super::redirect` for `redirectCookie` (303).
- **Signed out:** every board route returns `super::sign_in(&app.site, "/board")` (the API returns
  the reference's JSON 403 instead). That's a deliberate divergence; the parity file has no
  signed-out pages.
- `renderPost`, `fmtTs`, paging and the pager must give exactly the reference's output. Port
  `renderPost` step by step, keeping the same order of regex passes. `regex` is already a
  dependency of `n3xu5-web`.
- Queries: sqlx against the baseline tables (`forum_forums`, `forum_threads`, `forum_posts`,
  `board_posts`, `users`). Same columns and the same `ORDER BY`. Keep the 4-second per-author
  throttle (`MAX(created_at)` check), and the same soft deletes.
- Form POSTs check `crate::idp::origin_ok` like the reference's `originOk`.
- **Crew board encryption** (`boardPost`): if the text already starts with
  `-----BEGIN PGP MESSAGE-----`, store it as-is; otherwise encrypt the text to every crew key
  with `n3xu5_pgp::encrypt(&certs, Payload::Text(..), Format::Armored, now)`, using
  `Cert::from_armored` on each crew member's `pgp_pubkey` (and `data_pubkey` when present, as
  `memberKeys` does). No keys gives the reference's exact error. Add `n3xu5-pgp = { workspace = true }`
  to `crates/web/Cargo.toml` if it isn't there yet.
- No new crates, no edits to any other file, no `unwrap()` on request data.

**Done when:**
```
PARITY_ONLY=board cargo nextest run -p n3xu5-web --test parity
just check
```
both pass. The parity test runs the JS reference itself (it needs `node`) and prints `DIFF` with
the first differing bytes for any page that isn't identical. **Don't edit
`scenarios/pages/board.toml`, `crates/web/tests/parity.rs` or anything under `tasks/` or
`reference/`.** If a page genuinely can't match, stop and say which one and why.

### RS-22 slices (C, 2026-10-25). Login, second factors and security policy at `sso.n3xu5.art`
RS-22 is too big for one task. Each slice is finished and tested on its own, in this order.
The reference has no separate IdP, so these scenarios carry `servers = ["n3xu5d"]` (RS-22a
adds that to the runner); behaviour the reference *does* have (session rules, rate limits,
password verification, the PGP challenge's semantics) is still compared against it.

| Slice | What | Notes |
|---|---|---|
| **22a** ✅ 10-25 | runner `servers` field; `idp` tenant kind; IdP sessions (own table, own host-only cookie); no-JS password login page + `POST /login` (rate-limited, `Credential` verify, rehash-on-login); signed-in home; logout | Crew/admins without a factor land in an **enrol-only** state (global floor, D-19) |
| **22b** ✅ 10-26 | TOTP + recovery codes: enrol, verify, disable; factor table; TOTP secrets encrypted with an instance key | No-JS; `totp-rs` |
| **22c** ✅ 10-26 | PGP challenge as a factor (`n3xu5-pgp`), with the reference's semantics (nonce, TTL, single use) | Compared with the reference's `/auth/verify` behaviour |
| **RS-35 core** ✅ 10-26 | OIDC provider at the IdP, first-party apps as clients | Needed before apps can hand login to the IdP |
| **22g** ✅ 10-26 | every app's `…/login` → redirect into the IdP; app sessions issued from the OIDC code | Depends on RS-35 core |
| **22f** ✅ 10-26 | security policies: `security_policies` table, global floor in config, project-manager API/UI (validated with `Requirements::loosens`), suggestions, step-up at access | Logic already in `n3xu5-core::security` |
| **22d** ✅ 10-26 | passkeys (WebAuthn) | JS page; `webauthn-rs` |
| **22e** ✅ 10-28 | email codes: opt-in outside address, sent via the outbound relay | The PII cost is recorded in the spec |

**22a done (C, 2026-10-25):** `scenarios/idp/` (18 checks, n3xu5d-only) pass; rehash-on-login
test with a real reference PBKDF2 hash; migration `0002_idp_sessions`; `crates/db/build.rs` so
new migrations always rebuild (without it, n3xu5d shipped without 0002's table). Per-project
security policy logic is in `n3xu5-core::security` (D-22), ready for 22f. askama's `config` feature is off
(it only pulled in the unmaintained `basic-toml`, RUSTSEC-2026-0374, at compile time).

**22b done (C, 2026-10-26):** `n3xu5-auth::{totp, recovery, sealed}` (RFC 6238 vectors;
XChaCha20-Poly1305 sealing bound to `totp:<user>:<factor>`); migration `0003_second_factors`;
IdP pages to enrol (server-rendered QR, no JS), verify at login, use a recovery code, remove a
factor and regenerate codes. Guards: the auth rate limit (shared by login, enrolment and
verification), 5 wrong codes destroy the half-finished session, and a replay guard backed by a
conditional `UPDATE` (mutation-tested: disabling it fails the replay test). Crew can't drop
their only factor; enrolling lifts them out of enrol-only. **Production now needs
`secrets_key_file`** (64 hex chars, kept outside `data_dir`); test mode uses a random key.
6 integration tests in `crates/web/tests/factors.rs`.

**22c done (C, 2026-10-26):** migration `0004_pgp_factor` (`user_factors.public_key`, the
factor's own key, kept apart from the mail key `users.pgp_pubkey`, which only prefills the
form; `pgp_challenges.factor_id`). The reference's challenge semantics are kept: 32-byte
nonce, only `sha256` stored, `PGP_CHALLENGE_TTL_M` (default 10), single use, spent by a
conditional `UPDATE`. A challenge is bound to its purpose: sign-in challenges have
`factor_id IS NULL` and are encrypted to every usable PGP factor key the member has, while an
enrolment challenge only confirms its own pending key and can't sign anyone in. Pasted private
keys are refused, never stored and never echoed back. Keys with no usable encryption key, or
over 64 KiB, are refused. Issuing a challenge spends an auth rate-limit token, since it costs an
encryption. Wrong answers at sign-in count toward the 5-attempt limit; a wrong answer at
enrolment gets a fresh challenge. 8 tests in `crates/web/tests/pgp_factor.rs`, with keys made
in-test and challenges decrypted with `n3xu5_pgp::decrypt_text`. Mutation-tested: removing the
purpose binding, single use, the expiry check, or the no-echo rule each fails its own test.
The shared test client moved to `crates/web/tests/common/`. **RS-50 import:** a reference
user with `pgp_pubkey` (who signs in with the PGP stage today) should get a confirmed
`pgp_challenge` factor with that key, or they would lose their second factor in the move.
`n3x smoke --server n3xu5d`: IdP scenarios pass. The 12 failures are reference routes not
ported yet (`/sso` hub, `/mail`, `/board` logins, the full CSP and OIDC discovery). Those
scenarios still run against both servers.

**RS-35 core done (C, 2026-10-26):** `crates/web/src/oidc.rs` serves discovery, JWKS,
`/oidc/authorize`, `/oidc/token` and `/oidc/userinfo` on the IdP tenant only, at the reference's
paths, using the `n3xu5-api` wire types. `crates/web/src/oidc_keys.rs` handles the ES256 key.
- **The reference's rules are kept:**
  - exact `redirect_uri` match;
  - no redirect until the client and its `redirect_uri` are trusted;
  - S256 only, and `pkce_optional` kept for compatibility;
  - 60 s codes, claimed by `UPDATE … RETURNING` before any other check, so they're single-use
    even when redemption fails;
  - SHA-256 client secrets compared in constant time;
  - `require_scope` via the reference's `scopeOK`;
  - 1 h access tokens, 10 min ID tokens, no refresh tokens;
  - 503 when there's no key.
- **What changed (00-RESTACK § Identity):**
  - The issuer is `https://<idp tenant>`, set by config.
  - There's no login form inside authorize. Sign-in happens on the IdP's own pages and comes back
    through `idp_sessions.return_to`, which only ever accepts `/oidc/authorize?…`. That holds
    through the password, the second factor and crew enrolment. The login page names the
    client that's asking.
  - Clients that aren't first-party get a consent page. It can only be accepted by a same-origin
    POST.
  - **Public clients** (RFC 8252): no secret, PKCE always (even if marked `pkce_optional`), and a
    registered `http://127.0.0.1/…` or `[::1]` redirect matches on any port. This closes the
    native-app gap `docs/SSO.md` recorded.
  - ID tokens carry `amr` (RFC 8176).
  - The `email` fallback domain is the IdP tenant's `email_domain`; when it's unset, no derived
    address is claimed.
  - The signing key is `oidc_signing_key_file`, a private JWK in the reference's
    `oidc-keygen.mjs` format (generated offline by Nova), plus `oidc_signing_key_prev_file` for
    rotation. A bad file stops startup.
- **Migration `0005_oidc_idp`:** `idp_sessions.return_to`, `sso_clients.first_party`/`public`,
  `oidc_codes.factors_used`. `seed.json` gains `oidc_clients` (the reference's loader ignores it).
- **Tests:**
  - 11 in `crates/web/tests/oidc.rs`: a full flow verified against the JWKS, the second factor
    and crew enrolment mid-flow, consent, untrusted vs trusted errors, burned codes, public
    clients, `require_scope`, `pkce_optional`, and production with and without a key file.
  - 6 unit tests, including the RFC 7636 S256 vector.
  - 8 guards mutation-tested, each caught by its own test. One mutation first survived (public
    client + `pkce_optional`), and a test now covers it.
  - New scenario `idp/03-oidc-code-flow` (14 steps, n3xu5d-only).
- **Apex discovery:** the "OIDC discovery answers 503" step moved to
  `platform/04-oidc-at-the-apex` (reference only), because on n3xu5d discovery lives at the IdP
  for good. Reference smoke: 29/29. n3xu5d smoke: 49 pass; the 11 failures left are unported
  routes.
- **Runner fix:** `n3x smoke` now lists a missed capture alongside the step's other failures
  instead of aborting the step. It had hidden a wrong PKCE vector in the new scenario.
- **Left for later RS-35 slices:**
  - back-channel logout (needs a `sid`);
  - the popup callback page;
  - `n3x oidc client register` (OpenCode-sized: insert into `sso_clients`, print the secret
    once);
  - the device grant (RFC 8628);
  - `prompt` / `max_age`.

**22g done (C, 2026-10-26):** `crates/web/src/rp.rs`. On a site whose tenant config names an `idp`
and an `sso_client`, each of the reference's eight app logins (`/mail` `/board` `/cal` `/chat`
`/files` `/project` `/account` `/admin` + `/login`) redirects into the IdP's
`/oidc/authorize`.
- **No passwords:** an app login never reads a password, including from an old form that POSTs
  one.
- **One callback per origin** (`/auth/callback`). It completes only in the browser that
  started the sign-in: the raw `state` sits in a host-only `n3xu5_rp` cookie and must match,
  which blocks login CSRF. It also checks `iss` (RFC 9207), redeems the code **in-process** with
  the PKCE verifier, and verifies the ID token as an outside RP would (signature against the
  JWKS, `iss`, `aud`, `nonce`, `exp`). Then it starts the reference's own `n3xu5_session`
  (host-only, `SameSite=Strict`) and continues to the app the sign-in started from.
- **Client and storage:** the site is a **public, first-party** client, so there's no secret
  on disk. Pending sign-ins live in `rp_logins` (migration 0006, 10 minutes, single use).
- **Logout:** `/<app>/logout` ends this origin's session only, as in the reference; signing out
  everywhere is RS-35's back-channel logout.
- **Startup check:** `idp` must name a `kind = "idp"` tenant in the same config, and `idp` and
  `sso_client` are set together or not at all.
- **Refactor:** the token endpoint's core is now `oidc::redeem` (shared). `OidcKeys::verify`
  was added and tested against tampering, a foreign key and `alg: none`.
- **Bug fixed in RS-35 core:** the IdP's pages send CSP `form-action 'self'`, and browsers apply
  it to every redirect after a form POST. So "POST /login → 303 /oidc/authorize → 303 to the
  RP" (and the same after `/verify` and the consent POST) would be blocked in a real browser.
  The integration tests can't see this because no browser runs them; the reference has the same
  chain. Where a POST's next stop leads off-origin, the response is now a **continue page**
  (meta refresh plus a link, no JS). The same page is the RP's landing step, because a
  `SameSite=Strict` cookie set inside a cross-site redirect chain isn't sent on the next hop.
- **Tests:**
  - 6 in `crates/web/tests/rp.rs` (the shared client can now switch `Host`).
  - 4 RP guards mutation-tested (browser binding, `iss`, `nonce`, pending expiry), each caught
    by its own test. A deleted single-use check on `rp_logins` would be masked by the code's own
    single use.
- **Scenarios:**
  - `auth/01-login` (in-app password) is now reference-only.
  - New `auth/02-login-via-idp` (n3xu5d-only, 7 steps), and `idp/03` updated for the continue
    page.
  - n3xu5d smoke: 56 pass; the 8 failures left are unported routes (`/board`, the `/mail`
    page's headers, the `/sso` hub). Reference: 29/29.
- **Left:**
  - **The `/sso` hub, when ported, diverges:** its signed-out view has no password form, only
    a sign-in link, so `sso/01-hub` step 1 becomes n3xu5d-specific.
  - **The JSON `/auth/login` + `/auth/verify` aren't ported.** Nothing outside the reference's
    auth worker calls them. An API or native client signs in as a public OIDC client instead.
  - **Persona sites** can opt in with the same two config keys once they have apps.

**22f done (C, 2026-10-26):** D-22 wired in. `n3xu5-core::security` gains name/CSV
conversions; the rules themselves were already there.
- **Floor (config):** `[security.members]` and `[security.crew]` (crew and admins), with
  defaults of D-19 and 24 h sessions. A bad floor stops startup. Login and "can't remove your
  only factor" now read the floor instead of a hard-coded crew rule.
- **Policies:** the `security_policies` table, keyed by grant scope (migration 0007, which also
  adds `idp_sessions.required_methods` and `step_up_for`).
  - Edited at the IdP (`/security`, `/security/policy?scope=…`, no JS) by the scope's
    `manage` grant holders, and by admins for any scope the instance knows.
  - Saved only if `Requirements::loosens(members floor)` is empty; otherwise the reasons are
    shown and nothing is saved.
  - Suggestions are drawn from facts: members, managers, bound OIDC clients. "Public mail
    alias" and "encrypted space" are `false` until mail and files are ported.
  - A stored row that no longer parses is an error, never "no policy" (fail closed).
- **Enforcement at `/oidc/authorize`:** for the client's `require_scope`, the member's floor
  and the project's policy combine, and `security::check` decides.
  - **Re-auth:** the IdP session ends and the member signs in again with a `return_to`.
  - **Step-up:** the session goes back to `second_factor` with only qualifying methods offered.
  - **Enrol:** the session goes to `enroll` with only qualifying factor kinds offered.
  - **Passkey-only:** a 403 explaining that passkeys aren't available yet (22d).
  - The verify handlers refuse a method the step-up doesn't accept, so a recovery code isn't
    spent for nothing. Authorize re-checks either way.
  - **"Not now"** (`/step-up/cancel`) undoes a step-up only: the login-time second factor
    (no `required_methods`) can't be skipped that way.
- **Tests:** 8 in `crates/web/tests/security.rs`, plus a core test for the names. 6 guards
  mutation-tested, each caught: cancel skipping the login factor, enforcement off, a looser
  policy saved, a non-manager saving, recovery offered during a step-up, and the save
  handler's scope check.
- **Not yet:**
  - **App resources:** project policy on app resources (e.g. `/project/<id>` on `n3xu5.art`).
    When `/project` is ported, it should sign in for the project's client or scope and check
    `amr`/`auth_time`.
  - **Login nudge:** the "a membership will require more" nudge at login.
  - **API:** a JSON API for policies, for native clients.

**22d done (C, 2026-10-26):** passkeys as a second factor at the IdP, via **webauthn-rs 0.5.5**
(default features off).
- **Dependency cost:** it links **OpenSSL**, so `n3xu5d` now needs the system
  `libssl.so.3` / `libcrypto.so.3` (Debian's `libssl3`). It's the first C library in the
  stack. The pure-Rust `webauthn_rp` was considered: about 41k downloads against about 8.3M
  for Kanidm's webauthn-rs. Maturity won for the most security-critical code; revisit if the
  OpenSSL link becomes a problem.
- **Relying party:** the IdP tenant (rp id = its domain, origin `https://` it). User
  verification is required.
- **User handle:** a random UUID per member (`users.webauthn_id`, migration 0008), never their
  id or handle.
- **Storage:** the `Passkey` JSON (public key, credential id, counter) sits in
  `user_factors.public_key`; the counter is saved after every sign-in.
- **Ceremony state** lives in server memory per IdP session, one per kind, single use, 5
  minutes, so the state-serialisation feature stays off.
- **The pages are ordinary forms:** `/factors/passkey/new` and `/verify/passkey` carry their
  options in a hidden field. `/idp/passkey.mjs` (compiled into the binary, not `static/`, which
  mirrors the reference) runs the ceremony and submits the form. Without JS the page says so,
  and the other methods remain.
- **Wrong assertions** count toward the 5-try limit.
- **22f's passkey-only case** now leads to enrolling a passkey, not a dead end.
- **Tests:**
  - 5 in `crates/web/tests/passkeys.rs`, against a **software authenticator written in the
    test from the WebAuthn spec** (CBOR, COSE key, authenticator data, P-256 signatures),
    independent of webauthn-rs: add then sign in, a look-alike origin, replay, counter rollback,
    a foreign key presenting the member's credential id (with a positive control), and a
    phishing-resistant project policy met by a passkey.
  - A unit test for ceremony expiry and single use.
  - Mutation-tested: counter not saved, and no ceremony expiry, each caught.
  - `typos.toml` learned "cose".
- **Not verified:** `passkey.mjs` in a real browser. WebAuthn needs the real
  `https://sso.n3xu5.art` origin and an authenticator, so it was only syntax-checked
  (`node --check`). Check it on first deploy with a phone and a security key.
- **Not yet:** passkeys as the *first* factor (usernameless sign-in).

**22e done (C, 2026-10-28), and with it every RS-22 slice:** email sign-in codes.
- **Outbound mail** (`crates/web/src/mailer.rs`): the reference's Resend and Brevo requests
  (same JSON shapes), set in `[mail]` with the API key read from `api_key_file`. It uses
  reqwest with `native-tls`, i.e. the OpenSSL already linked for webauthn-rs, so there's one C
  TLS/crypto library, not two.
  - **Test mode never sends:** mail goes to an in-memory outbox.
  - **No `[mail]`:** email codes aren't offered.
  - **Relay errors** never echo the key.
- **The factor** (`crates/web/src/email_code.rs`, migration 0009 `email_codes`):
  - **The address:** an outside address, opt-in, one per member. It's **sealed at rest**
    (AAD `email:<user>:<factor>`), shown masked, and deleted with the factor. The instance's own
    mail domain and its subdomains are refused, since those mailboxes sit behind this login. The
    form tells the member plainly that this is the only personal data kept, that the relay sees
    it, and that it's the weakest method.
  - **Codes:** 6 digits (rejection-sampled), stored as `sha256("<factor>:<code>")`, 10 minutes,
    single use, 5 tries each. One outstanding per factor, a 60 s resend cooldown, and each send
    spends an auth rate-limit token, so nobody's inbox can be flooded. At sign-in, wrong codes
    also count toward the session's 5-try limit.
  - **No crossing:** an enrolment code (pending factor) can't sign in.
  - **`amr`** is `mfa` only, not `otp`, so a relying party can't mistake it for an
    authenticator app.
- **Tests:**
  - 5 in `crates/web/tests/email_codes.rs`, including the relay requests checked against a
    local stand-in for Resend and Brevo, plus unit tests for addresses and codes.
  - Mutation-tested: unlimited tries, no expiry, no cooldown, the own domain allowed, and a
    pending factor signing in, each caught.
- **For Nova at cutover:** a Resend key in a file for `[mail] api_key_file` (the JS worker's
  `RESEND_API_KEY` is still missing per `SECRETS-MAP.md`; the n3xu5d key file needs adding
  there).
- **Not verified:** a real send through Resend or Brevo. Nothing deploys before New Year, and
  there's no key.

### RS-36 — Test tenants + `draft-feedback` module · C design → O build · M · needs RS-20, RS-13
The proof that modules are reusable:
- **`n0v4-n3xu5.art`** as a tenant: the operator homepage, same pages as the reference.
- **`draft-feedback`** as a module crate (`crates/modules/draft-feedback`): a port of
  `WebDev/p0rkch0p/worker/index.js` (185 lines; snapshot POST, uploads to a store namespace,
  notify the owner). It's served to any tenant that enables it in config. `public/shared/draft.js` +
  `draft.css` ship unchanged as its static assets. **C copies p0rkch0p into `reference/` at a pinned
  commit first**; it's a separate local-only repo (no remote) with uncommitted state, so don't
  read it live.
- **`p0rkch0p.` and `brilliant-travelers.n0v4-n3xu5.art`** as tenants with `draft-feedback`
  enabled: their static sites from `public/doug/` and `public/bt/`.
- **SAVUG: nothing yet** (D-9). When it comes back, it's built from modules and is the second
  proof.
**Done when:** scenarios for all three hosts pass against `n3xu5d`, with the p0rkch0p worker as
the reference for the feedback POST. Enabling `draft-feedback` on a fourth, dummy tenant takes
config only, no code.

## Parity round (PARITY.md, 2026-10-30)

Features newcomers from Proton and Signal expect (`docs/design/PARITY.md`). These are
**deliberate divergences** from the reference: new routes and behaviour, with the reference's
existing responses left byte-identical. So `cargo nextest run -p n3xu5-web --test parity` must
still pass unchanged after each one. The schema each one needs is already in place (C,
migrations 0013 and 0014).

### RS-81 — a Settings page · O · S · brief (C, 2026-10-30) · ✅ done 10-30 by O

**Verified by C** (the first trial of the unattended setup: about 15 minutes, no stalls): `just
check` 220/220, parity, guard. One change on review: the brief wrongly asked for a 403 on a
*missing* Origin; it now uses `origin_ok` like every other form (a missing Origin passes, a
foreign one is 403; the app cookie is `SameSite=Strict`). **Not yet linked** from the nav, hub or
account page, since those are parity-checked byte for byte: C adds the link with a scenario
normalize.

One place that lists every setting a member has, with the display settings form on it.

**Route:** `GET|POST /settings` (and `/settings/`) on co-op tenants, in a new file
`crates/web/src/apps/settings.rs`. Signed out → `super::sign_in(&app.site, "/settings")`. Look
at `crates/web/src/apps/chat.rs` (a small page) and the `js_enabled` toggle in
`crates/web/src/apps/account.rs` (a setting saved by POST) for the patterns: `App`, `esc`,
`doc`, `redirect`, `origin_ok`.

**The page** (`super::doc("settings", …)`), sections in this order, each an `<h2>` and a short
hint line:
1. **Account:** a link to `/account` ("password, PGP key, data key, JavaScript").
2. **Sign-in and security:** links to `https://<idp>/security` (second factors),
   `https://<idp>/recovery` (how you can recover your account) and `https://<idp>/password`.
   `<idp>` is `app.site.idp_domain()`.
3. **Display:** a form, `method="post" action="/settings"`, two `<select>`s:
   - `week_start`: `0` "Sunday", `1` "Monday";
   - `clock_24h`: `1` "24-hour (14:30)", `0` "12-hour (2:30 pm)";
   the member's current values selected, and a submit button "save".
4. **Chat:** a link to `/chat`.

**POST /settings:** form-encoded. Refuse with 403 unless `origin_ok(&headers)`. Accept only
`week_start` in {0, 1} and `clock_24h` in {0, 1}; anything else is a 400 with a plain message.
Write both with one `UPDATE users SET week_start = ?, clock_24h = ? WHERE id = ?`, then
`redirect("/settings?saved=1")`. With `?saved=1` the page shows `<p class="ok">saved.</p>` at
the top.

**Files:** `settings.rs` new; in `apps/mod.rs` only the `pub mod settings;` line and one
`.merge(settings::routes())`. **Don't change the nav, the hub or the account page** (that would
change pages parity checks byte for byte; C adds the links afterwards). No new crates, no
`unwrap()` on request data.

**Tests:** `crates/web/tests/settings.rs`, modelled on `crates/web/tests/office.rs` (its
`Client`, `on(...)`): signed out redirects to sign-in; the page lists the four sections and
the IdP links; a POST with a good origin saves and the page then shows the new selections; a
POST with `week_start=7` is 400; a POST without the origin header is 403.

**Done when:**
```
cargo nextest run -p n3xu5-web --test settings
cargo nextest run -p n3xu5-web --test parity
just check
```

### RS-82 — files trash · O · M · brief (C, 2026-10-30) · ✅ done 10-30 by O

**Verified by C** (run through `scripts/oc-task.sh`, no stalls): `just check` 224/224, parity,
guard. Added on review: the trash section says how much it holds and that it counts toward the
quota (the page's "used" figure is live files only), and a test for the no-JS restore and
empty forms. **Left:** the delete form's own response doesn't list the trash (it stays the
reference's page byte for byte; the trash shows on the next `/files`), and the JS view
(`static/js/files.mjs`) doesn't show the trash yet (C).

Deleting a file moves it to the trash; members can restore it or empty the trash. Trashed
files still count toward the quota and are purged after 30 days. Schema: `user_files.deleted_at`
(migration 0013, NULL = not trashed).

**In `crates/web/src/apps/files.rs`:**
1. **Every existing query that lists or counts live files** (`rows`, the page's list, the
   download lookup, the `?replace=` lookup) adds `AND deleted_at IS NULL`. `used` (the quota)
   does **not**: trash counts.
2. **`delete_row`** becomes a soft delete: `UPDATE user_files SET deleted_at = unixepoch()
   WHERE id = ? AND user_id = ? AND deleted_at IS NULL`. Not found (no row changed) → the same
   `Some("not found")`. It no longer deletes the stored object. The responses of
   `POST /api/files/del` and of the page's delete form **stay exactly as they are**.
3. **New `fn purge_expired(state, db, user_id)`:** selects this member's rows with
   `deleted_at < unixepoch() - 30*86400`, deletes each row and then its object (the old
   `delete_row` code, including ignoring a missing object). Call it at the start of `api_list`
   and of the files page handler. That's the whole sweep: no background job.
4. **New routes** (JSON, same session and `json_only`/origin rules as `api/files/del`):
   - `GET /api/files/trash` → `{"files":[{"id":…,"name_ct":…,"size":…,"uploaded_at":…,"deleted_at":…}]}`,
     newest `deleted_at` first, at most 500.
   - `POST /api/files/restore` `{"id":N}` → sets `deleted_at = NULL` → `{"ok":true}`, or 404
     `not found` if it isn't this member's trashed file.
   - `POST /api/files/purge` `{"id":N}` purges one trashed file now; `{"all":true}` purges all of
     this member's trash. → `{"ok":true,"purged":<count>}`.
5. **The files page, JS off:** below the list, when the member has trashed files, a section
   `<h2>trash</h2>` listing them (size and deleted date, formatted like the list's dates; names
   stay encrypted with JS off, exactly like the main list shows them) with a "restore" and a
   "delete forever" form per row and one "empty trash" form, posting to new form routes
   `POST /files/trash/restore`, `/files/trash/purge` (fields `id` or `all=1`), which redirect
   back to `/files`. Origin-checked like the existing delete form.

**Don't touch** `static/js/files.mjs` (the browser module; showing the trash in the JS view is
C's follow-up) or anything under `scenarios/`.

**Tests:** extend `crates/web/tests/files.rs`: delete then list hides the file but `used` is
unchanged; trash lists it; restore brings it back; purge removes the row **and** the stored
object (check the store like `tests/office.rs` does); a row with `deleted_at` 31 days ago is
purged by the next list, one 29 days ago isn't; another member can't restore or purge your file
(404); `?replace=` on a trashed file is 404.

**Done when:**
```
cargo nextest run -p n3xu5-web --test files
cargo nextest run -p n3xu5-web --test parity
just check
```

### RS-83 — calendar display settings · O · S · brief (C, 2026-10-30) · needs RS-81 · ✅ done 10-30 by O

**Verified by C:** `just check` 229/229, parity, guard; no review changes. **Left:** mail dates
don't follow the clock setting yet (outside this brief).

Use the member's `week_start` and `clock_24h` (migration 0014, set on `/settings` by RS-81) in
the calendar. Defaults (Sunday, 24-hour) must keep every page byte-identical, which is how
parity stays green.

1. **Load them** with the session: add `week_start: i64` and `clock_24h: bool` to `Session` in
   `crates/web/src/session.rs`, read in the same `SELECT` as `js_enabled` (defaults 0 and true
   if NULL).
2. **Month grid** (`month()` in `crates/web/src/apps/calendar.rs`): with `week_start = 1`, the
   header starts `Mon` and ends `Sun`, and `grid_start` moves to the Monday on or before the
   1st: `first - ((weekday + 6) % 7) * 86_400`. With 0, the code path is unchanged.
3. **Times shown in HTML** (`fmt_when` and anywhere else a page prints an hour): with
   `clock_24h = false`, `h:mm am`/`h:mm pm` (12 am for 00:xx, 12 pm for 12:xx, no leading zero
   on the hour). Pass the setting in; don't read it from a global. **ICS output and the JSON
   API keep the 24-hour form always** (they're machine formats).
4. Signed-out pages (public feeds, shared links) use the defaults.

**Tests:** in `crates/web/src/apps/calendar.rs`'s test module or a new
`crates/web/tests/calendar_prefs.rs`: the 12-hour formatter on 00:05, 09:30, 12:00, 23:59; a
member with `week_start = 1` sees `Mon` first and a grid starting on a Monday for a month whose
1st is a Sunday (e.g. 2026-11-01) and one whose 1st is a Monday; ICS is unchanged by
`clock_24h = 0`.

**Done when:**
```
cargo nextest run -p n3xu5-web calendar
cargo nextest run -p n3xu5-web --test parity
just check
```

## Human test round 1 — backlog (testrun-1106, 2026-11-06)

Fixed the same day: 1-1 (join buttons on home and sign-in; tagline now "a co-op"), 1-4 (home
linked the old VPS's 5dw URL, now `5dw.9-247-136-78.sslip.io`), 2-1 (join page brand line), 5-7
rename ("Shared files"), 5-5 (dialogs centred), 3-1 (hub also at `/hub`, tile relabelled; `/sso` kept) and 3-4 chat link (members now get it). Open, needing a decision or real work:

- **3-2 / 3-3** Settings and calendars: RS-91.
- **3-4** Chat. Checked 11-06: IRC is TLS-only (ngircd on 6697, no plain port) and keeps no history, so
  there's nothing on the server to expire after 24 h; clients' own logs are out of reach. Message-level
  encryption on IRC isn't a thing the server can give. Matrix: e2e by default is already on
  (`encryption_enabled_by_default_for_room_type = "all"`). **Tuwunel has no message retention**, so the
  one-month default isn't available as a setting; Nova to decide (see the 11-06 report).
- **4-4** Done: the step now says a different browser app.
- **5-8..10** WordCraft isn't broken: a 22 MB download (57 MB wasm, gzipped), 23 s on the laptop's line,
  more on a phone. Upstream size. Needs a phone retest on good signal, ideally with a progress note.
- **5-11** PhotoCraft 0.20.2's release zip has its snippets at the top level but its loader in `app/`, so
  it hangs on "Loading". Fixed in `fetch-office.sh`, and copied by hand on n3xu5-box 11-06 (`redeploy.sh`
  only sends new versions). It now reaches its start screen on `office.n3xu5.art`.
- **5a-3** Done: pieces slide, the reply comes after a pause, hover no longer repaints the board (that
  was also what hid the move squares). CSS only, so it still needs no JavaScript.
- **7-1** Done: the password opens the keys on a new device, a recovery phrase is opt-in for keys the
  server can't reach (Nova, 11-06; KEYS.md, "One password"). Checked in a browser: setup, a wrong
  password refused, a wiped device reopened by the password, the opt-out, then the phrase alone.

### RS-111 — uploads are refused before they're read, one at a time per owner (D-47) · O · M · brief (C, 2026-11-12)
D-47 in `tasks/00-RESTACK.md`; `docs/audit-2026-11-11.md` §3 items 4–5. Change `crates/web/src` only.
Read the upload handlers first: `apps/files.rs` (the one that calls `axum::body::to_bytes(req.into_body(), MAX_UPLOAD)`)
and `apps/groups.rs` (the two `to_bytes(Body::from(raw), MAX_UPLOAD)` sites), with `used`/`quota` in
`files.rs` and `used_by_owner`/`quota_of` in `groups.rs`.

1. **Refuse on the declared size first.** Before reading any body: no `Content-Length`, or one over
   `MAX_UPLOAD`, gets the same answer the handler gives today for a too-big body. Then run the quota
   check (today's arithmetic, with the declared length in place of `body.len()`) and
   `crate::disk::refuse(&state, declared)`, and refuse exactly as they refuse today. Keep the checks
   after reading too (the body may be shorter than declared; the real length is what's stored).
   For the group paths the body arrives inside another request: apply the declared-size check
   wherever that outer body is read, and the quota check before buffering the inner part if the
   code allows; if it doesn't, say so in your final message rather than restructuring.
2. **One upload at a time per quota owner.** Add to the shared state (find where `AppState`'s
   `Inner` holds other runtime maps, e.g. `alerts_sent`) a `std::sync::Mutex<std::collections::HashSet<i64>>`
   of owners with an upload in flight, and a small RAII guard type in `apps/files.rs`
   (`pub(super) struct UploadSlot`) whose constructor inserts the owner id or returns `None` if it's
   already there, and whose `Drop` removes it. Take it **before** reading the body, keyed on the user
   whose quota pays (the member for their own files, the group's owner for group files). Busy:
   `429` with the text `one upload at a time, please`.
3. **At most four bodies in memory.** A `tokio::sync::Semaphore` with 4 permits in the same state;
   acquire a permit (waiting is fine) after the slot and before reading the body; hold it until the
   object is stored.
4. **At most 10,000 live files per member** (`const MAX_FILES: i64 = 10_000;` in `files.rs`): a new
   file (not a replacement) when the member already has that many rows with `deleted_at IS NULL` is
   refused with `413` and `file limit reached (10,000)`. Group files count against the group, not the
   member: apply the same cap per group in `groups.rs`.

**Tests** (`crates/web/tests/files.rs` and `group_drive.rs`, beside the existing quota tests): a
declared `Content-Length` over the remaining quota is refused before any body is sent (send the header
with a short body: the refusal is the quota one); an upload while another by the same member holds its
slot gets 429 (hold a slot with the guard type directly if the test can reach it, else via two
concurrent requests); the 10,001st file is refused and a replacement at 10,000 is not (insert rows
directly to reach the limit; don't upload 10,000 objects).
**Don't:** change response bodies or statuses other than the new refusals, `headers.rs`, `rp.rs`,
`idp.rs`, or `tasks/`; add crates; touch downloads (that's RS-112).
**Done when:** `just check` passes.

### RS-112 — downloads stream from the store (D-47) · O · M · brief (C, 2026-11-12)
D-47; `docs/audit-2026-11-11.md` §7 item 4. Change `crates/store` and `crates/web/src` only. Copy the
streaming pattern already in `crates/web/src/apps/export.rs` (`Body::from_stream`).

1. **`crates/store`:** add `pub async fn get_stream(&self, ns: Namespace, key: &Key) -> Result<Option<(u64, BoxStream)>, StoreError>`
   returning the object's size and a stream of `Bytes` chunks, from `object_store`'s
   `get(..).await?.into_stream()`, with `None` for a missing object exactly as `get` treats one. Use
   `futures-util` (already a workspace dependency) for the boxed stream type. Unit-test it against
   `Store::memory()`: the chunks concatenate to what `put` stored; a missing key is `None`.
2. **Use it** where a whole object is read only to be sent back unchanged: the member file download in
   `apps/files.rs` (the handler that calls `.get(Namespace::Files, ..)` and returns `Body::from(obj)`),
   the mail object download in `apps/mail.rs` (find `.get(Namespace::Mail`), and the no-`Range`
   branch of `portal.rs`'s media handler. Set `Content-Length` from the size, and keep every other
   header and status exactly as today. Leave any path that inspects or transforms the bytes alone, and
   list those in your final message.

**Tests:** the existing download tests must pass unchanged; add one in `crates/web/tests/files.rs`
that a file larger than one chunk (2 MiB of known bytes) downloads byte-identical with the right
`Content-Length`.
**Don't:** change `get` or `get_range`, uploads, `headers.rs`, or `tasks/`; add crates.
**Done when:** `just check` passes.

### RS-113 — Collection Deck at `/games/collection`, against the computer · S · M · brief (C, 2026-11-12)
`docs/design/COLLECTION-DECK.md` is the spec: §2 rules, §3 the page, §5 bounds, §6 the exact credit
line. Change `crates/board` and `crates/web/src/apps` only (plus `docs/ROUTES-RS.md` via
`node scripts/routes-rust.mjs`). Read first: `crates/board/src/lib.rs` (style, no dependencies),
`crates/web/src/apps/games.rs` (the checkers pattern: `list`, `query`, `super::doc`, `esc`).

1. **`crates/board/src/deck.rs`**, `pub mod deck;` in `lib.rs`. No dependencies, no I/O.
   - `Rng` (SplitMix64) with `new(seed: u64)`, `next_u64`, `below(n)`; shuffle by Fisher–Yates.
   - Card data as `const` tables: 12 problems, 36 methods (five disciplines, seven or eight each,
     strengths 1–3, every aspect reachable by every discipline at least once), 9 obstacles (three
     each). Write the names and one-line descriptions yourself, plain and factual, in the spirit of
     §1; **copy nothing from the priors**. Aspects: Political, Military, Economic, Technical.
   - `Game::new(seed)`, `Game::legal(&self) -> Vec<Action>`, `Game::apply(&mut self, Action) ->
     Result<(), Illegal>`, `Game::computer_move(&self) -> Action` (§2's five steps, deterministic),
     `Game::outcome()`. The human's turn is followed at once by the computer's inside one
     `play(human: Action)` step, until the game ends.
   - `encode(seed, &[Action]) -> String` and `decode(&str) -> Result<(u64, Vec<Action>), Illegal>`:
     seed as 16 lowercase hex, `.`, then two characters per action from `[0-9a-z]`. `replay(s)`
     decodes and applies every action, refusing the first illegal one.
2. **Tests** in `deck.rs`: card counts and that every problem is solvable from the method deck;
   the same seed deals the same game; encode/decode round-trips; an illegal action (commit with no
   shared aspect, Denial where nothing is committed, refresh on an empty pile) is refused; 200
   seeded games of computer-against-computer (use `computer_move` for both sides) all end, with
   scores that sum to the points of the solved problems; a solve discards both sides' cards there.
3. **`crates/web/src/apps/collection.rs`** (route registered next to checkers in `games.rs`'s
   `routes()`, or merged in `apps/mod.rs` the same way games is): `GET /games/collection`. No `g`:
   seed from `getrandom::getrandom` (already a dependency of `crates/web`; check with
   `grep getrandom crates/web/Cargo.toml`, and if it isn't, stop and say so), redirect to the
   `?g=` link. With `g`: refuse over 600 bytes (400), replay, render. Every legal action is an `<a>`
   to the next link, grouped by card in a `<ul>`, with text like §3's example; problems as a list
   with target, aspects needed and covered, both efforts; the computer's last action in words in a
   `<p role="status">`; a "new game" link; §6's credit line in a `<footer>` paragraph. Every card
   name through `esc`. Illegal or unreadable `g`: 400 page with a link to a new game. Add the game
   to `/games`'s list, with the credit's first sentence.
4. **Web tests** in `crates/web/tests/games_collection.rs`, following `crates/web/tests/common`:
   a new game redirects to a `?g=` link; following the first legal link 20 times keeps returning 200;
   a made-up move is 400; a 601-byte `g` is 400; `/games` lists it; the credit line is on the page.

**Stop and report** if: the rules in §2 leave a case open (say which, pick nothing); a solve
rule makes some problem unwinnable; `just check` needs a new crate.
**Don't:** add crates; seal or sign the link (§3 says why); touch sign-in files, `tasks/`, CSS
other than adding classes to the existing games stylesheet if one exists (list any you add).
**Done when:** `scripts/gate.sh` prints `GATE PASS`, and `grep -c "Clopper" crates/web/src/apps/collection.rs` is at least 1.

### RS-117 — the arena: many games at once, results as Elo · O · M · brief (C, 2026-11-18)
`docs/design/ARENA.md` is the spec (§2 trait and players, §3 running, §4 report, §5 command);
`docs/design/GAME-RATINGS.md` §3 is the Elo maths. **After RS-116** (it needs `place.rs`). Change
`crates/board` only: `src/arena.rs`, `src/elo.rs`, `examples/arena.rs`, `pub mod` lines and the
`Contest` impls. Read first: `crates/board/src/lib.rs`, `place.rs`, `deck.rs` (`Rng`, `apply`,
`legal`, `outcome`).

1. **`elo.rs`**: `expected(ra, rb) -> f64`, `update(r, k, score, expected) -> i32` (rounded,
   floor 100), `k_for(games_played) -> f64` (40 under 30 games, then 20), and `Ladder`: ratings by
   player name, games played, anchors that never move, `record(key, a, b, score_a)` where `key` is a base rating key like
   `"four/line"` (`GAME-RATINGS.md` §1), and `objective(player, type)` and `general(player)` as
   §4's capped, games-weighted averages of established base ratings (`None` until two games). Unit tests: two
   1200s, a win moves them to 1220/1180 (K 40); the floor holds; an anchor never moves; the 30th
   game switches K; `objective` and `general` match a hand-worked example with the 30-game cap.
2. **`arena.rs`**: the `Contest` trait and impls for checkers `Game`, `place::PlaceGame`,
   `deck::Game` (via `apply`; map its result to the crate's `Outcome`). Players `first`, `random`,
   `engine(depth, budget)` (deck: `computer_move`, ignoring depth). `Arena` as §3, `Report` as §4
   with `Display` and `to_json()`. Move `Rng` to the crate root as §3 says.
3. **`examples/arena.rs`**: the command in §5, arguments parsed by hand. Unknown game or player:
   print usage, exit 2.
4. **Tests** in `arena.rs`: the same seed gives the same `Report` with 1 thread and with 4; 200
   tic-tac-toe games `engine` against `engine` at full depth are all draws; `engine(4)` beats
   `random` in at least 90 of 100 four-in-a-row games; `max_moves` 5 caps every checkers game.

**Stop and report** if §6 applies, or `just check` needs a crate. **Don't:** add crates; change
any game's rules or the web pages; touch `tasks/`.
**Done when:** `scripts/gate.sh` prints `GATE PASS`, and
`cargo run --release -p n3xu5-board --example arena -- ttt 1000` prints a table whose games add up to 1000 per pair.

### RS-116 — four-in-a-row and reversi at `/games/four` and `/games/reversi` · O · M · brief (C, 2026-11-18)
`docs/design/PLACING-GAMES.md` is the spec: §2 rules, §3 the computer, §4 the link, §5 the page.
Change `crates/board` and `crates/web/src/apps` only, plus `crates/web/tests/games_place.rs` and
`docs/ROUTES-RS.md` via `node scripts/routes-rust.mjs`. Read first: `crates/board/src/lib.rs`
(`Shape`, `Side`, `best_move`/`search`, the style: no dependencies, no I/O), and
`crates/web/src/apps/games.rs` (the checkers page: `query`, `link`, `disc`, `super::doc`, `esc`,
the `two=1` mode).

1. **`crates/board/src/place.rs`**, `pub mod place;` in `lib.rs`. Reuse `Shape` and `Side` from
   the crate root; don't change checkers' `Game`, `Rules` or `Move`.
   - `PlaceRules` exactly as §2, with `four()` and `reversi()`.
   - `enum PlaceMove { At(usize), Pass }`.
   - `PlaceGame::new(rules)`, `turn()`, `at(cell) -> Option<Side>`, `legal() -> Vec<PlaceMove>`
     (cell order; under gravity, one landing cell per column that isn't full), `play(&mut self,
     PlaceMove) -> Result<usize, Illegal>` (returns how many pieces it flipped), `outcome() ->
     Option<Outcome>` (reuse the crate's `Outcome`), `best_move(depth, budget) -> Option<PlaceMove>`
     per §3, `encode_moves(&[PlaceMove]) -> String` and `replay(rules, &str) -> Result<(PlaceGame,
     Vec<PlaceMove>), Illegal>` per §4.
   - Directions per §2, built from `Shape::offset`, so any number of dimensions works.
2. **Tests** in `place.rs`: four-in-a-row's vertical, horizontal and both diagonal wins are seen;
   a full column is not legal; reversi's opening has exactly 4 legal moves and each flips 1; a
   placement that flips nothing is refused; a forced pass is the only legal move and the game
   ends when neither side can move; tic-tac-toe `[3, 3]` line 3 computer against computer at full
   depth is a draw; four-in-a-row on `[4, 4, 4]` sees a line along all three axes at once;
   encode/replay round-trips; 50 computer-against-computer games of each (depth 2, so tests stay
   fast, alternating which side opens with a different first move from `legal()`) all end;
   `best_move` takes an immediate win and blocks an immediate loss in four-in-a-row.
3. **`crates/web/src/apps/place.rs`**: `GET /games/four` and `GET /games/reversi`, routes added in
   `games.rs`'s `routes()`, both added to `/games`'s list (`four-in-a-row`: "drop discs, four in a
   line wins, against the computer or a friend"; `reversi`: "flip the other side's discs, against
   the computer or a friend"). §5 for the page; `m` over 300 bytes or an illegal move: 400 page with
   a link to a new game. After the human's move, unless `two=1` or the game is over, the computer
   moves (§3's constants), and its move is appended to the link. Make `games.rs`'s `disc` and
   `query` `pub(super)` rather than copying them.
4. **Web tests** `crates/web/tests/games_place.rs` (follow `crates/web/tests/games_collection.rs`):
   both pages 200 with no `m`; following the first move link 15 times keeps returning 200 on each
   game; a made-up move is 400; a 301-byte `m` is 400; `two=1` makes no computer move (the link
   after one move has exactly two characters); `/games` lists both.

**Stop and report** if §2 leaves a case open (say which, pick nothing), or if `just check` needs a
new crate. **Don't:** add crates; touch checkers' or Collection Deck's behaviour, sign-in files,
`tasks/`, or CSS beyond adding classes to `crates/web/templates/app/style.css` next to the `ck-`
ones (list any you add).
**Done when:** `scripts/gate.sh` prints `GATE PASS`, and `grep -c "fn best_move" crates/board/src/place.rs` is 1.

### RS-115 — caps on groups and posts per member (D-48) · O · M · brief (C, 2026-11-18)
D-48 in `tasks/00-RESTACK.md` (read it first). Change `crates/web/src/apps/groups.rs`,
`crates/web/src/apps/board.rs` and tests only. Migration `0031_author_indexes.sql` is already written
and committed: don't touch `crates/db`.

1. **One counter**, in `crates/web/src/apps/board.rs`, beside `throttled`:
   `pub(crate) async fn posts_today(db: &SqlitePool, user_id: i64) -> sqlx::Result<i64>`: the
   number of rows by `author_id = user_id` with `created_at > now - 86400` in `group_posts`, plus
   `forum_posts`, plus `forum_threads`, as one query with three scalar subqueries. Add
   `pub(crate) const POSTS_PER_DAY: i64 = 200;` and `const GROUPS_OWNED_MAX: i64 = 50;` in
   `groups.rs`.
2. **Forum threads and replies** (`board.rs`: `forum_view` and `thread_root`, the two places that
   call `throttled` before inserting): right after the `throttled` check, refuse when
   `posts_today(..) >= POSTS_PER_DAY`, with the same `fail(..)` call shape and
   `StatusCode::TOO_MANY_REQUESTS`, text `you've posted 200 times today; the limit resets over the next day`.
   Then, before the insert, `if let Some(full) = crate::disk::refuse(state, text.len() as u64)`:
   return `full` (find how the handler reaches `state`; if it has none, stop and report).
3. **Group posts** (`groups.rs`, `api_post_create`): before the insert, the same daily check,
   answering `AppError::new(StatusCode::TOO_MANY_REQUESTS, "<the same text>").into_response()`;
   then `crate::disk::refuse(&state, body_ct.len() as u64)` as `api_files_upload` does.
4. **Groups** (`groups.rs`, `api_create`, before `db.begin()`): count
   `SELECT COUNT(*) FROM groups WHERE owner_id = ?`; at `>= GROUPS_OWNED_MAX` answer
   `AppError::new(StatusCode::FORBIDDEN, "you own 50 groups, the most one member can; delete one first")`.
   Then `crate::disk::refuse(&state, (name_ct.len() + wrapped.len()) as u64)`.

**Tests** (follow what's in each file): in `crates/web/tests/groups.rs`, a member who owns 50
groups (insert 49 rows directly, create the 50th through the API) is refused the 51st with 403;
a member with 200 group posts in the last day (insert them directly with `created_at = unixepoch()`)
is refused the 201st with 429, and one whose 200 are older than a day isn't. In the forum tests
(`grep -ln "/board/t/" crates/web/tests`), the 201st forum reply in a day is refused and nothing is
stored. A unit test for `posts_today` counting all three tables isn't needed if the integration
tests cover each.

**Stop and report** if a handler can't reach `AppState`, or a count needs a migration. **Don't:** add
crates; change the board's crew posts (`board_post`), sizes, `throttled`, `crates/db` or `tasks/`.
**Done when:** `just check` passes and `grep -n "posts_today" crates/web/src/apps/*.rs` shows the
definition plus three call sites.

### RS-114 — nine small fixes from the 11-12 audit · O · M · brief (C, 2026-11-12)
From a read-only audit of `crates/web/src/apps` (Sonnet, 11-12), each finding re-read by C. Change
`crates/web/src`, `crates/board/src/lib.rs` and tests only. One commit per item is fine; one run.

1. **A manager can't demote a manager.** `apps/project.rs`, `member_add`: the upsert's
   `ON CONFLICT (user_id, scope) DO UPDATE SET level = excluded.level` overwrites a `manage` grant.
   Add `WHERE grants.level != 'manage'` to the `DO UPDATE`, and when the existing grant is `manage`
   return `Err("that member manages this project; only an admin changes that")`. Test in
   `crates/web/tests/project.rs`: a manager adding another manager as `read` leaves them `manage`.
2. **Private child events don't leak through their parent.** `apps/calendar.rs`, `api_event_get`:
   the `SELECT * FROM events WHERE parent_id = ?` returns children whatever their visibility.
   Apply to each child the same visibility test the handler applies to the requested event (read
   how it decides, above, and reuse it; don't write a second rule). Test in
   `crates/web/tests/` (the calendar tests file; `grep -ln "api/cal" crates/web/tests`): a crew-only
   child of a public event isn't in the parent's `children` for a member who isn't crew.
3. **Group file uploads over 2 MiB.** `apps/groups.rs`, the routes for `api_files_upload` and
   `api_file_put` take `raw: Bytes`, which axum caps at 2 MiB, so `MAX_UPLOAD` (100 MiB) is never
   reached. Add `.layer(axum::extract::DefaultBodyLimit::max(MAX_UPLOAD))` to exactly those two
   routes, the way `apps/mail.rs` line ~39 does. Test in `crates/web/tests/group_drive.rs`: a
   3 MiB body is accepted (not 413).
4. **Ticket replies are bounded like tickets.** `apps/support.rs`, the reply handler: apply the same
   `Bucket::Msg` check and the same `js_len(..) > GUEST_MESSAGE_MAX` refusal that `submit` applies,
   with the same messages. Test: an over-long reply is refused and nothing is stored.
5. **A changed handle is retired.** `apps/account.rs`, `change_handle`: in the same transaction as
   the rename, `INSERT OR IGNORE INTO deleted_handles (handle) VALUES (?)` with the old handle (as
   account deletion does, line ~330). Test: after a rename, `/join` with the old handle is refused.
6. **Crew and admin need a key.** `apps/admin_members.rs`, `member_act`, `"role"`: before setting
   `crew` or `admin`, refuse when `pgp_pubkey` is empty, with `op_elevate`'s message in
   `apps/admin.rs` ("user has no pgp key on file — required for crew"). Test it.
7. **`.ics` lines can't be injected.** `apps/calendar.rs`, `ics_esc`: after the `\r\n` and `\n`
   replacements, also replace a lone `\r` with `\\n`. Extend the `ics_escaping` test with
   `"a\rATTENDEE:x"`.
8. **The homepage and a `_home` page can't collide.** `apps/account.rs`, the page save (slug check,
   line ~535): refuse the slug `_home` with the existing slug error message plus "(reserved)".
   `n3xu5_store::keys::page` stores the homepage under `_home`; don't change the store. Test it.
9. **A crafted checkers link can't overflow.** `crates/board/src/lib.rs`: find where the quiet-move
   counter is decoded (`grep -n quiet crates/board/src/lib.rs`); refuse a decoded value above the
   draw limit the rules use (a position that can't arise), and make the increment `saturating_add`.
   Test: a link with `quiet = u32::MAX` is refused by `decode`.

**Stop and report** if an item needs a migration, touches a file in WORKFLOW §3, or the visibility
rule in item 2 isn't one function you can call. **Don't:** add crates; change anything the items
don't name; touch `tasks/`. **Done when:** `just check` passes.

### RS-110 — one Markdown renderer in `crates/core` (D-42) · O · M · brief (C, 2026-11-12)
D-42 in `tasks/00-RESTACK.md`, `docs/design/SLIM.md` §4. Today `crates/web/src/apps/mail_send.rs`
(`render_markdown`, `render_markdown_at`, `inline`, their regexes and `replace_unless_followed`) and
`crates/web/src/user_pages.rs` (`render_markdown`, `inline`, `js_trim`) each port a different
reference renderer. **The mail one wins.** Change `crates/core` and those two files only.

1. **`crates/core/src/markdown.rs`**, `pub mod markdown;` in `crates/core/src/lib.rs`, and
   `regex = { workspace = true }` in `crates/core/Cargo.toml` (it's already in the workspace table and
   builds for `wasm32-unknown-unknown`; `just wasm` must still pass). Move the mail renderer there
   **unchanged in behaviour**, with its own private `esc` (copy `apps/mod.rs`'s `esc` exactly), as
   `pub fn render(src: &str, links: Links) -> String`, plus
   `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Links { Mail, Page }`.
   Keep `MAX_QUOTE_DEPTH` and its comment.
2. **Two differences, both deliberate:**
   - **Headings 1 to 6** (`^(#{1,6})\s+(.+)$`, and `PARA_STOP` with `#{1,6}`), for both kinds. Mail
     used to stop at 3.
   - **Links.** `Links::Mail` keeps today's mail rule exactly (`https?://…` or `mailto:…`).
     `Links::Page` also accepts a site path, `/` followed by anything but another `/`, and a fragment
     starting `#`: extend the `LINK` alternation, with the same excluded characters
     (`[^\s)"<>]`), and nothing else. Protocol-relative `//host` is **not** a site path.
   A link that doesn't match stays as its literal text, as the mail renderer already does.
3. **Callers.** `mail_send.rs` calls `n3xu5_core::markdown::render(src, Links::Mail)` wherever it
   called `render_markdown` (keep a one-line `pub fn render_markdown` there only if other modules
   call it; `grep -rn render_markdown crates`). `user_pages.rs` calls it with `Links::Page`. Delete
   the moved and the replaced code, and `user_pages.rs`'s `js_trim` if nothing else uses it.
   `email_html` stays in `mail_send.rs`.
4. **Tests.** Move `mail_send.rs`'s renderer tests (including the 200,000-`>` one) into
   `markdown.rs` unchanged. Replace `user_pages.rs`'s `markdown_matches_the_reference` with tests in
   `markdown.rs` for `Links::Page`: `[a](/x)` and `[b](#y)` become links, `[c](//evil.example)` and
   `[d](javascript:alert(1))` stay literal text, `[e](https://x.example/?a=1&b=2)` has its `&`
   escaped once (`&amp;`), and `#### four` is `<h4>four</h4>` for both kinds. Keep one test in
   `user_pages.rs` that a member page's body goes through the renderer.

**Don't:** change `email_html`, `static/js/md.mjs` (the browser copy goes later, with the WebAssembly
work), headers, or `tasks/`; add crates beyond `regex` in `crates/core`.
**Done when:** `just check` passes (it runs `just wasm` and page parity; page **bodies** are no longer
compared, ARCHIVE-JS decision 1, so member-page markup may change).

### RS-109 — one JSON reply helper (D-43) · O · S · brief (C, 2026-11-12)
`docs/design/SLIM.md` §4 ("JSON and error replies") and D-43 in `tasks/00-RESTACK.md`. Change
`crates/web/src` only. **No response may change by a single byte or header**: this is a merge of
copies, not a redesign.

1. Add to `crates/web/src/util.rs`:
   `pub fn json(status: StatusCode, body: String) -> Response` returning
   `(status, [(CONTENT_TYPE, "application/json")], body).into_response()`.
2. Delete each local copy and call `crate::util::json` instead (pass `StatusCode::OK` where the copy
   had no status): `apps/files.rs` `json`, `apps/groups.rs` `json`, `apps/calendar.rs` `json`,
   `apps/mail_send.rs` `json`, `apps/account.rs` the inner `fn json`, `apps/admin.rs` `json_body`,
   `apps/finances.rs` `json_response`, `mail_bridge.rs` `json` (its `&'static str` bodies become
   `.to_string()` or `String::from`). Find any other copy with
   `grep -rn 'CONTENT_TYPE, "application/json"' crates/web/src` and merge it the same way, unless
   its content type or status differs: then leave it and list it in your final message.
3. Delete each local `err(status, msg)` that only wraps `AppError::new(status, msg).into_response()`
   (`apps/files.rs`, `apps/groups.rs`, `apps/calendar.rs`, `apps/mail_send.rs`) and call
   `AppError::new(status, msg).into_response()` at each call site, or return `Err(AppError::new(..))`
   where the handler already returns `Result<_, AppError>`. Where a module re-exports one of these
   (`pub(super)`), update its users in the same module tree.
4. `oidc.rs`'s `bad` and `apps/mod.rs`'s `json_only` are different (OAuth error bodies; a guard):
   leave them.

**Tests:** none new; this changes no behaviour. Every existing test and the page-parity check must
pass unchanged.
**Don't:** change any JSON body's text, a status, a header, `rp.rs`, `idp.rs`, `oidc.rs`, `headers.rs`
or `tasks/`; add crates.
**Done when:** `just check` passes and `grep -rn 'CONTENT_TYPE, "application/json"' crates/web/src`
finds only `util.rs` plus anything you listed as different.

### RS-108 — the audit's last small bounds: WKD, recipients, calendar, IPv6 keys · O · M · brief (C, 2026-11-12)
From `docs/audit-2026-11-11.md` §3 items 6–8 and §7 item 8 (read them first). Change `crates/web` and
`bins/n3xu5d/src/main.rs` only. Each part is separate; do them in order.

1. **WKD reads at most 1 MiB** (`crates/web/src/apps/mail_send.rs`, the `fetched` block that calls
   `res.bytes()`). Replace `res.bytes()` with a loop over `res.chunk().await` that appends to a
   `Vec<u8>` and gives up (the lookup returns `None`, as any other failure does) as soon as the total
   would pass `const WKD_MAX: usize = 1 << 20;`. Put the loop in a small function generic enough to
   unit-test without a network (it may take an iterator or stream of chunks).
2. **One recipient, a bounded subject** (the same file: find where the compose and send paths read
   `to` and `subject`). `to` must be exactly one address: refuse a value containing `,` `;` `<` `>`,
   whitespace inside it, or other than exactly one `@` with text on both sides. `subject` is at most
   300 characters (`chars().count()`). Refuse the way that handler already refuses a missing `to`
   (same status, same page or JSON shape), with the texts `one address, please` and
   `that subject is too long (300 characters at most)`.
3. **Calendar text has limits** (`crates/web/src/apps/calendar.rs`, every path that creates or updates
   an event). Title and location at most 200 characters each, description at most
   `n3xu5_core::policy::GUEST_MESSAGE_MAX` counted as `encode_utf16().count()` (as RS-98 did for
   `/support`). Refuse as that handler already refuses a missing title, with
   `that <field> is too long (<n> characters at most)`.
4. **IPv6 clients share their /64; limiters forget old keys** (`crates/web/src/ratelimit.rs`).
   In `Limiters::allow`, before `check_key`, pass the key through a new pure
   `fn bucket_key(client: &str) -> String`: if it parses as an `Ipv6Addr` that isn't an IPv4-mapped
   address, return its first four segments as `a:b:c:d::/64` (canonical lower-case hex); otherwise
   (IPv4, a mapped IPv4, a `client_id`, a user id) return it unchanged. Add
   `pub fn shrink(&self)` that calls `retain_recent()` and then `shrink_to_fit()` on all five
   limiters. In `bins/n3xu5d/src/main.rs`, call it in the same hourly loop that already calls
   `purge_expired`, not in test mode, logging nothing.

**Tests:** unit tests beside each change: the WKD reader returns the bytes at exactly 1 MiB and gives
up one byte over; `bucket_key` on `2001:db8:1:2:3:4:5:6`, `2001:DB8:1:2::9` (same key as the first),
`::ffff:192.0.2.1`, `192.0.2.1` and `client-abc`; two different addresses in one /64 share a
limiter's budget. Integration tests (`crates/web/tests`, beside the existing mail-send and calendar
tests): `to = "a@x.example, b@x.example"` is refused with `one address, please`; a 301-character
subject is refused and a 300-character one accepted; a 201-character event title is refused and a
200-character one accepted.
**Don't:** add crates or migrations; change `crates/web/src/rp.rs`, `idp.rs`, `oidc.rs`, `headers.rs`
or `tasks/`; change what any route returns on success, or the existing limits' numbers.
**Done when:** `just check` passes.

### RS-107 — `GET /.well-known/matrix/client`: Matrix discovery · O · S · brief (C, 2026-11-12) · ✅ done 11-12 by C (`af70cf2`); OpenCode stopped after a denied compound shell call
`docs/audit-2026-11-11.md` (the `/.well-known/matrix/client` row: owed, no handler). Change
`crates/web/src/apps/chat.rs` and add one scenario file; nothing else. Read first: the reference at
`reference/workers/auth/src/index.js` (search `/.well-known/matrix/client`, 5 lines), its checks in
`reference/workers/auth/scripts/web-smoke.mjs` ("matrix discovery"), `crates/web/src/apps/chat.rs`
(`host_ok`, `routes`, and how `page` reads `state.0.env`), and `MatrixClient` / `Homeserver` in
`crates/api/src/federation.rs`.

1. **A pure function** in `chat.rs`: `fn matrix_client(hs: &str) -> Option<MatrixClient>`. `None`
   unless `host_ok(hs)`; otherwise `MatrixClient { homeserver: Homeserver { base_url: format!("https://{hs}") } }`.
   Use the types from `n3xu5_api::federation` (the crate already depends on `n3xu5-api`); don't define new ones.
2. **The route** in `chat.rs`'s `routes()`: `.route("/.well-known/matrix/client", get(matrix_discovery))`.
   The handler reads `CHAT_MATRIX_HOMESERVER` from `state.0.env` exactly as `page` does (missing = `""`).
   `None` → status 404, body `not found`, `content-type: text/plain; charset=utf-8`. `Some` → 200, the
   JSON (serde_json), `content-type: application/json`, `access-control-allow-origin: *`. No session,
   no sign-in check: it's public. GET only (axum's `get` also answers HEAD; that's fine).
3. **No `/.well-known/matrix/server`.** Federation is off, as the reference's comment says. Don't add one.

**Tests:**
- In `chat.rs`'s `mod tests`: `matrix_client("matrix.example.org")` serialises to exactly
  `{"m.homeserver":{"base_url":"https://matrix.example.org"}}`; `matrix_client("")` and
  `matrix_client("x\"><script>")` are `None`.
- New scenario `scenarios/platform/05-matrix-discovery.toml`, both servers (no `servers =` line):
  one step, `GET /.well-known/matrix/client`, expect status 404 (the seed sets no homeserver). Don't
  touch `scenarios/seed.json`.

**Don't:** change `lib.rs` (its `AUTH_ROUTES` already lists `/.well-known/matrix/*`), `headers.rs`,
the `/chat` page, `crates/api`, `seed.json`, or `tasks/`. Don't add packages.
**Done when:** `just check` passes and `just smoke-rs` runs the new scenario green.

### RS-106 — text size: small, normal, large, larger · O · M · brief (C, 2026-11-12)
`docs/design/UX-OPTIONS.md` slice 3, the text half (spacing is a later task). Change `crates/web` only.
Written by Claude, **don't change:** `crates/db/migrations/0029_text_size.sql` (`users.text_size`,
`''` = normal). Read `crates/web/src/theme.rs`, and how RS-101 and RS-102 did the look: this follows
the same paths exactly.

1. **`theme.rs` gains the sizes.** `pub enum TextSize { Normal, Small, Large, Larger }` with
   `ALL: [(TextSize, &str); 4]` (labels `normal`, `small`, `large`, `larger`), `name()` (`""`, `"s"`,
   `"l"`, `"xl"`), `parse()` (unknown → `Normal`) and `css()`: `""` for normal, otherwise
   `html{font-size:<p>%}` with 90, 115 and 130. The stylesheet sizes everything in `rem`, so this one
   rule scales the page.
2. **The session knows it** (`Session.text_size`, read with the other display preferences).
3. **Choosing it:** on `/settings`, directly under the look picker, the same way:
   `<label for="set-size">text size</label><select id="set-size" aria-label="text size" name="text_size">`.
   Saving stores `TextSize::parse(v).name()`. A form posted without the field leaves it alone.
4. **Serving it:** `/theme.css` returns the look's CSS followed by the size's CSS, everywhere it
   answers: with `?t=<look>&s=<size>` (public, cacheable, both parsed, either may be absent); without
   `t` on a site (from the session); on the identity provider (from the IdP session's member; the
   look cookie's value becomes `<look>.<size>`, for example `light.l` or `.xl`, split on the first
   `.`, each half through its `parse`; a cookie with no `.` is a look alone).
5. **Using it:** `Nav` gains `text_size: &'static str`; `templates/app/base.html` links
   `/theme.css?t={{ n.theme }}&s={{ n.text_size }}` when either isn't empty.

**Tests** (beside RS-101's and RS-102's, same style): choosing `large` shows it selected and the page
links `/theme.css?t=&s=l`; `/theme.css?t=light&s=xl` is `Theme::Light.css()` followed by
`html{font-size:130%}`; `?s=nonsense` adds nothing; a display form without the field keeps `large`;
at the identity provider a member with `light` and `large` gets both and the cookie `light.l`, and a
request with only the cookie `contrast.xl` gets both; `"><script>.l` gets the default look with the
large size, and nothing else from the value reaches the response.
**Don't:** change the presets' colours, `headers.rs`, any sign-in handler, or `tasks/`.
**Done when:** `just check` passes.

### RS-103 — one copy of each helper · O · M · brief (C, 2026-11-12)
`docs/design/SLIM.md` §4 (read it). `crates/web/src` has the same small helper written several times.
Give each one home and delete the copies. **Behaviour must not change at all:** same bytes out, same
status codes, same headers. Change `crates/web/src` only.

Make `crates/web/src/util.rs` (declare it in `lib.rs`) and move into it, one at a time, running
`cargo check -p n3xu5-web` after each:

1. **`b64u(bytes: &[u8]) -> String`**: base64url without padding. Copies today: `oidc_keys.rs`,
   `oidc.rs`, `rp.rs` (find them: `grep -rn "URL_SAFE_NO_PAD" crates/web/src`). Every caller uses
   `crate::util::b64u`.
2. **`is_form(headers: &HeaderMap) -> bool`**: copies in `apps/account.rs`, `apps/support.rs`,
   `apps/admin.rs`, and `apps/board.rs` (`has_form_content_type`). Merge only the ones whose bodies are
   the same test; if one differs, leave it and say which and how.
3. **`see_other(location: &str) -> Response`**: copies in `oidc.rs`, `rp.rs`, `idp.rs`,
   `apps/mod.rs` (`redirect`). Same rule: merge only identical behaviour (status 303, the same
   headers); report any that differ.
4. **`now_secs()`**: `apps/account.rs` and `apps/calendar.rs` have their own `now` that wrap
   `idp::now_secs`. Move `now_secs` to `util.rs`, keep `idp::now_secs` as `pub use` so nothing else
   breaks, and make the two wrappers call it directly (delete them if nothing else is left).
5. **Query-string and form reading:** `apps/mail.rs` (`query`), `apps/games.rs`, `apps/groups.rs`,
   `apps/calendar.rs` each parse a query string; `mail_send.rs` (`parse_form`, `form_fields`),
   `apps/support.rs` (`form`) parse a form body. Read all of them first. Where two do exactly the same
   thing with the same result type, one `util::query_pairs(&Uri) -> Vec<(String, String)>` and one
   `util::form_pairs(&[u8]) -> Vec<(String, String)>` built on `url::form_urlencoded` (already a
   dependency of this crate? check `crates/web/Cargo.toml`: if `url` isn't listed there, stop this
   item and report, don't add it). Anything that handles multipart, limits, or duplicates specially
   stays where it is.
6. **`portal.rs` `percent_decode`:** leave it, and say in your final message what it does that
   `url::form_urlencoded` or `percent-encoding` wouldn't, if anything.

**Leave alone, on purpose:** the constant-time comparisons (`ct_eq`, `ct_ok`, `constant_time_eq`),
`new_token`, `sha256_hex`, `esc`, both Markdown renderers, and the JSON reply builders (they differ
by module; Claude decides those).

**Tests:** unit tests in `util.rs` for each helper (base64url of empty, one, two and three bytes
against the known strings; `is_form` for the three content types the copies accepted and one they
didn't; `see_other` status and `Location`). No existing test may change.
**In your final message:** for each helper, how many copies there were, how many remain, and which
you left with the reason.
**Don't:** add or remove dependencies, change any response, touch `crates/auth`, `crates/client`,
`crates/pgp` or `tasks/`.
**Done when:** `just check` passes, and `grep -rn "URL_SAFE_NO_PAD" crates/web/src | grep -v util.rs | grep -v "decode"` prints nothing.

### RS-102 — every n3xu5 page follows the member's look, the sign-in pages too · O · M · brief (C, 2026-11-11)
Nova, 11-11: the sign-in pages follow the member. After RS-101, only pages drawn with the signed-in
bar carry the theme link. Two kinds don't: site pages drawn without the bar (`/support`, `/finances`
and the like, from `templates/app/base.html` with no nav), and everything at the identity provider
(`templates/idp/base.html`, twenty templates). Change `crates/web` only.

**The design, decided: don't thread a theme through every page's template data.** Those pages link
one fixed URL, `/theme.css` with no `t`, and the route works out whose look it is from the request.
No handler that signs anyone in, checks a factor or issues a token changes at all.

1. **Site hosts** (`theme_css` in `apps/settings.rs`): with a `t`, exactly as now (public, cacheable).
   Without `t`: the signed-in member's theme if the request carries a valid site session (the `App`
   extractor already has it), otherwise the default. That answer is personal, so it gets
   `Cache-Control: private, max-age=300` and `Vary: Cookie`.
2. **`templates/app/base.html`:** when there's no nav, link `<link rel="stylesheet" href="/theme.css">`
   after `</style>`. With a nav, keep RS-101's behaviour unchanged (`?t=` only when a look is chosen).
3. **The identity provider host:** register `GET /theme.css` there too, in a new small module
   `crates/web/src/idp_theme.rs` (so `idp.rs` isn't edited beyond one `.merge`/`.route` line; read how
   the IdP router is assembled first). It answers, in this order:
   a. a valid IdP session of stage `full` (use the existing lookup in `idp.rs`; read it, don't copy
      it): that member's `users.theme`;
   b. otherwise the **look cookie**: the last look a member used on this device;
   c. otherwise the default.
   Always `Cache-Control: private, max-age=300`, `Vary: Cookie`, `text/css; charset=utf-8`.
4. **The look cookie** remembers only a preset's name, so the sign-in form can match the member
   before they've said who they are. Add it to `crates/web/src/cookies.rs` beside the others
   (`look`: `__Host-n3xu5_look` in production, `n3xu5_look` in test mode). In case (a), when the
   member's theme name differs from the cookie's value, the CSS response also sets it:
   `<name>=<preset name>; Max-Age=31536000; Path=/; Secure; HttpOnly; SameSite=Lax` (follow how the
   other cookies are written, including what test mode leaves off). A member on the default clears
   it (`Max-Age=0`) if one is set. Reading it always goes through `Theme::parse`, so a forged value
   can only pick another preset or the default. It never holds an id, a handle or anything else.
5. **`templates/idp/base.html`:** link `<link rel="stylesheet" href="/theme.css">` after its
   `</style>`. Its inline `:root` stays as the fallback. Give its `:root` the `--glow` token it lacks
   (the same value as `templates/app/style.css`), so both declare the same ten.
6. `node scripts/routes-rust.mjs` afterwards for `docs/ROUTES-RS.md`, and add one sentence to
   `crates/web/static-pages/privacy.html`, in the list of what's kept on your device or in cookies
   if there is one, else beside the other cookie wording: the sign-in site remembers which look
   you chose (light, dark, …) in a cookie, and nothing else about you. Plain words, one sentence.

**Tests** (`crates/web/tests/settings.rs` for the site, `crates/web/tests/idp.rs` for the provider,
following what's there): signed out, `/theme.css` on both hosts is the default with the private
cache header; a member who chose `light` gets `Theme::Light.css()` from the site's `/theme.css`
without `t`, and `/support` carries exactly one `/theme.css` link with no `t`; at the provider, the
same member signed in gets light and a `Set-Cookie` for the look cookie with value `light`; a
request with only that cookie (no session) gets light; a cookie value of `"><script>` gets the
default; a session at stage `pgp` (half signed in) does not count as signed in; choosing the
default again clears the cookie; the `/login` page has exactly one `/theme.css` link.
**Don't:** change any sign-in, factor, recovery or token handler, any status code or redirect,
`theme.rs`, `headers.rs`, the static home page, or `tasks/`. If the IdP session lookup can't be
reused without editing those handlers, stop and report.
**Done when:** `just check` passes.

### RS-101 — choose a look: light, dark, high contrast, or follow my device · O · M · brief (C, 2026-11-11) · ✅ done 11-11 by O in one run, reviewed and checked in a browser by C
**Checked in a browser (test server, all three presets, ten signed-in pages):** no text under 4.5:1.
**Fixed in review:** hover text was hard-coded white (invisible on light); today's calendar cell laid its
wash over the grid's border colour; a checkers piece had been tied to the text colour.
**Left for RS-102:** pages drawn without the signed-in shell (`/support`, `/finances`, the home page, the
legal pages) and the sign-in pages don't follow the member's look yet.
`docs/design/UX-OPTIONS.md` slice 1 and `THEMES.md` §2–4. Change `crates/web` only. Already written
by Claude, **don't change them:** `crates/web/src/theme.rs` (the presets, `Theme::ALL`, `Theme::parse`,
`Theme::name`, `Theme::css`, with their contrast tests) and `crates/db/migrations/0028_theme.sql`
(`users.theme`, `''` meaning the site default). Read both first, then `apps/settings.rs`,
`session.rs`, `apps/mod.rs` (`Nav`) and `templates/app/base.html`.

1. **The session knows the choice.** `Session` gains `pub theme: crate::theme::Theme`, read from
   `users.theme` with `Theme::parse` in the same query that reads the other display preferences.
2. **Choosing it.** On `/settings`, a field in the existing display form, first in the list:
   `<label for="set-theme">look</label><select id="set-theme" aria-label="look" name="theme">` with one
   `<option value="{name}">{label}</option>` per entry of `Theme::ALL`, the current one `selected`.
   Saving stores `Theme::parse(&submitted).name()`, so nothing but a preset's name (or `''`) can ever be
   stored. A form posted without a `theme` field (the calendar page's own display form posts the same
   handler) must leave the stored theme as it is: check how that form is built and don't add the
   field to it.
3. **Serving it.** `GET /theme.css?t=<name>` on the site hosts returns `Theme::parse(t).css()` with
   `Content-Type: text/css; charset=utf-8` and `Cache-Control: public, max-age=3600`. It needs no
   session and reveals nothing: the body depends only on `t`. No `t`, or an unknown one, is the
   default. Register it beside the other static site routes (`grep -n '"/datefmt.mjs"' -r crates/web/src`).
4. **Using it.** `Nav` gains `pub theme: &'static str` (the name). In `templates/app/base.html`,
   directly after `</style>`: when there's a nav and its theme isn't empty,
   `<link rel="stylesheet" href="/theme.css?t={{ n.theme }}">`. Signed-out pages and members on the
   default get no link and look exactly as today. Don't touch `templates/idp/` (whether the sign-in
   pages follow a member's look is an open question for Nova).
5. **Colours that bypass the tokens.** In `templates/app/style.css` only, below its first `:root`
   line: where a literal colour is exactly the value of a `DARK` token in `theme.rs`, use the token
   (`var(--…)`). Leave every other literal as it is and list each one (line and value) in your final
   message, for Claude to decide. Don't touch colours in `.rs` files or other templates: mail HTML,
   the QR code and members' own pages keep fixed colours on purpose.
6. `node scripts/routes-rust.mjs` afterwards, so `docs/ROUTES-RS.md` lists the new route (this one
   file outside `crates/web` is allowed).

**Tests** (`crates/web/tests/settings.rs`, following what's there): choosing `light` then reloading
`/settings` shows it selected and the page carries exactly one `/theme.css?t=light` link; posting
`theme=<script>` stores the default and no link appears; a display form posted without `theme` keeps
`light`; `/theme.css?t=light`, `?t=system` and `?t=nonsense` return `Theme::Light.css()`,
`Theme::System.css()` and the default's, with the content type and cache header above, signed out;
a member on the default and a signed-out page have no `/theme.css` link.
**Don't:** change `theme.rs`, the migration, `headers.rs`, `templates/idp/`, any colour value, or `tasks/`.
**Done when:** `just check` passes.

### RS-100 — the routes this server really has, generated · O · M · brief (C, 2026-11-11) · ✅ done 11-11 by O in one run, checked by C: 242 registrations; 29 reference routes marked for porting aren't here (listed at the end of `docs/ROUTES-RS.md`, to be sorted into "dropped on purpose" and "still owed")
`docs/ROUTES.md` and `docs/routes.json` list the old JavaScript worker's routes (they're what the port
was checked against). Nothing lists this server's. The 11-11 audit counted about 95 Rust routes that
appear in neither, and 17 rows marked `port: yes` with no Rust route. Change `scripts/` and `docs/` only.

1. Write `scripts/routes-rust.mjs` (plain Node, no packages, in the style of `scripts/routes-md.mjs`).
   It reads `crates/web/src/**/*.rs` and finds every route registration: `.route("<path>", <methods>)`
   where methods are chains of `get(h)`, `post(h)`, `put(h)`, `delete(h)`, `patch(h)`, `any(h)`
   (also spelled `axum::routing::get(…)` and `routing::get(…)`), possibly across several lines. First
   read how routers are put together (`grep -rn "\.nest(\|\.merge(\|Router::new" crates/web/src`):
   if a router is mounted under a prefix with `.nest`, the listed path must include the prefix; if
   the same path is registered on different hosts (the IdP host and the site host), say which, taken
   from the module (`idp.rs`, `oidc.rs`, `recover.rs`, `passkey.rs`, `email_code.rs`, `split.rs`,
   `security.rs` are the identity provider; `apps/*` and `rp.rs` are the sites; others: read them).
   Don't guess: a registration the script can't parse must make it exit 1 naming the file and line.
2. It writes `docs/ROUTES-RS.md`: a short header (what this is, that it's generated, the command, the
   count), then one table sorted by path then method: `| Method | Path | Handler | Where | Host |`,
   with Where as `crates/web/src/<file>:<line>`. No dates in the output, so it's stable.
3. `node scripts/routes-rust.mjs --check` exits 1 if the file on disk differs from what it would
   write, printing the first differing line.
4. At the end of `docs/ROUTES-RS.md`, a second generated section, "Listed for porting, not found
   here": every row of `docs/routes.json` with `"port": "yes"` and `"worker": "auth"` whose path has
   no registration in the Rust list. Compare paths after turning both spellings of a parameter
   (`:name`, `{name}`, `{*rest}`, `*`) into `{}`; a Rust wildcard route (`{*rest}`) covers any JSON
   path under its prefix. Print method, path and the JSON row's `notes`.
5. Add one line at the top of `docs/ROUTES.md`, under its title: a pointer saying it lists the frozen
   JavaScript reference and that `docs/ROUTES-RS.md` lists this server. Change nothing else in it.

**Tests:** none in Rust. Instead the script has a `--self-test` flag that runs it on three small
inline samples (a one-line route, a multi-line chain with two methods, a nested router) and exits 1
if the parsed result isn't what's expected.
**Don't:** edit any `.rs` file, `docs/routes.json`, `crates/api/src/routes_table.rs`, the `justfile`
(Claude adds the gate line), or `tasks/`. Don't add packages.
**Done when:** `node scripts/routes-rust.mjs --self-test`, `node scripts/routes-rust.mjs` then
`node scripts/routes-rust.mjs --check`, and `just check` all pass.

### RS-99 — the shell is accessible: skip link, main, labels, focus · O · M · brief (C, 2026-11-11) · ✅ done 11-11 by O in one run, reviewed by C; needs a look in a browser and with a screen reader
`docs/design/UX-OPTIONS.md`, slice 2. Change `crates/web` only. Read
`crates/web/templates/app/base.html`, `templates/app/style.css`, `templates/idp/base.html`,
`crates/web/src/apps/settings.rs` (`fields_html`) and `same_shell` in `crates/web/tests/parity.rs` first.

1. **Skip link.** In `app/base.html`, the first thing inside `<body>`:
   `<a class="skip" href="#main">skip to content</a>`. In `style.css`, one new line directly after the
   existing `a:focus-visible,…` line: `.skip{position:absolute;left:-999px;top:0;background:var(--bg2);color:var(--fg);padding:.5rem .8rem;z-index:10}.skip:focus{left:0}`.
   The same link and rule in `idp/base.html`, pointing at its existing `<main>` (give it `id="main"`).
2. **A main landmark.** In `app/base.html` wrap the body block: `<main id="main">{% block body %}{% endblock %}</main>`.
   The nav stays outside it.
3. **Focus you can see on text fields.** In `style.css` the rule
   `input:focus,textarea:focus{outline:none;border-color:var(--accent2)}` becomes
   `input:focus,textarea:focus{border-color:var(--accent2)}input:focus-visible,textarea:focus-visible{outline:2px solid var(--accent);outline-offset:2px}`.
   Do the matching change in `idp/base.html` if it has the same `outline:none` rule.
4. **Settings labels belong to their controls.** In `fields_html`, every `<label>` gets
   `for="<id>"` and its `<select>` or `<input>` the same `id` (`set-week`, `set-clock`, `set-date`,
   `set-zone`, `set-calendar`, `set-numerals`, or names in that style). Keep the existing
   `aria-label`s. The calendar's display form uses the same function: its markup changes with it.
5. **Page parity** (`crates/web/tests/parity.rs`): these are deliberate divergences from the frozen
   reference, like the ones `same_shell` already excuses. Add to `same_shell`, as narrowly as the
   existing entries, with one comment line saying why: the exact skip-link element, the exact
   `<main id="main">` and `</main>` tags, the exact new `.skip…` CSS line, and the changed focus rule
   (normalise the new rule text back to the reference's `input:focus,textarea:focus{outline:none;border-color:var(--accent2)}`).
   Exact strings or tight patterns only: never a pattern that could hide other differences, and
   never change what the reference side sends. If parity can't be made to pass this narrowly, stop
   and report what differed instead of widening anything.

**Tests** (`crates/web/tests/settings.rs` or `hub.rs`, following what's there): a signed-in page has
the skip link as the first element of the body and exactly one `<main id="main">`; on `/settings`
every `<label for="X">` has exactly one control with `id="X"`, and there are at least six; the IdP's
`/login` page has the skip link and `<main id="main">`.
**Don't:** change colours, wording other than the skip link, `crates/web/src/headers.rs`, or `tasks/`.
**Done when:** `just check` passes (page parity runs, since `crates/web` changes).

### RS-98 — the audit's remaining bounds and sweeps · O · M · brief (C, 2026-11-11) · ✅ done 11-11 by O in one run, reviewed by C (the purge now keeps OIDC rows the hour `oidc::token` keeps them)
From `docs/audit-2026-11-11.md` (read its sections 2, 3 and 7 first). Change `crates/web` and
`bins/n3xu5d` only. Migration `0027_expiry_indexes.sql` is already written: don't add another.

1. **Guest messages have a limit that nothing reads.** `n3xu5_core::policy::GUEST_MESSAGE_MAX` (10,000,
   counted as JavaScript counts, in UTF-16 units: `str::encode_utf16().count()`) must bound each free-text
   field of `POST /support` and `POST /report`. Over it, refuse the way those handlers already refuse
   an empty field (same status, same page), with the text `that message is too long (10,000 characters
   at most)`. Find the handlers with `grep -rn '"/support"\|"/report"' crates/web/src`.
2. **`/<app>/login` is anonymous and unlimited** (`crates/web/src/rp.rs`, `login`). Count it against
   `Bucket::Auth` per client address, exactly as the IdP's `POST /login` does (find that call with
   `grep -rn "Bucket::Auth" crates/web/src` and copy how it gets the client address and what it
   answers when refused). Remove the `DELETE FROM rp_logins WHERE expires_at < unixepoch()` that runs
   on every call; item 4 replaces it.
3. **`POST /login/salt` is unlimited** (`crates/web/src/split.rs`). Same `Bucket::Auth` check, same
   refusal. Don't change what it returns.
4. **Nothing removes expired rows.** Add `crates/web/src/purge.rs` with
   `pub async fn purge_expired(db: &sqlx::SqlitePool) -> Result<u64, sqlx::Error>` that deletes rows
   whose `expires_at < unixepoch()` from `sessions`, `idp_sessions`, `pgp_challenges`, `rp_logins`,
   `email_codes`, `recovery_tokens`, `oidc_codes` and `oidc_tokens`, and returns how many went.
   **Before adding each table, read every query that reads it:** if any reader treats an expired row
   differently from a missing one (a different message, a replay check, an audit trail), leave that
   table out and say so in your final message. Never touch `invites`, `sso_tickets` or
   `key_rotations`. Call it once at start and then hourly from wherever `n3xu5d` already starts its
   background work (`grep -rn "tokio::spawn" bins/n3xu5d crates/web/src/lib.rs crates/web/src/state.rs`);
   log only the count, at `debug`. Not in test mode.
5. **`test_mode = true` on a public address** would expose `/__test/reset`. In `bins/n3xu5d`, refuse to
   start (a clear error, exit non-zero) when `test_mode` is on and the listen address isn't loopback.
   Put the decision in a small pure function and unit-test it: `127.0.0.1:8080` and `[::1]:8080` pass,
   `0.0.0.0:8080` and a public address don't.

**Tests** (`crates/web/tests`, following the files already there): a 10,001-character guest message
is refused and a 10,000-character one accepted, on both routes; the sixth `/<app>/login` and the sixth
`/login/salt` in a minute from one address are refused (the test config's `RL_AUTH` is 5 a minute:
check `scenarios/seed.json`); `purge_expired` removes an expired row from each table it covers and
leaves a live one. The page-parity scenarios must still pass: if a scenario calls `/<app>/login` more
than five times as one client, stop and report it rather than raising the limit.
**Don't:** add crates or migrations, change `crates/web/src/apps/mail_send.rs`, `tasks/`, or what any
route returns on success.
**Done when:** `just check` passes (page parity runs, since `crates/web` changes).

### RS-97 — attachments in `n3x me` and the desktop app · O · M · brief (C, 2026-11-11) · ✅ done 11-11 by O (one run, about 40 minutes, in a scratch worktree), reviewed by C; not yet tried against the live site
Builds on RS-95. Change `crates/member`, `bins/n3x` and `bins/n3xu5-app` only. Receiving only: sending
attachments from the app is a later task.

The browser already does this in `static/js/mail.mjs` (`showAttachments`); do exactly what it does.
The server side is `crates/web/src/apps/mail.rs` `api_attachments`. Read both first.

1. **List** (`Unlocked::attachments(message_id: i64) -> Result<Vec<Attachment>>`):
   `GET /api/mail/attachments?id=<message id>` returns `[{id, enc_meta, size}]`. `enc_meta` is an
   armored OpenPGP message holding JSON `{"name","type"}`, encrypted to the member's data key: decrypt
   it with `n3xu5_pgp::decrypt_text` and the same key `Unlocked::message` uses. `Attachment` is
   `{ id: i64, name: String, kind: String, size: i64 }`. If a meta doesn't decrypt or parse, the name
   is `"attachment"` and the kind is empty; one bad row must not fail the whole list.
2. **Fetch** (`Unlocked::attachment(id: i64) -> Result<Vec<u8>>`): `GET /api/mail/obj?id=<attachment
   id>` is a binary OpenPGP message; decrypt it with `n3xu5_pgp::decrypt_binary`.
3. **A safe file name** (`pub fn safe_file_name(name: &str) -> String` in `crates/member`): names come
   from strangers. Keep only the last path component (split on both `/` and `\`), drop control
   characters, turn a leading `.` into `_`, cut it to 120 characters at a character boundary, and fall
   back to `"attachment"` when nothing is left. Unit-test it: `../../etc/passwd`, `C:\x\y.txt`,
   `.bashrc`, an empty name, a name with `\n` and an escape character, a 300-character name.
4. **`n3x me`:** `n3x me mail read <id>` lists the attachments under the message (name, size in KB, id),
   each name passed through the same cleaning the subject already gets. `n3x me mail save <attachment
   id> [--to <dir>]` writes it into `<dir>` (default: the current directory) under its safe name, and
   **never overwrites**: if the name is taken, add ` (1)`, ` (2)` … before the extension. Print the path
   written. To learn the name, `save` takes `--from <message id>` as well, or looks the attachment up
   in that message's list; pick whichever is simpler and say so in `--help`.
5. **The app:** when a message is open and has attachments, show them under the body as a row of
   buttons, `save <name> (<n> KB)`. A click saves into the user's download directory (use what the app
   already uses for paths; if there's nothing, `$HOME/Downloads`, created if missing) with the same
   no-overwrite rule, then shows `saved to <path>` or the error. Fetch and save off the UI thread the
   way the app's other requests already run. Never open or run the file.

**Tests:** extend `bins/n3x/tests/me.rs`: put a message with two attachments into the in-process test
server the way the existing incoming-mail test in `crates/web/tests` does (find it with
`grep -rn "parent_id\|attachments" crates/web/tests`), then check that the list has both names, that
each comes back byte for byte, that a second save of the same one writes ` (1)` and leaves the first
alone, and that an attachment named `../evil` lands inside the target directory. Unit tests for
`safe_file_name` and for the app's new `update` transitions.
**Don't:** add crates, change `crates/client`, `crates/pgp`, `crates/web` or `tasks/`, or print
decrypted content in a test.
**Done when:** `just check` passes.

### RS-96 — an audit, as a report · O · M · brief (C, 2026-11-09) · ✅ report done 11-11 by a Claude subagent (OpenCode stalled 11-09): `docs/audit-2026-11-11.md`
**Fixed from it, 11-11 (C):** quote nesting capped (stack overflow from a body of `>`), the attachment
stash bounded, a password change ends site sessions and native tokens, the ntfy URL kept out of the log.
**Fixed by RS-98 and migration 0027:** `/{app}/login` and `/login/salt` rate limits, the expiry
indexes and hourly purge, the guest-message limit, `test_mode` refused off loopback.
**Still open:** `/login/salt` tells not-yet-moved accounts apart; uploads buffered before the quota
check; `docs/ROUTES.md` and `routes.json` describing the JS worker, not this server.
Read, run and report; **change no code.** Write one file, `docs/audit-2026-11-09.md`, with a section for
each item below. Each finding gives the file and line, what's wrong, why it matters, and a one-line fix.
Rank them within each section, most serious first. Say plainly where you found nothing.

1. **Secrets and logging:** anything that could log or return a password, token, key, session or
   decrypted mail (`tracing::` calls, error messages, JSON replies). Grep, then read each hit.
2. **Auth on every route:** list each route in `crates/web/src` without a session or IdP check, and
   say whether that's deliberate (public pages are).
3. **Unchecked input:** sizes, lengths and counts read from requests with no upper bound.
4. **`unwrap`/`expect` in non-test server code** that a request can reach.
5. **Dead code and duplication:** functions nothing calls (`cargo clippy` won't show all), and copies of the
   same helper across modules (`b64`, `json`, `esc`, `now_secs`).
6. **Docs that disagree with the code:** check `docs/ROUTES.md`, `docs/design/KEYS.md`,
   `docs/design/PASSWORD-SPLIT.md`, `docs/RUNBOOK-cutover.md` against what the code does.
7. **Slow paths:** queries with no index on a filtered column (`EXPLAIN QUERY PLAN` on a test database),
   whole-file reads into memory, anything O(n²) on request data.
8. **Tests:** important behaviour with no test, from reading the routes against `crates/web/tests`.

**Don't:** edit anything except that report, add crates, or run anything against the live site.
**Done when:** the report exists and `just check` still passes.

### RS-95 — the desktop app: cancel a sign-in, upload, send · O · M · brief (C, 2026-11-07) · ✅ done 11-07 by O (hit its cap), finished by C
Builds on RS-93 and RS-94. Change `crates/member` and `bins/n3xu5-app` only.

1. **Cancel a sign-in.** `SignIn::finish` blocks on `accept`. Add `SignIn::canceller(&self) -> Canceller`,
   a small `Clone + Send` value that holds the loopback address, and `Canceller::cancel()`, which
   connects to it and sends `GET /callback?cancelled=1`. `finish` then returns
   `MemberError::Failed("sign-in cancelled")` without answering the browser with an error. The app
   keeps the canceller and shows a **Cancel** button on the signing-in screen, which returns to
   signed out.
2. **Upload** (`Unlocked::upload(name: &str, bytes: &[u8]) -> Result<i64>`): exactly what
   `static/js/files.mjs` does. Seal the name and the body with `n3xu5_client::seal_blob` and the UDK,
   then `POST /api/files?name=<base64url, no padding, of the sealed name>` with the sealed body as
   `application/octet-stream`, with the bearer token. Return the new id from the reply, and read
   `files.mjs` and `crates/web/src/apps/files.rs` `api_upload` for the reply's shape. In the app, add an
   **Upload** button and a path field on the Files tab, then reload the list. Refuse a directory or
   a file over 100 MB with a plain message before sending.
3. **Send** (`Member::send_mail(to, subject, body) -> Result<SendReport>`): `POST /api/mail/send` with
   JSON `{to, subject, body}`. Read `crates/web/src/apps/mail_send.rs` `api_send` for the reply, which
   says whether it was encrypted. The server encrypts and sends, so there's no crypto here. In the
   app, add a **Write** button on the Mail tab with To, Subject and a multi-line body (`text_editor`),
   and **Send**. Show "sent, encrypted" or "sent, not encrypted", or the server's error, such as the
   daily limit.
4. **`n3x me`** gets the same: `n3x me files put <path>` and `n3x me mail send --to <addr> --subject <s>`,
   reading the body from stdin.

**Tests:** extend `bins/n3x/tests/me.rs` so that a file put comes back through `files get` byte for
byte, a sent message lands in the in-process server's outbox (test mode keeps one), and a cancelled
sign-in returns an error. Add unit tests for the app's new `update` transitions.
**Don't:** add crates, or change `crates/client`, `crates/web` or `tasks/`.
**Done when:** `just check` passes.

### RS-93 — `crates/member`: what `n3x me` does, as a library · O · M · brief (C, 2026-11-07) · ✅ done 11-07 by C (OpenCode stalled twice)
Plan: `docs/design/CLIENT-AND-TOOLS.md` step 4. No behaviour changes, so `bins/n3x/tests/me.rs` must
pass with only its import lines changed, if that. Move the logic of `bins/n3x/src/me.rs` into
`crates/member/src/lib.rs` (split into modules as it grows), leaving `me.rs` as argument parsing,
prompts and printing. Add what it needs to `crates/member/Cargo.toml`, all from the root
`[workspace.dependencies]`, and use `thiserror` for a `MemberError`.

Public API, returning data and never printing or reading the terminal:
- `Endpoints::new(site, idp)`, and `Member::load(eps) -> Result<Option<Member>>` (a stored session).
- `SignIn::start(eps) -> Result<SignIn>` binds the port; `sign_in.url()`; `sign_in.finish() -> Result<Member>`
  waits for the callback. Opening a browser is the caller's job, so the app and `n3x` can each do it.
- `member.key_info()`, `member.remembered() -> Option<Unlocked>`, `member.unlock(typed) -> Result<Unlocked>`, `member.lock()`.
- `unlocked.files() -> Vec<FileEntry { id, size, name: Option<String> }>`, `unlocked.file(id) -> Vec<u8>`,
  `unlocked.mail() -> Vec<MailEntry { id, size }>`, `unlocked.message(id) -> String`.

**Keys and tokens:** add a small `Keep` type with `get`, `put` and `delete` by name. It uses the OS keychain through
`keyring` (service `n3xu5`), and falls back to today's mode-600 files in `~/.config/n3xu5` when no
keychain answers, as on a server or in tests. The session token and the sealed unlock both go through
it. `printable` stays in `me.rs`, because it's about terminals.

**Don't:** add crates, change `crates/client` or `crates/web`, or put crypto in `crates/member` beyond
calling `n3xu5-client` and `n3xu5-pgp`. `crates/member` is native-only, so keep it out of `just wasm`.
**Done when:** `just check` passes.

### RS-94 — the desktop app: sign in, unlock, files, mail · O · M · brief (C, 2026-11-07) · ✅ done 11-07 by O, reviewed by C; left: a Cancel while signing in
In `bins/n3xu5-app`, on `iced` as pinned (software renderer) and `n3xu5-member`. All of its calls
block, so run them with `Task::perform` on `tokio::task::spawn_blocking`-style threads or
`std::thread` plus a oneshot; never block `update`.

Screens, one `enum Screen`:
1. **Signed out:** a "Sign in" button. Start `SignIn`, open the URL with `xdg-open` (show it as
   selectable text too), wait for `finish`.
2. **Locked:** a password field with `.secure(true)`, "Unlock". `member.remembered()` first, so a kept
   unlock skips this screen. Clear the field as soon as it's used, and show the error if it fails.
3. **Home:** tabs for Files and Mail, plus "Lock" and "Sign out".
4. **Files:** a list of name and size, `(unreadable)` when `name` is `None`. A "Save" button uses a
   path typed into a field, refusing to overwrite. Saving is mode 600.
5. **Mail:** a list of id and size; selecting one shows the decrypted text in a scrollable, read-only view.

Keep `update` free of IO, so its state changes can be unit tested with made-up messages.
**Accessibility:** every control has a text label; contrast on the default dark theme; Tab reaches
every control; plain words. Match the site's wording where a word already exists.
**Don't:** add crates, or anything beyond these screens: no compose, upload, calendar or forum yet.
**Done when:** `just check` passes, with unit tests covering each `update` transition including failed
unlock, and `cargo run -p n3xu5-app` opens a window.

### RS-92 — `n3x me`: a member's own client · O · M · brief (C, 2026-11-07) · ✅ done 11-07 by O, reviewed by C
Plan: `docs/design/CLIENT-AND-TOOLS.md` step 3. Proves sign-in and decryption natively, with no UI to
build. All crypto comes from `n3xu5-client` and `n3xu5-pgp`; **don't write any here.** Add
`n3xu5-client` and `n3xu5-pgp` to `bins/n3x/Cargo.toml`, plus these to `bins/n3x/src/me.rs` under a
new `n3x me` subcommand, with `--site` (default `n3xu5.art`) and `--idp` (default `sso.n3xu5.art`):

- **`n3x me login`:** bind `127.0.0.1:0`. Make a PKCE verifier and S256 challenge, `state` and `nonce`.
  Print `https://<idp>/oidc/authorize?response_type=code&client_id=n3x&redirect_uri=http://127.0.0.1:<port>/callback&scope=openid+profile&state=…&nonce=…&code_challenge=…&code_challenge_method=S256`,
  and try `xdg-open` on it. Take one request on the listener, check `state`, answer a one-line page.
  POST form `grant_type=authorization_code`, `code`, `redirect_uri`, `client_id=n3x`,
  `code_verifier` to `https://<idp>/oidc/token`. POST `{"id_token": …}` as JSON to
  `https://<site>/auth/native`. Store `{site, token}` at `~/.config/n3xu5/session.json`, mode 600.
  Refuse an ID token whose `nonce` claim differs (decode the payload; the server verifies the signature).
- **`n3x me unlock`:** read the password or recovery phrase from the terminal with echo off (`stty -echo`
  through `std::process::Command`; no new crate), `GET /api/account/keyless` with
  `Authorization: Bearer`, parse `n3xu5_client::KeyInfo`, call `unlock`. Print "unlocked" or the error.
  **Never store or print the UDK, or what was typed.** Each command below prompts the same way.
- **`n3x me files`:** `GET /api/files`. For each `{id, name_ct, size, uploaded_at}`, base64url-decode
  `name_ct`, `open_blob` it with the UDK, print id, size, name. An undecodable name prints `(unreadable)`.
- **`n3x me get <id> <path>`:** `GET /api/files/dl?id=<id>`, `open_blob`, write `<path>` mode 600.
  Refuse to overwrite.
- **`n3x me mail`:** `GET /api/mail/list`, print each message's id and size.
- **`n3x me read <id>`:** `GET /api/mail/obj?id=<id>`, read the data key with
  `n3xu5_client::data_private_key`, `SecretCert::from_armored`, then `n3xu5_pgp::decrypt_text(.., "")`.
  Print it.

**Don't:** add crates, touch `crates/client`, `crates/web` or `tasks/`, or print tokens or keys.
**Done when:** `just check` passes, and `tests/me.rs` runs each command against an in-process n3xu5d
with a seeded account, using fixed test keys generated in the test.

### RS-91 — every date format, any week start, a gear in the bar · O · M · brief (C, 2026-11-06) · ✅ done 11-06 by O, migration and review by C

Nova: date formats, time zones, any weekday as week start, many calendars including Chinese, raw unix
time, "everything is just a skin for 64bit unix time"; changeable in Settings and on the calendar page.

**Design, decided, don't re-decide:** the browser's `Intl.DateTimeFormat` is the skin. It already knows
every IANA zone and calendar, with no new crate. The server stays as it is (UTC Gregorian, so the site
works with no JavaScript) and marks each time it prints; a small script restyles them.

1. **Migration** `crates/db/migrations/0022_date_prefs.sql`: on `users`, add `date_format TEXT NOT NULL
   DEFAULT 'auto'`, `time_zone TEXT NOT NULL DEFAULT ''` (empty = the browser's own),
   `calendar_system TEXT NOT NULL DEFAULT 'gregory'`, `numerals TEXT NOT NULL DEFAULT 'latn'`.
2. **Week start:** `week_start` takes 0..=6 (0 = Sunday). Fix the two places in `apps/calendar.rs` that
   assume 0 or 1 (`grid_start`, `day_order`) and the check in `apps/settings.rs`.
3. **Settings** (`apps/settings.rs`), each an allowlist checked on the server; anything else is a 400:
   - `date_format`: `auto`, `iso` (2026-11-06), `dmy` (6/11/2026), `mdy` (11/6/2026), `long` (6 November 2026), `unix` (raw seconds).
   - `calendar_system`: buddhist, chinese, coptic, dangi, ethioaa, ethiopic, gregory, hebrew, indian, islamic,
     islamic-civil, islamic-rgsa, islamic-tbla, islamic-umalqura, iso8601, japanese, persian, roc.
   - `numerals`: latn, arab, arabext, beng, deva, fullwide, hanidec, hebr, tamldec, thai, tibt.
   - `time_zone`: empty, or 1..=64 chars of `A-Za-z0-9_+/-`. A free text field with a `datalist`, filled by
     the script from `Intl.supportedValuesOf('timeZone')`.
4. **The script** `static/js/datefmt.mjs`, loaded by `templates/app/base.html` on signed-in pages, with the
   prefs in a `<meta name="n3xu5-dates">`. It restyles every `<time data-unix="SECONDS">`, using only `textContent`.
   `unix` prints the seconds. An invalid zone or calendar leaves the server's text alone, never an error.
5. **Mark the times:** `fmt_when` in `apps/calendar.rs` (and any other printed event time) wraps in
   `<time data-unix=…>`. Each day in the month grid gets `data-unix` so the script can write that day's
   number in the chosen calendar beside the Gregorian one (small, `.hint`).
6. **On the calendar page:** a `<details>` "display" form with the same fields, posting to `/settings`,
   returning to `/cal` (a `return=/cal` field; only that exact value is honoured, no open redirect).
7. **Gear:** in `templates/app/base.html`'s nav, a `<a href="/settings" aria-label="settings">⚙</a>` by the handle.
8. Keep the hub's `settings` link. Add the new fields to `apps/export.rs`.

**Done when:** `cargo test -p n3xu5-web` and `cargo clippy -p n3xu5-web -- -D warnings` pass, with new tests
for week starts 0..=6 (first column of the grid is right), each allowlist's 400, and `return` refusing
anything but `/cal`. If a parity scenario for `/settings` or `/cal` differs on purpose, normalize that
fragment in its scenario file with a comment saying why, as `scenarios/pages/user-pages.toml` does.

### Human test round 2 (Nova, 2026-11-06)

Done the same day: an "enter n3xu5" button after sign-in, a smaller sign-out; a bigger gear with no
underline; the time zone is a dropdown with the browser default first, and a typed event time now
means the member's zone; "+ new event" on both calendar views, with a personal calendar for every
member (project `me:<id>`, which even admins can't open); `/admin/upgrades` for storage and project
pages, given by hand as a gift or after a donation Nova has checked, each recorded in `upgrades`.

## Phase 3 — mail


### RS-90 — group keys: the server side · O · M · brief (C, 2026-11-05) · ✅ done 11-05 by O, reviewed and fixed by C

Read `docs/design/GROUPS.md` first. The schema is done (migration
`crates/db/migrations/0019_groups.sql`, don't change it). Build the JSON API in a new module
`crates/web/src/apps/groups.rs`, merged in `apps/mod.rs` like the others, and tests in a new
`crates/web/tests/groups.rs`. **The server never sees a group key or plaintext: it stores opaque
strings and enforces who may do what.** No pages in this task.

Conventions: follow `apps/files.rs` and `apps/account.rs`. Sessions via `App`, JSON bodies go
through `json_only` like `account.rs`'s `gate`, errors via `AppError`, `{"error": …}` as elsewhere.
Every route needs a signed-in session (401 without). **A non-member gets 404 for anything under a
group, never 403.** A member who isn't the owner gets 403 on owner-only actions. Size limits:
`name_ct` and `body_ct` at most 256 KiB, `wrapped` at most 64 KiB, each non-empty, else 400.

Routes:

1. `POST /api/groups` `{kind, name_ct, wrapped}`: `kind` is `shared` or `board`, `wrapped` is the
   creator's copy of key version 1. Refused (400) if the creator has no `data_pubkey`. Creates the
   group, an `owner` member row and the `group_keys` row in one transaction. Returns `{id}`.
2. `GET /api/groups`: `{groups:[{id, kind, role, name_ct, name_version, key_version,
   keys:[{version, wrapped}]}]}`: the caller's groups, with only the caller's own key rows.
3. `GET /api/groups/pubkey?handle=`: `{handle, user_id, data_pubkey, fingerprint}`. 404 if there's
   no such member or they have no `data_pubkey`. Fingerprint from `n3xu5_pgp::Cert`.
4. `GET /api/groups/{id}`: `{id, kind, name_ct, name_version, key_version, owner_id,
   members:[{user_id, handle, role, data_pubkey}]}`.
5. `POST /api/groups/{id}/name` `{name_ct, name_version}` (owner): `name_version` must exist.
6. `POST /api/groups/{id}/members` `{user_id, keys:[{version, wrapped}]}` (owner): `keys` must
   include the current `key_version` and only existing versions (those present in `group_keys`).
   The user must exist and have a `data_pubkey`. Already a member: 409. Transaction.
7. `POST /api/groups/{id}/members/remove` `{user_id, rekey:[{user_id, wrapped}]}` (owner): removes
   a member and rotates. `rekey` must cover **exactly** the remaining members (else 400, nothing
   changes). The owner can't be removed. In one transaction: delete the member and **all their
   `group_keys` rows**, insert the new version's rows, set `key_version` + 1.
8. `POST /api/groups/{id}/leave` `{}`: a non-owner leaves (their `group_keys` rows go; no
   rotation, the owner does that). The owner gets 400.
9. `POST /api/groups/{id}/delete` `{}` (owner): delete the group; delete its `group_files` objects
   from the store first, as `account.rs` does when deleting an account.

Files (`kind = 'shared'` only, 404 for a board):

10. `GET /api/groups/{id}/files`: `{files:[{id, name_ct, key_version, size, rev, uploaded_by,
    updated_by, updated_at}]}`.
11. `POST /api/groups/{id}/files`: raw body is the ciphertext, like `api_upload` in `files.rs`
    (`upload_refused`, the disk guard `crate::disk::refuse`, the same size limit). `name_ct` and
    `key_version` come as they do there (query or header, mirror it). `key_version` must equal
    the group's current one (else 409). Counts against the **group owner's** quota, using the
    same accounting as `files.rs` plus this table. Objects use `Namespace::Files`.
12. `GET /api/groups/{id}/files/{file}`: the ciphertext, with the same response headers as
    `api_download`.
13. `POST /api/groups/{id}/files/{file}?rev=N&key_version=V`: replace the body. A stale `V` is 409. If `rev` isn't the current `rev`,
    409 `{error, rev}` and nothing changes. On success `rev` + 1, `key_version` set to the
    group's current one, `updated_by`, `updated_at`, the old object deleted. Returns `{rev}`.
14. `POST /api/groups/{id}/files/{file}/delete` `{}`: the uploader or the owner.

Posts (`kind = 'board'` only, 404 for shared):

15. `POST /api/groups/{id}/posts` `{parent_id?, body_ct, key_version}`: `key_version` must be the
    current one (else 409). `parent_id`, when present, must be a topic in this group (else 400;
    replies don't nest). Returns `{id}`.
16. `GET /api/groups/{id}/posts`: topics newest first with `reply_count`; with `?topic=T`, that
    topic and its replies oldest first. `{posts:[{id, parent_id, key_version, author_id,
    author_handle, body_ct, created_at}]}`. At most 100, with `?before=<id>` for the next page.
17. `POST /api/groups/{id}/posts/{post}/delete` `{}`: the author or the owner.

**Account deletion:** in the delete-account flow in `account.rs`, delete the objects of
`group_files` in groups the member owns before the rows cascade.

**Tests** (`crates/web/tests/groups.rs`, using `tests/common`; members need a `data_pubkey`, set
it directly in the database): create and list; a non-member gets 404 on routes 4, 5, 6, 7, 8, 9, 10,
12, 15, 16; a member gets 403 on owner-only routes; adding someone without a key is refused; a
second add is 409; `keys` missing the current version is 400; removal with incomplete `rekey`
changes nothing, and complete `rekey` bumps `key_version` and removes all the leaver's key rows;
the removed member then gets 404; a file save with a stale `rev` is 409 and leaves the body alone;
a stale `key_version` on a post or upload is 409; a board rejects file routes and a shared group
rejects post routes; a member can read another's post, and only the author or owner can delete it.

**Done when:** `just check` and `just guard` pass. Don't commit.

### RS-41 — Mail bridge (hybrid) · C · M · needs RS-20, RS-10
`n3xu5d` gets `POST /internal/mail`: it accepts `{user_id, r2key-equivalent, ciphertext, meta
ciphertext}` signed with an ed25519 key held only by `email-gate` (a new secret), checks the
signature, a timestamp window and a nonce, and stores it in the `mail` namespace plus an index row.
`email-gate` (**JS, in the reference repo**) gets a **dual-write**: keep today's R2/D1 write and add
the signed POST. That's a change to the reference, so it lands as its own small commit there and
is **deployed only at cutover, by Nova**. The encryption still happens in `email-gate`;
`n3xu5d` only ever sees ciphertext.
**Done when:** a local test drives the reference `email-gate` handler (via the ref-server shim)
into a local `n3xu5d`; the stored blob decrypts with the test user's key; a bad signature, a
stale timestamp and a replayed nonce are all rejected.

**✅ Done 10-30 (C):**
- **The endpoint:** `POST /internal/mail` (`mail_bridge.rs`), on co-op tenants, on only with
  `[mail_bridge] public_key`. It verifies `n3xu5_auth::signed` (ed25519 over method, path, time,
  nonce and body hash, ±`max_skew` 300 s, nonce cache), answering one `401` for every refusal.
  It stores the binary ciphertext under `email-gate`'s own key (`<user_id>/<uuid v4>`) in the
  `mail` namespace, with the same `mail_objects` row.
- **Restart safety:** a key that's already stored answers `duplicate`, so a replay after a
  restart (which empties the nonce cache) can't add a copy.
- **Refused payloads:** plaintext bodies (no OpenPGP packet tag), mismatched key shapes and
  unknown users.
- **The key:** `n3x mail-bridge keygen --out <file>` writes the private JWK (mode 600) for
  `wrangler secret put MAIL_BRIDGE_KEY` and prints the `[mail_bridge]` public key. **Nova runs
  it**; keys aren't made in an assistant session.
- **The `email-gate` side is a patch, not a commit to the reference:**
  `deploy/email-gate-bridge.patch` (checked with `git apply --check` against `WebDev/n3xu5`,
  not applied). After the existing R2 and D1 write it POSTs the same ciphertext, signed, when
  `N3XU5D_MAIL_URL` and `MAIL_BRIDGE_KEY` are set. A failure only logs. **Nova applies and
  deploys it at cutover.**
- **Tests** (`tests/mail_bridge.rs`): replay, stale, future, forged and body-swapped requests
  refused; duplicates; key shapes; plaintext; unknown user; off unless configured. **End to end:**
  `scripts/mail-bridge-drive.mjs` runs the pinned reference `email-gate`, patched in a scratch
  copy, against a D1/R2 shim. It encrypts a message and POSTs it to a live in-process n3xu5d,
  and the stored blob and its metadata decrypt with the recipient's key.

**2026-11-07, RS-41 changed:** the cutover left D1 behind, so `email-gate` now asks signed `/internal/mail/rcpt` who an address belongs to and stores only through n3xu5d, no dual-write. Any active member's handle is an address, with no `crew_emails` row, so members receive but get no sending identity. A real message from Proton arrived and is stored as ciphertext. The patch is applied in `WebDev/n3xu5`, uncommitted. **Deploy that Worker with `-c wrangler.toml`:** without it wrangler picks the homepage's `wrangler.jsonc` at the repo root.

### RS-42 — Stalwart (end state) · C design → O build · M · needs RS-03 + a box with :25
`n3x stalwart sync` provisions accounts and pushes each user's `data_pubkey`/`pgp_pubkey` as
their encryption key via Stalwart's management API; webmail reads ciphertext over JMAP. Retires
Email Routing, `email-gate` and Resend/Brevo. The fallback, if RS-03 says no, is an
`n3xu5-mail-ingest` binary (`smtp-proto` + `mail-parser`) that mirrors `email-gate` exactly.

### RS-70 — Office: ArtCraft's apps on n3xu5, and co-editing upstream · C · design first · D-23

**Decision D-23** (`tasks/00-RESTACK.md`): ArtCraft's office apps replace the Nextcloud +
Collabora plan.

**Step 1, the survey, is done (10-30).** Findings and the design for steps 2–5 are in
`docs/design/OFFICE.md`:
- WordCraft, GridCraft and PdfCraft already have a `postMessage` host bridge (`?host=parent`),
  so the first slice needs no upstream change. DeckCraft has none.
- The bridge is same-origin only. The apps therefore run on their own locked-down origin
  (`office.<coop>`, no cookies, strict CSP) behind a small relay page of ours, so a
  third-party WebAssembly app never shares an origin with the member's session or keys.
- Each release ships a pinned web zip with `SHA256SUMS`. There's no CLA, and cross-app changes
  go through `craft-contrib` RFCs (a draft is in OFFICE.md §5).

**The first slice is built (10-30) and checked in a real browser:** the office tenant, the
relay, the pinned WordCraft, saving over a file, and `office.mjs`. **Deployed the same day** to
`office.n3xu5.art` for the beta site (DNS, Caddy with compression, the live config; see
`docs/TEST-DEPLOY.md`). Details are in OFFICE.md §6, including the `/auth/session` port this
work turned up.

Original order of work:
1. **Survey** (read-only): how WordCraft, GridCraft and DeckCraft's web builds load and save a
   document (file pickers, URLs, any storage API), their embedding story, release cadence and
   tags, and `craft-contrib`'s RFC process and any CLA.
2. **Serve the pinned web builds** from n3xu5d as static assets (like `static/js`), one route
   per app. Record versions and checksums; never track `main`.
3. **Open and save n3xu5 files.** Decrypt in the browser with the UDK (the files module's
   client), hand the bytes to the app, and re-encrypt and upload on save. The server only ever
   sees ciphertext. Where the apps lack a hook for this, that's the **first upstream
   contribution** (a host/embedding API), proposed as an RFC.
4. **Shared documents:** group-key encrypted files (files-explorer spec round 6), using the
   apps' own comments and tracked changes for asynchronous review.
5. **End-to-end-encrypted live co-editing, upstream.** An RFC in `storytold/craft-contrib` for a
   shared sync layer: each app's command registry emits ops, ops are encrypted with the
   document's group key, a relay (n3xu5) forwards ciphertext only, and a CRDT or operational-transform layer
   merges. It fits `docs/design/TIME.md` §6's object model (signed, content-addressed,
   mergeable). Build it with them, not as a fork.

**Done when** (first slice): a member opens a DOCX from `/files` in WordCraft in the browser,
edits, and saves, and the server's copy is still ciphertext that decrypts to the edited
document.

## Phase 4 — data

### RS-50 — `n3x import` / `n3x export` · O · M · needs RS-11, RS-13 · **✅ 11-04 by C** (import; member export; instance export = the backup archive)

**Built and checked (C, 2026-11-04):**
- `n3x import d1 --db <new n3xu5.db> --dump <wrangler d1 export>`: SQLite loads the dump into a
  staging database; each table both schemas have is copied with the columns both have (ours get
  defaults; reference-only columns are dropped and listed); reference-only tables (chat, SAVUG)
  and transient ones (sessions, PGP challenges, SSO tickets, OIDC codes and tokens) are skipped
  and listed; autoincrement counters carried over; foreign keys checked at commit; integrity
  checked after. Refuses a database that already has members. **The dump is authoritative per
  table:** rows our migrations seeded (default projects, groups) are replaced by the dump's.
- `n3x import r2 --data-dir <dir> --from <dump>`: one folder per bucket (`n3xu5-mail`,
  `n3xu5-pages`, `n3xu5-files`, as `rclone copy` writes them) into `<dir>/objects`; paths that
  aren't valid keys and symlinks are refused and listed, never written.
- `n3x import check --db … --data-dir …`: every object the database refers to exists; exits 1
  and lists what's missing otherwise.
- Tests: `crates/db/tests/import.rs` against a **real-format** fixture made with `wrangler d1
  export` (`crates/db/tests/fixtures/d1-export.sql`: multi-line quoted values, the old session
  `label` column, a chat table); `crates/store/tests/import.rs` (buckets, a planted symlink).
  End to end with the binary: full import → 0 missing; two buckets left out → both named, exit 1.

**Export (C, 2026-11-04):**
- **Members:** `/account/export` (account page, after a recent sign-in) streams one `.tar`:
  README.txt (each format, and exactly how a passphrase opens the encrypted parts offline),
  account.json (settings and the member's locked keys), files and mail as stored, pages,
  calendar, forum, crew-board posts, tickets. Left out: the password hash, sealed TOTP secrets,
  the key verifier. Tests: `crates/web/tests/export.rs` (contents, only the member's own mail, a
  recent sign-in required, the archive read back header by header).
- **The instance:** the backup archive *is* the instance export (`deploy/n3xu5d-backup.sh`:
  database, objects, keys, config, age-encrypted) and `deploy/n3xu5d-restore.sh` restores it
  onto a fresh box, proven 11-04. A separate `n3x export` would duplicate it, so there isn't one.

**Not yet:** a tool that opens a member export offline with the passphrase (the README
documents the steps; `n3x open-export` would do them, in Rust, for people who'd rather not);
importing a member export into another instance; a run against a real export of the live data
(RS-51, Nova-gated).

These are a product feature (north star: unkillable), not migration glue. `n3x export <tenant>`
→ one encrypted archive; `n3x import` of that archive onto an empty instance must pass the
tenant's scenarios.
`n3x import d1 <export.sql>` loads a `wrangler d1 export` dump into the baseline schema (skipping
excluded tables and reporting row counts per table). `n3x import r2 <dir>` loads a bucket dump into
the store namespaces. Tests use a synthetic export generated from the ref-server's seeded DB.

### RS-51 — Freeze and export the live data · N + C · S · needs RS-50
Nova freezes the live site (or accepts the snapshot time). Claude runs `wrangler d1 export
--remote` (read-only; it works from agent sessions per `DevOps/AGENTS.md`) and an R2 dump,
into an encrypted location that is never the repo. Claude imports and runs every scenario
against the imported DB, then Nova logs in as herself and reads her mail.
**Secrets don't migrate.** `wrangler secret` values can't be read back. Every secret listed for
these workers in `DevOps/SECRETS-MAP.md` gets **regenerated** on Box M. That includes the OIDC
signing key: relying parties re-fetch `/oidc/jwks.json`, so a new key is fine, but any session or
token signed under the old one dies at cutover. Expected, and nobody's using it yet.

## Phase 5 — infra (nothing here runs before Nova says so)

### RS-60 — Order Box M · N · S · needs D-3
XMR. :25 isn't required during the hybrid phase, but ask about it in and out before paying: the
answer decides when RS-42 can happen.

### RS-61 — Provisioning runbook · C writes, N runs · M · needs RS-60
Same pattern as `tasks/2026-10-chat-infra/RUNBOOK.md`: users, ssh hardening (and the root-vs-`nova`
problem on Box I — fix it there too), ufw, Caddy, systemd units for `n3xu5d` (+ staging) and
Stalwart, rustic schedule. Each step has a verify command.

### RS-62 — Backups proven · N + C · S · needs RS-61
rustic to the D-14 target, then a **restore test** that restores the DB plus one file and opens
them. Recorded the way F5's `.restore-test-pass` is. Unproven backups don't count.

### RS-63 — DNS / registrar · N · S · deferred during the hybrid phase (D-4, D-5)
Persona domains first, `n3xu5.art` last. Lower TTLs a week before cutover.

### RS-64 — Cutover · N-gated · ✅ 2026-11-06, `n3xu5.art` serves n3xu5d (docs/RUNBOOK-cutover.md)

**2026-11-06, Nova:** nothing on the old site or beta needs preserving, so `deploy/cutover.sh` now starts
from beta's database and imports nothing (`START=old` keeps the import). Public pages stay by request,
granted at `/admin/upgrades` and moderated by hand; the abuse-image service waits for funding (no
self-serve option, PLAN 2.2). Site checks in the deploy scripts now read the domain from the box's config.
Point DNS at Box M (**DNS-only, no proxy**); deploy the RS-41 `email-gate` dual-write; repoint
Forsyth Zines `IDP_BASE` (their own repos; do not disturb
their uncommitted work); watch logs; keep the Cloudflare deploy dormant (not deleted) for a
rollback window Nova picks. Cloudflare then shrinks to DNS + Email Routing + `email-gate` until
RS-42; Resend/Brevo stay until then.

---

## Member sites for WebCraft (D-53, `docs/design/MEMBER-SITES.md`, 2026-11-28)

The spec is `docs/design/MEMBER-SITES.md`; section numbers below are its. Order: 118, 119 and 120
in any order, then 121 and 122, then 123, then 124. Nothing here deploys before 124, in a
Wednesday window with Nova's go.

### RS-118 — the site rules in `crates/core` · O · S · brief (C, 2026-11-28)
Change `crates/core` only: a new `src/sites.rs` and its `pub mod` line. No IO, no async; it must
build for wasm32 (`just wasm`).

1. `SiteName::parse(&str)`: §2's rules (lowercase `a-z 0-9 -`, 1–32), refusing `media` and names
   starting or ending with `-`.
2. `SitePath::parse(&str)`: §6's path rules, refusing a path that isn't already NFC
   (`unicode-normalization`, already in `[workspace.dependencies]`; add it to `crates/core`'s own
   `Cargo.toml` with `workspace = true` and check it builds for wasm32). Refuse `_n3xu5/` and
   everything under it.
3. `content_type(&SitePath) -> Option<&'static str>`: §6's list, lowercase extension, one table.
4. `Manifest { files: Vec<ManifestFile { path, sha256: [u8; 32], size: u64 }> }` with
   `check(limits) -> Result<Totals, ManifestError>`: duplicate paths, more than `max_files`, a file
   over `max_file`, an unknown type (naming the path). `ManifestError` displays one plain sentence.
5. `lookup(&Manifest, Option<&Manifest>, request_path) -> Lookup` as §6's lookup, the second
   manifest being a draft's review layer (§6, amended 11-30), looked in first (`File(i)`, `Redirect(String)`,
   `NotFound404(Option<i>)`).
6. `check_note(bytes, known_versions) -> Result<Vec<String>, NoteError>`: §8's three checks, the
   upload ids it names returned for the caller to verify. Use `serde_json` (already in the
   workspace).

Unit tests for each refusal and each lookup case in §6, including `/a` → `a.html` and the `308`.
**Don't:** add crates; touch any other crate; touch `tasks/`.
**Done when:** `scripts/gate.sh` prints `GATE PASS`.

### RS-119 — the sites migration, store namespace and quota · C · C · brief (C, 2026-11-28)
Migration `0033_sites.sql` with §7's eight tables (`site_files` with its `layer` column, §6
amended 11-30), foreign keys `ON DELETE CASCADE` from `sites`,
and indexes for the lookups §5 makes (live host by handle and name, draft by `secret_hash`, notes
by site and id). A `sites` namespace in `crates/store` (`keys::site_blob(site, sha256)`). Quota:
the host's used bytes add `site_blobs` and `site_uploads` sums, through the same function the
drive's quota check uses, so one quota stays one number. The blob sweep goes in `purge.rs`.
`safety::held` takes a site. Tests: cascade on site delete, quota counts a blob once across two
versions, the sweep keeps blobs a live or past version names.
**Done when:** gate passes and a migration test opens a copy of the 0032 schema and runs 0033.

### RS-120 — site scopes and the `SiteToken` extractor · C · C · brief (C, 2026-11-28)
§4. In the authorize step: parse `site:<id>` and `site:pick`, refuse `invalid_scope` for a person
not on the site, refuse more than one site scope. `site:pick` shows a page listing the person's
sites (and New site when §10 allows), and the token gets the chosen `site:<id>`; the token
response's `scope` says so. In `crates/web`: a `SiteToken` extractor doing §4's checks in that
order, with that `401` and those `403`s, reading the role live. A session cookie on a token route
is refused; the extractor never looks at cookies. Tests in `crates/web/tests/oidc.rs` and a new
`tests/sites.rs`: wrong site, expired token, removed person, disabled member, held site `451`,
a `jmap` token refused, a session cookie refused, `site:pick` returning the chosen id.
**Done when:** gate passes.

### RS-121 — the publishing API (§5.1) · S · C · brief (C, 2026-11-28)
**After RS-118 to RS-120.** Storage as RS-119 built it (MEMBER-SITES §7): a blob's object key
comes from `keys::site_blob` and goes in `site_blobs.store_key`; deleting is rows only (the
triggers and `purge::sweep_sites` remove objects); quota is `files::used`.
`crates/web/src/apps/sites.rs` (new) with §5.1's routes behind
`SiteToken`, replies through `util::json` and errors through `ApiError` (D-43). Blob `PUT`
follows RS-111's pattern exactly (refuse on `Content-Length` before reading, one in flight per
quota owner, `disk::refuse`), hashing as it writes and deleting on a mismatch. `finish` makes the
secret with the same random source as sessions and stores only its SHA-256. `golive` only
inserts a request and mails owners; **no code in this file writes `sites.live_version`** (a test
greps for it). `drafts` takes the optional `review` list and uploads are fetched by key (§5.1, amended 11-30).
Tests: a two-version upload sends only the changed blob; a review layer's shared blobs are asked
for once; a wrong hash keeps
nothing; quota full refuses before reading; `finish` refused with a blob missing; `golive`
leaves the live version unchanged; a newer request supersedes an older one; notes paging.
**Stop and report** if a route needs a crate or a change to `SiteToken`.
**Done when:** gate passes, and `cargo nextest run -p n3xu5-web sites` passes.

### RS-122 — the draft and live hosts, notes intake, `/tls/ask` · S · C · brief (C, 2026-11-28)
**After RS-121.** Route hosts in the same place `user_pages::serve` is chosen: two labels under a
`user_pages` tenant is a live site (`<name>.<handle>`), `<secret>.drafts.<tenant>` a draft. Serve
with `sites::lookup` (a draft with its review layer, a live site without), streaming from the store with Range as RS-112, and §6's headers (a test
checks each). The draft host's `/_n3xu5/uploads` (answers `{"key": …}`) and `/_n3xu5/notes` (answers
`{"ok": true}`) as §5.2 and §8, ignoring `X-Review-Key`, with the
`Origin` check, `RL_MSG` per IP, the per-draft caps, and the doorbell mail. `/tls/ask` answers
only on a loopback `Host` and only for a live, unheld site. Held sites `451` on both hosts.
**Done when:** gate passes, and a test serves a three-file version on both hosts, posts a note with
an upload, and reads both back through §5.1.

### RS-123 — the person's pages and the approval gate (§5.3, §9) · C · C · brief (C, 2026-11-28)
**After RS-121.** `/sites`, `/sites/{id}`, invitations, people, delete, and the approval page with
its change summary. The approval `POST` is the **only** writer of `sites.live_version`: session
cookie, `origin_ok`, owner now, `auth_time` under 600 s (otherwise the `max_age=600` round trip),
`amr` holding `mfa` when the site asks for it; records §7's fields and mails every owner. Restore
is the same handler. Pages work without JavaScript (house rule). Tests: an editor refused, a
stale sign-in bounced, a bearer token refused, a declined request leaves the site as it was,
restore puts the old version back in one update.
**Done when:** gate passes, and the pages are checked in a browser against a local n3xu5d with a
seeded session (`~/DevOps/WORKFLOW.md` §6).

### RS-124 — sites in production · C prepares, N runs · S · brief (C, 2026-11-28)
**After RS-118 to RS-123, and Nova's answer on MEMBER-SITES §13 question 1.** Runbook lines in
`docs/RUNBOOK-weekly-deploy.md`, each with its own check and undo:
1. check no live member holds the handle `drafts`, then ship the build that reserves it;
2. Caddy: the `*.drafts.n3xu5.art` wildcard (DNS-01, the token Caddy already has), and on-demand
   TLS for `*.*.n3xu5.art` asking `/tls/ask`; tried on the test deploy first, with Caddy put back
   by itself if it doesn't answer, as `deploy/member-sites.sh go` does;
3. DNS: `*.drafts` and `*.*` A records, DNS-only (never proxied);
4. `n3x oidc client add --id webcraft --label "WebCraft" --redirect http://127.0.0.1/callback
   --public --first-party`;
5. the SLIM.md line for on-demand TLS (standard: custom domains).
**Done when:** a test site's draft and live address answer on the box, and Nova has said go for
each step.

## Upstream sign-in (D-49, `docs/design/UPSTREAM-SIGNIN.md`, 2026-12-02)

The spec is `docs/design/UPSTREAM-SIGNIN.md`; section numbers below are its. Order: 125, then 126,
then 127 and 128 in either order, then 129. Every file here is under WORKFLOW §3 (sign-in), so the
strongest model writes or reads every line. Nothing deploys before 129, in a Wednesday window with
Nova's go.

### RS-125 — the migration, `[[upstream]]` config, `first_factor` and `amr` · C · C · brief (C, 2026-12-02)
§4 and §2. One migration (the next free number) with `upstream_links` (with `UNIQUE (user_id,
provider)` and `subject_key UNIQUE`), `upstream_logins`, and `idp_sessions.first_factor TEXT NOT
NULL DEFAULT 'pwd'`. `config.rs`: `upstream: Vec<Upstream>` with §2's fields and start-up checks
(slug, `https` issuer except loopback and `.test` in test mode, readable secret file, unique ids).
`upstream::subject_key(label_key, issuer, subject)` as §4. `oidc.rs`'s `amr()` takes the session's
first factor (`pwd` or `fed`) and keeps the factor values after it.
Tests: config refusals, one per check; `subject_key` stable and issuer-sensitive; `amr` for
`fed` with and without a factor; `'!'` never verifies with the split on and off; the migration
runs on a copy of the previous schema.
**Don't:** add routes yet. **Done when:** gate passes.

### RS-126 — `upstream.rs`: start, callback, signing in · C · C · brief (C, 2026-12-02)
**After RS-125.** §3 exactly, in a new `crates/web/src/upstream.rs` mounted on the IdP tenant.
`oidc` through `n3xu5-oidc-rp`'s `Rp` (discover, begin, finish) with the provider's client
secret; `github` through `reqwest` (token exchange, then `GET /user`, `id` only). A linked
subject reaches the same post-password step as `/login`: factor it into one function both call,
rather than copying it. The session gets `first_factor = 'fed'`, and `last_used_at` is set. The
unlinked page as §3.5, with no handle shown. `Bucket::Auth` on both routes. Add `upstream.rs` to
WORKFLOW §3.
Tests in a new `tests/upstream.rs`, with a second `AppState` as the `oidc` upstream and a stand-in
GitHub (`std::net`): a linked account signs in; a factor sends it to `/verify`; crew without a
factor lands in enrol-only; wrong or missing `state` cookie, reused `state`, expired row, wrong
`nonce`, wrong `iss`, wrong `aud` all refused; a disabled account refused; the unlinked page
names no one; no token, code or subject in any log line or error page (capture the log); the ID
token n3xu5 then issues carries `amr: ["fed"]`.
**Done when:** gate passes.

### RS-127 — making an account through a provider · S · C (line by line) · brief (C, 2026-12-02)
**After RS-126.** §5. From the unlinked page, "Make a new n3xu5 account" holds the subject in
its `upstream_logins` row (15 minutes) and shows the join form without password fields, reusing
`join.rs`'s handle checks and open sign-up's cap (`open_register`'s rules, not a copy of them).
The account gets `pass_hash = '!'`, `auth_v = 1`, no salt, `joined_open = 1`, and its link.
Nothing from the provider is filled in. The welcome page gains "Your other devices" (save a
recovery phrase, or add a n3xu5 password, or later), using `udk.mjs`'s existing actions.
Tests: the account is made and signed in; open sign-up off hides the choice and refuses the
POST; the per-hour cap applies; an expired hold is refused; `/login/salt` answers for the new
handle exactly as for nobody; a second join with the same subject is refused.
**Don't:** touch `udk.mjs`'s crypto. **Done when:** gate passes and C has read every line.

### RS-128 — linking, unlinking, buttons, privacy, orphans · S · C (line by line) · brief (C, 2026-12-02)
**After RS-126.** §6 on the IdP's security page: link (a sign-in under 10 minutes old, otherwise
sign in again first), the list with §6's warning text, unlink with §6's refusal. The sign-in
page's "Or sign in with …" links, one per configured provider, working with JavaScript off. The
privacy page's paragraph from §8. Setting a first password for a `'!'` account (§9: a sign-in
under 10 minutes old). `n3x upstream orphans`: accounts whose only way in is a given provider.
Tests: link and unlink; linking a subject already linked elsewhere names no handle; unlinking
the last way in refused; a stale session asked to sign in again; the buttons render with no
script; orphans listed.
**Done when:** gate passes and C has read every line.

### RS-129 — upstream sign-in in production · C prepares, N runs · S · brief (C, 2026-12-02)
**After RS-125 to RS-128.** §11: a runbook section in `docs/RUNBOOK-weekly-deploy.md`, a
Nova's Steps row per provider (GitHub, GitLab, Google) with the exact registration values, the
`SECRETS-MAP.md` line, and the SLIM.md line (standard: GitHub OAuth).
**Done when:** each provider signs a throwaway account up, in and out on the box, with Nova's go
for each step.

### RS-134 — member sites can't be used to flood owners or fill the disk · S · C · brief (C, 2026-12-02)
**Before row 50's freeze (Tue 12-08).** From `docs/audit-2026-12-02.md`, each confirmed by C. Files:
`crates/web/src/apps/sites.rs`, `site_hosts.rs`, `site_pages.rs`, `files.rs` (`used` only),
`mail_send.rs` (one line), their tests. No migration, nothing under WORKFLOW §3.
1. **`golive` (#4, `sites.rs:749`).** Refuse (429, a plain sentence) a second request for the same
   site within 10 minutes of the last one (`site_golive.asked_at`), and mail owners only when the
   `SendSite` bucket allows (`state.limiters().await.allow(Bucket::SendSite, "site")`); the request
   is still recorded when the mail can't go, as today.
2. **Notes (#3, `site_hosts.rs` `intake_note`).** `crate::disk::refuse(state, body.len())` before
   storing, as `intake_upload` does; count the notes' bytes in `files::used`
   (`SUM(LENGTH(text))` of the site's notes, joined on `sites.host_user`) and refuse a note that
   would take the host over quota, with the upload path's sentence.
3. **Keep-alive (#8, `touch`, `site_hosts.rs:504`).** Anonymous notes and uploads no longer push
   `expires_at` out; only an owner's or editor's action does (find the callers; the doc comment
   says what's true after).
4. **Text (#9).** Reviewer `name` cut to 100 characters where it's shown (`site_pages.rs:485`); a
   draft `label` with a control character (`char::is_control`) is refused (`sites.rs:310`).
5. **Relay text (#10, `mail_send.rs:872`).** Log the relay's detail with `tracing::warn!` and
   return "the mail relay refused this message".
**Tests:** one per item, beside the area's existing tests. **Done when:** `scripts/gate.sh` passes
and each test fails without its change.

### RS-135 — JMAP holds what it says it holds · S · C · brief (C, 2026-12-02)
From the audit (#5), `crates/web/src/jmap/`. (1) Enforce `maxConcurrentRequests` per account with a
`tokio::sync::Semaphore` kept in state (busy: JMAP's `limit` error, `"limit": "maxConcurrentRequests"`).
(2) `Email/get`: a total byte cap per response (16 MiB of body values and blobs), after which the
remaining ids are refused with `requestTooLarge`. (3) Blob downloads streamed from the store
(`get_stream` exists) instead of built whole. A test per item.

### RS-136 — a live member site costs one read per version · S · C · brief (C, 2026-12-02)
From the audit (#6, `site_hosts.rs:295`). Cache a version's manifest (path to sha256 and size) in
memory by version id, bounded (LRU of 256), dropped when a version's state changes; and a generous
per-IP bucket on live-site GETs. Tests: a second GET runs no query, a version change is seen at once.

### RS-137 — members can delete site versions, and the machine has a bound · S · C · brief (C, 2026-12-03)
**Decided** in `docs/design/MEMBER-SITES.md` §7 ("What members keep"). Files: `crates/web/src/apps/site_pages.rs`
(the delete button, its confirmation and handler, beside the site delete at `delete`), `sites.rs` (`new_draft`:
the 200 cap and `disk::refuse`), `files.rs` (`used`: + 256 bytes per `site_files` row of the host's sites),
`purge.rs` (unclaimed uploads older than a day), the site page template, tests. **No migration:** check that
deleting a `site_versions` row removes its `site_files`, notes and uploads (foreign keys or explicit deletes in one
transaction) and that `purge::sweep_sites` then frees unreferenced blobs; if a migration turns out to be needed,
stop and say so. Refuse deleting the live version and anything `safety::site_held`. The form passes `origin_ok`
like the site's other forms. **Tests:** delete frees what only that version named and keeps what the live version
shares; live and held are refused; the 201st draft is refused; rows count in `used`; a day-old unclaimed upload goes.
**Done when:** the gate passes. Accessibility: the button and the confirmation work by keyboard with plain labels.

### RS-131 — the desktop app's calendar · O · C · brief (C, 2026-12-03)
**What a member gets:** a Calendar tab beside Files and Mail in `bins/n3xu5-app`: their events from now on,
each with its time, title, project and their RSVP, and buttons to answer going, maybe or no.
**Files:** `crates/member/src/lib.rs` (two methods on `Unlocked`, beside `files()`/`mail()`), `bins/n3xu5-app/src/main.rs`
(a third `Tab`, its view and messages, following how `Tab::Mail` loads and shows), their tests. Nothing else.
1. `Unlocked::events()` → `GET /api/cal/events` with the member's bearer token (the existing `get_json`), mapped to a
   small `EventEntry { id, title, starts_at, ends_at, project, visibility, my_rsvp }`. Read the field names from
   `crates/web/src/apps/calendar.rs` `api_events` (it returns `SELECT *` rows); don't guess.
2. `Unlocked::rsvp(event_id, stance)` → `POST /api/cal/action` with `{"action":"rsvp","event_id":…,"stance":"going"|"maybe"|"no"}`
   (read `api_action` for the exact body and answer).
3. The tab: loads when first opened and on a Refresh button, like Mail; times shown in the computer's local time;
   an error shows as the existing error line. No creating or editing events yet.
**Tests:** `crates/member` tests for both calls against the test server, as the existing `files`/`mail` tests do;
the app builds. **Done when:** `scripts/gate.sh` passes. Nothing under WORKFLOW §3 (no crypto: calendar rows are
plain on the server, as the web calendar shows them).

### RS-132 — the desktop app's forum tab, step 1 · O · C · brief (C, 2026-12-03)
**Decided** in `docs/design/CLIENT-AND-TOOLS.md` §4 ("The forum tab"): the app reaches the forum through
Lemmy's own API, which isn't exposed yet. Step 1 only: a fourth `Tab::Forum` in `bins/n3xu5-app/src/main.rs`
with one sentence ("The forum opens in your browser.") and an "Open the forum" button that opens
`https://forum.<site>` in the system browser the way sign-in opens its page (find that call; derive the
host from `Endpoints`, don't hard-code it). Nothing else. **Done when:** the gate passes and the tab is
reachable by keyboard like the others. Steps 2-3 (exposing `/api/v4` in a window, then reading and posting)
are briefed when step 2 is live.

### RS-140 — D-54's short days survive a restart · O · C · brief (C, 2026-12-03)
**What it fixes:** the fair share's record of which days ran short (`Share.short_days`, `Share.last_alert` in
`crates/web/src/ratelimit.rs`) lives in memory, so the weekly restart forgets it and the 3-of-7 relay-plan
alert (D-54) rarely fires. Queue row 63.
**Files:** `crates/web/src/ratelimit.rs`, `crates/web/src/apps/mail_send.rs` (`note_send` only),
`crates/web/src/state.rs` (one call at start), their tests. Nothing else. No migration.
1. `Limiters::short_record(&self) -> (Vec<i64>, Option<i64>)` and `Limiters::restore_short(&self, days: Vec<i64>,
   last_alert: Option<i64>)` (keep only days within `SHORT_WINDOW` of the newest).
2. The file: `<data_dir>/mail-short-days.json`, `{"short_days":[…],"last_alert":n|null}`. Written by `note_send`
   only when `short_days` or `last_alert` changed (have `share_record` say so, or compare before/after), atomically:
   write `…json.tmp`, then rename. Read once where `AppState::build` makes the limiters; a missing or unreadable
   file is an empty record (log one line without its contents). Skip both in `test_mode`.
3. Nothing about members goes in the file: day numbers only.
**Tests:** a record written and read back gives the same days and alert; a missing or corrupt file starts empty;
`test_mode` writes nothing. **Done when:** `scripts/gate.sh` passes.

### RS-141 — one game core for many seats, maps and phases (MAP-GAMES step 1) · S · C (every line) · brief (C, 2026-12-03)
**Why:** `docs/design/MAP-GAMES.md` §1. Conquest and the deck-builder need maps, 2-6 seats, phases and hidden
hands; today `crates/board` is two sides on a grid. This step adds the general types and moves every existing
game onto them **with its tests unchanged**. No new game, no web change beyond compiling.
**The types (fixed here; don't redesign them):**
- `seat.rs`: `pub struct Seat(pub u8)`, `pub const MAX_SEATS: u8 = 6`. `impl From<Side> for Seat` (First → 0,
  Second → 1) and `Seat::side(self) -> Option<Side>`. `pub struct Placing(Vec<Vec<Seat>>)`: groups best first,
  a group of more than one is a tie. `Placing::win(Seat, Seat)`, `Placing::draw(Seat, Seat)`,
  `Placing::from_outcome(Outcome)` (two seats), `Placing::pairwise(&self) -> Vec<(Seat, Seat, f64)>` (each pair
  once, the first seat's score: 1, 0.5 or 0; GAME-RATINGS.md §3).
- `graph.rs`: `pub struct Node(pub u32)`; `pub struct Graph` with node names, a sorted adjacency list, named
  regions (each a list of nodes), and `shape: Option<Shape>`. `Graph::grid(Shape)` (nodes are the shape's cells
  in order, no edges needed: grid games keep using `Shape::offset`), `Graph::parse(&str) -> Result<Graph,
  GraphError>` for a plain text map (`node <name>`, `edge <a> <b>`, `region <name> <node>…`; `#` comments), with
  caps (512 nodes, 4,096 edges, 64 regions, names 1-32 of `[A-Za-z0-9_-]`) refusing anything else (hostile input,
  never panic), and `neighbours`, `region_of`, `nodes`, `name`, `shape`.
- `play.rs`: the one trait every game implements, replacing `arena::Contest`:
  `pub trait Play: Clone + Send { type Action: Clone + Send; type View; fn seats(&self) -> u8; fn to_act(&self)
  -> Option<Seat>; fn legal(&self) -> Vec<Self::Action>; fn apply(&mut self, a: &Self::Action) -> Result<(),
  Illegal>; fn view(&self, seat: Seat) -> Self::View; fn placing(&self) -> Option<Placing>; fn engine_action(&self,
  depth: u32, budget: u32) -> Option<Self::Action>; }`. Phases need no trait support: a game's `Action` carries its
  own `EndPhase` (as `deck::Action` already does). `View` for the open games is the game itself (`Self`).
- `Rng::die(&mut self, sides: u32) -> u32` (1..=sides), beside `below`.
**Moving the games:** checkers (`Game`), the placing games (`PlaceGame`) and Collection Deck (`deck::Game`)
implement `Play` (their existing methods stay; `Play` calls them). `arena.rs` runs any `Play` and reads results
from `placing()`; `elo.rs` gains `update_placing(&mut ratings, &Placing, k)` built on `pairwise()` and the
existing `update`. `arena::Contest` goes. Web code (`crates/web/src/apps/{games,place,collection}.rs`) changes
only where it named `Contest`.
**Tests:** every existing test in `crates/board` and `crates/web/tests` passes **unchanged** (that is the check
that behaviour didn't move); new unit tests for `Graph::parse` (good map, each cap, bad names, an edge to an
unknown node), `Placing::pairwise` (2 seats, a 3-seat tie), `Seat`/`Side` round trip, and one arena run over
each game through `Play`. **Done when:** `scripts/gate.sh` passes, and `examples/arena.rs` gives the same report
for the same seed as before.

### RS-142 — tic-tac-toe and gomoku at `/games/tictactoe` and `/games/gomoku` · O · C · brief (C, 2026-12-03)
**What a member gets:** two more placing games on `/games`, against the computer or a friend beside them, the
same way four-in-a-row and reversi play (`docs/design/PLACING-GAMES.md`). After RS-141.
**Files:** `crates/board/src/place.rs` (one constructor), `crates/web/src/apps/place.rs` (two `Kind`s and their
handlers), `crates/web/src/apps/games.rs` (two routes, two links on the hub), their tests, `docs/ROUTES-RS.md`
(regenerate with `node scripts/routes-rust.mjs --write`). Nothing else.
1. `PlaceRules::gomoku()`: shape `[15, 15]`, no gravity, `line: Some(5)` (five or more wins, which is how
   `line_through(..) >= line` already counts: freestyle gomoku), no flips, empty start. `tic_tac_toe()` exists.
2. `Kind::TicTacToe` and `Kind::Gomoku` in the web module, served like `Kind::Four` (same page, same link
   format for the moves, same "against the computer / a friend" choice). Hub links: "tic-tac-toe — three in a
   line, against the computer or a friend" and "gomoku — five in a line on a big board, against the computer or a
   friend", in the hub's existing style.
3. The computer on gomoku must answer within the time four-in-a-row does: if the existing search at its usual
   depth is too slow on 15×15 (time it in a test with a budget), lower the depth for gomoku only via the existing
   depth/budget parameters, and say what you chose. Don't change the search.
**Tests:** a tic-tac-toe game to a win and to a draw; gomoku: five in a row wins, six in a row also wins; both
pages answer 200 with the board; a move link replays. **Done when:** `scripts/gate.sh` passes. Accessibility: the
board is the same markup as four-in-a-row's (cells are links with names), so nothing new.

### RS-143 — Conquest against the computer (MAP-GAMES step 2) · S · C · brief (C, 2026-12-03)
**The rules are `docs/design/CONQUEST.md`: implement them as written.** After RS-141 (the game core it stands on).
**Files:** `crates/board/src/conquest.rs` (the game, implementing `Play`), `crates/board/maps/ring.txt` and
`isles.txt` (made to §2's counts, in `Graph::parse`'s format, embedded with `include_str!`), `crates/board/src/seat.rs`
(`Placing::ranked`, §5), `crates/board/src/arena.rs` only if the arena needs a seat count beyond two to run it
(say so; two-seat Conquest in the arena is enough for now), `crates/web/src/apps/conquest.rs` (the page, §9),
`crates/web/src/apps/games.rs` (route and hub link), tests, `docs/ROUTES-RS.md` (regenerate).
- Setup, reinforce, attack, move and the end exactly as §3-§5; dice only from the game's `Rng`; actions as §7;
  the link encodes seed, map and actions and replay refuses illegal actions.
- The greedy computer of §6, deterministic from the seed.
**Tests:** setup is a pure function of the seed; reinforcement counts (with and without a region bonus); one
attack's dice comparison table (3 vs 2, 1 vs 1, ties to the defender); taking a territory moves `dice` troops;
a move needs a connected path of your own; conquest and the round limit each produce the right `Placing`;
replaying a link gives the same state; an illegal action in a link is refused; a full computer-vs-computer game
ends within the round limit for both maps; the page answers 200 and lists every territory.
**Done when:** `scripts/gate.sh` passes. Non-test code doesn't panic on any link (hostile input).

### RS-144 — Commons, the deck-builder, against the computer (MAP-GAMES step 4) · S · C · brief (C, 2026-12-03)
**The rules are `docs/design/DECKBUILDER.md`: implement them as written.** Stands on RS-141's core and follows
Conquest's shape (`crates/board/src/conquest.rs`, `crates/web/src/apps/conquest.rs`): read both first.
**Files:** `crates/board/src/commons.rs` (cards as a table of §2, effects as §3's steps run by one interpreter,
the turn of §4, the end and placing of §5, `Play` with a per-seat `View` that hides other seats' hands and draw
piles, the computer of §6, the link of §7), `crates/web/src/apps/commons.rs` (the page of §8),
`crates/web/src/apps/{games.rs,mod.rs}` (route and hub link), tests, `docs/ROUTES-RS.md` (regenerate).
**Tests:** the starting deck and first hand from a seed; each effect step on its own; an action spends an action
and a hire spends labour; shuffling only when the draw pile is empty; the end on three empty piles and on the
Charter pile; goodwill counted from every card a seat owns; the `View` of seat 0 shows no card of seat 1's hand;
link replay and an illegal action refused; a full computer-vs-computer game ends with 2, 3 and 4 seats; the page
answers 200 and names every card in the hand in words.
**Done when:** `scripts/gate.sh` passes; non-test code doesn't panic on any link. Report the arena's result for
the §6 computer against itself and against `random` over 200 seeds (it's the first balance data).

### RS-145 — one sharing model: `shares`, `access::can`, every reader moved · C, then S · C (every line) · brief (C, 2026-12-16)
**The design is `docs/design/SHARING.md` (D-57): build it as written.** Queue row 70. After row 51 (the 12-16 record);
the migration ships in a Wednesday window with Nova's go (AGENTS.md rule 3).
**Files:** a new migration in `crates/db/migrations/`; a new `crates/web/src/access.rs`; then the readers:
`crates/web/src/apps/calendar.rs`, `crates/web/src/user_pages.rs`, `crates/web/src/apps/account.rs` (pages),
`crates/web/src/apps/site_pages.rs` and `site_hosts.rs`, `crates/web/src/mcp.rs`, the purge sweep; their tests.
1. **Migration (C writes; WORKFLOW §3):** `shares` as SHARING §3.2, its indexes, the delete triggers of §3.4 (every
   object table, `users`, `groups`), and the §8 backfill. Drops nothing. A test on a fixture shaped like production
   proves every object visible to every member before is visible after, except §1's listed fixes.
2. **`access.rs` (C):** `can(db, caller, obj, need)` and the list predicate it exports (§3.5), with a property test
   that a list and single reads agree for random shares, containers and callers. Strangers get 404 (§2.3 rule 3).
3. **Readers (S; C reads every line):** calendar (the five checks named in §1 finding 1, both feeds, RSVP, the
   single `.ics`), pages (new pages private, "Publish" adds the `anyone` share behind `may_publish`), sites and
   drafts (`link`/`close` become relink/revoke), the MCP connector (drop its `crew` mapping). Emit iCalendar
   `CLASS` (§6). Nothing outside `access.rs` reads `shares`.
4. **The share sheet (S; C reviews):** one form for every type, works without JavaScript; widening confirms,
   narrowing doesn't (§2.3 rule 2); links shown once, with label and expiry (§4.1).
5. **Drive link shares (C; cryptography):** §4.3, key in the fragment.
6. **The drop migration (C):** a window after step 1 has been live a week.
**Done when:** SHARING §10's "Done when" holds and `scripts/gate.sh full` passes at each step.

## Parallelism map

- After RS-01: RS-02 (C), RS-11, RS-13 and RS-21 (O) are all independent. RS-03 runs whenever.
- RS-10, RS-12, RS-14 and RS-15 can follow in parallel.
- Each area port in Phase 2 (and RS-36) is independent once RS-20 lands; run them two or three at a time
  in separate worktrees (watch free-tier rate limits — parallel `opencode run` stalled in testing
  on 2026-10-23).
