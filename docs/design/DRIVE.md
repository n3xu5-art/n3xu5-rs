# Drive: one place for files, shared or not (design, 2026-11-05)

**Nova, 2026-11-05:** files and spaces shouldn't be different things, there's no obvious way to
create files or folders, and "like Proton" includes staying intuitive to people arriving from
Google, Microsoft and Apple. Today `/files` is a flat list behind an upload box, and shared
documents live in a separate app at `/spaces`.

## 1. What people see

One page, `/drive`, laid out the way Google Drive and OneDrive are:

- **Sidebar:** My Drive, Shared with me, Trash, and storage used.
- **+ New:** Folder, Document, Spreadsheet, Upload files, Upload folder. Presentations join when
  DeckCraft's host bridge exists; it isn't in `static/office` yet.
- **The list:** folders first, then files, with name, modified, size. Breadcrumbs above it. Drop
  files anywhere to upload. Click a document to open it in its app; anything else downloads.
- **A menu on each row:** Open, Share, Rename, Move to, Download, Move to Trash.
- **Share:** type a member's name. That's the whole dialog. The key fingerprint is under "advanced".

The words *group*, *space*, *key* and *rev* don't appear. `/files` and `/spaces/{id}` redirect here.
Private boards aren't files: they live at `/boards`, next to the forum.

## 2. The model

Two kinds of root, the same two keys as today:

- **My Drive** is sealed with the member's data key, as `user_files` is.
- **A shared folder is a group** (`GROUPS.md`, kind `shared`), sealed with its group key. Membership,
  rotation on removal and the `rev` check on saves stay exactly as they are.

**Folders are new.** Migration 0020:

```sql
CREATE TABLE drive_folders (
  id          INTEGER PRIMARY KEY,
  user_id     INTEGER REFERENCES users(id) ON DELETE CASCADE,   -- My Drive, or:
  group_id    INTEGER REFERENCES groups(id) ON DELETE CASCADE,  -- a shared folder's tree
  parent_id   INTEGER REFERENCES drive_folders(id) ON DELETE CASCADE,
  key_version INTEGER,                                          -- group trees only
  name_ct     TEXT NOT NULL,
  deleted_at  INTEGER,
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  CHECK ((user_id IS NULL) != (group_id IS NULL))
);
ALTER TABLE user_files  ADD COLUMN folder_id INTEGER REFERENCES drive_folders(id) ON DELETE SET NULL;
ALTER TABLE group_files ADD COLUMN folder_id INTEGER REFERENCES drive_folders(id) ON DELETE SET NULL;
```

`NULL` means the root. A file or folder can only be placed in a folder of the same root, and the
server rejects a move that would make a folder its own ancestor. Group files also gain Trash, which
they don't have.

**Sharing moves, it doesn't copy.** Sharing a file or folder from My Drive creates a group and
re-encrypts in the browser: each name and body is decrypted with the data key, sealed with the new
group key and uploaded, and only when all of it has landed are the originals moved to Trash. If that
stops halfway, the originals are untouched and the half-made group is deleted. A progress bar covers
big folders. Per-file keys, as Proton Drive has, would make sharing instant, but mean re-encrypting
everything now and rewriting the group design. Not worth it before launch; this keeps the door open.

**Search** runs in the browser over decrypted names, because the server can't read them.

## 3. New documents

**+ New** opens the app with no file. Each app starts on its own blank-document screen, and its first
Save creates the file in the folder on screen, under the name the app gives it. Later saves replace
that file. So no blank templates are needed. There's no blank PDF: PDFs arrive by upload.

## 4. Honest limits

- The server sees the shape of the tree: how many folders, which file sits where, sizes and times.
  It doesn't see any names. Padding is a later step, as in `GROUPS.md` §3.
- Two people can't type in one document at once. Saves take turns (409 on a stale `rev`), and the
  page has to say so kindly: "Someone saved a newer version. Keep yours as a copy?"
- Fingerprints stay optional, so a dishonest operator could still swap a key when someone is added,
  until the native client (D-28).
- Without JavaScript, `/drive` can list nothing, because names only decrypt in the browser. It says so.

## 5. Build order

1. **Folders and the page:** migration 0020, folder routes, rename and move for files, `/drive` with
   My Drive and Trash, + New folder, upload, drag and drop. `/files` redirects.
