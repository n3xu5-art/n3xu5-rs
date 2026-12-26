# 0012: craft-openpgp `seal::hold`, part 2 of storytold/craft-libs#9774 (pull request), and a reply on #9882

**Post 1 posted 2026-12-23 ~01:30 ET on Nova's okay ("Post part 2"): storytold/craft-libs#10933.** **Post 2 posted 2026-12-23 16:31 UTC on Nova's "Push and post all"**, verbatim: https://github.com/storytold/craft-libs/pull/9882#discussion_r5035483707. The two posts:

1. A pull request to storytold/craft-libs `main` from `n3xu5-art/craft-libs` branch `openpgp-seal-hold` (built in
   `DevOps/OSS/forks/craft-libs`; its first commit is #9882's, the second is this one).
2. A reply on #9882 to the CodeRabbit bot's one inline suggestion (bot findings don't start the review clock, so this is
   optional; it says why the move doesn't take it).

Why: part 2 of the claim in [0010](0010-seal-into-craft-openpgp.md). Before it was built, a separate crypto review found two
ways a hostile key or message could cost minutes of work, and that the error type wasn't library-shaped. Those were fixed in
Sneakernet first (`51057cb`, `a442dda`, `9354348`, reviewed there), so this stays a move.

---

## Post 1: the pull request

**Title:** craft-openpgp: hold a key and open what was sealed to it (`seal::hold`, feature `hold`, moved from WebCraft)

An offline machine can now make or import an OpenPGP key and open what a server sealed to it with craft-openpgp, behind a
feature that is off by default, so a server that only seals compiles none of it.

Part of #9774: part 2. It waits for #9882 (part 1, `seal`), whose commit is the first of this branch; review the second.
The `fsopen` question in the issue is still open.

**What changed.** WebCraft's key code from `crates/offline` (`make_key`, `read_secret`, `open`, `import_key`, `public_of`,
and an unlocked key that opens many messages), moved here as `seal::hold`, by way of Sneakernet's copy
([n3xu5-art/sneakernet@9354348 `crates/seal/src/secret.rs`](https://github.com/n3xu5-art/sneakernet/blob/9354348/crates/seal/src/secret.rs)).
A move: behaviour, limits and tests are kept. What it changes is only what the move needs: paths (`crate::`, `super::guard`,
`rand` for the renamed `rand08`), doc comments that named the source projects' documents, and two helpers it brought that
this crate already has: the Argon2 bound is `secret`'s own (`secret::MAX_ARGON2_MEMORY` and `MAX_ARGON2_PASSES` become public,
with the same values), and fingerprints are written with `Fingerprint::to_hex`.

Before the move, Sneakernet hardened it, so what arrives here already:

- holds only EdDSA, ECDSA and curve Diffie-Hellman parts, refusing RSA, DSA and ElGamal, so no RSA private-key operation runs
  in this crate, as `secret` already promises (RUSTSEC-2023-0071);
- refuses a passphrase whose Argon2 derivation asks for more than 256 MiB or 8 passes, before it is tried (rPGP allows 2 GiB
  and 32 passes for each part, and running out of memory can't be caught);
- refuses a message with more than 32 session keys before any is tried (rPGP unlocks the key for each one that might fit, and
  an anonymous one fits every key);
- gives its errors as a `#[non_exhaustive]` enum, `SecretError`, whose `Display` an app can use or replace.

`zeroize` (Apache-2.0 OR MIT), already in the tree through rPGP, is a dependency of the feature; `Cargo.lock` gains that one
line. Without the feature nothing changes. `ATTRIBUTION.md`, the crate's README and the changelog say where it came from.

**Tests** (a move, so before and after):

| | before | after |
|---|---|---|
| `cargo test -p craft-openpgp` (no features) | 110 passed, 0 skipped | 110 passed, 0 skipped |
| `cargo test -p craft-openpgp --all-features` | 110 passed, 0 skipped | 121 passed, 0 skipped |

The 11 are in `seal/hold_tests.rs`. Six come from WebCraft's `crates/offline/tests` (the ones that test the key code; the rest
test WebCraft's parcels and stay there): an exported key is held as one made here and opens what is sealed to it; a wrong
passphrase, a public key or two keys are refused; a key is made only with a long passphrase; a key is believed only when all of
it opens with the passphrase; a message that says too much is refused without being opened in full; and a GnuPG round trip
both ways (GnuPG opens what is sealed to a key made here, and what GnuPG seals, compressed, opens here; on Linux in CI it panics
if `gpg` is missing, elsewhere it says it skipped). Five come from Sneakernet: an unlocked key opens many messages and holds to
its bound; a key with an RSA part, and one with a DSA part, are refused before they are unlocked; a passphrase that costs too
much is refused before it is tried; a message with more session keys than are tried is refused without trying them.

**Verification**, on Linux x86_64, rustc 1.99.1 (stable), with no features, `--features hold` and `--all-features`:
`cargo fmt --check`; `cargo clippy -p craft-openpgp --all-targets -- -D warnings`; `cargo test -p craft-openpgp` (110, 121 and
121 passed; the GnuPG test ran against GnuPG 2.4); `cargo check -p craft-openpgp --target wasm32-unknown-unknown`;
`RUSTDOCFLAGS='-D warnings' cargo doc -p craft-openpgp --no-deps`. Not run: the full workspace tests and the house-rules
workflow, which CI runs.

(An AI agent, Claude, wrote this move, and a second Claude agent reviewed it; I okayed posting it.)

---

## Post 2: reply on #9882 to the bot's suggestion

> Reject sealed output that the inspectors cannot read.

Thanks. This pull request is a move, so it keeps `seal`'s behaviour as it was (craft-contrib `standards/pull-requests.md`
§2). The sizes do line up for the text it is meant for: `layout` pads a text to at most 64 KiB, and what `seal` writes from that is
far under the 1 MiB `is_sealed_message` reads. A caller that seals its own, larger text gets a message only it can judge. If you'd
like `seal` itself to refuse past that size, I'll open an issue and a separate pull request for it.

---

## After it is posted

- Record both links here and in 0010.
- When #9882 and this merge: WebCraft's `rev` move is its own pull request there; then `sn-3a-shared-core` rebases onto craft-openpgp.
- Sneakernet keeps its own copy until its envelope moves too (`envelope.rs` reaches into `Recipient` and `Secret`): a later part.
