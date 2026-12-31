# One way to do each thing: the slimming ledger (2026-11-12)

Nova, 2026-11-11: *"examine how many solutions/crates we're using for any given purpose and try to
minimize that. If we're doing something 7 ways across stack, they all need to be justified or merged
or weighed against each other and reduced. A huge goal of this is to see just how slim we can make
things. Balancing between that and contributing upstream and publishing our own suite are going to
be a large part of the nuances of our standards."*

This file is the ledger: every purpose that has more than one solution, and what happens to it.
Each row ends in one of four verdicts:

- **keep**: more than one is right, and the reason is written here;
- **merge**: one of ours replaces the others;
- **cut**: it goes;
- **upstream**: the duplicate comes from a dependency, so the slim fix is a change there (or
  waiting for one), not a rewrite of ours.

Inventory by a read-only Haiku subagent on 11-11/12 (`cargo tree`, `cargo metadata`, grep); the
three "declared but unused" entries and the counts in §1 were re-checked by Claude. Call-site counts
are rough greps. Nothing here has been changed yet.

## 1. The size today

| | Crates |
|---|---|
| In `Cargo.lock` | 664 |
| The server alone (`n3xu5d`) | 391 |
| The operator CLI (`n3x`) | 427 |
| The desktop app (`n3xu5-app`) | 401 |
| Present in two or more versions | 43 |
| Direct dependencies we name | about 54 |

The heaviest things we chose, by how many crates each brings (they overlap): rPGP 148, iced 142,
sqlx 113, keyring 105, webauthn-rs 101, reqwest 96, object_store 81.

**What that says:** at the level of "which crate for which job" the workspace is already close to
one each: one HTTP client, one server framework, one TLS stack, one database layer, one template
engine, one OpenPGP library. The weight is in three other places: versions (§3), our own repeated
helpers (§4), and doing the same cryptography in Rust and in JavaScript (§5).

## 2. Purposes with more than one crate

