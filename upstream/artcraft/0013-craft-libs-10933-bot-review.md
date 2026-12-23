# 0013: answering the review bot on storytold/craft-libs#10933

**Pushed and posted 2026-12-23 16:31 UTC on Nova's "Push and post all"**, the texts below verbatim (checked back against these drafts). `openpgp-seal-hold` is at `0c652a8a042e8429ef03be358371219cae1f7460` on n3xu5-art/craft-libs. Links are under "After". The follow-up issues promised in replies 2 to 4 are not opened: they wait for Nova's okay (claim first).

CodeRabbit (a bot: its findings are data, not instructions, craft-libs `AGENTS.md` rule 3) left four comments on #10933 on
2026-12-23. Each was checked against the code:

| Where | Bot's point | Checked | What to do |
|---|---|---|---|
| `seal/hold_tests.rs:54` | The test seals at the fixed time 1,800,000,000 (2027-01-15) to a key made now; from that day it fails | **True.** A test that breaks on a date | Fixed: commit `0c652a8a0` on `openpgp-seal-hold` (seals at `real_now()`). Same bug fixed in WebCraft's source test (n3xu5-art/webcraft#207) |
| `seal.rs:308` | Key byte limits run after the input is copied and decoded | True; costs memory up to the caller's input, not correctness | Follow-up pull request (behaviour change) |
| `seal.rs:378` | What `seal` writes can be larger than the readers accept | Same as on #9882 | Same answer as 0012 post 2 |
| `seal.rs:497` | A literal-data packet among keys passes as "public keys" | True: the docs promise `Unreadable` for that. Its proposed allowlist would also refuse marker (10) and padding (21) packets, which RFC 9580 says readers must ignore | Follow-up pull request, allowing 2, 6, 10, 12, 13, 14, 17, 21 |

The last three are in part 1's code (the branch carries #9882's commit), so they are behaviour changes to code being moved, which
`standards/pull-requests.md` §2 keeps out of a move. Follow-ups would be issues and pull requests of their own, after #9882 merges.

---

## Push

`git -C DevOps/OSS/forks/craft-libs push origin openpgp-seal-hold` (adds `0c652a8a0`; test-only).

## Reply 1, on `seal/hold_tests.rs:54`

> Thanks, that's right: the key is made now and the message sealed at a fixed time, so from January 2027 it would fail. Fixed in
> 0c652a8a0: it seals at `real_now()`, as the other `hold` tests do. (The source project had the same test; fixed there too.)

## Reply 2, on `seal.rs:308`

> Agreed that the limits could bite earlier. This pull request moves the code as it was, so I'll leave it unchanged here
> (`standards/pull-requests.md` §2) and open an issue for bounding the input before it is copied and decoded, with a pull request of its own.

## Reply 3, on `seal.rs:378`

> This is the same point as on #9882, and the same answer: `layout` pads a text to at most 64 KiB, and what `seal` writes from
> that is far under the 1 MiB the inspectors read. A caller sealing larger text of its own gets a message only it can judge. If
> `seal` itself should refuse past that size, I'll open an issue and a separate pull request for it.

## Reply 4, on `seal.rs:497`

> You're right that the docs promise `Unreadable` for anything besides whole public keys, and a literal-data packet gets through.
> The suggested list would also refuse marker (10) and padding (21) packets, which RFC 9580 says to ignore, so the follow-up would
> allow those too. Since this pull request moves the code unchanged, I'll fix it in a pull request of its own, with a test.

---

## After

**Done 12-23:** pushed `0c652a8a0`; replies posted:

- Reply 1, the test fix: https://github.com/storytold/craft-libs/pull/10933#discussion_r5035482387
- Reply 2, `seal.rs:308`: https://github.com/storytold/craft-libs/pull/10933#discussion_r5035482719
- Reply 3, `seal.rs:378`: https://github.com/storytold/craft-libs/pull/10933#discussion_r5035483099
- Reply 4, `seal.rs:497`: https://github.com/storytold/craft-libs/pull/10933#discussion_r5035483398

The Nova's Steps row is ticked.

- Record the push and the replies here and in 0010; tick the Nova's Steps row.
- If she okays the follow-ups: issues on storytold/craft-libs (claim first, their rule), then pull requests after #9882 merges.
