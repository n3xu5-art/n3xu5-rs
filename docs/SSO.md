# Sign in with n3xu5 (SSO)

**The short version:** n3xu5 has **one** identity provider, **`https://sso.n3xu5.art`**. Every
app that wants n3xu5 accounts, whether a website, a native app or a game, uses standard
**OpenID Connect** (authorization code flow + PKCE S256) against it. **Never build your own
login form for n3xu5 accounts.** A password is only ever typed on `sso.n3xu5.art`.

> **Status, 2026-10-25: planned, not live.** `sso.n3xu5.art` arrives with the Rust restack
> (task RS-35, cutover after New Year 2027). Until then the live provider is the old JS one at
> `https://n3xu5.art/oidc/*` (issuer `https://n3xu5.art`). **Build against the discovery
> document, not hardcoded URLs**, and the move becomes a config change.

## Where things are

| | Today (live, Cloudflare JS) | After cutover (Rust, `n3xu5d`) |
|---|---|---|
| Issuer | `https://n3xu5.art` | `https://sso.n3xu5.art` |
| Discovery | `https://n3xu5.art/.well-known/openid-configuration` | `https://sso.n3xu5.art/.well-known/openid-configuration` |
| Authorize | `/oidc/authorize` | `/oidc/authorize` (same paths, new host) |
| Token | `/oidc/token` | `/oidc/token` |
| Userinfo | `/oidc/userinfo` | `/oidc/userinfo` |
| Keys (JWKS) | `/oidc/jwks.json` | `/oidc/jwks.json` |
| Old ticket SSO (`/sso/authorize`, `/sso/verify`) | works, **deprecated** | **retired** (decision D-17); don't start new code on it |

`WebDev/n3xu5/workers/SSO.md` documents that old ticket scheme. It's kept for history, and
that repo is now the frozen reference for the port, so it isn't updated. **This file is the
current answer.**

## What the user sees

1. Your app sends them to `sso.n3xu5.art`, by a full-page redirect (always works, including
   no-JS / Tor Browser at Safest) or in a **popup** if your page runs JavaScript (like Google
   or Microsoft sign-in).
2. They sign in there: password, then a second factor if they've set one up: a passkey,
   an authenticator-app code, an email code, a recovery code, or (for those who want it) a PGP
   challenge. Crew and admins must have one; for everyone else it's optional.
3. They come back to your app, signed in. Signing out at `sso.n3xu5.art` signs them out of
   every app (back-channel logout, planned).
4. **Encrypted data is unlocked in your app, not at SSO.** If your app decrypts member data in
   the browser, the passphrase "unlock" prompt is yours, and the key never leaves your
   origin (D-15).

## n3xu5's own sites

The co-op's own apps sign in the same way (RS-22g, in `n3xu5d`): every app's `…/login` on
`n3xu5.art` redirects to `sso.n3xu5.art`, and `https://n3xu5.art/auth/callback` turns the code
into that origin's own host-only session. No n3xu5 site takes a password anymore. Signing out
of an app ends that origin's session only. Signing out at `sso.n3xu5.art` ends the IdP
session, but **not yet** the app sessions: that needs back-channel logout (planned, RS-35).

## Integrating a website

1. **Register a client.** You get a `client_id` and a `client_secret`. You give the **exact**
   redirect URI(s) (no wildcards, no prefix matching), a label shown on the consent screen, and
   optionally a required scope (e.g. `crew:git`, to admit only members holding that grant).
   - Today: Nova runs `node workers/auth/scripts/oidc-client.mjs <id> "<label>" <redirect_uri>
     [--scope <grant>]` in `WebDev/n3xu5`. It prints the secret once and writes SQL for D1.
   - After cutover: `n3x oidc client register` (planned, RS-35).
2. **Send the user to authorize:** `GET {authorization_endpoint}?response_type=code`
   `&client_id=…&redirect_uri=…&scope=openid profile email&state=…&nonce=…`
   `&code_challenge=…&code_challenge_method=S256`. PKCE **S256 is required**; `plain` is
   refused, and only clients registered `pkce_optional` may omit it.
