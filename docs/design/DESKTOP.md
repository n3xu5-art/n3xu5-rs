# The desktop app: what stops a new member, and the order of work

Written 2026-12-30, after the first playtest. The tester liked n3xu5 and asked for a desktop app. The
tester could not find ours, and it was not ready for a person who is not a developer.

**The goal.** One window for mail, calendar and files that can replace Proton before December 2027.
The first person who wants this keeps about 2 TB of files.

**How this list was made.** We ran `main` at `835c5b6` on Linux against a full local server, and we used
the app as a new member. "Run" means that we saw the problem in the app. "Read" means that we found it in
the code and did not run it. To run the same test, use the test server:

```
cargo run -p n3xu5-app --example playground          # a member with mail, files and events
cargo run -p n3xu5-app --example playground -- --new # a member who joined one minute ago
```

## 1. What stops a new member, worst first

| # | Problem | How we know | Answer |
|---|---|---|---|
| 1 | **There is no app to download.** The repository has no release, and no page on n3xu5 names the app. | Run | D-3, D-4 |
| 2 | **A new member cannot open the app.** The browser makes the keys when the member first opens mail or Drive. Before that, the app refuses the correct password: "that didn't open your keys". It does not say what to do. The same thing occurs if the member did not give the browser the password for new devices. | Run, and read for the last sentence | D-1 |
| 3 | **The app stops for good after one day.** A session lasts 24 hours. After that, each unlock answers "GET /api/account/keyless answered 401 Unauthorized". The locked screen has no button to sign in again, and a restart does not help. | Run | D-1; D-9 for longer sessions |
| 4 | **Sign-in does not start on Windows and Mac.** The app opens the browser with `xdg-open`, which only Linux has. | Read | D-1 |
| 5 | **A slow connection cannot send a file.** Each request stops after 30 seconds. A 12 MB file at 250 KB/s fails, and the message shows an internal address. | Run | D-1 |
| 6 | **A screen reader finds nothing in the window, and the keyboard cannot press a button.** The toolkit, `iced` 0.14, does not have this. | Run (keyboard), read (screen reader) | D-2 |
| 7 | **The mail list does not say who wrote.** Each line is "message 62 — 287 bytes". There is no sender, subject, date, unread mark, reply, search or trash. The server already keeps the sender and subject, sealed, for this purpose. | Run | D-2 |
| 8 | **Files have no folders.** All files are in one list, and the list stops at the 500 newest. The member must type a full path to save or to upload. | Run, and read for the 500 | D-2 |
| 9 | **The calendar cannot add an event, and it hides repeats.** A weekly event that started last month does not show. A sealed calendar does not show at all, and the app does not say so. On Windows and Mac, times show as raw numbers. | Run (add, repeats), read (sealed, times) | D-2, D-5 |
| 10 | **A file must be smaller than 100 MB**, and the app holds the full file in memory more than once. A break in the connection starts the file again from zero. | Read | D-6 |
| 11 | **2 TB does not fit.** The live quota is 1 GiB for each member, a member can keep 10,000 files, and all files are on the server's own disk. | Read | D-7 |
| 12 | **There is no folder sync.** | Read | D-8 |
| 13 | **Nothing replaces some parts of Proton:** sent mail is not kept, a letter cannot carry a file from the app, and there is no import of old mail, calendars and files. | Read | D-9 |

## 2. The order of work

Each line is one small pull request or a short row of them. Do them in this order.

