# Podcast publishing: a member makes a show (design, 2026-12-30)

**Nova, 2026-12-30:** *"And support podcast publishing thru n3xu5 and in webcraft"*.

**Status:** design. Nothing is built. **It must not go live before a lawyer answers the question in §2.** `PODCASTS.md` is about listening and
comes first. The part for Webcraft is in the Webcraft repository, `docs/podcasts.md`. It uses the feed rules of §6 and the same test files.

## 1. The answer in short

1. A member makes a **show**, uploads **episodes**, writes the notes and chooses a time. n3xu5 makes a standard public feed (RSS 2.0) that each podcast app can read.
2. **A published episode is public.** It is not sealed, as Drive files are. The page says this before the first publish, and the member must confirm it.
3. The feed and the sound come from the member's own address, `<handle>.n3xu5.art/shows/<name>/`, without cookies.
4. The sound is stored in B2 with a larger version of the code of `STORAGE.md`, and new episodes stay on the box. Traffic is cheap: a show with 20,000 downloads a month costs us approximately €2.
5. A member can bring a show from a different host, and can take it away with a redirect.

## 2. The gate: a lawyer's answer first

**Why.** US law (17 U.S.C. § 512(c)) protects a service that stores files of its users from claims about copyright, under conditions. One condition is an agent for such claims, in the public list of
the Copyright Office. For this list, the service must give "its full legal name, physical street address (not a post office box)". The office can accept a post office box in special cases, such as
a danger to a person. The price is $6, for three years.

**Nova's rule is: no legal names anywhere.** So today n3xu5 cannot be in this list. We are not lawyers, and we do not know the best answer. The questions for the first visit (planned for February 2027):

1. Is the list necessary for a service of this size, and what is the risk without it?
2. Can a different body or a person who does this as work be the service or the agent, so that no legal name of a member shows?
3. Does the same question count now for member pages, member sites and shared files, which we already store?
4. What must our terms say about copyright, and how fast must we answer a claim?

**Until there is an answer,** the code can be built and tested, but `[podcasts] publish` stays off on n3xu5.art. Listening does not have this problem, because we store no sound of other publishers. A show on a person's own Webcraft site
does not have it for us, because we do not host it.

## 3. What a member sees

- **My shows** at `/podcasts/shows`. "New show" asks for the name, description, language, category, cover, author name and if the show is explicit. It has no answer in advance for "explicit",
  because this is a statement of the member.
- **An episode:** sound file, title, notes, number, season, explicit or not, chapters, transcript, cover (optional) and the time.
- **States:** draft, planned, public, taken back.
  - *Draft.* The words are in a sealed record of their own, `podcast-drafts`, under the member's data key (`PODCASTS.md` §6). No token can read it, so a connected Jellyfin does not see a draft. The sound can wait in Drive. To publish it, the browser opens it and
    uploads it again in the open. It counts two times in the storage until the member deletes the copy in Drive.
  - *Planned.* The episode goes to the server in the open, and the server shows it to nobody before the time. The page says so. The feed is made at each request, so no timer is necessary: an episode is in the feed when
    its time has passed. Before that, its address is a 404.
  - *Taken back.* The episode leaves the feed, and its address answers 410. The page says that apps and archives can keep their copies.
- **Before the first publish,** the page says: "Everybody can hear, copy and keep this, also people without an account. If you delete it here, copies in other places stay. Your author name, not your account, is on it."
  The member writes the name of the show to confirm.
- **Who can publish:** the members who can publish a page (`may_publish`), as for member sites.
- All forms work without JavaScript, except sealed drafts, and with a screen reader.
- **Safety of the public page.** The member's own pages at the same address can run scripts, and the show page must not. It is our page with our words escaped, and its CSP is `default-src 'none'` with our style, `img-src 'self'` and `media-src 'self'`. Sound, transcript and chapters go out with a fixed type, `nosniff` and `sandbox`.
- **The page for listeners,** at `/shows/<name>/`: cover, description, episodes, an ordinary player with no script, notes, transcript, the feed address, and "Report".

## 4. The files

