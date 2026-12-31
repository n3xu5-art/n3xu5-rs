# Podcasts: find, follow and play shows (design, 2026-12-30)

**Nova, 2026-12-30:** *"Can users search, favorite, download, and otherwise interact with podcasts thru our Jellyfin yet?
Would that be hard to wire in?"* The answer was a choice of three: a page in n3xu5, a Jellyfin plugin, or a separate
server. Nova: *"Start the design"*, for the page in n3xu5. Then: *"And plan to integrate it to our own Jellyfin plugin that we'll make
down the road a bit"*, *"And support podcast publishing thru n3xu5 and in webcraft"*, and *"If anyone is using hella bandwidth start
prompting them gently for donos"*.

**Status:** the build started on 2026-12-30, after Nova chose "Direct, with a switch" for the sound (§16, choice 1). All parts are off until P-9.
Built: P-1 (`crates/web/src/net.rs`), P-2 (`crates/podcast`), P-3 (`crates/web/src/podcasts/index.rs`, `deploy/podcasts-index.sh`), P-4 (`crates/web/src/podcasts/feeds.rs`, `crates/web/src/apps/podcasts.rs`), P-5a (`crates/web/src/apps/podcast_lists.rs`, `crates/web/static-pages/podcast-lists.mjs`), P-5b (`crates/web/src/apps/podcast_mine.rs`, `crates/web/static-pages/podcasts.mjs`) and P-6a (`crates/web/static-pages/podcast-player.mjs`). Two separate reviews of this design on 2026-12-30 found faults, and they are corrected here.

| File | What it is about |
|---|---|
| this file | Listening, and the connection for a Jellyfin plugin (§11) |
| `PODCAST-PUBLISHING.md` | A member makes a show. It waits for a lawyer's answer |
| `TRAFFIC-NOTE.md` | The gentle note about donations. It waits for the same answer |
| `docs/podcasts.md` in the Webcraft repository | A person makes a show on their own site, with no n3xu5 account |

**The order: listening first, then publishing.** §14 gives the reasons.

## 1. The answer in short

1. **A new page, `/podcasts`, for each member.** It has search, shows, new episodes, favorites, a queue and a player.
2. **Search stays on our server.** The server keeps its own copy of the public list of shows. No other company sees
   what a member searches for, and we need no account.
3. **The server reads feeds, but its disk does not show who reads them.** Feeds are in memory only.
4. **The lists of a member are sealed.** The browser encrypts the shows, favorites, queue and places before they
   leave it. The server cannot open them.
5. **The sound goes from the publisher to the listener.** It does not use our disk or our traffic. The publisher sees
   the internet address (IP address) of the listener, as with each podcast app. A member can press **Hide my address**. Then
   the sound goes through our server.
6. **It uses open standards only:** RSS, OPML and the Podcasting 2.0 names. A member can bring a list from a different app
   and can take it away.

## 2. What a member sees

| Place | What it does | Without JavaScript |
|---|---|---|
| **Search** | Finds shows by name, author and description. A field also takes the address of a feed | works |
| **A show** | Picture, description, episodes, a link to give money to the show, "Follow" | works, but "Follow" does not |
| **An episode** | Notes, player, "Play through n3xu5", chapters, transcript, "Favorite", "Add to queue", "Download" | works, with the player of the browser. "Favorite" and "Add to queue" do not |
| **New** | The new episodes of all shows that the member follows. An episode with no date in the feed never shows here | no |
| **My lists** | Shows, favorites, queue. An episode that the member starts goes to the top of the queue, so that they find it again. Each row says the place, for example "at 12:34 of 1:02:03" | no |
| **Settings** | Speed, skip times, "Hide my address", "Hide explicit shows", import and export, connected Jellyfins | no |

Lists need JavaScript because only the browser has the key. The page says so in one sentence, as `/drive` does.

- The player stays on the page when the member opens a different show or list. If the member goes to a
  different page of n3xu5 in the same tab, the sound stops, and the place is kept.
- The page is for signed-in members. An unfinished account (`MEDIA-LINKS.md` §10) opens only `/watch`, thus not this page.
- `[podcasts]` in the config turns the page on. Without it, `/podcasts` is a 404 and no tile shows.

## 3. Where search comes from

| Source | Account | Who learns the search words | Rules | Result |
|---|---|---|---|---|
| **The public file of Podcast Index, on our server** | none | only our server, in memory | The home page says that the index is available "for free, for any use". We found no licence for the file | **our choice** |
| The API of Podcast Index | free, with a key and a secret | Podcast Index, with the address of our server | The terms (version 1.1) do not permit permanent copies of API content | no |
| The search API of Apple | none | Apple, with the address of our server | About 20 calls a minute. Pictures only to promote the store of Apple | no |
| No search, only feed addresses and OPML | none | nobody | none | works at all times, also without the file |

**The file.** Podcast Index publishes its live feeds as one SQLite file, with no episodes. A writer measured it in 2026:
1.8 GB to download and 5 GB on the disk, with a new file each week. A count of August 2026 found 4.7 million feeds.
About 422,000 of them had an episode in the last 90 days.

**What we keep.** Each week, a script gets the file, and `n3x podcasts index` makes a small file for search (SQLite FTS5,
which our build of SQLite has). It keeps the number, title, author, start of the description, language, feed address, picture address, `podcast:guid`,
explicit mark, date of the last episode and popularity of each show.

