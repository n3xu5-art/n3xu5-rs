# Feature parity with Proton and Signal (planning, 2026-10-30)

**Why:** Nova, 2026-10-30. Our biggest issue is that people coming from mature services find n3xu5
missing what they take for granted. The bar is **at least** Proton Mail, Proton Drive and
Signal, on the things a newcomer reaches for in the first week, without giving up anything n3xu5
already promises (operator-blind, no-JS fallbacks, self-hostable).

Everything below is checked against the port as built. "Have" means it works on n3xu5d today.
Priorities: **P1** a newcomer notices within a day; **P2** within a month; **P3** power users.

## Mail (vs Proton Mail)

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| Encrypted at rest, operator-blind | have (`email-gate`, the RS-41 bridge) | — | — |
| Read in the browser | have, after pasting a key or a passphrase unlock | unlock should be remembered for the session and offered on every page | P1 |
| **Subject and sender in the list** | **no**: the list shows dates and sizes until unlocked | decrypt `enc_meta` in the list as soon as the key is unlocked (it's in each row already) | P1 |
| **Search** | no | client-side index of decrypted headers (and bodies on opt-in), kept encrypted under the UDK | P1 |
| **Attachments, in and out** | **no**: `email-gate` keeps only the text body | carry attachments through (encrypted to the same keys) and add them to compose | P1 |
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
| Use from a desktop or phone mail app | no (Proton has its Bridge) | an IMAP/SMTP bridge on the member's device, decrypting locally (the Proton Bridge model) | P3 |
| Import and export | no | import mbox/eml (encrypted on the way in), export decrypted locally (RS-50) | P2 |

## Files (vs Proton Drive)

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| Encrypted files and names | have | — | — |
| Edit office documents | have (WordCraft, RS-70) | GridCraft, DeckCraft, PdfCraft next; LibreOffice as the desktop option (D-24) | P1 |
| **Folders** | **no**: a flat list | folders as encrypted metadata (the files-explorer spec's manifest) | P1 |
| Previews (images, PDF, text, audio, video) | no | decrypt and preview in the page | P1 |
| **Drag and drop upload, progress, big files** | button upload, one shot, 100 MB cap, buffered in RAM | chunked uploads with progress; stream to disk (also the review's memory risk) | P1 |
| Trash and restore | no: delete is permanent | a trash with a retention window | P1 |
| Versions | no (saving over replaces) | keep the last N versions | P2 |
| **Share with members** | no | group-key folders (files-explorer round 6) | P1 |
| Share links to anyone | no | links carrying the key in the `#fragment` (never sent to the server), optional password and expiry | P2 |
| Search | no | client-side, on decrypted names and metadata | P2 |
| Desktop and phone sync | no | a sync client on the shared Rust crates (north star: native clients) | P3 |
| Photos backup | no | phone app later; the same encrypted store | P3 |

## Chat (vs Signal)

In-site chat is dropped (D-8): Matrix and IRC cover it. Parity, then, is about making **Matrix
feel native** rather than rebuilding Signal:

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| **The Chat tab leads somewhere** | the `/chat` page exists, but the live config has no `CHAT_*` settings, so it says "not set up yet" | set them in the live `[env]`: IRC `irc.n3xu5.art` (port 6697 is open), Matrix `matrix.n3xu5.art`, client `https://element.n3xu5.art` | **P1, ready to apply** |
| One n3xu5 account for Matrix | no: a separate Matrix account | Matrix sign-in through our IdP (OIDC is built; continuwuity and Element support SSO) | P1 |
| E2EE by default, disappearing messages, verified contacts | Matrix offers these per room | sensible defaults in the rooms we create; a short guide | P2 |
| Phone apps | any Matrix app works | point to Element X with the homeserver filled in | P2 |

## Calendar (the settings Nova expected)

The calendar variety is **designed, not built**: `docs/design/TIME.md` (time zones, many
calendar systems, real moon phases, encrypted calendars). The port still has one calendar
system (Gregorian), one time zone (UTC) and the reference's fake moon recurrence. So there are
no settings to find. That's a gap, not a hidden page.

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| **Time zone** (yours, and per event) | UTC only | a member setting plus per-event zones (`jiff`, TIME.md §4) | P1 |
| Week start, 12/24 h, date format | fixed | member settings | P1 |
| Other calendar systems shown alongside | no | ICU4X calendars as overlays (TIME.md §3) | P2 |
| Real moon phases, solstices | no (the "moon" rule just repeats monthly) | astronomical rules (TIME.md §3) | P2 |
| Invites to outsiders, `.ics` import | export feeds only | iTIP invites by mail; import `.ics` | P2 |
| Reminders | no | device-local first (TIME.md §5) | P2 |
| Encrypted calendars | no: events are plaintext on the server | TIME.md §5 | P2 |

## Everywhere

| Feature | n3xu5 now | Gap | P |
|---|---|---|---|
| **A settings page that's easy to find** | settings scattered between the app's account page and the IdP | one "Settings" hub linking each area's settings, with search | P1 |
| **Themes** (`docs/design/THEMES.md`) | one fixed style per surface | member and admin themes | P1 |
| Unlock once per session | each page asks again | keep the unlocked key for the tab session in one place (a shared worker or a single app shell) | P1 |
| Onboarding | none | a first-run tour: unlock, recovery choices, second factor, chat | P1 |
| Mobile layout | partial | a pass on every page at phone width | P1 |

## Order of work (recommendation)

1. **Quick wins:** the chat settings (minutes), and sender and subject in the inbox list.
2. **Usable mail:** attachments, drafts, reply all and forward, search, and unlock once per
   session.
3. **Usable files:** folders, previews, drag-and-drop with progress, trash, and member sharing.
4. **Settings hub and themes**, then **calendar settings** (zone, week start, formats).
5. **Matrix sign-in through the IdP.**
6. P2 and P3 in the order members ask for them.
