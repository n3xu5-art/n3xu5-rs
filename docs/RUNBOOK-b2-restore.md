# Restoring a copy downloaded from B2 (Nova, about 20 minutes)

**Why:** the nightly backup is encrypted to an age key whose private half only Nova holds. A restore on
the box has passed, but only from a copy that never left the box. Until this passes, a lost box may
mean lost data (REVIEW-2026-11-10 §1.1, PLAN 1.5).

**What it proves:** last night's archive comes back from B2, opens with your age key, and boots a
throwaway n3xu5d that answers on both sites. The live site and its data aren't touched.

**The age key never goes to the box.** You decrypt on the laptop and send the opened archive back.
That archive is the box's own data, so it isn't new exposure there, but it's removed at the end.

Written 2026-11-11 from `deploy/n3xu5d-backup.sh` and `deploy/n3xu5d-restore.sh`. Step 2's command
hasn't been run yet; if it errors, stop and paste the error to Claude.

## Steps

1. On the laptop, install `age` (it isn't installed):

   ```bash
   sudo apt install -y age
   ```

2. Have the box fetch last night's archive from B2 into a scratch folder. One line, run on the laptop:

   ```bash
   ssh n3xu5-box 'set -a; . /etc/gitea-backup/env; set +a; export RCLONE_CONFIG_B2S3_TYPE=s3 RCLONE_CONFIG_B2S3_PROVIDER=Other RCLONE_CONFIG_B2S3_ACCESS_KEY_ID="$B2_KEY_ID" RCLONE_CONFIG_B2S3_SECRET_ACCESS_KEY="$B2_APP_KEY" RCLONE_CONFIG_B2S3_ENDPOINT="https://$B2_ENDPOINT"; mkdir -p /root/b2-restore-test && f=$(rclone --s3-no-check-bucket lsf "B2S3:$B2_BUCKET/daily/" --include "n3xu5d-*.tar.age" | sort | tail -1) && rclone --s3-no-check-bucket copyto "B2S3:$B2_BUCKET/daily/$f" "/root/b2-restore-test/$f" && ls -lh /root/b2-restore-test/'
   ```

   You should see one file named like `n3xu5d-20261111T034502Z.tar.age`.

3. Copy it to the laptop:

   ```bash
   mkdir -p ~/b2-restore-test && scp 'n3xu5-box:/root/b2-restore-test/n3xu5d-*.tar.age' ~/b2-restore-test/
   ```

4. Decrypt it with your age key. Replace `PATH-TO-YOUR-AGE-KEY` with the key file (the private half of
   the backup recipient, wherever you keep it; if it lives in KeePass, save it to a file under
   `/dev/shm` first, so it never touches the disk):

   ```bash
   cd ~/b2-restore-test && age -d -i PATH-TO-YOUR-AGE-KEY -o n3xu5d-b2.tar n3xu5d-*.tar.age && tar -xOf n3xu5d-b2.tar n3xu5d/MANIFEST
   ```

   You should see the manifest: a date, an image id and a migration count. An error here is the
   finding this test exists for: stop and tell Claude what it said.

5. Send the opened archive back and run the restore test:

   ```bash
   scp ~/b2-restore-test/n3xu5d-b2.tar n3xu5-box:/root/b2-restore-test/
   ```

   ```bash
   ssh n3xu5-box 'n3xu5d-restore.sh test /root/b2-restore-test/n3xu5d-b2.tar localhost/n3xu5d:test'
   ```

   It should end with `PASS: restored, integrity ok, both sites answer`, and it writes
   `/opt/n3xu5d/.restore-test-pass`.

6. Clean up both sides (the opened archive holds the server's keys and config):

   ```bash
   ssh n3xu5-box 'rm -rf /root/b2-restore-test'
   ```

   ```bash
   rm -rf ~/b2-restore-test
   ```

   If you put the key in `/dev/shm`, remove that file too.

7. Tell Claude "B2 restore passed" (or paste what failed). Claude then checks the marker file on the
   box and records it in `docs/TEST-DEPLOY.md`, PLAN 1.5 and the DevOps `AGENTS.md`.

## If something fails

- **Step 2, no file listed:** the nightly backup may not be reaching B2. That's urgent: say so.
- **Step 4, "no identity matched":** the key isn't the one the backups are encrypted to. The public
  half is `/etc/gitea-backup/age-recipient.pub` on the box; compare it with `age-keygen -y
  PATH-TO-YOUR-AGE-KEY`.
- **Step 5 fails:** the output says which check. Nothing live was touched; paste it to Claude.
