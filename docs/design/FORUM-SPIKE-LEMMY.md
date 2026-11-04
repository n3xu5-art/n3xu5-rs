# Forum spike: Lemmy as the base for a Reddit/Dread-like forum (2026-11-04)

**Nova:** a forum that's *"basically a Rust rewrite of reddit/dread"*, with boards and posts that
can be encrypted or limited (to certain members, or to Tor). Dread's source isn't public, so
upstream first means looking hard at **Lemmy** (Rust, AGPL-3.0, about 14.6k stars) before
growing our own.

**What was done:** read Lemmy's source on GitHub, then ran the project's own images
(`dessalines/lemmy` and `dessalines/lemmy-ui` 1.0.0-beta.3, Postgres 16) locally on
localhost, created a community, post and comment through the API, registered our IdP as an
OAuth provider, and fetched the pages as a browser without JavaScript would. Torn down after.

## Findings

| Question | Answer | Evidence |
|---|---|---|
| Stable or beta? | What we'd need is **only in 1.0, still beta** (1.0.0-beta.3; `main` changed today). Stable 0.19.21 (26 Oct 2026) has neither OAuth nor private communities | tags; `release/v0.19` vs `main` source |
| Sign in through our IdP? | **Yes, on paper.** 1.0 takes an OAuth provider with explicit endpoints, a client secret, a chosen id claim (`sub`) and PKCE. It accepted ours. Email is optional (used only to link accounts, and only if the provider marks it verified), which fits our no-email accounts | `CreateOAuthProvider`; `authenticate_with_oauth`; the provider registered without error |
| Not checked | the full code exchange with our IdP (needs a client registered on the live IdP, a VPS change) | — |
| Limited communities? | **Yes, in 1.0:** public, unlisted, local-only-public, local-only-private (signed-in local members), private (moderators approve who may even read) | `CommunityVisibility` on `main` |
| **Without JavaScript?** | **Read-only.** Posts and comments render on the server, but every action form has no `action`/`method`, a plain POST to `/login` is a 404, and the page says *"Javascript is disabled. Actions will not work."* The "sign in with n3xu5" control is a script button, not a link | fetched `/`, `/c/…`, `/post/1`, `/login`, `/signup` with curl |
| Encrypted spaces? | None. Private communities are access control the operator can read through. Encryption would be a client-side layer (needs JS or a native client, D-28) | — |
| Logging | The web front end (Node/Express) logs every visitor's IP by default | its container log |
| Weight | about 270 MB idle (Postgres, the Rust server, the Node front end), before an image service and real data; today's VPS has about 1.1 GB free | `podman stats`, `free -m` |
| Federation off? | The 1.0 config dropped `federation.enabled`, and setting `federation_enabled` through the site API was silently ignored in this beta. Needs finding before any real use | config error; API response |

## What it means

Lemmy has years of what a Reddit-like forum needs: communities, votes and ranking, nested
comments, per-community moderators, a moderation log, reports, bans, and (in 1.0) the access
levels Nova asked for. Rebuilding all that in n3xu5d would be exactly the duplicated effort
D-24 warns against.

But its **front end** fails the Dread test: at Tor Browser's Safest level, people can read and
nothing else. Dread works without JavaScript, and that's who we're courting. The front end is
also TypeScript, not Rust, and logs IPs.

## Recommendation

**Lemmy's Rust core, our own no-JavaScript front end.**

1. **Wait for Lemmy 1.0 stable** for OAuth and private communities (or run the beta on the beta
   space only, never for members' real data, until then).
2. **Build a server-rendered, forms-only front end in Rust** that talks to Lemmy's API: Dread
   and old-Reddit style, working fully at Tor Safest, signing in through our IdP, styled with
   our themes. That's the piece that doesn't exist; it's ours to build, and **it's a natural
   upstream gift**: a no-JS Lemmy front end helps every Lemmy instance that cares about Tor
   users. Before writing it, check existing alternative front ends (mlmym, old-Reddit style,
   for example) for a no-JS starting point to build on rather than duplicate.
3. **Encrypted spaces** later, as a layer in that front end plus the native client (D-28), with
   private communities as the access control underneath.
4. **Before members use it:** federation provably off (or deliberately on), no IP logs (our
   front end replaces theirs, so their Express log goes), moderation duties from the content
   policy in place.

**Alternative, if Lemmy 1.0 slips or the API doesn't fit:** grow n3xu5d's own forum (already
no-JS and on our IdP) toward Reddit/Dread features, accepting the duplicated effort.

Our current forum stays as is until then.

## Follow-up, same day: alternative front ends

| Front end | Language | Licence | State (2026-11-04) | No-JS? |
|---|---|---|---|---|
| **lemmy-ui-leptos** (LemmyNet, official) | **Rust** (Leptos) | AGPL-3.0 | early; last feature work Sept 2025, dependency updates since | **its stated goal:** with JS and WASM disabled, browsers "must be able to read and interact with all core features"; then progressive enhancement |
| mlmym | Go | AGPL-3.0 | old-Reddit style; quiet since May 2025 | not stated |
| Photon, Alexandrite | Svelte | AGPL-3.0 | active | JS-first by design |

**lemmy-ui-leptos today** (from its source, not a build): login and logout, post listings,
voting, reporting, post actions and showing comments, creating a community, themes. Its forms are
Leptos `ActionForm`s (plain HTML forms posting to server functions), so these should work
without JavaScript. **Missing:** sign-up, creating posts, replying, moderation, settings,
OAuth sign-in. **It targets Lemmy's 0.19 API** (`lemmy-client` 1.0.5 pins `lemmy_api_common
=0.19.8`), so OIDC and private communities (Lemmy 1.0) need a port to the 1.0 API first. Not
run: building it needs `cargo-leptos`, a WASM target and an npm/Tailwind toolchain; the no-JS
claim is checked in the code, not yet in a browser.

## Revised recommendation (D-30)

**Contribute to lemmy-ui-leptos instead of writing our own front end.** Its stated goal is our
requirement, it's Rust, and it's Lemmy's own; what it lacks is exactly our work list:

1. Port to the Lemmy 1.0 API.
2. Sign-up, creating posts and replies, as `ActionForm`s that work without JavaScript.
3. OIDC sign-in that starts from a plain link (server-side PKCE), so Tor Safest can sign in.
4. Moderation pages (queue, reports, bans, modlog), needed before any directory listing.
5. No IP logging by default; a theme hook for n3xu5's themes.

Through the upstream pipeline (`upstream/lemmy/0001`): talk to the maintainers first, since
their roadmap decides the order. Nova approves anything posted under her account.
