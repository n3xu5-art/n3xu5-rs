# 0010: sealing in craft-openpgp  (project: storytold/craft-libs, shape: issue, then PRs if welcome)

Drafted 2026-12-17 by C, from Nova's go (12-16: "go" for the `craft-openpgp` PR; 12-17: "yes, draft the craft-libs claim").
**Posted 2026-12-18 01:49 UTC** (12-17 evening US Eastern): https://github.com/storytold/craft-libs/issues/9774, from Nova's account on her word ("You post it"), the text below verbatim, after the search (nothing overlapping; #9741 is a separate `fsopen` security issue). No label shows on it. The claim is live until 2026-12-19 01:49 UTC unless a pull request or an update comment follows.

*Before posting:* one post, a new issue in storytold/craft-libs. Nova posts it, or tells Claude to, explicitly. After it is posted,
tell Claude: the claim is live for 24 hours (craft-contrib `standards/claims.md` §4), and the first pull request should follow within
that time or an update comment should keep it live.

**Right before posting**, search craft-libs issues and pull requests for `seal`, `encrypt`, `openpgp` and `fsopen` (on 2026-12-17 none
covered this; #3689, closed, is about key-check budgets). If something now covers it, comment there instead.

**Why an issue and not an RFC.** It adds to one crate and changes nothing any app uses today (`upstream/README.md` step 2: an RFC is for
something that touches several apps or changes shared behaviour). If a maintainer says it needs an RFC, the RFC is a pull request in
storytold/craft-contrib, written then.

**Why we want it.** WebCraft's `crates/seal` and its sidecar's key code were moved into n3xu5's Sneakernet (`n3xu5-art/sneakernet`,
`sneakernet-seal`) so the two share one copy (n3xu5-rs `docs/design/SNEAKERNET.md` §7). WebCraft can't depend on that repository: its
CI's `git-sources` check allows only `github.com/storytold`, which is right. `seal.rs` was written to move to craft-libs beside
craft-openpgp from the start. Once it is there, WebCraft and Sneakernet both depend on craft-libs and the copies go. WebCraft's branch
that does the move (`sn-3a-shared-core`) is ready and parked until then.

---

## The post

**Destination:** a new issue in storytold/craft-libs, plain (no template). Labels, if the poster may set them: `missing feature`.

**Title:** craft-openpgp: encrypt to public keys (moving WebCraft's `seal` here), and opening with a held secret key

Working on this, if it's welcome here.

WebCraft encrypts what a visitor sends through a form to the site's OpenPGP keys (its `crates/seal`, WC-35a). Its offline sidecar
makes keys and opens what was sealed (`crates/offline`, WC-37). Both use rPGP at the version craft-openpgp pins, and read keys through
craft-openpgp. `seal.rs` says it was written to move here, beside craft-openpgp. This issue asks whether you'd take that move, and
how you'd want it shaped.

**What would move, in two parts:**

1. **Sealing** (no secret key; what a server does): judge a file of 1 to 8 public keys (craft-openpgp's reader, then which part can be
   encrypted to now, by expiry, revocation and the back-signature on a subkey); encrypt a text to all of them (SEIPDv1, AES-256, no
   compression), padded to fixed size steps so the length shows only which step the text is in; say whether an armoured text is a sealed
   message by its packets and not only its armour (one bare block, public-key session keys then one integrity-protected packet, nothing
   else); say whether a message was sealed to any of a set of keys. Hostile input throughout: capped, linear, nothing panics (rPGP's
   panics caught).
2. **Holding a key, behind a feature off by default** (what an offline machine does): make a version 4 Ed25519 key with a Curve25519
   encryption subkey, every part protected with a passphrase (AES-256, iterated and salted SHA-256, which GnuPG 2.4 reads); read one back
   and check the passphrase unlocks all of it; unlock it once and open many messages, each to a bound the caller gives, into a buffer
   wiped when it is let go (best effort).

What it adds to craft-openpgp's dependencies: `rand` 0.8 (the version rPGP 0.21 takes, already in the tree through rPGP) for
encryption, and `zeroize` behind the feature. It still builds for wasm32 for part 1. Its tests include GnuPG 2.4.7 round trips both ways,
and a property test over hostile bytes.

**What I'd propose, if you agree:** one pull request that moves part 1 unchanged in behaviour, with its tests and attribution; then a
second for part 2. Or a crate of its own beside craft-openpgp (`craft-openpgp-seal`?), if you'd rather craft-openpgp stay as it is today:
checking signatures and reading keys, with no keys of its own. Which would you prefer?

**One related question.** The sidecar reads files from a folder someone else wrote (a USB stick): never following a link, never waiting
on a FIFO, judging the type again on the open handle. `craft-ipc`'s `fsopen` already does the open. Would you take it in a small crate of
its own, or in `craft-file-formats`, so an app with no IPC (the sidecar must have no network crates at all) can use it without
`interprocess`? Happy to do that move too.

(An AI agent, Claude, helped me write this and would write the pull requests; I review and post them.)

---

## After it is posted

- Record the issue's link and every state change here.
- If welcome: the pull requests are built in a clone under `DevOps/OSS/forks/craft-libs/` by craft-libs' own `AGENTS.md` and gate,
  from Sneakernet's `crates/seal` (which carries WebCraft's history), and reviewed by C before Nova posts them.
