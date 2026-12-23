# Abuse reports slow a member down

Status: built 2026-11-27 (`crates/web/src/abuse.rs`, migration 0032, `tests/abuse_slowdown.rs`); live since the 2026-12-02 deploy (`a624eb8`, migrations 0027 to 0035, `docs/TEST-DEPLOY.md`). Was: not deployed. This is queue row 39, which comes from D-52 (`tasks/00-RESTACK.md`).

*As built:* mail addresses are read by `safety::addresses` and owned through `mail_bridge::resolve` (so crew addresses count too), rather than inside `safety::resolve`, which now skips addresses. The slowed bucket is `Bucket::Slowed` in the existing limiters. The "can still read over JMAP" test checks the webmail inbox instead; the send check sits only in the two send paths, so reads can't hit it.

D-52 removed the per-member mail cap and the new-account wait. The decision was Nova's: limits protect security, not usage. What replaces those caps is people, not counters. When several different members report the same member, that member is slowed down (not stopped) until an admin looks. Nova chose that behaviour on 11-27: "Slow down, admin decides".

## 1. What exists today

- **The form.** `/report` (`apps/policy.rs`) files each report as a support ticket. Its "where" field is free text. Anyone can report, signed in or not. The ticket keeps the reporter's `user_id` when they are signed in.
- **The parser.** CP-11 (`apps/safety.rs`) already turns "where" into members, using `safety::resolve`. It reads page addresses on a members' domain (`bob.n3xu5.art`, `https://bob.n3xu5.art/p/zine`) and bare handles. A bare handle counts when it is written `@bob`, or when it is the whole field.

The one thing missing for this row is mail addresses. Mail is what the slow-down mostly covers, so `bob@<email_domain>` has to name bob too.

## 2. Naming the member

- **Extend `safety::resolve`.** It should also read `handle@<email_domain>`, with or without `mailto:`. It returns the same `Target { handle, slug: "*" }` a bare handle gives. CP-11 gains the same reading, which it should have anyway.
- **The form doesn't change.** People already paste an address, and no new field means nothing new to learn.
- **Record each report.** When a report is filed, every member it resolves to gets a row in a new table, `report_targets`. Each row holds the ticket, the member and the reporter. A report that names nobody here is still a ticket, as now.

## 3. Who counts

A report counts toward a slow-down only when the reporter:

1. **is signed in.** A guest's report is still a ticket, but it can't slow anyone.
2. **isn't the member being reported.**
3. **has an account at least 7 days old.** Sign-up is open, so without this one person could make three accounts in a minute and slow anyone down. This is a security limit in D-52's sense: it limits the weight of a report, not anyone's use of the service.
4. **is counted once per member,** however many times they report that member.

A report of any kind counts, including "other". The admin is the filter for mistaken reports, and keeping the rule the same for every kind keeps it simple. Kinds `child-abuse` and `trafficking` keep their own faster paths as well (the CP-11 hold, and the urgent alert).

## 4. When a member is slowed

A member is slowed when **at least 3 distinct reporters** who count (§3) have reports on them that are either:

- **open** (not decided) and filed within the last **30 days**, or
- **upheld** by an admin. Upheld reports don't age out.

Nothing is stored as "slowed". The state is worked out from the rows whenever it is needed, so there is no flag to fall out of step with the reports.

If no admin acts, open reports age out after 30 days and the slow-down lifts by itself. That way a slow-down never goes on indefinitely without a person deciding it should.

## 5. How slow, and what it slows

The slow-down applies to **one outbound message a minute, keyed by member.** It's a new limiter bucket, `Bucket::Slowed`, keyed by user id. The bucket is only consulted when the member is slowed.

**What it covers.** Only what reaches other people:

- the member's mail sends (`apps/mail_send.rs`);
- JMAP `EmailSubmission/set`, once JMAP can send. Today JMAP can't send.

