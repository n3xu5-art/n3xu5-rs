# Test a restore from Backblaze B2

This test shows that you can get `n3xu5d` and its data back from the nightly backup at Backblaze B2. [`guide/operate.md`](guide/operate.md) §4.2 lists what this backup does not have. It takes about 20 minutes. Only the person with the private age key can do it: for n3xu5.art, that is Nova.

- **Why:** the nightly backup is encrypted, and only that key opens it. If this test does not pass, the data can be lost when the server is lost.
- **What it proves:** the last archive comes back from B2, and opens with your key. A test copy of `n3xu5d` starts with it, and answers on both sites.
- **What it does not change:** the live site and its data.

**The age key never goes to the server.** You decrypt on the laptop, and send the open archive back. The archive holds the data of the server itself, so the server learns nothing new. Step 6 removes it.

**The last result:** passed on 2026-12-30, as Nova reported. Nobody has read `/opt/n3xu5d/.restore-test-pass` yet. Read it before the files of members move to a bucket ([`RUNBOOK-b2-files.md`](RUNBOOK-b2-files.md)).

Do the test each three months, and after each change of the backup or of the key.

For a server of your own, use [`guide/operate.md`](guide/operate.md) §4.

## Steps

If a step shows an error, stop, and write down the full text. See "If something fails". Always do step 6, also after a failure.

1. On the laptop, install `age`:

   ```bash
   sudo apt install -y age
   ```

2. Run this one line on the laptop. The server then gets the last archive from B2, and puts it in a test folder:

   ```bash
   ssh n3xu5-box 'set -a; . /etc/gitea-backup/env; set +a; export RCLONE_CONFIG_B2S3_TYPE=s3 RCLONE_CONFIG_B2S3_PROVIDER=Other RCLONE_CONFIG_B2S3_ACCESS_KEY_ID="$B2_KEY_ID" RCLONE_CONFIG_B2S3_SECRET_ACCESS_KEY="$B2_APP_KEY" RCLONE_CONFIG_B2S3_ENDPOINT="https://$B2_ENDPOINT"; mkdir -p /root/b2-restore-test && f=$(rclone --s3-no-check-bucket lsf "B2S3:$B2_BUCKET/daily/" --include "n3xu5d-*.tar.age" | sort | tail -1) && rclone --s3-no-check-bucket copyto "B2S3:$B2_BUCKET/daily/$f" "/root/b2-restore-test/$f" && ls -lh /root/b2-restore-test/'
   ```

   It must show one file with a name such as `n3xu5d-20261111T034502Z.tar.age`. The date must be from the last night.

3. Copy the file to the laptop:

   ```bash
   mkdir -p ~/b2-restore-test && scp 'n3xu5-box:/root/b2-restore-test/n3xu5d-*.tar.age' ~/b2-restore-test/
   ```

4. Decrypt the file with your age key. Write the path of your key file in place of `PATH-TO-YOUR-AGE-KEY`. If the key is in KeePass, first save it to a file in `/dev/shm`. That folder is in memory, so the key never goes to the disk.

   ```bash
   cd ~/b2-restore-test && age -d -i PATH-TO-YOUR-AGE-KEY -o n3xu5d-b2.tar n3xu5d-*.tar.age && tar -xOf n3xu5d-b2.tar n3xu5d/MANIFEST
   ```

   It must show a date, the id of an image, and the number of migrations. An error here is what this test looks for.

5. Send the open archive to the server:

   ```bash
   scp ~/b2-restore-test/n3xu5d-b2.tar n3xu5-box:/root/b2-restore-test/
   ```

   Then run the test:

   ```bash
   ssh n3xu5-box 'n3xu5d-restore.sh test /root/b2-restore-test/n3xu5d-b2.tar localhost/n3xu5d:test'
   ```

   The last line must be `PASS: restored, integrity ok, both sites answer`. The script also writes `/opt/n3xu5d/.restore-test-pass`.

6. Remove the files in the two places. The open archive holds the keys and the settings of the server.

   ```bash
   ssh n3xu5-box 'rm -rf /root/b2-restore-test'
   ```

   ```bash
   rm -rf ~/b2-restore-test
   ```

   If you put the key in `/dev/shm`, remove that file too.

7. Write the result in `docs/TEST-DEPLOY.md`: the date, and the text from `ssh n3xu5-box cat /opt/n3xu5d/.restore-test-pass`. Change the line "The last result" on this page.

## If something fails

- **Step 2 shows no file, many files, or an old one:** the nightly backup does not arrive at B2. **This is urgent.** On the server, look at `systemctl status n3xu5d-backup` and `journalctl -u n3xu5d-backup`.
- **Step 4 says "no identity matched":** this is not the key for the backups. Compare the public half on the server, `/etc/gitea-backup/age-recipient.pub`, with the result of `age-keygen -y PATH-TO-YOUR-AGE-KEY`.
- **Step 5 fails:** the output names the check that failed. The live site did not change, so do not repair the live server. Write the full output and the date in `docs/TEST-DEPLOY.md`. Until the test passes, count the backup as not good.
