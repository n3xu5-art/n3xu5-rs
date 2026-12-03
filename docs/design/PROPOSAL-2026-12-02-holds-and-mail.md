# Proposal: CP-11 holds on addresses, and the shared mail budget

Drafted 2026-12-02 by C from the 12-02 audit (`docs/audit-2026-12-02.md` §5 and §3.4), at
Nova's request. **Proposed, not decided:** both change something Nova decided (CP-11 option (b),
12-01; D-52, 11-27). When she picks, the choice goes into `tasks/00-RESTACK.md` and this file
says "decided".

## 1. A guest's report can freeze a member's whole site (audit #2)

**Decided 12-02 (Nova: "Holds as recommended"), D-55.** Brief RS-139.

**What's true now (`7c14a22`, 12-01).** A child-abuse report holds at once whatever its "where"
gives an address for, before anyone looks. That was the point of option (b): a bare handle only
alerts, "otherwise anyone could freeze anyone". Three things let an address do more than it names:

- Any path on `<handle>.n3xu5.art` other than `/p/<slug>` resolves to `*`, which holds **all** of
  the member's pages and every site of theirs (`safety.rs:113`). So `bob.n3xu5.art/x` freezes
  everything Bob has.
- A hold also stops the member deleting their account (`any_held`).
- `/report` needs no account, one report can list many addresses, and holds aren't de-duplicated.

**Proposed (recommended), in three parts:**

1. **An address holds exactly what it serves, never `*`.** A page's address holds that page; a
   site's address (any path on it) holds that site; a draft's holds that draft; a path that
   serves nothing holds nothing and goes to the operator's list, as a bare handle does now.
   "Hold everything of theirs" stays an operator's button on `/admin/safety`.
2. **One report holds at most 5 things automatically.** Past that, the report is listed for the
   operator and holds nothing at once (a real report rarely names more; a list of hundreds is the
   abuse case). A second report of something already held adds to the record, not a new hold.
3. **Account deletion during a hold:** unchanged. The held items are evidence (preservation), and
   with part 1 a hold is narrow, so a member is blocked from deleting only while something of
   theirs is actually reported.

**Not recommended:** lifting a hold by itself after 72 hours. If the operator is slow and the
report was real, the material goes back up: it fails open in the worst case. Requiring a signed-in,
aged reporter for the automatic hold is also not recommended: people who find abuse material are
often not members, and a report that waits for a person to read it leaves the material up.

**What a member sees:** unchanged ("held for review", 451 to visitors), but only on what was named.

## 2. One member can use up everyone's outgoing mail for a day (audit #7)

**Decided 12-02 (Nova), D-54:** (a) now; (b) once the fair share is in force on 3 days in any 7.

**What's true now (D-52, 11-27).** No per-member cap ("not arbitrarily limit users"). The site-wide
cap stays as a security limiter: 80 sends a day (`RL_SEND_SITE`), under the relay's 100 a day, so
sign-in and recovery codes (which don't count against it) always have room. Since nothing divides
the 80, one member, or anonymous reviewers ringing a site's notes doorbell, can spend all of it,
and everyone else's mail is refused until it refills. Admins are never blocked.

**Options:**

- **(a) Recommended: a fair share only when mail is short.** While more than half the day's
  budget is left, nobody is limited, as D-52 wants. Once it's past half, each member may send at
  most 10 more that day, so no one member can take the rest. The notes doorbell gets its own
  small budget per site (20 a day), outside the members' 80. In ordinary use nobody ever meets a
  limit; it only acts when one sender is taking the shared budget.
- **(b) A bigger relay plan.** Resend's paid tier raises the daily limit by orders of magnitude,
  which makes the shared budget practically unreachable. This costs money each month (Nova's
  call, and the ≤$50/mo budget), and pairs with (a) rather than replacing it: the doorbell still
  needs its own key.
- **(c) A flat per-member cap** (8 a day, a tenth of the budget). Simplest, but it is exactly the
  usage limit D-52 removed. Not recommended.

## What happens next

Nova picks for each part (or says otherwise). C then writes the decision into `00-RESTACK.md`,
amends `MEMBER-SITES.md`, and briefs the change. Part 1 touches `safety.rs` and the privacy page's
CP-11 paragraph, so the strongest model writes it and it ships on a Wednesday with her go.
