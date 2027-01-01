# What whoever runs n3xu5 can still see

**Nova, 2026-12-24:** "Outside the hell of moderation, a trauma I'm willing to endure, I want user
data to be as inaccessible as possible to me."

**Status:** §1 was read from the code at `9d22d00`. §2 and §3 are built (#131 and the pull request that
adds this file) and wait for a deploy. §4 is designs, not built. §5 is settings only Nova can change.

Three people are meant by "whoever runs it", and they can see different things:

- **an admin**, signed in to the site;
- **someone with a shell on the box**, who can read the disk and what the server holds in memory;
- **someone with a backup**, and the `age` key that opens it.

Today all three are Nova. The rule for deciding: keep less, for less time, before hiding anything; and
say plainly what stays readable, because a false promise of privacy is worse than none.

## 1. The list

"Shell" means the box or an opened backup. "Sealed" means nobody but the member (and whoever they
share with) has the key.

| What | Admin, on the site | Shell | Kept | Could it be less? |
|---|---|---|---|---|
| **Drive, group files, boards, their names** | no | sealed. Sizes, times, who is in which group, who posted | until deleted; Trash 30 days | padding, later (GROUPS.md §3) |
| **Mail received** | no | sealed, sender and subject too. When each came, its size, read or not | until deleted | the mark of when it was read could go |
| **Mail sent** | no | not stored. It passes through memory, and Resend sees whatever wasn't encrypted to its reader | attachments: a maximum of one hour, on disk, encrypted with a key that is only in memory | — |
| **Mail on its way in** | no | not on the box: Cloudflare's worker (`email-gate`) has it in the open while it encrypts it | — | our own mail server (RS-42) |
| **Role mail** (abuse@ and the rest, #92) | no page; **Claude reads it through the `inbox` connector**, for an admin, and each reading is in `/admin/log` | **plain:** text, sender and subject; no attachments | 30 days, or 7 once opened | sealing it closes it to Claude: §4.1 |
| **Links to files in Drive** | no | the file, its name, the name of the link and the key are sealed. That a file has a link, when it was made and when it ends | until the member stops the link, or 30 days after its end (step 6 of SHARING.md §10) | — |
| **Personal calendars** | no | **sealed, if the member chooses it** (§3): how many private events, roughly how long each is. Otherwise plain: title, place, notes, times. Public and shared events are plain either way | until deleted | — |
| **Project calendars** | was: every project's, crew-only events too. Now only those they're crew on, §3 | plain | until deleted | — |
| **A calendar in Claude** | — | whoever connects it gives Claude what they see on `/cal`. | their token | — |
| **Site drafts, review notes, uploads** | no | **plain** | drafts until closed; notes until deleted | §4.2 |
| **Member pages** | public ones, as anyone | **plain, unpublished ones too** | until deleted | §4.2 |
| **Support tickets and reports** | was: every word, to any admin, unrecorded. Now covered, then sealed: §3 | **sealed, once a spare key has been tried** (§3). Kind, dates, who wrote (a member or a guest), what a report points at. Ones from before stay plain | was: for good. Now 30 days after closing | — |
| **Forum (Lemmy)** | public posts | plain, **private messages too** (Lemmy doesn't encrypt them) | until deleted | point people to encrypted Matrix rooms for private talk, on the page where they would write one |
| **Old board** | public to members | plain | deleted posts kept their words for good. Now gone within the hour | — |
| **Matrix** | — | encrypted rooms: who, where and when. Unencrypted rooms: everything | the server's own setting | — |
| **Gitea** | **a Gitea admin can open every private repository** | plain | until deleted | say so on the page that offers it; no setting hides it |
| **Sneakernet drop** | no | bundles nobody here can open, and not who left them | 30 days at most | — |
| **Sneakernet mailboxes and inboxes** | no | which member each registered mailbox is, and how many bundles wait for them, how big and until when. Not what they say or who left them | mailboxes until removed; a bundle 30 days at most, swept hourly | — |
| **Accounts** | handle, role, day joined, last sign-in, which kinds of second factor, crew address | password hashes; the same dates | last sign-in was to the second. Now its week | — |
| **Outside email address, authenticator seed** | no | sealed with the server's own key, **which is on the box and in the same backup** | until removed | §4.3 |
| **Who invited whom** | used invites, both names | the same, and on every account | was: for good. Now 30 days | — |
| **Donations noted by hand** (`/admin/upgrades`) | amount, transaction and note, beside the handle | the same | for good | §4.3 |
| **How much a member who pays for storage stores** (STORAGE.md §7) | the month's average, beside the handle | the same | two months | — |
| **Members' Jellyfin links** | who has one, how many people, GB this month | who may use whose; children's profile names and minutes on the latest day | traffic was kept for good. Now two months | — |
| **What is watched** | not in n3xu5 | not on the box. **On the Jellyfin computer: who played what and when** | for good, unless its clean-up task was given a time | §5 |
| **Logs** | — | no addresses from n3xu5d. Lines named the account that signed in through GitHub, reset a password or changed a site. Now they don't. Caddy keeps the address of a connection that fails; Element's and Gitea's old logs still hold some | 10 MB each | the `truncate` lines in LOGGING.md wait for a yes |
| **Addresses (IP)** | no | in memory only, to slow guessing | minutes | — |
| **Backups** | — | everything under "Shell", as it was that night. Encrypted in B2. **Up to five in the open on the box** | B2: not written down anywhere; on the box, now two weeks | §4.3 |

**What metadata still says,** whatever is sealed: who has an account and roughly when they were last
here, who shares a group or a site with whom, how much each person stores and when it changed, and when
mail comes in. That is a social graph. Padding and batching blur it, and only having less of it helps.

**What no sealing here fixes:** whoever runs the server also serves the code that runs in the browser and
hands out members' public keys. They could change either and read from then on. Builds made in public
(BUILD-AWAY.md) let others check the server's code, comparing key fingerprints catches a swapped key, and
a signed native client takes the server out of it (PASSWORD-SPLIT.md, GROUPS.md §3).

## 2. Kept for less time (built)

`purge::keep_less`, hourly. The times are `[limits.retention]`'s. The tests are in `tests/purge.rs`.

- A closed or resolved ticket goes, words, contact and all, 30 days after its last change. Three kinds stay:
  one behind a safety event (preserved, 18 U.S.C. § 2258A(h); **for counsel:** how long), one whose
  upheld report still slows a member, who may contest it, and a report of an intimate image that nobody
  has decided on.
- Used and expired invites go after 30 days, and an account forgets who invited it once it is finished.
- The words of a deleted post or thread go within the hour.
- A last sign-in is kept as the Monday of its week.
- What SQLite deletes it now overwrites, so a copy of the file doesn't carry it.
- No log line names a member. A test reads the source for it.
- Unencrypted copies on the box go after two weeks, once the night's backup is safe in B2.

## 3. Moderation that shows little (built)

- **Covered until opened.** The queue and a ticket's page give its kind, state and dates. Words, names
  and contact show only on "open it", once.
- **Every opening is written down first,** in `admin_log`, and whoever wrote the ticket sees the day on
  their own page of it. So are acts on members: disabling, signing out, roles, grants, limits, addresses,
  recovery links, holds. Members are in it by number and a page never by name. The site has no way to edit
  it and the database refuses. Someone with a shell could still get past that.
- **No private link for admins.** A ticket's link opens it for whoever holds it, so admin pages never show
  it, nor does the panel's API, which now gives a ticket's number and no contact. An admin who has one
  anyway, from an old mail, is sent to the covered page. Signed out, it would still open, with no record.
- **Sealed to the admins** (`ticket_seal.rs`). Each ticket has its own key, kept under its private link, of
  which the server has only a hash, and encrypted to each admin's mail key. Whoever wrote it reads it with the
  link, without JavaScript; an admin reads and answers it in their own browser. The words cross the server's
  memory as they arrive and when the link is used.
- **A spare key first.** Nothing is sealed until an admin has made a spare key (a file and twelve words, kept
  apart, offline) and tried it, at `/admin/spare-key`. It opens every ticket when no admin's key does. Without
  it, one lost passphrase would lose every open ticket, and reports the law has us keep. A new admin reads
  tickets from then on, and older ones with the spare key. **For counsel:** how long a preserved report has to
  stay openable, which is how long the spare key must be kept.
- **What a report points at is worked out by machine** when it is sent, so a new handle doesn't dodge it. An
  unpublished page is given only as its member. One button hides a page or site without anyone looking. Its owner is told, and can still change or delete it, and write to us. Reports of child
  abuse keep their own path (CP-11): held at once, preserved, never shown.
- **Reports of an intimate image** (`apps/intimate.rs`, INTIMATE-IMAGES.md) are hidden at once by machine, and
  an admin decides in 48 hours. The report is not connected to an account, also if the person is signed in.
- **Was the report true?** (`apps/results.rs`; Nova, 2026-12-30: "for all reports we should statistically track truth
  vs lie"). An admin picks a result to close a report: true, a mistake, false on purpose, or not known. A wrong report
  is not always a lie, so a mistake has its own result. A report of child abuse is "not known", unless an authority gives
  the answer, because nobody here looks. While the ticket exists, its result is beside it and an admin can correct it.
  When the ticket is deleted, only a number stays, by type and by month: `/admin/safety` shows it. The sender does not
  see the result.
- **A personal calendar can be sealed** (`sealed_cal.rs`, `/cal/sealed`). Each private event is encrypted in the
  member's browser under their data key, times and repeats inside, and the server then takes no private event for
  that calendar in the open. It's a choice, because it costs: no page without JavaScript, no feed for other
  calendar apps, nothing for Claude (whose answers say so), and gone with lost keys. Public and shared events stay
  plain, since others read them. Still to be learned: that it is on, how many events, when one is saved.
- **Counted in public.** `/moderation` says how many tickets were opened and pages hidden in each whole
  month the log holds, up to eleven, and nothing about which.
- **Never a browse.** From a report an admin reaches the one thing it names, not the member's other things.
- **A project's calendar is its crew's** (`access.rs`). An admin decides who is on a crew, may add
  themselves, and that is written down and shows in the project's list of members.
- **Reported pictures** are never shown by n3xu5, so there is nothing to blur. If reports ever carry
  one, it starts covered, grey and silent (CLEAN-WITHOUT-ID.md §7, item 5).

`tests/operator_blind.rs` plants a mark in every private place and walks every address the server has as
an admin. A new page that shows one fails it. **When you add a table with members' words in it, plant a
mark there.**

## 4. Bigger ones, designed and not built

In the order I'd build them.

### 4.1 Seal role mail to the admins

As tickets are (§3), with the same spare key. Mail to abuse@ and the rest is then plain only while it arrives.
Loses: Claude can't read it through the `inbox` connector, which holds no key, so a member of staff opens it
in a browser. That is why Nova asked for the inbox at all (12-23), so it is Nova's to weigh, not done
quietly. Until then: 30 days, 7 once opened, and every reading written down.

### 4.2 Seal drafts, review notes and unpublished pages

- **Review notes and uploads:** sealed on arrival to the keys of the people on the site, as in 4.1. WebCraft
  fetches notes with a token and would need a key too, so notes would show on `/sites` first and in WebCraft
  once it holds one. Someone added later can't read older notes unless an owner shares them again.
- **Drafts:** each file encrypted at rest under a key made from the secret in the draft's address, of which
  the server keeps only a hash. The disk and backups then show nothing; the server sees a file while it
  serves it to someone with the address. A draft whose link is lost can't be looked at, only replaced, and
  going live writes the files out again.
- **Unpublished pages:** encrypted with the member's own data key until published. Editing one would need
  JavaScript, and unpublishing a page would seal it again.

### 4.3 Smaller

- **The server's key and the database share a backup.** Kept apart, neither opens an outside address or an
  authenticator seed alone. The key changes almost never, so one copy kept by hand is enough. The restore
  runbook gets a step.
- **Donations:** drop the transaction field, which can tie a wallet to a handle, and let the amount go once
  the public ledger has it. **For counsel, with the money plan:** whether anyone has to keep who gave what.

## 5. Nova's Jellyfin

Friends and family will use it, and Jellyfin tells its administrator a lot. These are Nova's to change, on
the Jellyfin computer. Nothing in n3xu5 needs them.

| Setting | Now | Change to | What it costs |
|---|---|---|---|
| Activity log: who played what, who signed in and from where. Its scheduled task, "Clean Activity Log" | **no trigger, so it never runs and the log is kept for good** (read in Jellyfin's code, 12-24; not checked on Nova's) | add a daily trigger | — |
| How much of that log the task leaves. `ActivityLogRetentionDays` in `system.xml` | 30 days | 0 | no history to look back on when someone can't sign in |
| Server and conversion logs, which name files. `LogFileRetentionDays` | 3 days | 1 | a day to catch a fault before its log goes. The stream logger, which keeps no names, isn't affected |

**What no setting hides:** whoever runs a Jellyfin sees who is playing what right now, on its dashboard,
and each account's watched marks and where they stopped, because "continue watching" is made of them.
Invitations should say so in a line, as the privacy page does for children's profiles.
