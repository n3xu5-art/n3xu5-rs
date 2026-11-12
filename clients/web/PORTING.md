# Moving a site onto "Sign in with n3xu5" (a spec to hand to a cheap model)

Used on 2026-11-11 for MythOS and Forsyth Zines: a Haiku subagent did both from this spec in four
minutes, and the review found nothing wrong in the protocol code. Copy the section below into the
agent's prompt, fill in the angle brackets, and review as the last section says.

## The spec

Port `<repo path>`'s sign-in from `<what it uses now>` to OpenID Connect, using an existing, tested
module. Do exactly what's specified; where something is unclear, stop and report. Never commit,
push, deploy, run wrangler, or install packages. Never print or write real secrets. Only edit files
inside `<repo path>`.

1. Read `clients/web/oidc-rp.mjs`, `clients/web/oidc-rp.test.mjs` (it has a stand-in provider with
   a real ES256 key: copy it into the site's tests) and `docs/SSO.md` ("Integrating a website").
2. Copy the module byte for byte (`cp`) to `<repo>/<worker dir>/src/oidc-rp.mjs`. Never edit the copy.
3. Read `<the site's sign-in file>` fully. Keep everything that isn't the protocol: session cookie
   format and signing, return-path checks, what the app reads back (`/auth/me` or equivalent),
   sign-out, and how failure is shown.
4. Config: `OIDC_ISSUER` (default `https://sso.n3xu5.art`), `OIDC_CLIENT_ID` (`<id>`), a secret
   `<PREFIX>_OIDC_SECRET` replacing the old shared secret. The cookie key stays.
5. Starting a sign-in: `begin({ issuer, clientId, redirectUri: <origin>/<callback path>, scope:
   'openid profile groups' })`. Keep `pending` (state, nonce, verifier) and any return path in the
   state cookie as `<body>.<sig>`: body = base64url of JSON, sig = the site's existing HMAC with its
   cookie key. 300 seconds, `Secure; HttpOnly; SameSite=Lax; Path=/`.
6. The callback: verify the state cookie's HMAC in constant time (the module exports `same`), then
   `finish({ issuer, clientId, clientSecret, redirectUri, params: url.searchParams, pending })`.
   - cookie missing or bad, or `OidcError` `state_mismatch`: `400 'sso state mismatch — start again'`;
   - any other failure: **a site that works signed out** falls back to it (`303 /?auth=failed`);
     **a gate** answers `403 'sign-in failed — start again'` and never serves what it guards. Never
     show the error's text to the visitor.
7. From the claims: key the session on `claims.sub`; handle = `claims.preferred_username`; role =
   `claims.n3xu5_role`; grants = `claims.groups` (an array). A gate that needs a grant requires
   `Array.isArray(claims.groups) && claims.groups.includes('<grant>')`, else `403`.
8. A gate with no cookie key or no client secret configured answers `503` and serves nothing guarded.
   If the provider can't be reached when starting: an optional sign-in falls back to signed out; a
   gate answers `503`.
9. Tests, plain `node <dir>/test.mjs`, exit 1 on any failure, stubbing global `fetch` with the
   stand-in provider (call `_forget()` between cases): the redirect carries `response_type=code`,
   `code_challenge_method=S256`, the exact callback and sets the state cookie; a good callback makes
   a session; a token signed by another key doesn't; a tampered state cookie gets 400; the secret
   goes only to the token endpoint; and each rule in 6 to 8 that applies.
10. In the worker's README, numbered steps for Nova: register the client (`n3x oidc client add --db
    <database> --id <id> --label "<label>" --redirect <callback URL>` plus `--require-scope <grant>`
    for a gate; it prints the secret once), set the secret (`wrangler secret put`), deploy in the
    weekly window, delete the old secret after. Say that nothing was registered or deployed.

Report: files changed, the test summary line verbatim, `cmp` of the copied module against the
canonical one, anything the spec didn't cover, anything not verified.

## Reviewing the result (Sonnet or better; ten minutes)

- `cmp` the copied module yourself. Run the tests yourself.
- Read the request handler top to bottom for these four things only: nothing guarded is served
  before the session check; every failure path of the callback ends in 400, 403 or the signed-out
  fallback; the state cookie is verified before `finish`; no secret or error text reaches a URL or a
  page.
- Check whether the repo deploys itself on a push (Workers Builds: look for it in the repo's deploy
  notes). If it does, push to `gitea` only until the deploy window.
- Check whether the GitHub repo is public before pushing working notes to it (`gh repo view --json visibility`).
