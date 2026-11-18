-- D-48: a member's posts in the last day and the groups they own are counted before each new one,
-- so those counts need an index each (none of these tables had one on its author or owner).
CREATE INDEX idx_group_posts_author   ON group_posts(author_id, created_at);
CREATE INDEX idx_forum_posts_author   ON forum_posts(author_id, created_at);
CREATE INDEX idx_forum_threads_author ON forum_threads(author_id, created_at);
CREATE INDEX idx_groups_owner         ON groups(owner_id);
