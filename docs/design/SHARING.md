# Sharing: one model for who can see what (design, 2026-12-16)

**Status (2027-01-01):** C designed this on 2026-12-16. RS-145 steps 1 to 3 are live since 2026-12-30 (#82, migration
0038). Step 4, the share sheet, is merged: §11 tells how it works.

Step 5, links to encrypted files, is built for one file
in My Drive: §12 tells how it works and what is next. Step 6, the drop migration, must wait until one week after
the deploy of #82. The build is RS-145 (queue row 70). This is decision **D-57** in `tasks/00-RESTACK.md`.

**Nova's want (12-16):** every object a member owns is ruled by *public*, *private*, *shared by
link* and *shared with people the owner manages*, where the last two are versions of the first two.

**The answer in one paragraph.** Every member-owned object is **private** unless its owner says
otherwise. The owner widens it with **shares**: one row per grant, in one `shares` table, each
naming *who* (anyone; every member; a person; a group; whoever holds a link) and *what they may do*
(read, comment, write, manage). "Public" is a share to *anyone*. "Shared by link" is a share to a
link's holders. "Shared with managed people" is a share to people or groups. An object with no
shares is private. Containers pass their shares down (a calendar to its events, a folder to its
files, a site to its drafts). One function answers "may this caller do this to this object?", and
every route, feed and connector asks it.

## 1. What exists today (survey, 2026-12-16, at `ea5d953`)

Each object type grew its own notion of audience. Seven mechanisms, four vocabularies:

| Object | Who can see it | Where |
|---|---|---|
| Calendar events | `events.visibility`, `'public'` or `'crew'`, default `'crew'` | `crates/db/migrations/0001_baseline.sql:137` |
| Calendar events, one person | `calendar_shares` (event, shared_by, shared_with): an owner adds a member by handle | `0001_baseline.sql:157`; `crates/web/src/apps/calendar.rs:1520-1545` (add), `:1588` (remove) |
| Project calendars ("crew") | `grants` rows with scope `crew:<project>`; admins see every project | `0001_baseline.sql:19`; `calendar.rs:146-160` (`is_crew`), `:128-140` (`project_ids`) |
| A member's calendar feed | `users.cal_token`, a secret in the URL `/cal/me/<token>.ics`, **stored as is** (since 12-16: its SHA-256, shown once) | `0001_baseline.sql:18`; `calendar.rs:209-220`, `:977` |
| Member pages | `user_pages.published`, **default 1**: saving a page publishes it. The only gate is per member (pages by request, 11-06) | `0001_baseline.sql:253`; `crates/web/src/apps/account.rs:511-527` (`may_publish`), `:604`; `crates/web/src/user_pages.rs:180` |
| Drive and group files | A share moves the item into a key group (`groups` kind `shared`); access is membership plus the group key wrapped to each member | `crates/db/migrations/0019_groups.sql`, `0020_drive_folders.sql`; `docs/design/DRIVE.md` §2, `GROUPS.md` §1 |
| Member sites | `site_people` (owner, editor, with invites); live version public; drafts at `<secret>.drafts.n3xu5.art`, the secret's SHA-256 in `site_versions.secret_hash`, `expires_at`, relink and close | `crates/db/migrations/0033_sites.sql:25-34`, `:40-55`; `docs/design/MEMBER-SITES.md` §2, §5.1 (`link`, `close`), §7 (90-day links) |
| The MCP connector | Says `private` where the database says `crew`, both ways | `crates/web/src/mcp.rs:430` (reply), `:506-511` (arguments), fixed 12-16 |

The forum's `read_role` (`0001_baseline.sql:171`) belongs to the instance, not to a member, and is
out of scope (§9).

**What the survey found wrong**, beyond having seven ways:

1. **The calendar's access checks disagree with each other.** `event_visible` (`calendar.rs:1140-1157`)
   admits public, crew, the creator and anyone in `calendar_shares`. But the single-event `.ics`
   (`:926`) and RSVP (`:1462`) admit only public and crew, so a person an event was shared with can
   see it and can't answer it or subscribe to it. The token feed (`:991`) leaves out events shared
   with the member and events they made in someone else's project; the dashboard list (`:1075-1100`)
   and the MCP list (`:1764-1769`) include both. Five checks, three answers. (Fixed ahead of RS-145 on
   12-17: every list and feed uses one condition, `seen_by`, and every single read its one-event form,
   `may_see`, both in `calendar.rs`.)
