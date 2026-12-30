# Members' files in B2 (design, 2026-12-30)

**Nova, 2026-11-04:** *"figure out where extra storage will go (S3? B2?) and mostly store things there but
encrypt and obfuscate things before they touch a third party."*
**Nova, 2026-12-30:** *"let's delimit Lex's account(s), she'll pay for use"*, then *"Build B2 storage"*. On
the number of copies: *"One copy"*, then *"Two copies as soon as financially viable"*.

**Status:** design. The first two pull requests of §9 are built and wait for a review. No bucket exists. This file replaces the design of 2026-11-04. The
seal, the opaque names and the padding stay. §9 lists the changes.

## 1. The problem

`n3xu5d` keeps all stored objects in `data/objects` on the box. The disk has 80 GB, and other services use
the same disk. `deploy/n3xu5d-backup.sh` copies the full folder to the same disk each night. Thus a member
with 2 TB cannot use n3xu5, and one large account stops the uploads of all members.

## 2. The answer in short

1. **An upload does not change.** It goes to the disk of the box, as in #148.
2. **A mover** runs in `n3xu5d`. It seals each file, copies it to B2, reads it back, and compares it. Then it
   deletes the file from the box.
3. **A download** opens the file on the box if it is there. If not, `n3xu5d` gets it from B2, opens the seal,
   and streams it.
4. **A delete** destroys the key of the file immediately. B2 deletes the unreadable data some days later.
5. **Without `[files.remote]` in the config, nothing changes.** Local storage stays a supported choice for each
   operator, and it is the default.

The mover also moves the files that are on the box today. There is no separate migration tool.

## 3. What goes to B2, and what stays

| Objects | Where | Who encrypted them before the seal |
|---|---|---|
| Drive files (`user_files`) and group files (`group_files`) | **B2** | The app of the member, with the member's key or the group's key. The server cannot open them. |
| Mail | box | OpenPGP to the member. The header names the key id of the member. Role mail is **not** encrypted. |
| Member pages, site files and site uploads | box | **Not encrypted.** Many are public. |
| Portal media | box | **Not encrypted.** |
| Sneakernet bundles | box | The sender. They stay 30 days at most. |
| Attachments of unsent letters (`stash`) | box | A key that is only in memory. They stay one hour at most. |
| The database | box | It holds file names (encrypted), sizes, times and owners. |

Only Drive and group files go to B2 in this version, because they are the large ones. Mail can follow with
the same code. The disk guard (`min_free_bytes`) continues to protect the box from all other objects.

`n3xu5d` cannot examine a Drive upload to make sure that the app encrypted it. The seal in §4 makes sure that
B2 sees only encrypted data in all cases.

## 4. What B2 can see

Each file gets its own random 256-bit key and its own random name of 32 characters. The name has no relation
to the member, the file or the key.

**The seal.** `n3xu5d` divides the file into pieces of 256 KiB. It encrypts each piece with AES-256-GCM. The
nonce holds the number of the piece and a mark on the last piece (the STREAM construction). Thus B2 cannot
change, remove, repeat or reorder a piece without an error. The key is new for each copy, so a nonce never
occurs two times with one key.

**The key.** The database holds the key of each file, sealed with `seal.key` (`SealKey`) and bound to the name
in B2. `seal.key` is in `/keys`, outside the data folder. There is no new secret for the data.

**The size.** Zeros fill each file up to the next Padmé size, with a minimum of 64 KiB. This adds approximately 3% at most to
a file above 1 MiB, and approximately 1.1% on average.

| B2 can see | B2 cannot see |
|---|---|
| How many files n3xu5 has, and their approximate sizes | The name, owner or group of a file |
| When the mover copied a file, one hour or more after the upload | When the member sent the file, or that two files have one owner |
| When the server reads a file, and how frequently | Who reads it |
| The address of the box | The contents, the type, or an OpenPGP key id |

