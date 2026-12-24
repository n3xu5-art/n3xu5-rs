# 0014: three follow-up issues on craft-openpgp's `seal`  (project: storytold/craft-libs, shape: three issues, then a pull request each)

Drafted 2026-12-23 by C, from Nova's "Yes" (relayed by the Remote control session, 12-23) to opening the three issues promised in
replies 2 to 4 of [0013](0013-craft-libs-10933-bot-review.md). **Posted 2026-12-23 17:10 UTC** on Nova's "Yes go ahead", by the Remote control session, titles and bodies verbatim (checked back): issue 1 [storytold/craft-libs#11056](https://github.com/storytold/craft-libs/issues/11056), issue 2 [#11057](https://github.com/storytold/craft-libs/issues/11057), issue 3 [#11058](https://github.com/storytold/craft-libs/issues/11058). Labels weren't set: the account can't set labels there. No claim comments yet.

**Why three issues.** Each is a behaviour change to code that #9882 moves, so none can go into that move or into #10933
(craft-contrib `standards/pull-requests.md` §2). They change different things and can each be reviewed alone, so one issue and one
pull request each (craft-libs `AGENTS.md` rule 8).

**Duplicate search, 2026-12-23** (craft-contrib `standards/claims.md` "Before you start" 1 and 2): craft-libs issues and pull requests,
open and closed, for `openpgp`, `seal`, `armour`, `MAX_KEY_BYTES`, `Recipients`, `is_sealed_message`, `packet tags`,
`transferable public key`, `literal packet`, `marker packet`, `padding packet`, `openpgp size`, `openpgp limit`. Only our own #9774,
#9882 and #10933 touch this code; nothing else covers these points (#7722 and #3252 bump rPGP; #3689 and #2755 are key-check budgets).
No commit on `main` touches `seal` (it is not on `main` yet). **Search again right before posting.**

