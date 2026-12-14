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

## Next, ranked

3. **The JSON gate written inline.** 13 handlers repeat `json_only` + session + body parse instead
   of calling `groups::gate`: calendar 4, files 3, mail_send 2, admin 2, mail 1, board 1. Move
   `gate`, `session` and `num` to a neutral `apps/json_api.rs` and call them. Calendar waits on #3.
4. **A member's drive and a group's drive.** `drive.rs` and `group_drive.rs` have the same
   rename, move, trash, restore and purge handlers (about 200 lines), differing in the owner column
   (`user_id` or `group_id`), the files table and who may purge. One implementation over an
   `Owner` would halve it. Worth a short design note first (delete rights differ), and a deploy-day
   look, since it is SQL.
5. **The IdP page preamble.** `email_code.rs`, `passkey.rs`, `recover.rs` and `join.rs` each open
   pages with `idp::require(&db, &headers, &[...])` and the same match; an extractor would hold it.
6. **Admin forms.** `admin.rs` and `admin_members.rs` repeat form-handling blocks (about 70 lines).
7. **Not-found answers.** About 50 handlers spell out `AppError::new(NOT_FOUND, "not found")`
   where `AppError::not_found()` exists, and `office.rs` and `site_hosts.rs` each have a text
   not-found of their own.
8. **Tests.** `drive`/`group_drive`, `mail`/`mail_bridge`/`account` and the two games' tests set
   up the same way; a few shared helpers in `tests/common` would do.

Found on the way, not a redundancy: `tests/common/mod.rs` removes the per-process seed file right
after `AppState::build`, while another test in the same process may still be reading it. Under
plain `cargo test` that fails about one run in ten; nextest (one process per test) doesn't hit it.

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