B2 can make guesses from times. For example, 500 files that arrive together are probably from one person.

## 5. How it works

### 5.1 The table

One new table, `remote_objects`, has one row for each file that is in B2 or on its way:

| Column | Meaning |
|---|---|
| `store_key` | The local key of the file, as in `user_files.r2_key`. Empty after a delete. |
| `name` | The random name in B2 |
| `sealed_key` | The key of the file, sealed with `seal.key`. Empty after a delete. |
| `size` | The size before the padding |
| `state` | `copying`, `both` (checked, and perhaps still on the box), `there` or `gone` |

Triggers in the database change a row to `gone` and destroy its key when a file is deleted or saved again. This
occurs in the same transaction, also when an account or a group is deleted. Thus no part of the code can forget it.

### 5.2 The mover

It moves one file at a time, the oldest first. A file waits one hour (`after_secs`) before it moves. Thus a
document that a member saves again and again does not make many copies in B2. If the disk is almost full, the
mover does not wait.

1. Write the row with the state `copying`.
2. Seal the file from the disk and send it in parts. The size of a part increases with the file, because S3
   permits 10,000 parts.
3. Get the full file from B2, open the seal, and compare its SHA-256 with the file on the disk.
4. Change the state to `both`, only if the member did not delete the file during the copy.
5. Delete the file from the box. Then change the state to `there`.

**If the server stops at any step,** the file is still on the box or fully in B2. At the next start, the server
examines each file that was on its way. If the file is on the box, the server removes the unfinished copy and
starts again from the first byte. If the file is not on the box, the server opens the copy in B2 and keeps it. The parts of a file do not continue after a restart, because a second path costs more than the
data that it saves.

**The way back.** `home = "server"` makes the mover go in the opposite direction, with the same checks. It stops
before the disk is full. An operator uses this to leave B2.

### 5.3 Downloads

`Store::get_stream` opens the local file first, then examines the table. The callers do not change. The pieces
of 256 KiB let the server start at any position. Today no client asks for a part of a Drive file, because a
client needs the full file to open it. Thus this version adds no `Range` answer.

Downloads from B2 are free up to three times the average stored data in a month. After that, 1 GB costs $0.01.
The check in step 3 uses one of the three. All data also uses the traffic of the box.

### 5.4 When B2 does not answer

- **Uploads** continue to the disk. The mover tries again after two minutes, and then less and less
  frequently, up to two hours. Each try can leave a copy that costs money for 14 days. One bad file does not stop
  the other files. If the disk becomes almost full,
  the disk guard stops the uploads, as today.
- **Downloads** of files in B2 give a 503 answer with `Retry-After` and a clear sentence. The server never says
  that the file does not exist.
- **Deletes** operate immediately, because the key is on the box. The request to B2 waits in the table.
- **`n3xu5d` starts** when B2 does not answer. It does not start if the key file for B2 is missing. It also does not
  start if files are in B2 and the config does not name the bucket.

### 5.5 Deletes

A delete does these steps:

1. It removes the key and `store_key` from the row, in the same request. SQLite overwrites deleted data
   (`secure_delete` is on), and the server empties the write-ahead log after step 2. After this, nobody can open the copy in B2 with the live server.
2. It hides the object in B2. If this does not work, the row stays with the state `gone`, and the server tries
   again.
3. B2 deletes the hidden object after 14 days, by a rule on the bucket (`daysFromHidingToDeleting`). The same
   rule removes unfinished uploads.

**Why 14 days and not immediately.** The key that the server uses cannot delete a version in B2. It can only
hide one. Thus a person who breaks into the box, or a fault in our code, cannot destroy the members' files. We
have 14 days to bring them back. This is also the time that copies made before an update stay on the box, so
each of those copies can still be restored in full.

During the 14 days, only a person with an opened backup **and** access to the bucket can read a deleted file.
The privacy page already says that copies in backups stay for a time.

