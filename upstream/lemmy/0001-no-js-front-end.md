# 0001: finish lemmy-ui-leptos for use without JavaScript  (project: LemmyNet/lemmy-ui-leptos, shape: issue first, then PRs)

**State:** posted https://github.com/LemmyNet/lemmy-ui-leptos/issues/320 (2026-11-04)
**Noticed:** 2026-11-04, choosing n3xu5's forum (D-30, `docs/design/FORUM-SPIKE-LEMMY.md`).

## What happens
Lemmy's default front end is read-only without JavaScript. lemmy-ui-leptos aims to work fully
without JS or WASM, but is early: no sign-up, posting, replying, moderation or OIDC, and it
targets Lemmy's 0.19 API.

## How to see it
Run lemmy-ui with JS disabled: "Javascript is disabled. Actions will not work." Read
lemmy-ui-leptos's `src/serverfns/` for what exists.

## What we propose
Open an issue (or join their chat) offering to work on, in their order: the 1.0 API port;
sign-up, posts and replies as `ActionForm`s; OIDC sign-in from a plain link with server-side
PKCE; moderation pages; IP logging off by default. Ask what they want first and what they'd
rather keep for themselves.

## The message (posted as issue #320 by N0V4P4X, 2026-11-04)

Where: a new issue on LemmyNet/lemmy-ui-leptos. Checked 2026-11-04: their CONTRIBUTING.md has no
rule on AI-assisted work, and nothing in Lemmy's repositories does either; we say so anyway.
Related: #302 (dessalines: move `main` to the newer API, keep `release/v0.19`), #85 (post page
and listings).

