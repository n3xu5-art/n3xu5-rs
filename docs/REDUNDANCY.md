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
9. **The drive folder tree** (#27): a member's drive and a group's drive share one folder tree in
   `apps/drive_tree.rs` over an `Owner`; who may do what stays in each route file
   (`docs/design/DRIVE.md` §8).
11. **The "bad origin" page** (#28): eleven form routes built the same 403 page; it is
   `apps::bad_origin`. The `origin_ok` check itself stays at each route.

## Next, ranked

10. **The IdP page preamble.** `email_code.rs`, `passkey.rs`, `recover.rs` and `join.rs` each open
    pages with `idp::require(&db, &headers, &[...])` and the same match; an extractor would hold it.
12. **Three more in sign-in code.** `oidc-rp/src/http.rs` and `web/src/upstream.rs` fetch JSON
    with the same capped read (26 lines); `rp.rs` builds a session the same way after its two
    ID-token checks (25 lines); `email_code.rs`'s two form handlers open the same way (20 lines).

Items 10 and 12 are sign-in code, so they wait until after the 12-16 deploy, to keep that
deploy's sign-in review to what is already on its list. After #27 and #28 a scan of `crates/*/src`
(jscpd, 15 lines or more) finds 0.34% duplicated, and these are most of it.

## The 12-23 scan

Helpers defined under the same name in several places, and hand-written copies of one, in the
code added since 12-14 (`crates/*/src`, `bins/*/src`). Each is small; together they are the
"second way" this file exists to catch. They wait for queue row 88, because nearly every file
involved is also changed by an open pull request (#82 touches `calendar.rs`, `radial.rs` and
`site_hosts.rs`; #91 touches `account.rs` and `sneakernet.rs`), and cutting now would conflict
with both.

13. **"Now" as `i64` seconds: five private copies.** `account.rs:64`, `calendar.rs:177`,
    `site_pages.rs:69`, `sites.rs:107`, `site_hosts.rs:170`, each wrapping `util::now_secs`
    (four saturate, `calendar.rs` casts), and #82 adds a sixth (`access::now`). SLIM §4 counted
    three wrappers on 11-12. One `util::now() -> i64`, saturating.
14. **Lowercase hex: six ways in `crates/web`.** `sites::to_hex`, `session::sha256_hex`, and four
    inline `.map(|b| format!("{b:02x}"))` (`sealed_rows.rs:160` and `:288`, `upstream.rs:189`,
    `sneakernet.rs:299`). One `util::hex(&[u8])` beside `sha256_hex`. (`crates/auth` and
    `crates/client` keep their own: they must not depend on `crates/web`, and `crates/client`
    builds for WebAssembly.)
15. **`plural`: three copies, two signatures.** `sneakernet.rs:124` and `commons.rs:24` are the
    same (`n, one, many`); `radial.rs:329` adds an "s". One in `apps/mod.rs` with `one, many`.
16. **`board.rs:66` `esc`** only calls `super::esc`. Call it directly.

Items 10 and 12 (sign-in code) were held until after the 12-16 deploy, and that has passed. They
stay sign-in code, so each needs a separate strongest-model review before it merges, and they
go after the 12-30 window, not into it.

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