**What it doesn't cover.** Reading their own mail, signing in, and their own pages. Slowing those would protect no one; it would only punish.

> **This is narrower than row 39's wording**, which said "outbound mail and JMAP use". MailCraft makes several JMAP calls just to open a mailbox. One JMAP request a minute would in effect stop the member reading their own mail, and Nova said to slow members down, not stop them. So reads stay free and sends are slowed. Nova can widen the scope by saying so.

**What the member sees.** The send fails with `429` and `Retry-After: 60`. The HTML forms show a line in plain words: "Reports about this account are waiting for an admin. Until then you can send one message a minute." It never says who reported them or how many people did. Telling the member the truth about why their mail is slow is fairer than leaving them to guess.

**Later.** Other outbound paths can call the same check when they're wanted: chat messages, forum posts, group invitations. Each one is a single call, `slowed(db, user)`, before it acts.

## 6. What the admin does

On `/admin/members`, a slowed member shows a **"slowed by reports"** badge. It gives the number of distinct reporters and links each ticket. There are two buttons:

- **Clear:** every open and upheld report on that member is marked `cleared`, and the slow-down lifts. Use it when the reports were wrong.
- **Uphold:** the open reports are marked `upheld`, and the slow-down stays until someone clears it. Use it when the reports were right. Disabling the account is still the existing **disable** button, a separate step.

Each decision records who made it and when.

**Alert.** When a member first crosses the threshold, the operator gets an alert over ntfy: "A member is slowed by reports; see /admin/members." Like the CP-11 alert, it names no one, because the alert channel may be a third-party push service.

## 7. Schema (migration `0032_report_targets.sql`)

```sql
CREATE TABLE report_targets (
  id          INTEGER PRIMARY KEY,
  ticket_id   INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,   -- the member reported
  reporter_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,   -- signed-in reporters only
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  decision    TEXT CHECK (decision IN ('upheld', 'cleared')),           -- NULL while open
  decided_by  INTEGER REFERENCES users(id) ON DELETE SET NULL,
  decided_at  INTEGER,
  UNIQUE (ticket_id, user_id)
);
CREATE INDEX report_targets_live ON report_targets (user_id) WHERE decision IS NULL OR decision = 'upheld';
```

**Rows are only written for reporters who count.** A guest, a self-report or a reporter whose account is under 7 days old gets no row. So the query in §4 only has to count distinct `reporter_id`s.

**Deleting an account removes its rows**, through the cascades. A reporter who leaves stops counting, and a member who leaves takes their reports with them. The tickets stay either way.

## 8. Tests to write

- `resolve` reads `bob@<email_domain>` and `mailto:bob@…` as bob, and ignores other domains' mail.
- Three counted reporters slow a member. Two don't. One reporter filing three times doesn't.
- Reports from a guest, from the member themself, and from a 6-day-old account all fail to count.
- A slowed member's second send within a minute gets `429` with `Retry-After`. Their first send goes through. A member who isn't slowed is never limited (D-52's test stays).
- A slowed member can still sign in and read their mail over JMAP.
- "Clear" lifts the slow-down. "Uphold" keeps it after 30 days. Open reports older than 30 days stop counting.
- The alert fires once when the threshold is crossed, and its text names no member.

## 9. Defaults that are mine, not Nova's

Nova chose "slow down, admin decides". The rest are my defaults, set out here so they are easy to change:

| Default | Value |
|---|---|
| Reporters needed | 3 distinct |
| Window for open reports | 30 days |
| Minimum age of a reporter's account | 7 days |
| Speed while slowed | one message a minute |
| What is slowed | sends only, not JMAP reads (§5) |

## 10. Who builds it

The migration is a guarded path (`crates/db/migrations/`), so the strongest model writes or reviews it (`WORKFLOW.md` §3). The 7-day check and the counting query are also security limits, so they go to the strongest model as well. The `resolve` extension and its tests are bounded work from this note, so OpenCode could take them.
