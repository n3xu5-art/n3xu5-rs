# The role inbox: abuse@, security@, webmaster@ and postmaster@ on n3xu5.art (2026-12-23)

Nova asked for role addresses on n3xu5.art and a way for Claude to watch them, and chose an
inbox inside n3xu5 over forwarding them to Gmail ("n3xu5 inbox", 2026-12-23).

## What it does

- `[mail_bridge] role_addresses` lists the local parts (`["abuse", "security", "webmaster",
  "postmaster"]`). Those handles are already reserved, so no member can hold them.
- Cloudflare Email Routing still hands every address to `workers/email-gate`. When n3xu5d's
  `/internal/mail/rcpt` answers `{"role": "<address>"}`, email-gate sends the message's text to
  `/internal/mail/role`, signed like every bridge request. Attachments are counted, never sent.
- n3xu5d keeps it in `role_mail` (migration 0038) for `role_mail_days` (90 by default); the
  hourly sweep deletes older rows. A replayed delivery is a duplicate, not a copy.
- `/mcp` gains two read-only tools, `list_role_mail` and `get_role_mail`, for a token with the
  new `inbox` scope held by an **admin**. A member who isn't one gets nothing from the scope.
  Links come back defanged (`hxxps://example[.]org`), because abuse reports can point at
  material nobody should open by accident (`alerts.rs` takes the same care).

## The trade

Role mail is **not encrypted** to anyone. Members' mail still is, untouched. Role mail is
addressed to the co-op, and admins (and Claude) have to read it on the server, so it's stored as
text, kept short, and limited to its text part. Deploy day should weigh that.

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
