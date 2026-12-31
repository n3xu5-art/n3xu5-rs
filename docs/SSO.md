# Sign in with n3xu5

This page is for people who build a site, an app or a game, and want members to sign in with their n3xu5 account.

- n3xu5 has **one** identity provider: **`https://sso.n3xu5.art`**. It uses standard **OpenID Connect** (authorization code flow, with PKCE S256).
- **Never make your own login form for n3xu5 accounts.** A member types the password only on `sso.n3xu5.art`.
- Read the addresses from the discovery document. Do not write them into your code.

| | |
|---|---|
| Issuer | `https://sso.n3xu5.art` |
| Discovery | `https://sso.n3xu5.art/.well-known/openid-configuration` |
| Authorize, token, userinfo, keys | `/oidc/authorize`, `/oidc/token`, `/oidc/userinfo`, `/oidc/jwks.json` |
| A client for websites that is ready to use | `clients/web/oidc-rp.mjs` (JavaScript) or `crates/oidc-rp` (Rust), in this repository |

The provider is live since 2026-11-06. The old provider at `https://n3xu5.art/oidc/*` and the old tickets (`/sso/authorize`, `/sso/verify`) do not exist
now. If you find a document that describes them, do not use it.

## What the member sees

1. Your app sends the member to `sso.n3xu5.art`. A redirect of the full page always works, also with no JavaScript. If your page runs JavaScript, you can
   use a popup.
2. The member signs in there with the password. If the member has a second factor, the page asks for it. This is a passkey, a code from an authenticator
   app, a code by email, a recovery code or a PGP challenge. Crew and admins must have a second factor. For all others it is optional.
3. The member comes back to your app, signed in.

**To sign out:** when a member signs out of an app, only the session of that app ends. When a member signs out at `sso.n3xu5.art`, the session there ends, but
the sessions of the apps do not end yet. This needs back-channel logout, which is planned (RS-35).

**Encrypted data:** if your app decrypts the data of a member in the browser, your app asks for the passphrase. The key never leaves your origin (D-15).

## Connect a website

Use one of our two clients. They do steps 2 to 4 below. You do steps 1, 5 and 6.

- **JavaScript:** copy `clients/web/oidc-rp.mjs` into the code of your server (a Cloudflare Worker, Node 20 or newer, Deno or Bun). It needs only `fetch` and
  WebCrypto. Do not change your copy. If it has a fault, correct it here, and copy it again.
  - `begin()` gives you the address for the member, and three values. Keep the values in a signed, HttpOnly cookie.
  - `finish()` takes the query of the callback. It returns the claims after it checks them, or throws an `OidcError` with a fixed `code`.
- **Rust:** `crates/oidc-rp` (`n3xu5-oidc-rp`) makes the same checks, in the same order, with the same codes. With the feature `http`, use `Rp::begin` and
  `Rp::finish`. Without it, you get only the checks: `Pending`, `Discovery::authorize_url`, `check_callback` and `verify_id_token`.

The tests are in `crates/web/tests/oidc.rs`, `clients/web/oidc-rp.test.mjs` and `crates/oidc-rp/tests/flow.rs`. They also try forged tokens.

### The steps

1. **Get a client.** Tell the operator of n3xu5:
   - the exact redirect addresses. The server does not accept wildcards or a part of an address
   - a label, which the member sees on the consent page
   - a necessary grant, if only some members can sign in, for example `crew:git`. Admins do not need the grant. Crew do not need a grant that starts with `crew:`.

   You get a `client_id` and a `client_secret`.
2. **Send the member to the authorize address:** `GET {authorization_endpoint}?response_type=code`
   `&client_id=…&redirect_uri=…&scope=openid profile email&state=…&nonce=…`
   `&code_challenge=…&code_challenge_method=S256`. PKCE **S256 is necessary**, and the server refuses `plain`. Only a client with `pkce_optional` can leave
   out PKCE.
3. **Take the callback** (`?code=…&state=…&iss=…`). Check `state` and `iss`. Then send `POST {token_endpoint}` within **60 seconds**, as a form, with
   `grant_type=authorization_code`, `code`, `redirect_uri` and `code_verifier`. Add your client credentials with HTTP Basic, or as `client_id` and
   `client_secret` in the form. Each code works **one time only, also when the request fails**.
4. **Check the ID token:**
   - the ES256 signature, with a key from the JWKS
   - `iss` = the issuer
   - `aud` = your `client_id`
   - `nonce` = your value
   - `exp`. If this time is in the past, refuse the token. An ID token is valid for 10 minutes.
5. **Start your own session,** with your own cookie. **Give the cookie no `Domain=`.** Members write pages on `*.n3xu5.art`, and all of these pages can read a
   cookie for `.n3xu5.art`.
6. **Never** put the sign-in page in an iframe. It sends `frame-ancestors 'none'`.

### With a popup

This is optional, and needs JavaScript on your page.

