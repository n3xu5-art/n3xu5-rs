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
sequence are correct in these pictures. Animations, the pointer and Tor Browser were not tried.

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

## 2. The plan

The order is what a person who leaves Proton Mail, Calendar and Drive notices first. Each line is one small pull
request, or a short row of them.

| | Work | Side |
|---|---|---|
| **W-1** | One source for the words and the colors (`crates/look`). Both sides read it. | both |
| **W-2** | The app has the look of the website: Obel Mono, square corners, the same buttons, the same names. | app |
| **W-3** | The mail list on the website shows the sender first, in the member's own time, with a search. | website |
| **W-4** | Change and delete an event on the website's normal calendar. | website |
| **W-5** | The settings follow the member into the app. | app, one new route |
| **W-6** | Files with a letter from the app. | app |
| **W-7** | "Delete forever", "Empty Trash", and more than one message at a time. | app |
| **W-8** | Undo on the website, and a chosen message beside the list on a wide screen. | website |
| **W-9** | The website's month in the member's own time zone, and repeats that keep their clock time. | website |
| **W-10** | Shared files in the app. Uses group keys: separate review. | app |
| **W-11** | Files in parts on the website (`DESKTOP.md` §4). Uses the data key: separate review. | website |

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
| Letters | Obel Mono on each page (Nova, 2026-11-04) | the font of the toolkit, not Obel Mono | gap | W-2 | |
| Colors | violet, dark | the same violet; its borders are lighter, and it has a second copy of the numbers | gap | W-1 | |
| Shape | square corners, buttons with an edge and no fill | round corners, the main button is full of color | gap | W-2 | |
| Names of the three places | mail, cal, drive | Mail, Calendar, Files | gap | W-2 | |
| What mail holds | messages | letters | gap | W-2 | |
| Start a message | "compose" | "Write a letter" | gap | W-2 | |
| The top folder of the files | My Drive | My files | gap | W-2 | |
| Fields of an event | location, description, chat link | Place, Notes, no chat link | gap | W-2 | |
| Capital letters | small letters in mail and calendar, capitals in Drive | capitals | gap | W-2. A question for Nova: which one is n3xu5? | |
| Size of a file | 1 KB is 1,024 bytes | 1 KB is 1,000 bytes, so the same quota reads 10.0 GB and 10.7 GB | gap | W-1 | |
| Light and dark | the member chooses a look in settings, dark if they do not | as the computer is set | gap | W-5 | `/theme.css` |
| Page for each place, or one window | one page for each place, links at the top | one window, tabs at the top, the list beside the message | on purpose | A window is the habit on a computer. W-8 brings the list beside the message to wide screens | |
| Keyboard | Tab and Enter; Escape closes a menu | the same, and Ctrl+1, 2, 3 for the tabs, Ctrl+N for a new one, F5 | on purpose | Ctrl+1 and Ctrl+N belong to the browser | |

### 3.2 Sign in, unlock, settings

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Sign in | on the sign-in page | opens the same page in the browser, then comes back | on purpose | the password goes to one place only, and passkeys work | `Ask::Start` `Ask::SignIn` |
| Open the keys | the password, one time on each device; a recovery phrase works too | the same | same | | `Ask::Unlock` |
| Make the keys | at the first visit to mail or Drive | sends the member to the browser | gap | D-9 | |
| Lock | "remove keys from this browser" on the encryption page | "Lock" in the account menu | same | | `Ask::Lock` |
| Sign out | in the top line | in the account menu | same | | `Ask::SignOut` |
| Settings | `/settings` and the account page | opens the account page in the browser | on purpose | one place for account and security. The app follows the display settings (W-5) | `/settings` `Ask::Page` |
| Clock, first day of the week, time zone, date | the member's settings | from the computer; on Windows and Mac always 12 hours and Sunday | gap | W-5 | |
| Text size | a setting | the zoom of the window (Ctrl and +) | gap | W-5 | |
| Forum | its own site | opens it in the browser | same | | `Ask::Forum` |
| A new version | always the newest one | the app says that it is there, and gets it on a press (Windows, Mac, AppImage). Else the system does it | on purpose | a website has no version on the computer | `Ask::LookForNew` `Ask::GetNew` `Ask::OpenNew` |
| Report a problem or an intimate image | `/report`, linked on the front page and on each page of a member | opens it in the browser, from the account menu | same | the page works with scripts off and with no account | `Ask::Page` |

