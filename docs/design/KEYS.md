# Keys without pasting: a Proton-style unlock (design, D-27, 2026-10-30)

**Nova, 2026-10-30:** *"We don't want pasted private keys ever, make a more Proton like way to
accomplish that."*

**Status (2026-11-04): built and checked in a browser** (§5), and live since the 2026-11-04
redeploy, which "ships D-27 (no pasted keys)" (`docs/TEST-DEPLOY.md`). Nova, 2026-10-30: old accounts
don't matter, so §2.4's legacy path was dropped entirely. Recovery offers both a phrase and a
file; "stay unlocked on this device" is offered, off by default.

## 1. What exists today (`static/js/udk.mjs`)

Most of Proton's model is already there:

- **The user data key (UDK)**, 32 random bytes made in the browser, encrypts file contents and
  names (AES-GCM, NIST SP 800-38D).
- **A data keypair** (curve25519), generated in the browser. Mail is encrypted to its public key
  (`users.data_pubkey`); its private key is stored **encrypted under the UDK**
  (`data_privkey_wrapped`).
- **Passphrase unlock:** a six-word diceware passphrase, stretched with Argon2id in the browser,
  wraps the UDK (`udk_pass_wrapped`). The passphrase never leaves the browser.

**Where pasting is still required:**
1. `ensureUdk` creates and opens the UDK by wrapping it to the member's **own PGP public key**
   (the reference's model). So creating a UDK, or setting up passphrase unlock (`keys.mjs`,
   "paste your PGP private key, this is the last time"), needs that private key pasted once.
2. The files page and the mail page still offer "paste your PGP key" as an unlock.
3. Key rotation (`rewrapUdk`) needs the old private key pasted.
4. "Forgot my passphrase" is "paste your PGP key and set a new one".

## 2. The design

### 2.1 New accounts: no PGP key involved at all

Setting up unlock becomes: **choose (or accept) a passphrase, write down a recovery phrase,
done.** In the browser:
- generate the UDK and the data keypair;
- wrap the UDK with the passphrase (Argon2id, as today) **and** with a recovery phrase (§2.3);
- store only the wrapped blobs and the data public key.

The member's own PGP key, if they have one, stays theirs for what it's for: the PGP second factor
at the IdP (they decrypt a challenge with their own gpg, and paste the *answer*, never the key),
and outside mail encrypted to them.

### 2.2 Unlock once per session (Proton's "persisted session")

Today every page asks again. Proton keeps the unlocked key across reloads without either side
alone being able to read it. Ours:
- At unlock, the browser asks the server for a **session key**: 32 random bytes the server makes
  and stores against that session row, returned only to that session's own requests
  (`GET /api/account/session-key`, same-origin, session cookie).
- The browser stores `AES-GCM(session key, UDK)` in `sessionStorage` (this tab, until it closes).
- On the next page, it fetches the session key and decrypts the UDK: no prompt.
- **Signing out, or the session expiring, deletes the session key on the server**, so the stored
  blob becomes useless.
- **Neither half works alone:** the server never sees the UDK or the blob; the browser storage
  alone can't be decrypted.
- An option in Settings, "stay unlocked on this device" (`localStorage` instead, so it survives
  closing the tab), off by default; and "lock now" on every page.

The honest limit stays the one in 00-RESTACK: whoever serves the JavaScript can read anything
the page can. That's unchanged by this, and it's why native clients are the north star.

### 2.3 Recovery: a recovery phrase, not the PGP key

- At setup the browser makes a **second diceware phrase** (or a downloadable recovery file) that
  also wraps the UDK (`udk_recovery_wrapped`). The member keeps it offline.
- **Forgot the passphrase:** enter the recovery phrase, choose a new passphrase. Nothing else
  changes: files and mail stay readable.
- **Lost both:** the data is gone. The admin can restore *account access* (the member-chosen
  recovery methods), never the data. That's what operator-blind means; the setup screen says so
  in plain words, as Proton's does.
- **Changing the passphrase** needs the current one (or the recovery phrase), never a key.

### 2.4 Legacy accounts (UDK wrapped to a PGP key)

