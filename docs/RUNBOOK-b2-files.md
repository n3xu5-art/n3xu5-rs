# Members' files in B2: how to turn it on, and what to do when it fails

`docs/design/STORAGE.md` is the design. Nova gives a yes for each step that is marked **(yes)**. An agent does not
do these steps alone.

## Before you start

- The live build must have this code for one full update, with the correction of 2026-12-31 (`forget` in
  `crates/web/src/remote_files.rs` changes a row only from the state that it saw). An older build does not start with `[files.remote]`, and
  it cannot find files that are in B2.
- `docs/RUNBOOK-b2-restore.md` must be complete. After this change, the backups hold the only keys to all files
  in B2. Nova reported on 2026-12-30 that the test passed. Read `/opt/n3xu5d/.restore-test-pass` on the box first.
- The new `n3xu5d-backup.sh`, `n3xu5d-restore.sh` and `n3xu5d-watch.sh` must be on the box, in `/usr/local/sbin`. The old backup
  script can miss a file that moves during the backup.
- The privacy page has its new words. They show only when the config has `[files.remote]`.

## Turn it on

1. **(yes) Make the bucket.** It must be private and new. Do not use the bucket of the backups or of Jellyfin.

   ```bash
   b2 bucket create --lifecycle-rule '{"fileNamePrefix": "", "daysFromUploadingToHiding": null, "daysFromHidingToDeleting": 14, "daysFromStartingToCancelingUnfinishedLargeFiles": 2}' THE-BUCKET allPrivate
   ```

   Then examine the rule with `b2 bucket get THE-BUCKET`. **Without this rule, B2 never deletes a file that a member
   deleted.**

2. **(yes) Make two keys.** The command shows each key one time only. Do not put a key in a chat.

   ```bash
   b2 key create --bucket THE-BUCKET n3xu5d-files listFiles,readFiles,writeFiles
   b2 key create --bucket THE-BUCKET n3xu5d-files-read listFiles,readFiles
   ```

   The website cannot make the first key, because its "Read and Write" key can also delete. Each key goes into its
   own file on the box: `/opt/n3xu5d/b2/key.toml`, and `/opt/n3xu5d/b2-read/key.toml` with `read_only = true`.
   `docs/TEST-DEPLOY.md` ("Members' files in a bucket") shows the format. The owner of the two folders is `10001`,
   and the mode of the files is `400`.

3. **(yes) Set a spending limit** in the B2 account, a little above the cost of `most_bytes`.

4. **Change the dates.** The privacy page starts to speak of the files in B2 at the restart of step 5. Before that, change
   "Last changed" in `privacy.html` and add a dated line to `home.html`, and deploy this.

5. **(yes) Add the config, with a small limit.** The container gets `/b2` at the next deploy, because `redeploy.sh`
   mounts the folder if it is there. Add these lines after that deploy, and restart:

   ```toml
   [files.remote]
   key_file = "/b2/key.toml"
   most_bytes = 100000000   # 100 MB, for the first days
   ```

   Before the restart, try the bucket. This uses an object of our own and touches no file of a member:

   ```bash
   docker exec n3xu5d n3x store try
   ```

   It must show five lines that start with `ok`. If it says that the key can destroy objects, make a new key.

6. **Look at the result** after two hours, and again after the nightly backup:

   ```bash
   docker exec n3xu5d n3x store check --sample 20
   ```

   Download one moved file as its owner.

7. **(yes) Increase `most_bytes`** to the full limit after two good nightly checks, and restart.

8. **After 15 days,** make sure that B2 really deletes. `b2 ls --versions b2://THE-BUCKET` must not show an object that
   was hidden more than 15 days ago.

## After a restore

An old database does not know the files that members sent after it, and it knows files that were deleted since.

1. Run `n3x store check --sample 20`.
2. **`missing`:** the object was hidden after the backup. If this was less than 14 days ago, show it again (see below).
   If a member deleted the file, the member can delete it again.
3. **`without a row`:** the restored database does not have the keys of these objects. A newer database has them. Keep
   the newer database if there is one, and look for a later backup first.
4. When you are sure, run `n3x store check --hide-strangers COUNT` with the number that step 1 showed. Run it only on
   the live server. A copy of the server with an old database sees members' new files as objects without a row.

One bucket is for one server. A copy of the server must use a key file with `read_only = true`.

## If files are missing and there was no restore

Somebody or something hid them. Do this in the 14 days:

1. Stop `n3xu5d`, and delete the live key in the B2 account.
2. Make a key for this work only, with `listBuckets,listFiles,readFiles,writeFiles,deleteFiles` and
   `--duration 86400`. Use it on a computer that is not the box.
3. Show each missing object again: `b2 file unhide b2://THE-BUCKET/NAME`.
4. Find the cause before you make a new live key.

## If B2 does not answer

Do nothing at first. Uploads continue to the disk, and the mover tries again. Members see a clear message for files
that are in B2. Look at the free space of the disk, because the uploads stop at `[files] min_free_bytes`.

## Leave B2

1. Set `home = "server"` in `[files.remote]`, and restart. The disk must have room for all files.
2. Wait until `n3x store check` says `0 files in the bucket`.
3. Remove `[files.remote]`, and restart. Keep the bucket for 14 days.