1. Open the same address with `window.open(url, 'n3xu5-sso', 'popup,width=480,height=640')`. Use your **own** callback page as the `redirect_uri`.
2. The callback page sends the result to the page that opened it, and closes.
3. The page that opened it must check `event.origin === location.origin`, and the `state`.
4. If the browser blocks the popup, use a redirect of the full page.

## For the operator: register a client

Do this on the server:

```bash
n3x oidc client add --db <database> --id <id> --label "<label>" --redirect <address>
```

The command prints the secret one time only.

| Option | What it does |
|---|---|
| `--redirect <address>` | An exact redirect address. You can give more than one |
| `--require-scope <grant>` | Only members with this grant can sign in. Admins can always sign in. Crew can sign in for each grant that starts with `crew:` |
| `--public` | A client with no secret, for a native app or a game |
| `--first-party` | A site of n3xu5 itself. It shows no consent page |
| `--pkce-optional` | For a client with a secret that sends no PKCE, such as Gitea. Not possible with `--public` |
| `--scope <scope>` | One more scope that the client can ask for. `calendar` lets it read, change and delete events. `inbox` lets it read the role mail, for an admin only |
| `--refresh` | The client gets refresh tokens |

To change a client:

```bash
n3x oidc client set --db <database> --id <id> [--pkce-optional true|false] [--rotate-secret]
```

`--rotate-secret` prints a new secret one time, and the old one stops immediately. So open the settings of the client first, and paste the new secret there. A public client
refuses `--rotate-secret` and `--pkce-optional true`. Never change a row of the table `sso_clients` by hand. To remove a client, delete its full row. No command does this yet.

## Native apps and games

An installed app or game cannot keep a secret. So never put a secret in a program. Use a **public client**. `n3x me` and the desktop app sign in this way.

1. Get a client with `--public`. It has no secret. The token request sends `client_id`, and no `client_secret`.
2. Use the redirect address `http://127.0.0.1/callback` (or `http://[::1]/…`), and register it **without a port**. The name `localhost` does not work.
3. When the member signs in, listen on any free port. Send `http://127.0.0.1:<port>/callback` as the redirect address (RFC 8252 §7.3).
4. Open the authorize address in the **browser of the system**, and not in a webview. PKCE S256 is always necessary.
5. Exchange the code with the PKCE verifier, and no secret.

Make the issuer a setting of your app. Device authorization (RFC 8628), for consoles, TVs and games on the full screen, does not exist yet.

## Scopes and claims

| Scope | Claims |
|---|---|
| `openid` (necessary) | `sub`: the number of the member, as a string. **Use `sub` as your key, and never the handle.** A handle can change |
| `profile` | `preferred_username`, `name` (the handle), `n3xu5_role` (`user` · `crew` · `admin`) |
| `email` | `email`, `email_verified`. `false` is an address that n3xu5 made from the handle, with no mailbox yet |
| `groups` | `groups`: the role, and then each grant of the member |
| `site:<id>` | No claims. The access token opens the API of that one member site, with the role of the member on it (`MEMBER-SITES.md` §4). Only the client `webcraft` can ask for it. It can ask for one site in each request, and only for a site that the member is on |
| `site:pick` | The same as `site:<id>`, but the member chooses the site, or makes a new one, on a page. `scope` in the answer names the `site:<id>` |

An ID token also has `auth_time` and **`amr`** (RFC 8176):

| Value in `amr` | Meaning |
|---|---|
| `pwd` or `fed` | The first step: the password, or an account of another provider |
| `mfa` | The member used a second factor |
| `otp`, `swk`, `hwk` | Which one: an authenticator app, a PGP key, a passkey |

To know if the member used a second factor, look for `mfa`. A code by email and a recovery code give only `mfa`. A second factor at another provider does not count.

A client that is not one of n3xu5's own gets a consent page each time. The page shows its label and its `redirect_uri`. n3xu5 does not remember the answer.

## Tokens and a new sign-in

- An access token is valid for one hour. After that, get a new code.
- If your client has `--refresh`, it also gets refresh tokens. Each one is valid for 30 days, and works one time.
- All tokens of a member stop at a new password, at a recovery, and when an admin signs the member out everywhere. A token also
  stops when the member loses the grant that your client requires, or when the client is removed.
- To ask for a new sign-in, add `prompt=login` to the authorize request. With `max_age=<seconds>`, the member signs in again only if the last sign-in is older. Check `auth_time` in the ID
  token before an important action.
- Members change their password only at `https://sso.n3xu5.art/password`.

## More information

- The decision: `tasks/00-RESTACK.md`, "Identity lives at `sso.n3xu5.art`".
- The work: `tasks/TASKS.md`, RS-22 (sign-in, second factor), RS-35 (this provider), and RS-126 to RS-129 (sign-in through another provider, which has no provider yet).
- All routes: `docs/ROUTES.md`. Look for `/oidc/`.
- The types for clients in Rust: `crates/api/src/federation.rs`.
- To move a site from an older sign-in: `clients/web/PORTING.md`.