### 5.6 Keys and access

The file `/b2/key.toml` holds the endpoint, the bucket, the key id and the key. It is not in the data folder, not
in `/keys`, not in the config and not in the repository.

- The key is for **one bucket**, a new one. It is not the bucket of the backups or of Jellyfin.
- It can list, read and write (`listFiles`, `readFiles`, `writeFiles`). It cannot delete versions, change the
  bucket or see other buckets.
- **A second key can only read.** The test start before an update, and the restore test, use this key.

**The second key prevents a serious fault.** `n3xu5d-restore.sh canary` starts a copy of the live server with
the live keys. With the live B2 key, the copy could move and delete the live files. The script must use the key
that can only read. `/keys` does not hold a B2 key, so an old version of the script fails and does no damage.

## 6. Backups

**There is one copy of each file in B2** (Nova, 2026-12-30). A second copy is a later setting (§6.1).

The nightly backup becomes small, because it holds the database, the keys and the objects that are still on the
box. It has the sealed key of each file in B2.

| What goes wrong | What happens |
|---|---|
| The box is lost | Restore the last backup. All files that were in it open from B2. Files sent after the backup are lost, as today. |
| A fault or an intruder hides the files | An operator shows them again in the 14 days, with a key made for that work. |
| B2 loses a file, or the B2 account is lost | **The file is lost,** unless there is a second copy (§8, choice 1). |
| `seal.key` is lost | **All files in B2 are lost.** The key is in each backup. |

**The sequence in the backup is important.** The script must copy `objects/` first, then the database, and then
the new files in `objects/`. If it copies the database first, a file that moves during the backup can be in
neither part.

**Two checks each night**, `n3x store check`:

- It lists the bucket and compares the names with the table. A missing file is an alarm, sent in the same way
  as a failed backup.
- It opens a small random sample of files from B2.

After a restore, the bucket has files that the old database does not know. `n3x store check` lists them, and
an operator decides. The same list shows an object that arrived in B2 after the server hid it, which can occur when
a connection breaks at the last moment.

**Before the first real file moves,** Nova must complete `docs/RUNBOOK-b2-restore.md`. No person has restored a
backup that came from B2. After this change, the backup is the only way to the keys of all files.

### 6.1 The second copy, later

Nova wants two copies when the money permits it. The first version does not have this, but nothing in it must
change for it.

- **The setting:** `second_key_file`, for a second bucket. A bucket at a different company gives the best
  protection, because it also protects from the loss of the B2 account. The server encrypts each file before it
  sends it, so the second company also sees only sealed data.
- **The present files:** the mover copies each sealed object from the first bucket to the second, with the same
  name and the same key. It reads the copy back and opens it, one file at a time. A new column in
  `remote_objects` shows which files have a second copy. A stop loses nothing, and the work continues later.
- **Reads:** if the first bucket does not give a file, the server gets it from the second.
- **Deletes:** the key goes immediately, as now. The row stays until the two buckets hide the object.
- **To go back to one copy,** the operator removes the setting, and the mover hides the second copies first.
- **Cost:** the price of the second bucket, approximately $7 for each TB each month at B2. The copy reads all data
  one time from the first bucket, and this is in the free downloads.

Backblaze can also copy one bucket to another without our code. Before we use that, we must examine if it also
copies deletes, and it does not protect from the loss of the account.

## 7. Cost and measurement

Backblaze's price is **$6.95 for each TB each month**, since 2026-05-01. The first 10 GB are free. Normal
requests are free. There is no minimum time.

| Stored | Each month, with the padding |
|---|---|
| 100 GB | $0.70 |
| 1 TB | $7.03 |
| **2 TB** | **$14.05** |
| 2 TB, two copies | $28.11 |

**How a member pays for use.** Once a day, the server adds the stored bytes of a member to a total for the
month. It does this only for members who have a paid upgrade. The member sees the average for the month on
the account page. The operator sees the same number on `/admin/upgrades` and writes down the payment by hand, as
today. The totals go after two months. There is no payment system.

