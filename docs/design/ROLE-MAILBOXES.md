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
   n3xu5-box: `role_addresses = ["abuse", "security", "webmaster", "postmaster"]`, and restart.
2. Deploy email-gate (`workers/email-gate/README.md`, "Deploying").
3. Send a test message to abuse@n3xu5.art from outside.
4. Register the connector's client, like the calendar's (`docs/CONNECTOR-CALENDAR.md` step 3),
   with `--id claude-inbox --label "Claude inbox" --scope inbox`, and add it in Claude as a second
   custom connector named `n3xu5 inbox`, URL `https://n3xu5.art/mcp`.

No DNS change: n3xu5.art's mail already reaches email-gate.

## Later

When Stalwart (RS-42) replaces email-gate, role routing moves there; the table and the tools stay.
An admin page for role mail on `/admin` is the obvious next step for people who aren't Claude.
