# The password split: a migration plan

Approved by Nova, 2026-11-07, with the three recommendations at the end. It's step 2 of
`docs/design/CLIENT-AND-TOOLS.md`.

**Status: on since 2026-11-07.** Tested live on a throwaway account (join, sign-in, change, reset
with a recovery code, files) and on Nova's account (`auth_v = 1`, key wrapper rewritten as `v: 2`).
The database from just before is `/opt/n3xu5d/snapshots/pre-split-20261107.db`. Sign-in with
JavaScript off is covered by server tests only.

**As built:** `split.mjs` posts `n3xu5-auth-v1:<hex>` in the password's own field, so the server's
rules and forms stay as they were, and `password_split` switches everything at once.


**Status 2026-11-12 (Opus I, the audit's ruling 6.2 applied).** Built and on behind
`password_split` since 11-07; this document was the plan, and four things in it are no longer true:

- **Accounts:** sign-up is open, so "only five accounts" is history.
- **The page module** is `/idp/split.mjs` (`crates/web/assets/split.mjs`), not `login.mjs`.
- **The fake salt** is `SHA-256(label_key ‖ handle)` (`split.rs`, `fake_salt`), not an HMAC.
- **`/login/salt` does show one thing:** an account still on `auth_v = 0` gets `{"salt":"","v":0}`
  where an unknown handle gets a fake salt and `v: 1`. So it tells "an account that hasn't signed in
  since the split" apart from "nobody". It can't be hidden in code: a v0 account's hash is over the
  plain password, so its browser must send that once. **Ruling (D-46): deferred with a trigger.** The
  endpoint shares the sign-in rate limit (`Bucket::Auth`); the weekly-deploy runbook counts v0
  accounts; when the count is 0 the v0 branch is deleted and the answer is uniform.
  **And a date (Nova, 2026-11-18; four v0 accounts then):** after `password_v0_until` (config,
  default the end of 2026-12-31 UTC) a v0 account's password no longer opens it, and `/login/salt`
  answers for it with the fake salt, as for nobody. Recovery (a code, an emailed code, an admin's
  link) sets a new password the split way; an account with none of those needs an admin.

The questions at the end were answered by building it as recommended.

## The problem

When a member signs in, their password reaches `sso.n3xu5.art` as typed. By default that same
password also unlocks their keys. So anyone who can read requests on the server could open that
member's mail and files.

## The change

The device turns the password into two unrelated values:

```
master     = Argon2id(password as typed (NFKC), auth_salt, 64 MiB, t=3, p=1)
sign-in    = HKDF-SHA256(master, "n3xu5 auth v1")     sent to the server, which hashes it again
unlock     = HKDF-SHA256(master, "n3xu5 unlock v1")   stays on the device, opens the UDK
```

The server stores `Argon2id(sign-in)` as `pass_hash`, and can't work backwards to `unlock`.

## What it protects, honestly

| Threat | Today | After |
|---|---|---|
| Requests read from logs, the proxy or a memory dump | keys exposed | **sign-in only; keys safe** |
| A stolen database or backup | guess the password offline | the same |
| The server secretly swaps the sign-in page's JavaScript | keys exposed | **still exposed in a browser** |
| The same, against the native app | n/a | safe: the app's code doesn't come from the server |
| A member with JavaScript off (Tor Safest) | keys exposed | still exposed, unless they use the app |

**So this isn't "operator-blind" in a browser.** It closes passive capture. Only a signed native
app closes the rest, so the privacy page must keep its caveat, and the vault should reach native
first.

## Each flow

| Flow | With JavaScript | Without |
|---|---|---|
| **Sign in** | `POST /login/salt {handle}` gets the salt; the page derives and posts `auth_key` | Posts the password; the server derives `auth_key` the same way and throws the password away |
| **Unknown handle** | A fake salt, stable per handle (HMAC under a server key), so the response doesn't show who exists | The same failure as today |
| **Join** (invite and open) | A new salt and `auth_key`; the 12-character check runs in the page | The server makes both, and checks length itself |
| **Change password** (`/password`) | Old and new `auth_key`, new salt | The server derives both |
| **Reset** (`/recover/*`) | New `auth_key` and salt | The server derives |
| **Add password unlock** (`/api/account/login-wrapper`) | Sends `auth_key` as proof, never the password | Needs JavaScript anyway |
| **New device** (`unlock.mjs`) | Salt from `/api/account/keyless`; derives `unlock` and opens the UDK | Native app |
| **`n3x user add`, seed** | n/a | The server derives |

Passkeys, second factors and OIDC sites like the forum don't change: they come after, or instead
of, this step. The form keeps a normal password field, so password managers keep working. A script
fills `auth_key` and blanks the field before submitting.

**A consequence:** with JavaScript the server can no longer check password length, because it never
sees the password. A modified page could set a short one, but that only harms that member.

## Moving existing accounts

Only five accounts exist, and no data needs keeping, so this stays simple.

- **Migration 0025** adds `users.auth_salt` and `users.auth_v` (0 = old, 1 = split).
- **At the next sign-in** of an old account, the password arrives as it does today, once. The server
  verifies it, makes a salt, derives `auth_key`, stores `Argon2id(auth_key)`, sets `auth_v = 1` and
  discards the password. This is the same job the old-hash upgrade already does at sign-in.
- **The old key wrapper** keeps opening until the member next unlocks on a new device, or the page
  next has the UDK and asks for the password once. The page then writes a wrapper under `unlock`.
  `login_kdf` gains `"v": 2`, so old and new can be told apart.
- **Passwords already seen** by the server stay as exposed as they were. A member who wants a clean
  start changes their password after the move. Nothing forces it.

## Costs

- **Sign-in gets slower:** about 1.5 s on a laptop, longer on phones. The button shows "signing in…".
- **The sign-in page gains a script,** and `/argon2id.min.mjs` must be served on `sso`. It's the first
  script on the plain sign-in page, and parity needs a stated exception.
- **No-JavaScript sign-in** costs the server one 64 MiB Argon2 run, on top of today's hash. The
  existing 5-a-minute limit covers it.
- **One new crate:** `hkdf`, RustCrypto, in `crates/client` and `n3xu5-auth`.

## Build order

Each step passes the gate before the next.

1. `crates/client`: `derive(password, salt)`, with vectors made by the browser's Argon2 and WebCrypto
   HKDF, as for unlock.
2. Server: migration, `/login/salt`, accepting `auth_key` or a password at every row above. Accounts
   stay on `auth_v = 0`, so nothing changes yet.
3. Pages: `login.mjs` for sign-in, join, change and reset; `udk.mjs` and `unlock.mjs` for the new
   wrapper. Tests for each flow, with JavaScript on and off.
4. Switch on the upgrade at sign-in.
5. Update `KEYS.md`, the privacy page and the threat table above.
6. Run it for real on a throwaway account, then on Nova's.

## Rollback

**Before step 4, a plain redeploy goes back.** After it, an upgraded account can't sign in on old
code, because its hash is of `auth_key`. So step 4 ships alone, with a backup taken first, and a
fix goes forward. If it had to go back, restoring the pre-deploy backup undoes accounts made since.

The redirect from `beta` means there's no second site to rehearse on, so step 6 uses a throwaway
account on the live site.

## Questions for Nova

1. **Keep sign-in working with JavaScript off?** It keeps Tor Safest members in, with weaker
   protection they can't see. Recommendation: yes, with a line under the form saying so, since
   no-JS pages are a house rule.
2. **Does 1.5 s or more at every sign-in feel acceptable?** Recommendation: yes. Sessions last 24
   hours, so it's rare, and the same stretching already runs on a new device.
3. **Hard rollback line at step 4:** acceptable with only five accounts today? Recommendation: yes,
   and this is the cheapest moment to do it.
