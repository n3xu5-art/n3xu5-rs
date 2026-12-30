# Feature parity with Proton and Signal (planning, 2026-10-30)

**Why:** Nova, 2026-10-30. Our biggest issue is that people coming from mature services find n3xu5
missing what they take for granted. The bar is **at least** Proton Mail, Proton Drive and
Signal, on the things a newcomer reaches for in the first week, without giving up anything n3xu5
already promises (operator-blind, no-JS fallbacks, self-hostable).

**Checked again on 2026-12-30.** The lines that changed say so. How the website and our own app differ is a different
list: `WEB-AND-APP.md`.

Everything below was checked against the port as built on 2026-10-30. "Have" means it works on n3xu5d today.
Priorities: **P1** a newcomer notices within a day; **P2** within a month; **P3** power users.

## Mail (vs Proton Mail)

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| Encrypted at rest, operator-blind | have (`email-gate`, the RS-41 bridge) | — | — |
| Read in the browser | **have** (12-30): the browser keeps the keys on the device, and asks for the password one time on a new one | — | — |
| Subject and sender in the list | have; with scripts off, dates and sizes only | the sender is in the small line, and times are UTC (`WEB-AND-APP.md`, W-3) | P1 |
| **Search** | the desktop app only: senders and subjects of the messages that it has | the same on the website; later an index of the text, sealed under the UDK | P1 |
| **Attachments, in and out** | **have** (12-30) on the website; the desktop app only saves them | send them from the app | P1 |
| Threads / conversations | no | group by `Message-ID`/`In-Reply-To` from the encrypted metadata | P2 |
| Folders and labels | inbox and trash only | labels as encrypted metadata, folders as saved label views | P2 |
| Drafts | no (the preview step is the only pause) | drafts saved encrypted | P1 |
| Reply, reply all, forward | reply only, by hand | proper reply/all/forward with quoting | P1 |
| Contacts | no | an encrypted address book, with each contact's key (WKD or pasted) | P2 |
| Signatures, display name | display name only (the From name) | per-address signatures | P2 |
| Send to outsiders encrypted (Proton's password-protected mail) | no | a link to a message encrypted with a passphrase the sender shares separately | P2 |
| Expiring messages | no | expiry for messages sent inside n3xu5 | P3 |
| Undo send, schedule send | no | a short send delay with undo; scheduled send | P2 |
| Filters, auto-reply | no | client-side filters on decrypt; auto-reply (server sees it was set, not mail) | P3 |
| Your own addresses and aliases | admin assigns them | self-serve aliases within quota; custom domains for projects | P2 |
| Use from a desktop or phone mail app | our own desktop app (12-30), and JMAP on the server (`JMAP.md`) | an IMAP/SMTP bridge on the member's device, decrypting locally (the Proton Bridge model) | P3 |
| Import and export | no | import mbox/eml (encrypted on the way in), export decrypted locally (RS-50) | P2 |

## Files (vs Proton Drive)

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| Encrypted files and names | have | — | — |
| Edit office documents | have (WordCraft, RS-70) | GridCraft, DeckCraft, PdfCraft next; LibreOffice as the desktop option (D-24) | P1 |
| **Folders** | **have** (12-30), on the website and in the app | — | — |
| Previews (images, PDF, text, audio, video) | no | decrypt and preview in the page | P1 |
| **Drag and drop upload, progress, big files** | website: button, folder, and drag and drop, with no bar and a limit for each file. App: a bar, a stop, and files of any size in parts, which continue after a break (12-30) | the same on the website (`WEB-AND-APP.md`, W-8, W-11) | P1 |
| Trash and restore | **have** (12-30), 30 days | "Delete forever" in the app | P1 |
| Versions | no (saving over replaces) | keep the last N versions | P2 |
| **Share with members** | **have** (12-30) on the website: shared folders under a group key | the same in the app | P1 |
| Share links to anyone | no | links carrying the key in the `#fragment` (never sent to the server), optional password and expiry | P2 |
| Search | **have** (12-30), by name, in all folders | search in the text | P2 |
| Desktop and phone sync | the desktop app keeps one folder the same (12-30), while it is open | more folders; a phone app | P3 |
| Photos backup | no | phone app later; the same encrypted store | P3 |

## Chat (vs Signal)

In-site chat is dropped (D-8): Matrix and IRC cover it. Parity, then, is about making **Matrix
feel native** rather than rebuilding Signal:

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| The Chat tab leads somewhere | **have** (10-30): `/chat` points at IRC `irc.n3xu5.art:6697` and Matrix via `element.n3xu5.art` | a default Matrix room to link | P2 |
| One n3xu5 account for Matrix | no: a separate Matrix account | Matrix sign-in through our IdP (OIDC is built; continuwuity and Element support SSO) | P1 |
| E2EE by default, disappearing messages, verified contacts | Matrix offers these per room | sensible defaults in the rooms we create; a short guide | P2 |
| Phone apps | any Matrix app works | point to Element X with the homeserver filled in | P2 |

## Calendar (the settings Nova expected)

**Checked again on 2026-12-30:** the settings are there (`/settings`), and a member can seal their own calendar. The month
page still puts events on days in UTC, and a repeat keeps its UTC time, not its clock time.

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| **Time zone** (yours, and per event) | a member setting (12-30) for times in text; the month page is UTC | the month in the member's zone (`WEB-AND-APP.md`, W-9); a zone for each event (`jiff`, TIME.md §4) | P1 |
| Week start, 12/24 h, date format | **have** (12-30) on the website | the app follows them (`WEB-AND-APP.md`, W-5) | P1 |
| Other calendar systems shown alongside | **have** (12-30) on the website, by the browser's own calendars | ICU4X calendars as overlays (TIME.md §3) | P2 |
| Real moon phases, solstices | no (the "moon" rule just repeats monthly) | astronomical rules (TIME.md §3) | P2 |
| Invites to outsiders, `.ics` import | export feeds only | iTIP invites by mail; import `.ics` | P2 |
| Reminders | no | device-local first (TIME.md §5) | P2 |
| Encrypted calendars | **have** (12-30), if the member turns it on (`/cal/sealed`) | in the same month as the other events | P2 |

## Everywhere

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| **A settings page that's easy to find** | **have** (12-30): `/settings`, a wheel in the top line of each page | search in it | P1 |
| **Themes** (`docs/design/THEMES.md`) | **have** (12-30): five looks and four text sizes on the website | the app follows them; themes of admins | P1 |
| Unlock once per session | **have** (12-30): one time for each device | — | — |
| Onboarding | none | a first-run tour: unlock, recovery choices, second factor, chat | P1 |
| Mobile layout | partial | a pass on every page at phone width | P1 |

## Order of work (recommendation of 2026-10-30; steps 1, 3 and most of 4 are done)

1. **Quick wins:** the chat settings (done 10-30), a Settings page (RS-81), files trash (RS-82), calendar week start and clock (RS-83).
2. **Usable mail:** attachments, drafts, reply all and forward, search, and unlock once per
   session.
3. **Usable files:** folders, previews, drag-and-drop with progress, trash, and member sharing.
4. **Settings hub and themes**, then **calendar settings** (zone, week start, formats).
5. **Matrix sign-in through the IdP.**
6. P2 and P3 in the order members ask for them.