3. **Handle the callback** (`?code=…&state=…&iss=…`): check `state` and `iss`, then within
   **60 seconds** `POST {token_endpoint}` (form-encoded) with `grant_type=authorization_code`,
   `code`, `redirect_uri`, `code_verifier`, and your client credentials (HTTP Basic or
   `client_id`+`client_secret` in the form). Codes are **single-use, even when redemption
   fails**.
4. **Verify the ID token:** ES256 against the JWKS, `iss` = the issuer, `aud` = your
   `client_id`, your `nonce`, not expired (ID tokens live 10 minutes).
5. **Start your own session** with your own cookie: **host-only, no `Domain=` attribute.**
   `*.n3xu5.art` serves pages written by members, so a cookie scoped to `.n3xu5.art` would be
   readable by all of them.
6. **Never** embed the sign-in page in an iframe (it sends `frame-ancestors 'none'`, and
   browsers block third-party cookies there anyway).

### Popup mode (optional, needs JS on your page)

Open the same authorize URL with `window.open(url, 'n3xu5-sso', 'popup,width=480,height=640')`,
using your **own** callback page as the `redirect_uri`. That page, running on your origin,
sends the result to the opener and closes. The opener must check `event.origin === location.origin`
and the `state`. If the popup is blocked, fall back to a full redirect.

## Native apps and games

The live JS provider **always requires a client secret**, which an installed app or game can't
keep secret, so there's no correct native flow there today. Don't ship a secret inside a
binary. **The Rust provider supports public clients** (built and tested in RS-35 core, live at
cutover):

- Register the client as **public**. It has no secret, and the token request sends `client_id`
  with no `client_secret` (`token_endpoint_auth_method` `none`).
- Open the **system browser** (not a webview) at the authorize URL with PKCE S256 (always
  required for public clients) and a **loopback redirect**. Register
  `http://127.0.0.1/callback` (or `http://[::1]/…`) **without a port**; at run time, listen on
  any free port and send `http://127.0.0.1:<port>/callback`, which matches it (RFC 8252 §7.3).
  `localhost` doesn't match. Use the IP literal.
- Redeem the code with the PKCE verifier and no secret.
- **Device authorization grant** (RFC 8628) is still only a candidate, for consoles, TVs and
  full-screen games.

If you're building a native client now, build the loopback flow and keep the issuer
configurable.

## Scopes and claims

| Scope | Claims |
|---|---|
| `openid` (required) | `sub`: the member's numeric id as a string. **Key on `sub`, never on the handle**; handles can be renamed |
| `profile` | `preferred_username`, `name` (the handle), `n3xu5_role` (`user` · `crew` · `admin`) |
| `email` | `email`, `email_verified` (`false` = a derived address with no mailbox behind it yet) |
| `groups` | `groups`: the role, then every grant the member holds |

ID tokens from the Rust provider also carry `auth_time` and **`amr`** (RFC 8176). It is `pwd`,
plus `mfa` when a second factor was used, plus `otp` (authenticator app) or `swk` (PGP key).
Use it if your app needs to know a second factor was used. Clients that aren't
first-party get a consent page naming them and their `redirect_uri` on every authorization
(nothing is remembered yet).

Access tokens last an hour, with no refresh tokens. Get a new code when the token expires.

**Asking for a fresh sign-in:** add `prompt=login` (always sign in again) or `max_age=<seconds>`
(sign in again if the last sign-in is older) to the authorize request. Check the ID token's
`auth_time` before a sensitive action. n3xu5's own account page does this for handle and key
changes. Members change their password only at `https://sso.n3xu5.art/password`.

## Where it's specified

- Decision and consequences: `tasks/00-RESTACK.md` § "Identity lives at `sso.n3xu5.art`".
- Work: `tasks/TASKS.md` RS-22 (login, 2FA) and RS-35 (the OIDC provider).
- Every route as it exists today: `docs/ROUTES.md` (filter for `/oidc/`).
- Wire types for clients in Rust: `crates/api/src/federation.rs`.
