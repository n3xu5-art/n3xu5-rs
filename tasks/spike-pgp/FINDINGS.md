# Spike: can pure-Rust PGP (rPGP) replace openpgp.js in n3xu5? — 2026-10-23

**Verdict: yes, for every shape n3xu5 uses today. 36/36 interop checks pass.** The crypto layer
— previously the riskiest part of a Rust restack — is no longer a blocker. It stays *last* in the
migration order because it touches live user ciphertext, not because it might not work.

Why this spike instead of a workers-rs one: Nova's restack direction (2026-10-23) is self-hosted
Rust, not Cloudflare Workers, so Workers bundle/CPU limits stopped mattering. The PGP question
matters on every path.

## What was tested

- **rPGP** `pgp` 0.21.0 (`src/main.rs`, a throwaway CLI), against
- **openpgp.js 5.11.3** — the exact copy vendored in `workers/auth/node_modules`, called the way
  the workers call it (`harness/js.mjs`; each subcommand cites its source line), and
- **gpg 2.4.7** (Debian 13), in a throwaway keyring.

Test keys only, generated per run. No real key material involved.

| Area | Mirrors | Result |
|---|---|---|
| Fingerprints, rust == js, for keys from all three implementations + gpg RSA-3072 | `readKey().getFingerprint()` | 4/4 |
| Mail text, binary + armored, rust⇄js, keys from js / gpg-ed25519 / gpg-RSA | `email-gate` `deliver()` | 12/12 |
| rust⇄gpg, both directions, all four keys | users pasting gpg keys | 8/8 |
| rPGP-made key (passphrase-protected) unlocked and used by openpgp.js | browser `loadPrivateKey` | 2/2 |
| Multi-recipient (PGP key + data key), each recipient decrypts | `deliver()` 2-key case | 2/2 |
| Recipient key IDs rust == js, and they're real subkey IDs | `encryptedToRecipient()` stale-key check | 3/3 |
| UDK: 32 random bytes wrapped/unwrapped, rust⇄js | `wrapUdk` / `unwrapUdk` | 2/2 |
| Wrong passphrase rejected; tampered ciphertext rejected (MDC) | — | 2/2 |
| 1.3 MB body round trip | — | 1/1 |

Run it: `cargo build --release && harness/matrix.sh` (needs `node`, `gpg`, and `npm` deps in
`workers/auth`).

## Numbers

- 1.3 MB body: rust **7 ms encrypt / 17 ms decrypt**. Node takes about 120–140 ms per call
  including startup, so that isn't a fair crypto-only comparison, but it isn't close either.
- Native binary: 3.0 MB stripped (`opt-level="z"`, LTO).
- wasm32: **406 KB raw / 101 KB gzip**, vs openpgp.min.mjs at 553 KB / 168 KB. Caveat: that's a
  `bin` build, not a wasm-bindgen library. Re-measure when a real browser module exists.

## Things a real port must carry over (found here, not hypothetical)

1. **Text-mode line endings.** openpgp.js `createMessage({ text })` puts `\r\n` on the wire.
   rPGP returns the raw literal bytes, which are identical to what openpgp.js returns with
   `format: 'binary'`. A port must convert `\r\n` → `\n` for text literals wherever JS used the
   default `utf8` output. Also: openpgp.js's own normalisation means a bare `\r\n` in the
   original cannot round-trip. That's existing behaviour; keep it, don't "fix" it silently.
2. **Picking the encryption subkey.** The spike encrypts to every subkey whose *algorithm* can
   encrypt. openpgp.js `getEncryptionKey()` also checks key flags, expiry and revocation. The
   port needs that logic plus tests for an expired subkey, a revoked subkey, and a key with no
   encryption subkey (the `canEncryptTo` path).
3. **wasm needs `getrandom` with `features = ["js"]`** on `wasm32-unknown-unknown`, as a
   target-specific dependency (see `Cargo.toml`). Expected; noting it so nobody rediscovers it.
4. **rand 0.8.** rPGP 0.21 is on `rand` 0.8; `cargo add rand` picks 0.10, which doesn't fit its
   traits. Pin it.

## Not covered (next spikes, if wanted)

- Signatures and verification (2FA is challenge-*decrypt*, so not needed today — re-check if
  OIDC signing ever goes through PGP).
- v6 keys / SEIPDv2 / AEAD (nothing in n3xu5 produces them yet; rPGP supports them).
- Keys created by older gpg, or with unusual prefs, pasted by real users — build a fixture set
  from *public* keys only before the port.
- MIME parsing (`postal-mime` → `mail-parser`) — a separate, lower-risk spike.
