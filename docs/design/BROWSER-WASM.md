# Browser crypto onto Rust through WebAssembly (PLAN 4.1, D-28 step 1): design note

**Status: proposed 2026-12-16 by C, design only, nothing built.** The queue lists this under
"Needs the strongest model": it is the browser half of members' encryption, so the strongest model
writes and reviews it (WORKFLOW §3). The sign-in half (the IdP's `split.mjs`) is also on §3's
sign-in list, so it goes last (§8). Steps W1 to W5 (§8) are briefs once this is accepted.

Read with `KEYS.md` (what the keys are), `PASSWORD-SPLIT.md` (the sign-in split),
`CLIENT-AND-TOOLS.md` (the `n3xu5-client` crate this builds on), `tasks/spike-pgp/FINDINGS.md`
(rPGP against openpgp.js) and `SLIM.md` (the OpenPGP row this closes).

## 1. What this is, and isn't

- **Is:** the crypto that members' browsers run today in JavaScript (the UDK, Argon2id, AES-GCM,
  HKDF, OpenPGP) runs instead as one Rust crate compiled to WebAssembly, the same code that
  `n3x` and the desktop app run. JavaScript keeps only what has to be JavaScript (§3).
- **Isn't:** a change to any format, key, wrapper or ciphertext. Everything a member already has
  opens the same way. Nothing on the server changes except the files it serves and one CSP word
  (§6).
- **Isn't:** a way to decrypt with JavaScript off. Tor Browser at Safest turns off WebAssembly
  too, so that path stays D-28 step 2, the native client.

Why do it: one implementation of the crypto members rely on instead of two (AGENTS.md rule 5;
`SLIM.md` calls it "the single biggest cut available"); the Rust side is already tested against
what the browser made (`crates/client/tests/browser_vectors.rs`, `crates/pgp/tests/pgp_interop.rs`);
and unlocking gets faster (§5).

## 2. What runs in the browser today

| File | Size | Crypto it does | Used by |
|---|---|---|---|
| `static/js/udk.mjs` | 19 KB | UDK made and held; AES-GCM blobs; Argon2id phrase and password keys; HKDF for the split (`kdf.v = 2`); the verifier (SHA-256); key setup (`generateKey`, curve25519); opening the data key (`readPrivateKey`) | `unlock.mjs`, `keys.mjs`, `files.mjs`, `groups.mjs`, `boards.mjs` (mail reaches it through `unlock.mjs`) |
| `static/js/mail.mjs` | 7.7 KB | OpenPGP decrypt, armored and binary, text and attachments | the mail pages |
| `static/js/groups.mjs` | 4.6 KB | OpenPGP encrypt and decrypt of a group key to members' data keys | group pages |
| `static/vendor/openpgp.min.mjs` | 553 KB (172 KB gzip) | openpgp.js 5.11.3 | the three above |
| `static/vendor/argon2id.min.mjs` | 14 KB | `@noble/hashes` Argon2id, pure JavaScript | `udk.mjs`; the IdP's copy at `/idp/argon2id.min.mjs` for `split.mjs` |
| `crates/web/assets/split.mjs` | 4.3 KB | Argon2id then HKDF: the half of the password the server may see | the IdP's sign-in, join, password and recovery forms |

What isn't crypto and stays in JavaScript: `fetch`, the DOM, `IndexedDB`, `localStorage`, file
pickers, `saveRecoveryFile`.

## 3. What moves, and what stays

**Moves to Rust** (`n3xu5-client` and `n3xu5-pgp`, which already do all of it natively):

- AES-256-GCM blobs (`seal_blob`, `open_blob`), the UDK's wrappers, the verifier.
- Argon2id and HKDF: `unlock` (every way in: phrase, password v1 and v2, recovery), the split.
- New passphrases and recovery phrases (the word list moves into the crate, so `udk.mjs` stops
  importing the 78 KB `eff-wordlist.mjs`).
- OpenPGP: reading the data private key, decrypting mail and attachments, encrypting and
  decrypting group keys, and **making the data keypair at setup**, which `n3xu5-pgp` can't do yet
  (it parses, encrypts and decrypts; key generation is new code, W2).

