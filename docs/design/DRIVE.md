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
Private boards aren't files: they move to `/boards`, next to the forum.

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

WordCraft and GridCraft open a blank file from a small template kept in `static/office`, with the
checksums and `MANIFEST.json` entry every served module has. The browser seals it, saves it as
"Untitled document" in the current folder, and opens the editor straight away, as Google Docs does.
There's no blank PDF: PDFs arrive by upload.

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
