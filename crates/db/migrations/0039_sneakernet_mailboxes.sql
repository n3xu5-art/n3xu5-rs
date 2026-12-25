-- SN-4b (queue row 74, SNEAKERNET §5.4): mailboxes a member registers, so bundles left at the drop
-- for them wait in that member's inbox instead of the public drop. `mailbox` is the 26 base32
-- letters after `dtn://sn/`, worked out from the mailbox key the member gave (sneakernet SPEC §2.1);
-- the key itself is not kept. A mailbox belongs to one member at most.
CREATE TABLE sneakernet_mailboxes (
  mailbox  TEXT PRIMARY KEY CHECK (length(mailbox) = 26 AND mailbox NOT GLOB '*[^a-z2-7]*'),
  user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  added_at INTEGER NOT NULL
);
CREATE INDEX sneakernet_mailboxes_user ON sneakernet_mailboxes(user_id);