2. **`cal_token` is stored in the clear** (fixed ahead of RS-145 on 12-16: it now holds the link's SHA-256, existing links hashed at startup) (`calendar.rs:977` compares it directly), while draft-link
   secrets are stored hashed (`0033_sites.sql:38-39`). A database leak leaks every feed.
3. **Pages are public on save.** `user_pages.published` defaults to 1 and `save_page` never sets it
   (`account.rs:604`), so there is no private page and no way to show a draft page to one person.
   That breaks the bar "private by default, sharing explicit" (UX and privacy bar, 11-06).
4. **"public" means two things.** The MCP tool tells clients a public event reaches "every n3xu5
   member, and the public feeds" (`mcp.rs:264`); the project `.ics` feed (`calendar.rs:958`) serves
   it to anyone with no sign-in. Anyone is the true answer. (The MCP tool's wording fixed 12-17.)
5. **No link shares outside sites, no people shares outside events and sites, no public outside
   events, pages and sites.** Each gap is where a type's own mechanism stopped.

## 2. The vocabulary

Two axes, as Nova put them: **audience** and **how access is granted**. They collapse into one
list of grantees, because "public" is just the widest grant.

### 2.1 Grantees: who a share is for

| Grantee | Means | Nova's word | Information class (§7) |
|---|---|---|---|
| `anyone` | anyone on the internet, signed in or not | public | C0 |
| `members` | anyone signed in to this instance | shared (managed), a built-in group | C1 |
| `group` | the members of one group the owner manages (`groups.id`) | shared (managed) | C1 |
| `person` | one member (`users.id`) | shared (managed) | C2 |
| `link` | whoever holds one secret link | shared (link) | C0 at worst (forwardable) |

**Private** is the absence of shares: only the owner, and owners of a container it sits in (§3.3).

What the owner sees is the widest grantee present, in plain words: *Public*, *Members*, *Shared*
(with a count of people and groups), *Anyone with the link*, *Private*. An object can carry several
shares at once (two people and a link); the label names the widest and the share sheet lists all.

### 2.2 Roles: what a share allows

Reusing `grants.level`'s words (`0001_baseline.sql:22`) plus one:

| Role | May | Notes |
|---|---|---|
| `read` | see it, download it, subscribe to it, RSVP to an event | the default for every new share |
| `comment` | `read`, and leave notes (site drafts' review notes, MEMBER-SITES §8; later comments in office docs) | the most a link may carry |
| `write` | `comment`, and change it | people and groups only |
| `manage` | `write`, and change its shares, delete it | people only; the owner always has it |

`anyone` and `members` shares are `read` only. `link` shares are `read` or `comment`, never
`write` or `manage`: a bearer secret travels too easily to edit with (Google allows edit links;
we don't, and say so in the sheet).

### 2.3 Rules every object follows

1. **Private by default.** Every new object, every type, starts with no shares. Making something
   live or public is a separate, explicit act (a site's go-live approval already is: D-53).
2. **Widening asks; narrowing doesn't.** Adding `anyone`, `members` or a link shows a one-line
   confirmation saying who will be able to see it; removing any share happens at once.
   PROTECTION-MODES.md §3 rule 4, applied per object.
3. **Strangers get 404, never 403**, on every object, as GROUPS.md §2 already does for groups: an
   object's existence isn't theirs to learn. A held object (D-55) answers 451 to everyone but its
   owner, as today.
4. **Publishing is still by request.** `may_publish` (`account.rs:514`) gates adding an `anyone`
   share to pages and sites, nothing else: an event or a file may be made public by any member,
   as events can be today.
5. **No operator bypass.** Admins see member-owned private objects only through a share, like
   anyone else. Their powers over members' things are holds and removals on reports (D-55), which
   act on objects without reading them. Instance-owned objects (project calendars) are a separate
   case (§3.3): admins decide who is on one, and read it only when they're on it.
6. **Sharing with a person is not inviting them.** An event share lets someone see the event; an
   iCalendar `ATTENDEE` (when invitations come) asks them to come. Two things, kept apart.

## 3. Storage: one `shares` table

### 3.1 Why one table and not a column per type

Per-type columns are how we got seven mechanisms: each type would need its own people table, its
own link columns, its own expiry sweep, its own check. One table is one way (AGENTS.md rule 5), one
sweep, one access function, one share sheet, one export. The cost is a polymorphic reference
SQLite can't enforce with a foreign key; §3.4 closes that with triggers. A `visibility` column kept
beside the table "for speed" would be a second source of truth, so there isn't one: an index on
`(object_kind, object_id)` makes "is this public?" one index probe, which is all a page view costs.

The existing `grants` table stays what it is: the instance's own scopes (staff roles, project crew
until §8 moves it). It is not reused, because its key is `(user_id, scope)` and it has no notion of
an object owner, links or expiry.

### 3.2 The table (shape; the migration is RS-145's, written by C)

```sql
CREATE TABLE shares (
  id           INTEGER PRIMARY KEY,
  object_kind  TEXT NOT NULL CHECK (object_kind IN
                 ('calendar','event','page','site','site_version','drive_folder','drive_file','feed')),
  object_id    TEXT NOT NULL,        -- the object's own key as text ('forsythzines', '42', 'me:7')
  grantee      TEXT NOT NULL CHECK (grantee IN ('anyone','members','group','person','link')),
  grantee_id   INTEGER,              -- users.id for person, groups.id for group, NULL otherwise
  role         TEXT NOT NULL DEFAULT 'read' CHECK (role IN ('read','comment','write','manage')),
  secret_hash  TEXT UNIQUE CHECK (secret_hash IS NULL OR length(secret_hash) = 64),  -- link only
  link_key_wrapped TEXT,             -- link to an encrypted object only (§4.3)
  label        TEXT NOT NULL DEFAULT '' CHECK (length(label) <= 80),  -- "for the printer"
  expires_at   INTEGER,              -- link: required; others: optional
  created_by   INTEGER REFERENCES users(id) ON DELETE SET NULL,
  created_at   INTEGER NOT NULL DEFAULT (unixepoch()),
  accepted_at  INTEGER,              -- person shares that are invitations (sites' editors)
  CHECK ((grantee IN ('group','person')) = (grantee_id IS NOT NULL)),
  CHECK ((grantee = 'link') = (secret_hash IS NOT NULL)),
  CHECK (grantee != 'link' OR expires_at IS NOT NULL),
  CHECK (grantee NOT IN ('anyone','members') OR role = 'read'),
  CHECK (grantee != 'link' OR role IN ('read','comment'))
);
CREATE UNIQUE INDEX shares_one_grant ON shares (object_kind, object_id, grantee, grantee_id)
  WHERE grantee != 'link';
CREATE INDEX shares_object  ON shares (object_kind, object_id);
CREATE INDEX shares_grantee ON shares (grantee, grantee_id);   -- "shared with me"
CREATE INDEX shares_expiry  ON shares (expires_at) WHERE expires_at IS NOT NULL;
```

*Built (RS-145 step 1, `0038_shares.sql`, 12-18), with two changes:* the one-grant index is on
`COALESCE(grantee_id, 0)`, because SQLite treats NULLs in a unique index as distinct and would
allow two `anyone` rows on one object; and a member page's `object_id` is `<user id>:<slug>`
(its key is the pair; the homepage's slug is empty). A `link_key_wrapped` is allowed only on a link.

Who owns an object stays on the object (`events.created_by`, `user_pages.user_id`,
`sites.host_user`, `user_files.user_id`, `groups.owner_id`): ownership isn't a share, can't be
revoked, and is what quotas count against (D-47).

### 3.3 Containers and inheritance

| Container | Contains | Inherits |
|---|---|---|
| `calendar` (a project, or a member's `me:<id>`) | `event` | the calendar's shares apply to every event in it |
| `drive_folder` | sub-folders, `drive_file` | as Drive does now |
| `site` | `site_version` (drafts) | site people (`write`/`manage`) reach every draft; a draft's link reaches only that draft |
| `feed` (a member's calendar set) | — | a link to it serves what its owner can read (§4.2) |

An object's effective access is **its own shares plus its container's, never less**: a share on an
event can widen it beyond its calendar (make one event public), never narrow it. That keeps the
answer monotone and the check a single walk up one level (no type nests deeper than folder trees,
which already walk). The owner of a container is an owner of what's in it.

**Since 2026-12-25 admins hold nothing on a project calendar by role** (Nova picked it;
OPERATOR-BLIND.md §3): they see it when they're crew on it. What follows is how it was.

The owner of a project calendar is the instance, so admins hold `manage` on it implicitly, as
`is_crew` gives them today (`calendar.rs:151`). Personal calendars (`me:<id>`) already have no admin
path (`calendar.rs:148-150`) and keep none.

### 3.4 Keeping the reference honest

- **Deleting an object deletes its shares:** an `AFTER DELETE` trigger on each object table
  (`DELETE FROM shares WHERE object_kind = 'event' AND object_id = OLD.id`). The build's test lists
  every value of `object_kind` and fails if a table lacks its trigger.
- **Deleting a person or group deletes shares to them:** `AFTER DELETE` triggers on `users` and
  `groups`.
- **Expired links are swept** hourly by the purge that already sweeps sites (`purge::sweep_sites`,
  MEMBER-SITES §7), and refused on read before the sweep gets to them.

### 3.5 The access function

One function in `crates/web/src/access.rs`:

```rust
pub async fn can(db, who: &Caller, obj: ObjectRef, need: Role) -> Result<bool, AppError>
// Caller = Anonymous | Member(Session) | Link(secret_hash)
```

It answers from the owner, the object's shares and its container's shares, in one query. Every
route, feed, the CalDAV and JMAP layers when they come, and the MCP connector call it; nothing else
reads `shares` to decide access. Listing ("what can I see in this calendar?") uses the same
predicate as a SQL fragment the function also exports, so a list and a single read can't disagree
again (finding 1).

## 4. Link shares

### 4.1 Making, expiring, revoking

The rules sites' drafts already follow (MEMBER-SITES §5.1, §7), made general:

- **The secret:** 128 random bits, 26 characters of base32 (lowercase, no padding), from the
  operating system's generator. **Shown once** when made; the table keeps its SHA-256. Lookups hash
  the presented secret and compare by the unique index.
- **The address:** `https://n3xu5.art/s/<secret>` for every type, except where the object needs
  its own origin or format: site drafts keep `https://<secret>.drafts.n3xu5.art/` (D-53: scripts on
  a draft mustn't share an origin with the co-op), calendar feeds keep
  `https://n3xu5.art/cal/me/<secret>.ics` (calendar apps expect a `.ics` path). One secret format,
  one table, three address shapes, each with its reason.
- **Expiry:** every link expires. Default **90 days** (the draft rule, unchanged); the owner may
  choose 1 day, 7 days, 30 days, 90 days or 1 year. A feed link defaults to 1 year, because a
  calendar subscription that dies quietly is worse than one that lives long (the owner sees it in
  the sheet and can kill it). Use doesn't extend a link (the 12-02 audit rule for drafts).
- **Renewing** is making a new link (`relink`): new secret, new expiry, old one dead. There is no
  "extend": it would keep a leaked secret alive.
- **Revoking** deletes the row. The link answers 404 from that instant.
- **Many links per object**, each with an optional label ("for the printer"), so one can be killed
  without the others. At most 20 live links per object and 500 per member (count caps, as D-48).
- **Headers on everything served through a link:** `Cache-Control: no-store`,
  `X-Robots-Tag: noindex, nofollow`, `Referrer-Policy: no-referrer`. A link page never shows who
  owns the object unless the object itself does.
- **Guessing is slow:** link lookups count against the caller's IP in the anonymous-input limiter
  (D-52), and a miss costs as much as a hit.

### 4.2 The calendar feed is a link share

`users.cal_token` becomes a `link` share on the member's `feed` object with role `read`. The feed
serves what its owner may read, through `can`, which fixes the token feed's missing events
(finding 1). The migration copies `cal_token` (already the SHA-256 since 12-16) as the share's `secret_hash`, so every
subscribed calendar app keeps working without the member doing anything, then drops the column.
"Reset my feed link" (`calendar.rs:372-376`) becomes `relink`.

### 4.3 Links to encrypted things

Drive files, shared folders and group files are end-to-end encrypted (GROUPS.md §1): the server
can't serve them to a link holder in the clear and mustn't learn their key. So a link to one carries
its key **in the URL fragment**, which browsers never send to the server:

`https://n3xu5.art/s/<secret>#k=<link key>`

- The owner's browser makes a 256-bit link key. It seals the key of the item with the link key, with AES-GCM. The server
  stores only that, as `link_key_wrapped`. The browser of the person with the link gets the sealed file and the sealed key
  with the secret. It opens the key with the fragment, and then the file. Mega and Proton Drive work this way.
- The first version of this design said that each file has a content key. That was wrong: the data key of the member seals
  all of My Drive, and a link must never have that key. So a file gets a key of its own with its first link (§12.1).
- The server can tell who fetched (by IP, briefly, as any request) but can't read what.
- **Honest limits, shown in the sheet:** anyone the link is forwarded to can read it; revoking stops
  new fetches, not copies already made; a link to a folder reveals the folder's history up to the
  key version wrapped, as adding a group member does (GROUPS.md §3).
- **This needs JavaScript or the native client** (D-28). Without it the link page says so and
  offers nothing else, as Drive does today.

## 5. Managed shares: people and groups

- **A person share** names one member. The sheet takes a handle (DRIVE.md §1: "type a member's name.
  That's the whole dialog").
- **A group share** names one of the owner's groups. **One group mechanism:** the existing `groups`
  table (`0019_groups.sql`). A group of kind `shared` or `board` already has members; a third kind,
  `people`, is a list with no key and no content of its own, for sharing plaintext things (events,
  pages, sites) with the same circle each time. A group used for an encrypted object must be a
  keyed kind; the sheet only offers those for Drive.
- **`members`** is a built-in group: everyone with an account on this instance. It replaces nothing
  today and gives the information ladder's C1 ("walled") a home.
- **Encrypted objects are shared with groups only.** For Drive and group files the share *is* the
  key wrap: the item lives in the group's tree, as DRIVE.md §2 built it, and sharing a file with one
  person makes a two-person group, as it does now. So for these types the `shares` table holds
  link rows only, and `can` reads `key_group_members` for the managed part. This is the
  cryptographic boundary, not a second way: the owner sees the same sheet, picks people the same
  way, and the access function stays the one place that decides. Removing someone rotates the key
  (GROUPS.md §1).
- **Invitations:** a person share with role `write` or `manage` on a site is an invitation until
  accepted (`accepted_at`), as `site_people` works today (`0033_sites.sql:25-34`). `read` shares need
  no acceptance; the person can hide what's shared with them.

## 6. At the edges: how this maps to standards

One model inside, each standard's own words outside (AGENTS.md rule 5: support as close to every
standard as we can at the edges).

| Standard | Mapping | When |
|---|---|---|
| **iCalendar** (RFC 5545 §3.8.1.3 `CLASS`) | Feeds and exported events carry `CLASS:PUBLIC` for an event with an `anyone` share and `CLASS:PRIVATE` for every other; `CONFIDENTIAL` unused. `CLASS` is advisory to clients; our enforcement is `can`. Today no `CLASS` is emitted | with RS-145 |
| **CalDAV / WebDAV ACL** (RFC 4791 §6, RFC 3744) | The `DAV:acl` property, read-only: `anyone` → principal `DAV:all`; `members` → `DAV:authenticated`; person → that member's principal URL; group → a group principal; roles → `DAV:read`, `DAV:write`, `DAV:all` (manage). Link shares have no principal and don't appear. `ACL` method refused (changes go through the share sheet, one way); sharing invitations through the CalDAV sharing extension (Apple's `calendarserver-sharing`, draft-pot-caldav-sharing) when a client needs it | when CalDAV lands |
| **JMAP Sharing** (RFC 9670) | `shareWith` on calendars and files maps person shares one to one, rights mapped as for CalDAV; `isSubscribed` is the holder's own, not a share | when JMAP calendars land (JMAP.md) |
| **Matrix** | A room tied to an object (`events.chat_url`) follows it: `anyone` → join rule `public`, published to the directory, history `shared`; `members` or a group → join rule `restricted` to a space holding those people (room version 8 or later), history `shared`; person shares → `invite`; private → `invite`, owner only. Link shares don't map: a Matrix link is a room address, not a secret | when rooms are made per object |
| **ActivityPub** (W3C 2018, §5.6) | `anyone` → addressed `to` `https://www.w3.org/ns/activitystreams#Public`; `members` → the instance's followers collection; group → the group's actor; person → that actor directly, in `to`; private and link → never federated. **Federation can't unshare:** a `Delete` is a request, so widening to anything federated says so in its confirmation | when objects federate |
| **HTTP** | `anyone`: cacheable as the object allows. Everything else: `Cache-Control: private, no-store`, `noindex` | with RS-145 |
| **Interop note** | Nextcloud's OCS share types (user, group, public link, federated) are the same four grantees under other names; an import from Nextcloud maps one to one | — |

## 7. The information-classes ladder

The Vault's `00-ecosystem/20-n3xu5/00-core/information-classes.md` classifies by worst-case
disclosure: C0 public, C1 walled (a named group), C2 shared (named people), C3 private, C4
sensitive, C5 secret. Its own "honest status" says it is "a convention, not a control" and names
"real ACLs in n3xu5" as where it stops being paperwork. This is that control, for the audience half:

- `anyone` is C0, `members` and group shares are C1, person shares are C2, no shares is C3.
- **A link share is C0 at worst**, because the ladder judges by worst case and a link can be
  forwarded. The sheet says that in words ("anyone you send this to, and anyone they send it to").
- **C4 and C5 are about harm, not audience**, so they aren't grantees. n3xu5 holds no C5 for members
  (keys stay wrapped, passwords split: KEYS.md, PASSWORD-SPLIT.md). For C4 the answer is private and
  end-to-end encrypted (Drive), which the model already offers.
- **The ladder's inheritance rule** ("a folder takes the class of its highest member") runs the
  other way here: a container's shares reach down to what it holds (§3.3). Both hold together: a
  thing in a C1 folder is at least C1, which is what a member expects.

The Vault has two ladders with the same labels (`00-core/` and `40-reference/`), and which wins is
waiting on Nova. This doc relates only to the `00-core` one and doesn't settle the question.

## 8. Migration path, per type

*As built (RS-145 steps 1 to 3, 12-18):* the first migration also adds **mirror triggers** on
the old columns. Writes keep going to them (the reference-shaped output still shows
`visibility`, the share lists and `published`, and the parity scenarios compare it), and each
write updates `shares` in the same statement, whoever makes it: the routes, `n3x`, the crew
grants written in four places. Readers decide only through `access.rs`. So `shares` can't fall
behind, and the migration could ship before every writer moved. Step 6 moves the writers onto
`shares`, then drops the old columns and the mirror together. A test writes to every old column
in turn and checks that `shares` is what the backfill would make from them.
Two deliberate departures, from the independent review (12-18): feed links get **ten years**, not
§4.1's one, until the share sheet shows a link's expiry and renews it (they never expired before,
and a subscription dying unannounced would be a loss); and a `crew:` grant never reaches a member's
own `me:` calendar, as `is_crew` never let it.

One migration adds `shares`, its indexes and triggers, and backfills; the old columns are read by
nothing once the code moves to `can`, and a second migration a week later drops them (so a rollback
in the first week needs no data back). Each step keeps every currently visible thing visible to the
same people, except where §1's findings were bugs.

| Type | Backfill | Then |
|---|---|---|
| Events | `visibility = 'public'` → an `anyone` share; `'crew'` → nothing (private, inherits the calendar). `calendar_shares` rows → `person` shares, role `read` | drop `events.visibility` and `calendar_shares`. RSVP and the single `.ics` admit shared-with people (finding 1, fixed) |
| Project calendars | `grants` rows `crew:<p>` → `person` shares on calendar `<p>`, role `write`. Admins: implicit, as §3.3 | delete those `grants` rows once nothing reads `crew:` scopes (the build greps first) |
| Personal calendars | nothing: owner only, as today | — |
| Calendar feed | each non-null `cal_token` → a `link` share on `feed` `<user id>`, `secret_hash = cal_token` (already the SHA-256 since 12-16), expiry one year from the migration | drop `users.cal_token` (finding 2, fixed) |
| Member pages | `published = 1` → an `anyone` share; `0` → nothing | new pages start private; "Publish" adds the `anyone` share; drop `user_pages.published` (finding 3, fixed) |
| Member sites | `site_people` → `person` shares on `site`, role `manage` (owner) or `write` (editor), `accepted_at` kept. A site with a `live_version` → an `anyone` share on the site | going live keeps its approval page (D-53) and adds the share in the same transaction; drop `site_people` |
| Site drafts | each reachable `site_versions` row → a `link` share on `site_version`, role `comment`, `secret_hash` and `expires_at` copied | drop those two columns. MEMBER-SITES' `link` and `close` routes become `relink` and revoke |
| Drive and group files | nothing: managed sharing stays the group tree (§5) | a file in My Drive can have links (§12) |
| Groups' posts | nothing | — |
| The MCP connector | its `crew` ↔ `private` mapping (`mcp.rs:430`, `:506-511`) goes; it reads and writes the same words the UI shows | — |

The migration runs on live data, so it is C's, and it ships in a Wednesday window with Nova's go
(AGENTS.md rule 3). Its test loads a copy of the shape of production (counts, not contents) and
checks that every object visible to every member before is visible after, except the listed fixes.

## 9. Out of scope

- **Instance-owned spaces:** the forum's `read_role`, the crew board, `/support` tickets. They
  belong to the co-op and its roles (`grants`), not to a member, and keep their own checks.
- **Mail:** a mailbox isn't shared; delegation (a JMAP `shareWith` on mailboxes) is a later design.
- **Persona and protection modes:** a space's mode (PROTECTION-MODES.md) limits which grantees its
  objects may use (a shielded space may forbid `anyone` and federation). That is a policy over this
  model, written with the modes, not here.
- **Live co-editing** of shared documents stays the upstream RFC (OFFICE.md §4.3).

## 10. The build

**Queue row 70, brief RS-145** (`tasks/TASKS.md`). In order, each step its own commit and gate:

1. **The migration** (C writes, C reviews): `shares`, indexes, triggers, the §8 backfill. No column
   dropped yet.
2. **`access.rs`** (C writes; it decides who reads what, so §3 applies in spirit): `can`, the list
   predicate, `ObjectRef`, `Caller`, with a property test that a list and single reads always agree.
3. **Move every reader** (S, C reads every line): calendar (all five checks, both feeds, RSVP,
   `.ics`), pages, sites and drafts, the MCP connector. Nothing outside `access.rs` reads `shares`
   or the old columns.
4. **The share sheet** (S, C reviews): one component for every type, no JavaScript needed for
   anything but encrypted links; the confirmations of §2.3 rule 2.
5. **Drive link shares** (C: it's cryptography): §4.3.
6. **The drop migration** (C), a window after step 1 has been live a week.

**The order after steps 1 to 3 (changed 12-30, C).** The first plan put steps 4 and 6 in one deploy. They
are now separate:

- **Step 4 has no migration.** All writers are functions in `access.rs`. A share that an old column can
  hold is still written to the old column, and the mirror puts it in `shares` in the same statement. Thus
  the build before this one can start on the same data. It opens nothing that an owner closed. The other
  shares (every member, a group, a link with a name) go directly into `shares`. The build before this one
  also reads them from there. After a rollback there are two limits: that build has no control to stop a
  share with every member or a group, and its draft pages take notes from a read-only link too.
- **Step 6 changes only those functions.** It drops the old columns and the mirror. It is safe after #82
  has been live for a week, because a rollback in the first week needs the old columns.
- **The hourly sweep of expired links (§3.4) comes with step 6.** Before that, the sweep of an expired
  draft link would make `shares` and the old column different. The sweep keeps the row of an expired link
  for 30 days, so that a report about a dead link still finds its site (`safety.rs`). Until then, an
  expired link opens nothing, but its row stays.

**Done when:** `scripts/gate.sh full` passes; the migration's before/after test passes; every
`object_kind` has its delete trigger (tested); no query in `crates/` reads `events.visibility`,
`calendar_shares`, `users.cal_token`, `user_pages.published`, `site_people` or
`site_versions.secret_hash` except the migrations.

## 11. The share sheet as built (RS-145 step 4, 2026-12-30)

The code is `crates/web/src/apps/share.rs`. The tests are `crates/web/tests/share_sheet.rs`.

### 11.1 The pages

| Path | What it does |
|---|---|
| `GET /share` | all that the member shares, and all that other people share with them |
| `GET`, `POST /share/{kind}/{id}` | the sheet of one thing. The kinds are `event`, `page` (the homepage is `_home`), `site`, `draft` (a site version) and `feed` (`me`) |
| `GET /share/read/{handle}/{slug}` | a page that is not public, for the members it is shared with |
| `POST /share/leave` | a person removes a share that someone gave them |
| `GET /s/{secret}` | what a link opens. The link of a page is on its owner's own host, `<handle>.n3xu5.art/s/<secret>`, because a member's HTML must not have the origin of the co-op. A draft and a feed keep their own addresses (§4.1) |

The sheet replaces these controls: the public or crew choice of an event, its add-a-person form, the
publish box and buttons in `/account`, the people form of a site, and `/cal/token`. The JSON routes and the
connector keep their words. They call the same functions in `access.rs`.

### 11.2 The rules it keeps

1. The first line of the sheet says who can see the thing now, in plain words. Lists show the same words.
2. A new event, page or draft is private until its owner shares it. When a member saves a page again, the shares do not change.
3. To add the public, every member, a group or a link, the owner must confirm. To stop a share, one press
   is sufficient. "Stop all of it" stops everything at once.
4. The sheet of a thing that the caller may not manage answers 404. That is the same answer as for a thing that does not exist.
5. No admin has a way in. An admin who is not the owner gets the 404.
6. A link is shown one time. The table keeps its SHA-256.
7. The statement that adds a share also makes sure that the thing still exists and, for a draft, that it is
   open. SQLite can give the number of a deleted row to a new thing of a different member.
8. A person who is removed from a site, or who leaves it, loses the draft links that they made there,
   also those that WebCraft asked for in their name.
9. If people always see a thing (the crew of a project calendar, the people of a site), the first line of the sheet names them too.
10. A held page answers 451 only to a person who can read it. All others get the 404.

### 11.3 Defaults that C chose

Nova can change each of them.

- A feed link works for 1 year, and other links for 90 days. The choices are 1, 7, 30, 90 and 365 days.
- One thing can have 20 live links, and one member can have 500. The operator sets both in `[limits.shares]`.
- For an event on a project calendar, the crew can make it public or stop that, as before. Only the person
  who made it can share it with people or make links.
- All people who work on a site can make draft links. Only an owner changes who works on it. An owner can
  take the site offline from the sheet. The versions stay.
- A draft link can be read-only. Then it takes no notes and no files.
- A person who only reads an event sees only their own name in its list of shares. The crew of its project
  see how many people it is shared with, but not their names or the names of the links.
- A report that has the link of a page in it finds and holds that page. After the owner stops the link of a
  draft, a report with that link does not find the site. The reporter must give the site or the member.
- Feeds have no limit on requests for each address, because the servers of one calendar company ask for many
  members' feeds. A person cannot guess a link of 128 random bits.

### 11.4 What is not in it

- **A full calendar** cannot be shared from the sheet. A project calendar keeps its crew. The feed link
  shares what its owner can read.
- **Drive** keeps its own sharing, because its files are encrypted for each group (§5). Links to files are in §12.
- **A `people` group** (§5) needs a migration. Until then the sheet takes many handles at one time, and it
  offers the groups that the member owns. It names each group by its members, because the server cannot read group names.
- **`/cal/event/<id>.ics`** answers 403 for a private event and 404 for no event, as the reference does.
  Rule 3 of §2.3 wants 404 for both. The page parity tests compare this answer, so it also comes with step 6.
- **iCalendar `CLASS`** (§6) would change the feeds, and the page parity tests compare them. It comes with step 6.

## 12. Links to files as built (RS-145 step 5, 2027-01-01)

The server's code is `crates/web/src/apps/file_links.rs`. The browser's code is `crates/web/static-pages/link-keys.mjs` (the
keys), `link.mjs` (the page of a link) and `drive.mjs` (the share dialog). The tests are `crates/web/tests/file_links.rs`,
`crates/web/static-pages/link-keys.test.mjs`, and a step in `scripts/browser.mjs`.

### 12.1 The keys

| What | Sealed with | Label | Where |
|---|---|---|---|
| The key of a file, 32 random bytes | the member's data key | `n3xu5 file key v1` | `user_files.key_ct` |
| The name of that file | the key of the file | `n3xu5 file name v1` | `user_files.name_ct` |
| The body of that file | the key of the file | none | the store |
| The key of the file, for one link | the key of the link | `n3xu5 link v1` | `shares.link_key_wrapped` |
| The link itself, for its maker: `{"secret", "k", "label"}` | the member's data key | `n3xu5 own link v1` | `shares.owner_ct` |

Each seal is 12 bytes of IV and then AES-256-GCM. The label is the additional data of AES-GCM. With it, the server
cannot give one kind of seal as another. Text columns have base64url with no padding.

- **A file without a link stays as it was.** Its `key_ct` is NULL, and the data key seals its name and body.
- **The first link gives the file its key.** The browser downloads the file, opens it, seals it again with the new key, and
  saves it over the old one. That save names the version that it started from, so two devices cannot each give it a key.
- **Each save must say the key.** `POST /api/files?replace=` takes `&key=<key_ct>`. If a save does not say it, the data key
  sealed the file, and `key_ct` becomes NULL. An old app, which does not know of such keys, thus still saves correctly.
- **A different key ends the links.** A trigger in migration 0060 deletes them in the same statement, because they carry the
  old key.
- **The address** is `https://<site>/s/<secret>#k=<key of the link>`. The secret is 26 characters of base32, and the key is
  43 characters of base64url. The device of the member makes both. The server sees the secret only when somebody opens the
  link, and it stores its SHA-256. It never sees the key of the link.

### 12.2 What people see

- **The owner** presses "share" beside a file in Drive. The dialog makes a link, and shows each link with its end, "copy
  the link" and "stop". On a phone it also has "send", which opens the phone's own list of apps.
- **The owner can copy a link again.** §4.1 says that a link is shown one time. For files, the owner's device keeps the
  link sealed, and only it can read it. So the rule of §4.1 still holds for the server.
- **The name of a link** ("for Rosa") is sealed too. A name can say much, and the server does not need it.
- **A person with the link** sees the name, the size, the last day and "download". They need no account. The page needs JavaScript.
- **With scripts off**, `/share` lists the files that have a link, and `/share/file/<id>` stops the links. It cannot show the name of the file.

### 12.3 The rules it keeps

1. Only the owner makes, sees and stops the links of a file. All other people get a 404, admins too.
2. A link opens one file, and nothing else of the member. It does not show who the owner is.
3. In the trash, a file opens through no link. If the owner restores it, the links work again. When it is deleted
   forever, they go.
4. The links of a closed account open nothing.
5. A link opens the newest version of the file.
6. A report finds the file by the address of its link (`safety.rs`). The thing that it hides or holds is `file:<id>`. Then
   each link answers 451. The owner still opens the file. If a report about a child holds it, the owner can neither
   change it nor delete it forever.
7. After a report of a different kind, an admin can hide the file on the ticket (`admin_tickets.rs`). If the owner deletes it, and
   a new file gets its number, the new file is not hidden (migration 0060).
8. People copy a whole address into a report or a ticket. The server takes the key out before it stores the words
   (`without_keys`).
9. A save of a file keeps the key of the file only if it names the version that it is for. A new name must name the key that
   seals it. So an old app cannot make a name or a file that opens nowhere.

### 12.4 Honest limits

- A person with the link can send it to others, and can keep a copy. To stop a link does not change that.
- To stop a link does not change the key of the file. A person who had the link, and who also gets the sealed file from the
  server in some other way, can still open it. The server gives it to nobody without a link that works.
- The server knows which file has a link, when it was made, when it ends, and when somebody opens it. It does not store who opens it.
- A file is opened as a whole in the memory of the browser. So one upload is the limit (100 MB). A large file that the
  desktop app keeps in parts cannot have a link yet.
- The apps of 2026-12-30 and 2026-12-31 do not know of a file's own key. They say that its name does not open, and their sync does
  not touch the file in Drive. If the member changes the copy on the computer, the sync sends it as a second file, and the
  link still gives the old one. If the member deletes that copy, the file and its link stay. The share dialog says
  that the app cannot open the file.
- If the server goes back to the build before this one, its Drive shows "unreadable name" for the files that have a key.
  They open again with this build. Do not rename them in that time: the name then opens nowhere, until the member
  renames the file again.
- After a member stops a link, a report with its address finds nothing. The server deletes the link, and does not remember
  which file it was for. To remember it helps against abuse, but the server then knows more about members.

### 12.5 Defaults that C chose

Nova can change each of them.

- A link works for 90 days. The choices are the same as in §11.3, and so are the limits for the number of links.
- The links of one member send 40 GiB in a day at most (`RL_LINK_MIB`), and all links together 200 GiB (`RL_LINKS_MIB`).
  The operator pays for this traffic, and anybody can open a link. Only bytes that go out count. A download that started
  before the limit still ends.
- An account that was made without an invite cannot make a link to a file, as it cannot publish a page (§2.3 rule 4). No
  machine can look for abuse in a sealed file. An admin opens this for a member on `/admin/upgrades`.

### 12.6 What is next

1. **Folders.** A folder gets a key of its own, and that key seals the keys of what is in it. Then one link opens the folder, also for what comes later.
2. **The desktop app.** It must read such files first, and then make and stop links.
3. **Files in parts**, after the page of a link can join them.
4. **Shared folders.** A link there carries the key of the group (§4.3).
5. **A key for each new file**, when the apps in use can read them. Then the first link to a file needs no new upload.