> **Title:** Offering help: features that work without JavaScript, starting with the 1.0 API
>
> Hi! I run a small community project (n3xu5, a co-op of hosted services) and we'd like
> lemmy-ui-leptos to be the front end for our forum. A big part of our audience uses Tor
> Browser at its "Safest" level, where JavaScript and WebAssembly are off, so the README's goal
> that SSR alone should let people "read and interact with all core features" is exactly what
> we need. In a test, lemmy-ui on 1.0.0-beta.3 was read-only without JavaScript, so we'd rather
> help finish this than build something separate.
>
> We'd like to contribute, in whatever order suits you:
>
> 1. **The API move from #302:** `main` on the 1.0 API, with a `release/v0.19` branch for the
>    current code.
> 2. **Sign-up, new posts and replies** as `ActionForm`s, so they work with SSR alone and get
>    enhanced when JS is available, like login and voting already do.
> 3. **OAuth/OIDC sign-in** (Lemmy 1.0's providers) starting from a plain link, with PKCE done on
>    the server, so it also works without JS.
> 4. **Moderation pages:** the report queue, removals, bans and the modlog.
>
> Each would come as a PR following CONTRIBUTING.md and `format.sh`, with tests, and checked
> in a browser with JavaScript off.
>
> A few questions before we start:
> - Which of these would you want first, and are any already in progress, or ones you'd rather
>   do yourselves?
> - Is there a design or component convention you'd like new pages to follow, beyond what's in
>   the repo?
> - Is there a chat room where you'd rather discuss this than in issues?
>
> One disclosure: I work with an AI coding agent. I read and test everything before it's
> submitted, PRs will say where the agent helped, and I'm the one answerable for them.
>
> Thanks for the project, and for writing the no-JS goal down in the README.

## Fits their rules because
It's their stated objective ("SSR only ... must be able to read and interact with all core
features"). Read their CONTRIBUTING.md before the first PR.

## Proof (their gate; n3xu5 check)
To do: their tests (Playwright) and a Tor Browser Safest pass for each feature.

## Log
- 2026-11-04: noticed and written up.
- 2026-11-04: first message drafted for Nova's review.
- 2026-11-04: Nova approved; posted as LemmyNet/lemmy-ui-leptos#320.
- 2026-11-04: started step 1 (port to the 1.0 API) locally in `DevOps/OSS/forks/lemmy-ui-leptos`,
  branch `lemmy-1.0-api`, not committed or pushed. Builds for the server and the browser
  (wasm); their 28 tests pass; nightly rustfmt and cargo-shear are clean. What changed:
  `lemmy-client` pinned to `=1.0.0-beta.2` (the old 0.19 client is published as 1.0.5, so a
  plain `1.0.0-beta.2` resolves to the wrong one); a client per request carrying the user's JWT
  (1.0's client keeps the token in its own headers, so a shared one would leak it between users);
  `get_site` also fetches the signed-in user (1.0 moved it to its own endpoint); counts read
  from the post, community and local site; vote, save and hide state read from `post_actions`;
  the listing and sort enums go through their serde names in URLs (1.0 dropped `FromStr` and
  `Display`). `lemmy_db_schema_file` is a direct dependency because `lemmy_api_common` doesn't
  re-export `ListingType` or `PostSortType`.
- 2026-11-04: found three small things that each belong in their own upstream change:
  (a) untouched `main` fails a full build with "queries overflow the depth limit" on rustc
  1.99 (a `#![recursion_limit = "256"]` in `lib.rs` fixes it; applied locally for testing
  only); (b) CONTRIBUTING.md says Tailwind v3.4.1 but `package.json` uses v4; (c) for Lemmy
  itself: `lemmy_api_common` should re-export `ListingType` and `PostSortType`.
- 2026-11-04: ran the port against a local Lemmy 1.0.0-beta.2 with no JS or WASM. Home and post
  pages render; signing in by plain form POST gives a 302 and an HttpOnly cookie; upvote, undo and
  downvote by form all land in Lemmy. Against beta.3, `get_site` fails (beta.2 types expect
  `post_upvotes`, which beta.3 dropped); no beta.3 client is published yet. cargo-leptos 0.3.11
  can't read wasm from the locked wasm-bindgen, so the JS build is untested.
- 2026-11-04: re-ran on a fresh beta.2 instance: save, hide, block, report and logout forms all
  render when signed in, and save, hide and logout by plain POST work (302 back, state changes in
  Lemmy, the page flips save to unsave, logout shows the login link). The page's serialized user
  carries no password hash, TOTP secret or email. (An earlier "no signed-in forms" was a stale
  session against a recreated database.) Seen in passing, upstream: the post menu shows hide,
  report and block only when `user_id == creator.id`, i.e. on your own posts; likely inverted,
  worth asking about in the PR.
- 2026-11-04: step 1 review fixes (local, uncommitted): `recursion_limit` taken out of the
  port (local builds add it for the build only, `scratchpad/ui-build.sh`); URL sort and listing
  values read both the old (`MostComments`) and new (`most_comments`) forms, from explicit tables
  that fail to compile when Lemmy adds a variant; `serde_json` dropped; a failed user fetch with
  a session is logged (the error, never the token); vote scores other than 1, -1, 0 are refused;
  the per-request client is documented as waiting on lemmy-client-rs `derive(Clone)`.
- 2026-11-04: step 2 built and tested without JS on Lemmy 1.0.0-beta.2 (local, uncommitted):
  sign-up (`/signup`: username, email, password twice, the instance's application question,
  invitation code, captcha image and audio when enabled, a honeypot), creating posts
  (`/create_post`, community picker, `?community_id=` preselects), and comments on the post page
  as a nested tree with a reply form at the top and a `<details>` reply under each comment. A new
  `SignedIn` wrapper waits for the site before deciding, because reading "signed in?" outside a
  Suspense renders as signed out on the server. Checked live: an application sign-up lands on
  "application sent" and shows in the admin queue; after approval the user signs in, posts
  (redirect to the new post), replies and replies to a reply (nested correctly); errors come
  back to the form (passwords differ, blank title, blank reply, which Lemmy itself accepts).
  Not checked live: open sign-up straight into an account (editing the site's registration
  mode didn't take in beta.2), and captchas (1.0 seems to move them into plugins). Gate: nightly
  rustfmt, clippy, cargo-shear clean; 31 tests pass; server and wasm builds compile.
- 2026-11-04: step 2 review fixes (local, uncommitted): with JavaScript, the comment list reloads
  after a reply and sign-up refetches the signed-in user; their `scripts/format.sh` run
  (leptosfmt, taplo, rustfmt, prettier) and clean; `TextInput` takes `autocomplete` and an email
  type, used on login, sign-up and the post link; comments get a sort (hot, top, new, old,
  `?comment_sort=`) and a "continue this thread" link (`?thread=<id>`) where replies weren't loaded.

## Shelved follow-ups (separate, smaller PRs; decided 2026-11-04)
1. **Community picker on create-post:** shows the first 50 local communities, including ones
   where only moderators may post. Needs search and to leave out mod-only ones.
2. **Error messages:** raw codes ("error running server function: PasswordsDoNotMatch"), as in
   upstream's login (their TODO). Map Lemmy's error types to locale strings.
3. **Audio captcha:** embedded as a data URI, so every sign-up page carries the WAV. Serve it from
   a small server route instead.
- 2026-11-04: steps 1 and 2 rechecked (gate plus live, no JS): open sign-up signs straight in
  (earlier "the mode didn't change" was Lemmy answering a site edit with its cached copy), plus
  votes, save, reply, create post, old `?sort=New` links, logout. Plain `<a>` for the comment
  sort, "continue thread" and "all comments" links: Leptos's `A` marks every link to the same
  path `aria-current="page"`, ignoring the query.
- 2026-11-04: step 3 built (local, uncommitted): sign-in with the instance's OAuth/OIDC
  providers from a plain link. `/serverfn/oauth_start?provider_id=N` makes `state`, a nonce and a
  PKCE S256 verifier, keeps state and verifier in their own encrypted, HttpOnly, `SameSite=Lax`,
  10-minute cookie (the session cookie is `Strict`, so it isn't sent on the provider's redirect
  back), and redirects to the provider. `/oauth/callback` (the exact path Lemmy requires) checks
  `state`, spends the cookie, and finishes through Lemmy's `oauth/authenticate`. A first sign-in
  goes to `/oauth/username` (Lemmy has already used the code, so the person picks a username and
  passes through the provider again); taken or invalid names come back to that page with the
  reason. Links on the login and sign-up pages.
- 2026-11-04: step 3 tested end to end, no JS, against **n3xu5's own IdP** (n3xu5d test mode,
  scratch config with a `lemmy-test` client) and Lemmy 1.0.0-beta.2 on loopback: first sign-in
  creates the account and signs in; a later sign-in signs straight in; replayed callback, forged
  `state`, a callback without the flow cookie, a provider denial and an unknown provider each end
  on the login page with a reason; a taken username returns to the username form. PKCE challenge
  tested against RFC 7636's example. Gate: their `format.sh` (leptosfmt, taplo, rustfmt,
  prettier), clippy, cargo-shear clean; 32 tests pass; server and wasm builds compile.
- 2026-11-04: found, for later:
  (a) **must fix before n3xu5 runs it, its own PR:** the session key is all zeros
  (`cookie_middleware.rs`, upstream TODO); it encrypts the cookie holding the Lemmy JWT and now
  the sign-in flow cookie. Read it from configuration and refuse to start without one.
  (b) **Lemmy issue:** the provider's `issuer` isn't public, so neither a front end nor Lemmy
  checks the `iss` the provider returns on the callback (mix-up protection).
  (c) **Lemmy issue:** two sign-ins by one user in the same second get an identical JWT (claims
  are user, issuer, whole-second issue time) and the second fails with `CouldntCreate`.
  (d) Lemmy's own access log records client IPs (`actix_web::middleware::logger`).

## Notes for the PR text
- **Step 3, two tabs:** starting a provider sign-in in a second tab replaces the first tab's flow
  cookie, so finishing in the first tab ends with "took too long or was already used". One flow
  per browser at a time is deliberate (the cookie is the only place the verifier lives).
- **Step 3, answer length:** a first sign-in's application answer travels in the flow cookie, so
  it is capped at 500 characters (form `maxlength` and server check) to stay under browsers'
  ~4 KB cookie limit.
- 2026-11-04: step 3 review fixes (local, uncommitted): one `OauthError` type shared by server
  and pages (no bare reason strings; unknown values read as "failed"); the site is fetched once
  per step; a first sign-in's application answer is capped at 500 characters (form `maxlength`
  and server check, with its own message), usernames at 64. Rechecked with a scripted no-JS run
  (`scratchpad/oidc-test.sh`, 21 checks, all pass) against n3xu5's IdP: including a taken
  username, an over-long answer, and the largest allowed answer (500 four-byte characters: flow
  cookie 3,115 bytes, sign-in finishes). Note: n3xu5's IdP rate-limits login and the OIDC token
  endpoint together (`RL_AUTH`, 5 a minute per IP); the scripted run needed it raised in the
  scratch seed. Gate: format.sh clean, clippy and shear clean, 33 tests pass.
