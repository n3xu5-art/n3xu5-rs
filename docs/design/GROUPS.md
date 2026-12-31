# Group keys: shared documents and boards nobody else can read (design, 2026-11-05)

**Nova, 2026-11-05:** collaborative editing across the ArtCraft suite, and *"encrypted private
boards I can't see"*. Both need the same thing: a key shared by a group, which the server only
ever holds wrapped. Lemmy can't provide this (its private communities are access control the
operator can read through), so these live in n3xu5d, next to the members' keys.

## 1. The model

- A **group** has a kind (`shared` for documents, `board` for a private board), an owner, members,
  and an encrypted name. The server can see that a group exists, who's in it and when things
  happen. It can't see the name or anything inside.
- The **group key** is 32 random bytes made in the owner's browser. It never reaches the server
  unwrapped. For each member, the browser encrypts it to their `data_pubkey` (OpenPGP, RFC 9580, the same
  key mail uses), and the server stores that armored message in `group_keys`.
- **Everything inside** is AES-GCM (NIST SP 800-38D) under the group key: file bodies and names, topics, posts.
  Each item records the key `version` that encrypted it.
- **Removing a member rotates the key:** the owner's browser makes a new key and wraps it for the
  remaining members. New content uses it. Old versions stay, so remaining members keep reading
  history. The removed member keeps whatever they already had; rotation only protects what comes
  after.
- **Taking turns on a document:** a shared file has a `rev`. A save names the `rev` it started from
  and gets a 409 if someone else saved first, so nobody silently overwrites anyone. The apps' own
  comments and tracked changes do the rest. Live co-editing is the upstream RFC (OFFICE.md §4.3).

## 2. What the server stores (migration 0019)

`groups`, `key_group_members`, `group_keys`, `group_files`, `group_posts`. See the migration.
Non-members get a **404** on everything, never a 403: a group's existence isn't theirs to learn.

## 3. Honest limits

- **The server hands out public keys.** A dishonest operator could swap a member's `data_pubkey`
  when someone is added, and read from then on. Members can compare key fingerprints out of band
  (`GET /api/groups/pubkey` returns it; the UI shows it). Signal has the same step ("safety
  numbers"), and it's why "whoever serves the JavaScript" stays the honest limit in 00-RESTACK
  until the native client (D-28).
- **Nothing shows who made a group key** (found 2026-12-31). The server stores each key locked to a member, but not
  signed. A dishonest operator could make a key, lock it to the members, and call it the newest version. What the
  members add after that, the operator can read, and nobody sees it. This is true for the browser and for the app. To
  repair it, the owner signs each locked key with their data key, and each side checks that before it adds something.
  Until then, the app uses its own key, and not the one that the server returns, when it makes a new shared folder.
- **Metadata stays visible:** membership, sizes, timing, who posted. Padding is a later step.
- **No moderation or search inside.** An owner can delete posts and remove members; the operator
  can only remove a whole group, without reading it. The content policy has to say so.
- **New members can read history only if given the old keys.** By default the owner's browser wraps
  every version, so they can.
- **A member needs keys first:** they exist once that member has opened mail or files.

## 4. Build order

1. Server: schema, API, tests (RS-90).
2. Browser: `groups.mjs` (create, wrap, unwrap, rotate; encrypt and decrypt with a version).
3. Shared documents in `/files`, through the office relay.
4. Private boards at `/board`.

## 5. As built (2026-11-05)

- **Server:** `crates/web/src/apps/groups.rs` (17 API routes, tests in `crates/web/tests/groups.rs`).
  Drafted by OpenCode from RS-90; reviewed here, which added the atomic `rev` check, the required
  `key_version` on a save, and authorization before validation on rename.
- **Browser:** `static/js/groups.mjs` (keys), `static/js/spaces.mjs` (the `/spaces` pages). Shared
  documents use the same office editor as `/files`, through swappable read and save.
- **Checked in a browser** (local test mode, three members): create a board and a shared space;
  add members; a member reads and replies; the server's copies are ciphertext; a post containing
  HTML shows as text; removing a member rotates the key, gives them a 404, leaves older posts
  readable, and new posts use the new version; a document round-trips, and a save from a stale
  `rev` gets a 409.
- **Checked live by Nova, 2026-11-05:** the flow on `beta.n3xu5.art`, with a document opened,
  edited and saved in an ArtCraft app from a shared space.
- **The app** (2026-12-31): `crates/member/src/shared.rs` opens the group keys with the member's data key, lists the
  shared folders, and reads and changes what is in them. What it adds has the newest key. If the key changed in
  between, it gets the new one and tries one more time. It tries the keys from the newest to the
  oldest, because AES-GCM opens with the right key only. `crates/member/src/people.rs` makes the keys for others. The
  app reads the fingerprint from the key itself and shows it before a person gets in. When somebody goes out, the new
  key goes only to the people whom the owner saw on the list.
- **Not yet checked:** two people on two real devices.