- It takes live shows, first those that most people hear, then the newest, until the file has the size in `index_max_bytes` (1 GiB). So the limit is the disk of the
  operator, not a number of shows.
- **Measured** with 2 million made-up shows: 1 GiB holds 1.2 million of them. It takes 3.5 minutes and 50 MiB of memory to make. Half of the searches take
  less than 1 ms, 95 of 100 less than 4 ms, and the slowest took 50 ms (a word that is in every tenth show).
  Real text can give different numbers. We measure again with the real file on the box, before P-9.
- The script needs 15 GiB of free disk for a short time. If they are not there, it stops, keeps the old file and tells the operator. It has a low priority,
  gets the file at 20 MB each second at most, waits for a backup that runs, and does not hold up the next one. Each step has a limit in time and in size.
- Root writes nothing in the folder of the index, because the server's own user could put a link there. The download is in a folder of root.
- The file comes from other people. Thus `n3x podcasts index` reads it in a container of its own. This container has no
  `/keys`, no database of n3xu5 and no network, and it ends after two hours. A view, a virtual table or a computed column in place of the ordinary table is refused, because each can be a program without an end. It obeys SQLite's advice for files that are not trusted: read-only,
  `trusted_schema=OFF`, `cell_size_check=ON`, `mmap_size=0`, and `quick_check` first. `n3xu5d` opens the small file with the same
  settings, because it is made from that data.
- The new file replaces the old one in one step (rename). A file with less than half of the shows of the old one, or with less than 100,000, does not
  replace it. The file is `data/podcasts/index.db`, outside `data/objects`, so the backups do not copy it.

**Before the index goes live, we ask Podcast Index if this use is correct.** The terms are for the API, and the words on the home
page are for the index. The question is a message in Nova's name, so it needs Nova's yes. We do not give the file to other
people.

**The rank:** first the shows with all words in the title, then in the title and the author, then with the description. In each group, a title that is exactly the
words comes first, then the show that most people hear, then a show with an episode in the last 90 days. A search looks at the first 2,000 shows of each group, in the
order of the file, so a word that is everywhere costs no more than a different one. (The usual rank of FTS5, bm25, counts each word in all shows, and took seconds.)
The server takes only the letters and digits of a search, at most 8 different words, and puts each in quotation marks. So a word cannot be a command for FTS5.

**A known limit:** FTS5 divides text at spaces. Search in Chinese, Japanese and Thai finds only the start of a phrase.

## 4. How the server reads a feed

### 4.1 Which feeds

- **A show in the index** has a public address. The server keeps its feed in the shared memory, and all members use the same copy.
- **An address that a member gives, and that is not in the index, can be secret.** Many shows give each supporter a
  private address. Thus the server treats each such address as a password (§9).
- The server decides with its index at each read, and it does not believe the browser. If a public show leaves the index, the server reads it as a private one from then on.

### 4.2 When

The server reads a feed only when a member asks for it. There is no list of feeds to examine at fixed times, because such a list
would show what the members follow.

- A copy is fresh for one hour, or longer if the feed says so (`Cache-Control`, `<ttl>`), up to one day.
- After that, the server asks with `If-None-Match` and `If-Modified-Since`, so that an unchanged feed sends no text again.
- It obeys `Retry-After`, in seconds or as a date. After an error, it waits longer each time, up to one day, and shows the old copy with its date.
- It reads at most 16 feeds of up to 4 MiB at the same time. Only a feed that is larger is read again, with a limit of 32 MiB, one at a time. So slow large feeds do not hold up the others.
- One member can wait for at most 4 pages at the same time, and open 60 in a minute (`RL_PODCASTS`).
- If many members open the same show at the same moment, the server reads the feed one time, and all of them get the answer.
- "My podcasts" asks for each followed show, three at a time. The server reads at most 2 feeds from one host at the same time. One IP address can wait for at most 4 of these answers, and get 600 in a minute (`RL_PODCAST_FEEDS`). The page shows the episodes when they arrive.
- It says who it is: `n3xu5-podcasts/1` with the address of the site.
- If a feed moved (301, or `itunes:new-feed-url`), the server follows, and the lists get the new address at the next visit (P-5c).
- A show that n3xu5 publishes itself (`PODCAST-PUBLISHING.md`) comes from the database and not from the network, because our own host names are not a permitted target.

**In memory only.** The copies are packed and stay in at most `cache_bytes` (128 MiB). The oldest go first. 1,000 episodes with 140 words of notes
each are 1,250 KB, or 700 KB packed (measured on made-up text). The page gets the 100 newest episodes, approximately 70 KB packed, and older ones
when the member asks. After a restart, the memory is empty.

**The most memory it can use,** all together 288 MiB:

| For | Limit |
|---|---|
| The copies, with the marks (`ETag`) of the publishers | 128 MiB |
| Feeds that are on their way here | 16 of 4 MiB, and one of 32 MiB: 96 MiB |
| Feeds that are read or shown at this moment | 64 MiB. The worst feed of 4 MiB needs 38 MiB in the reader (measured), and counts as 32 |

A feed that does not fit waits. Most feeds need less than 2 MiB. A picture that is made smaller (P-8) needs 64 MiB, one at a time.

### 4.3 Safe reads

