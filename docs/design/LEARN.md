# Learn: the whole stack as courses (plan, 2026-11-12)

Nova, 2026-11-12: *"I thoroughly want to Code to Course skill our whole stack (code and standards
and all) and make those part of the docs. This probably deserves a new Learn tab that'll currently
be Docs (Live WIP) and OpenCampus (Not live, current charter draft only published part)."*

## 1. The tab

A public page, **`/learn`**, on the co-op site, linked from the homepage nav (`home.html`) and from
the signed-in app nav (`apps/mod.rs` `Nav`). No account needed. Two sections:

| Section | State | What's there |
|---|---|---|
| **Docs** | live, marked *work in progress* | one interactive course per part of the stack, each saying which commit it was built from |
| **OpenCampus** | not live, marked so | its charter draft only (`WebDev/opencampus/docs/CHARTER.md`); nothing else until it deploys |

Served by n3xu5d from `static/learn/` (one folder per course), so it ships with the server in the
weekly window like any other page.

## 2. The courses

Built with the `codebase-to-course` skill, one per area, in this order (most-used first):

| # | Course | Sources |
|---|---|---|
| 1 | **How n3xu5 works**: one request traced through the server | `n3xu5-rs` (an Oct-28 course exists in `~/DevOps/_courses/n3xu5-rs`; rebuild it, the code moved a lot) |
| 2 | **Your keys**: how encryption works without you setting anything up | `docs/design/KEYS.md`, `crates/client`, `crates/pgp`, `static/js/udk.mjs` |
| 3 | **Sign in with n3xu5, and building a site on it** | `docs/SSO.md`, `crates/oidc-rp`, `crates/site`, `clients/web/oidc-rp.mjs`, `docs/design/SITES.md` |
| 4 | **The standards**: why n3xu5 competes on standards | `~/DevOps/STANDARDS.md`, Vault `00-core/charter.md`, `standards-system.md`, `docs/design/SLIM.md` |
| 5 | **How the work gets done**: briefs, cheap models, the gate | `~/DevOps/WORKFLOW.md`, `AGENTS.md`, `scripts/gate.sh`, `tasks/` |
| 6 | **The forum and Lemmy** | exists (`~/DevOps/_courses/lemmy`, Nov 5); check it and move it in |
| 7 | **Sneakernet**: n3xu5 over sticks, paper and drops (added 2026-12-23) | `docs/design/SNEAKERNET.md`, `docs/design/SNEAKERNET-DROPS.md`, `crates/web/src/apps/sneakernet.rs`, the `n3xu5-art/sneakernet` repository |
| later | one per other repo as it moves to Rust (D-33): forge, OpenCampus, S-IDE, LittleBrother | each repo |

Each course is rebuilt when its sources change enough to make it wrong; its first page names the
commit it describes, so a stale one is visible.

## 3. Rules every course meets before it's published

1. **The site's CSP.** No inline scripts or inline event handlers (`onclick=`). The skill's output
   has about fifty; a build step moves them into `main.js` as listeners. Checked by a test that
   fetches each course and finds none.
2. **Readable without JavaScript** (Tor Browser at Safest, D-28): the text, code and diagrams are
   there; only quizzes and animations need JS.
3. **Accessible** to the house standard (`a11y` practice): headings in order, alt text, contrast,
   keyboard use. Checked with `scripts/contrast-audit.js` and a keyboard pass.
4. **Nothing private:** no secrets, no member data, no SQL naming a member, no paths to private
   material, nothing from the Vault above its information class allows (C0 only, unless Nova says).
   Read by Claude before publishing; publishing is Nova's call each time.
5. **True to the code at its commit:** every code excerpt is copied, not paraphrased, and the build
   step checks that each excerpt still appears in its file.

## 4. Who does what

Generating a course is long and token-heavy, so it runs as a subagent per course (Sonnet: it needs
judgment about what to teach), from a brief naming the sources and the rules above. Claude reviews
each for rules 3.4 and 3.5; the CSP and no-JS checks are automatic. The `/learn` page and serving
are a small n3xu5d change (an `O` task from a brief).

**The rule for every project (Nova, 11-12):** until a project is live, its core document (its
charter, or whatever its central document is called) is the only thing published about it. Courses
about a project's code wait until it's live.

## 5. Open

- **Answered 11-12:** OpenCampus gets its own charter (drafted, `docs/CHARTER.md` there), not one of n3xu5's.
- **Answered 12-14:** `n3xu5-rs` is public on GitHub (`n3xu5-art/n3xu5-rs`, Nova's choice), so
  links to its source work for anyone. Courses still embed what they show, since other repos they
  draw on may not be public. (Was: courses link to source on private Gitea, so readers without
  access see dead links.)
