# Issues and PRs found while building the no-JS forum (2026-11-04)

Everything below came out of [0001](0001-no-js-front-end.md): porting lemmy-ui-leptos to Lemmy 1.0
and finishing it for use without JavaScript (LemmyNet/lemmy-ui-leptos#320). Each line says where
it goes, its shape, how big it is, what it waits on, and whether OpenCode could do the typing
(**OC**: mechanical, the change is already decided) or it needs judgment here (**C**).

Everything under Nova's GitHub account needs her OK on the text first (upstream/README.md step
5). What's been posted is under State below.

## 1. lemmy-ui-leptos (LemmyNet/lemmy-ui-leptos)

**The work itself, as a stack of PRs** (now one uncommitted branch, `lemmy-1.0-api`; to be split
into four branches, each on the one before). Wait for a maintainer reply on #320 before opening
the first, since their roadmap decides the order.

| # | PR | Size | Waits on | Who |
|---|---|---|---|---|
| U1 | **Port to the Lemmy 1.0 API** (step 1): exact client pin, a client per request with the user's JWT, site + current user, counts and `post_actions`, URL sort/listing names (old links still read) | ~40 files | #320 reply; works against Lemmy 1.0.0-beta.2 only until a beta.3 client exists | C (split), OC could do the mechanical split |
| U2 | **Sign-up, create post, comments and replies** (step 2): `SignedIn` wrapper, nested comment tree, `<details>` replies, comment sort, "continue this thread", `TextInput` autocomplete/email | ~15 files | U1 | C |
| U3 | **Sign-in with OAuth/OIDC without JavaScript** (step 3): plain link, server-side PKCE, encrypted `Lax` flow cookie, `/oauth/callback`, first-sign-in username page | ~8 files | U2; S2 below should land first or with it | C |
| U4 | **Moderation pages** (step 4): reports queue (post, comment, PM; community shown), remove/restore, community bans with explicit length, registration applications, public modlog, prev/next paging | ~10 files | U2 | C |

**Small, independent PRs** (each can go before or alongside the stack):

| # | PR / issue | Shape | Size | Who |
|---|---|---|---|---|
| S1 | **Third-party script on every page:** `src/main.rs` loads unpinned `//cdn.jsdelivr.net/npm/eruda` in every build. Gate it to debug builds (or drop it) | PR | 2 lines | OC |
| S2 | **Session key is all zeros** (`cookie_middleware.rs`, their TODO). Read it from config (e.g. `LEMMY_UI_SESSION_KEY`, 64 bytes, base64) and refuse to start a release build without one; keep a fixed key for debug | PR | small, security | C |
| S3 | **Full build fails on current rustc** ("queries overflow the depth limit", untouched `main`, rustc 1.99): `#![recursion_limit = "256"]` in `lib.rs` | PR | 1 line | OC |
| S4 | **CONTRIBUTING.md says Tailwind v3.4.1**, `package.json` uses v4 | PR | 1 line | OC |
| S5 | **Unused imports** that fail `clippy -D warnings` (`serverfns/communities.rs`) and 9 browser-build warnings in files the port doesn't touch | PR | small | OC |
| S6 | **Post menu shows hide/report/block only on your own posts** (`content_actions.rs`, `user_id == creator.id`); looks inverted | issue (ask) | — | C (text) |
| S7 | **`A` marks same-path links `aria-current="page"`** whatever the query (their `SortTypeLink` too) | fold into U2, or issue | small | C |
| S8 | **cargo-leptos 0.3.11 can't read the wasm from the locked wasm-bindgen**, so the JS build doesn't run with the current tool; pin a cargo-leptos version in CONTRIBUTING, or bump wasm-bindgen | issue, maybe PR | small | C to find which, OC to apply |

**Follow-ups after the stack** (from reviews; not started):

