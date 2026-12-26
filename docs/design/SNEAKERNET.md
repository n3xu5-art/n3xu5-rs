# Sneakernet: n3xu5 over sticks, paper, radios and anything else that carries bytes (design, 2026-12-16)

**Status (2026-12-23):** designed by C on 2026-12-16. Built so far (`tasks/QUEUE.md` rows 71 to 74):
SN-1 (bundle, envelope, `sn`, container trial) and SN-2a, SN-2c (QR and paper, the dead drop) in the
`n3xu5-art/sneakernet` repository; SN-3's sealing parts posted upstream as storytold/craft-libs
#9882 and #10933, the WebCraft move parked. On n3xu5: the public guide (`/sneakernet`) and the online
drop (`/sneakernet/drop`), live since the 2026-12-23 deploy (#84, `887fe0c`). Mailboxes and the inbox
(SN-4b, #91) are held for the 2026-12-30 window. (Was: not built.) Recorded as **D-58** in `tasks/00-RESTACK.md`;
the work is queue rows 71 to 79 and the briefs in §9. Nova answered §10's questions the same day. Drops, towers, couriers and the handheld are the companion `SNEAKERNET-DROPS.md` (D-60, rows 80 to 85). Everything under §5 and §6 is cryptography:
written or read line by line by the strongest model (`~/DevOps/WORKFLOW.md` §3).

**Nova's want (12-16):** *"Eventually the goal is that n3xu5 as an environment works on everything
from sneakernet to neonets (like LoRa) to conventional internet and overlay protocols."* Sneakernet
is the first step: a suite for carrying messages and files by hand, by courier, through dead drops
and across air gaps. It grows out of WebCraft's offline sidecar (WebCraft `docs/design.md` §28) and
its parcels (`crates/parcel`, `crates/seal`, `crates/offline`, WC-37a, #130).

**The answer in one paragraph.** What travels is a **bundle**: a Bundle Protocol version 7 bundle
(RFC 9171), the IETF's format for store-carry-forward over links that come and go. Its payload is
one **envelope**: an OpenPGP message (RFC 9580), signed inside and encrypted to recipients whose
key IDs are hidden, padded to a few fixed sizes. Bundles are carried by **bearers**, which the DTN
world calls convergence layers: a folder on any stick or card first, then QR codes and paper, then
Reticulum and Meshtastic radios, then TCP over the internet, Tor, Yggdrasil and I2P. Inside there is
one way (one bundle format, one envelope, one key kind); at the edges there are as many bearers and
gateways as there are standards worth reaching (AGENTS.md rule 5, D-50). The code lives in a new
public repository, `sneakernet`, because WebCraft and n3xu5d both need it and neither should carry
the other (§7). Not post-quantum yet, and flagged as such, with an opt-in post-quantum mode from
the start because a carried stick is exactly what an adversary keeps for later (§6).

## 1. What it is for, and for whom

Sneakernet is for moving something from one person or machine to another when there is no network
between them, or none that should be trusted with it. Ease is Proton's bar and privacy Signal's
(UX bar, 11-06): a person sends "a note and two photos to Sam" and the encryption, padding and
hiding happen without a choice to make. Stronger settings are opt-in.

| Who | What they do | What they fear | What Sneakernet must give them |
|---|---|---|---|
| **An operator with an offline machine** (WebCraft's journalist, a member keeping keys on Tails) | Makes keys, opens sealed tips, signs a canary, on a machine that never touches a network | The stick: moving one between machines is how offline machines are attacked (§28.5); a server that writes the parcel | Small errands with no stick at all (QR, §4.2); everything that comes in judged as hostile; nothing secret leaves |
| **Two people who met once** | Exchange letters and files by stick, card or post | The carrier reading them, learning who writes to whom, or swapping them | Encrypted, hidden recipients, signed inside, padded; a swap or a replay refused |
| **A courier** carrying many people's bundles | Moves a stick of bundles between a town and a node | Being made to read or vouch for what they carry | They learn as little as possible: sizes in steps, a coarse date, an opaque mailbox (§3.3) |
| **A dead drop** (a shared card, a public folder, a pinned file) | Leaves bundles where anyone can pick them up | Anyone who collects the drop learning anything | A blind mode: no addressee at all; each person tries each bundle and keeps only what opens (§3.3) |
| **An intermittent link** (a village node online an hour a day, a radio mesh, a phone that syncs at the library) | Queues until a link appears | Losing messages, or old ones arriving after they matter | Store and forward with lifetimes; bundles that expire are dropped by everyone who holds them |
| **A member of n3xu5** away from it (travelling, cut off, or on a node at a parents' house) | Keeps using mail, files and their calendar through whichever link there is | Their account being usable by whoever holds a stick | n3xu5d as a node that accepts bundles for a member's mailbox and sends theirs out (§5.4); no sign-in token ever travels |

**Threat models it serves, in short:** a carrier who is curious or coerced; a stick that is lost,
seized or copied (read now, or kept until the cryptography breaks: §6); a drop watched by someone
who collects everything; a server that is not trusted to write what the offline side acts on; an
intermittent link that delivers late, twice or out of order.

**Out of scope, on purpose:** anonymity against someone who watches the person carrying the stick
(Sneakernet can't hide that Alice handed Bob a card); a tampered offline machine (§28.5 still
holds); real-time conversation (that is Matrix and mail, when a network is there); deniability
(OpenPGP signatures prove who signed: §5.2 says so, and §9's later rows keep it on the list).

## 2. What exists, and what we take from each

Reuse rather than invent. Checked 2026-12-16 from the specifications and the crates' own metadata;
what wasn't checked is marked.

| Standard or project | What it is | What we take | What we don't, and why |
|---|---|---|---|
| **Bundle Protocol v7** (RFC 9171), BPSec (RFC 9172, 9173), TCPCLv4 (RFC 9174) | The IETF's store-carry-forward format for delay- and disruption-tolerant networks: CBOR bundles with endpoint IDs, lifetimes, hop limits; carried by "convergence layers" | **The bundle itself** (§3), the word and idea of convergence layers (our bearers), TCPCLv4 for the internet and overlays (§4.5). Rust: `bp7` 0.12.2 (dtn7, MIT OR Apache-2.0) and dtn7's own `d7sneakers`, a file-based sneakernet on it: the closest prior art | BPSec's security contexts are symmetric only (HMAC, AES-GCM with a shared key) and leave the primary block readable; our end-to-end protection is the envelope inside (§5). `bp7` parses with `serde_cbor`, which is unmaintained: §3.4 |
| **Reticulum** and **LXMF** | A cryptographic network stack that runs over LoRa (RNode), serial, packet radio, IP; LXMF is its message format, with propagation nodes for store-and-forward and "paper" messages as QR codes | A **bearer** (§4.4): a bundle travels as a Reticulum resource or LXMF attachment. LXMF's paper messages show QR delivery works for people | Its own identities and addressing (X25519 and Ed25519, 16-byte destination hashes) stay inside the bearer. The reference stack is Python under the Reticulum License (MIT with added use restrictions, *to confirm at row 76*); the Rust ports found (`reticulum` 0.1.0, `reticulum-rs-core` 0.17 from LXMF-rs, EPL-2.0 OR GPL-2.0-or-later) don't fit an MIT/Apache workspace as a linked library. So the bearer talks to a local `rnsd` as a separate process |
| **Meshtastic** | Cheap LoRa mesh firmware with flood routing, channels and, since 2.5, public-key direct messages | A **bearer for tiny bundles only** (§4.4): a payload is about 230 bytes, so it carries contact cards, acknowledgements and short notes | Large transfers: a few kilobytes would take many minutes of a shared, duty-cycled band |
| **Briar** (Bramble protocols) | Android messenger over Tor, Bluetooth, Wi-Fi and removable drives; contacts are added in person by QR | **Contacts made in person by scanning each other** (§5.3); its removable-drive sync is the proof that people will carry messages on a card | Its own transport and sync protocols: Java/Android only, and a second format. A gateway later if asked (row 79) |
| **NNCP** | Store-and-forward between nodes, with `nncp-xfer` for sneakernet directories, onion-like "via" routes and multicast areas | The shape of a spool folder (§4.1) and that nothing needs a clock; "via" as a later idea | Its packet format: Go, GPLv3, its own cryptography. A gateway later (row 79) |
| **Secure Scuttlebutt** | Signed append-only feeds, gossiped between peers, often by sneakernet | The lesson | Append-only per-author logs mean nothing can be taken back and every carrier learns who wrote what: the opposite of §1's bar |
| **age** (and `rage`) | Simple file encryption to X25519 or SSH recipients; version 1.3 adds hybrid ML-KEM-768 + X25519 recipients | **An edge**: files encrypted with age can be sent and opened (row 79); its post-quantum recipients are the reason (D-50: it supports another standard) | The envelope: n3xu5 mail, WebCraft's sealing and the sidecar are OpenPGP already, and Tails ships GnuPG. `age` 0.13 (MIT OR Apache-2.0) depends on `ml-kem` and `hpke`: post-quantum is there |
| **OpenPGP** (RFC 9580; draft-ietf-openpgp-pqc) | The format n3xu5 mail, WebCraft's sealing and the sidecar already use, through rPGP 0.21 | **The envelope** (§5): sign, encrypt, armour, keys, revocations. rPGP 0.21 has a `pqc` feature (ML-KEM, ML-DSA, SLH-DSA) for the draft's post-quantum keys | — |
| **Uniform Resources** (Blockchain Commons BCR-2020-005, Bytewords BCR-2020-012) | How air-gapped wallets move data by animated QR: fountain-coded parts, and words a person can type | **The QR and paper bearer** (§4.2): one encoding for a screen, a printed page and a person typing | A wallet's CBOR types; only the transport part. Crate choice at row 72 |
| **iroh** | QUIC with hole punching and relays; already n3xu5's north-star plan for node-to-node replication (`00-RESTACK.md` §8) | A bearer between nodes once that plan starts | — |

## 3. The bundle

### 3.1 One format

A Sneakernet bundle is a BPv7 bundle with:

- **A primary block** as RFC 9171 has it, with CRC-32C, and with these choices for privacy:
  - **Source:** the null endpoint (`dtn:none`). Who sent it is inside the envelope, never outside.
    RFC 9171 then requires the bundle not to be fragmented and to ask for no status reports, which
    we want anyway: bearers that can't carry a bundle whole chunk it themselves (§4).
  - **Destination:** a **mailbox** (§3.3), never a person's name or key.
  - **Report-to:** `dtn:none`.
  - **Creation time:** the day it was made, rounded down to midnight UTC, with a random sequence
    number. A person may choose "no date": then the time is 0 (which RFC 9171 allows for a node
    with no accurate clock) and a Bundle Age block carries the age. Offline machines' clocks are
    often wrong; the precise time is inside the envelope.
  - **Lifetime:** 30 days by default, up to a year; carriers and drops discard what has expired.
- **A Hop Count block** (limit 16), so a bundle can't circle a mesh forever.
- **One payload block:** the envelope (§5), and nothing else.

Nothing else may appear. A bundle with any other block, a fragment, a source, or a payload larger
than its bearer's cap is refused whole. Every size is capped before it is read: 64 KiB on radios,
16 MiB on folders and the internet (§28.4's 16 MiB limit for one message), larger only by an
explicit "large file" bundle split into numbered parts inside the envelope, never by BP
fragmentation.

### 3.2 What a carrier can see

| Visible | Hidden |
|---|---|
| That there is a bundle; its padded size step; the day it was made (or nothing); its lifetime; its mailbox, or that it is blind | Who sent it; who it is for; what it is; how many recipients; the exact time; whether it answers another |

### 3.3 Mailboxes and blind bundles

- **A mailbox** is a random 128-bit token, written `dtn://sn/<26 base32 letters>`. A person makes a
  new one for each contact when they meet (§5.3), so two of their contacts' bundles can't be linked
  by a carrier, and a mailbox that is abused is thrown away. A node (§5.4) holds bundles for the
  mailboxes registered to it and nothing else.
- **A blind bundle** goes to `dtn://sn/~drop`, the one group endpoint every Sneakernet reader
  watches (the `~` marks a group in the `dtn` scheme). The recipient isn't named anywhere: each
  reader tries every blind bundle against their keys and keeps only what opens. For dead drops,
  revocations (§5.5) and first contact through an introduction. It costs the reader a trial
  decryption per bundle, so a drop folder is capped by count as well as size.

### 3.4 The CBOR question

`bp7` parses with `serde_cbor` 0.11, unmaintained since 2021 (RUSTSEC-2021-0127), and parsing
hostile bytes from a stranger's stick is exactly this suite's attack surface. Nothing in n3xu5-rs,
WebCraft or craft-libs (at `7c069a8`) uses CBOR yet. *The stopgap:* the bundle crate pins a fork of
`bp7` moved to `ciborium` (maintained, MIT OR Apache-2.0), and fuzzes its decoder. *The fix:* the
same change offered upstream to dtn7's `bp7-rs` as a pull request, once Nova approves posting it;
then the pin moves to the release that has it. `ciborium` becomes the one CBOR crate across the
lineup (rule 5).

## 4. Bearers: one interface, many links

Every bearer does two things: **put** bundles somewhere and **take** the bundles found there. It
declares the largest bundle it carries whole, whether it carries metadata of its own (a radio's
address, an IP address), and whether it needs a network. The suite chooses a bearer for what a
person asked ("on this stick", "as a QR on screen", "to the node"), never silently.

| Bearer | Carries | Order |
|---|---|---|
| **Folder** (USB, SD, any mounted disk; also a synced folder or an email attachment) | Up to 16 MiB a bundle | First (row 71) |
| **QR on a screen, and paper** | Up to 64 KiB, fountain-coded across frames or pages | Second (row 72) |
| **Reticulum** (RNode LoRa, serial, packet radio, IP) | Up to 64 KiB as a resource | Row 76, virtual first (§8.1) |
| **Meshtastic** | Bundles that fit one packet (about 230 bytes) | Row 77, simulated first (§8.1) |
| **TCPCLv4** (RFC 9174) over the internet, Tor, Yggdrasil, I2P, later iroh | Up to 16 MiB | Row 75 |

### 4.1 Folder

A folder anyone can open, with nothing in it that needs reading to be safe:

```
sneakernet/
  README.txt            what this is and how to open it, in plain words, in the reader's languages
  bundles/
    3f9a….bundle        one file per bundle, named by its SHA-256; no other names, no dates
```

Taking reads only `bundles/*.bundle`: regular files, opened without following links and without
blocking (WebCraft's `read_file`, moved here: §7), each capped before it is read; anything else is
named and left alone. Putting writes a new file and never overwrites one. A bundle taken is not
deleted from the stick unless the person says so, since a drop is shared.

### 4.2 QR and paper

The case for it is §28.5: the stick is the attack. Small errands (a public key, a check's answer, a
canary to sign, a revocation, a contact card) fit in a few QR frames, which cross an air gap by
camera and carry nothing that can run. Uniform Resources fountain codes let a camera pick up the
frames in any order and miss some. The same parts print as pages of QR codes with the Bytewords
underneath, so a page can be typed in if a camera fails. The sidecar shows QR codes on its screen
and reads them with a camera when the machine has one; the online side reads them with a phone or
webcam.

### 4.3 Radios: the rules for both

LoRa bands are shared, slow and duty-cycled. A bearer on them sends only bundles that fit its cap,
in order of priority (revocations first), and never repeats a bundle a peer already has. Licence-
free ISM bands only (915 MHz in the Americas, 868 MHz in Europe): **encryption is not allowed on
amateur bands**, so a Sneakernet radio never runs on one, whatever the hardware could do.

### 4.4 Reticulum and Meshtastic

Reticulum carries a bundle as a resource to a destination, or to an LXMF propagation node for
store-and-forward; the bearer runs `rnsd` as a separate process and speaks to it locally (licences,
§2). Meshtastic carries only one-packet bundles through the device's client API. Both bearers'
own encryption is a second layer we neither count on nor turn off.

### 4.5 The internet and overlays

TCPCLv4 between nodes, which every BPv7 implementation speaks, so a Sneakernet node can trade
bundles with ION, µD3TN or dtn7 nodes. Over Tor (an onion service, like WebCraft's `serve --onion`),
Yggdrasil or I2P, it is the same bearer on a different socket. HTTPS upload to n3xu5d is not a
second protocol: it is how a member's own browser hands bundles to their node (§5.4), and it uses
the same `take` checks.

## 5. Keys, identity and n3xu5 accounts across a gap

### 5.1 One key kind

A Sneakernet identity is an **OpenPGP key**, the kind the sidecar already makes (§28.4): version 4,
Ed25519 primary for signing, Curve25519 subkey for encryption, secret parts protected with AES-256
and iterated, salted SHA-256, which GnuPG 2.4 reads. Keys made in GnuPG work too. A person may hold
several, one per circle they keep apart; the suite never links them. **Not post-quantum, and
flagged** in every place a key is shown (§6).

### 5.2 The envelope

1. The content and an inner header (an application type such as `note`, `files`,
   `webcraft.errand` or `n3xu5.mail`; a random 128-bit message ID; the exact time; the sender's
   reply mailbox; what it answers, if anything) are encoded as CBOR.
2. That is **signed** by the sender's key, then **encrypted** to every recipient and to the
   sender's own key (so a sent copy can be read back), with AES-256 in integrity-protected data
   version 1, which GnuPG reads; version 2 (AEAD) when the watch list says GnuPG reads it (§27.5).
3. **Recipients' key IDs are hidden** (the wildcard key ID, what `gpg --throw-keyids` writes). A
   reader tries their keys. If rPGP 0.21 can't write or read a wildcard key ID, SN-1b stops and
   reports, and an upstream change is the fix.
4. The whole is **padded** to the next of WebCraft seal's size steps (1 KiB doubling to 64 KiB; then
   by MiB to 16 MiB). *Built in SN-1b (12-16):* doubling to 1 MiB, then by MiB to 15 MiB, so a bundle of
   the largest fits a folder; and always nine session-key packets, the spare ones to throwaway keys, so the
   number of recipients doesn't show either (the review found it did). The exact time is the signature's,
   not a header field. The sneakernet repo's `SPEC.md` §4 is the envelope as built.
5. A signature proves to the recipient who sent it, and would prove it to anyone the recipient shows
   it to. Said in the interface, in words, the first time a person sends.

**Opening checks, in order:** caps; the bundle (§3.1); decrypts with one of the reader's keys; the
signature verifies against a known contact's key that is not revoked; the message ID is not in the
reader's seen-set (kept for the longest lifetime, a year); the header's application type is known.
A failure says which, in a sentence, and nothing of the content is shown.

### 5.3 Contacts

- **In person, by QR (the default):** each shows a contact card (their public key, a fresh mailbox
  for this contact, a name they choose for themselves) and scans the other's; both see the same
  short safety number. As Briar and Signal do.
- **By a contact's introduction:** a signed card forwarded inside an envelope, marked "introduced by
  Sam, not met".
- **From n3xu5,** once queue row 68 publishes members' keys at their own address (WKD), with their
  say-so: marked "from n3xu5.art, not met" until compared.

### 5.4 n3xu5 accounts across a gap

- **Nothing that signs a person in ever travels.** OpenID Connect, passkeys and session cookies need
  the network; no Sneakernet bundle carries a token, a recovery phrase (KEYS.md §2.3) or a password.
- **n3xu5d becomes a node** (row 74): a member registers mailboxes to their account; bundles for
  those mailboxes arriving over any bearer (TCPCL, a member's own upload, a stick at a physical node
  such as the parents' house node) wait in the member's Sneakernet inbox, which their own device
  opens, since n3xu5d never holds the secret key. The reverse: what is queued for a member who is
  away can be fetched as bundles by their own device and carried.
- **A request across the gap** (publish this page, send this mail) is a signed envelope of an
  application type n3xu5d knows, verified against a key the member registered with a signed-in
  session beforehand. n3xu5d believes its own record of what a member allowed, as WebCraft's
  `parcel take` does (§28.2), and never the bundle's claims. Which requests are allowed is decided
  at row 74 with the strongest model; nothing that changes sign-in, recovery or keys is among them.
- **Binding is optional:** a Sneakernet key can be certified by the member's n3xu5 key, or not, so
  a person's courier identity need not be tied to their account.

### 5.5 Revocation and lost sticks

A revocation certificate travels as a **blind bundle** (so anyone may pass it on) at the highest
priority on every bearer, and every reader who sees it stops encrypting to that key and says so.
Keys don't expire yet (rPGP's builder can't set an expiry; WC-37f, rPGP #976); until then the guide
says to rotate a courier key every year. A lost stick holds ciphertext only, but ciphertext can be
kept until the cryptography breaks: that is §6's reason for a post-quantum option now.

## 6. Post-quantum: what is flagged, and the dated watch list

Following queue row 69's practice (accept what isn't post-quantum, flag it in the system and in
suggestions, keep a dated list). **Dated 2026-12-16; read again at row 69's quarterly watch, first
2027-03.**

| Part | Primitive | Post-quantum? | Flag |
|---|---|---|---|
| Envelope encryption (default) | X25519 (OpenPGP v4 Curve25519) | **No** | "Not yet post-quantum": on every key, contact and send screen |
| Envelope signatures | Ed25519 | **No** (forgery needs a quantum computer at the time; no harvest risk) | Same flag |
| Envelope data | AES-256, SHA-256 | Yes (at these sizes) | — |
| Bundle CRC, Bytewords CRC | CRC-32C, CRC-32 | Not security | — |
| Reticulum links | X25519, Ed25519 | **No** | Bearer-only; the envelope is what counts |
| Meshtastic direct messages | X25519, AES-CCM | **No** | Same |
| Tor, Yggdrasil, I2P | Their own handshakes, not post-quantum as far as checked; I2P's hybrid ML-KEM work *to confirm at the watch* | **No** | Same |

**The opt-in post-quantum mode (row 78):** OpenPGP version 6 keys with ML-KEM-768 + X25519 for
encryption and ML-DSA-65 + Ed25519 for signatures, as draft-ietf-openpgp-pqc defines them, through
rPGP's `pqc` feature: the same envelope and the same crate, so still one way. Between Sneakernet
users only, since GnuPG doesn't read the draft's form, and labelled "post-quantum (draft standard;
may need re-sending when the standard is final)". It is offered first to anyone who says their
sticks may be seized. For age users, age's own hybrid recipients at the edge (row 79).

**Switch the default when** the draft is an RFC and GnuPG, rPGP and one other implementation open
the same key's messages (the same trigger as WebCraft §27.5). **Look for each quarter:** the
draft's status; GnuPG 2.5's Kyber form converging with the draft's; NIST IR 8547's 2030 deprecation
and 2035 disallowance of elliptic-curve keys moving earlier; BSI or ANSSI asking for hybrids
sooner; Reticulum, Meshtastic, Tor, Yggdrasil and I2P adding post-quantum handshakes.

## 7. Where it lives, and the shared code

**The design lives here** (`docs/design/`), beside the lineup's other designs, with its decision
in `00-RESTACK.md`. **The code lives in a new public repository, `sneakernet`** (MIT OR
Apache-2.0, Rust), with the normative format in its `SPEC.md` (this doc keeps the why). Why a repo
of its own, and not crates in n3xu5-rs or WebCraft:

1. **Two consumers, neither of which should carry the other.** WebCraft (public, its gate through
   `storytold/craft-common-actions`, its own releases) and n3xu5d (weekly Wednesday deploys) both
   need it. A git dependency on n3xu5-rs would fetch the whole server into WebCraft's build; the
   reverse would put an editor in n3xu5's.
2. **It is a format for others to implement.** Its spec, versions and issues deserve a home that is
   about the format.
3. **No network code, checked whole.** The offline tool must have none (§28.1). A workspace whose
   only networked crates are the bearers, each behind its own feature, makes WebCraft's
   dependency-tree check simple to keep.

It is public from its first commit, on GitHub under `n3xu5-art` and on Gitea (`git.n3xu5.art`):
Nova's go, 12-16 (§10).

**What moves there, so nothing is written twice:**

| Today | Moves to | Then |
|---|---|---|
| WebCraft `crates/seal` (encrypt to OpenPGP keys, judge a key file, padding) | `sneakernet-seal`, unchanged, as a stopgap | Offered to craft-libs beside `craft-openpgp`, as `seal.rs` itself says it was written to be, with Nova's go and storytold's process (claim first). When accepted, both sides depend on `craft-openpgp` and the stopgap goes. Then `n3xu5-pgp`'s own encryption for mail is moved onto the same code (it must keep building for wasm32), so the lineup has one way to encrypt |
| WebCraft `crates/offline`: `read_secret`, `open`, `make_key` | `sneakernet-seal` (secret-key side, behind a feature the server never turns on) | The sidecar keeps its steps and needs; the cryptography is the shared crate's |
| WebCraft `crates/parcel`: `read_file`, `write_new`, `real_folder` (hostile-folder reading) | `sneakernet-folder`, the folder bearer | — |
| WebCraft parcels (`parcel.json`, `in/`, `out/`, needs, the online record) | Stay in WebCraft, as the `webcraft.errand` application type | Carried as bundles (row 73): the parcel folder becomes the folder bearer plus WebCraft's README, and errands can go by QR with no stick. Version 1 parcels stay readable for one release |

The online record (§28.2: the online side believes its own record, not the parcel) stays WebCraft's
and becomes n3xu5d's pattern for requests across a gap (§5.4): it is application logic, not format.

## 8. The first thin slice

**"A sealed note on a stick, between two people who met once."** Two people make Sneakernet
identities on two machines with no network, exchange contact cards (by file in this slice: QR is
row 72), and one sends the other a note and a file on a stick. The other opens it, sees who sent it,
and a carrier who copies the stick learns only §3.2's left column. It runs on Tails in offline mode.
Nothing in it touches n3xu5d or WebCraft.

It proves the bundle, the envelope, the folder bearer, hidden recipients, the seen-set and the
caps, which every later row stands on. It is built in three parts (§9), the first two in parallel, and tested as §8.1 says.

### 8.1 Testing without hardware or a second person (Nova, 12-16)

Every bearer is proved virtually before anyone carries anything:

- **Two machines with no network:** two rootless Podman containers started with `--network none`,
  sharing one folder that stands for the stick (the folder bearer), each with its own identity. This
  is the SN-1c trial, in CI as well as on the laptop. Nova's own phone-and-laptop run comes after,
  when a phone client exists (QR first: row 72).
- **QR:** codes rendered to images, then read back from the images (with noise, rotation and dropped
  frames, so the fountain code is exercised); a webcam is a manual check, not a gate.
- **Reticulum (row 76):** two `rnsd` instances joined only by a local virtual interface, so no radio
  is needed; the bearer can't tell the difference. A test that imposes LoRa's rate and size limits
  on that link keeps it honest. *To confirm at row 76:* which of Reticulum's interfaces fits best.
- **Meshtastic (row 77):** Meshtastic's native Linux daemon (`meshtasticd`) with its simulated radio,
  two instances on one machine. *To confirm at row 77* that the simulator still ships and is usable
  headless; if not, the bearer is tested against a recorded serial exchange.
- **The internet and overlays (row 75):** TCPCL between containers; Tor, Yggdrasil and I2P each in a
  container of its own, on a private network.

## 9. Briefs and queue rows

### SN-1a — a bundle and a folder of them · S · C reviews · brief (C, 2026-12-16)

**Where it may change:** the new `sneakernet` repository only: crates `sneakernet-bundle` and
`sneakernet-folder`, its `justfile`, CI and `SPEC.md` §1–§3. No cryptography.

**Read first:** this doc §3, §4.1; RFC 9171 §4 (the bundle format); `bp7`
0.12.2's `bundle.rs` and `primary.rs`; WebCraft `crates/parcel/src/lib.rs` `read_file`, `write_new`,
`real_folder` and their tests.

1. Create the workspace on Gitea as `n0v4p4x/sneakernet`: MIT OR Apache-2.0, `rust-toolchain.toml`
   and lints copied from WebCraft's root, `deny.toml` that bans every networking crate (copy
   WebCraft's offline check), `just check` (fmt, clippy, test, deny).
2. Fork `bp7` 0.12.2 to Gitea as `n0v4p4x/bp7-rs`, move it from `serde_cbor` to `ciborium`, keep its
   tests passing, and pin the fork by revision.
3. `sneakernet-bundle`: `Bundle::new(mailbox, payload, lifetime, dated: bool)`, `Bundle::encode`,
   `Bundle::decode(bytes, cap)` enforcing every rule of §3.1 (refusals named in an enum), `Mailbox`
   (random, `dtn://sn/` + 26 base32), `Mailbox::BLIND`.
4. `sneakernet-folder`: `put(dir, &Bundle)`, `take(dir, cap) -> (Vec<Bundle>, Vec<Skipped>)`, the
   layout of §4.1, the README text in `SPEC.md`.
5. `SPEC.md` §1–§3: the bundle as built, with a hex example.

**Stop and report** if `bp7` can't be moved to `ciborium` without changing its public API, or if
RFC 9171 and §3.1 disagree.

**Tests:** round trip; each refusal of §3.1 by name; a property test that `decode` never panics on
any bytes; a `cargo fuzz` target for `decode` run for 10 minutes in CI on main; folder: links,
fifos, oversized and non-bundle files skipped and named.

**Don't:** add crates beyond `bp7` (fork), `ciborium`, and what WebCraft's parcel already uses;
write any cryptography; touch WebCraft.

**Done when:** `just check` is green on Gitea's CI and the fuzz target has run.

### SN-1b — the envelope · C writes · C (separate agent) reviews · brief (C, 2026-12-16)

**Where:** `sneakernet-seal` only. Strongest model, every line (WORKFLOW §3).

1. Move WebCraft `crates/seal` in unchanged, history kept (`git subtree split` or a patch series);
   and `crates/offline`'s `make_key`, `read_secret`, `open` behind a `secret` feature.
2. `Envelope::seal(content, header, from: &Secret, to: &[Recipient]) -> Vec<u8>`: §5.2 steps 1–4.
   `Envelope::open(bytes, keys, contacts, seen) -> Result<Opened, Refused>`: §5.2's checks in order.
3. The wildcard key ID on writing and trying every key on reading. **Stop and report** if rPGP 0.21
   can't do either: the fix is upstream, not a workaround.
4. The inner header as CBOR with `ciborium` (§3.4), capped.

**Tests:** a GnuPG 2.4 trial both ways (it opens what we seal with `--try-secret-key`; we open what
`gpg --throw-keyids --sign --encrypt` writes), as WC-35a's trial does; a tampered byte, a wrong key,
a replayed message ID, a revoked signer, an unknown signer each refused by name; padding steps
exact; nothing in any error holds content or a User ID.

**Done when:** `just check` green, the GnuPG trial run and recorded, and the review's findings mended.

### SN-1c — `sn`, the tool two people use · S writes · C reviews · brief (C, 2026-12-17)

**Where it may change:** the `sneakernet` repository: a new crate `crates/sn` (package `sneakernet-cli`, binary `sn`), `scripts/trial.sh`,
the `justfile` (a `trial` recipe), `.github/workflows/check.yml` (a `trial` job), `README.md`, and `SPEC.md` §5–§6 (new). The `bundle`,
`folder` and `seal` crates only for a small additive getter if one is truly missing: say so in the report.

**Read first:** `SPEC.md` (all), `crates/bundle/src/{bundle,mailbox}.rs`, `crates/folder/src/lib.rs`, `crates/seal/src/envelope.rs`
(the module doc, `seal`, `open`, `Key`, `Header`, `Refused`, `SendFault`), `crates/seal/src/secret.rs`, and the design:
`git -C ~/DevOps/Native/n3xu5-rs show github/main:docs/design/SNEAKERNET.md` §3.3, §5, §8.1.

**Dependencies:** `clap` 4 (derive) and `etcetera`, which n3xu5-rs and WebCraft already use; `rustix`, already in the tree, with its
`termios` feature, to turn echo off while a passphrase is typed. Nothing else. `unsafe` stays forbidden; no networking crate (the gate's
`no-network.sh` must still pass).

**The store:** a folder, `$SN_HOME` if set, else `etcetera`'s data folder plus `sneakernet`. Mode 0700, files 0600, written with a temporary
file and a rename. Plain files:
- `me.key`, the armoured secret key (`secret::make_key`), and `me.pub`, its public part. One identity in this slice.
- `mailboxes`: one line per mailbox I gave out, `<mailbox> <contact name>`.
- `contacts/<name>.sncard`: each contact's card as received. A contact name is 1 to 32 characters: lowercase letters, digits, `-`.
- `seen`: one envelope `id` per line, in hexadecimal.
- `received/<YYYY-MM-DD>-<contact>-<n>/`: what was taken.

**The contact card** (`.sncard`): one CBOR map, in this order: `v` (1), `name` (what they call themselves: 1 to 64 printable characters,
no control characters), `mailbox` (text, `dtn://sn/…`, never the blind one), `key` (bytes: their binary transferable public key). Nothing
after it; written one way only, as the envelope's inner part is (re-encode and compare). At most 64 KiB.

**The safety number:** SHA-256 over the two pairs (fingerprint bytes, then mailbox text as UTF-8), each pair length-prefixed, the two
pairs sorted bytewise, so both people compute the same. It is shown as 6 groups of 5 digits, each group 5 bytes of the hash as a big-endian
integer modulo 100000, zero-padded. Both cards go in, so a swapped key *or* a swapped mailbox changes the number.

**Commands** (each answers in plain sentences, never colour alone, no emoji; errors say what to do next; exit 0 on success, 1 on a refusal,
2 on a usage mistake):
1. `sn id new <name>`: makes the key; refuses if `me.key` exists. Asks for the passphrase twice (at least `MIN_PASSPHRASE` characters),
   with echo off. Prints the fingerprint grouped and says, every time a key is shown: "Not yet post-quantum."
2. `sn card <contact> [-o <file>]`: makes a fresh mailbox for that contact, records it in `mailboxes`, and writes my card (default
   `<my name>-for-<contact>.sncard` in the current folder). A second card for the same contact makes a new mailbox and says the old one
   still works until `sn contact add` is run.
3. `sn contact add <contact> <card>`: reads their card, finds the mailbox I gave `<contact>` (refuses if I have none: "Make your card for
   them first: sn card <contact>"), shows their self-chosen name, their fingerprint grouped, "Not yet post-quantum.", and the safety
   number, and asks "Is the same number on both screens? (yes or no)". Only "yes" saves it. `--yes` skips the question for scripts.
   Refuses a key that can't be sealed to (`Recipients::parse`, then a trial `seal` would say why) in the seal crate's own words.
4. `sn send --to <contact>… --on <folder> <file>…`: the files go in one body, a CBOR array of maps `{name, data}` (name: the file's
   base name only); app `files`; `reply` the mailbox I gave that contact. **One envelope per recipient** (`to` = that contact alone, so
   recipients don't learn of each other), each in a bundle to that contact's mailbox (30-day lifetime, dated by day), `folder::put`.
   Says how many bundles went on the stick and their sizes. The first time anyone sends, it says once, in words, that a signature proves
   to the recipient who sent it, and would to anyone they show it to (design §5.2 step 5); record that it was said in the store.
5. `sn take <folder> [--keep]`: `folder::take(dir, FOLDER_CAP)`; for each bundle addressed to one of my mailboxes, or blind: `envelope::open`
   with my key, all contacts, apps `["files"]`, the seen-set. On success: record the `id` in `seen` first, then write each file into a new
   `received/…` folder. A received name is cleaned: base name only, no `/`, `\`, `..`, leading `.`, or control characters, at most 255
   bytes, never overwriting (add ` (2)`). Then remove the bundle from the stick unless `--keep`. Bundles for other mailboxes are left
   alone and counted ("12 bundles for other people were left on the stick"). Each refusal is one sentence (the `Refused` text, and which
   file), never content. Skipped files from the folder crate are listed too. A bundle whose lifetime has run out is refused by name.
6. `sn contacts`: lists contacts, their fingerprints and "Not yet post-quantum.".

**Passphrase:** typed with echo off, from the terminal; `--passphrase-file <path>` (first line) for scripts and the trial. Never an
environment variable, never an argument. Held in `Zeroizing<String>`.

**The trial** (`scripts/trial.sh`, `just trial`, a CI job): two rootless Podman containers, `--network none`, from `debian:stable-slim`
(pulled before, with the network; run without it), each with its own `$SN_HOME` volume and the same host folder mounted as the stick, and
the `sn` binary built on the host (release) mounted read-only. Alice and Bob each `sn id new` and `sn card`; the cards cross by the shared
folder (standing in for meeting); each `sn contact add --yes`, and **the script checks both printed the same safety number**. Alice sends
two files; Bob takes them and the script compares bytes; Bob replies; Alice takes it. Then: a bundle copied back onto the stick is
refused as seen; Carol (a third container, no card exchanged) takes and gets nothing and the bundles stay. The script prints each step in a
sentence and exits non-zero on any mismatch. Podman is on GitHub's ubuntu runners; locally the script says plainly if Podman is missing.

**Tests** (in Rust, running the built binary with `std::process::Command`, `tempfile` for folders): card round trip and every refusal
(bad name, blind mailbox, trailing bytes, too big, non-canonical); the safety number is the same from both sides and changes if either
key or either mailbox changes; send/take between two stores in one process tree; cleaned file names (`../x`, `.hidden`, control
characters, a name twice); `--keep`; seen; a contact add without one's own card; no passphrase ever in output.

**Stop and report** if `seal::envelope` or the folder crate lacks something `sn` needs: don't work around it inside `sn`.

**Don't:** write cryptography (call `envelope::seal`/`open` and `secret::*` only; the safety number's SHA-256 is the one exception, as
specified above); touch WebCraft or n3xu5-rs; push.

**Done when:** `just check` and `just trial` are green locally, on a branch `sn-1c`, committed by topic; C reviews before it is pushed.

### SN-2a — QR and paper in `sn` · S writes · C reviews · brief (C, 2026-12-17)

Row 72 is split in two. **SN-2a** (this brief) is the QR and paper bearer as a crate and in `sn`. **SN-2b** is the WebCraft sidecar
showing QR on its screen and reading it with a camera. SN-2b comes after row 73 puts WebCraft on the shared core, so the sidecar calls this
crate instead of copying it.

**Where it may change:** the `sneakernet` repository: a new crate `crates/qr` (package `sneakernet-qr`), `crates/sn` (new commands only),
`SPEC.md` §7 (new), `README.md`, `deny.toml` and `.github/workflows/check.yml` if needed. Nothing in `bundle`, `folder` or `seal`.

**Read first:**
- `SPEC.md` §2, §3 and §5, and `crates/sn/src/commands.rs`.
- The design: `git -C ~/DevOps/Native/n3xu5-rs show github/main:docs/design/SNEAKERNET.md`, §4 (the bearer table), §4.2 and §8.1.
- Blockchain Commons BCR-2020-005 (Uniform Resources) and BCR-2020-012 (Bytewords).
- The `ur` 0.5 crate's docs and tests.

**Dependencies, chosen (C, 12-17):**
- **`ur` 0.5** (MIT): the UR encoder and decoder with fountain codes and Bytewords. Blockchain Commons' own `bc-ur` wraps it.
- **`qrcode` 0.15**, default features off, to make codes.
- **`rqrr` 0.11**, default features off, to read them. Feed it greyscale pixels with `PreparedImage::prepare_from_greyscale`.
- **`png`** to write and read images.
- Nothing else for run time. The PDF is written by hand (below).
- `ur` brings `minicbor` and `bitcoin_hashes`: a second CBOR crate and a second SHA-256 inside a dependency. Rule 5 makes that upstream's
  to fix and ours to ask for. Add a row to n3xu5-rs `docs/design/SLIM.md`'s text in your report (C will place it); don't edit n3xu5-rs.
- If `ur` 0.5 can't do something below (a custom UR type, the fountain parts past the pure ones, decoding parts in any order), **stop and
  report**.

**`sneakernet-qr`:**
1. **UR types:** `sn-bundle` for a bundle and `sn-card` for a contact card. Lowercase, per BCR-2020-005. The message is the file's bytes,
   as they are. A message is at most **64 KiB** (design §4); refuse anything larger.
2. **`Encoder::new(kind, bytes, fragment)`** gives the parts as `ur:` strings: first the pure ones, then fountain parts without end.
   - Default fragment: 200 bytes, which keeps a code readable on a phone screen.
   - `pure_parts()` gives just the first `seqLen` parts, which is what paper needs.
3. **`Decoder`:** feed it strings in any order. It refuses a part of another kind or of another message, once it has the first. It ends
   with the bytes, or says how far along it is.
   - Cap what it holds: refuse a `seqLen` over 64 KiB divided by the smallest fragment, and a part over 1 KiB.
   - Never panic on any string: a property test and a fuzz target `decode_part`.
4. **`qr::image(part) -> Png bytes`**: the part in upper case (UR's QR form, the alphanumeric mode), error correction level M, a 4-module
   quiet zone, and a set number of pixels per module. **`qr::read(png bytes) -> Vec<String>`**: every code in an image, as text.
5. **`paper::pdf(parts, title) -> Vec<u8>`:** a PDF 1.4 you write yourself.
   - Pages are **A4 and US Letter safe**: content within 190 × 250 mm, centred on a 210 × 279.4 mm page.
   - Each page has two parts. Each part is a QR code drawn as filled squares (vector, so it prints sharp), and under it the part as text:
     `ur:sn-bundle/3-7/` then the Bytewords in **standard style** (four-letter words, spaces) in 9-point Courier. Courier is a standard 14
     font, so nothing is embedded and the text can be copied out of the PDF.
   - A page header: the title, "page n of m", and "Scan the codes in any order. If a code won't scan, type the words under it into
     `sn qr read --typed`."
   - Set the document's `/Title` and `/Lang (en)`.
   - Write the cross-reference table with exact offsets. `qpdf --check` must pass, and the CI job installs qpdf and poppler-utils.
6. **`paper::text(parts) -> String`:** the same parts as plain text, one per paragraph, for a screen reader or for copying by hand.
7. **Typed words read back:** a part typed as standard Bytewords (four-letter words, spaces, any case, extra spaces) with its `ur:…/n-m/`
   prefix becomes the minimal form `ur` reads. A mistyped word is refused by name ("word 12, 'abcd', isn't a Bytewords word"). The CRC
   catches the rest.

**`sn` commands:**
- `sn qr write <file> <dir>`:
  - The file is a bundle (`.bundle`) or a card (`.sncard`); refuse any other.
  - Into `<dir>`, which must be empty or not exist: `frames/0001.png`…, the pure parts plus as many fountain parts again (so a camera
    that misses half still finishes), `pages.pdf` and `pages.txt`.
  - Say how many frames and pages there are.
- `sn qr show <file>`:
  - Plays the frames in the terminal (Unicode half blocks: `qrcode`'s dense renderer), about 4 a second, until Enter or Ctrl-C.
  - First it says "Point the other machine's camera at this, or photograph it."
  - It refuses with a sentence if the terminal is narrower than the code.
- `sn qr read [--typed] <path>… --into <folder>`:
  - Paths are images (PNG) or folders of them, read in name order; with `--typed`, text files of typed parts.
  - When whole: a bundle is checked with `Bundle::decode` and put into `<folder>` with `folder::put`, ready for `sn take`; a card is
    checked with `Card::decode` and written as `<card name>.sncard` in the current folder, never overwriting, ready for `sn contact add`.
  - If not whole: says how many parts it has and roughly how many more it needs, and exits 1.
  - Nothing is ever executed or opened: it only decodes.
- `sn card <contact> --qr <dir>`: makes the card as now, and writes it as `qr write` does as well.

**Tests** (design §8.1: codes rendered to images, then read back):
- Encode and decode round trips at 1 byte, 1 KiB, a 4 KiB bundle and 64 KiB. Over 64 KiB is refused.
- Parts in reversed and shuffled order.
- **A third of the frames dropped**: still finishes using fountain parts.
- Images:
  - Every frame rendered to PNG, then a damaged copy: rotated 90° and 180°, salt-and-pepper noise on 2% of pixels, scaled down to 2
    pixels a module. All read back with `qr::read`.
  - The PDF rasterised with `pdftoppm -r 150` and every page read back to the whole message.
  - Skip the PDF test with a message if poppler is missing locally; in CI it must run.
- `qpdf --check` on the PDF.
- The PDF's text holds each part's words (`pdftotext`).
- Typed words: right, wrong case, extra spaces, one wrong word refused by name.
- The decoder refuses mixed kinds and mixed messages.
- `sn` end to end:
  - `sn send` → bundle → `sn qr write` → PNG images → `sn qr read --into` a folder → `sn take`. The same through `--typed` from `pages.txt`.
  - A card by QR, then `contact add`.
- The property test and the fuzz target `decode_part`, added to `just fuzz` and the CI fuzz job.

**Accessibility:**
- The text of every page and frame is available as `pages.txt`.
- Messages are plain sentences.
- The terminal player can be stopped with Enter.
- Nothing is conveyed by colour.

**Don't:**
- Touch WebCraft, n3xu5-rs, or the bundle, folder and seal crates.
- Add a camera crate (SN-2b).
- Add crates beyond those named.
- Push.

**Done when:** `just check` is green, the PDF and image tests have run locally, the fuzz target has had 5 minutes locally, commits are by
topic on branch `sn-2a`, and the SLIM row text is in your report.

### SN-2c — sending to the drop (`sn send --drop`) · S writes · C reviews · brief (C, 2026-12-17; Nova's want 12-17)

The dead drop, from the sending side. `sn take` already opens bundles addressed to the blind endpoint `dtn://sn/~drop` (design §3.3), but
`sn send` only addresses a contact's mailbox. With `--drop`, the bundle goes to `~drop`: the recipient is sealed inside the envelope and
named nowhere outside it, so a stick left somewhere says nothing of whom its bundles are for, not even a mailbox.

**Where it may change:** `crates/sn` (send, and tests), `scripts/trial.sh`, `SPEC.md` §6, `README.md`. **No change to the seal, bundle,
folder or qr crates.** The envelope is already sealed to one recipient with no key IDs and nine session-key packets (SPEC §4.1); only the
bundle's destination changes. If you find that isn't so, stop and report.

**Read first:** design §3.2 and §3.3 (`git -C ~/DevOps/Native/n3xu5-rs show github/main:docs/design/SNEAKERNET.md`); `SPEC.md` §2–§6;
`crates/sn/src/commands.rs` (`send`, `take`); `scripts/trial.sh`.

1. `sn send --drop --to <contact>… --on <folder> <file>…`: as now (one envelope per recipient, `to` = that contact, `reply` = the mailbox
   I gave them, inside), but each bundle's destination is `Mailbox::BLIND`. Without `--drop`, nothing changes.
2. What it says: how many bundles went on the stick, and in words that they are addressed to the shared drop, so whoever finds the stick
   can't tell whom they are for, and that each person who reads from the drop tries them, and only the person each was sealed to can open
   it. Never the contact's name in anything written to the stick.
3. `sn take`, check and keep: a drop bundle that opens for me is taken and removed (unless `--keep`), as a mailbox bundle is; one that
   doesn't open for me is counted with "for other people" and left, **without a refusal and with exit 0**, whether I have contacts or none.
   A drop bundle that opens for me but whose signer isn't one of my contacts is refused as now (exit 1).
4. `SPEC.md` §6: `--drop`, and what a carrier sees of a drop bundle (the day, the lifetime, the size step, that it is for the drop;
   nothing else). `README.md`: one example.

**Tests (`crates/sn/tests/cli.rs`):** a drop bundle from Alice to Bob, taken by Bob (files right, bundle removed); its destination on the
stick decodes as the blind endpoint and the bytes of Bob's mailbox and name appear nowhere in the bundle file; Carol with no contacts and
Carol with Alice as a contact both pass over it with exit 0 and it stays; `--drop` to two people makes two drop bundles, each opened only
by its own person; a second take of a copy is refused as seen.

**Trial (`scripts/trial.sh`), a new step after step 8:** Alice drops a blind bundle for Bob on the stick; the script checks its
destination is `~drop` (read the bundle file with `grep -c` for `~drop`, or better, add nothing: `sn` doesn't print destinations, so check
that no bundle file holds Bob's mailbox text, which is in `bob-home/mailboxes`'s first column); Carol takes first and passes over it
(exit 0, "for other people", the bundle still there); Bob takes it, and the file comes out the same.

**Don't:** change any crate but `sn`; push; touch other repos.

**Done when:** `just check` and `just trial` green locally, commits by topic on branch `sn-2c` from current `main`; C reviews before push.

### SN-3 — WebCraft on the shared core · plan (C, 2026-12-17)

Row 73 in three slices, each a WebCraft pull request of its own (WebCraft's rule 8: a move and a change of behaviour don't share one).
SN-3a moves code and changes nothing a person sees; SN-3b changes what a parcel is; SN-3c adds QR. **None starts while another session
has uncommitted work in WebCraft's `crates/offline`, `crates/parcel` or `apps/webcraft-offline`** (on 12-17, WC-37c `openTips` was being
built there): wait for that to merge, then branch from WebCraft's `main`.

Done on the Sneakernet side first (12-17, sneakernet `2d46085`): `sneakernet_folder::plain` (`read_file`, `write_new`, `real_folder`,
`PlainError`; SPEC §3.3a), the parcel's hostile-folder reading, public so WebCraft can call it.

### SN-3a — WebCraft on `sneakernet-seal` and `sneakernet-folder` · S writes · C reviews · brief (C, 2026-12-17)

A move: WebCraft's own copies go, and it calls the shared crates. Nothing a person sees changes, except one example name in an error
message ("Letters 2027" for "Tips 2027") and the wording of a few file errors, which tests may need to follow.

**Read first:** this section and §7; sneakernet `SPEC.md` §3.3a and §4.5; WebCraft `AGENTS.md` (`## This repository` too),
`crates/seal`, `crates/offline/src/{lib,import}.rs`, `crates/parcel/src/lib.rs`.

1. WebCraft's root `Cargo.toml`: `sneakernet-seal` and `sneakernet-folder` as git dependencies on
   `https://github.com/n3xu5-art/sneakernet` at one `rev` (the current `main`), `sneakernet-seal` with `features = ["secret"]` only where
   the sidecar's core needs it (`webcraft-offline`; `serve` and `parcel` take it without). Both pin craft-libs `7c069a8` and rPGP
   `=0.21.0`, as WebCraft does, so no second copy of either may appear in `Cargo.lock`: check with `cargo tree -d`.
2. **`crates/seal` is deleted**; every `webcraft_seal::` becomes `sneakernet_seal::`. The API is the same, with more beside it.
3. **`crates/offline`**: `make_key`, `read_secret`, `open`, `import_key`, `public_of`, `Made`, `Secret` come from
   `sneakernet_seal::secret`; `OfflineError` stays for the sidecar's own steps, with `From<SecretError>`. Its `pgp` and `rand08`
   dependencies go if nothing else uses them.
4. **`crates/parcel`**: `read_file`, `write_new`, `real_folder` and `open_plain` go; it calls `sneakernet_folder::plain`, keeping its
   own error sentences (the file's name, then what is wrong) and `Ok(None)` for "not there". `libc` goes from it if nothing else uses it.
5. Licences: every crate new to WebCraft's lock must have its licence on craft-contrib `standards/licences.md` (WebCraft rule 26). Expect
   `bp7` (fork; MIT OR Apache-2.0), `ciborium` and its two helpers (Apache-2.0), `crc` (MIT OR Apache-2.0), `zeroize`. If one isn't
   there, stop and report.
6. WebCraft's no-network check must still pass, and its `deny` configuration may need the new git source allowed.

**The pull request says** that it departs from WebCraft rule 10 (git dependencies only from storytold) and why: design §7, the shared core
lives in its own repository until `seal` is accepted into craft-libs beside `craft-openpgp`, when the dependency moves there.

**Don't:** change any behaviour; touch `.github/workflows/`; edit the sneakernet repo (report what it lacks); push.

**Done when:** WebCraft's `just check` is green locally, commits by topic on branch `sn-3a-shared-core`; C reviews before the PR.

### SN-3b — parcels as `webcraft.errand` bundles · C designs (here) · S writes · C reviews · brief (C, 2026-12-17)

**Decided (C, 2026-12-17):**

- **An errand is a Sneakernet envelope** (SPEC §4) with app `webcraft.errand`, in a bundle, in a Sneakernet folder (SPEC §3). The parcel
  folder becomes that folder plus one file of WebCraft's, `WEBCRAFT.txt`, saying in plain words what the errand is for and to run the
  sidecar. A carrier sees a folder of bundles, not a list of needs, a site's name, or key tests.
- **Each side has a Sneakernet identity of its own, kept apart from the tips keys.** The sidecar makes its identity the first time it
  runs (the same `make_key`, its own passphrase, kept with its store); the online side's lives in the data folder (`errands/site.key`,
  protected by a passphrase, which `webcraft-cli` reads from the terminal or `--passphrase-file`, as `sn` does). `serve` never reads it:
  the rule that serve holds no secret key stands. What the online key protects is small (it signs errands and opens answers that carry
  only public keys, check lines and tip ids), but it is protected like every other secret key (§28.4).
- **Pairing, once:** the two exchange contact cards (SPEC §5.1) and compare the safety number on both screens.
  `webcraft-cli errand pair <card>` on the online side and "Pair with a site" in the sidecar. The online card reaches the sidecar on the
  first stick or by QR (SN-3c); the sidecar's card comes back the same way. Until a site and a sidecar are paired, version 1 parcels are
  the way.
- **What an errand carries:** body = canonical CBOR `{v: 1, site, needs, files}`, where `needs` is the parcel's list of needs (same kinds,
  same caps) and `files` maps each `in/` name to its bytes. **An answer** is an envelope from the sidecar to the site, app
  `webcraft.errand`, `re` = the errand's `id`, body `{v: 1, files}` holding exactly the `out/` files each need may return (§28.2's table,
  unchanged).
- **The online side still believes its own record.** The record is kept by errand `id` instead of the parcel's own nonce. The checks of
  §28.2 all stay: needs as asked, one take at a time, settled once, keys put in place only with `--accept`, a parcel older than a list's
  keys refused. The signature adds that only the paired sidecar can have written an answer; it replaces none of them.
- **The sidecar treats an errand as hostile still:** signed by the paired site or refused; its needs judged as a manifest is today; every
  text shown whole before it is signed.
- **Size:** an envelope holds at most 15 MiB. An errand that would be larger (many sealed tips) is refused when made, with a sentence
  saying to split it; `parcel make` takes `--most` tips per errand later if that turns out to matter.
- **Version 1 parcels stay readable for one release:** `parcel take` and the sidecar read a `parcel.json` folder as today, and say once
  that the next release reads errands only. `parcel make` writes errands once a site is paired, and version 1 when it isn't.

**Where it may change:** `crates/parcel`, `crates/offline`, `apps/webcraft-offline`, `apps/webcraft-cli` (`parcel make`, `parcel take`,
`errand pair`), `docs/design.md` §28 (a new §28.7 saying all this). **Read first:** design §28 whole, sneakernet `SPEC.md` §3–§6, this
section.

**Tests:** a paired round trip for each need through a folder; an errand signed by an unpaired key refused by the sidecar; an answer from
an unpaired key refused online; an answer to an errand the record doesn't have refused; the bundle files hold neither the site's name nor
any need's list name; a version 1 parcel still taken; the record's existing tests pass unchanged.

**Don't:** change the seal, folder or bundle crates (report what they lack); add crates; push.

### SN-3c — errands by QR, in the sidecar's window · S writes · C reviews · brief (C, 2026-12-17)

What SN-2b was (the sidecar shows and reads QR), on top of SN-3b, through `sneakernet-qr` (no second QR code in WebCraft).

- **Showing:** the sidecar shows an answer, or its card, as looping QR frames in its window (`sneakernet_qr`'s parts, drawn as egui
  rectangles from the code's modules: no image crate), with the frame number said for a screen reader and a pause key. The online side
  reads them with `sn qr read`'s code from photos, as `webcraft-cli errand read <photos>…`.
- **Reading:** the online side writes an errand as QR images and pages (`webcraft-cli errand write --qr <dir>`, through
  `sneakernet-qr`); the sidecar reads them **from image files the person chooses** (a phone's photos copied over, a webcam's stills).
  Reading straight from a camera in the window needs a camera crate, so it is a later slice (SN-3d), after its licence and its network
  check.
- Only errands and answers of at most 64 KiB go by QR (SPEC §7); larger ones say to use a stick.

**Done when (each slice):** WebCraft's `just check` green, its CI green on the head commit, C's review, then merged (WebCraft: merge only
on green CI for the head sha).

### SN-4b — mailboxes registered to an account, and the inbox · C designs and writes · C reviews (C, 2026-12-23)

Row 74's second slice, after the drop (#84). Requests across a gap (§5.4) are SN-4c, later, with their own design.

**Decided (C, 2026-12-23):**

- **A member registers mailboxes by their keys** at `/sneakernet/mailboxes`, never by the mailbox alone: every bundle shows its mailbox,
  so anyone who saw one could otherwise claim it and take what comes to it (found in review). `sn card` makes each mailbox from a 32-byte
  key and keeps the key in `mailbox-keys` (sneakernet SPEC §2.1, `a02e137`); the member pastes those lines, and n3xu5 works out each
  mailbox from its key. Only the mailbox's 26 letters are kept (`sneakernet_mailboxes`, migration 0039), never the key. A mailbox belongs
  to one member at most; one registered already "can't be registered here", which says nothing of whose it is. At most 256 a member;
  posts share the drop's hourly limit. Mailboxes made before keys still work for sending; they can't be registered.
- **Leaving is unchanged for whoever leaves.** A bundle to a registered mailbox goes to that member's inbox (`inbox/<member>/<day>/<sha>`
  in the store, 128 MiB each) instead of the drop; a blind bundle, or one to a mailbox nobody registered, goes to the drop. The answer is
  the same sentence either way. But the drop is listed for every member, so **a member who knows a mailbox can tell whether it is
  registered here** (a bundle for it doesn't appear at the drop); not to whom.
- **What n3xu5 learns:** which member a registered mailbox belongs to, and so how many bundles came for them and when. That is what a node
  is (§3.3); it still can't open them or tell who sent them. A member who doesn't want that leaves their mailboxes unregistered and takes
  from the drop as before.
- **The inbox** (`/sneakernet/inbox`, the member alone): take it as one `.tar` `sn take` reads, as the drop; **empty** removes exactly the
  bundles the page listed (their SHA-256 sent back), so one that arrived after the page was shown stays. Expiry, the 30-day stay cap,
  the hourly allowance and the disk check are the drop's (#105): a bundle reaches an inbox only through leaving. Taking the inbox counts
  against the same six takes an hour as taking the drop.
- **Removing a mailbox** stops new bundles going to the inbox; what is there stays until it expires or is emptied.
- **Deleting the account** removes the inbox's bundles (the mailboxes go with the account's row). **The export** carries
  `sneakernet/mailboxes.json` and the inbox's bundles, sealed as they came.
- No migration of what is at the drop already: a member who registers a mailbox takes those from the drop.
- Listing a folder of the store walks only that folder, not the whole namespace (`Store::list`), so one inbox costs what it holds.

### The `craft-openpgp` offer (Nova's go, 12-16)

`seal` offered to craft-libs beside `craft-openpgp`, by storytold's process: claim first (an issue in storytold/craft-libs saying what
would move and why), then a pull request when the claim is acknowledged. Started after SN-3a, so what is offered is what WebCraft and
Sneakernet both run.

### Queue rows (added to `tasks/QUEUE.md`)

| Row | What | Who | Reviewer | After |
|---|---|---|---|---|
| 71 | **SN-1, the thin slice** (§8): 1a bundle and folder, 1b envelope, 1c `sn` and the trial | S, C (1b) | C | Now; 1a and 1b in parallel |
| 72 | **SN-2, QR and paper**: Uniform Resources bearer, pages with Bytewords as PDF and text (no offline printer yet), contact cards by QR; the sidecar shows and reads QR | S | C | Row 71 |
| 73 | **SN-3, WebCraft on the shared core**: seal and the folder reading moved out (§7), parcels as `webcraft.errand` bundles, errands by QR. *Planned 12-17 as SN-3a, 3b, 3c (§9); the folder's plain reading is public (sneakernet `2d46085`)* | C (seal moves), S | C | Rows 71, 72; a WebCraft PR each |
| 74 | **SN-4, n3xu5d as a node**: mailboxes registered to an account, the Sneakernet inbox, member upload, requests across a gap and which are allowed (§5.4) | C | C | Row 71; migration and route ship on a Wednesday with Nova's go |
| 75 | **SN-5, TCPCLv4** between nodes, over the internet, Tor, Yggdrasil, I2P; interop with one other BPv7 implementation | S | C | Row 74 |
| 76 | **SN-6, Reticulum bearer** through a local `rnsd`; confirm the Reticulum License first | S | C | Row 71; virtual interface (§8.1) |
| 77 | **SN-7, Meshtastic bearer** for one-packet bundles | S | C | Row 71; simulated radio (§8.1) |
| 78 | **SN-8, post-quantum opt-in** (§6): v6 keys, ML-KEM-768 + X25519, ML-DSA-65 + Ed25519 through rPGP `pqc` | C | C (separate agent) | Row 71 |
| 79 | **SN-9, gateways at the edge**: age files (and its post-quantum recipients), NNCP spools, LXMF messages; Briar if anyone asks | S | C | Row 71 |

Upstream, with Nova's go to post (12-16; memory: fix upstream limits): `bp7-rs` onto
`ciborium` (§3.4); `seal` into `craft-openpgp` (§7); rPGP's wildcard key ID if SN-1b finds it
missing.

## 10. Nova's answers (2026-12-16)

1. **Who first:** Nova, between her phone and a laptop; and **virtual tests first**, so the suite is
   proved without people or hardware (§8.1).
2. **Radios:** none owned. Rows 76 and 77 are built and tested against virtual radios (§8.1); real
   boards are a later question, asked again when those rows are done.
3. **Amateur licence:** not applicable while there are no radios. §4.3's rule (licence-free bands
   only) stands.
4. **A physical node:** only for Nova's own testing. There is no public or private drop address;
   row 74 builds n3xu5d's node for members' mailboxes, and no drop point is advertised.
5. **Going public:** go. `n3xu5-art/sneakernet` is created public on GitHub (and on Gitea) when
   SN-1a starts, with its first commit.
6. **Posting upstream:** go, for the `bp7-rs` pull request (SN-1a) and the `craft-openpgp` one
   (row 73). Both follow the upstream's own rules (storytold's: claim first).
7. **QR and paper:** an offline machine with a camera for QR exists; no offline printer. The paper
   bearer (row 72) makes PDFs and plain text; printing waits for a printer that never goes online,
   and the guide says why a networked printer is a leak.