| | Rule | Reason |
|---|---|---|
| Sound | MP3 or M4A (AAC). The server examines the first bytes and reads the length in time | Each app plays them. Apple names these for sound, and Spotify wants 128 kbit/s or more for MP3 |
| Size | the upload limit of the server, and the storage of the member | "the only limits to be hardware capacity" |
| Changes | none. We do not convert or mix | A small server, and the sound stays as the member made it |
| Tags in the file | the page shows them before the publish: author, comment, picture, chapters | A recorder can put a real name there. The first version only shows them, and the member removes them in the program that made the file |
| Cover | JPEG or PNG, square, 1400 to 3000 points, RGB with no transparency. The server writes the picture again | Apple's rule. A new picture has no place or camera data in it |
| Transcript | VTT or SubRip, at most 4 MiB. The page asks for one and does not demand it | WCAG 1.2.1: people who cannot hear need the text |
| Chapters | written on the page, or a JSON file. The server writes `application/json+chapters` | the Podcasting 2.0 standard |

A transcript by machine is not in this design. It needs a computer with more power, or a different company that hears the sound. The private AI box in the money plan could do it later.

**Storage.** The sound uses the member's storage limit, as each file does. One hour at 128 kbit/s is 58 MB, so a show with one hour each week is 3 GB in a year. In B2 this costs approximately $0.02 each month.

