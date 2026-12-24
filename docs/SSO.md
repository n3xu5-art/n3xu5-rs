# Sign in with n3xu5 (SSO)

**The short version:** n3xu5 has **one** identity provider, **`https://sso.n3xu5.art`**. Every
app that wants n3xu5 accounts, whether a website, a native app or a game, uses standard
**OpenID Connect** (authorization code flow + PKCE S256) against it. **Never build your own
login form for n3xu5 accounts.** A password is only ever typed on `sso.n3xu5.art`.

> **Status, 2026-11-11: live.** `sso.n3xu5.art` has been the provider since the cutover on
> 2026-11-06 (`n3xu5d`). The old JavaScript provider at `https://n3xu5.art/oidc/*` and the ticket
> scheme (`/sso/authorize`, `/sso/verify`) are gone with the old site: anything still built on
> them can't sign anyone in. **Build against the discovery document, not hardcoded URLs.**
> **Since 2026-12-16** (`9fa86c4`, migration `0036`): refresh tokens for clients registered with
> them, and the code for signing in through another provider (RS-126 to RS-128). No provider is
> configured yet (RS-129), so members see no provider sign-in.

## Where things are

| | |
|---|---|
| Issuer | `https://sso.n3xu5.art` |
| Discovery | `https://sso.n3xu5.art/.well-known/openid-configuration` |
| Authorize, token, userinfo, keys | `/oidc/authorize`, `/oidc/token`, `/oidc/userinfo`, `/oidc/jwks.json` |
| A ready-made client for websites | `clients/web/oidc-rp.mjs` (JavaScript) or `crates/oidc-rp` (Rust), in this repo (below) |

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

**The short way:** copy `clients/web/oidc-rp.mjs` into your server-side code (a Cloudflare Worker,
Node 20+, Deno, Bun; it needs only `fetch` and WebCrypto). `begin()` gives you the URL to send the
member to and three values to keep in a signed, HttpOnly cookie; `finish()` takes the callback's
query and returns the verified claims, or throws an `OidcError` with a stable `code`. It does
steps 2 to 4 below, and it's tested against this server's real tokens
(`crates/web/tests/oidc.rs`) and against forged ones (`clients/web/oidc-rp.test.mjs`). Don't edit
your copy: fix it here and copy it again. MythOS and Forsyth Zines use it. Steps 1, 5 and 6 are
still yours.

**In Rust:** `crates/oidc-rp` (`n3xu5-oidc-rp`) does the same checks in the same order with the same
refusal codes. With the `http` feature, `Rp::begin` and `Rp::finish` match `begin()` and `finish()`;
without it you get the checks alone (`Pending`, `Discovery::authorize_url`, `check_callback`,
`verify_id_token`), which is how n3xu5d's own sites use it (`crates/web/src/rp.rs`). Its tests
(`tests/flow.rs`) run the JavaScript module's cases against a stand-in provider with a real key.


1. **Register a client.** You get a `client_id` and a `client_secret`. You give the **exact**
   redirect URI(s) (no wildcards, no prefix matching), a label shown on the consent screen, and
   optionally a required scope (e.g. `crew:git`, to admit only members holding that grant).
   - Nova runs, on the server: `n3x oidc client add --db <database> --id <id> --label "<label>"
     --redirect <uri> [--require-scope <grant>] [--public] [--first-party] [--pkce-optional]`.
     It prints the secret once. `--pkce-optional` is for a confidential client that sends no
     PKCE (Gitea does not); a `--public` client can't have it.
   - To change a registered client: `n3x oidc client set --db <database> --id <id>
     [--pkce-optional true|false] [--rotate-secret]`. `--rotate-secret` prints a new secret once
     and the old one stops working at once, so have the client's config open to paste it in. A
     public client refuses both `--pkce-optional true` and `--rotate-secret`. Never edit
     `sso_clients` by hand (Gitea's fix on 2026-11-20 had to, before this existed).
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

An installed app or game can't keep a secret, so don't ship one inside a binary. The provider
supports **public clients** (RS-35; `n3x me` and the desktop app sign in this way):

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
| `site:<id>` | No claims. The access token reaches that one member site's API, with the member's role on it (`MEMBER-SITES.md` §4). Only the `webcraft` client may ask, at most one site scope per request, and only for a site the member is on |
| `site:pick` | As `site:<id>`, with the site chosen (or a new one made) on a page at the authorize step. The token response's `scope` names the `site:<id>` chosen |

ID tokens from the Rust provider also carry `auth_time` and **`amr`** (RFC 8176). It is `pwd`,
plus `mfa` when a second factor was used, plus `otp` (authenticator app) or `swk` (PGP key).
Use it if your app needs to know a second factor was used. Clients that aren't
first-party get a consent page naming them and their `redirect_uri` on every authorization
(nothing is remembered yet).

Access tokens last an hour. Get a new code when the token expires, unless your client was
registered with refresh tokens (`n3x oidc client add --refresh`, live since 2026-12-16): those
last 30 days and each one works once. (Was: no refresh tokens.)

**Asking for a fresh sign-in:** add `prompt=login` (always sign in again) or `max_age=<seconds>`
(sign in again if the last sign-in is older) to the authorize request. Check the ID token's
`auth_time` before a sensitive action. n3xu5's own account page does this for handle and key
changes. Members change their password only at `https://sso.n3xu5.art/password`.

## Where it's specified

- Decision and consequences: `tasks/00-RESTACK.md` § "Identity lives at `sso.n3xu5.art`".
- Work: `tasks/TASKS.md` RS-22 (login, 2FA) and RS-35 (the OIDC provider).
- Every route as it exists today: `docs/ROUTES.md` (filter for `/oidc/`).
- Wire types for clients in Rust: `crates/api/src/federation.rs`.