| # | What | Who |
|---|---|---|
| F1 | Community picker on create-post: search, and leave out mod-only communities (first 50 local today) | C |
| F2 | Friendly error messages: map Lemmy's error types to locale strings (now "error running server function: PasswordsDoNotMatch") | OC once the mapping table is written |
| F3 | Audio captcha from a small server route instead of a data URI in every sign-up page | C |
| F4 | End-to-end tests for the no-JS flows in their Playwright suite, from `scratchpad/{core,oidc,mod}-test.sh` (95 checks) | OC with a written spec |
| F5 | Modlog filters (community, action, person); admin tools (site bans, purge, lock, feature); adding moderators, transferring communities | C |
| F6 | Optional CSRF token on action forms (today they rely on `SameSite`, as upstream's do) | C |
| F7 | Clone one shared client per request instead of building one (after L-C1) | OC |
| F8 | Resolve community reports (after L-C2) | OC |

## 2. lemmy-client-rs (LemmyNet/lemmy-client-rs)

| # | PR / issue | Size | State | Who |
|---|---|---|---|---|
| L-C1 | **`#[derive(Clone)]` on `LemmyClient`**, so a server can clone one client per request (shared pool, own headers) | 1 line + doc | ready locally: `OSS/forks/lemmy-client-rs`, branch `derive-clone`, commit `dea4985`; their gate passes | posting |
| L-C2 | **`resolve_community_report` takes `CreateCommunityReport`**; it should take `ResolveCommunityReport` | 2 lines + test | found, not written | OC |
| L-C3 | **No client for Lemmy 1.0.0-beta.3** (beta.2's types reject beta.3's site response: missing `post_upvotes`) | issue (ask about release plans) | — | C (text) |

## 3. Lemmy (LemmyNet/lemmy)

| # | Issue / PR | Shape | Why it matters | Who |
|---|---|---|---|---|
| L1 | **`lemmy_api_common` doesn't re-export `ListingType`, `PostSortType`, `CommentSortType`, `ModlogKind`, `RegistrationMode`** (they're in `lemmy_db_schema_file`), so every client adds a second, version-locked dependency | small PR | clients | OC (with the list) |
| L2 | **`RemoveComment.remove_children` overrides `removed`:** present at all, its value is applied to the whole thread, so `remove_children: false` *restores* a comment you meant to remove. Rename/document, or apply `removed` to the children when it's `true` | issue (maybe PR) | moderation footgun; bit us in testing | C |
| L3 | **Two sign-ins by one user in the same second fail** with `CouldntCreate`: the JWT holds only user, issuer and whole-second issue time, so both are identical and collide in `login_token` | issue | real users double-click | C |
| L4 | **The provider's `issuer` isn't public** (`PublicOAuthProvider`), and Lemmy doesn't check the `iss` the provider returns on the callback, so OAuth mix-up attacks aren't covered on either side | issue | security | C |
| L5 | **`PUT /site` answers with the cached (old) settings**, so a change looks like it didn't take | issue | admin confusion | C |
| L6 | **Federation can't be turned off in 1.0's config** (`federation.enabled` gone; the site API's `federation_enabled` silently ignored in beta.3), from the spike | issue | n3xu5 must decide federation on purpose | C |
| L7 | **Access log records client IPs** (`actix_web::middleware::logger`), not configurable | issue / PR | privacy | C |

## 4. leptos-fluent (mondeja/leptos-fluent)

| # | Issue | Who |
|---|---|---|
| LF1 | `check_translations` misses the first `move_tr!` in a table header inside `view!` (the modlog's), reporting a used message as unused. Needs a minimal reproduction first | C, OC could build the repro |

## 5. n3xu5 (ours)

| # | What | Size | Waits on |
|---|---|---|---|
| N1 | **The IdP's token endpoint shares the login rate limit, per client IP** (`RL_AUTH`, 5 a minute; `oidc.rs:667`, same as the reference). A relying party redeems codes from its own server, so *all* members signing in through one RP share 5 a minute, and n3xu5's own server-side clients share the VPS's. Key the token endpoint on the authenticated `client_id` (its own bucket), keep per-IP limits for the user-facing steps. **Before the cutover** | RS task, medium | — |
| N2 | **Forum deployment plan (D-30):** Lemmy 1.0 (stable when out) + this UI on the beta space; register the forum as an SSO client on `sso.n3xu5.art` (Nova); federation decided on purpose (L6); no IP logs (L7, and the UI already logs none); S1 and S2 in place first | plan doc | U1–U4, S1, S2, Lemmy stable |
| N3 | **Tor:** check that `Secure` cookies (session, sign-in flow) work on the onion service in Tor Browser (onion addresses are plain http) | check during the onion service work | onion service |
| N4 | **Keep the test rig:** `scratchpad/oidc-up.sh` (Lemmy beta.2 on loopback + n3xu5d test-mode IdP + the UI) and the three suites are worth keeping in `n3xu5-rs` (e.g. `upstream/lemmy/rig/`), with the scratch IdP config as a checked-in test config | small, OC | — |
| N5 | **Docs:** `docs/design/FORUM-SPIKE-LEMMY.md` and `upstream/README.md` table updated with the stack and this map | small | — |

## State (2026-11-04, first batch)

- **N1 done:** `ab01d08` in `n3xu5-rs`, D-31 confirmed by Nova. Committed, not pushed or deployed.
- **S1–S5 posted:** [#323](https://github.com/LemmyNet/lemmy-ui-leptos/pull/323), [#322](https://github.com/LemmyNet/lemmy-ui-leptos/pull/322), [#321](https://github.com/LemmyNet/lemmy-ui-leptos/pull/321), [#324](https://github.com/LemmyNet/lemmy-ui-leptos/pull/324),
  [#325](https://github.com/LemmyNet/lemmy-ui-leptos/pull/325). Texts in [0002](0002-small-prs.md).
- **L-C1, L-C2 posted:** [#95](https://github.com/LemmyNet/lemmy-client-rs/pull/95), [#96](https://github.com/LemmyNet/lemmy-client-rs/pull/96). Texts in
  [`upstream/lemmy-client-rs/0001`](../lemmy-client-rs/0001-two-small-prs.md).
- **Heads-up:** U2 re-adds the `list_communities` export that #325 removes (trivial conflict).

## Suggested order

1. **Now, no waiting:** N1 (it affects launch whatever the forum does), L-C1 + L-C2 (ready / tiny),
   S1–S5 (small, independent, good first contact with the maintainers), N4, N5.
2. **When #320 gets an answer:** split the branch into U1–U4 and open U1.
3. **Issues to file once the texts are approved:** S6, S8, L-C3, L1–L7, LF1.
4. **After the stack:** F1–F8, then N2.

OpenCode fits S1, S3, S4, S5, L-C2, L1, N4 and the mechanical part of the branch split; each
fork needs its own `opencode.json` first (deny-based allowlist per DevOps/AGENTS.md), kept out of
their history via `.git/info/exclude` so our conventions don't land in their repos.

## Found deploying `forum.n3xu5.art` (2026-11-05)

- **F9: the UI doesn't forward the visitor's address to Lemmy.** All visitors share the UI's rate-limit
  bucket, so the defaults limit the whole instance. Worked around by raising the limits; upstream
  needs `X-Forwarded-For` from the UI (a real choice for us: forwarding it would hand Lemmy the
  addresses we keep out of its logs).
- **F10: the tab title is the placeholder "Brand from env"** (`src/lib.rs`); it should be the site name.

**2026-11-05: first replies:** see `0003-first-replies.md`. #321 and client #96 approved; #95 to withdraw; port PRs must stay small.