| | Work | A member can then |
|---|---|---|
| **D-1** | **No dead ends in `crates/member`.** Say why the keys did not open, and what to do. Send a member with an old session back to sign-in. Open the browser on each system. Stop a request only when nothing moves. | sign in and unlock, or read what to do |
| **D-2** | **The new window** (§3): mail, calendar and files side by side in one look. Senders and subjects, folders, file dialogs, a month of events with repeats, new events. All of it by keyboard and screen reader. | do a normal day's work in the app |
| **D-3** | **Downloads** for Linux, Windows and Mac, made by GitHub from the public source, as Webcraft does. Each download opens on a clean machine before we publish it. | install it |
| **D-4** | **A download page on n3xu5**, with a link from the home page, mail, Drive and the calendar. It goes live on a deploy day. | find it |
| **D-5** | Sealed calendars in the app: read, add, change. | keep private events private |
| **D-6** | **Big files** (§4): a file goes in parts, a break continues where it stopped, and memory use stays small. | send a file of many GB |
| **D-7** | Room for 2 TB. **Not this work:** rows 89 (#148, uploads go to disk) and 90 (#150, sealed files in B2) do the server side. The app uses what they give. | keep 2 TB |
| **D-8** | Folder sync (§6), on top of D-6. | work in a normal folder |
| **D-9** | Sent mail, files in letters, import, sessions that last longer on a member's own computer, and keys made in the app. | leave Proton |

D-1 to D-4 give a build that a tester can use.

## 3. The toolkit changes from `iced` to `egui`

`CLIENT-AND-TOOLS.md` chose `iced` on 2026-11-07 because it is all Rust and needs no graphics driver.
It is still all Rust, but it gives a screen reader nothing, and its buttons do not take the keyboard.
A member who cannot see the screen cannot use the app at all. That is a rule that we do not break.

`egui` is also all Rust. It speaks to screen readers on the three systems (AccessKit), the Tab key moves
through each control, and file dialogs come from the system. Webcraft and the ArtCraft apps use it, so
people learn one look, and we can share parts and packaging with them.

**The cost:** `egui` wants a graphics driver. Windows and most Linux systems have a software one. If a
computer has none, the app must say so in words and not close.

**What stays:** the rule that the window never holds key material, that each blocking call runs on its own
thread, and that the state can be tested with no server and no window.

**Copy and paste:** `eframe` has the clipboard of the system only with its feature `clipboard`. Without it, the
app pastes only what it copied itself, and it says nothing. Each field takes Ctrl+V (Cmd+V on a Mac),
Shift+Insert and a menu on the other mouse button. A field of one line drops the line break at the end of
a paste. A password goes in with each character as it was, and it cannot be copied out. The Linux check of the
downloads copies from the app and reads the clipboard with a different program.

**What the new window does not do yet:**

- It draws only the letters that its fonts have. Latin, Greek and Cyrillic are there. Chinese, Japanese,
  Korean, Arabic, Hebrew and Indic letters show as empty boxes. The app must use the fonts of the system. This
  comes before we call the app ready for everybody.
- On Windows and Mac the clock always has 12 hours, and the week always starts on Sunday.
- The app repeats an event at the same clock time through a change to summer time, as `/cal/sealed` does. The
  `/cal` page and the feeds repeat it at the same UTC time, so they are one hour wrong for half of the year.

  The server must change, on all its pages at one time.
- The app shows the mail trash, letters older than the 200 newest, and old events of other people only after the
  server has the change that came with this window. With an older server, the app says so for the trash.

## 3a. The downloads (D-3)

`packaging/desktop/` makes them and `.github/workflows/desktop.yml` runs it. Each download is built on GitHub's
machines, then opened on a clean machine that did not build it. On Windows and Mac that check reads the window
through the interface of a screen reader.

| System | Download | Signature |
|---|---|---|
| Windows 10 and 11 | an installer for one user, x64 (Windows on ARM runs it too) | none: "More info", "Run anyway" |
| Mac, macOS 11 and newer | a disk with one app for both kinds of Mac | none that Apple knows: "Open Anyway" in System Settings |
| Linux, glibc 2.35 and newer | `.deb` and AppImage, x86_64 and aarch64 | none |

A paid signature shows a legal name, so there is none (Nova, 2026-12-24). A build proof takes its place for people
who want to check: `gh attestation verify <file> -R n3xu5-art/n3xu5-rs`.

The workflow makes a **draft** release, tagged with the date. It never publishes. Nova publishes, or says yes to it.

Each download has the licence texts of its libraries and fonts in it (`LICENSES.txt`, from
`packaging/desktop/licences.py`).

The icon is a globe from Health Icons, public domain (CC0). It stands in until a person makes a mark for n3xu5.

## 4. Big files: a folder of parts and a list

A file of up to 96 MB goes in one sealed piece, as before. The app and the browser open it. A larger file
is a Drive folder with the file's name. In the folder:

- **the parts**: 64 MB each. Each part is a sealed file, `IV || AES-256-GCM(data key, body)`, with the words
  `n3xu5 file part v1` as additional data. Its sealed name has its place and the SHA-256 of what is in it;
- **the list**: a small sealed file that goes up last, with `n3xu5 file list v1` as additional data. It has the
  size of the file and the SHA-256 of each part, in order.

The app shows such a folder as one file. The code is `crates/member/src/parts.rs`.

**What this gives:**

- *No new cipher, key or server change.* The seal is the one that each Drive file has now, and the additional data
  is a normal part of AES-GCM. It makes sure that a part does not open as a full file or as a list. Quota, trash,
  restore, move and the B2 design (#150) work with no change.
- *A break or a stop costs one part at most.* The parts that are there say where to continue. The member
  uploads the same file to the same folder again, and only the missing parts go. The app needs no record
  of its own, so this also works after a new installation or on a different computer.
- *One part in memory*, not the full file. A download writes each part to disk after the check.
- *The app refuses a file with a changed, moved, repeated or missing part.* It checks each part against the list,
  and the list is sealed. A file with no list is not finished, and the app says so.
- *Two computers that send one name at the same time do not mix their files.* The first list counts. Who is too late
  gets an error, and nothing of the finished file goes away.

**What it does not give:**

A person who controls the server does not have the data key, but can do these things. All of them are also true for
the small files of today:

- give back an older version of a file, or one full file of the member in the place of a different one;
- hide a file, or move it to a different folder, because the seal does not hold the folder;
- use one sealed name as the name of a different file. The names and bodies of small files have no additional data,
  so a small body can also serve as a name.

The fix is one for all files: the number and the type of the thing inside the seal. It needs a change in the
browser first.

The format also has these limits:

- The server sees the number of parts and their size. Today it sees the size of each file.
- The browser shows a folder with parts in it, not a file. The name of the list tells the member to use the app.
  `drive.mjs` learns the format in a later change.

An earlier plan here had a new format with a key for each file and the STREAM construction. The seal of #152
uses that between the server and B2. For a file in parts it gives nothing more to the member, and it needs new
code in the browser and at the server before the first large file can go.

**For the operator:** 2 TB is about 32,000 parts, and `limits.files.max_files` is 10,000 for each member. Row 89
or 90 must raise it for a member who pays for space.

**For the reviewer** (`AGENTS.md`: cryptography has a separate review before it merges): the data key seals one
more message for each 64 MB, each with a random IV of 96 bits. At 2 TB this is about 65,000 messages with the
names. The limit for random IVs is 2³².

How the app and the website must feel the same, and the list of what differs: `WEB-AND-APP.md`.

## 5. Decisions for Nova

None now. The price of 2 TB and the new B2 bucket are in the storage design (#150, `STORAGE.md` §7 and §8).

## 6. Folder sync

A member opens a folder in Files, presses "Sync this folder", and chooses a folder on the computer. From then
on both hold the same, as long as the app is open. The app syncs one folder at this time. It can be "My files",
which is all of them. The code is `crates/member/src/sync.rs`.

**One pass** compares three things: the files here, the files in Drive, and what both were after the last pass.
It runs each minute, and less often when the member has thousands of files, because the list of all files comes
each time.

- A change on one side goes to the other side. A change wins over a deletion.
- A change on both sides keeps both files. The one from this computer gets a name such as
  `notes (other copy 2027-01-02).txt`. If the content is the same, nothing happens.
- Two files with one name in one Drive folder, for example from two computers at the same time, both stay. The older
  one gets such a name, in Drive too. Two folders with one name are one folder on the computer.
- A file that got a new name or a new folder does not travel again.
- Large files go in parts (§4), so a break or a restart continues.

**Nothing is lost by it:**

- What goes from Drive is in the Drive trash. What goes from the computer, or gets a newer version, is in
  `.n3xu5/removed` in the folder, by day. Both keep it for 30 days.
- The app asks before many deletions: all files of the folder, or in one day more than 10 files and a quarter of
  them, or more than 100. It also asks when Drive has a different version of more than 10 files and half of them.
  The answer counts for the number in the question, not for more. With no answer, nothing goes, also not later.
- A file that the app cannot show here is not a deleted file. Examples are a name that does not open or that this
  computer cannot have, a link, and an upload that is not finished. The app leaves the file and says so.
- What changed between "Stop the sync" and a new start does not count as a deletion.
- `.n3xu5/state.json` marks the folder. If it is not there, for example because the disk is not connected, the
  sync stops. It also stops when the folder in Drive is in the trash.
- A name from Drive that could lead out of the folder, or that the computer cannot have, stays in Drive, and the
  app says so.

**What it does not do yet:** run when the app is closed, sync more than one folder, show files that are not on
the computer, or keep empty folders. Two members cannot sync a group folder.

`state.json` has the names, sizes and times of the files. Other users of the computer cannot open `.n3xu5`.

**What a server with bad intentions can do:** it can hide files, or give older versions, and the sync then removes or
replaces a small number each day with no question. `.n3xu5/removed` has them for 30 days. The clock of the computer
decides when 30 days are over.