`crate::net::Outside` is the only way to a server that a member or a feed chose. It connects only to public addresses. **Until 2026-12-30 it had a gap.** It examined the
addresses that a *name* gives. For an address with numbers (`http://127.0.0.1/`), the HTTP library does not ask for a name, and the client connected.
The one caller of that day, the search for mail keys, refused such addresses itself, so there was no hole. P-1 closed the gap: `Outside` examines each address and each redirect, and does not give its HTTP client to other code.

| Rule | Value |
|---|---|
| Address | `http` or `https`, a DNS name, port 80 or 443. No numbers as a host, no name without a dot |
| Not permitted as a target | our own host names, the public address of the box, and all special ranges. For IPv6, only `2000::/3` is permitted, without 6to4, Teredo and the ranges for documents |
| Name and password in the address | only for a private feed. They go only to the first host. They stay if this host moves from `http` to `https` |
| Redirects | 5 for a feed, 10 for sound. The server examines each new address with all rules of this table. A redirect from `https` to `http` is refused |
| Time, for text and pictures | 10 seconds for the first byte, 30 seconds in total |
| Time, for sound | 10 seconds to connect and 60 seconds with no data. No limit in total |
| Size | 32 MiB for a feed, 4 MiB for chapters or a transcript, 8 MiB for a picture. The count is after unpacking, and also of the packed data, because a packed file can be endless and give nothing |
| XML | no document types and no external files. A maximum depth of 32. Bad XML gives a clear message, not a stop |
| Text | The server never passes HTML from a feed to the page. It reads the words, paragraphs and links, and writes new HTML |
| Each address that the page shows or opens | only `http` or `https`: notes, `funding`, `person`, the page of the episode, chapters, and `htmlUrl` in OPML |
| Errors | no address of a feed in a log. The HTTP library puts the address in its errors, so our own errors replace them. This is correct at the usual log level (`info`). At `debug`, the library writes host names, so do not use `RUST_LOG=debug` on the box |

Each request that makes our server connect to a different site is a POST and examines `Origin` (`origin_ok`), with one exception: the page of a show or an episode is a GET, so that it has an address that a
member can keep. It takes only the number of a show in our own index, and it needs the sign-in. **`SameSite=Strict` is not sufficient here:** the pages of members (`bob.n3xu5.art`) are the same site, so a picture on such a page can send the cookie. Thus the server
refuses these pages if the browser says that they are not opened as a page (`Sec-Fetch-Dest`) or are only prepared (`Sec-Purpose`). "Sign out" has the same rule since P-4, because a feed can give the address of "sign out" as its sound. A GET never takes a feed address.

The parser (`quick-xml`, already in our tree) goes in a new crate, `crates/podcast`. It has no network and no disk, and it also builds for WebAssembly.
The desktop app uses the same crate.

**What the server reads from a feed:** RSS 2.0, the names of Apple (`itunes:`), and from Podcasting 2.0: `guid`, `transcript`, `chapters`,
`funding`, `person`, `season`, `episode` and `block`. (`alternateEnclosure`, a second file of the same episode, comes when the player has a choice for it.) If a feed says with `podcast:block` that apps must not show it in public, the page of the show says so and
does not open. Search cannot know this before the feed is read. P-3 examines if the file has such shows.

**Money:** the page shows the `funding` link of a show. It does not read `podcast:value`, because payments are a different decision.

## 5. The player

- **An ordinary `<audio>` element,** with buttons that have words. A video episode uses `<video>`. The Tab key reaches each control, and a
  screen reader hears the name, the state and the time.
- **Nothing goes to the publisher before the member presses play** (`preload="none"`). No sound starts when a page opens. On "My podcasts", the queue continues after an episode ends. A
  member can turn this off. On the page of an episode, a link goes to the queue. A video opens its own page.
- **Speed** from 0.5 to 3, with the pitch unchanged (`preservesPitch`).
- **Skip** 15 seconds back and 30 seconds on. The member can change the numbers.
- **Sleep timer:** 5 to 90 minutes, or the end of the episode.
- **The buttons of the phone, keyboard and headphones** operate it (Media Session).
- **Chapters** come from the JSON file of the feed. A chapter is a button. We do not show its picture, because its host would see the listener.
- **Transcripts** (VTT and SubRip first, other types if feeds need them) show as text. A line with a time is a button. A deaf person can read the full
  episode, and the search of the browser works.
- The server gets chapters and transcripts, with the rules of §4.3. The browser does not go to the publisher for them.
- **The CSP** of these pages gets `media-src 'self' https:`. All other rules stay. Scripts still come only from us.
- An address with `http` works only if the publisher also has `https`, because the browser changes it. If not, the page offers to play through our server.

"Skip silence" and "louder voices" are not in this design. In a browser they need a permission from the publisher's server that many do not give.

## 6. The lists of a member

**Some sealed records for each member**, in one new table that other pages can also use:

```sql
CREATE TABLE sealed_records (
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name    TEXT NOT NULL,      -- the names in the table below
  key_no  INTEGER NOT NULL,   -- which podcast key sealed it: 1, 2, 3 … (0: the data key)
  body    TEXT NOT NULL,      -- IV || AES-256-GCM(key, padded JSON), base64url
  PRIMARY KEY (user_id, name)
);
```

