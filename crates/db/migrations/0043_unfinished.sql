-- One-tap invitations to a member's Jellyfin (docs/design/MEDIA-LINKS.md §10). 0038 to 0040
-- belong to pull requests open when this was written; nothing here depends on them or on 0042.

-- 1: made by an invitation and not finished yet. It has no password, and its sessions are good on
-- /watch and nowhere else (`session::Stage::Watch`). Choosing a password makes it 0 for good.
ALTER TABLE users ADD COLUMN unfinished INTEGER NOT NULL DEFAULT 0 CHECK (unfinished IN (0, 1));

-- user_id: null, an invitation for anyone; set, a new way in for that unfinished account, or the
-- account the invitation made. once_hash: null until it is used, then the SHA-256 of a value from
-- the page that used it, so that page's button pressed twice gets the same answer twice.
ALTER TABLE media_invites ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE media_invites ADD COLUMN once_hash TEXT;
CREATE INDEX media_invites_user ON media_invites (user_id);
-- The note was the owner's own reminder. From here on whoever opens the link is greeted by it.
UPDATE media_invites SET note = '';

-- On the way from /watch to the page at the IdP that finishes an account: good once, for minutes.
-- Only the SHA-256 is kept.
CREATE TABLE account_finishes (
  token_hash  TEXT PRIMARY KEY CHECK (length(token_hash) = 64),
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  expires_at  INTEGER NOT NULL
);
CREATE INDEX account_finishes_user ON account_finishes (user_id);
