-- A member's own computer calls in with `n3xu5-link` (docs/design/MEDIA-LINKS.md §6) and is known
-- by this: the SHA-256, in hex, of a key shown to its owner once. Null: reached at an address
-- instead, or no key made yet.
ALTER TABLE media_links ADD COLUMN link_key TEXT;
CREATE UNIQUE INDEX media_links_key ON media_links (link_key);
