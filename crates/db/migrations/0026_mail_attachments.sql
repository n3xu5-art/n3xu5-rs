-- Attachments to incoming mail (email-gate, through /internal/mail): each is its own encrypted
-- object, tied to its message. Lists show only rows without a parent.
ALTER TABLE mail_objects ADD COLUMN parent_id INTEGER REFERENCES mail_objects(id) ON DELETE CASCADE;