**The total cost has a limit.** Until now, the disk limited what all accounts could cost. With B2, nothing does.
`most_bytes` is the operator's limit for all files in B2. It does not include the padding or hidden objects. At the limit, the mover stops, and the disk guard
stops uploads when the disk is almost full. The limit of each member stays `users.files_quota`.

## 8. The choices that are Nova's

| # | Choice | In this design | The other way |
|---|---|---|---|
| 1 | Copies | **One, decided 2026-12-30.** Two when the money permits it (§6.1) | — |
| 2 | Time before B2 deletes a hidden file | 14 days | From 1 day. A shorter time gives less protection from a fault or an intruder. |
| 3 | `most_bytes` | 3 TB, $21 each month at most | Any number |
| 4 | What a member pays | Not in the code | At cost, 1 TB is approximately $7 each month |
| 5 | The words on the privacy page | §10 | — |

These steps also need Nova's yes, each at its time: the bucket and the two keys, the lines in the live config,
the first live file that moves, and the new limit for Lex.

## 9. The work

Each row is one pull request. All of them build on #148 and merge after the update of 2026-12-30 is live.

| # | Pull request | Done when |
|---|---|---|
| 1 | `crates/store`: the seal and the S3 client. A test server that acts as B2 does: versions, hide markers, a key with limited rights, faults on request | Data that is changed, cut, repeated or in a different order does not open. The bytes at the test server hold no member number and no true size. All sizes near a piece and a part work. |
| 2 | The table, the mover, reads and deletes | A stop at each step loses nothing and leaves nothing. A delete during a copy wins. B2 off, slow, full or with a wrong answer: no data is lost, and the answers are as in §5.4. The way back gives the same bytes. |
| 3 | The scripts, `n3x store check`, the runbook | The test start cannot write to the bucket. A restore on an empty machine opens files from the test server. |
| 4 | Measurement, the account page, `/admin/upgrades`, the privacy page | The numbers agree with a hand calculation. Nova approves the words. |
| 5 | Live, in steps, with Nova's yes for each | One test account first, then all files, then Lex's limit |

A separate strong review examines the seal, the deletes and the mover before they merge.

**The config lines come one update after the code.** An old build does not start with config lines that it does
not know, and it cannot find files in B2. Thus the build before the config lines must already have this code.

**What changed from the design of 2026-11-04:** random names and one key for each file replace one name key and
one storage key, because a delete can then destroy one key. AES-256-GCM replaces XChaCha20-Poly1305, as D-44
decided for new data. Padmé sizes replace the size steps, because whole MiB steps show the size of a large file
almost exactly. A cache on the box is not in this version.

### What this does not give

- **Files above 100 MB.** `n3x` and the desktop app stop at 100 MB, and the server has the same limit now. The
  browser encrypts a file as one piece in memory. A larger file needs a format in pieces in each client, and an
  upload that continues after a break. This is separate work. Without it, B2 holds many files for a member, but no
  large video.
- **Space for mail or sites.** They stay on the box and use its disk.

## 10. Words for the privacy page

For review. In "who else is involved", the line about Backblaze B2 becomes:

> **Backblaze B2** stores the files you put in Drive and in groups. Your app encrypts them before we receive
> them, and we encrypt them again. Backblaze sees random names, approximate sizes and times. It does not see your
> name or what is in a file. When you delete a file, we destroy its key immediately, and Backblaze deletes the
> data 14 days later. There is one copy of your files there. Our backups hold their keys, not the files, so keep
> your own copy of anything you can't lose. Backblaze also stores our nightly backups, encrypted before they leave the server with a
> key that isn't on it.

If a member pays for use, "what our admins can see" also gets:

> If you pay for storage, how much you store, as an average for each month. We keep it for two months.
