# The native client and the tools after it

Decided 2026-11-07 (Nova). Covers the native client (PLAN 4.2, D-28), then a password manager, an
authenticator and crypto wallets.

## The rule all of this rests on

Password unlock is the default, and the sign-in password reaches the IdP in the clear
(`docs/design/KEYS.md`). So anything wrapped by the default unlock is **not operator-blind**: a
compromised server could capture a password and open it. That's an acceptable default for
mail and files. It isn't for a password vault, and never for wallet keys.

**So the first job after the core is the password split:** the client derives two values from the password, one
to sign in and one to unlock, and the server only ever sees the first (Proton's approach, already
named as the post-launch fix in KEYS.md). Every tool below is safer for it, and it costs members
nothing in ease of use. It needs the same code in browsers and native, which is step 1.

## Order of work

| Step | What | Why here |
|---|---|---|
| 1 | `crates/client`: the Rust core, no UI | Everything else stands on it |
| 2 | The password split, in the core and in browsers | Makes the vault honest |
| 3 | `n3x` as a client: sign in, list and fetch files, read mail | Proves interop with no UI to build |
| 4 | Desktop app | The full path for Tor Browser at Safest (D-28) |
| 5 | Vault: passwords, then authenticator codes | Reuses the core; desktop first |
| 6 | Android through uniffi | One core, a thin shell |
| 7 | Wallets, watch-only first | Last: the highest stakes |

## 1. `crates/client`

Compiles for native and wasm32, so PLAN 4.1 (browser crypto in Rust) uses the same code.

- **Sign-in:** a public OIDC client with PKCE, through the system browser, using the existing
  IdP. No password is typed into the app, which keeps passkeys and second factors working.
- **Unlock:** the same KDFs and wrappers as `static/js/udk.mjs`. Test vectors come from the
  browser code, so a key made in either one opens in the other.
- **Data:** file and mail decryption on `n3xu5-pgp`, against `crates/api`.
- **Keys at rest:** the OS keychain (Secret Service, Keychain, Android Keystore), never a file.

## 4. Desktop app

Files, mail, calendar and the forum, decrypting locally. The app ships as a signed release, so a
compromised server can't swap its code, which is the real gain over a web page.

**Since 2026-12-30:** what a new member meets, the order of work, and the change of toolkit to `egui` are in
`DESKTOP.md`.

**Toolkit (until D-2 there):** `iced`, on its software renderer so no GPU drivers are needed. It's all Rust, as D-28
asks, and it suits forms and lists. `crates/member` holds what the app and `n3x me` share, and the
session and unlock go in the OS keychain.

**The forum tab (RS-132, decided 2026-12-03 by C).** The forum is Lemmy (D-30): Lemmy 1.0 (beta.2 live)
behind our lemmy-ui-leptos, at `forum.n3xu5.art`. The app talks to **Lemmy's own API**, not to `/board`
(the reference's forum, which retires with it): one way to reach the forum, and any Lemmy client works
the same. Today Caddy sends only the UI, so Lemmy's API (`/api/v4/…`) isn't reachable from outside.
In order:
1. **Now:** the Forum tab is a short page and an "Open the forum" button (the system browser), like
   the sign-in flow. No API.
2. **A window (production, Nova's go):** Caddy routes `/api/v4/*` on `forum.n3xu5.art` to Lemmy, with
   Lemmy's own rate limits on. Checked first on a copy: what the anonymous API exposes (it must not
   list members' emails or anything the UI hides).
3. **Then:** the tab reads communities and posts anonymously; posting and replying wait for Lemmy
   1.0's OIDC sign-in with n3xu5 (the same `sso.n3xu5.art` provider), so the app never holds a Lemmy
   password.

## 5. Vault and authenticator

**Build or adopt?** D-24 says upstream first, and Vaultwarden is a Rust server with mature clients.
It keeps its own master password, though, so members would have a second secret, which goes
against one password (Nova, 11-06). Its clients are also not all Rust.

**Decided: our own small vault** on the existing data key: items encrypted on the client,
synced as opaque blobs, with import from Bitwarden's export. Autofill stays out of the first
version. Browser extensions and mobile autofill are most of the work in any password manager.

**Authenticator:** TOTP codes as a vault item type. Keeping a password and its second factor in
one vault weakens 2FA, so offer a separate opt-in section with its own unlock. Being a passkey
provider comes later.

## 7. Wallets

- **Never custody.** n3xu5 doesn't hold, transmit or exchange members' coins, and offers no
  swaps. Holding funds for others brings money-transmission law; that needs a lawyer before
  anything changes.
- **Keys stay on the device by default.** A wallet seed gets its own secret and is never wrapped
  by the password unlock, the recovery phrase or the data key.
- **Order:** Bitcoin first. Watch-only balances (public addresses, no keys at stake), then signing
  on desktop, then hardware wallets. Audit before any signing code ships.
- **Later, cloud storage for wallet keys (Nova, 11-07).** Members should eventually be able to store
  and retrieve their keys easily through n3xu5. That comes well after signing, as an extremely
  locked-down opt-in: encrypted on the device under a separate secret, so the server only ever
  holds a blob it can't open, with its own audit first. Whether storing such blobs counts as
  custody is a question for a lawyer before it ships.
- **No financial advice** in the product: no prices nudging trades, no recommendations.

BTCPay for paid upgrades (PLAN 2.9) is separate: the co-op receiving payments, not members'
wallets.

## Decisions (Nova, 2026-11-07)

1. The password split comes first.
2. The desktop toolkit is `iced`.
3. The vault is our own, with Bitwarden import and no autofill at first.
4. Wallets start with Bitcoin, watch-only. Cloud storage of keys comes later, as above.
5. The Android member app is new. C2-Panel stays separate, as Nova's operator tool.
