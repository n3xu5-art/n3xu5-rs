# Critique: the duplicates pass and the Drive saves (Albedo, week of 2026-12-23)

The first written critique (`docs/CYCLE.md` §1, Albedo). It covers the 12-14 to 12-16 merges
that the week record names: the duplicates pass (#19 to #29, `docs/REDUNDANCY.md`) and the Drive
saves (#33 uploads streamed to storage, #38 and #39 saves that name their version). Written 12-16,
after the window's list was pinned at `42d9023` and before the window; Sunday 12-20 reads it again
with whatever the window turned up.

Read at `d974c5f`. Read closely: `apps/drive_tree.rs` whole, every caller of
`files::stream_to_store` (`files.rs`, `groups.rs` twice, `sites.rs`, `site_hosts.rs`) from the
stream to `finish`, `store::Upload`, `apps::json_session`, `admin::admin_run` and `run`,
`apps::bad_origin`, group drive's `not_found`. Read by name only: the test helpers of #20, #25 and
#26 (the suite passes; their bodies weren't re-read). Each ruling is **fix** (this week, a fix),
**keep** (with the reason), or **defer** (with when and why). Quiet weeks are fixes only, so
anything bigger waits for the first full week, the week of 2027-01-06.

## Rulings

1. **A refused upload is dropped, not aborted (#33).** **Fix, this week.**
   Seven paths stream a body into the store and then refuse it before `finish`: too short
   (`files.rs`, `groups.rs` twice), over the quota once the real length is known (the same
   three), and shorter than declared or not matching its hash (`sites.rs`, `site_hosts.rs`).
   Each returns with the `Upload` still open, and `Streamed::Read`'s comment says dropping it
   "keeps nothing". On today's store (local disk) that is true: object_store removes the staging
   file on drop. On an S3-style store it isn't: object_store's own docs say S3 can't clean up a
   dropped multipart upload, so its parts stay (and are billed) until a lifecycle rule removes
   them, and B2 is the provider `docs/design/STORAGE.md` recommends. `stream_to_store`'s own
   refusals already call `abort`; the seven callers should too, and the comment should say why.

2. **The drive tree's comment says more than its queries do (#27).** **Fix, this week.**
   `drive_tree.rs` says "every query here still names the owner". The first step of each
   subtree does, but the statements on files under a subtree (`trash_folder`, `restore`,
   `trashed_files_under`) and `restore`'s last `UPDATE` don't. They are safe today because every
   folder id that gets written is checked as the owner's first (`live_folder` before an upload
   into a folder, in `files.rs` and `groups.rs`; `target` before a create or a move in
   `drive.rs` and `group_drive.rs`), so a tree never crosses owners. That is one invariant held
   in five places. Naming the owner in the file statements as well makes each query safe by
   itself, costs one bind each, and makes the comment true.

3. **Group drive's own `not_found()` (#19).** **Keep.** It is one line, `AppError::not_found()
   .into_response()`, for 22 handlers that return `Ok(Response)`. Same answer, same helper
   underneath: a short name, not a second way.

4. **`json_session` (#21).** **Keep.** Calendar, files, mail, mail send and the groups gate open
   the same way now. Admin and board keep their own openings because they refuse a role with
   403, not a missing session with 401 (`REDUNDANCY.md` item 4 says so).

5. **`admin_run` (#22).** **Keep.** The role is read once, and refused inside `run`, after the
   JSON-only gate and the Origin check, which is the reference's order. #24 tests a non-admin
   being refused on each of the seven admin actions.

6. **`bad_origin` (#28).** **Defer to the week of 01-06.** The page is one helper now (12
   callers), but `origin_ok` is called 66 times in 24 files and not every caller answers with that page
   (JSON routes answer JSON). Whether the check and its answer become one extractor is a
   refactor, not a fix, and wasn't weighed here.

7. **Two ways to save over a file (#38, #39).** **Defer to the week of 01-06.** My Drive now
   names the version it opened (`&if=`) and offers a copy when the file changed. The office
   editor on `/files` (`office.mjs`) still saves over a file without `if=`, so the last save wins
   there. `one-way-per-job` asks for one way. The server side is done; what's missing is the
   office editor's own answer to "this changed since you opened it", which is a change to how it
   behaves, not a fix. Until then `/files` saves as it did before #38: the last save wins.

8. **The version itself (#38).** **Keep.** It is a hash of the stored object's key, and every
   save writes a new key, so it changes on every save and needs no column or migration. It is
   computed for the Drive list and the replace reply only; the `/api/files` list and the plain
   upload reply stay as the reference answers them.

9. **#39 hasn't run in a browser.** **Defer to Rubedo, Monday 12-21.** It is in the window's
   hand tests ("open one file in two tabs, save in both"). If the window doesn't reach it, the
   human test on 12-21 does.

10. **`REDUNDANCY.md` items 10 and 12, in sign-in code.** **Defer to the week of 01-06, with
    Nova's word.** They were held until after the 12-16 deploy to keep its sign-in review short.
    They are cleanups, not fixes, and they are sign-in code, so they need a full week and Nova's
    yes (the sign-in freeze, queue row 50).

## What this didn't cover

The cross-repository findings at the end of `REDUNDANCY.md` (findings only, no code moves). The
test helpers' bodies. Anything merged on 12-16 outside the duplicates pass and the Drive saves
(RS-127, RS-128, MailCraft, Winterfest), which deploy day weighs.

## Resolved

- 1: an `Upload` dropped before it finishes now aborts itself (`crates/store`), so every
  refusal after streaming, and any error on the way, keeps nothing on an S3-style store too.
  One place instead of seven call sites; tested with a store that records the abort.
- 2: every statement in `apps/drive_tree.rs` that changes or lists rows names the owner, and its
  comment says what the walk down a subtree relies on. A test points one member's file into
  another's folder by hand and checks that trash, restore and purge leave it alone.