- `STORAGE.md` moves only Drive and group files today. The code of the mover and the triggers name these two tables directly. So U-2 is real work: a mover for more than one group of objects, and triggers for the new table. The seal is not necessary for public sound, but one way is simpler than two.
- **New sound stays on the box** also after the copy to B2, until these copies are larger than `hot_bytes` (5 GiB, the operator's number). The oldest unused copy goes first. Today the mover always deletes the local file, so this needs a new state in `remote_objects`.
- The nightly backup must leave out these copies when B2 has them. If not, each backup has 5 GiB more.
- `Store::get_stream` must learn to start in the middle of a file (`Range`), also for sealed files. Podcast apps and Apple need this. The pieces of 256 KiB make it possible.
- **A request for an old episode gets only the part that it asks for from B2.** The file comes back to the box only after 3 full downloads in one day. There is a limit for each IP address. If not, a stranger could ask for one byte of each old episode and use up our free traffic at B2, which Drive also needs.
- Without `[files.remote]`, the sound is on the disk of the box. Then the disk guard is the limit.

## 5. Traffic, and who pays

One download of one hour is 58 MB. Traffic out of our box costs €2 for each TB above the 5 TB or 20 TB that the host includes (`PODCASTS.md` §13).

| A show with one hour each week | Downloads a month | Traffic a month | Cost, if it were all above the limit |
|---|---|---|---|
| in the middle of all shows (26 downloads for an episode in 7 days) | 104 | 6 GB | €0.01 |
| in the best 10% (423) | 1,700 | 98 GB | €0.20 |
| in the best 1% (4,677) | 18,700 | 1.1 TB | €2.17 |
| 100,000 downloads | 100,000 | 5.8 TB | €11.50 |

The numbers of downloads are from Buzzsprout, November 2026. They count only the first seven days.

**n3xu5 pays the traffic.** There is no limit and no slower sound. If a show uses very much, only its publisher sees a gentle note (`TRAFFIC-NOTE.md`), and never the listeners. The member pays for storage above the normal
limit, as for other files.

Cloudflare's free service is not an answer here: its terms want a paid product for large files. A direct public address in B2 is free only up to three times the stored size, then $10 for each TB. That is more than our own traffic.

**Numbers for the publisher.** The server counts downloads for each episode and day, and keeps only the number. It follows the usual idea (IAB): one IP address and one app in one day count one time, after enough bytes for one minute of sound.
To do this, it holds a scrambled form of the IP address in memory for that day, with a key that is new each day and never stored. This is longer than for other pages (minutes), so the privacy page must say it. The page says "downloads", not "people".

## 6. The feed rules

n3xu5 and Webcraft both obey this table. The test files are in `spec/podcast/` of this repository: feeds that are correct, feeds with one fault each, and the expected message. Webcraft keeps a copy, and a list of SHA-256 numbers
shows if the two are different.

| | Rule | Source |
|---|---|---|
| F-1 | RSS 2.0 in UTF-8, with the names `itunes`, `content`, `atom` and `podcast` | Apple, PSP-1 |
| F-2 | A show has title, description (4,000 bytes at most), cover, language, category from Apple's list, and explicit `true` or `false` | Apple |
| F-3 | A show has `link`, `itunes:author`, `atom:link rel="self"` and `podcast:guid` | PSP-1 |
| F-4 | The `podcast:guid` is made one time from the first feed address (UUID version 5, with the name space of the standard) and never changes, also at a new address | Podcasting 2.0 |
| F-5 | An episode has title, one `enclosure` with the correct size in bytes and type, `guid` and `pubDate` | Apple, PSP-1 |
| F-6 | The `guid` of an episode is a random number, `isPermaLink="false"`, and never changes. An imported episode keeps its old one, letter for letter | Apple |
| F-7 | Addresses have only letters a to z, numbers and simple signs, and end in the correct file ending | Apple |
| F-8 | The server answers `HEAD` and `Range` for sound and covers, and `ETag` for the feed | Apple |
| F-9 | Notes have only paragraphs, lists and links. Each link is `http` or `https` | PSP-1, and our safety |
| F-10 | `itunes:duration` is in seconds and comes from the file | Apple |
| F-11 | Transcript, chapters, `person`, `funding`, `license`, season and episode number go in when the member gives them | Podcasting 2.0 |
| F-12 | No email address in the feed. If a directory asks for proof, the member can add a `podcast:txt` line with the text that it gives. If a directory accepts only mail, the page says that an address in a feed stays in archives for good, and we do not add one | Podcasting 2.0, and our privacy |
| F-13 | `podcast:locked` is `yes` at the start, so that no other host copies the show without the member. The member can change it | PSP-1 |
| F-14 | A feed with a fault in F-1 to F-10 does not become public. The page names the fault and the field | our rule |

**Submitting a show to a directory needs an account there and its terms, so the member does this.** The page has a list with the feed address and one line for each large directory. We send nothing to a directory by ourselves.

## 7. A show that moves

**In.** The member gives the feed address of the old host.

1. The member proves that they control the feed: n3xu5 gives a text for this member and this address, good for 7 days, and the member puts it in the old feed (`podcast:txt`, or the description of the show). A feed with `podcast:locked` = `yes` must first change to `no`.
2. **This proves control of a feed, not of a show.** A person can copy a known show to an own address. So if our index has the same `podcast:guid` or the same title and author at a different address, the import stops, and an admin decides.
3. The server reads the feed and gets the sound, with the rules for safe reads (`PODCASTS.md` §4.3), one import at a time. Each file counts for the member's storage when it arrives. It keeps `guid`, dates and numbers. It shows a list of what it did not understand.
4. The member examines the show, publishes it, and sets the redirect (301) at the old host. The new feed has `itunes:new-feed-url`. Apple wants both for at least four weeks. We say: keep them as long as possible.

**Out.** The member gives the new feed address. Our server reads it first: it must be `https`, a podcast feed, and have the same `podcast:guid`. Without this check, a member could use our address to send people to any site. Then our feed address answers 301, also after the member deletes the sound.
Only the feed address does this, and the page of the show has an ordinary link. It stops when the account is deleted, and a held show answers 451 and not 301. The member can also download the full show as a folder: feed, sound, covers and texts. Webcraft can open this folder.

**A new handle.** The handle is in the address. Today, when a member changes the handle, the old addresses answer 404, and a show would lose all its listeners. So the old address of each show answers 301 to the new one. A handle that was used is never given to a different person, so this is safe.

**The new domain in July.** All feeds and sound addresses then answer 301 from `n3xu5.art` to the new domain, and the feeds have `itunes:new-feed-url`. The `guid`s do not change (F-4, F-6). **n3xu5.art must stay ours for years,** because
apps that a person opens one time in a year must still find the redirect. It is better if the first public shows start on the new domain.

## 8. Moderation

- **Reports.** `safety::resolve` learns the addresses of shows and episodes, so a report names the member. Child abuse has the same immediate hold as today (CP-11). A held show or episode answers 451, and its files are kept as the rules say.
- **Copyright.** A report of this type names the work and the person who complains. The lawyer's answer (§2) decides the rest: what we must keep, how fast we act, and how a member can answer.
- **An admin** can hide one episode or a full show without hearing it. The member sees which rule it was, and can answer.
- **Members with many reports** (`ABUSE-SLOWDOWN.md`) publish at most one episode a day until an admin decides. This is a new rule: `ABUSE-SLOWDOWN.md` §5 slows only mail today, and not a member's pages.
- **We do not listen to episodes** and we do not examine sound by machine. The explicit mark is the member's statement. A wrong mark is a reason for a report.
- **Children:** the terms say 16 and older. A child has no page here.

## 9. Money

n3xu5 takes no part of what a show gets. A member can put a link in "Support this show" (`podcast:funding`). It is the member's own link, and the page says so. Advertisements that the server puts in the sound are not in this design.

## 10. What the server knows, in the open

The show, its episodes, the planned time, which member it belongs to, and the number of downloads for each day. The public page and feed have the author name and not the account, but the address has the member's handle. A member who wants to publish with no link to the handle must use an own site, for
example with Webcraft. An own domain for a show can come later (`DOMAINS.md`).

## 11. The parts

U-0 can start at once. The others come after P-9 of `PODCASTS.md`. Each part is one pull request.

| | Part | Done when |
|---|---|---|
| **U-0** | The test files in `spec/podcast/`: correct feeds, feeds with one fault, the messages, and the list of SHA-256 numbers | A check in this repository reads each file. **Webcraft waits only for this part** |
| **U-1** | The feed rules in `crates/podcast`: a writer and a checker | Each file of U-0 gives the correct message. The reader of P-2 reads each feed that the writer makes |
| **U-2a** | `Range` for stored sound, also sealed | A range that crosses two pieces is correct, from the disk and from B2 |
| **U-2b** | The storage group: mover, triggers, copies on the box, backup | A stop at each step loses nothing. The backup does not grow with copies that B2 has. **Separate review, as for row 90** |
| **U-3a** | My shows: tables, forms, states, confirmation, plan, take back | An episode before its time is a 404 for all others, and its sound too |
| **U-3b** | Upload and checks: the length in time and the tags of MP3 and M4A | Broken files give a message. **This needs a reader for sound files. We must choose a library and examine its licence, or write a small reader** |
| **U-3c** | Sealed drafts | No token opens a draft |
| **U-4** | The public page and feed, `HEAD`, the CSP, the redirect after a new handle, the numbers of downloads, and our shows inside `/podcasts` | An open feed checker finds no fault. No IP address is on the disk or in a log. A script in a title does nothing |
| **U-5** | Reports, holds, the copyright way | Nothing of a held show is open at any address. **Only after the lawyer's answer** |
| **U-6** | Import, redirect, full download | A show goes from a test host to n3xu5 and back, and an app sees no episode two times. A redirect to a page that is not the same show is refused |
| **U-7** | Turn it on: terms, privacy page, deploy list | **The lawyer's answer, B2 on, and Nova's yes** |

**For Webcraft sites on n3xu5** (`MEMBER-SITES.md`): `crates/core/src/sites.rs` does not know the types `rss`, `vtt` and `m4a`, and refuses a draft that has one. U-0 adds the three types to the list. The size of 25 MiB for one file stays until the lawyer's answer.

**What we did not check:** the rules of directories other than Apple and Spotify, an upload to a real directory, and how podcast apps behave at a 451 or 410.

**Sources,** read on 2026-12-30: the Copyright Office's [questions about the agent list](https://www.copyright.gov/dmca-directory/faq.html);
[Apple's feed rules](https://help.apple.com/itc/podcasts_connect/en.lproj/itcb54353390.html), [what the server must do](https://podcasters.apple.com/support/823-podcast-requirements) and [a new feed address](https://podcasters.apple.com/support/change-the-rss-feed-url);
[Spotify's specification 1.10](https://providersupport.spotify.com/article/podcast-delivery-specification-1-9); [PSP-1](https://github.com/Podcast-Standards-Project/PSP-1-Podcast-RSS-Specification);
[`guid`](https://github.com/Podcastindex-org/podcast-namespace/blob/main/docs/tags/guid.md), [`txt`](https://github.com/Podcastindex-org/podcast-namespace/blob/main/docs/tags/txt.md) and [`locked`](https://github.com/Podcastindex-org/podcast-namespace/blob/main/docs/tags/locked.md);
[Buzzsprout's numbers](https://buzzsprout.com/stats); [Backblaze's prices](https://www.backblaze.com/pricing.md); [Cloudflare's terms](https://www.cloudflare.com/service-specific-terms-application-services); the pages of Servers.guru in `PODCASTS.md`.