- 2026-11-04: found, **must fix before n3xu5 runs it, its own small PR:** `src/main.rs` loads
  `//cdn.jsdelivr.net/npm/eruda` (a debugging console, unpinned) on every page in every build.
  That's third-party code running on every page and every visitor's IP sent to the CDN. Gate it
  to debug builds or remove it.
- 2026-11-04: step 4 built (local, uncommitted): moderation without JavaScript.
  `/reports` (moderators and admins): open reports, or all with `?all=true`; post and comment
  reports show the reported text, reason, reporter and community, with plain forms to resolve or
  reopen (optional conclusion), remove or restore the content (reason required; replies too, for
  comments), and ban or unban the author from the community (reason, optional 1–3650 days,
  optionally removing their content there). `/registration_applications` (admins): the answer,
  approve, or deny with a reason. `/modlog` (public): what, who (as far as Lemmy shows
  moderators), target, reason, with a compile-time-exhaustive label per kind. Cursor pagination
  as plain "next page" links. "Reports" and "Applications" in the signed-in menu for those who can
  use them. Private-message and community reports are listed but not handled yet.
- 2026-11-04: step 4 tested end to end, no JS (`scratchpad/mod-test.sh`, 27 checks, all pass):
  admin works the queue by plain forms; results checked in Lemmy's API and the public modlog
  (signed out); an over-long ban is refused; a non-moderator gets no link and a clear refusal;
  an application is approved from the UI. OIDC suite rerun after step 4: 21/21. Gate: format.sh,
  clippy, shear clean; 34 tests pass; server and wasm builds compile.