**Checked against the code** at `0c652a8a0` (head of #10933, which carries #9882's commit):

| Issue | Finding | Checked |
|---|---|---|
| 1 | `Recipients::parse` and `parse_binary` copy and decode all of their input before any size limit | True. `blocks` (`seal.rs` 295–319) builds a `String` per block and dearmours it whole; `parse_binary` (473–478) copies with `to_vec()`; `MAX_KEY_BYTES` (1 MiB, `keys.rs` 17) is applied only later, inside `PublicKey::parse`. `holds_secret`, which runs first, is already bounded. Cost is memory and time in the caller's input size; every answer is still right |
| 2 | `seal` can write a message larger than `is_sealed_message`, `sealed_to_these` (1 MiB, `seal.rs` 377) and `hold::open` (8 MiB, `hold.rs` 32) read | True for text a caller seals without `layout` (which caps text at 64 KiB). `seal` (543–556) has no limit and no documented one |
| 3 | `from_blocks` lets a literal-data packet (tag 11) through, though the docs promise `Unreadable` for anything besides whole public keys | True: `from_blocks` (483–505) refuses only secret-key tags; rPGP 0.21's key parser skips packets before the primary key, and the counts still match. The bot's allowlist (2, 6, 12, 13, 14, 17) would also refuse marker (10) and padding (21) packets, which RFC 9580 §5.8 and §5.14 say a reader ignores; it agreed (reply on #10933) |

**Claims.** `standards/claims.md` §3 asks for a claim comment before writing code, and §4 keeps a comment-only claim live for 24 hours
without progress. These pull requests can't start until #9882 merges (the code isn't on `main` before then), so each issue says that,
and the claim comment below is posted on an issue only on the day its code starts. If someone else claims one first, theirs stands
(§"Live claims" 1).

**Labels**, if the poster may set them: issue 1 `performance`, `low`; issues 2 and 3 `bug`, `low`.

---

## Issue 1

**Title:** craft-openpgp: `Recipients::parse` bounds its input before copying and decoding it

**Body:**

> `seal::Recipients::parse` and `Recipients::parse_binary` (added in #9882) read a file of public keys, which on a server comes from a
> user. Today they copy and decode all of it before any size limit applies:
>
> - `parse` collects every armoured block into a `String` and dearmours it whole (`blocks` in `seal.rs`); the 1 MiB `MAX_KEY_BYTES`
>   limit is applied only later, inside `PublicKey::parse`, and `MAX_KEYS` only once every block is decoded.
> - `parse_binary` copies its whole input with `to_vec()` before anything looks at its size.
>
> So a large input costs memory and time in its own size before it is refused. Every answer is still right: an oversized key ends as
> `KeysFault::Unreadable` either way. CodeRabbit found this on #10933
> (https://github.com/storytold/craft-libs/pull/10933#discussion_r5028775555); it was left out of that pull request because #9882 and
> #10933 move code without changing it.
>
> **What I'd change, once #9882 is merged:**
>
> - `parse_binary` refuses input over `MAX_KEY_BYTES` before copying it, with `KeysFault::Unreadable`: the answer `PublicKey::parse` gives
>   such input today.
> - `blocks` stops at the block after the `MAX_KEYS`th, with `KeysFault::TooMany`, and refuses a block whose armour is longer than a
>   `MAX_KEY_BYTES` key can take, with `KeysFault::Unreadable`, before decoding it. The rest of its strict reading stays as it is:
>   anything besides blank lines and whole blocks is still refused.
>
> Any file that reads today reads the same. For a file refused today, only which fault comes first can change, where a later block is
> both malformed and over the count. Tests: each limit just under and just over, and that the oversized input is refused before it is
> decoded.
>
> I'd like to do this myself once #9882 is merged, and will claim it here then.
>
> (An AI agent, Claude, helped me write this and would write the pull request; I review and post it.)

---

## Issue 2

**Title:** craft-openpgp: `seal` refuses to write a message larger than craft-openpgp's own readers accept

**Body:**

> `seal::Recipients::seal` (added in #9882) has no size limit, but the functions that read what it writes do:
> `is_sealed_message` and `Recipients::sealed_to_these` return `false` for anything over 1 MiB, and `seal::hold::open` (#10933) refuses
> over 8 MiB. Text laid out with `seal::layout` is at most 64 KiB, and its sealed message is far under 1 MiB. But nothing makes a caller
> use `layout`, and nothing documents that it must. So a caller sealing about 750 KiB of text or more of its own gets back a message that
> `seal` reported as sealed and that craft-openpgp's own checks then say is not one.
>
> CodeRabbit raised this on #9882 (https://github.com/storytold/craft-libs/pull/9882#discussion_r4981763295) and on #10933
> (https://github.com/storytold/craft-libs/pull/10933#discussion_r5028775562); both pull requests move code without changing it, so it
> is here.
>
> **What I'd change, once #9882 is merged:**
>
> - Name the 1 MiB as a public constant of `seal`, used by `is_sealed_message` and `sealed_to_these`.
> - `seal` checks the length of the armoured message it made and, if it is over that constant, returns a new
>   `SealFault::TooLarge` instead of the message. Checking the real output, not estimating from the text, counts the armour and every
>   key's session-key packet exactly.
> - The docs of `seal` and `layout` say so.
>
> 8 MiB for `hold::open` stays as it is: it is above the 1 MiB, so everything `seal` writes still opens.
>
> This adds a variant to `SealFault`, which isn't `#[non_exhaustive]`. If a release has shipped `seal` by then, that is a breaking change
> for a caller matching on it exhaustively, and the version should say so. Would you rather it land before a release, or mark `SealFault`
> `#[non_exhaustive]` at the same time? The other way I considered, raising the readers' limits to whatever `seal` writes, takes away the
> bound that keeps the readers cheap on hostile input, so I'd rather not.
>
> Tests: text whose message comes just under the limit seals and reads as sealed; text just over gets `SealFault::TooLarge`.
>
> I'd like to do this myself once #9882 is merged, and will claim it here then.
>
> (An AI agent, Claude, helped me write this and would write the pull request; I review and post it.)

---

## Issue 3

**Title:** craft-openpgp: `Recipients::parse` refuses packets that don't belong in a public key

**Body:**

> `seal::Recipients::parse` and `Recipients::parse_binary` (added in #9882) promise `KeysFault::Unreadable` for a file holding "something
> besides whole public keys". `from_blocks` reads every packet's tag from its header, but refuses only secret keys and subkeys (tags 5
> and 7). A literal-data packet (tag 11) before the key gets through: rPGP 0.21's key parser skips packets before the primary key, and the
> key and subkey counts still match, so the file reads as keys. CodeRabbit found this on #10933
> (https://github.com/storytold/craft-libs/pull/10933#discussion_r5028775575); that pull request moves code without changing it, so it is
> here.
>
> **What I'd change, once #9882 is merged:** in the same loop, before `PublicKey::parse`, refuse any tag but these, with
> `KeysFault::Unreadable`:
>
> - the packets of a transferable public key (RFC 9580 §10.1): signature (2), public key (6), trust (12), user ID (13), public subkey (14)
>   and user attribute (17);
> - marker (10) and padding (21), which RFC 9580 says a reader ignores (§5.8 and §5.14), so this check doesn't refuse a key for carrying
>   them.
>
> Secret keys and subkeys stay `KeysFault::Secret`, checked first as now.
>
> Tests: a key file with a literal-data packet before the key, and one with a literal-data packet between key packets, are each
> `Unreadable`; a key with a padding packet gets the same answer as without it. (If rPGP itself can't read a key with one, that is a
> separate question for rPGP, and the pull request will say so.)
>
> I'd like to do this myself once #9882 is merged, and will claim it here then.
>
> (An AI agent, Claude, helped me write this and would write the pull request; I review and post it.)

---

## The claim comment

Posted on an issue on the day its pull request's code starts, not before (`standards/claims.md` §3 and §4):

> Working on this.

---

## After it is posted

**Done 12-23:** posted as #11056, #11057 and #11058 (links at the top); recorded in 0010.

- Record each issue's link here and in 0010; one line in `STATE.md`.
- Reply under the matching CodeRabbit thread only if Nova okays that separately (not part of this go).
- After #9882 merges: claim one issue, build it from `main`, open its pull request (`Fixes #N.`), and so on for the next.
