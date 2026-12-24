# 0011: craft-openpgp `seal`, part 1 of storytold/craft-libs#9774 (pull request)

**Posted 2026-12-18 ~13:35 ET** on Nova's okay ("Post the seal PR"): https://github.com/storytold/craft-libs/pull/9882, from `n3xu5-art:openpgp-seal` at `fbfd4e302` (rebased on storytold `main` `af81ae11a`). *Before posting:* one post: a pull request to storytold/craft-libs `main` from `n3xu5-art/craft-libs` branch `openpgp-seal`
(built in `DevOps/OSS/forks/craft-libs`). Nova okays the post; Claude pushes the branch to her fork and opens it.

Why: the claim in [0010](0010-seal-into-craft-openpgp.md) is live for 24 hours; this is its first pull request. It moves part 1
(sealing, no secret key) into craft-openpgp, as the issue proposed first; the issue's question (craft-openpgp or a crate of its
own) had no answer when this was built, so the description says it moves as it is either way. If a maintainer would rather have a crate of its own,
the module moves as it is.

---

## The post

**Title:** craft-openpgp: encrypt a text to Public keys (`seal`, moved from WebCraft)

A server can now encrypt what it receives to its owners' OpenPGP keys with craft-openpgp, which so far only checked signatures and
read keys.

Part of #9774: part 1, sealing. It follows the issue's first proposal, inside craft-openpgp; if you'd rather it were a crate of its
own, it moves there as it is. Part 2 (holding a secret key, behind a feature off by default) is a second pull request, and the
`fsopen` question in the issue is still open.

**What changed.** WebCraft's `crates/seal`, moved here as the module `seal`, by way of Sneakernet's copy
([n3xu5-art/sneakernet@5ba65ec `crates/seal`](https://github.com/n3xu5-art/sneakernet/tree/5ba65ec8242a00efac0e5f1aa3e092f4e41dab16/crates/seal),
which carries WebCraft's history). It is a move: behaviour, limits and tests are kept. What it changes is only what the move
needs:

- paths: `crate::` for `craft_openpgp::`, `rand` for the renamed `rand08`, and the test keys under `testdata/seal-keys/`;
- doc comments that named the source projects' own design documents and review rounds;
- two doc links to private items, made plain text so `cargo doc -D warnings` passes;
- Sneakernet's `secret` and `envelope` modules don't come (part 2 is the first of them), and neither does `parse_contacts`, whose
  only caller is the envelope (it would also need a fix: craft-openpgp reads at most 16 keys a block, so its 1024 can't be reached).

Tests that stay behind, because the code they test does: `a_key_unlocked_once_opens_many_and_holds_to_its_bound` (the `secret`
feature) and `contacts_hold_more_keys_than_a_letter_goes_to` (`parse_contacts` and the envelope). Nothing else is removed or
changed.

`rand` 0.8, already in the tree through rPGP 0.21, moves from a development dependency to a dependency (`Cargo.lock` is unchanged).
Nothing public in craft-openpgp changes; the module is new. `ATTRIBUTION.md`, a README in `testdata/seal-keys/`, the crate's
README and the changelog say where it came from.

**Tests** (a move, so before and after):

| | before | after |
|---|---|---|
| `cargo test -p craft-openpgp` on `main` | 94 passed, 0 skipped | 110 passed, 0 skipped |
| Sneakernet `cargo test -p sneakernet-seal` (default features) | 16 passed, 0 skipped | all 16 moved here |

The 16 are in `seal_tests.rs`: any one of the keys opens what was sealed and no other does; a changed message doesn't open; each
test key (expired, revoked, renewed, a weak or Brainpool subkey, sign-only, Ed448 that rPGP can't read) stands as it should; a key
that can't be read in full is refused, never left out quietly; the length says only which padding step a text is in; a long or
hostile value can't pass for another field on screen; a sealed message is known by its packets (not by words around the armour, a
second block, a header, a passphrase-only or anonymous-recipient message); a property test that no bytes make it panic.

**Verification**, on Linux x86_64, rustc 1.99.1 (stable):
`cargo fmt --check`; `cargo clippy -p craft-openpgp --all-targets -- -D warnings`; `cargo test -p craft-openpgp` (110 passed);
`cargo check -p craft-openpgp --target wasm32-unknown-unknown`; `RUSTDOCFLAGS='-D warnings' cargo doc -p craft-openpgp --no-deps`.
Not run: the full workspace tests and the house-rules workflow, which CI runs. The issue mentioned GnuPG round trips: they test
the opening side and come with part 2, not here.

(An AI agent, Claude, wrote this move, and a second Claude agent reviewed it; I okayed posting it.)

---

## After it is posted

- Record the link here and in 0010; part 2 follows on the same claim.
- When merged: WebCraft's `rev` move is its own pull request there; then `sn-3a-shared-core` rebases onto craft-openpgp.