- When merged and the rev is bumped in WebCraft: rebase `sn-3a-shared-core` onto craft-libs, and Sneakernet depends on craft-libs too.

## State

- **2026-12-18 01:49 UTC:** posted as storytold/craft-libs#9774. No reply yet.
- **2026-12-18:** part 1 (sealing) built in `DevOps/OSS/forks/craft-libs`, branch `openpgp-seal`, as the `seal` module of craft-openpgp; checks pass locally; reviewed by a separate C agent (its one code finding, `parse_contacts` unable to reach its 1024, kept out of the move and noted for part 2 and Sneakernet). Pull request text: [0011](0011-craft-openpgp-seal-pr.md), waiting for Nova's okay to post.
- **2026-12-18 ~13:35 ET:** part 1 posted as storytold/craft-libs#9882 ([0011](0011-craft-openpgp-seal-pr.md)), within the claim's 24 hours. No maintainer reply on #9774 yet.
- **2026-12-18:** part 2 (`seal::hold`) built on branch `openpgp-seal-hold` (`f38763d56`). A separate crypto review found that a hostile message or key could cost minutes of work, and that the error type wasn't library-shaped; fixed in Sneakernet first (`51057cb`, `a442dda`, `9354348`, re-reviewed), then moved. Pull request text and a reply to the bot on #9882: [0012](0012-craft-openpgp-hold-pr.md), waiting for Nova's okay. Sneakernet keeps its own copy until its envelope moves (a later part). Separately: `sn take` now reads past 16 contacts (sneakernet `84d48c5`).
- **2026-12-23:** part 2 posted on Nova's okay as [storytold/craft-libs#10933](https://github.com/storytold/craft-libs/pull/10933), stacked on #9882. The reply to the bot on #9882 (0012, post 2) is not posted.
- **2026-12-23 16:31 UTC:** on Nova's "Push and post all": 0012 post 2 posted on #9882 (https://github.com/storytold/craft-libs/pull/9882#discussion_r5035483707); the test fix `0c652a8a0` pushed to #10933 and four bot replies posted there ([0013](0013-craft-libs-10933-bot-review.md) has the links). The follow-up issues in replies 2 to 4 wait for Nova's okay. No maintainer reply yet.
- **2026-12-23 17:10 UTC:** the three follow-up issues ([0014](0014-craft-openpgp-seal-follow-ups.md)) posted on Nova's okay: [#11056](https://github.com/storytold/craft-libs/issues/11056) (bound `Recipients::parse` input), [#11057](https://github.com/storytold/craft-libs/issues/11057) (`seal` size policy), [#11058](https://github.com/storytold/craft-libs/issues/11058) (refuse packets outside a public key, allowing 10 and 21). No labels (none settable). Each is claimed ("Working on this.") only on the day its code starts, after #9882 merges.
