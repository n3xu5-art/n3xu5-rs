# The role inbox: abuse@, security@, webmaster@ and postmaster@ on n3xu5.art (2026-12-23)

Nova asked for role addresses on n3xu5.art and a way for Claude to watch them, and chose an
inbox inside n3xu5 over forwarding them to Gmail ("n3xu5 inbox", 2026-12-23).

## What it does

- `[mail_bridge] role_addresses` lists the local parts (`["abuse", "security", "webmaster",
  "postmaster"]`). Those handles are already reserved, so no member can hold them.
- Cloudflare Email Routing still hands every address to `workers/email-gate`. When n3xu5d's
  `/internal/mail/rcpt` answers `{"role": "<address>"}`, email-gate sends the message's text to
  `/internal/mail/role`, signed like every bridge request. Attachments are counted, never sent.
- n3xu5d keeps it in `role_mail` (migration 0040) for `[limits.retention] role_mail_days` (30), or
  `role_mail_opened_days` (7) from when it was first opened; the hourly sweep deletes the rest. A replayed
  delivery is a duplicate, not a copy.
- A letter's text is cut at 64 KiB, and all of it together is at most `[limits.mail] role_mail_total_bytes`
  (64 MiB): anyone can write to these addresses. Past that new mail is refused, its sender hears so, and the
  log says it.
- Every reading through the connector is written in `/admin/log`, once a day for the same thing.
- `/mcp` gains two read-only tools, `list_role_mail` and `get_role_mail`, for a token with the
  new `inbox` scope held by an **admin**. A member who isn't one gets nothing from the scope.
  Links come back defanged (`hxxps://example[.]org`), because abuse reports can point at
  material nobody should open by accident (`alerts.rs` takes the same care).

## All reserved names, and who holds them

Nova asked on 2026-12-30 for access to "all the essential handles", and then: "Passoff/share for those need to exist once we
have democracy/fallback".

**One rule for the names.** `role_addresses = ["*"]` collects the mail to each name under `[inbox …]` in
`crates/core/reserved-names.txt`. A person can edit that list. The names are in five groups: general, safety, security, law
and money. These three get no mail here:

- Names that only send, such as `noreply`, and look-alikes, such as `adm1n`. Mail to them comes back to its sender.
- A name that a member has from before. Their mail stays theirs, sealed.
- A name of a disabled member or a deleted account. Mail to them comes back, and no admin reads it.

**Holders.** Each group has a list of holders (`role_holders`, migration 0057). Only a holder can read the mail of the group.
An admin who holds nothing sees nothing. For each group and each holder, their connector (Claude) can read it or cannot.
Claude has no account of its own there. It reads for a holder, and it cannot send, delete or change anything.

**No login.** Nobody signs in as `support` or `admin`, so no password for these names can leak. A holder reads the mail
at `/admin/inbox`, in their own account. Nothing here sends a letter. When we build answers, the admin log must show who sent
each one.

**To change a holder.** Only a person with access to the server can do it, and the database writes each change in the admin
log:

```bash
n3x inbox hold --db /data/n3xu5.db --handle <handle> --group all --connector
n3x inbox drop --db /data/n3xu5.db --handle <handle> --group money
```

**Later. Not built.**

- *Who can change holders.* Now it is Nova. When n3xu5 has voting members, a vote of these members decides (`VOTES.md`).
- *A holder leaves.* Their account goes, and the database removes them from each list. Each group needs two holders before that
  day, so that no inbox has nobody.
- *A holder does not answer.* If nobody opened the mail of a group for 7 days, the other holders get an alarm. If the group has
  no other holder, the voting members get a message and can vote.
- *A machine alone never gives a person access.* A clock or a program can send an alarm and can ask for a vote. A person must
  do the step that puts a name on the list.
- *A holder who is not an admin.* Now a holder must also be an admin. A fallback team possibly needs the inbox and no more than
  that.

## The trade

Role mail is **not encrypted** to anyone. Members' mail still is, untouched. Role mail is
addressed to the co-op, and Claude has to read it on the server, so it's stored as
text, kept briefly, and limited to its text part. It could be sealed to the admins as tickets are
(OPERATOR-BLIND.md §4.1); Claude couldn't read it then. Deploy day should weigh that.

## Review, 2026-12-26

A second reader, not the author, before merging. Found and fixed: no limit on how much strangers could store; 90
days where 30 or 7 do; readings by an admin's connector left no trace; `sender_checks` took lines the sender
could have written, now only the topmost, the receiving server's own; making links unclickable took time
with the square of their number; old mail stayed if the role addresses were turned off. Sound: who may read
(the scope and an admin's role, asked on every call), the signed bridge, no attachments, members' mail untouched.

## Turning it on (Nova, deploy day)

1. Deploy n3xu5d as usual, then add under `[mail_bridge]` in `/opt/n3xu5d/config.toml` on
   n3xu5-box: `role_addresses = ["*"]`, and restart. Before that, give each group a holder (`n3x inbox hold`, above).
2. Deploy email-gate (`workers/email-gate/README.md`, "Deploying").
3. Send a test message to abuse@n3xu5.art from outside.
4. Register the connector's client, like the calendar's (`docs/CONNECTOR-CALENDAR.md`, "For the operator", step 2),
   with `--id claude-inbox --label "Claude inbox" --scope inbox`, and add it in Claude as a second
   custom connector named `n3xu5 inbox`, URL `https://n3xu5.art/mcp`.

No DNS change: n3xu5.art's mail already reaches email-gate.

## Later

When Stalwart (RS-42) replaces email-gate, role routing moves there; the table and the tools stay.
