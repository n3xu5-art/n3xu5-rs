# Code that is there more than one time

One job must have one way in the code ([`design/SLIM.md`](design/SLIM.md)). This page lists the copies that are still there. The
items keep their numbers, because other documents name them. Items 1 to 9 and 11 were removed in December 2026: the history of this
file has them. When the pull request for an item is merged, take the item out.

On 2026-12-14, about 1.2% of the lines were copies. After the first ten items, a scan of `crates/*/src` found 0.34% (jscpd, copies of 15
lines or more).

## In the code for sign-in

These need a separate review by the strongest model before the merge. They do not go into the last days before a deploy.

- **10. The start of the sign-in pages.** `email_code.rs`, `passkey.rs` and `recover.rs` start their pages with the same check and
  the same `match`. One extractor can do this.
- **12. Three more:**
  - `crates/oidc-rp/src/http.rs` and `crates/web/src/upstream.rs` read JSON with the same limit on the size (`capped`, 26 lines).
  - `rp.rs` makes a session in the same way after its two checks of an ID token (25 lines).
  - The two form handlers in `email_code.rs` start in the same way (20 lines).

## Small helpers (row 88 in `tasks/QUEUE.md`)

The two pull requests that this waited for (#82 and #91) are merged. These items change no behaviour, and the gate shows it. The list was
checked again on 2026-12-31.

- **13. The time now, as `i64` seconds.** Eight copies of `now()`: `access.rs`, and in `apps/` `account.rs`, `calendar.rs`,
  `friends.rs`, `share.rs`, `site_hosts.rs`, `site_pages.rs` and `sites.rs`. Make one `util::now() -> i64` that cannot overflow.
- **14. Bytes to hexadecimal.** `sites::to_hex`, `session::sha256_hex`, and four times `format!("{b:02x}")` in `sealed_rows.rs` (two),
  `upstream.rs` and `sneakernet.rs`. Make one `util::hex(&[u8])` beside `sha256_hex`. The other crates keep their own, because
  they must not need `crates/web`.
- **15. `plural`.** Three copies with two forms: `sneakernet.rs` and `commons.rs` (`n, one, many`), and `calendar/radial.rs`, which adds
  an "s". Make one in `apps/mod.rs` with `one, many`.
- **16. `esc` in `board.rs`** only calls `super::esc`. Call that directly.

## In n3xu5 and in WebCraft

These are only findings. No code moves from one repository to the other: WebCraft takes shared code only from `storytold/craft-libs`. So a
shared piece goes there, or into a written standard.

Nova wants each part of n3xu5 to be something that a person can build
with WebCraft. The map of all parts is in WebCraft's
[`docs/n3xu5-parts.md`](https://github.com/n3xu5-art/webcraft/blob/main/docs/n3xu5-parts.md). Its §6 has the four ways in which the two
projects share their work.

- **The API for member sites** ([`design/MEMBER-SITES.md`](design/MEMBER-SITES.md), §5.1). The server is `apps/sites.rs`. Somebody wrote the
  client in WebCraft (`crates/publish/src/n3xu5.rs`) after they read those routes. If §5.1 becomes a schema, both sides can test
  against it.
- **OpenPGP.** Both use rPGP 0.21.0: n3xu5 through `crates/pgp`, and WebCraft through craft-openpgp with an encrypt step of its own in
  `webcraft-serve`. The encrypt step must move to craft-openpgp, where n3xu5 can use it too. This needs the people who maintain ArtCraft.
- **Argon2.** On 2026-12-23, n3xu5 had 0.6.0 and WebCraft had 0.5.3, which craft-openpgp brings. The difference between the two versions can become larger.
- **SHA-256 to hexadecimal, and the media type of a file name.** Each repository has its own. A small helper in craft-libs can do both.
