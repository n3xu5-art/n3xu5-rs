# Signing in through an upstream provider (D-49)

**Decided 2026-12-02 by C** (the strongest model), under AGENTS.md rule 16: the engineering is
the agents' to settle. D-49 (Nova, 11-20) set the aim: *"n3xu5 should accept most verifiable
sign in methods. We're one solution, not the cops."* This note settles what D-49 left to C:
account linking, what an upstream provider learns, recovery, and which providers come first.

**Nova's parts** are the real-world ones (§11): registering n3xu5 as an app with each provider
(her accounts), and the go for each production step in a Wednesday window.
**Status (2026-12-23):** RS-125 to RS-128 are built and deployed (RS-125 on 2026-12-02, RS-126 to
RS-128 on 2026-12-16, `9fa86c4`). No provider is configured yet (RS-129, prepared in #68), so
members see no provider sign-in. (Was: nothing here is live.)

Read with `docs/SSO.md` (the IdP's own flows), `KEYS.md` §6 (keys made silently, one password),
`PASSWORD-SPLIT.md`, `PROTECTION-MODES.md` and `MEMBER-SITES.md` §4 and §9.

## 1. What this is, and isn't

- **`sso.n3xu5.art` stays the one identity provider** every relying party talks OpenID Connect to.
  An upstream provider is one more way to prove *to sso* who you are. What it makes is an ordinary
  IdP session, so n3xu5's sites, WebCraft and the games see no difference except the ID token's
  `amr` (§4).
- **n3xu5's own methods are always offered first** and never need an upstream account, so
  anonymous use stays possible. No upstream account is ever required.
- **It never takes anything from upstream but a stable identifier.** No email, no name, no
  username, no avatar. Accounts still hold no personal data (the `users` table has no email
  column on purpose).
- **It never links accounts by itself.** Matching on an email address is the classic takeover
  (anyone who can get that address verified at some provider becomes you), so n3xu5 never does
  it. A link is made only by a person already signed in to that n3xu5 account, or when the
  account is made through that provider (§5, §6).

## 2. Providers

**Two kinds, one table of configuration:**

| Kind | What it is | Examples |
|---|---|---|
| `oidc` | Any OpenID Connect provider with a discovery document | GitLab, Google, another n3xu5 instance; later Microsoft and Apple |
| `github` | GitHub's OAuth 2 sign-in, which isn't OpenID Connect | GitHub |

- **The operator lists them** in the server's config, one `[[upstream]]` table each:
  `id` (a short slug used in addresses), `label` (what the button says), `kind`, `issuer` (for
  `oidc`), `client_id`, `client_secret_file`, and `scopes` (default `openid`). Off unless listed.
- **The config is checked at start:** `id` is `a-z 0-9 -`; `issuer` is `https` (or loopback and
  `.test` in test mode); the secret file is readable. A bad entry stops the server, as a bad TLS
  file would.
- **Not per person.** A person can't type in an issuer of their own: that would let anyone make
  n3xu5 fetch any address, and would make account creation as cheap as running a fake provider.
  Between n3xu5 instances, registering with each other automatically (RFC 7591) belongs to the
  federation ladder (`FEDERATION-TRUST.md`), not here.

**First providers: GitHub, GitLab, Google** (decided; Nova registers them in the order she likes):

- **GitHub and GitLab:** the people n3xu5 bridges to (ArtCraft, the craft-* projects, upstream
  contributors) already have one. Both are free to register.
- **Google:** the most common account anyone has. With only `openid` it needs no review by Google.
- **Later, each with its own reason:**
  - **Microsoft** uses an issuer address with the tenant in it, which a plain issuer check refuses.
    It needs a small special case, so it waits until someone asks.
  - **Apple** needs a paid developer membership (money, so Nova's call) and a client secret that's
    a signed token remade every six months.

**The code is generic**, so any OpenID Connect provider is a config entry and a registration, not
a build.

## 3. The flow (n3xu5 as a relying party of the provider)

1. **The sign-in page** lists a button per configured provider, under n3xu5's own form ("Or sign
   in with GitHub"). Each is a plain link, so it works with JavaScript off.
2. **`GET /upstream/{id}/start`** (with `return_to`, as `/login` has):
   - makes a random `state`, `nonce` and PKCE verifier (S256), stored server-side in
     `upstream_logins` for 10 minutes;
   - puts the raw `state` in a host-only cookie, `n3xu5_upstream`, `SameSite=Lax` (it has to come
     back on the provider's top-level redirect), `Secure`, `HttpOnly`;
   - redirects to the provider's authorize endpoint with only `state`, `nonce`, the challenge,
     `scope` and the redirect address `https://sso.n3xu5.art/upstream/{id}/callback`.
3. **`GET /upstream/{id}/callback`:**
   - the cookie must match `state` and the row must be unexpired and for this provider; the row is
     used once;
   - `iss` in the reply is checked where the provider sends it (RFC 9207);
   - the code is redeemed with the verifier and the client secret (`client_secret_basic`, or
     `client_secret_post` if that's all discovery lists);
   - **`oidc`:** the ID token is checked by `n3xu5-oidc-rp` as every relying party checks ours:
     signature from the provider's JWKS, `iss`, `aud`, `azp` when there are several audiences,
     `nonce`, `exp`. The subject is `(issuer, sub)`;
   - **`github`:** `GET https://api.github.com/user` with the access token, taking the numeric
     `id` only (never `login`, which people rename). The subject is
     `("https://github.com", id)`;
   - **every provider token is dropped** once the subject is known. None is stored or logged.
4. **A linked subject** with an enabled account goes on exactly as a password does at `/login`
   after the password is accepted:
   - a confirmed second factor means `/verify` next;
   - with none, the role's floor (D-19) means enrol-only for crew and admins;
   - otherwise the session is full.

   The session records `first_factor = 'fed'`.
5. **An unlinked subject** gets a page: "This GitHub account isn't linked to a n3xu5 account."
   - **Make a new n3xu5 account with it** (§5), shown while open sign-up is on.
   - **I already have an account:** sign in the usual way, then link it from your security page
     (§6).

   No handle or hint of one is shown, so the page tells nobody who has an account.

**Rate limits:** start and callback share the sign-in bucket (`Bucket::Auth`) and the abuse
slowdown, as `/login` does.

## 4. What's stored

**One migration, `00NN_upstream.sql` (the next free number):**

- `upstream_links (id, user_id → users ON DELETE CASCADE, provider TEXT, subject_key TEXT UNIQUE,
  created_at, last_used_at)`.
  - `provider` is the config `id`, kept for the settings page's label.
  - `subject_key = hex(SHA-256(label_key ‖ "n3xu5 upstream v1" ‖ 0x00 ‖ issuer ‖ 0x00 ‖ subject))`,
    built the way `split.rs` already builds its fake salt.
  - **So a copy of the database alone doesn't say which GitHub or Google account is whose.** The
    label key comes from the secrets key, which lives outside `data_dir`.
  - The key uses the issuer, not the config `id`, so renaming an entry doesn't break links.
  - One link per provider per account (`UNIQUE (user_id, provider)`).
- `upstream_logins (state_hash PRIMARY KEY, provider, verifier, nonce, return_to, link_user_id,
  expires_at)`: the 10-minute rows of §3, and of linking (§6) when `link_user_id` is set.
- `idp_sessions.first_factor TEXT NOT NULL DEFAULT 'pwd'` (`pwd` or `fed`), carried into
  `oidc_codes.first_factor` with the code, as `factors_used` is.

**`amr` in n3xu5's ID tokens:** `oidc.rs`'s `amr()` starts from the session's first factor:
`["pwd", …]` as today, or `["fed", …]` (RFC 8176 §2 allows values outside its list; `fed` is
the common one).
- A factor proven at n3xu5 adds `mfa` and its own value, as now.
- **The provider's own second factor is never counted.** n3xu5 can't see it, and taking
  upstream's `amr` on trust would let a provider vouch for n3xu5's security.
- So a site that requires `mfa` to go live (`MEMBER-SITES.md` §9) still requires a n3xu5 factor.

**Accounts with no password:** `pass_hash = '!'`.
- `n3xu5_auth::password::verify` already refuses any format it doesn't know. A test pins that for
  `'!'`, with the split both on and off.
- `auth_v = 1` and no `auth_salt`, so `/login/salt` answers with the fake salt, exactly as for a
  handle nobody holds.

## 5. Making an account through a provider

- **It follows open sign-up's rules:** the per-hour cap, `joined_open = 1`, the abuse slowdown,
  the policy to accept.
- **The flow:** after an unlinked callback, the person chooses "Make a new n3xu5 account". The
  subject is held server-side for 15 minutes (an `upstream_logins` row kept for it). The join page
  then asks for what it always asks, minus the password: a handle, the policy, and optionally a
  PGP key.
- **Nothing is filled in from the provider.** Suggesting a GitHub username as the handle would tie
  the two in public.
- **Keys:** as `KEYS.md` §6, made silently on this device. With no password there's no password
  wrapper for new devices, so the welcome page has one extra step, "Your other devices":
  - **save a recovery phrase,** or
  - **add a n3xu5 password,** which then wraps the keys as for any account;
  - "later" is allowed, and the existing standing offer stays until one exists.

  A browser that can't keep keys requires the recovery phrase first, as it does today.
- **No server-held key**, for anyone: the default stays operator-blind (`PROTECTION-MODES.md`).

*As built (RS-127, 12-16, not deployed):* `GET`/`POST /upstream/join` in `upstream.rs`, sharing
`join.rs`'s `handle_problem`, `open_checks` and `insert_open` with open sign-up. The hold is its
own `upstream_logins` row (empty verifier and nonce), which the callback never takes as a sign-in.
Keys are per origin and made on the app site, so the IdP's welcome page explains "Your other
devices" and the choice itself happens where the keys are: `/api/account/keyless` adds
`no_password`, and `unlock.mjs` then offers the recovery phrase in place of the password (and
requires it first where the browser can't keep keys). "Add a n3xu5 password" waits for RS-128's
first password (§9). `/login` spends the dummy hash on a `'!'` account, so timing doesn't single
it out, and `/login/salt` gives it the made-up salt.

## 6. Linking and unlinking

On the IdP's security page (where factors are listed):

- **Link:** needs a full session whose sign-in is under 10 minutes old (otherwise the person signs
  in again first, as for adding a factor).
  - It runs §3 with `link_user_id` set, and the callback attaches the subject to that account.
  - **Already linked elsewhere:** "That GitHub account is already linked to another n3xu5
    account." No handle is named.
- **Shown per link:** the provider's label, when it was linked and when it was last used, and
  this warning:

  > Anyone who gets into this GitHub account can sign in here, unless you add a passkey or an app
  > code. Your encrypted mail and files still need this device or your recovery phrase.
- **Unlink:** allowed while the account keeps another way in: a password (`pass_hash != '!'`) or
  another link. Otherwise: "Add a password or another sign-in first, or you couldn't get back in."
- **No history table exists** for sign-in events, and this doesn't add one.
  `upstream_links.last_used_at` is the record, and the server log line names the account id and
  provider, never the subject.

*As built (RS-128, 12-16, not deployed):* `POST /upstream/{id}/link` and
`POST /upstream/links/{id}/delete` in `upstream.rs`; the panel is on the home page beside the
factors. A link is a §3 sign-in with `upstream_logins.link_user_id` set; the callback checks the
same browser is still signed in as that account, fully, before attaching the subject. Someone
else's link id answers 404, the same as a missing one. The sign-in page lists each provider as a
plain link to `/upstream/{id}/start`, carrying `return_to`, so it needs no script.
`n3x upstream orphans --db … --provider …` prints the handles whose only way in is that provider.

## 7. Second factors and floors

- **A provider is a first factor only.** Everything after the password at `/login` happens after
  the callback too: confirmed factors are asked for, and crew and admins meet the floor.
- **A passkey or app code on the n3xu5 account** is what stops someone who took over the upstream
  account. The settings warning (§6) says so.

## 8. What each side learns

| Who | Learns | Doesn't learn |
|---|---|---|
| **The provider** | That this account signs in to n3xu5, and when it does (each upstream sign-in and each link is a visit to them) | The handle, mail, files, groups, or which n3xu5 site the person was going to (`return_to` stays at n3xu5; only random values go to the provider) |
| **n3xu5** | A keyed hash of the provider's subject, the provider's id, and when it was last used | The person's email, name or username there; their provider tokens are dropped at once |
| **A copy of n3xu5's database** | Which accounts have a link, and to which provider | Which upstream account it is (§4) |

- **Signing in to sites stays quiet.** Because n3xu5's own session lasts 24 hours, the many
  sign-ins to n3xu5's sites in a day never reach the provider. Only signing in to sso itself does.
- **GitHub** gets no scope at all: that's read access to the public profile, of which n3xu5 reads
  only the numeric id.
- **The privacy page** gets a paragraph saying the above in plain words.
- **Logs** never hold a subject, code or token (AGENTS.md rule 7). The callback's error page and
  log say which step failed, never the values.

## 9. Recovery

- **Upstream account lost** (deleted, banned, forgotten): the person uses another way in (a
  password or another link). With none, the routes `recover.rs` already has apply, as for a
  password account with no recovery set up, down to an admin's link. That's why the welcome step
  (§5) asks for a second way in.
- **Upstream account taken over:**
  - Without a n3xu5 factor, the attacker is signed in, just as with a stolen password.
  - With one, they're stopped at `/verify`.
  - Either way, **they get no plaintext on a new device**: encrypted data needs this device's keys
    or the recovery phrase, which no provider holds.
- **A provider never resets anything.** It doesn't change a password, a recovery phrase or a
  factor.
- **A first password for an account that has none** needs a sign-in under 10 minutes old (the
  provider's, since there's no old password). Changing an existing password still needs the old
  one, as today.

*As built (RS-128):* `/password` shows "Add a password" with no current-password field for an
account with no password, and refuses (as for a link) a sign-in over 10 minutes old. The salt
answer for such an account is the made-up one a nonexistent handle gets (RS-127).

## 10. What doesn't change

- **Relying parties:** no change, except that `amr` can read `fed`.
- **Native clients' tokens** stay one hour with no refresh token. `MEMBER-SITES.md` §4 left
  "a refresh token for native clients" to this design. **Answer: not needed.**
  - A new token is one redirect while the 24-hour IdP session lasts, upstream or not.
  - A refresh token would be a long-lived secret on disk for no gain the person sees.
- **Second ways (SLIM.md, D-50):**
  - **No new crate.** The server already has `reqwest`, `sha2` and `n3xu5-oidc-rp`.
  - **One second way**, with its SLIM.md line, reason "standard: GitHub OAuth". GitHub's path is
    OAuth without OpenID Connect, about 40 lines beside the generic path, because GitHub doesn't
    offer OpenID Connect sign-in to apps.
- **WORKFLOW §3** gains `crates/web/src/upstream.rs`: it's sign-in code.

## 11. Production (Nova's steps, in a Wednesday window)

For each provider, a numbered row on Nova's Steps page, written when RS-129 is prepared (done
12-17: the commands are in `docs/RUNBOOK-weekly-deploy.md`, "Sign in through other providers"):

1. **Register the app** at the provider (her account) with the callback
   `https://sso.n3xu5.art/upstream/<id>/callback` and only the `openid` scope (GitHub: no scope).
2. **Put the client secret** in `/opt/n3xu5d/keys/upstream-<id>.secret` (`0600`, owned by the
   container's service user, uid 10001), which the container reads as `/keys/upstream-<id>.secret`
   (corrected 12-17: `/etc/n3xu5d` isn't mounted). `~/DevOps/SECRETS-MAP.md` (the DevOps repo, not this one) gets the line saying where it lives.
3. **Add the `[[upstream]]` entry** to the server's config and `docker restart n3xu5d`, as the
   runbook's RS-129 section does (corrected 12-17: config goes in after a deploy, not through
   `deploy/redeploy.sh`).
4. **Check by hand:** with a throwaway account, sign up through the provider, sign out, sign in
   again, then unlink.

**Undo:** remove the entry and restart. Links stay in the table, unused. Accounts with no other
way in are found with `n3x upstream orphans` (RS-128) and told to set a password first.

## 12. Build order

Briefs are in `tasks/TASKS.md`, "Upstream sign-in (D-49)". Order: 125, then 126, then 127 and 128
in either order, then 129.

| # | What | Who | Reviewer |
|---|---|---|---|
| RS-125 | The migration, `[[upstream]]` config with its checks, `first_factor` and `amr` | C | C |
| RS-126 | `upstream.rs`: start and callback for `oidc` and `github`, signing in a linked account, the unlinked page | C | C |
| RS-127 | Making an account through a provider, `pass_hash = '!'`, the "Your other devices" step | S | C, line by line |
| RS-128 | Link and unlink on the security page, the sign-in page's buttons, the privacy paragraph, `n3x upstream orphans` | S | C, line by line |
| RS-129 | Production, as §11 | C prepares, N runs | S |

**Tests use n3xu5 as its own upstream.** A second `AppState` in the same test is the `oidc`
provider (it already is one), so the whole flow runs with real discovery, JWKS and ID tokens. A
stand-in GitHub (`std::net`, test-only) answers the token and `/user` calls.
