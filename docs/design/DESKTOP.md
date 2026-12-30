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
| **D-8** | Folder sync, on top of D-6. | work in a normal folder |
| **D-9** | Sent mail, files in letters, import, sessions that last longer on a member's own computer, and keys made in the app. | leave Proton |

D-1 to D-4 give a build that a tester can use. The files in that build must still be smaller than
100 MB, and the download page must say so.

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

The icon is a globe from Health Icons, public domain (CC0). It stands in until a person makes a mark for n3xu5.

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

The icon is a globe from Health Icons, public domain (CC0). It stands in until a person makes a mark for n3xu5.

## 4. Big files: the shape (design comes before code)

Today a file is one sealed piece: `IV || AES-256-GCM(data key, body)`. A reader must hold all of it before
it can trust one byte. That cannot work for a film or a disk image, so D-6 needs a second file format:

- a file in parts, each part sealed alone, with its place and "this is the last part" inside the seal, so
  nobody can move, drop or repeat a part. We take a published construction (STREAM, as `age` uses) and do
  not make our own;
- a new key for each file, sealed under the data key;
- an upload that the server knows by an id. The app asks which parts arrived, and it sends the others;
- old files stay as they are, and the browser learns to read the new format before the app writes it.

This is cryptography. A separate reviewer reads it before it merges (`AGENTS.md`).

## 5. Decisions for Nova

None now. The price of 2 TB and the new B2 bucket are in the storage design (#150, `STORAGE.md` §7 and §8).
