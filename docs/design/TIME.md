# Time: calendar, clock, calc — design notes (round 1)

**Status:** notes for after the Rust migration, not a plan of record. Written 2026-10-30, while
porting the reference calendar (RS-26) byte for byte. Nothing here changes the port; the port
is the baseline these notes start from.

**Nova's direction (2026-10-30):** maximal admin and user control across every feature;
Proton/Signal-style operator blindness; and eventually federation, nodes, shards, Tor, I2P and
torrent-style distribution. For time specifically: the calendar should support, adapt to, or
switch between as many kinds of calendar as possible. The same philosophy applies elsewhere
(chess gets extra dimensions, email becomes super-capable). This file applies it to **time**:
the calendar, the clock and date calculation.

---

## 1. Where the port stands (the baseline)

What the ported calendar does, and where it falls short of the direction above:

| Today (reference behaviour, ported as-is) | Gap |
|---|---|
| Times are UTC epoch seconds. `DTSTART` is written "floating" (no zone), and every view renders UTC | No time zones; an event at 18:00 in Savannah shows as 22:00 or 23:00 |
| One calendar system: proleptic Gregorian via JS `Date` | Nothing else can be displayed or recurred in |
| Recurrence: `daily` / `weekly` / `monthly` / `yearly`, expanded at render time, at most 400 steps from the first instance | No RRULE, no exceptions (EXDATE), no "until" or count. A daily event older than 400 days silently stops showing |
| **`full-moon` and `new-moon` recurrences step one calendar month**, like `monthly` | **No moon is computed at all.** The label promises something the code doesn't do |
| `type`: task / event / quest / ritual, plus `parent_id` and `duration_minutes` (from MythOS) | Stored, but no view uses them |
| The server stores and reads every field in plaintext: title, place, description, attendees, RSVPs | Not operator-blind at all. Mail, files and the UDK are; the calendar isn't |
| `.ics` feeds: per event, per project (public only), and a per-user secret-link feed | A feed is plaintext by nature, and whoever fetches it (Google, Apple) reads it |

None of this is a reason to change the port before cutover. Parity first; this is the list of
what the rebuilt calendar has to answer.

## 2. Principles

