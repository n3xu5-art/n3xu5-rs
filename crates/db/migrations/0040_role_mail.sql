-- Role addresses (docs/design/ROLE-MAILBOXES.md): mail to the co-op's abuse@, webmaster@,
-- security@ and postmaster@. Unlike members' mail it isn't encrypted to anyone: it's addressed
-- to the co-op, admins read it, and Claude reads it through `/mcp` with the `inbox` scope. Only
-- the text part is kept, never attachments, and rows go after `[limits.retention] role_mail_days`,
-- or sooner once somebody has opened them (`role_mail_opened_days`).
CREATE TABLE role_mail (
  id          INTEGER PRIMARY KEY,
  -- email-gate's id for the message, so a replayed delivery is a duplicate, not a copy.
  msg_key     TEXT NOT NULL UNIQUE,
  address     TEXT NOT NULL,
  sender      TEXT NOT NULL,
  subject     TEXT NOT NULL,
  -- The message's own Date header, as sent; not trusted for ordering.
  sent_at     TEXT NOT NULL DEFAULT '',
  received_at INTEGER NOT NULL,
  -- What Cloudflare's Authentication-Results said: 'spf=pass dkim=fail', or ''.
  auth        TEXT NOT NULL DEFAULT '',
  body        TEXT NOT NULL,
  attachments INTEGER NOT NULL DEFAULT 0,
  -- When its whole text was first read; NULL until then.
  opened_at   INTEGER
);
CREATE INDEX role_mail_received ON role_mail(received_at);