### 3.3 Mail

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| The list | the date is first, the sender is in the small line, times are UTC, 50 on a page | sender, subject and local time; older ones by a button | gap | W-3 | `/mail` `/api/mail/list` `Ask::Letters` |
| Search | none | senders and subjects | gap | W-3 | |
| Only unread | a tab with a number | a box to tick, the number is on the tab "Mail" | same | | |
| Oldest first | yes | no | gap | W-7 | |
| Read a message | opens above the list, and the list goes down | opens beside the list | gap | W-8 | `/api/mail/obj` `/api/mail/read` `Ask::Letter` |
| Markdown in a message | a button shows it | plain text only | gap | W-7 | |
| Links in a message | plain text, nothing to press | a list of links under the message | gap | W-3 | `Ask::Link` |
| Files in a message | save each one | the same | same | | `/api/mail/attachments` `Ask::SaveAttachment` |
| Mark unread, trash, restore | one or many | one | gap | W-7 | `Ask::Mark` |
| Undo after trash | yes | yes | same | | |
| Reply | yes, with the text of the message | the same | same | | |
| Write | to, subject, text, Markdown, files up to 20 MB; a page to look at it before it goes | to, subject, text; says if it is encrypted while you write | gap | W-6 | `/api/mail/preview` `/api/mail/send` `Ask::CanEncrypt` `Ask::Send` |
| A message that is not sent yet | stays only in the page | waits while the member reads others, and the app asks before it closes | gap | D-9, drafts | |
| Your own keys and `gpg` | `/mail/keys`, and a download of each message as `.gpg` | none | on purpose | for a browser with scripts off. The app opens the message itself | |

### 3.4 Calendar

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| A month | yes, in UTC | yes, in the member's time zone | gap | W-9 | `/cal` `/api/cal/events` `/api/cal/projects` `Ask::Calendar` |
| A list, and a round view | yes | the events of the chosen day | on purpose | the round view is an experiment on the website; the day beside the month does the work of the list | |
| New event | calendar, title, start, end, location, description, chat link | title, date, times, place, notes, repeats; only on the member's own calendar | gap | W-7 | `/api/cal/event` `Ask::SaveEvent` |
| Repeats | only on the sealed calendar | on each event | gap | W-4 | |
| Change, delete | only on the sealed calendar | each event of the member's own | gap | W-4 | `Ask::DeleteEvent` |
| Answer an event | going, maybe, no; approve, disapprove | going, maybe, not going | same | the votes stay on the website: they are for projects | `/api/cal/action` `Ask::AnswerEvent` |
| Share an event, private links, feeds for a phone | yes | opens the browser | on purpose | who can see what stays in one place (`/share`) | `/api/cal/share` `/api/cal/unshare` `/share` `/share/leave` `/share/read/{handle}/{slug}` `/share/{kind}/{id}` |
| A sealed calendar | its own page, as a list; turn it on and off there | in the same month as the other events; the browser turns it on | gap | W-9 | `/cal/sealed` `/api/cal/sealed` `/api/cal/sealed/out` `/api/cal/sealed/put` `/api/cal/sealed/turn` |

