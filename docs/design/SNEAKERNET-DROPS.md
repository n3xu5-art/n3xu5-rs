# Sneakernet drops, towers and couriers: when walking is the network (design, 2026-12-17)

**Status (2026-12-23):** designed by C on 2026-12-17 from Nova's want of the same day. Row 80 (SN-10) is built
(n3xu5-art/sneakernet#1, 12-23; two changes from this text, marked "Changed in building" in §3.5 and §4.1); rows 81 to 85
are not built. What it stands on is: `sn send --drop` (SN-2c, sneakernet repo) and n3xu5's online drop
(live 2026-12-23, #84). Recorded as **D-60** in
`tasks/00-RESTACK.md`; the work is queue rows 80 to 85 (§10). It extends `SNEAKERNET.md` (D-58) and re-decides
nothing there: same bundle, same envelope, same folder bearer, same blind drop address (`dtn://sn/~drop`, built as
`sn send --drop`, SN-2c). §3.5 (tiers) and §4 (the two new visible blocks) touch cryptography and are written and
reviewed by the strongest model (`~/DevOps/WORKFLOW.md` §3). The visual version, with animated diagrams, the
handheld's screens and the simulation running live, is `sneakernet-drops/index.html` beside this file
(also on Nova's claude.ai: https://claude.ai/artifact/D7gnC3v4GK8sWEHrDMSAx2). Rerun the numbers with
`node docs/design/sneakernet-drops/run-sim.mjs` and the handheld's ease-of-use test with
`node docs/design/sneakernet-drops/test-handheld.mjs`. The attacks and both tests are §8.2 to §8.4.

**Nova's want (12-17):** *"Pretend it's a sorta apocalypse scenario where sneakernet and USB dead drops and some
sorta towers you plug USBs into are the only way to do internet. Also a concept for a handheld device/Flipper app
that a user would just attach to any USB/NFC/Scuttlebutt/etc dead drop, they could review it for files they're
allowed to view (varying from public to privileged to private) but would also temporarily carry some or all of the
other objects on that drop to other drops."*

**The answer in one paragraph.** Three kinds of place and one kind of person. A **drop** is dumb storage left
somewhere (a stick in a wall, an SD card under a bench, an NFC tag on a lamp post, a QR poster). A **tower** is a
powered node with ports, storage and, where there is one, a radio link to other towers. A **courier** is anyone
walking past with a handheld (a Flipper Zero running the `courier` app, a phone, a laptop with `sn courier`). At
every stop the handheld does one **sync**: take what opens for you, leave what the place lacks, then choose what to
carry onward, rarest first, within its room. Couriers need no keys to carry and learn nothing they carry. Three
**tiers** decide who may read: public (signed, readable by all), circle (encrypted to a group's key, or to a key
handed over in person), private (encrypted to one person, blind). Two new visible blocks make shared drops
survivable: **postage** (a small proof of work that floods must pay) and a **delivery tag** (a hash whose preimage
the recipient releases, so every holder can drop a delivered bundle). The simulation (§8) says what matters most:
**link the towers by radio (+14 points of delivery), make floods pay (39% → 61%), carry rarest first (+4 points,
12 ticks sooner)**, and pay couriers in something physical, because free riders get their mail exactly as well as
carriers do.

## 1. The scenario

The long outage: no internet, no cell, power in patches. People still need to send letters, maps, medicine notes,
news, keys, revocations, school lessons and photos. What is left:

| Thing | Example | Holds | Reads it |
|---|---|---|---|
| **USB drop** | A stick cemented into a wall with only the plug showing; a stick in a library drawer | GBs | Anything with a USB host: a tower, a phone with OTG, a laptop through an airlock (§6.3), the handheld with a host module (§6.2) |
| **SD/card drop** | A microSD taped under a bench | GBs | Same |
| **NFC drop** | An NTAG216 sticker on a lamp post | 888 bytes | A phone, a Flipper |
| **Paper drop** | A QR poster on a notice board (the QR bearer, SN-2a) | Up to 64 KiB across codes | Any camera; anyone can type the words |
| **Scuttlebutt pub** | A pub on a local Wi-Fi island | Public feeds | An SSB client |
| **Tower** | A solar mast or a shopfront box: a single-board computer, a disk, USB ports, an NFC pad, a local Wi-Fi page, optionally a LoRa radio | Tens of GBs | Itself |
| **Courier** | Anyone with a handheld | What their device holds | Their own keys only |

Nobody is online. Every byte moves because a person walked.

## 2. Who plays, and what they want

| Player | Wants | Can do | Must be stopped from |
|---|---|---|---|
| **Sender** | Their bundle reaches one person, a circle, or everyone; nobody learns who wrote to whom | Seal, stamp, leave at a drop | Nothing: the sender is the reason |
| **Recipient** | Their mail, soon; to read only what is theirs | Sync anywhere; release delivery tags | Being found by where they pick up |
| **Courier (honest)** | The network to work, because they are a recipient too; something for the walk | Carry, leave, evict expired | Learning what they carry; being made to vouch for it |
| **Free rider** | Their own mail, at no cost | Sync for themselves only | (Not stopped: out-competed, §7.3) |
| **Flooder** | Fill drops with junk until real mail is pushed out | Leave many bundles | Pushing out stamped mail without paying (§4.1) |
| **Black hole** | Take bundles and throw them away | Carry nothing onward | Being the only copy (§3.4: carry rarest first, drops keep copies) |
| **Watcher** | Learn who talks to whom, where people live | Watch a drop, copy everything on it | Linking sender to recipient (§7.4) |
| **Seizer** | Take a handheld or a drop and read it later | Seize, copy, coerce | Reading it (ciphertext; post-quantum opt-in, SNEAKERNET §6); finding keys on a courier who carries none (§6.1) |
| **Wiper** | Erase a drop | Delete everything on a stick | Erasing the network (copies live on couriers and towers) |
| **Tower keeper** | Keep the tower useful and safe; spend power well | Run the tower's policy, pay couriers in charge | Being attacked through a port (§5.1) |

## 3. The sync: one rule at every stop

### 3.1 What a drop looks like

A drop is the folder bearer (SPEC §3) with one plain file and one plain folder more:

```
sneakernet/
  README.txt          what this is, in plain words (as today)
  DROP.txt            "drop", the room it offers (bundles and bytes), the day it was set up: key=value lines
  bundles/
    3f9a….bundle      named by SHA-256, as today
  tags/
    9c1e…             delivery tags released (§4.2): the file's name is the tag's preimage, hex; empty file
```

`DROP.txt` is what turns a folder into a **shared drop**: a folder without it keeps today's rule ("nothing is
deleted"). With it, a courier's handheld may delete, on the drop's behalf, bundles that are expired, bundles whose
delivery tag is in `tags/`, and, when the drop is full and a better bundle is waiting, the bundle with the least
postage per byte, oldest first (§4.1). A drop can't do this itself: it is a stick. Anyone who holds a stick can wipe
it anyway; what protects the network is that copies live elsewhere (§3.4).

### 3.2 The steps

Every stop, whatever the bearer, runs the same five steps. The handheld does them in seconds; a person sees one
screen before and one after (§6.4).

1. **Look.** List `bundles/` and `tags/`. The names are hashes, so the listing is the summary vector DTN's epidemic
   routing exchanges: no bundle is read to know what is there. Refuse and name anything that isn't a plain file of a
   safe size (SPEC §3.3).
2. **Forget the dead.** Every delivery tag the handheld knows goes onto the drop, every tag on the drop goes onto the
   handheld; then each side drops expired bundles and bundles whose tag is now known.
3. **Take what is yours.** In reader mode (§6.1), try each new bundle against your keys (blind bundles are tried;
   mailboxes you hold are matched first). What opens goes to your inbox, its delivery tag is queued for release
   (§4.2). In courier mode there are no keys, and this step is skipped.
4. **Leave what the place lacks.** Your own outgoing bundles first, then what you carry for others, best first
   (§3.3), each while the drop has room or holds something worse.
5. **Choose what to carry.** From everything on the drop and on the handheld, keep the best `N` for your room. The
   rest stays where it is.

### 3.3 Which is best

Ordered by, in turn:

1. **Kind:** revocations (SNEAKERNET §5.5), then delivery tags (they are tiny), then everything else.
2. **Postage:** stamped before unstamped, when the drop asks for stamps (§4.1).
3. **Rarity:** how many places this handheld has seen the bundle in. Rarest first. This is the courier's own
   estimate, learned from step 1 of every sync; nothing is reported to anyone.
4. **Age:** the day it was made, youngest first; expired bundles never travel.

Rarity is the rule that earns its place in §8: it beats carrying at random by 4 points of delivery and 12 ticks,
because the copies that matter are the ones about to be the last.

### 3.4 Why copies are the defence

A black hole, a wiper and a seizer all take copies away. None of them can take the copies they never saw. Carrying
rarest first spreads every bundle to a few places early, and drops never delete a live bundle that has room. Spray
and Wait (a fixed copy budget per bundle) would be cheaper on storage but needs a counter that every holder
updates honestly: a liar breaks it, and a stick can't hold a counter that two couriers update at once. So we don't
count copies; we estimate rarity.

### 3.5 Who may read: three tiers

What a person on a drop may read is decided by the envelope alone, never by the drop, the tower or the handheld.
The words are queue row 70's sharing model, so a member sees the same three choices on the web and on a stick.

| Tier | Row 70's word | Envelope | Who reads | What a courier sees |
|---|---|---|---|---|
| **Public** | public | An OpenPGP signed message, not encrypted, padded like the rest | Everyone; the signature says who wrote it, and "not met" unless the key is a contact's | The content, if they look. Public means public |
| **Circle** (privileged) | shared with managed people; shared by link | Encrypted to a **circle key** (one OpenPGP key whose secret part the circle's members hold, handed on by introduction, SNEAKERNET §5.3), or to a **passphrase key** (OpenPGP's symmetric-key packet, with a random key handed over in person by QR or NFC: the "link") | The circle | A sealed bundle, the same as private |
| **Private** | private | Today's envelope: to one person's key, recipient hidden, blind or to a mailbox | One person | A sealed bundle |

Circle and private bundles look the same to everyone outside them: same padding, same hidden recipients, same nine
session-key packets. A courier can't tell a letter from a newsletter. Removing someone from a circle means a new
circle key, sent to the rest as private bundles; the guide says that old bundles stay readable to whoever had the
old key. All three are the one envelope (SPEC §4), so there is still one way.

**Changed in building (SN-10, sneakernet SPEC §4.6):** the "link" is not OpenPGP's symmetric-key packet. That packet looks nothing like
the nine public-key ones, so a carrier would see which bundles are for a circle by link, against this section's own rule. Instead the 32
random bytes handed over in person make a Curve25519 key (one labelled SHA-256, clamped), whose packet is the same kind and length as every
other. The cost: GnuPG opens a circle letter only given the circle's key, not from the bytes alone. A public or circle letter carries its
signer's key, so a reader who hasn't met them can check it and is told "not met".

## 4. Two new visible blocks

The bundle profile today refuses any block but the hop count and the payload (SPEC §2.2). A shared drop needs two
things a carrier can see, both carried as BPv7 extension blocks with block types from the private range, both
optional, and both refused if malformed. Written and reviewed by C (row 80).

### 4.1 Postage

**What:** a nonce such that SHA-256 over the bundle's payload hash, the day and the nonce has at least `d` leading
zero bits. `d` is the bundle's postage. **Changed in building (SN-10, SPEC §2.7):** the stamp is made over every field a carrier can't
change without making another bundle (mailbox, day, sequence number, lifetime, tag, payload hash), not the payload and the day alone:
otherwise one paid bundle sent again with new sequence numbers would be many paid bundles. Checking costs one hash, so a Flipper can check every bundle on a drop.

**Why SHA-256 and not Argon2:** checking must be cheap on a 64 MHz chip with kilobytes free; Argon2 costs as much to
check as to make. That is a second job, not a second way of doing one (rule 5: Argon2 stays for passwords).

**What it buys:** a drop that is full keeps the bundles with the most postage per byte and lets the rest go. A
flooder who wants to push out real mail has to pay more than the real mail paid, for every bundle. In §8, 10% of
couriers dumping junk takes delivery from 65% to 39% without postage; with it, 61%.

**How much:** the drop says in `DROP.txt` what it asks (`postage=20` is about a million hashes: a second on a phone,
less on a laptop, too much on a Flipper, which carries stamps but doesn't make them). The sender's device stamps
before sealing finishes. Hashcash's weakness is real: specialised hardware makes stamps cheaply. Postage only has to
cost a flooder more than it costs everyone else; at a tower, §7.2's per-session limit does the rest.

### 4.2 The delivery tag

**What:** 16 bytes, `SHA-256(r)` truncated, where `r` is a random secret the sender puts inside the envelope. When
the recipient opens the bundle, their device later releases `r` as an empty file named by its hex in a drop's
`tags/`. Any holder that sees `r` hashes it, finds the bundle with that tag, and deletes it.

**What it buys:** delivered bundles stop taking room everywhere. In §8 it lowers evictions by 23% and adds 3 points of
delivery; it matters more as drops fill.

**What it costs:** a watcher at the drop where `r` appears learns that the recipient of that bundle passed by.
So: the tag is optional per bundle; the recipient's device releases `r` at a random later stop among its next few
(three by default), never at the drop where it opened the bundle; and a person who says their drops are watched turns tags off (the
"watched" profile, §6.5). Public bundles carry no tag: they are meant to stay.

## 5. Towers

### 5.1 What a tower is

A tower is n3xu5d's node mode (row 74) on a small computer in kiosk form:

- **Ports that only speak storage.** USBGuard allows interface class 08 (mass storage) and nothing else, so a stick
  that pretends to be a keyboard (the classic hostile-stick attack) is refused by the kernel before any software
  sees it. Sticks are mounted read-only, `nosuid,nodev,noexec`, in a sandbox that only the folder bearer's hostile-
  folder reading runs in; writing back happens after the read, to a fresh mount.
- **An NFC pad** for tags and phones; **a local Wi-Fi page** (no internet behind it) where a phone uploads and
  downloads bundles through the same `take` checks (SNEAKERNET §4.5).
- **A disk** that keeps far more than a drop, with the same eviction rule.
- **A radio**, where there is one: Reticulum over LoRa (row 76) between towers, carrying small bundles and every
  delivery tag. In §8 this is the strongest single lever: +14 points of delivery.
- **A screen**: "took 41, left 87, 3 delivery tags, 12 expired dropped". Nothing about content.
- **Power**, and a charging port that pays couriers (§7.2).

### 5.2 What a tower is not

Not an authority: it can't read private or circle bundles, it signs nothing, and a bundle is no more trustworthy for
having passed through one. Not a log of who came: it keeps no record of sessions beyond the charge it owes.

## 6. The handheld: the `courier` app

### 6.1 Two modes, and no keys by default

| Mode | Holds | Does | If seized |
|---|---|---|---|
| **Courier** (default) | Bundles only: no keys | Syncs, carries, evicts, releases tags it was given | Ciphertext and public bundles. Nothing to coerce out of the person |
| **Reader** | A key, encrypted on the card under a PIN | Courier, plus step 3 of the sync: opens what is yours, shows public and circle bundles you may read | The key is behind the PIN; "Forget keys" (hold Back for three seconds) wipes it and leaves a courier |

A person can carry without ever being able to read, and can read on another device: the phone or laptop app is the
full reader; the handheld is a carrier that may read short notes.

### 6.2 Which hardware

**Flipper Zero as the first target**, because people already own it and it has the bearers: NFC (13.56 MHz, reads
and writes NTAG tags), a microSD card for storage, Bluetooth LE to a phone, USB, a 128 × 64 screen and a battery.
*To confirm at row 83, from the hardware itself:* its STM32WB55 USB port is a device, not a host, so **a Flipper
can't read a USB stick by itself.** That turns out to be useful:

- **At a tower, the Flipper is the stick.** It presents its card as USB mass storage (the firmware's Mass Storage
  app, *to confirm*) and the tower syncs with it like any drop. The courier walks up, plugs in, walks away.
- **At a loose USB drop, a host module.** A GPIO board with a WCH CH376 (a USB host chip that reads FAT itself and
  talks SPI) reads the stick's files as bytes. The stick never touches a computer's USB stack, and a chip that only
  speaks mass storage can't be fooled by a stick that claims to be a keyboard. This is the **airlock** (§6.3).
- **NFC drops** directly.
- **Scuttlebutt and Wi-Fi islands** through a phone over Bluetooth: the phone is the bearer, the Flipper the store.

**The reference handheld**, for when Flippers run out: an ESP32-S3 (USB host built in), an NFC front end, an SX1262
LoRa radio, a memory-in-pixel or e-ink screen, a microSD slot, one 18650 cell. Same app logic, same screens.

**Where the code comes from (rule 5):** one carry crate, `sneakernet-carry` (the sync of §3, the ranking of §3.3, the
drop rules of §3.1), `no_std` so the same code runs in `sn courier`, the tower and the Flipper app (through the
`flipperzero` Rust crates, *to confirm they still build against current firmware at row 83*). It reads only the
visible parts of a bundle: the primary block, hop count, postage and tag. It is fuzzed like `decode`. Opening an
envelope on a Flipper is reader mode only, and comes after (row 84): X25519 on a 64 MHz Cortex-M4 is estimated at
tens of milliseconds a try, nine tries a bundle (the padded session-key packets, SPEC §4.3), so a drop of 300
bundles takes under a minute in the background. *Measure at row 84.*

### 6.3 The airlock, stated once

Never put a drop's stick into the computer you care about. The handheld (or a tower) reads it as files, caps every
size, and hands on only bundles. That is WebCraft §28.5's rule, made into a device.

### 6.4 The screens

Every screen is 128 × 64, one-handed, five buttons. The page shows each one drawn. In order:

1. **Home:** carrying 142 · 38 MB of 64 GB · 3 for you · mode.
2. **Found a drop:** "USB drop · 311 bundles · asks postage 20". OK syncs, Back leaves without touching.
3. **The sync, before:** Yours 2 · Public 14 · Circle 3 · Sealed 292 (for others) · Take ↓41 · Leave ↑87.
4. **Working:** one bar, with "leave the stick in" in words.
5. **The sync, after:** took 41, left 87, dropped 12 expired, 3 tags; "drop full: 9 left behind" when it was.
6. **Read:** your bundles and the public and circle ones you may read, newest first; notes show; files show their
   name and size and wait for a real screen.
7. **Carry:** how much room to give others (All · Fair share (default) · Only mine). "Only mine" says what it
   costs, in one sentence, from §8.
8. **Warnings** in plain words: a revocation seen, a malformed file left alone, a drop that asks more postage than
   this device can check.

### 6.5 Profiles, not settings

Three, named by what the person fears, chosen once: **Everyday** (tags on, fair share, reader mode allowed),
**Watched** (no delivery tags, longer random delay before anything is left, courier mode default), **Seized-risk**
(courier mode only on the handheld, post-quantum keys on the reading device, SNEAKERNET §6). Proton's ease and
Signal's privacy (11-06): no choice to make until there is a reason.

### 6.6 The state machine is the spec

`sneakernet-drops/handheld.js` is the courier app's screens as a state machine: five keys plus "hold Back", every
screen 20 characters by 5 lines. The page's working handheld runs it; `test-handheld.mjs` explores every reachable
state (4,206 of them) and checks it, so row 83 ports a design that has been tested, not a picture. §8.4 has the
results.

## 7. The game theory

### 7.1 The problem the simulation found

Carrying is a public good. Blind bundles mean nobody can tell whose mail they carry, so nobody can be paid in
better delivery. §8's run with half the couriers free-riding: **free riders got 54% of their mail, carriers 51%.**
Free riding costs everyone (delivery falls from 64% to 52%) but costs the free rider nothing extra. Without
something more, not carrying is the dominant strategy, and the network decays.

| | Others carry | Others free-ride |
|---|---|---|
| **I carry** (cost `k`: room, battery, time) | network works; I pay `k` | network weak; I pay `k` |
| **I free-ride** | network works; I pay nothing | network weak; I pay nothing |

Free-riding wins every column. The fix must change the payoff, not appeal to virtue.

### 7.2 Paying in joules

Towers pay couriers in the one thing a tower has that a courier wants and can't fake: **power.** A session that
leaves `n` bundles the tower didn't have, each stamped, earns charging minutes for `n`. Why it can't be farmed:

- **Copying from the tower back to itself earns nothing:** it has those.
- **Minting bundles to earn charge costs more energy than it pays,** if the tower's price per stamp is set below the
  energy a stamp costs to make. You can't mint joules. The tower's keeper sets the price; the guide says how.
- **Shuttling bundles between two towers is exactly the job.** The only way to farm is to do the work.
- **A tower can't tell who is a free rider** and doesn't need to: it pays for novelty, not for identity, and keeps
  no record past the charge.
- **A session's intake is capped** (a share of the tower's free room, in the keeper's hands), and over the cap a tower
  takes the best-stamped bundles first. A flooder who can afford postage (§8.2) then fills one session's share, not
  the disk.

Then carrying pays `c` per useful bundle, the matrix's top row gains `c`, and carrying is dominant whenever `c > k`.

### 7.3 The rest of the board

| Strategy | What stops it | Shown in §8 |
|---|---|---|
| Free ride | Towers pay carriers (§7.2); radio-linked towers make up much of the loss (54% → 69% with half free-riding) | yes |
| Flood | Postage; full drops keep the best-paid bundles | yes: 39% → 61% |
| Flood, and pay the postage | A tower's per-session intake cap (§7.2); postage still sets the order of eviction | yes: 57%, §8.2 |
| Black hole | Rarest first; drops keep copies; nobody is the only path | partly (random carry is the closest test) |
| Wipe a drop | The same copies elsewhere; rarest first spreads them before a wipe | yes: −4 points, §8.2 |
| Watch a drop | Blind bundles, padding, coarse dates (SNEAKERNET §3.2); delayed tag release (§4.2); the Watched profile | yes: §8.2 |
| Seize a handheld | Courier mode holds no keys; ciphertext; post-quantum opt-in; hold Back 3 s forgets keys | §8.4 |
| Hostile stick | Read-only, bounded reading of a folder that may lie (SNEAKERNET §4.1); the tower's class-08 rule | yes: §8.3 |
| Sybil (many fake couriers) | Nothing to gain: no reputation to inflate, payment only for novel stamped bundles | n/a |
| Tower lies about its room or evicts unfairly | It is one place among many; couriers see what it took and left | not modelled |

### 7.4 What a watcher still learns

Honestly: when bundles appear on a drop and roughly how big they are; when tags appear, if they're on; who stands at
the drop (a camera). Not who wrote, not to whom, not what. Against a watcher with cameras at every drop, only the
person's own care helps; SNEAKERNET §1 already puts that out of scope, and the guide says it plainly.

## 8. Testing it: the simulation

`sneakernet-drops/sim.js` is a seeded store-carry-forward simulation; `run-sim.mjs` runs each scenario over five
seeds and writes `results.json`; the page runs the same file live, with every knob. It counts bundles, not bytes,
and it tests the rules of §3 and §4, not the code that will implement them (row 81 does that).

**The world:** a 100 × 100 map with 24 drops (30 bundles each) and 4 towers (200 each); 30 couriers, each with a
handheld of 20 slots, walking between their four nearest places and, one stop in ten, anywhere; 2 new messages a
tick between random people; a bundle lives 300 ticks; 2,000 ticks a run. Delivery is counted for messages more than
150 ticks old, so recent ones don't drag the figure down. A crossing of the whole map takes 50 ticks.

### 8.1 The rules, with no one attacking

**Results (2026-12-18, five seeds each):**

| Scenario | Delivered (range) | Median ticks | Junk in storage | Evictions | Free riders get / carriers get |
|---|---|---|---|---|---|
| Baseline: rarest-first carry, postage, delivery tags | 64.8% (61–69) | 57 | 0% | 25,785 | — |
| Random carry instead of rarest-first | 61.2% (55–67) | 69 | 0% | 23,809 | — |
| No delivery tags | 61.8% (58–66) | 55 | 0% | 33,288 | — |
| Half the couriers free-ride | 53.6% (51–57) | 64 | 0% | 15,502 | 55% / 52% |
| 10% flooders, no postage | 38.8% (37–41) | 47 | 53.5% | 41,705 | — |
| 10% flooders, postage | 61.1% (56–68) | 54 | 9.5% | 27,207 | — |
| Small handhelds (10 slots) | 57.2% (55–59) | 54 | 0% | 18,283 | — |
| Towers linked by radio (5 bundles a tick) | 79.1% (70–91) | 53 | 0% | 24,956 | — |
| Half free-ride, towers linked | 69.0% (58–80) | 62 | 0% | 14,705 | 69% / 69% |

**What it says, in order of size:**

1. **Link the towers.** A radio between four towers lifts delivery by 14 points, more than any rule about carrying.
   Row 76 (Reticulum) moves up in value; a tower without a radio is still useful.
2. **Make floods pay.** Without postage, a tenth of couriers flooding fills half of all storage with junk and cuts
   delivery by 26 points. With it, delivery is within 4 points of no flood at all.
3. **Free riders cost everyone and themselves nothing.** §7.1's matrix, measured. §7.2 is the answer.
4. **Room on handhelds matters:** halving it to 10 slots costs 8 points.
5. **Rarest first beats random** by 4 points and 12 ticks, for free.
6. **Delivery tags** mostly save room (23% fewer evictions) and add 3 points of delivery.

### 8.2 Adversaries

The simulation has three attackers beside the free rider and the flooder: a **wiper** erases a drop it visits (half
the time; towers are kiosks and can't be erased), a **rich flooder** can afford postage on half its junk (ten times
the default), and a **watcher** sits at a quarter of the drops and records every bundle and tag that appears. For a
watcher two numbers count, both as a share of delivered bundles: **linked**, where the watcher saw both where a
bundle first appeared and where its tag appeared (so it can pair a sending place with a receiving place), and
**pinned**, where the tag appeared at the very drop the recipient took the bundle from (so the camera there saw the
recipient).

| Attack | Delivered (range) | Junk | Linked | Pinned |
|---|---|---|---|---|
| None (baseline) | 64.8% (61–69) | 0% | — | — |
| 10% wipers, rarest-first carry | 61.3% (56–67) | 0% | — | — |
| 10% wipers, random carry | 57.2% (54–62) | 0% | — | — |
| 10% flooders who can afford postage | 56.9% (52–64) | 19.2% | — | — |
| Watchers at 25% of drops, tag released where opened | 64.8% (61–69) | 0% | 8.3% | 21.0% |
| Watchers at 25%, tag released 3 stops later | 62.9% (59–67) | 0% | 6.5% | 3.9% |
| Watchers at 25%, no tags (the Watched profile) | 61.8% (58–66) | 0% | 0% | 0% |
| A bad day: 20% free ride, 5% flood, 5% wipe, 25% watched, tags delayed | 55.0% (51–61) | 6.2% | 6.4% | 4.1% |
| The same bad day, towers linked | 69.5% (60–81) | 6.9% | 5.9% | 3.2% |

**What it says:**

1. **Wiping is cheap to survive.** A tenth of couriers erasing drops costs 4 points. Copies are the defence, as §3.4
   said; rarest first keeps its 4-point lead over random under wiping.
2. **A rich flooder gets through postage.** Paying for half its junk puts a fifth of storage in junk and costs 8
   points. Postage alone isn't enough against someone with money for hardware, which is why §7.2's per-session
   intake cap at towers is part of the design and not an option; row 82 tests it.
3. **Releasing the tag where the bundle was opened is a mistake**, and the simulation found it: a fifth of delivered
   bundles were pinned to the recipient's own pickup. A delay of three stops cuts that to 4% for 2 points of
   delivery, so it is the default (§4.2). Turning tags off removes both risks for 3 points; that is the Watched
   profile.
4. **A bad day of everything at once** costs 10 points, and linked towers more than win them back.

### 8.3 A hostile stick, against the real `sn`

The sync's first step is reading a folder a stranger may have prepared. `scripts/hostile-drop.sh` in the
sneakernet repository (`just hostile`, run in CI after the trial) puts one good bundle on a stick beside 24 hostile
ones and checks that `sn` never hangs, crashes, writes outside the stick, prints control characters to the terminal,
or loses the good bundle. The cases include links out of the stick (to a file, a folder, `/dev/zero`, the good bundle
itself, the stick itself), a FIFO that never ends, a file one byte over the cap, an 8 GiB sparse file, a folder named
like a bundle, random bytes under a bundle's name, names carrying terminal escape codes, and a flood of 10,000 empty
files.

**It found one real bug.** The flood of empty files hid the good bundle: `take` read the first 10,000 files it was
given and stopped, so whoever filled the folder chose what got read. Fixed in sneakernet `d4f438c`: a cheap check
(a bundle's name, a plain file, a size within the cap) runs before a file counts toward the limit; when more files
than the limit still pass it, the ones read are chosen at random and the rest are reported; and the list of
skipped files names twenty of each kind and counts the rest. SPEC §3.3 says so. All 25 cases pass.

### 8.4 Ease of use: every screen, every path

`test-handheld.mjs` takes the state machine of §6.6, explores every state reachable with the five keys and the hold,
and checks it. Each common task has a budget of presses, set by how often the task comes up: at every stop at most
five, a setting chosen once seven, the duress gesture one.

| Task | Fewest presses | Budget |
|---|---|---|
| Pick up your mail at a drop and read the note from Sam | 5 | 5 |
| A drop feels wrong: leave without touching it | 1 | 1 |
| Find the file Ana sent | 3 | 5 |
| Carry only your own bundles | 5 | 7 |
| Switch to the Watched profile | 5 | 7 |
| Switch to Seized-risk (forgets keys, with a confirmation) | 7 | 7 |
| Forget keys now, from any screen | 1 (hold Back 3 s) | 1 |

And on every state: no line over 20 characters or 5 lines; Back reaches home in four presses or fewer; keys are
forgotten only through a confirmation or the hold; no mail is shown without keys; only OK starts a sync; a
confirmation defaults to Cancel; a revoked-key warning can't be skipped. All 15 checks pass.

**It found one real bug:** pressing Left on the after-sync screen went home past a pending revoked-key warning,
so a courier could miss that a key they carry for had been revoked. Left and Back now lead to the warning first.

**What none of this models, yet:** bundle sizes (all one slot), a tower that lies about its room, tower payment
changing who carries, and people. The press counts are a floor for a person who knows the app; row 83 still needs
a person holding the device.

## 9. Bearers at the edge (D-50)

| Edge | What crosses | Note |
|---|---|---|
| **NFC tag** (NTAG216, 888 bytes) | Contact cards, delivery tags, revocations, "a drop is 300 m north" pointers | One bundle per tag; NDEF record of a new external type |
| **Scuttlebutt** | Public-tier bundles only, as blobs referenced from a message on the courier's own feed | SNEAKERNET §2 keeps SSB out as a format; as an edge for public bundles it matches what SSB is (public signed feeds) and reaches its users. Never private or circle bundles: an append-only public log is the wrong place for them |
| **QR posters** | The QR bearer (SN-2a) printed large | A paper drop needs no power |
| **Wi-Fi island page** | Phones upload and take bundles at a tower | The same `take` checks |
| **n3xu5's online drop** (built 12-18) | Members leave bundle files at `/sneakernet/drop` and take everything as a `.tar` that `sn take` reads | The tower's page without the tower: `sn`'s own decoder on every file, no record of who left or took what, 512 MB in all, expired bundles go. Postage will decide who stays when row 80 builds it |
| **LoRa between towers** | Small bundles and tags (row 76) | Licence-free bands only (SNEAKERNET §4.3) |

## 10. The work

| Row | What | Who | Reviewer | After |
|---|---|---|---|---|
| 80 | **SN-10, the drop blocks and tiers** (§3.5, §4): postage and delivery-tag extension blocks in the bundle profile and SPEC §2; the public tier (signed, not encrypted, as an OpenPGP signed message) and the circle tier (encrypted to a circle's key, or to a passphrase key handed over by QR or NFC: OpenPGP's own symmetric-key packets), both in the one envelope | C | C (separate agent) | Row 71 |
| 81 | **SN-11, `sneakernet-carry`** (`no_std`): the sync of §3, rarity, the shared-drop rules and `DROP.txt`; `sn courier sync` and `sn drop init`; fuzzed; this doc's simulation rerun against the real ranking | S | C | Row 80 |
| 82 | **SN-12, tower mode** in n3xu5d's node (row 74): USBGuard class-08-only rule, read-only sandboxed mount, write-back, NFC, the local Wi-Fi page, the screen, payment in charge (§7.2); proved in a container with a loop-mounted image as the stick | C | C | Rows 74, 81; nothing on `n3xu5-box` |
| 83 | **SN-13, the Flipper `courier` app**, courier mode: mass-storage at towers, NFC drops, the CH376 host module for USB drops, the screens of §6.4; proved first against the official Flipper firmware's build tools and a recorded USB exchange, hardware when Nova has one | S | C | Row 81 |
| 84 | **SN-14, reader mode on the handheld**: keys under a PIN, trial decryption measured, "Forget keys" | C | C (separate agent) | Rows 80, 83 |
| 85 | **SN-15, the Scuttlebutt and NFC edges** (§9) | S | C | Row 81 |

Upstream: none needed yet. If the `flipperzero` crates lag the firmware, a pull request there (memory: fix upstream
limits).

## 11. Wants, for Nova (not engineering)

These are hers to answer; nothing waits on them except the hardware rows.

1. Is there a Flipper Zero to test on, and do you want the reference handheld (§6.2) built as hardware, or only drawn?
2. Should the scenario become a game (memory: games as harness)? The simulation is already most of one: couriers,
   drops, floods and towers are its pieces.