1. **Store instants, render calendars.** An event's truth is an instant (or an interval) on
   a well-defined time scale, plus the *intent* it was created with ("15 Nisan", "first full
   moon after the March equinox", "every 2nd Tuesday, 18:00 America/New_York"). Calendar
   systems are lenses, never storage formats. Switching a view between Gregorian, Hebrew and
   a MythOS game calendar never rewrites data.
2. **Rules are data, evaluated client-side.** A recurrence rule, a time zone and an
   astronomical event are all computed by the same Rust engine (`n3xu5-time`, below). It runs
   in the browser (wasm), in native clients (uniffi) and on the server only where the user has
   opted into server-side work (reminders, free/busy).
3. **The server holds ciphertext by default.** Calendars, events and RSVPs are encrypted
   objects. Anything the server can read is an explicit, per-calendar disclosure the user
   chose, and the UI says so (§5).
4. **Everything is a policy, at every level.** Tenant defaults, then project, then calendar,
   then user display preference. An admin can constrain things (allowed calendar systems,
   retention, whether public feeds exist, sharing limits) but can never *read* through a
   policy. That is the "maximal control without operator access" split.
5. **Objects are portable.** Each object is content-addressed, signed by its author's key and
   mergeable (CRDT), so it can live on any node, shard or transport (§6) and survive the loss
   of any one of them.

## 3. Calendar systems ("as many as possible")

**Build on ICU4X (`icu_calendar`):** a Rust, wasm-capable Unicode project. It already covers:
- Gregorian, ISO, Julian and Buddhist;
- Japanese (eras), ROC, Coptic and Ethiopian (both eras);
- Hebrew, Indian national and Persian;
- Islamic: civil, tabular, Umm al-Qura and observational;
- Chinese and Dangi (Korean) lunisolar.

It also handles their date arithmetic and formatting. That's a large head start and the
licence is Unicode/MIT-compatible (check it at the time, under `deny.toml`).

Beyond ICU, the plan is a **`CalendarSystem` trait** in `n3xu5-time` with these
implementations:
- **Astronomical calendars:** lunar phases, solstices and equinoxes, the 24 Chinese solar
  terms, sunrise and sunset for a place. These are what `full-moon`/`new-moon` should have
  meant. Use VSOP87 or ELP-style series (or a vetted crate) at minute-level accuracy, and
  publish the accuracy in the UI.
- **Historical and civic:** the French Republican calendar (with decimal time), the Mayan
  Long Count / Tzolkʼin / Haabʼ, and the Hindu lunisolar calendars (complex: several
  regional rule sets, each with an `accuracy` field).
- **Fiscal and organisational:** 4-4-5 retail quarters, academic terms and ISO week dates.
- **Defined by users and games:** a MythOS world, a tabletop campaign or a game calendar.
  These are declarative definitions (months, lengths, intercalation rules, epoch, a rate
  against real time) stored as encrypted objects like everything else and shareable. This is
  the "fractals out" case: a calendar is itself user data.
- **Off-Earth:** Mars sols and the Darian calendar (Coordinated Mars Time), for completeness.

**Multiple systems at once:** a view can overlay several systems (Gregorian with Hebrew holy
days and moon phases), and an event can be *defined* in one system and *shown* in another.

## 4. Clocks and time scales

- **Time scales:** UTC (the default), TAI (no leap seconds, for durations and signed
  timestamps), GPS, UT1 (Earth rotation), local apparent solar time, sidereal time, Mars MTC,
  and **game time** (an epoch plus a rate, which can be paused). Conversions are explicit and
  live in one place.
- **Time zones:** the IANA tz database through **`jiff`** (Rust, tzdb-aware, wasm-capable),
  bundled in the build so it works offline. Events keep their zone ("18:00
  America/New_York"), not just an offset, so a rule change follows the zone.
- **Leap seconds:** carried in the TAI conversions. The table is versioned like tzdata.
- **Trusted time:** signatures and receipts need a time no single node can fake. Use
  Roughtime (several servers, signed answers) or NTS-protected NTP on nodes, and record which
  source and its uncertainty with the timestamp.
- **Ordering without trusting clocks:** in a federated, offline-capable network, wall clocks
  disagree. Object edits carry a **hybrid logical clock** (HLC: wall time plus a counter) for
  CRDT merge order. Wall time is for people; the HLC is for convergence.
- **Clock UI:** several zones and scales side by side, world clocks, timers, stopwatches,
  alarms. Alarms fire on the device, not the server, so the operator doesn't learn when you
  wake up (§5).

## 5. Operator blindness for time data

What the operator can learn from a calendar, and how each item is minimised:

| Leak | Design |
|---|---|
| **Content** (title, place, notes, attendees) | Encrypted per calendar under a calendar key, wrapped to each member's key: the UDK for personal calendars, and for groups the same wrap-to-recipients the board uses (later MLS, for groups that change). The server stores blobs |
| **When things happen** | Recurrence and times live *inside* the ciphertext. Expansion happens on the client. The server never needs "events this month", because the client asks for the calendar's objects and filters locally |
| **Reminders** (the hard one) | The default is device-local alarms. The opt-in is encrypted push with only the *trigger time* visible to the server, marked in the UI as "the server learns when this reminder fires". Optional jitter or batching |
| **Free/busy for scheduling** | Off by default. When on, it's a separate, coarse disclosure the user publishes (busy blocks only, rounded) and revokes |
| **Sharing graph** (who shares with whom) | Visible to a server that routes the shares. Sealed-sender-style delivery (as Signal does) and padding reduce it, but can't remove it. Say so |
| **Size and count patterns** | Pad objects to buckets; batch sync |
| **`.ics` feeds and CalDAV** | These are interop surfaces, plaintext by design. Each feed is an explicit opt-in per calendar, labelled "anyone holding this link, and their calendar provider, reads these events". The current secret-link feed becomes one of these choices, not the default |
| **iTIP/iMIP invitations to outside people** | Plaintext email by nature. Same labelling. Inside n3xu5, invitations are encrypted objects |

**What admins control** (none of it lets them read anything):
- which calendar systems and feeds exist on a tenant;
- retention ceilings;
- whether public, plaintext feeds are allowed at all;
- per-project policy (as with the security policies, D-22).

**What users control:**
- every disclosure in the table above;
- which systems and scales they see;
- per-calendar keys and member lists.

## 6. Federation, nodes, shards and transports

The same object model is what makes the transports possible:

- **Objects:** each is content-addressed (BLAKE3 over its ciphertext), signed by its author,
  and versioned as a CRDT document. Automerge, Loro and Yrs are all Rust options; pick one
  when sync is built, for all apps at once. A calendar is a set of such objects.
- **Nodes and shards:** a node keeps the objects for the calendars its users belong to. A
  shard is just a subset of objects. Sharding is safe because nodes hold ciphertext. For
  durability, erasure-code across nodes (Reed–Solomon, k of n) rather than keeping full
  replicas everywhere.
- **Transports:** iroh (QUIC with hole punching, already the P2P plan), Tor onion services
  and I2P for nodes that want them. Content-addressed objects can also travel over BitTorrent
  (v2) or IPFS-like swarms. Time objects are small; the transport question matters more for
  files and mail, but one object layer should serve all of them.
- **Federation:** instance↔instance trust by key fingerprint, as in the north star. A shared
  calendar spanning instances is a CRDT document whose members' nodes sync it.

### Aside: can a torrent with lost seeds be recovered from known identical pieces?

**Yes, piece by piece, if the bytes exist somewhere.** A torrent's metadata holds a hash for
every piece. Any data that hashes to a missing piece's hash is that piece, wherever it came
from: another torrent of the same file, a local copy, a mirror. Tools that cross-seed or
"recheck" against existing files do exactly this.

There are caveats:
- **v1 torrents** (SHA-1, pieces spanning file boundaries): a piece that straddles two files
  needs both neighbours' bytes at the same offsets. Identical *files* in a different torrent
  often don't line up on piece boundaries, so their pieces hash differently even though the
  content matches. Recovery then means reassembling the files and rechecking, which works if
  you have every file the piece touches.
- **v2 torrents** (BEP 52, SHA-256 per-file Merkle trees, files aligned to pieces): identical
  files have identical hashes across *any* v2 torrent. Deduplication and recovery across
  swarms then work naturally. Prefer v2 if n3xu5 ever distributes over BitTorrent.
- **Nothing recovers bytes nobody has.** A hash can't be inverted. If no copy of a piece
  exists anywhere, it's gone. Hence erasure coding (above): with k-of-n coding, any k
  surviving fragments rebuild the whole even when no complete copy survives. That is the
  property "lost seeds" actually needs.

## 7. Calc

"Calc" here covers several things, all in the same engine:
- **Date arithmetic** across systems. It needs both nominal durations ("one month later",
  calendar-aware, with JS-like overflow or clamping as an explicit option; the port
  reproduces JS's overflow) and exact ones (seconds on TAI).
- **Converters:** "what's 18:00 Savannah in Tokyo", "what Gregorian date is 1 Tishrei 5788",
  "how long until the next new moon".
- **A general calculator:** arbitrary precision and units, so time math, money in the ledger
  and coordinates share one evaluator. It's a candidate for its own `n3xu5-calc` crate
  (IO-free, wasm, uniffi), like `core`.

One engine means the browser, Android, C2-Panel and the server always agree, which is the same
reason `n3xu5-pgp` is shared.

## 8. Crate sketch (when this round starts)

```
crates/time   IO-free, wasm + uniffi. The CalendarSystem trait (ICU4X-backed plus our own),
              time scales (UTC/TAI/UT1/sidereal/MTC/game), jiff time zones, RRULE+ expansion
              in any system, astronomical events, the HLC
crates/calc   IO-free evaluator: units, arbitrary precision, dates via `time`
```

The calendar app becomes a client of `time` and of the shared object and sync layer. The
server's calendar routes shrink to storing and relaying encrypted objects, plus the opt-in
disclosures (feeds, free/busy, reminder triggers).

## 9. Migrating from the port

1. **Keep the port** through cutover. It is the parity baseline and what current users see.
2. **Add zones and RRULE behind the same tables** (`events.tzid`, `events.rrule`). Keep the
   old `recurrence` values as aliases (`monthly` becomes `FREQ=MONTHLY`). The moon values
   become real astronomical rules, flagged as a deliberate behaviour change, because the
   reference's version was wrong.
3. **Encrypted calendars as a new kind,** next to the plaintext ones. A user moves a
   calendar over; plaintext stays possible where it's the point (public project feeds).
   Built for a member's own calendar: `/cal/sealed`, OPERATOR-BLIND.md §3.
4. **Retire server-side expansion** once every client has the engine.

## 10. Open questions for Nova

- **Default time zone:** a tenant default, or always the viewer's device? The reference
  assumes UTC everywhere.
- **Recurrence overflow:** keep JavaScript's overflow ("Jan 31 + 1 month = Mar 3") as an
  option, or clamp to the month's end like most calendar apps? The port overflows.
- **Reminders:** is "server learns trigger times, opt-in" acceptable, or device-only?
- **Game and world calendars:** shared across tenants as a library (a MythOS calendar any
  project can use), or per-tenant?
- **Accuracy budget** for astronomical events (minute-level? second-level?) and for the
  traditional lunisolar calendars where communities disagree.