| Record | Sealed with | What is in it | Size of the JSON (measured) | When it is saved |
|---|---|---|---|---|
| `podcasts-key` | the data key | the podcast key and its number | less than 1 KB | one time, and when a member stops a permission (§11) |
| `podcasts-private` | the data key | private shows with their secret addresses, their favorites and queue, and settings | small | when it changes |
| `podcasts-library` | the podcast key | public shows and the queue | 40 KB for 100 shows, 300 favorites and 50 in the queue, both records together | when it changes |
| `podcasts-favorites` | the podcast key | favorite episodes | (see above) | when it changes |
| `podcasts-places` | the podcast key | the place in each episode that is not finished | 7 KB for 200 episodes | at a pause, at the end, when the page goes out of view, and each 2 minutes |
| `podcasts-heard` | the podcast key | the episodes that are finished | 190 KB for 10,000 episodes | when an episode ends |

- **A key only for podcasts.** The browser makes a random key of 256 bits, the podcast key. The member's data key seals it.
  So a member can later give a Jellyfin plugin the podcast lists and *only* these. The data key also opens mail and files, and it never leaves the member's own apps. A secret feed address is a password (§9), so
  it is only under the data key.
- **The seal** is AES-256-GCM, as for Drive. The name of the record is additional data (`n3xu5 podcasts-library v1`), so one record does not
  open as a different one. `encryptBlob` and `decryptBlob` in `udk.mjs` have it as an optional part, and
  `seal_as` in `crates/client` does the same.
- **Two devices.** A device keeps its changes as small steps: "add show X", "remove favorite Y", "the place of Z is 1234", "only the title of X". A save says which
  version it read (the SHA-256 of the sealed text). If the record is different now, the server answers 409. The device then reads the new record, does its
  steps again on it, and saves. Each step can be done two times with the same result. Thus no clock is necessary, and no saved change is lost. If two devices have a place for the same episode, the last one that arrives counts.