### 3.5 Files

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Folders, names, sizes, dates | yes | yes | same | | `/drive` `/api/drive/list` `Ask::Drive` |
| A page for a browser with scripts off | yes | none | on purpose | the app has no scripts | `/files` `/api/files/trash` `/api/files/restore` |
| New folder, rename, move | yes; also by dragging a row | yes, from the menu | same | | `/api/drive/folders` `/api/drive/rename` `/api/drive/move` `Ask::NewFolder` `Ask::Rename` `Ask::Move` |
| Upload | files and folders, by a button or a drop; no bar, no stop | files only, by a button or a drop; a bar and a stop | gap | W-7 for folders in the app, W-8 for the bar | `/api/files` `Ask::ChooseFiles` `Ask::Upload` |
| Files larger than one upload | refused, with the limit | go in parts, and continue after a break | gap | W-11 | |
| Download | yes; not a file in parts | yes, into Downloads, and "Open the folder" | gap | W-11 | `/api/files/dl` `Ask::Download` `Ask::ShowFolder` |
| Open and edit a document | in the browser, or in the desktop program | download only | gap | after W-11: open it in the desktop program | |
| Search names | all folders | all folders | same | | |
| Trash, restore | yes, 30 days | yes, 30 days | same | | `/api/files/del` `/api/drive/trash` `/api/drive/restore` `Ask::Trash` `Ask::Restore` |
| Undo after trash | only from the trash | yes | gap | W-8 | |
| Delete forever, empty the trash | yes | no | gap | W-7 | `/api/files/purge` `/api/drive/purge` |
| Shared files | share, people, leave, stop | none | gap | W-10 | `/api/groups` `/api/groups/pubkey` `/api/groups/{id}` `/api/groups/{id}/delete` `/api/groups/{id}/files` `/api/groups/{id}/files/{file}` `/api/groups/{id}/folders` `/api/groups/{id}/leave` `/api/groups/{id}/members` `/api/groups/{id}/members/remove` `/api/groups/{id}/move` `/api/groups/{id}/name` `/api/groups/{id}/purge` `/api/groups/{id}/rename` `/api/groups/{id}/restore` `/api/groups/{id}/trash` `/api/groups/{id}/tree` |

### 3.6 Only in the app, on purpose

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Keep a folder the same on the computer | says that the app has it (after a release that members can install) | yes | on purpose | a page cannot read and write a folder when it is closed, and this is the offline copy | `Ask::ChooseSync` `Ask::StartSync` `Ask::FindSync` `Ask::StopSync` `Ask::Sync` |
| Code that the server cannot change | the server sends the code each time | the code comes from a release that anybody can check | on purpose | this is why the app is the safer place for secrets | |
| A small n3xu5 node | says that the app has it | not built. Its switch goes in the account menu, off at the start | on purpose | the design is a task of its own | |
| Sneakernet | a guide and a drop (`/sneakernet`) | not built | on purpose | a stick or a radio needs a program on the computer | |

### 3.7 Only on the website

| | Website | App | State | Next, or why | Code |
|---|---|---|---|---|---|
| Posts of a group | yes | none | on purpose | the group pages are web pages; the app opens them | `/api/groups/{id}/posts` `/api/groups/{id}/posts/{post}/delete` |
| Podcasts | in work (`PODCASTS.md`) | none | on purpose | not part of daily mail, calendar and files. Look again when it is live | |
| Apps, games, learn, news, chat, support, admin | yes | none | on purpose | they are places of their own, and a browser opens them | |

## 4. The check

`node scripts/web-and-app.mjs` runs in CI. It fails when:

- a route of mail, calendar, Drive, files, groups, shares or settings is in `docs/ROUTES-RS.md` and no line of §3 names it;
- `Ask` in the app has a thing that no line names;
- a line names a route or an `Ask` that is not there any more;
- a line has a state that is not one of the three, or a **gap** or **on purpose** with an empty column after it;
- a **same** has nothing for one of the sides.

It cannot see a new button that uses no new route and no new `Ask`. After W-1, a button takes its name from the one
source, and the check then also looks for a name that only one side uses.