2. **New documents:** templates, + New Document and Spreadsheet, the home page tiles point here.
3. **Sharing:** Shared with me, the Share dialog, move-to-shared, group Trash. `/spaces/{id}` redirects.
4. **Boards:** `/boards`, and `/spaces` retires.

OpenCode drafts the server routes and tests from this page. The browser code that handles keys is
written and reviewed here. Each step is deployable alone.

## 6. Not decided

- `/board`, the reference's forum, has 2 threads on beta. It's linked as "old board" from home until
  Nova decides whether to retire it.
- Migrating existing `/files` entries needs nothing: they stay in My Drive's root.

## 7. As built (2026-11-05)

**Steps 1 and 2 are done.** `crates/web/src/apps/drive.rs`, `static-pages/drive.mjs`, migration 0020 and
`crates/web/tests/drive.rs`. `/drive` has My Drive, Trash, search, breadcrumbs, + New, upload of files
and folders, drag and drop, and rename, move and trash on each row.

- **`/files` doesn't redirect.** It stays as the page that works without JavaScript and as the parity
  surface. The nav, home page and apps page point at `/drive` instead.
- **Trash:** trashing a folder trashes what's live inside it at one timestamp, so a restore brings
  back exactly that and not things trashed earlier on their own.
- **Checked in a browser** (local test mode, test accounts): create a folder, upload, rename, move,
  trash, restore, search, and the server's copies are ciphertext. New Document in WordCraft: first Save
  created the file, the second replaced it. **Not exercised in a browser:** real drag and drop, Upload
  folder, new Spreadsheet or Presentation.
- **Still `/spaces`:** boards (step 4), and its list of spaces.

**Step 3 is done too.** `crates/web/src/apps/group_drive.rs`, migration 0021 and
`crates/web/tests/group_drive.rs`; the browser side is in `drive.mjs`. Share on a file or folder moves
it into a new shared folder as §2 describes, Shared with me lists those folders, and each has People
and its own Trash. `/spaces/{id}` for a shared folder now redirects to `/drive#g{id}`.

- **A file's name has its own key version now** (`name_version`). Before this, saving a shared file
  after a key change left its name sealed with the old key while the row said the new one, so the
  name became unreadable. That bug was live in `/spaces`; `api_file_put` now keeps the old version.
- **Any member can organise and trash.** Deleting forever takes the owner, or a file's uploader.
- **Quota:** a shared file counts against the group's owner, and an original in Trash counts until
  it's emptied or 30 days pass, so sharing a large folder briefly uses twice the space.
- **Checked in a browser** (local test mode, two test accounts in one browser): a mistyped name stops
  with nothing changed; a nested folder shares with its tree intact and the original lands in Trash;
  the other member reads it and adds a file; removing them rotates the key, older files stay
  readable, new ones use version 2, and they get a 404. **Not checked:** two real devices, the
  "someone saved a newer version" dialog in a browser (the 409 itself is tested), and a real
  document opened in an app from a shared folder through Drive.

**Step 4 is done.** Private boards are at `/boards` (`static/js/boards.mjs`, renamed from `spaces.mjs`
with the documents half removed). `/spaces` redirects to `/boards`, and `/spaces/{id}` to Drive or
`/boards/{id}`.

**Links to one file** (2027-01-01) are in the same share dialog. A file with a link has a key of its own, in place of the data
key. So §2 ("per-file keys") starts to be true for these files. SHARING.md §12 has the format and the rules.

## 8. One folder tree for both drives (2026-12-14)

`drive.rs` and `group_drive.rs` had the same folder tree twice: finding a live folder, moving
without making a loop, trashing a folder with one timestamp, restoring (and bringing back to the
root what lost its folder), and the steps of deleting a trashed folder. That now lives once in
`crates/web/src/apps/drive_tree.rs`, over an `Owner` that is a member or a group.

- **Who may do what stays in the route files.** The member side needs only a session; the group
  side checks membership first (a 404 for a non-member), the key version on create and rename, and
  the owner (or a file's uploader) before deleting forever. None of those checks moved.
- **Every query still names the owner.** Each one is written once, with `OWNER` and `FILES` in
  place of `user_id`/`group_id` and `user_files`/`group_files`, and a macro makes the two
  `&'static str` copies at compile time. No SQL is put together at run time.
- **Not shared:** create and rename (the group side seals with a key version the member side
  doesn't have), trashing a single file (a member's goes through `/api/files`), and deleting a
  file's stored body (each side does it its own way).
