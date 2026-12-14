`craft-openpgp` reads public keys and checks signatures, but it can't encrypt. An app that needs to send something only a key's owner can read has to call rPGP itself, beside craft-openpgp rather than through it.

WebCraft, a site builder I maintain on craft-libs, needed this to seal what a site's visitors send (a contact form, say) to the site owner's keys. Its `webcraft-seal` crate (about 540 lines, 300 lines of tests and 16 key fixtures, MIT OR Apache-2.0) was written to move here beside craft-openpgp:

- It takes craft-openpgp's parsed `PublicKey`s and decides which key to encrypt to: an expired or revoked primary key makes the whole key unusable; otherwise the newest encryption subkey that is valid now; otherwise the primary key, when it may encrypt. RSA keys under 2048 bits are refused.
- It encrypts with rPGP at the version craft-openpgp pins: one session key per recipient, then SEIPD v1 with AES-256, armoured, with no compression, file name or date, so GnuPG and other RFC 9580 programs open it.
- It never decrypts outside its tests, turns a panic in rPGP into an error, keeps User IDs and the text out of errors, and takes the time from the caller.

Proposed shape: a `seal` module in craft-openpgp, or a crate of its own if you'd rather keep craft-openpgp read-only, with `Recipients::parse`, `Recipient::standing(now)` and `Recipients::seal(text, now)`. WebCraft's own policy stays in WebCraft: its 8-key limit, padding the text to fixed sizes before sealing, and its error wording. The only new dependency is `rand` 0.8 for `OsRng`, already in the lockfile and a dev-dependency of craft-openpgp. The fixtures are public halves made with GnuPG 2.4.7 for those tests; their secret halves were deleted.

Two questions: a module or a separate crate? And should it encrypt with SEIPD v2 for v6 keys from the start, or later?

If this is welcome, I'll open the move as its own pull request that keeps behaviour, limits and tests.

Written with Claude Code, an AI coding assistant.