- **Two members, one browser.** Each request says whose keys the page has (the SHA-256 of the member's public key). If a different member signed in in another tab, the server refuses it. Without this rule, an open page could put
  lists into an account that cannot open them.
- **The first save** works only if there is no record. The server takes no record from a member who has no keys yet, and none under the podcast key before there is one.
- **All records under the podcast key have the same `key_no`, always.** The server examines this. A save with a new podcast key must have all of these records, sealed again. If not, the answer is 409 and nothing is saved.
  Thus a key change that stops at any step loses nothing: either all of it arrived, or nothing.
- **A record that does not open** (a plugin with a fault, or somebody with a stolen sign-in) does not close the others. The page can start that record again, empty, after the member says yes. If the podcast key itself does not open, all that it sealed
  starts again. A record that opens is never replaced in this way.
- **Missing or old records.** If a record that this page saw before is missing, or if the podcast key has a lower number than before, the page stops and changes nothing.
- **The name of a show** is the `podcast:guid` that it had when the member followed it. If it had none, or if a different show in the list already has that name, it is the SHA-256 of the feed address. It never changes after that, also when the feed gets a different
  one. An episode is 16 characters of the SHA-256 of that name and the episode's `guid`, or its sound address if it has no `guid`.
- Padding goes up to the next 4 KiB. All records of one member together have at most `lists_max_bytes` (4 MiB of base64url, the operator's number), so a key change always fits in one request. A member can save 60 times in a minute.
- `/account/export` has the records (`podcasts.json`), and the deletion of an account removes them.
- **The format is public,** under CC0: `docs/formats/podcast-lists`, with a schema and test data. The tests open the test data with the browser's code and with `crates/client`.

**What it does not give:**

- A place can be up to 2 minutes old if the browser stops suddenly.
- A person who controls the server can give back an old record, or say that there is none. This is also true for Drive. An open page notices a record that is missing, and a podcast key that is older than the one it knows. **It does not notice** an old list
  under the same key, and a new page notices none of these. The page then saves on top of the old list, and what is newer is lost. With an old podcast key, this also undoes a "Disconnect" (§11).
- If a save works and its answer is lost, the page does the same step again. If a different device removed that show in between, it is there again.
- If the server refuses a save, for example because the lists are too large, the page says "Not saved" and goes on with the next step.
- If a save fails for a different reason, the page keeps the steps, says "Not saved yet" and offers "Try again". The browser asks before it closes such a page. A page that closes all the same loses the steps.
- **If a member loses all keys, the lists are lost,** and that account cannot start new ones, because its data key cannot be replaced today. The page offers the OPML export as a copy.

**Import and export (OPML).** The browser reads the file of a different app, because it can contain secret addresses. It then finds the shows one at a time.
The export has all shows. The page says that the file contains private addresses in the open, and it asks before it puts them in.

**No sync with other podcast apps** (the gpodder protocol). The server of such a sync must read the lists. A
member moves a list with OPML.

## 7. The sound, and who sees what

| | Direct (the default) | "Hide my address", or "Play through n3xu5" |
|---|---|---|
| The publisher, and the companies that count downloads for it | see the listener's IP address, browser, episode and time | see our server, not the listener |
| Our server | sees that somebody opened the show. The saves of the place show that a member plays something, but not what | sees which member plays which episode, in memory, until 10 minutes after the last request |
| Our traffic for one hour at 128 kbit/s | 0 | 58 MB in and 58 MB out |
| The numbers of the publisher | correct | too low. The usual rules (IAB) do not count servers in data centers. A small show can lose income from this |

**Why direct is the default:** the member chose the show, and this is how each podcast app operates. It gives creators correct
numbers. It also keeps what a member plays away from the person who runs n3xu5. But an IP address is personal. So one sentence beside the play button
says who sees it, and the button "Play through n3xu5" is there also without JavaScript. The switch makes this the default for the member.

The browser sends no `Referer`, so the publisher does not see that the listener is on n3xu5. Links in the notes go to other sites, and
those sites see who clicks.

**How our server passes the sound on.**

- The browser asks with the show and the episode. The server finds the sound address in the feed and gives back a ticket: a random number, only
  for that member. It ends 10 minutes after the last request, and after 12 hours at most. After a long pause, the page gets a new one by itself. The number and the address behind it are in memory only. After a restart, the page asks for a new one.
- The server follows the redirects one time and keeps the last address. Some shows put different advertisements in each copy, so a second way through the redirects could give a different file. If the kept address stops (403 or 410), it follows them again one time.
- It passes only the bytes, the length, the range and the date. It writes its own type from a short list of sound and video types, with `nosniff` and `Content-Security-Policy: sandbox`.
  It never passes cookies or other headers. If a publisher says `application/octet-stream`, the type in the feed counts.
- It stores nothing. A member can have 2 streams, and a third one ends the oldest. It counts the bytes of all members together for each month, and nothing about who or what.
- **The limit of this protection:** a member can make a feed of their own with a sound address of their choice. So the server can be sent to any public address, but only by
  a member, only for sound types, and never to the special addresses of §4.3.

**Caddy.** Caddy can write a line with the address and the IP when a listener stops a stream. The ticket in such a line opens nothing later, but the line shows that this
IP played something. P-7 has a deploy step that keeps this path out of Caddy's log, and its test reads that log.

## 8. What our server can see

| | On the disk and in backups | In memory, for a moment | Does the request carry the sign-in? |
|---|---|---|---|
| Search words | no | yes | no. Without JavaScript: yes |
| Which shows are read here | no, but a report or a block of a show stores its address. The index is the same for each n3xu5 | yes, until the copy goes | no. Without JavaScript, or when a member opens the page of a show directly: yes |
| Chapters, transcripts, pictures | no | yes | no. Without JavaScript: yes |
| The shows, favorites, queue and places of a member | only sealed: that there is a record, its size, and if it changed since the last backup | no | yes, to save them |
| When a member listens | no time is stored. Two backups show if a place changed between them | the times of the saves show it | yes |
| Which episode a member plays through n3xu5 | no | yes, until 10 minutes after the last request | yes |
| A connected Jellyfin (§11) | that there is one, its permission, and the scrambled form (hash) of its token | its IP address and the times of its saves | a token |
| A private feed address | only sealed | yes, each time that the feed is read | yes |

**With JavaScript, the page asks for public feeds without the sign-in cookie.** With the cookie, 100 requests at each visit would tell the server the
full list of one member. So that these addresses are not open to the full internet, the page gives a
pass. The pass is the same for all members and is good for two days. It shows "a member" and not which one. A limit for each IP address, in memory, protects these requests. The pass cannot be
taken back from one member before it ends.

This prevents mistakes and logs that say too much. It does not stop a person who changes the server: the IP address is the same, and
`OPERATOR-BLIND.md` §1 says what no seal can prevent.

**Search words** go in the body of the request, not in the address, so that no log can keep them.

## 9. Private feeds

The address goes in the body of a request. The server reads the feed, gives the result only to that member and keeps no copy. There is a limit for each
member, because this can be an address of any site. The publisher sees that this supporter reads the feed through n3xu5, because the server says who it is.

When the member plays an episode or opens its chapters, transcript or picture through our server, the page sends the feed address again. The server reads the feed again and takes the address
from it. The report link of a private show does not carry its address.

## 10. Downloads

1. **To the device.** The button opens the file of the publisher in a new tab. A browser lets a site name a file only if the file comes from the same site, so the browser can play the file and not
   save it. For this, the button "Save through n3xu5" uses our traffic one time. With "Hide my address", only this button shows.
2. **To Drive.** The browser gets the file through our server, encrypts it and puts it in the folder `Podcasts`. It needs our
   server because most publishers do not let a page read their files. The file uses the storage of the member: one hour is approximately 58 MB. The largest file is the
   upload limit of the server (100 MB today). For a larger one, the page names the desktop app.
3. **In the desktop app.** The app opens the same sealed records and gets the sound directly from the publisher. With "Hide my address", it uses tickets, and the sound comes through our server. The member chooses
   a folder and, for each show, how many new episodes to keep. A broken download continues where it stopped. First, the app opens a file in the player of the computer. Its own player comes later,
   because it needs new sound libraries and thus its own decision.

A page that plays with no network is not in this design. It needs a copy in the browser that can be deleted at any time, and the desktop app does this better.

## 11. Jellyfin: the connection for our own plugin

Jellyfin has no podcast library. Its documents name films, shows, music, books, photos and mixed. A plugin can add a **channel**, and most Jellyfin apps can open channels. **The plugin
is not built now and has no repository.** This section makes sure that the lists are ready for it.

### 11.1 What the plugin does

| | Where the data is |
|---|---|
| A channel "Podcasts" with the public shows of the member, the new episodes, favorites and queue. No private shows in the first version | from the sealed records to Jellyfin |
| The place in an episode, "played" and the heart | in both directions |
| Search, and follow or stop a show | not in the plugin. The member does this in n3xu5 |

**What we read in Jellyfin's source** (2026-12-30, not tried):

- A channel is the interface `IChannel`. Jellyfin keeps for each user and item: `PlaybackPositionTicks`, `Played`, `PlayCount` and `IsFavorite` (`UserItemData`). `IUserDataManager` saves them and tells the plugin when they change
  (`UserDataSaved`). One tick is 100 nanoseconds. Our place is in seconds. So the place in both directions is possible.
- **A channel is not private to one user.** `ChannelManager` puts the items of a channel in one library for all users, and deletes the items that the last answer did not have. So two members with one channel would see
  each other's shows, or remove them. The first thing to try is one channel for each connected member, with `IsEnabledFor(userId)`, which hides a channel from the other users. **If that does not work, one Jellyfin can connect one account only.**
  J-0 finds this out in a real Jellyfin 12 before we build more.

### 11.2 What sealed lists mean for it

The server of n3xu5 cannot give the plugin the lists, because it cannot open them. Only the member can. So the plugin needs two things, and the member gives both:

- **a token** for the records in the table of §11.3. The token opens nothing else in n3xu5;
- **the podcast key** (§6), and never the data key.

**How the member gives them, with nothing to copy or paste** (`KEYS.md`: no pasted keys):

1. In their Jellyfin, the member opens the page of the plugin and presses **Connect to n3xu5**. The plugin makes a key pair (ECDH, P-256) for this user.
2. A link opens `/podcasts/connect` in the member's browser. The public key of the plugin is in the part after `#`, which a browser does not send to a server. The page puts it in `sessionStorage` before it asks for a sign-in,
   because the sign-in would lose it.
3. The plugin and the page both show a number of 8 digits, made from that public key. **The member compares the two.** A stranger can send a member such a link (RFC 8628 §5.4, as in `MEDIA-LINKS.md` §4), so the page also says: "Go on only if you
   pressed Connect in your own Jellyfin a moment ago."
4. The page says what the plugin gets, and that **the person who runs that Jellyfin can see all of it**. The member chooses "Show my podcasts there" or "Also keep my place", and approves.
5. The browser seals the podcast key, a new token and the member's handle to the public key of the plugin. It leaves the message on n3xu5 under the SHA-256 of that public key, for 10 minutes. Only a signed-in member can leave one, and the first one counts. Only the plugin can open it. The
   plugin then shows the handle that it is connected to, so a member sees if a different person answered.

**To stop,** the member presses **Disconnect** in the settings.

1. The token ends at once.
2. The browser makes a new podcast key and sends all records that the old key sealed, sealed again, in **one request**. The server changes all of them in one transaction, or none. The request names the versions that it read and the old `key_no`.
3. A save with an old `key_no` gets 409. A browser and the desktop app then read `podcasts-key` again. A different plugin stops and asks to be connected again, because it cannot get the new key by itself.

The old plugin keeps what it already read. No design can take that back, and the page says so.

**The keys in this section need a separate review before they are built.**

### 11.3 The interface

It is small, and it is the same one that our own page uses:

| Request | What it does |
|---|---|
| `GET /api/podcasts/records/{name}` | gives a sealed record, its version and its `key_no`. A token can read `library`, `favorites`, `places` and `heard`, and no other name |
| `PUT /api/podcasts/records` | saves one or more records in one transaction. It names the versions and the `key_no` that it read, or gets 409 (§6). A token with "Also keep my place" can save only `favorites`, `places` and `heard` |
| `GET /api/podcasts/connection` | says which permission the token has, and if it is still good |
| `POST /api/podcasts/ticket` | gives a ticket for the sound through n3xu5, for a member with "Hide my address" |

A ticket that a token asked for is an address that opens for each player that has it, because a Jellyfin player has no sign-in at n3xu5. It has the same short life as the others (§7).

The plugin reads the feeds of the shows itself, at the publisher. So n3xu5 does not see what the Jellyfin reads. The publisher sees the IP address of that Jellyfin. For a member
with "Hide my address", the plugin uses tickets, and the page says this before the member connects.

**The format is public:** `docs/formats/podcast-lists`.

### 11.4 Rules for the plugin

- It keeps the token and the key in its own folder, readable only for Jellyfin. It does not write them to a log.
- It saves a place at a stop and each 2 minutes, not at each report of a player. It marks its own writes, so that a place does not go back and forth without an end.
- Never for a child's profile (`MEDIA-LINKS.md` §11): such a profile has no n3xu5 account to connect.
- It is a program for .NET, because Jellyfin loads nothing else. This is an exception to "all in Rust" (D-33). It links to libraries under the GPL 3, so it has its own repository and
  a licence that fits. Our other code does not change its licence.

### 11.5 Its order

| | Part |
|---|---|
| **J-0** | A small test in a real Jellyfin 12: channels for two users, which apps play them, and the place in both directions |
| **J-1** | The public format and its test data. **This is in P-5a,** because the podcast key must be there from the first day |
| **J-2** | `/podcasts/connect`, the token, Disconnect, and the list of connected Jellyfins |
| **J-3** | The plugin, only to read: shows, new episodes, play |
| **J-4** | The place, "played" and the heart in both directions |

J-0 can start at any time. J-2 to J-4 come after P-9 and need Nova's word to start. Until then, a TV can play podcasts in a simple way: the desktop app saves episodes to a folder that the member's own
Jellyfin has as a music library. We did not try this. `/watch` and `/podcasts` each have a link to the other, when both are on.

## 12. Children, explicit shows, pictures and reports

- **A show with an explicit mark** has the word "explicit" beside its name, in search and in lists. The publisher sets this mark. We do not examine it.
  "Hide explicit shows" removes them from search. It is off at the start, and it is a help and not a lock.
- **A child's profile is an account in a Jellyfin.** It has no n3xu5 sign-in, so a child cannot open this page. An adult can put
  chosen episodes in a Jellyfin library that the child's profile can see. The limits of that profile then apply.
- **Reports.** Each show has a "Report" link to `/report`. An admin can block a show by its number or address. Then search, the
  page, the pictures and the sound through our server refuse it. n3xu5 stores no sound of other publishers, so there is no file of ours to remove.
- **Pictures.** If the browser got a picture from each publisher, a search would give the member's IP address to 30 companies. Thus
  the server gets each picture, makes one of 300 by 300 points, and keeps it in the same memory. Only JPEG and PNG, one at a time, with a limit on the size before it opens the picture. Until part P-8, a
  show has a colored square with its first letters.

## 13. Numbers

| | Each month or in total |
|---|---|
| Disk | the index, 1 GiB at most. For a short time each week, 9 GB more |
| Memory | 320 MiB at most: 128 for the copies, 128 for the reads, 64 for one picture |
| Traffic for the index | approximately 8 GB in |
| Traffic for feeds, 10 members with 50 shows each, two visits a day | an estimate of 2 to 5 GB: 30,000 reads, and half of them have a change of 70 to 300 KB |
| Traffic for sound, direct | 0 |
| Traffic for sound, if 10 members each play one hour a day through our server | 17 GB in and 17 GB out |
| Each member | approximately 350 KB of sealed lists after 10,000 episodes |
| Money | 0. No account and no key |

**What traffic costs us.** The box has 4 processors, 8 GB of memory and 80 GB of disk at Servers.guru in the Netherlands (`TEST-DEPLOY.md`). Their two plans of that size include 5 TB or 20 TB of
traffic *out* each month. Traffic *in* is free, and 1 TB more costs €2. We do not know which of the two plans ours is. In both cases, "Hide my address" costs almost nothing. `sound_through_server = false` removes the
switch for an operator who pays more.

## 14. The order, and the parts

**Listening comes first,** for four reasons:

1. Publishing uses the same reader and the same test feeds, to import a show and to examine our own feeds.
2. Listening stores no sound and puts nothing of a member in public.
3. Publishing in n3xu5 needs an answer from a lawyer (`PODCAST-PUBLISHING.md` §2) and B2. The first visit is planned for February 2027.
4. Members can use it each day when P-9 is done.

**Webcraft has its own path.** A person publishes on their own site there. We do not host it, so it needs neither the lawyer nor B2, and it can start at any time.

Each part is one pull request, with its tests. The page is off until P-9.

| | Part | Done when |
|---|---|---|
| **P-1** | Safe reads in `net.rs` (§4.3), and the gap for addresses with numbers | A test server tries each rule: private addresses as a name, as a number, in IPv6 and after a redirect, a slow answer, an endless answer, a packed file that becomes very large. No address is in the log |
| **P-2** | `crates/podcast`: feed, notes, chapters, transcripts | Feeds like those of different publishers, with made-up words, give the correct result. Broken and hostile files give an error, never a stop. No tag and no `javascript:` address from a feed reaches the page |
| **P-3** | The index: the script, `n3x podcasts index`, search | A damaged file or a small file does not replace the old one. A search with each special character of FTS5 works. Size and time measured on a made-up file of the same form; on the real one before P-9 |
| **P-4a** | The feed service: memory, limits, config | Two members share one read. The disk and the log have no show name. The memory stays below its limit with hostile feeds |
| **P-4b** | The pages without JavaScript: search, show, episode, player, block list | §2's third column works, except chapters, transcripts and private feeds, which come later. Nothing goes to a publisher before play |
| **P-5a** | Sealed records, the podcast key, the public format | Two devices that save at the same time lose nothing. A record does not open under a different name. The browser and `crates/client` open the same test data. A key change that stops at each step loses nothing. **Separate review of the seal and the key change** |
| **P-5b** | Follow, new, favorites, queue. The pass (§8) and the limits for one host and one IP address, which this page is the first to need | All by keyboard and screen reader. `tests/operator_blind.rs` finds no mark of the test |
| **P-5c** | Private feeds, OPML, the new address of a feed that moved | The log has no secret address after a fault. The import of an export gives the same list |
| **P-6a** | The player: places, speed, skips, timer, phone buttons, the queue continues | The place moves from one device to a second one. Chrome and Firefox play a real sound in the checks |
| **P-6b** | Chapters and transcripts | A screen reader reads each control. A deaf person can read an episode |
| **P-7** | "Hide my address" and saving through n3xu5. Then, in a pull request of its own, save to Drive | A ticket of a different member and an old ticket are refused. A web page as an answer is refused. Nothing is on the disk or in Caddy's log after a stream |
| **P-8** | Pictures | Very large, broken and false pictures are refused in a short time |
| **P-9** | Turn it on: words for the privacy page, links from the home page and `/watch`, the line on the deploy list | Nova approves the words and gives a yes on a deploy day |
| **P-10** | The desktop app: the same lists, downloads to a folder. Then its own player | The app and the browser open each other's records. A broken download continues |

P-1 to P-3 do not depend on each other. P-7 comes before P-9, because "Hide my address" must be there on the first day.

**New crates:** `quick-xml` and the crate for gzip are already in the lock file, but not in our own list. `image` (JPEG and PNG only) is there for the desktop app, and P-8 would be the first use in the server. Each needs a line in the root `Cargo.toml`.

**The config lines come one deploy after the code,** because an older build does not start with lines that it does not know.

**A first text for the privacy page,** for Nova to change or approve in P-9: "Podcasts: the shows you follow, your favorites, your queue and your place in
each episode are encrypted in your browser, and we can't read them. Our server sees a search, or the page of a show, while it answers, and it doesn't store it. The sound comes from the
publisher, who sees your IP address. If you choose Hide my address, the sound passes through our server, which then knows what you play until a few minutes after you stop. We don't store that. If you add a private feed, our server sees its address each time it reads the feed, and doesn't store it. When you listen, your browser saves your place every 2 minutes, so our server can tell that you are listening, but not to what."

## 15. Later, not in this design

- **A message when a new episode arrives.** The server would have to know who follows what. A sealed way must come first.
- **Pages that a visitor can open without an account,** so that a member can share a show. Today a member shares the publisher's link.
- **Live shows, comments, and lists that friends share.**

## 16. The choices

| # | Choice | In this design | The other way |
|---|---|---|---|
| 1 | Who gets the sound from the publisher (Nova, 2026-12-30: "Direct, with a switch") | The listener, with "Hide my address" | Our server for all, with a switch to go direct. Better against publishers, but we then see what plays, and small shows lose downloads in their numbers |
| 2 | The source of search (made by Claude) | Our own copy of the public file | An API with an account. Fresher, but the other side sees each search |
| 3 | Feeds in memory only (Claude) | Yes | On the disk. Faster after a restart, but it shows what people here read |
| 4 | Sealed records and not one row for each show (Claude) | Yes | Rows. Smaller saves, but the server sees how many shows and favorites a member has |
| 5 | A key only for podcasts (Claude) | Yes | The data key. Simpler, but a plugin would then open mail and files |
| 6 | Private shows in Jellyfin (Claude) | No, in the first version | Yes, with a separate question to the member. The person who runs the Jellyfin would then have the secret address |

**What we did not check:**

- The real file of Podcast Index. Our work computer cannot reach that site, so its size and columns come from articles of 2025 and 2026, and P-3 reads the file first.
- The answer of Podcast Index about our use of the file (§3).
- A real feed or a real sound address. For the same reason, tests use made-up feeds, and the first real try is on a computer of Nova or on the box.
- How many publishers have no `https`, and how many refuse a server in a data center.
- Shows with advertisements that change. They can move the place, chapters and transcript by some seconds or minutes.
- A plugin in a real Jellyfin 12, and which Jellyfin apps show a channel with sound.

**Sources,** read on 2026-12-30:

- Podcast Index: [home page](https://podcastindex.org/), [API description](https://podcastindex-org.github.io/docs-api/pi_api.yaml),
  [terms](https://github.com/Podcastindex-org/legal/blob/main/TermsOfService.md)
- The size of the file: [James Cridland, 2026](https://james.cridland.net/blog/2026/podcast-index-sql-data-mining/). Its columns:
  [Njord, 2025](https://www.njordy.com/2025/08/23/vespa_search_podcast_index/). The number of feeds: [a count of 2026-08-23](https://dev.to/chovy/podcasts-split-by-who-serves-the-feed-am0)
- Apple: [search API](https://performance-partners.apple.com/search-api)
- Standards: [Podcasting 2.0 names](https://github.com/Podcastindex-org/podcast-namespace/blob/main/docs/1.0.md),
  [PSP-1](https://github.com/Podcast-Standards-Project/PSP-1-Podcast-RSS-Specification), [OPML 2.0](https://listparser.readthedocs.io/en/latest/specifications/opml-2.0.html) (a copy)
- How downloads are counted: [IAB 2.1 and 2.2](https://cdn.podnews.net/uploads/iab-v2.1-and-v2.2.pdf)
- Browsers: [mixed content](https://developer.mozilla.org/Security/MixedContent). SQLite: [files that are not trusted](https://www.sqlite.org/security.html)
- Jellyfin: [libraries](https://jellyfin.org/docs/general/server/libraries/), [plugin template](https://github.com/jellyfin/jellyfin-plugin-template), and three files of its source from a copy:
  [`IChannel.cs`](https://git.sudo.is/mirrors/jellyfin/src/branch/master/MediaBrowser.Controller/Channels/IChannel.cs),
  [`IUserDataManager.cs`](https://git.sudo.is/mirrors/jellyfin/src/branch/master/MediaBrowser.Controller/Library/IUserDataManager.cs),
  [`UserItemData.cs`](https://git.sudo.is/mirrors/jellyfin/src/branch/master/MediaBrowser.Controller/Entities/UserItemData.cs), and `ChannelManager.cs` in
  [its own repository](https://github.com/jellyfin/jellyfin)
- Servers.guru: [plans in the Netherlands](https://servers.guru/netherlands-vps/), [questions and answers](https://servers.guru/faq/)
