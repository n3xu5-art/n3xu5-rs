# Redundancy: what is written twice, ranked

Measured 2026-12-14 with a token-level clone finder (80 tokens or more) plus a search for helpers
defined under the same name in several places. n3xu5-rs is in good shape: about 1.2% of lines are
repeats (682 of 57k), nearly all in `crates/web`. This list is what's worth cutting, best value
first. Strike an item when its PR lands.

## Cut in this round

1. **Game pages** (#10): Commons and Conquest's shared helpers and replay step, now once in
   `apps/games.rs`.
2. **JSON API helpers** (#11): `try_r!` ×4, `gate`/`session` ×2, `b64url_ok` ×2 and the drive
   constants, now one copy each.
3. **Not-found answers** (#19): 49 handlers now call `AppError::not_found()`. The text
   not-found answers in `office.rs` and `site_hosts.rs` stay: those routes answer text.
4. **The JSON gate** (#21): `json_only` + "signed in or 401" is `json_session` in
   `apps/mod.rs`, used by calendar, files, mail, mail_send and `groups::gate`. Admin and board
   keep their own openings, since they refuse with 403 for a role, not 401.
5. **The test seed race** (#20): each test server's seed file has its own path.
6. **Admin ops** (#22): the admin check every op repeated is `admin_run`, and the user and
   group lookups are `id_by`, in `admin.rs`. `admin_members.rs` had no copy of these.
7. **Test OpenPGP keys** (#25): six test files built the same Ed25519 + Curve25519 key;
   `tests/common/pgp_key.rs` makes it once.
8. **Test set-up** (#26): a signed-in member client (15 copies), a guest on the co-op site (the
   four games' tests) and the drive tests' JSON POST live once in `tests/common`.

## Next, ranked

9. **A member's drive and a group's drive.** `drive.rs` and `group_drive.rs` have the same
   rename, move, trash, restore and purge handlers (about 200 lines), differing in the owner column
   (`user_id` or `group_id`), the files table and who may purge. One implementation over an
   `Owner` would halve it. Worth a short design note first (delete rights differ), and a deploy-day
   look, since it is SQL.
10. **The IdP page preamble.** `email_code.rs`, `passkey.rs`, `recover.rs` and `join.rs` each open
    pages with `idp::require(&db, &headers, &[...])` and the same match; an extractor would hold it.

## Across n3xu5 and WebCraft

Findings only: no code moves between the repositories. Both are MIT OR Apache-2.0 since #4, but
WebCraft takes shared code only from `storytold/craft-libs` (its shared rule 9), so a shared piece
goes there or into a written standard, not from one repository into the other.

- **The member-sites API** (`docs/design/MEMBER-SITES.md` §5.1). The server is
  `apps/sites.rs`; WebCraft's client (`crates/publish/src/n3xu5.rs`) was written by reading those
  routes. Making §5.1 one checkable contract (a schema both sides test against) removes the second
  reading, and fits the standards-in-logical-notation work.
- **OpenPGP.** Both use rPGP 0.21.0: n3xu5 through `crates/pgp`, WebCraft through craft-openpgp
  plus its own encrypt step in `webcraft-serve`. The encrypt half belongs in craft-openpgp, where
  n3xu5 could use it too; that needs the ArtCraft maintainers.
- **Argon2.** n3xu5 is on argon2 0.6.0, WebCraft on 0.5.3 (what craft-openpgp brings). Two
  password-hash set-ups that will drift.
- **SHA-256 to hex and media types by file ending.** Each repo has its own (n3xu5: `site`,
  `session`, `core`; WebCraft: one per crate). A small craft-libs helper would serve both.
