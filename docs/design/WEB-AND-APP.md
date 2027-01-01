# The website and the app: the same n3xu5

Written 2026-12-30. `scripts/web-and-app.mjs` checks the tables in §3 on each pull request.

**What Nova asked for (2026-12-30).** *"approaching parity with the web and native n3xu5 user experiences and
smoothing out keeping them same or near-same"*. And: *"If anything the web version should be slightly less capable
than the native version since it's both a minor n3xu5 node (opt-in toggle) and a safer place to handle secrets or
operate offline/sneakernetworks"*.

**How we compared.** We ran both against one local server, with the same member, and took a picture of each screen:

```
cargo run -p n3xu5-app --example playground      # the server; it prints how to start the app and who to sign in as
```

The website ran without a real browser: its scripts ran in Node, and a print tool drew the pages. Colors, words and
sequence are correct in these pictures. After that, CI started to use the website in Firefox and in Chrome, with
scripts on and with scripts off (§4). Nobody has tried Tor Browser itself.

## 1. The rules

1. **Daily work is complete on both.** Mail, calendar and files do the same things on the website and in the app. A
   person who cannot install an app must not lose a function that they need each day.
2. **The website is the model for look, words and places.** Where the app is better, the website changes.
3. **The app can do more only for one of these four reasons:** it is a small n3xu5 node (off until the member turns it
   on), it is a safer place for secrets, it works offline, or it carries things through Sneakernet. The website then
   says in one line that the app has it, and why. It does not pretend to do it.
4. **Each platform keeps its own habits.** The website works with scripts off and in Tor Browser. The app works with
   the keyboard and a screen reader. A menu, a file window or a key that is strange on a platform does not go there.
5. **A setting follows the member**, not the device: clock, first day of the week, time zone, look, text size.
6. **A page turns around with its language.** For a language that reads from right to left, the start of a line, a menu
   and the sequence of columns are on the right. So a style says start and end, never left and right
   (`margin-inline-start`, `text-align: start`, `inset-inline-end`), and `<html>` says the language and its direction.
   What a member writes gets its own direction (`dir="auto"`), because a person can write Hebrew on an English page.
   These do not turn around: code, numbers, phone numbers, addresses of pages, the controls and the time line of audio
   and video, game boards, and logos. The check in §4 reads the two shared styles; other pages change when somebody
   works on them.

## 2. The plan

The order is what a person who leaves Proton Mail, Calendar and Drive notices first. Each line is one small pull
request, or a short row of them.

