# Move a site to "Sign in with n3xu5"

This page is a list of steps to move the sign-in of an existing site to OpenID Connect. A person can follow it, and you can also give it to a small AI model. On 2026-11-11, a small model moved MythOS and Forsyth
Zines with it, and the review found no fault in the protocol code.

To give it to a model, copy the part "The steps" into its prompt, and fill in the angle brackets. Then do the review at the end.

## The steps

Move the sign-in of `<repo path>` from `<what it uses now>` to OpenID Connect, with a module that exists and has tests. Do exactly these steps. If something is not clear, stop and
report it.

- Do not commit, push, deploy, run wrangler, or install packages.
- Never print or write real secrets.
- Change only files in `<repo path>`.

1. Read `clients/web/oidc-rp.mjs`, `docs/SSO.md` ("Connect a website") and `clients/web/oidc-rp.test.mjs`. The test file has a provider for tests, with a real ES256 key. Copy that provider into the tests of the site.
2. Copy the module with `cp` to `<repo>/<worker dir>/src/oidc-rp.mjs`. Never change the copy.
3. Read all of `<the site's sign-in file>`. Keep all that is not part of the protocol:
   - the format and the signature of the session cookie
   - the checks of the return path
   - what the app reads back (`/auth/me` or similar)
   - the sign-out, and how the site shows a failure.
4. Make these settings: `OIDC_ISSUER` (default `https://sso.n3xu5.art`), `OIDC_CLIENT_ID` (`<id>`), and a secret `<PREFIX>_OIDC_SECRET` in place of the old shared secret. Keep the key of the cookie.
5. **Start a sign-in** with `begin({ issuer, clientId, redirectUri: <origin>/<callback path>, scope: 'openid profile groups' })`.
   - Keep `pending` (state, nonce, verifier) and the return path in the state cookie, as `<body>.<sig>`. The body is base64url of JSON. The sig is the existing HMAC of the site, with the key of its cookie.
   - The cookie is valid for 300 seconds, with `Secure; HttpOnly; SameSite=Lax; Path=/`.
6. **Take the callback.** First check the HMAC of the state cookie in constant time. The module exports `same` for this. Then call
   `finish({ issuer, clientId, clientSecret, redirectUri, params: url.searchParams, pending })`.
   - If there is no cookie, or the cookie is bad, or the `OidcError` is `state_mismatch`, answer `400 'sso state mismatch — start again'`.
   - For all other failures, a **site that works when a person is signed out** goes back to that: `303 /?auth=failed`.
   - For all other failures, a **gate** answers `403 'sign-in failed — start again'`. It never shows what it guards.
   - Never show the text of the error to the visitor.
7. **Read the claims.** The key of the session is `claims.sub`. The handle is `claims.preferred_username`, the role is `claims.n3xu5_role`, and the grants are `claims.groups` (an array). A gate that needs a grant
   checks `Array.isArray(claims.groups) && claims.groups.includes('<grant>')`. If this is false, it answers `403`.
8. If a gate has no cookie key or no client secret, it answers `503`, and shows nothing that it guards. If the site cannot reach the provider at the start, a gate answers `503`. A site with an optional sign-in continues with
   the person signed out.
9. **Write tests** that run with plain `node <dir>/test.mjs`, and exit with 1 on any failure. Replace the global `fetch` with the provider for tests, and call `_forget()` between the cases. Test these things:
   - the redirect has `response_type=code`, `code_challenge_method=S256` and the exact callback, and sets the state cookie
   - a good callback makes a session
   - a token with the signature of another key makes no session
   - a state cookie that somebody changed gets 400
   - the secret goes only to the token endpoint
   - each rule from steps 6 to 8 that applies.
10. **Write the steps for the operator** in the README of the worker, with numbers:
    - register the client: `n3x oidc client add --db <database> --id <id> --label "<label>" --redirect <callback URL>`, and `--require-scope <grant>` for a gate. It prints the secret one time
    - set the secret (`wrangler secret put`)
    - deploy in the weekly window
    - then delete the old secret.

    Also write that you registered and deployed nothing.

**Report:** the files that you changed, the summary line of the tests, word for word, and `cmp` of the copied module with the original. Also report what these steps do not cover, and what you did not check.

## Review the result

Another person or a stronger model does this.

1. Run `cmp` on the copied module yourself. Run the tests yourself.
2. Read the code that handles requests from top to bottom. Look only for these four things:
   - the site shows nothing that it guards before it checks the session
   - each failure of the callback ends in 400, 403, or the site as a signed-out person sees it
   - the code checks the state cookie before it calls `finish`
   - no secret and no text of an error goes into an address or a page.
3. Find out if the repository deploys itself after a push (Workers Builds). Its deploy notes say so. If it does, push only to `gitea` until the deploy window.
4. Find out if the GitHub repository is public before you push working notes to it: `gh repo view --json visibility`.