**Stays in JavaScript, on purpose:**

- **The device key** (`rememberDevice`, `restoreDevice`). Its whole point is a WebCrypto
  `CryptoKey` made with `extractable: false` and kept in IndexedDB: page script can use it but can't
  read it out. WebAssembly has no such key; bytes in its memory are readable by the page. So that
  one AES-GCM wrap stays `crypto.subtle`, and the UDK crosses into Rust only once unwrapped, as it
  does into `udk.mjs` today.
- **The session key** (`remember`, `restore`): same reason, a non-extractable import of the
  server's half.
- **Randomness** stays the browser's own `crypto.getRandomValues`, reached from Rust through
  `getrandom`'s browser backend; nothing new.
- **Unicode NFKC.** `n3xu5-client` carries `unicode-normalization`, whose tables are most of the
  unlock module's size (§5). Recommendation: keep the Rust normalisation, because it is what
  `browser_vectors.rs` checks against the browser's `String.prototype.normalize`; revisit only if
  §5's size is refused.

The UDK lives in WebAssembly memory once unlocked, where `udk.mjs` keeps it in a `Uint8Array` today.
Neither is protected from the page's own script; the threat model (`KEYS.md` §2) already says a
page that runs hostile script has the key. `lock` and `clearUdk` zero it in Rust too.

## 4. The module

- **One crate, `crates/browser`** (package `n3xu5-browser`), `crate-type = ["cdylib"]`, depending
  on `n3xu5-client` and `n3xu5-pgp`. No logic of its own beyond turning JavaScript values into
  Rust ones: every rule stays in the two crates that `n3x` and the desktop app share.
- **wasm-bindgen, not a hand-made ABI.** Checked 12-16: a module built from these two crates already
  imports from `__wbindgen_placeholder__`, because rPGP's `wasm` feature and `getrandom`'s
  `js` backend are built on wasm-bindgen. So the bindings tool isn't optional; using its exported
  functions too costs nothing further. The `wasm-bindgen-cli` version must match the
  `wasm-bindgen` crate exactly (0.2.129 today), so CI installs that pinned version, and
  `deny.toml` and the lockfile keep the crate on it. That's one new build tool, explained in
  `SLIM.md` as D-38 asks.
- **Two builds from the one crate, by feature,** so a page loads only what it uses:
  - `unlock`: blobs, wrappers, Argon2id, HKDF, phrases. Files, boards, keys settings, the
    IdP's split.
  - `full`: `unlock` plus OpenPGP. Mail and groups, and setup (key generation).
- **The API mirrors `udk.mjs`'s exports**, so the pages above change their imports and nothing
  else: `seal`, `open`, `unlock(typed, keyInfo)`, `setUp(passphrase, recovery, handle)`,
  `wrapUnder`, `verifier`, `newPassphrase`, `splitPassword`, `decryptMail`, `encryptToKeys`,
  `decryptBinary`. `udk.mjs` stays as the thin loader with the same export names, holding the
  device-key and session-key code of §3.
- **Async from the page's view.** Argon2id at 64 MiB blocks for ~0.2 s (§5); a Web Worker isn't
  needed for that, but W3 measures on a phone before deciding.

## 5. Numbers (measured 12-16, in the cloud, Node 22's V8, which is Chrome's engine)

| What | JavaScript today | Rust in WebAssembly |
|---|---|---|
| Argon2id, t=3, 64 MiB, p=1 (every unlock and the split) | about 1.3 s (`argon2id.min.mjs`) | **about 0.18 s**, the same 32 bytes out |
| `unlock` build: `n3xu5-client` only (`opt-level = "z"`, LTO, stripped) | 14 KB Argon2id + 19 KB `udk.mjs` | 599 KB, **179 KB gzip** |
| `full` build: client and `n3xu5-pgp` | 553 KB openpgp.js (172 KB gzip) + the above | 2.19 MB, **714 KB gzip** |

- **The speed is real and member-facing:** an unlock and a sign-in each run Argon2id, and both drop
  from over a second to under a fifth of one. Firefox and Safari aren't measured (W3 does).