| | Work | Side |
|---|---|---|
| **W-1** | One source for the words, the colors and the sizes (`crates/core/src/words.rs`, `look.rs`). Both sides read it. The app takes the names of the website, and Drive takes small letters. Done. | both |
| **W-2** | The app has the look of the website: square corners and the same buttons (done), and Obel Mono (after #175, which changes the app's fonts). | app |
| **W-3** | The mail list on the website shows the sender first, in the member's own time, with a search. Links in a message open. Done. | website |
| **W-4** | Change and delete an event on the website's normal calendar, and repeats. Done. | website |
| **W-5** | The settings follow the member into the app. Done. | app, one new route |
| **W-6** | Files with a message from the app. Done. | app |
| **W-7** | "delete forever", "empty trash", and more than one message at a time, folders to upload, an event on a shared calendar, Markdown in a message: done. Oldest first, and Markdown while you write: done. | app |
| **W-8** | Undo on the website, and a chosen message beside the list on a wide screen, and a bar and a stop for uploads. Done. | website |
| **W-9** | The website's month in the member's own time zone, and repeats that keep their clock time: done (`crates/core/src/when.rs`, for both sides). The sealed events in the same month: done. | website |
| **W-10** | Done: shared files in the app (`crates/member/src/shared.rs`). To share and to choose people makes keys for others: all of that is in `crates/member/src/people.rs`. | app |
| **W-11** | Files in parts on the website (`DESKTOP.md` §4). Uses the data key: separate review. | website |
| **W-12** | Text that reads from right to left in the app: first the messages and names that the app shows, then the fields, then rows that turn around. The best place for the repair is egui itself, for all apps that use it. | app, and egui |

**Not in this plan:** the functions that no side has (sent mail, drafts, forward, import). They are D-9 in `DESKTOP.md`.
When one of them comes, it comes to both sides, and the check in §4 asks for its line here.

**The browser's encryption in Rust (`BROWSER-WASM.md`).** I recommend it, but after this plan. Two copies of the
encryption are the largest risk that the two sides become different, and that design removes one of them. It is also
security work on the keys of all members, so it needs its own time, its own review and a deploy of its own. W-10 and
W-11 use the code that is there now. Their test vectors help that work later.

## 3. The tables

**State** is one of these:

- **same**: a member finds it in both, and it does the same. Small differences are in the text.
- **on purpose**: only one side has it, or they differ, and it stays so. The last column says why.
- **gap**: it must become the same. The last column names the work in §2, or D-9.

**Code** names the parts that do it: a route of the website, or `Ask::…`, a thing that the app asks for
(`bins/n3xu5-app/src/work.rs`). The check reads this column.

### 3.1 Look and words

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Font | Obel Mono on each page (Nova, 2026-11-04) | the font of the toolkit, not Obel Mono | gap | W-2 | |
| Colors | violet, dark | the same numbers, from the same place | same | | |
| Shape | square corners, buttons with an edge and no fill | the same; the main button of a screen has a weak color behind it | same | | |
| Names of places, buttons and labels | small letters (Nova, 2026-12-30); a full sentence has its capitals | the same names, from the same place | same | | |
| Buttons that only one side has | "new recovery phrase", "my own passphrase", "stop using my password for this", "use my password", "use it to set a new passphrase", "back to list", "seal my calendar", "stop sealing", "delete my sealed events and stop sealing", "people", "new" | "copy the address", "settings in the browser", "refresh", "close", "close n3xu5", "keep it", "discard", "previous month", "next month", "show older messages", "more", "not now", "stop the new version", "put this away", "close the warning" | on purpose | each one belongs to a page or a window that the other side does not have. The website goes to a month or an older page by a link with its name | |
| Size of a file | 1 KB is 1,024 bytes | the same | same | | |
| Text that reads from right to left | the browser puts the letters in the correct sequence; the shared style is ready to turn around | only a line with one such language is correct (see below) | gap | W-12 | |
| Light and dark | the member chooses a look in settings, dark if they do not | the same look; before the sign-in, as the computer is set | same | | `/theme.css` |
| Page for each place, or one window | one page for each place, links at the top | one window, tabs at the top, the list beside the message | on purpose | A window is the habit on a computer. On a wide screen, both show the list beside the message | |
| Keyboard | Tab and Enter; Escape closes a menu | the same, and Ctrl+1, 2, 3 for the tabs, Ctrl+N for a new one, F5 | on purpose | Ctrl+1 and Ctrl+N belong to the browser | |

**Right to left in the app.** Measured with egui 0.37 on 2026-12-30, with lines in Hebrew and in Arabic:

- A line that is all Hebrew or all Arabic shows its letters in the correct sequence, and Arabic letters join.
- A line that has Latin letters or numbers too shows the Hebrew letters **in the wrong sequence**. A person cannot read
  it. The source of egui says that this part is not made yet.
- Each line starts at the left. The place of the text cursor was not tried in the window; the count of letters in a line is
  wrong, so expect faults there.
- Rows can go from right to left (`Layout::right_to_left`), but nothing turns around by itself, and a grid cannot.

Until W-12, a member who writes or reads such text must use the website.

### 3.2 Sign in, unlock, settings

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Sign in | on the sign-in page | opens the same page in the browser, then comes back | on purpose | the password goes to one place only, and passkeys work | `Ask::Start` `Ask::SignIn` |
| Open the keys | the password, one time on each device; a recovery phrase works too | the same | same | | `Ask::Unlock` |
| Make the keys | at the first visit to mail or Drive | sends the member to the browser | gap | D-9 | |
| Lock | "remove keys from this browser" on the encryption page | "lock" in the account menu | same | | `Ask::Lock` |
| Sign out | in the top line | in the account menu | same | | `Ask::SignOut` |
| Settings | `/settings` and the account page | opens the account page in the browser | on purpose | one place for account and security. The app follows the display settings | `/settings` `/api/settings` `Ask::Page` `Ask::Settings` |
| Clock, first day of the week, time zone, date | the member's settings | the same settings | same | | |
| Other calendars and digits | 18 calendars, 11 sets of digits | only the Gregorian calendar and 0 to 9 | gap | no plan yet: the app needs a library for it | |
| Text size | a setting | the same setting; also the zoom of the window (Ctrl and +) | same | | |
| Forum | its own site | "forum" opens it in the browser | same | | `Ask::Forum` |
| A new version | always the newest one | the app says that it is there, and gets it on a press (Windows, Mac, AppImage). Else the system does it | on purpose | a website has no version on the computer | `Ask::LookForNew` `Ask::GetNew` `Ask::OpenNew` |
| Report a problem or an intimate image | `/report`, linked on the front page and on each page of a member | "report a problem or an image" in the account menu opens it in the browser | same | the page works with scripts off and with no account | `Ask::Page` |

### 3.3 Mail

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| The list | sender, subject and the member's own time; 50 on a page | sender, subject and local time; older ones by a button | same | | `/mail` `/api/mail/list` `Ask::Letters` |
| Search | senders and subjects, in the newest 200 and then older ones by a button; needs scripts, because only the browser can open them | senders and subjects | same | | |
| Only unread | a tab with a number | the same; the number is also in the menu | same | | |
| Oldest first | yes | yes; the app gets the whole list for it | same | | |
| Read a message | opens beside the list; on a small screen, or with scripts off, not beside it | opens beside the list | same | | `/api/mail/obj` `/api/mail/read` `Ask::Letter` |
| Markdown in a message | "render markdown" shows it | the same; a link also shows its address | same | | |
| Links in a message | in the text, with the whole address | a list of links under the message, with the whole address | same | | `Ask::Link` |
| Files in a message | save each one | the same | same | | `/api/mail/attachments` `Ask::SaveAttachment` |
| Mark read, mark unread, trash, restore | one or many | the same; also "select all", "select none" and "undo" | same | | `Ask::Mark` |
| Undo after trash | yes | yes | same | | |
| Reply | yes, with the text of the message | the same | same | | |
| Write | to, subject, text, Markdown, files up to 20 MB; a page to look at it before it goes | the same, and "preview" shows it in its place; says if it is encrypted while you write | same | with a server that has no `/api/settings`, the app sends the text as it is and does not offer Markdown | `/api/mail/preview` `/api/mail/attach` `/api/mail/send` `Ask::CanEncrypt` `Ask::ChooseAttachments` `Ask::Send` |
| A message that is not sent yet | stays only in the page | waits while the member reads others, and the app asks before it closes | gap | D-9, drafts | |
| Your own keys and `gpg` | `/mail/keys`, and a download of each message as `.gpg` | none | on purpose | for a browser with scripts off. The app opens the message itself | |

### 3.4 Calendar

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| A month | yes, in the member's time zone. Without the setting, the browser says it; with scripts off too, it is UTC | yes, in the member's time zone | same | | `/cal` `/api/cal/events` `/api/cal/projects` `Ask::Calendar` |
| A list, and a round view | yes | the events of the chosen day | on purpose | the round view is an experiment on the website; the day beside the month does the work of the list | |
| New event | calendar, title, start, end, location, description, chat link, repeats | calendar, title, date, times, place, notes, repeats | gap | no plan yet: a chat link, and an end that is more than one day later | `/api/cal/event` `Ask::SaveEvent` `Ask::Calendars` |
| Repeats | on each event; also with the new and the full moon | on each event | same | | |
| Change, delete | each event on a calendar that the member may write to; works with scripts off | each event of the member's own | same | | `Ask::DeleteEvent` |
| Answer an event | going, maybe, no; approve, disapprove | going, maybe, not going | same | the votes stay on the website: they are for projects | `/api/cal/action` `Ask::AnswerEvent` |
| Share an event, private links, feeds for a phone | yes | opens the browser | on purpose | who can see what stays in one place (`/share`) | `/api/cal/share` `/api/cal/unshare` `/share` `/share/leave` `/share/read/{handle}/{slug}` `/share/{kind}/{id}` |
| A sealed calendar | in the same month as the other events, put there by the browser; its own page has a list, and turns it on and off | in the same month as the other events; the browser turns it on | same | on the website they are not in the list and the round view: only the browser can write them, and the page of the sealed calendar is that list | `/cal/sealed` `/api/cal/sealed` `/api/cal/sealed/out` `/api/cal/sealed/put` `/api/cal/sealed/turn` |

### 3.5 Files

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Folders, names, sizes, dates | yes | yes | same | | `/drive` `/api/drive/list` `Ask::Drive` |
| A page for a browser with scripts off | yes; mail and Drive say so when scripts are off | none | on purpose | the app has no scripts | `/files` `/api/files/trash` `/api/files/restore` |
| New folder, rename, move | yes; also by dragging a row | yes, from the menu | same | | `/api/drive/folders` `/api/drive/rename` `/api/drive/move` `Ask::NewFolder` `Ask::Rename` `Ask::Move` |
| Upload | files and folders, by a button or a drop; a bar and a stop for all of them | the same; a bar and a stop for each file, and "stop all uploads" | same | | `/api/files` `Ask::ChooseFiles` `Ask::ChooseFolder` `Ask::UploadFolder` `Ask::Upload` |
| Files larger than one upload | refused, with the limit | go in parts, and continue after a break | gap | W-11 | |
| Download | yes; not a file in parts | yes, into Downloads, and "open the folder" | gap | W-11 | `/api/files/dl` `Ask::Download` `Ask::ShowFolder` |
| Open and edit a document | in the browser, or in the desktop program | download only | gap | after W-11: open it in the desktop program | `OPEN` |
| Search names | all folders | all folders | same | | |
| Trash, restore | yes, 30 days | yes, 30 days | same | | `/api/files/del` `/api/drive/trash` `/api/drive/restore` `Ask::Trash` `Ask::Restore` |
| Undo after trash | yes | yes | same | | |
| Delete forever, empty the trash | yes, after a question | the same | same | | `/api/files/purge` `/api/drive/purge` `Ask::Purge` |
| Links to a file | "share", then "with a link", "make a link", "copy the link", "send" on a phone, "stop", "close"; "with members" and "share with them" are the other part of that dialog. A file shows "has a link" | none. It does not open a file that has a link yet | gap | the next part of RS-145 step 5 (SHARING.md §12.6) | `/api/drive/links` `/api/drive/links/stop` `CLOSE` `WITH_A_LINK` `WITH_MEMBERS` `MAKE_A_LINK` `COPY_LINK` `SHARE_WITH_THEM` `HAS_A_LINK` |
| Shared files | open, download, change, share, people, leave, stop | the same, and the app shows the key of each person before they get in | same | the website shows the key after it adds somebody | `Ask::Shares` `Ask::InShare` `Ask::FindPeople` `Ask::ShareItem` `Ask::People` `Ask::AddPeople` `Ask::RemovePerson` `Ask::NameShare` `Ask::LeaveShare` `Ask::DeleteShare` `/api/groups` `/api/groups/pubkey` `/api/groups/{id}` `/api/groups/{id}/delete` `/api/groups/{id}/files` `/api/groups/{id}/files/{file}` `/api/groups/{id}/folders` `/api/groups/{id}/leave` `/api/groups/{id}/members` `/api/groups/{id}/members/remove` `/api/groups/{id}/move` `/api/groups/{id}/name` `/api/groups/{id}/purge` `/api/groups/{id}/rename` `/api/groups/{id}/restore` `/api/groups/{id}/trash` `/api/groups/{id}/tree` |

### 3.6 Only in the app, on purpose

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Keep a folder the same on the computer | says that the app has it (after a release that members can install) | "sync this folder", "stop the sync", "make it the same", "bring them back" | on purpose | a page cannot read and write a folder when it is closed, and this is the offline copy | `Ask::ChooseSync` `Ask::StartSync` `Ask::FindSync` `Ask::StopSync` `Ask::Sync` |
| Code that the server cannot change | the server sends the code each time | the code comes from a release that anybody can check | on purpose | this is why the app is the safer place for secrets | |
| A small n3xu5 node | says that the app has it | not built. Its switch goes in the account menu, off at the start | on purpose | the design is a task of its own | |
| Sneakernet | a guide and a drop (`/sneakernet`) | not built | on purpose | a stick or a radio needs a program on the computer | |

### 3.7 Only on the website

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Posts of a group | yes | none | on purpose | the group pages are web pages; the app opens them | `/api/groups/{id}/posts` `/api/groups/{id}/posts/{post}/delete` |
| Podcasts | in work (`PODCASTS.md`) | none | on purpose | not part of daily mail, calendar and files. Look again when it is live | |
| Apps, games, learn, news, chat, support, admin | yes | none | on purpose | they are places of their own, and a browser opens them. The app has what a person does each day: mail, calendar and files. Look at chat again when W-10 is done, because it uses the same keys of a group | |

## 4. The check

`node scripts/web-and-app.mjs` runs in CI. It fails when:

- a route of mail, calendar, Drive, files, groups, shares or settings is in `docs/ROUTES-RS.md` and no line of §3 names it;
- `Ask` in the app has a thing that no line names;
- a line names a route or an `Ask` that is not there any more;
- a line has a state that is not one of the three, or a **gap** or **on purpose** with an empty column after it;
- a **same** has nothing for one of the sides.

It also looks at names. Shared names are in `crates/core/src/words.rs`: Rust uses `words::REPLY`, and a script of the
website imports `REPLY` from `/words.mjs`. The check fails when only one side uses a shared name and no line has it, or
when a button has a name of its own that is not in this document in quotes. So a new button on one side needs a line.
On each page of the website, the check fails if the name of a button or a field starts with a capital letter. A question
is a sentence, so it keeps its capital. Titles of pages are not in this check. The
style sheet does not turn names into capitals.

It reads the app, and the pages for mail, calendar and Drive. It does not see a new field or a new sentence.

`scripts/browser.mjs` uses the website in Firefox and in Chrome, as a member does, and CI runs it on each pull request.
With scripts on, it signs in, opens the keys, reads a message, searches, makes, changes and deletes an event, and gives a file a new name, puts it in
the trash and brings it back. With scripts off, it signs in, makes, changes and deletes an event, and gets its messages and files as
downloads. It fails if a control has no name for a screen reader. CI keeps the pictures of each run.
