PRAGMA defer_foreign_keys=TRUE;
CREATE TABLE users (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  handle      TEXT NOT NULL UNIQUE COLLATE NOCASE,
  
  
  pass_hash   TEXT NOT NULL,                 
  role        TEXT NOT NULL DEFAULT 'user' CHECK (role IN ('user','crew','admin')),
  pgp_pubkey  TEXT,                          
  pgp_fpr     TEXT,                          
  invited_by  INTEGER REFERENCES users(id),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  disabled    INTEGER NOT NULL DEFAULT 0
, cal_token TEXT, js_enabled INTEGER NOT NULL DEFAULT 0, udk_wrapped TEXT, udk_created_at INTEGER, files_quota INTEGER, home_domain TEXT DEFAULT 'n3xu5.art', udk_pass_kdf TEXT, udk_pass_wrapped TEXT, data_pubkey TEXT, data_privkey_wrapped TEXT);
INSERT INTO "users" ("id","handle","pass_hash","role","pgp_pubkey","pgp_fpr","invited_by","created_at","disabled","cal_token","js_enabled","udk_wrapped","udk_created_at","files_quota","home_domain","udk_pass_kdf","udk_pass_wrapped","data_pubkey","data_privkey_wrapped") VALUES(1,'alice','pbkdf2$100000$c2FsdHNhbHRzYWx0c2FsdA$aGFzaGhhc2hoYXNoaGFzaA','crew',replace('line1\nline2 ''quoted''','\n',char(10)),NULL,NULL,1790000000,0,NULL,0,NULL,NULL,NULL,'n3xu5.art',NULL,NULL,NULL,NULL);
INSERT INTO "users" ("id","handle","pass_hash","role","pgp_pubkey","pgp_fpr","invited_by","created_at","disabled","cal_token","js_enabled","udk_wrapped","udk_created_at","files_quota","home_domain","udk_pass_kdf","udk_pass_wrapped","data_pubkey","data_privkey_wrapped") VALUES(2,'bob','pbkdf2$100000$c2FsdHNhbHRzYWx0c2FsdA$aGFzaGhhc2hoYXNoaGFzaA','user',NULL,NULL,1,1790000100,0,NULL,0,NULL,NULL,NULL,'n3xu5.art',NULL,NULL,NULL,NULL);
CREATE TABLE grants (
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  scope       TEXT NOT NULL,
  level       TEXT NOT NULL DEFAULT 'read' CHECK (level IN ('read','write','manage')),
  granted_by  INTEGER REFERENCES users(id),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (user_id, scope)
);
CREATE TABLE sessions (
  token_hash  TEXT PRIMARY KEY,              
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  stage       TEXT NOT NULL DEFAULT 'full' CHECK (stage IN ('pgp','full')),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  expires_at  INTEGER NOT NULL,
  label       TEXT
);
INSERT INTO "sessions" ("token_hash","user_id","stage","created_at","expires_at","label") VALUES('abc',2,'full',1793821981,1999999999,'laptop');
CREATE TABLE pgp_challenges (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  nonce_hash  TEXT NOT NULL,                 
  expires_at  INTEGER NOT NULL,
  used        INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE invites (
  code_hash   TEXT PRIMARY KEY,              
  role        TEXT NOT NULL DEFAULT 'user' CHECK (role IN ('user','crew')),
  scope       TEXT,                          
  group_id    INTEGER,                       
  created_by  INTEGER NOT NULL REFERENCES users(id),
  used_by     INTEGER REFERENCES users(id),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  expires_at  INTEGER
);
CREATE TABLE crew_emails (
  address     TEXT PRIMARY KEY COLLATE NOCASE, 
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  forward_to  TEXT NOT NULL,                   
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE mail_groups (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  name        TEXT NOT NULL UNIQUE COLLATE NOCASE,   
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE group_members (
  group_id    INTEGER NOT NULL REFERENCES mail_groups(id) ON DELETE CASCADE,
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  added_at    INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (group_id, user_id)
);
CREATE TABLE group_aliases (
  address     TEXT PRIMARY KEY COLLATE NOCASE,        
  group_id    INTEGER NOT NULL REFERENCES mail_groups(id) ON DELETE CASCADE,
  forward_to  TEXT,                                   
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE board_posts (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  author_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE SET NULL,
  author_handle TEXT NOT NULL,
  body_ct       TEXT NOT NULL,                 
  created_at    INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE messages (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  body        TEXT NOT NULL,
  ip_hash     TEXT,                          
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  read        INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE mail_objects (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  r2_key       TEXT NOT NULL,                 
  enc_meta     TEXT NOT NULL,                 
  size         INTEGER NOT NULL DEFAULT 0,    
  received_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  read         INTEGER NOT NULL DEFAULT 0,
  deleted_at   INTEGER                        
);
INSERT INTO "mail_objects" ("id","user_id","r2_key","enc_meta","size","received_at","read","deleted_at") VALUES(1,2,'2/7d1f2a6c-0000-4000-8000-000000000001','META',5,1793821981,0,NULL);
CREATE TABLE sso_clients (
  rp_id         TEXT PRIMARY KEY,
  secret_hash   TEXT NOT NULL,
  redirects     TEXT NOT NULL,
  require_scope TEXT NOT NULL DEFAULT '',
  label         TEXT NOT NULL DEFAULT ''
, oidc INTEGER NOT NULL DEFAULT 0, pkce_optional INTEGER NOT NULL DEFAULT 0);
CREATE TABLE sso_tickets (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  ticket_hash  TEXT NOT NULL UNIQUE,
  rp           TEXT NOT NULL,
  user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  handle       TEXT NOT NULL,
  role         TEXT NOT NULL,
  scope        TEXT NOT NULL DEFAULT '',
  redirect_uri TEXT NOT NULL,
  used         INTEGER NOT NULL DEFAULT 0,
  expires_at   INTEGER NOT NULL
);
CREATE TABLE key_rotations (
  user_id     INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
  new_pubkey  TEXT NOT NULL,
  new_fpr     TEXT NOT NULL,
  nonce_hash  TEXT NOT NULL,
  expires_at  INTEGER NOT NULL
);
CREATE TABLE projects (
  id         TEXT PRIMARY KEY,                 
  name       TEXT NOT NULL,                    
  created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE events (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  project     TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  title       TEXT NOT NULL,
  descr       TEXT NOT NULL DEFAULT '',
  location    TEXT NOT NULL DEFAULT '',
  starts_at   INTEGER NOT NULL,                
  ends_at     INTEGER,                         
  visibility  TEXT NOT NULL DEFAULT 'crew',    
  chat_url    TEXT NOT NULL DEFAULT '',        
  uid         TEXT NOT NULL,                   
  created_by  INTEGER NOT NULL REFERENCES users(id),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  
  type        TEXT NOT NULL DEFAULT 'event',   
  parent_id   INTEGER REFERENCES events(id) ON DELETE SET NULL,
  duration_minutes INTEGER,                    
  recurrence  TEXT                             
);
CREATE TABLE event_actions (
  event_id   INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  handle     TEXT NOT NULL,
  stance     TEXT,                             
  rsvp       TEXT,                             
  updated_at INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (event_id, user_id)
);
CREATE TABLE calendar_shares (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id    INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  shared_by   INTEGER NOT NULL REFERENCES users(id),
  shared_with INTEGER NOT NULL REFERENCES users(id),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  UNIQUE(event_id, shared_with)
);
CREATE TABLE forum_forums (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  category    TEXT NOT NULL,
  title       TEXT NOT NULL,
  descr       TEXT NOT NULL DEFAULT '',
  sort        INTEGER NOT NULL DEFAULT 0,
  read_role   TEXT NOT NULL DEFAULT 'user',
  post_role   TEXT NOT NULL DEFAULT 'user',
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
INSERT INTO "forum_forums" ("id","category","title","descr","sort","read_role","post_role","created_at") VALUES(1,'Community','Announcements','News from the admins.',0,'user','admin',1793821981);
INSERT INTO "forum_forums" ("id","category","title","descr","sort","read_role","post_role","created_at") VALUES(2,'Community','General','Anything goes.',1,'user','user',1793821981);
INSERT INTO "forum_forums" ("id","category","title","descr","sort","read_role","post_role","created_at") VALUES(3,'Crew','Crew room','Crew and admins only.',0,'crew','crew',1793821981);
CREATE TABLE forum_threads (
  id               INTEGER PRIMARY KEY AUTOINCREMENT,
  forum_id         INTEGER NOT NULL REFERENCES forum_forums(id) ON DELETE CASCADE,
  title            TEXT NOT NULL,
  author_id        INTEGER REFERENCES users(id) ON DELETE SET NULL,
  author_handle    TEXT NOT NULL,
  created_at       INTEGER NOT NULL DEFAULT (unixepoch()),
  last_post_at     INTEGER NOT NULL DEFAULT (unixepoch()),
  last_post_handle TEXT NOT NULL DEFAULT '',
  reply_count      INTEGER NOT NULL DEFAULT 0,
  pinned           INTEGER NOT NULL DEFAULT 0,
  locked           INTEGER NOT NULL DEFAULT 0,
  deleted_at       INTEGER
);
CREATE TABLE forum_posts (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  thread_id     INTEGER NOT NULL REFERENCES forum_threads(id) ON DELETE CASCADE,
  author_id     INTEGER REFERENCES users(id) ON DELETE SET NULL,
  author_handle TEXT NOT NULL,
  body          TEXT NOT NULL,
  created_at    INTEGER NOT NULL DEFAULT (unixepoch()),
  edited_at     INTEGER,
  deleted_at    INTEGER
);
CREATE TABLE oidc_codes (
  code_hash      TEXT PRIMARY KEY,
  client_id      TEXT NOT NULL,
  user_id        INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  redirect_uri   TEXT NOT NULL,
  scope          TEXT NOT NULL DEFAULT '',
  nonce          TEXT NOT NULL DEFAULT '',
  code_challenge TEXT NOT NULL,
  auth_time      INTEGER NOT NULL,
  used           INTEGER NOT NULL DEFAULT 0,
  expires_at     INTEGER NOT NULL
);
CREATE TABLE oidc_tokens (
  token_hash TEXT PRIMARY KEY,
  client_id  TEXT NOT NULL,
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  scope      TEXT NOT NULL DEFAULT '',
  expires_at INTEGER NOT NULL
);
CREATE TABLE financials_ledger (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  entry_date    TEXT NOT NULL,                          
  description   TEXT NOT NULL,                          
  direction     TEXT NOT NULL CHECK (direction IN ('in','out')),
  amount_usd    REAL NOT NULL,                           
  currency      TEXT NOT NULL DEFAULT 'USD',             
  amount_native REAL,                                    
  created_by    INTEGER REFERENCES users(id),
  created_at    INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE tickets (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  token       TEXT NOT NULL UNIQUE,               
  user_id     INTEGER REFERENCES users(id),       
  contact     TEXT NOT NULL DEFAULT '',           
  subject     TEXT NOT NULL,
  status      TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','in_progress','resolved','closed')),
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  updated_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE ticket_messages (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  ticket_id   INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
  author      TEXT NOT NULL,                       
  body        TEXT NOT NULL,
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE user_pages (
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  slug        TEXT NOT NULL DEFAULT '',        
  title       TEXT NOT NULL DEFAULT '',
  r2_key      TEXT NOT NULL,                   
  format      TEXT NOT NULL DEFAULT 'md' CHECK (format IN ('md','html')),
  bytes       INTEGER NOT NULL DEFAULT 0,      
  published   INTEGER NOT NULL DEFAULT 1,
  updated_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY (user_id, slug)
);
INSERT INTO "user_pages" ("user_id","slug","title","r2_key","format","bytes","published","updated_at") VALUES(2,'','home','2/_home','md',7,1,1793821981);
CREATE TABLE user_files (
  id          INTEGER PRIMARY KEY,
  user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  r2_key      TEXT NOT NULL,
  name_ct     TEXT NOT NULL,
  size        INTEGER NOT NULL,
  uploaded_at INTEGER NOT NULL DEFAULT (unixepoch())
);
INSERT INTO "user_files" ("id","user_id","r2_key","name_ct","size","uploaded_at") VALUES(1,2,'u/2/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bin','AAAAAAAAAAAAAAAAAAAAAAAA',6,1793821981);
CREATE TABLE chat_messages (id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT, body TEXT);
INSERT INTO "chat_messages" ("id","room","body") VALUES(1,'r','gone');
DELETE FROM sqlite_sequence;
INSERT INTO "sqlite_sequence" ("name","seq") VALUES('forum_forums',3);
INSERT INTO "sqlite_sequence" ("name","seq") VALUES('users',2);
INSERT INTO "sqlite_sequence" ("name","seq") VALUES('mail_objects',1);
INSERT INTO "sqlite_sequence" ("name","seq") VALUES('chat_messages',1);
CREATE INDEX idx_board_created ON board_posts(created_at);
CREATE INDEX idx_mail_user ON mail_objects(user_id, received_at);
CREATE INDEX idx_mail_user_live ON mail_objects(user_id, deleted_at, received_at);
CREATE INDEX idx_sessions_user   ON sessions(user_id);
CREATE INDEX idx_challenges_user ON pgp_challenges(user_id);
CREATE INDEX idx_grants_scope    ON grants(scope);
CREATE INDEX idx_sso_tickets_hash ON sso_tickets(ticket_hash);
CREATE INDEX idx_events_project ON events(project, starts_at);
CREATE INDEX idx_events_parent  ON events(parent_id);
CREATE INDEX idx_cal_shares_user ON calendar_shares(shared_with);
CREATE INDEX idx_forum_threads_forum ON forum_threads(forum_id, pinned DESC, last_post_at DESC);
CREATE INDEX idx_forum_posts_thread ON forum_posts(thread_id, id);
CREATE INDEX idx_oidc_codes_exp ON oidc_codes(expires_at);
CREATE INDEX idx_oidc_tokens_exp ON oidc_tokens(expires_at);
CREATE INDEX idx_ledger_date ON financials_ledger(entry_date);
CREATE INDEX idx_tickets_status ON tickets(status, updated_at);
CREATE INDEX idx_ticket_messages_ticket ON ticket_messages(ticket_id, created_at);
CREATE UNIQUE INDEX idx_users_cal_token ON users(cal_token) WHERE cal_token IS NOT NULL;
CREATE INDEX idx_user_files_user ON user_files(user_id, id);
CREATE TRIGGER crew_emails_role_guard
BEFORE INSERT ON crew_emails
WHEN (SELECT role FROM users WHERE id = NEW.user_id) NOT IN ('crew','admin')
BEGIN
  SELECT RAISE(ABORT, 'email addresses are crew/admin only');
END;