Accounts imported from the reference may have a UDK, and older mail, encrypted to their own PGP
key. Opening that once is unavoidable, since only that key can. **Options (Nova's choice, Q1):**
- **(A) A key file, once.** A file picker reads the key in the browser; it's never shown, typed or
  pasted, used once to open the UDK, then dropped. After that, §2.1 applies. Proton's key import
  works this way.
- **(B) Outside the browser.** `n3x unwrap-udk` (or a documented `gpg` command) on the member's
  own computer decrypts the UDK blob and re-wraps it to a one-time setup key the browser shows;
  the private key never touches the browser. Safer, but harder for non-technical members.
- Old mail encrypted to the PGP key stays readable only with that key (in their own mail client
  or gpg); new mail goes to the data key. A one-time "re-encrypt my old mail" in the browser would
  need option A.

**Recommendation:** A, shown only to legacy accounts, with B documented for people who'd rather.

### 2.5 Removed

The "paste your PGP key" panels on the files and mail pages, `keys.mjs`'s paste field, and the
paste-based re-wrap on the account page. Key rotation becomes "new data keypair, re-wrapped
under the UDK", with no old key needed.

## 3. Work, once approved

1. **Schema (C):** `users.udk_recovery_wrapped`, `users.udk_recovery_kdf`; `sessions.client_key`.
2. **Server (C):** `GET /api/account/session-key` (makes it on first request, returns it to that
   session only); the keyless API accepts the recovery wrapper; sign-out and expiry delete the
   session key.
3. **Browser (C, line by line):** `udk.mjs` passphrase-first setup, recovery wrap and unlock, the
   persisted-session store; one shared unlock prompt used by files, mail and office; the paste
   panels removed.
4. **Tests:** server tests for the session-key route (another session can't read it; gone after
   sign-out); browser checks end to end in local test mode (setup, reload without a prompt,
   sign out and the blob is useless, recovery, wrong passphrase).
5. **Legacy path** per Q1.

## 4. Questions for Nova

1. Legacy accounts: **A** (a key file, once) or **B** (outside the browser)? Recommended: A, with B
   documented.
2. Recovery: a **phrase** to write down, a **file** to save, or both offered? Recommended: both,
   the member picks.
3. "Stay unlocked on this device": offer it (off by default), or never?

## 5. As built (2026-11-04)

- **Server:** migration 0015 (`udk_recovery_*`, `udk_verifier`, `sessions.client_key`); the
  keyless API takes the recovery wrapper and, once a verifier is on file, refuses changes without
  it (403); `GET /api/account/session-key` and `POST /api/account/session-key/forget`.
  `/account/udk`, `/api/account/udk`, the re-wrap page, `/login.mjs` and `/rewrap.mjs` are gone.
- **Browser:** `udk.mjs` (setup, unlock, recover, change either phrase, remember, restore, lock),
  `unlock.mjs` (the one prompt, shared by files, mail and the office editor), `keys.mjs` (the
  setup and recovery page at `/mail/keys`).
- **Tests:** `crates/web/tests/keys.rs`; parity scenarios for the removed endpoints dropped and the
  replaced panels normalized.
- **Checked in a browser** (local test mode): setup with its guard rails; a new page opens without
  a prompt; upload, list and trash decrypt; "lock now" makes a saved copy of the stored key
  useless; wrong passphrase refused; recovery phrase sets a new passphrase, the old one stops
  working; "stay unlocked on this device" keeps it in `localStorage` only; mail opens unlocked.
- **Found on the way:** the in-memory test database lost everything after 10 idle minutes
  (sqlx's idle timeout closed its only connection). Fixed in `n3xu5_db::open_memory`.
- **Still JavaScript.** See D-28: the crypto moves to Rust (WebAssembly), and Tor Browser at
  Safest needs a native client.

## 6. Nothing to set up (D-32, Nova, 2026-11-05)

**Nova:** *"udk and platform-default encryption should be seamless, with the option to add
increased or personalized encryption choices to a user's own boon or peril. Proton level UX ease
and familiarity, Signal level privacy."* The default mode stays operator-blind
(PROTECTION-MODES.md), so a server-held default key was never an option.

- **First need of a key:** the browser makes the UDK and data keypair without asking. They're
  wrapped under a random passphrase that's thrown away, so the account looks set up to the server.
- **The device holds them:** the UDK, encrypted under a non-extractable AES key, both in
  IndexedDB (`n3xu5-keys`), per account. This replaces "stay unlocked on this device": signing out
  leaves it in place, because a browser alone has no ciphertext to open without a session.
- **A recovery phrase is a standing offer, never a gate.** "No recovery wrapper on the account" is
  what shows the offer, so no new column was needed.
- **A device without the keys** is the only prompt: the recovery phrase, or a passphrase the
  member chose.
- **A browser that can't keep keys** (often a private window) can't set up silently, or closing it
  would lose everything: there, the recovery phrase is required first.
- **Opt-in, at `/mail/keys`:** a new recovery phrase, your own passphrase, removing keys from this
  browser (offered only once a recovery phrase exists).
- **In-browser decryption is on by default** (migration 0018; new accounts set it).

**The cost, plainly:** until a member saves a recovery phrase, clearing this browser's data loses
their encrypted mail and files for good. Keys are per origin too, so `beta.n3xu5.art` keys don't
reach `n3xu5.art`: anyone using beta needs a saved recovery phrase before the cutover.

**One password (Nova, 2026-11-06, after the human test's 7-1):** the default way onto a new device
is the sign-in password. The browser wraps the UDK under it (Argon2id, `udk_login_wrapped`), asking
for it once: a standing offer on an unlocked page, or required where the browser can't keep keys.
The server checks the password against the account before storing the wrapper, so a typo can't
leave one that nothing opens, and doesn't keep it. `udk_login_for` hashes the `pass_hash` it was made
against: after any password change `login_stale` is true, the old password still opens the keys,
and an unlocked device asks for the new one. Nothing is re-encrypted.

**The cost, plainly (updated 2026-11-07):** the password split (`PASSWORD-SPLIT.md`) keeps the password
off the server when JavaScript is on, but this default still isn't operator-blind: whoever runs the
server serves that JavaScript, and could change it to capture a password and open a member's wrapper. `/mail/keys` and the privacy page say so. Opt-in stays blind: a recovery phrase, then "stop
using my password for this" (refused without a recovery phrase on file). Accounts offered a
recovery phrase instead never get a password wrapper.

**Done 2026-11-07 (D-32's second half):** close that gap the Proton way. The browser splits the password into a
login key and a key-encryption key that never leaves it. That needs JavaScript at sign-in and
a rehash of imported accounts, so it comes after launch.

**Checked in a browser** (local test mode, 2026-11-05): keys made with no prompt; reopened after
the session half was deleted; recovery phrase saved and the offer gone; with the device keys wiped,
the form appears, a wrong phrase is refused, the right one restores them, and later pages ask
nothing. Not covered: a real mail or file through the whole path, or a browser that can't keep keys.