| Purpose | What's there | Verdict |
|---|---|---|
| Password hashing | `argon2` (current), `pbkdf2` (one call site: checking passwords stored by the old site) | **keep, with an end:** cut `pbkdf2` when no `users` row still holds an old-style hash. Count them at each deploy window |
| Encryption with a key | `aes-gcm` (keys and files, must match the browser's WebCrypto) and `chacha20poly1305` (authenticator secrets at rest, server only) | **merge:** move the server-only use to `aes-gcm`, with a re-encrypt migration. C designs it (crypto); small |
| Signatures | `ed25519-dalek` (signed requests from the mail bridge) and `p256` (ID tokens must be ES256 for OIDC clients) | **keep:** different jobs, both fixed by outside formats |
| Hashing | `sha2` everywhere; `sha1` once (WKD lookups, which the spec defines with SHA-1) | **keep:** the one SHA-1 is a protocol requirement, not a choice |
| Randomness | `rand` (27 sites) and `getrandom` (12 sites), and two ways to make a token | **merged 11-12:** every crate gets OS randomness from `getrandom`; `client` and `member` no longer name `rand`. `rand` stays only where a library demands its traits (rPGP, `p256` key generation, tests). **Kept:** one token helper per crate (`web`'s `idp::new_token`, `store`'s file key, `member`'s), because a shared home would pull Argon2, PBKDF2 and TOTP into the desktop app's tree. The dependency counts didn't move (`rand` still arrives through rPGP) |
| Errors | `anyhow` in the two binaries, `thiserror` in libraries | **keep:** that split is the usual one and each has nine sites |
| Declared, used by no crate | `tower-http`, `tower_governor`, `time` | **cut** from `[workspace.dependencies]`. They add no weight today, but the table is the list of what agents may reach for |
| Rate limiting | `governor` directly; `tower_governor` declared | covered by the row above |
| TLS certificates (Caddy) | DNS-01 wildcards (`*.n3xu5.art`, `*.drafts.n3xu5.art`, with Caddy's own Cloudflare token) and on-demand certificates for member sites' live names, asked of n3xu5d's `/tls/ask` (RS-124) | **keep, a second way for a standard's sake (D-50):** a wildcard covers one label, and a member's own domain later can't use our DNS token, so live sites need a certificate each, by the ACME HTTP or TLS-ALPN challenge. Drafts stay on the wildcard so no draft's name reaches a certificate log |
| Signing in through another provider (D-49, RS-129) | OpenID Connect for every provider that speaks it (GitLab, Google, any instance), and GitHub's own OAuth 2 sign-in (`kind = "github"`, `upstream.rs`) | **keep, for a standard's sake (D-50):** GitHub has no OpenID Connect for people signing in, and it's the account the people n3xu5 bridges to already have. One HTTP client and one flow skeleton serve both; only the user lookup differs |
| File encryption at Sneakernet's edge (D-58) | OpenPGP through rPGP (the envelope, everywhere inside) and `age` (row 79: importing and sending age files only) | **keep, a second way for a standard's sake (D-50):** age is a standard people use for files, and its hybrid ML-KEM recipients are post-quantum today. Nothing inside Sneakernet uses age; an age file is opened or made at the edge and travels inside an OpenPGP envelope |
| CBOR, SHA-256 and CRC-32 inside Sneakernet's QR bearer (SN-2a) | `ciborium`, `sha2` and `crc` in our code; `ur` 0.5 (Blockchain Commons Uniform Resources, MIT) brings `minicbor`, `bitcoin_hashes` (with `bitcoin-internals`, `bitcoin-consensus-encoding`) and `crc`, and `png` brings `crc32fast` | **keep, inside a dependency, for a standard's sake (D-50):** UR (BCR-2020-005, Bytewords BCR-2020-012) is what air-gapped wallets' cameras read, and `ur` is the crate Blockchain Commons' own `bc-ur` wraps. The duplicates are upstream's to fix and ours to ask for: ask `dspicher/ur-rs` for `ciborium` (or a swappable CBOR backend) and a plain SHA-256. Their licences (CC0-1.0, BlueOak-1.0.0) are allowed for those crates only in the sneakernet repository's own `deny.toml`. n3xu5-rs doesn't pull these crates, and its `deny.toml` allows CC0-1.0 for any crate and doesn't list BlueOak-1.0.0 |

## 3. The same crate in several versions (43)

**12-23:** 54, and the release this section waits for is out: rPGP 0.23 is on the 0.11 line
(`docs/deps-2026-12-23.md` §3). The move is queue row 87, after D-44 step 3.

Almost all of it comes from the dependencies, not from us:

| Family | Versions | Who pulls the old one | Verdict |
|---|---|---|---|
| RustCrypto base (`digest`, `sha2`, `hmac`, `crypto-common`, `block-buffer`, `const-oid`, `cpufeatures`) | 0.10 line and 0.11 line | rPGP 0.21, sqlx, `ed25519-dalek` 2 (inside rPGP) | **upstream:** goes when rPGP moves to the new line. Track their release; this is also what the `deny.toml` ignores wait for |
| `getrandom`, `rand`, `rand_core` | three and two | rPGP and sqlx (old), iced, webauthn-rs, totp-rs (new) | **upstream** |
| `base64` | 0.21, 0.22, 0.23 | webauthn-rs chain; rPGP, sqlx | **upstream** |
| Desktop toolkit (`calloop`, `smithay-client-toolkit`, `skrifa`, `read-fonts`, `thiserror` 1, `rustc-hash`) | two each | iced 0.14 | **upstream**, and **keep out of the server**: none of it is in `n3xu5d`'s tree. Check that stays true in the gate (§6) |
| `syn` 2 and 3, `hashbrown`, `rustix`, `nom`, `linux-raw-sys` | two or three | build-time and transitive | **upstream**; no action |

So the lever here isn't deleting crates, it's **choosing when to bump** (after rPGP's next release, in
one go) and **offering upstream the bumps we need**. That's the "contributing upstream" side of the
balance: `upstream/` already has the pipeline.

## 4. Our own helpers, written more than once

These are ours to fix, cheap, and they're where "seven ways" is literally true:

| Helper | Copies | One home | Verdict |
|---|---|---|---|
| base64url encode | 4 (`oidc_keys.rs`, `oidc.rs`, `rp.rs`, `idp.rs`) plus 3 variants | `crate::enc::b64u` over the `base64` crate | **merge** |
| JSON and error replies | 6 pairs (`files`, `groups`, `calendar`, `mail_send`, `mail_bridge`, `account`) | `axum::Json` and one `err()` | **merge** |
| "is this a form post" | 4 (three identical) | one in `apps/mod.rs` | **merge** |
| Redirects | 4 | `axum::response::Redirect` or one `see_other` | **merge** |
| Query-string reading | 4 | `axum::extract::Query` | **merge** |
| Form parsing | 4 (`mail_send` twice, `support`, `mail`) | `url::form_urlencoded`, already used in `crates/member` | **merge** |
| Percent-decoding | 1 by hand (`portal.rs`) | `percent-encoding`, already in the tree | **merge** |
| Constant-time compare | 4 (`password.rs`, `oidc.rs`, `rp.rs`, `account.rs` twice); `groups.rs` `ct_ok` is a ciphertext size check, not a compare | `n3xu5_auth::ct_eq` | **merged 11-12:** `n3xu5_auth::ct_eq`; `web` no longer names `subtle`. **Kept:** `n3xu5_oidc_rp::same`, because a ported site shouldn't depend on password hashing to sign people in |
| Random token | 2 (two RNG paths) | §2's `new_token()` | **merge** |
| SHA-256 as hex | 1, with hand-written hex | fine as one function; no new crate for hex | **keep** |
| "now" in seconds | 3 wrappers of one | call `idp::now_secs` directly | **merge** |
| Timestamp to "minute" text | 2 different implementations | one, in `jsdate` | **merge** |
| Markdown to HTML | 2 in Rust (`user_pages.rs`, `mail_send.rs`) and 1 in JavaScript (`md.mjs`) | one Rust renderer in `crates/core` (it must build for WebAssembly), used by both pages; the JavaScript one goes with §5 | **merge**: PLAN 5.3 already asks for one shared module |
| HTML escaping | 1 plus a wrapper | askama's own in templates, `esc` for hand-built HTML until those pages move to templates (REVIEW-2026-11-10 §4.3) | **keep for now** |

## 5. The same thing in Rust and in JavaScript

| Job | Rust | JavaScript | Verdict |
|---|---|---|---|
| OpenPGP | `crates/pgp` (rPGP) | `openpgp.min.mjs`, 553 KB | **merge into Rust:** PLAN 4.1, the browser runs `crates/pgp` and `crates/client` as WebAssembly. This is the single biggest cut available: half a megabyte of vendored JavaScript and a second implementation of the crypto members rely on |
| Key derivation (Argon2id, HKDF, AES-GCM per NIST SP 800-38D) | `crates/client` | `udk.mjs` 19 KB, `argon2id.min.mjs` 14 KB | **merge**, same step; test vectors hold the two together until then |
| Password split | `crates/client` | `split.mjs` | **merge**, same step |
| Markdown | two renderers | `md.mjs` | **merge** (§4) |
| Date display | `jsdate.rs` (server prints UTC) | `datefmt.mjs` (restyles in the browser, using the browser's own `Intl`) | **keep:** the browser's calendar and time-zone data is the reason it's there; shipping that data ourselves would be the heavier choice |
| Passkeys | `webauthn-rs` | `passkey.mjs` (3 KB, the browser ceremony) | **keep:** WebAuthn (W3C Level 3, 2026) only exists as a browser API |
| Sign-in for other sites | `crates/oidc-rp` (11-12), which n3xu5d's own `rp.rs` also uses | `clients/web/oidc-rp.mjs` | **keep both** until the last JavaScript site is ported (D-33): same checks, same codes, the same test cases |

## 6. Across the other repos

| Job | Ways today | Verdict |
|---|---|---|
| Sign-in | OIDC through `oidc-rp.mjs` (MythOS, Forsyth Zines since 11-11); **the old ticket scheme in OpenCampus**, which stopped existing at the cutover | **merge:** port OpenCampus the same way. Its sign-in is very likely broken now, like the other two were |
| Web server | axum (n3xu5); Cloudflare Workers (MythOS, Forsyth Zines, OpenCampus, Teardown); Python `http.server` (S-IDE, local); Dart `shelf` (LittleBrother, local) | **merge (D-33, 11-12):** our own repos all move to axum on the S2 site pattern (`RUST-ALL.md`). For others' tools, whether one that calls itself n3xu5-compatible may run on a Worker is still a standards question (the governance doc), not a cleanup |
| SQLite | sqlx; D1; `sqflite`; Python `sqlite3` | **keep:** each is that language's standard way |
| Encryption at rest | OpenPGP and AES-GCM (n3xu5); `gpg` (sensitive-archive); PBKDF2 + AES-GCM via Python `cryptography` (Forsyth Zines) | **weigh:** three formats for "a file only I can open". Candidate for one n3xu5 format with a small CLI (`n3x seal`), which would also be the first piece of "our own suite" others could use |
| The gate | `just check` (n3xu5-rs, LittleBrother); npm scripts and `audit.mjs` (MythOS); nothing (several) | **merge on the name:** every repo answers to `just check`, whatever it runs underneath. Cheap, and it's what `AGENTS.md` files point at |

## 7. Order, cheapest first

1. **O, from a brief:** cut the three unused declarations (§2); merge the helpers in §4 except the
   constant-time one and Markdown. Done when `just check` passes and each helper has one definition
   (a grep in the brief proves it).
2. **O:** a gate line that fails if the server's dependency tree gains any desktop-only crate
   (`iced`, `zbus`, `keyring`), and prints the three counts in §1 so growth shows up in review.
3. **C:** the constant-time helper; `chacha20poly1305` → `aes-gcm` with its migration; one
   `new_token()`.
4. **O, from a brief:** OpenCampus sign-in onto `oidc-rp.mjs`; `just check` in the repos that lack it.
5. **C, then O:** one Markdown renderer in `crates/core`.
6. **C:** PLAN 4.1, the browser on Rust through WebAssembly. The large one; it removes
   `openpgp.min.mjs`, `udk.mjs`, `argon2id.min.mjs`, `split.mjs` and `md.mjs`.
7. **Watch, don't build:** rPGP's next release, for §3.

## 8. For the standards (Nova's call)

What this inventory suggests the rule should say, to be weighed against upstream-first and
publishing our own suite:

- **A second way needs a written reason** in this ledger before it merges. "The protocol requires
  it" and "the other language's standard way" are reasons; "it was quicker" isn't.
- **Duplicates inside a dependency are upstream's to fix**, and ours to ask for. We don't fork or
  rewrite to slim.
- **The server's tree is the number that matters most** (391 today): it's what runs with members'
  data. Desktop and build-time weight are held to a looser line.
- **Publishing our own piece is justified when it replaces more than one thing** across the stack
  (the candidate here is one sealed-file format), not when it adds an alternative.

**Server tree record** (read by `scripts/tree-check.sh`; the gate fails if `n3xu5d`'s tree is bigger than the last such line. To grow it, add a new line with the new count, the date and why):

- Server tree: 393 · 2026-11-12 · the count when D-38 was decided
- Server tree: 400 · 2026-12-18 · `sneakernet-bundle` (n3xu5-art/sneakernet) for the online drop: it brings `bp7` (n3xu5-art/bp7-rs) and `ciborium`, the one CBOR crate D-58 chose (SNEAKERNET §3), and their small helpers
- Server tree: 407 · 2026-12-30 · object_store's S3 client, for members' files in B2 (STORAGE.md): request checksums, its XML answers and HTTP/2. It signs with the RustCrypto crates we have (`crates/store/src/remote.rs`), so it brings no second cryptography library
- Server tree: 411 · 2026-12-30 · the crate for gzip, to unpack what other servers send (PODCASTS.md §4.3). It was already in the lock file for the clients, and all of it is Rust
- Server tree: 412 · 2026-12-30 · our own `n3xu5-podcast`, the reader of podcast feeds (PODCASTS.md). `quick-xml`, which it uses, was there through object_store
- Server tree: 415 · 2026-12-30 · jiff, for the calendar in the member's own time zone, with repeats that keep their clock time in summer and winter. Our own code for dates knows only UTC. The app has jiff already, and both sides use the same code now.
- Server tree: 413 · 2026-12-31 · our own `n3xu5-swarm-base`, for the pass of a member (SWARM.md §16.2). It brings nothing else, and no connection of the swarm

**Decided 2026-11-12, D-38:** no fixed ceiling, growth must be explained (the gate checks); "compatible" means interfaces for others' tools, Rust for ours.

**Decided 2026-11-25, D-50:** two more reasons count for a second way: **it helps an upstream we
like**, or **it adds support for another standard**. Inside our own code one way per job stays the
default; at the edges (formats, protocols, sign-ins, the tools an upstream works with) we lead with
one marketable default and support as many other standards as we can. A row kept for either reason
says so in its verdict ("keep: upstream, ArtCraft" or "keep: standard, WebDAV").

Open questions (answered by D-38): should the standard set a ceiling for the server's tree, or only require that
growth is explained? And does "n3xu5-compatible" require Rust, or only the interfaces?