- 2026-11-04: bug found and fixed in testing, and a **Lemmy API surprise worth an issue**: when
  `RemoveComment.remove_children` is present, Lemmy applies *its* value to the whole thread and
  ignores `removed`, so sending `remove_children: false` restores a comment you meant to remove.
  The UI now sends it only when "replies too" is ticked, with the same value as `removed`.
- 2026-11-04: leptos-fluent's unused-message check (`check_translations`) missed the first
  `move_tr!` in a table header inside `view!` (the modlog's), so that label is bound before the
  `view!`. Probably worth a small leptos-fluent issue with a reproduction.
- **Step 4, CSRF:** the moderation forms (like upstream's existing ones) carry no CSRF token.
  They rely on the session cookie's `SameSite` (`Strict` in release, `Lax` in debug builds), so
  another site's form can't post them with a moderator's session. Worth saying in the PR, and a
  token is a reasonable follow-up if maintainers prefer belt and braces.
- 2026-11-04: step 4 review fixes (local, uncommitted): "not a moderator" is its own error (the
  page no longer says "not allowed" when Lemmy is just down); private-message reports can be
  resolved; community reports are shown with a note (lemmy-client 1.0.0-beta.2's
  `resolve_community_report` takes `CreateCommunityReport`, so they can't be resolved yet);
  "previous" and "next" page links; the ban length is a choice (1, 3, 7, 30, 365 days, or
  permanent; 7 preselected; a ban with no length is refused); reports show "banned here until …"
  or "permanently"; dates are `<time>` with the exact time on hover. Rechecked:
  `scratchpad/mod-test.sh`, 46 checks, all pass. Browser build: 9 warnings, all upstream's own
  (upstream `main` has 18).