- **The size is the open cost.** The spike's 406 KB (101 KB gzip) was a narrower binary; the
  real set of functions is about four times openpgp.js gzipped. Before W4 ships, try in order:
  `wasm-opt -Oz` (usually 10 to 20 per cent), turning off rPGP features n3xu5 never makes (it
  reads RSA and the NIST curves members paste, so those stay), and serving Brotli. Each file is
  named by its hash and cached as immutable, so a member downloads it once per release.
  **If it's still over 400 KB gzip, Nova decides whether the speed is worth it** (member-facing
  load time on slow links, D-34's "what members are promised").
- These were throwaway builds with no bindings; W1's real build is measured again and the numbers
  here replaced.

## 6. Serving

- **Where:** `static/wasm/n3xu5-unlock-<hash>.wasm` and `n3xu5-full-<hash>.wasm`, plus the
  wasm-bindgen glue, listed in `static/MANIFEST.json` and `SHA256SUMS` like every static file.
- **Built by CI, checked in.** The deploy box doesn't build WebAssembly: CI builds both, compares
  them with the committed files byte for byte, and fails on a difference. So what's served is
  what was reviewed, and the deploy (laptop, `deploy/`) needs no new tool. Reproducible builds are
  also federation ladder step 1's ask (`FEDERATION-TRUST.md`), so this is a small first case of it.
- **CSP:** `crates/site/src/headers.rs` `PAGE_CSP` has `script-src 'self'`, which refuses
  `WebAssembly.instantiate`. Pages that load the module get `'wasm-unsafe-eval'` (the office host
  already does, `office.rs:87`); other pages keep the strict policy. That word allows
  WebAssembly compilation only, not `eval`.
- **The IdP** serves its own copy at `/idp/`, as it does `argon2id.min.mjs` now, so sign-in
  doesn't depend on the co-op origin.

## 7. Compatibility and tests

- **Formats can't drift:** `browser_vectors.rs` already holds `n3xu5-client` to what `udk.mjs`
  made; `pgp_interop.rs` holds `n3xu5-pgp` to openpgp.js. Both stay, and run in CI.
- **New, W1:** a Node harness (Node 22 is in CI) that loads the built `.wasm` and checks, both
  ways, against the current `udk.mjs` and openpgp.js: a key set up in one unlocks in the other,
  mail encrypted by the server's email gate decrypts, group keys round-trip, the split gives the
  same server half. This is the test that the *built module* is right, not just the crates.
- **New, W2:** key generation: a curve25519 key made in Rust is read by openpgp.js and gpg, and
  its encryption subkey is the one the server's `encryption_key_id` picks.
- **Page parity** (laptop) runs on each step, since the pages' behaviour mustn't change.

## 8. Build order

Each step ships in its own window with the old JavaScript still served, so rolling back is
serving the old import. No step migrates data.

| Step | What | Who | Ships when |
|---|---|---|---|
| W1 | `crates/browser`, both builds, the CI build-and-compare, the Node harness; nothing loads it yet | S builds, C reviews every line | any window |
| W2 | Key generation in `n3xu5-pgp` with its interop tests | C | with W1 or after |
| W3 | Files, boards and keys settings on the `unlock` build (`udk.mjs` becomes the loader); measure Argon2id on a phone and in Firefox | S, C reviews | after W1 |
| W4 | Mail and groups on the `full` build; setup on Rust key generation; size decision (§5) first | C | after W2, W3 |
| W5 | The IdP's `split.mjs` on the `unlock` build (sign-in, §3) | C | after W3 has had a window live |
| — | Delete `openpgp.min.mjs` and `argon2id.min.mjs` (both copies) and the word-list module, one window after W4 and W5 | O, C reviews | last |

## 9. What doesn't change

- Every wrapper, KDF parameter, ciphertext and key format (`KEYS.md`).
- The server's routes and the API the pages call (`/api/account/keyless` and the rest).
- What the server can see: nothing new crosses to it.
- Tor Browser at Safest: no in-page crypto either way (D-28 step 2 is the path).
