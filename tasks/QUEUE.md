# The queue: what's ready to run, cheapest hands first

Read this before starting work. Take the first row you're allowed to take (`Who`), do it the way
`~/DevOps/WORKFLOW.md` says, move the row to "Done" with the commit, and stop at anything marked for
a stronger model: add a line under "Parked for review" instead of deciding it yourself.

**Who:** `O` OpenCode free model, from the brief, through `scripts/oc-run.sh` ·
`H` Haiku subagent · `S` Sonnet subagent or session · `C` the strongest model available (design,
cryptography, sign-in code) · `N` Nova.
**Reviewer** is who reads the result before it's committed: one step up from who did it, and `C`
for anything under "Always the strongest model" in `WORKFLOW.md`.

## Ready

| # | Task | Who | Reviewer | Brief | Notes |
|---|---|---|---|---|---|
| 1 | `just check` in `change-jar` and `sensitive-archive` | H | S | Do what `Native/littlebrother/justfile` and its `AGENTS.md` did: a gate that passes today, nothing in the app changed | **Waits on Nova:** both hold another session's uncommitted work (and sensitive-archive the archive itself). Never run anything that needs root, a key, or the network |
| 3 | Stale pointers to `WebDev/n3xu5` | O or H | S | `docs/ARCHIVE-JS.md` step 4 | **Waits on step 3 (the archive itself, Nova's decision 4).** Checked 11-12: n3xu5-rs's 24 pointers are all still true while the repo is the live reference source. One repo per run; docs only |
| 7 | D-44 step 2: set `sealed::WRITE_V2`, which starts the startup re-seal. **Only after step 1 is live (11-18)** | C | C | `tasks/00-RESTACK.md` D-44 | Step 1 committed 11-12 (`5a31c16`) but **not live** (checked 11-26: not in live `31d80fc` nor `release/games`); waits for the deploy that ships `main`. Step 3 (drop chacha) a week after step 2 |
| 30 | AutoCraft pilot phase 1, first run: track `storytold/artcraft` and `storytold/figcraft`, sync, embed, then pipeline on and `runner serve` watched, through `~/DevOps/bin/autocraft-pilot.sh` | C | C | `~/DevOps/docs/AUTOCRAFT-PILOT.md` "Set up" | **Waits on Nova's read-only GitHub token** (Nova's Steps). Installed 11-25, pipeline off |
| 40 | RS-118: the site rules in `crates/core` (paths, types, manifest, lookup, note checks) for member sites (D-53) | O | C | `tasks/TASKS.md` RS-118 | First of D-53's builds; no IO |
| 41 | RS-119 to RS-123: member sites for WebCraft (migration, site token, API, hosts, approval gate) | C (121, 122: S) | C | `tasks/TASKS.md` RS-119–RS-123 | Sign-in, a migration and the go-live gate: strongest model (WORKFLOW §3). 121 and 122 after 118–120. Unblocks WebCraft WC-16g |
| 42 | RS-124: member sites in production (reserve `drafts`, Caddy certificates, DNS, register `webcraft`) | N | C | `tasks/TASKS.md` RS-124 | **Waits on rows 40–41 and Nova's answer on `docs/design/MEMBER-SITES.md` §13 Q1 (the addresses).** Wednesday window, her go per step |

## Waiting on Nova

| What | Where the steps are |
|---|---|
| Archiving the JS site, D-37: your go for the D1/R2 export, then deleting the dormant Workers and p0rkch0p-intake's (D-45) in the 11-25 window; archiving the GitHub repo in its settings | `docs/ARCHIVE-JS.md` |
| Restore a backup downloaded from B2 | `docs/RUNBOOK-b2-restore.md` |
| The weekly deploy, Wednesday 01:00 ET | `docs/RUNBOOK-weekly-deploy.md` |
| Where Jellyfin runs, how big the library gets, whether friends watch, the VPS's bandwidth (facts only you know; the design questions are D-41) | `docs/design/MEDIA.md` §4 |
| Governance path | Vault `00-core/governance/governance-options.md` |
| Register n3xu5 as an electronic service provider with NCMEC's CyberTipline, so CP-11 reports can be sent automatically | content-policy CP-11 Exceptions |
| Review OpenCampus's charter draft before it's published | `WebDev/opencampus/docs/CHARTER.md` |
| AutoCraft pilot: a read-only GitHub token in its own gh folder (go and Claude login done 11-25) | `~/DevOps/docs/AUTOCRAFT-PILOT.md` |
| The addresses for member sites WebCraft publishes to: `<name>.<handle>.n3xu5.art` live, `<secret>.drafts.n3xu5.art` for drafts (D-53, provisional) | `docs/design/MEMBER-SITES.md` §13 |
| Which `information-classes` ladder wins: `00-core/information-classes.md` (public/walled/shared/private/sensitive/secret) or `40-reference/information-classes.md` (reference/business/personal/…). Same C0–C5 labels, different meanings; both are in use, so `[[information-classes]]` is ambiguous | Vault `00-core/reports/eightfold-audit-apparatus-2026-11-27.md`, finding 2 |
| Post upstream drafts 0005–0008 (web gateway, `release.json`, open links, LightCraft/PhotoCraft bridges) where each says, or tell C which to drop. 0008 asks PhotoCraft to review open work, not duplicate it | `upstream/artcraft/0005`–`0008` |

## Needs the strongest model (don't start these with less)

| Task | Why |
|---|---|
| Sign-in at `sso.n3xu5.art` through upstream providers (D-49: most verifiable methods beside n3xu5's own: any OIDC provider, GitHub OAuth; account linking, what upstream learns, recovery). Design first, then briefs; turning it on is a Wednesday production change with Nova's go | `tasks/00-RESTACK.md` D-49, `docs/SSO.md` |
| Uploads are buffered before the quota check (audit 9) | Needs a streaming design |
| Browser crypto onto Rust through WebAssembly (PLAN 4.1) | The largest piece; design first |
| Federation ladder step 1: pinned, reproducible build and published hashes (`FEDERATION-TRUST.md`) | Changes the deploy build |
| Encrypted n3xu5 Drive adapter for `craft-cloud`, with a generic OIDC sign-in (CONNECTORS.md §2 Stage 2, §3.2) | Crypto and sign-in; design note first |
| JMAP on n3xu5d for MailCraft (read-only first, old mail as inline PGP, OIDC token through `mailcraftJmap.secret`); a page key holder proposed to MailCraft #30; email-gate keeping the whole message (D-51, `MAILCRAFT.md` §3) | Sign-in and encrypted mail. **JMAP design note written 11-27: `docs/design/JMAP.md`** (build order and who writes what in its §7; `token.rs` is this tier's). Key holder and email-gate still need theirs |

## Parked for review

*(A weaker model that hits a judgment call writes one line here: date, task, the question, what it
did meanwhile. The next stronger session answers and removes it.)*

- **11-12, CP-11 review (C), for Nova:** a guest's `/report` of kind child-abuse naming `@handle` holds that member's *whole site* and blocks their account deletion, until an admin lifts it. Rate-limited, but anyone can freeze any member's site this way. Options: (a) keep (the policy says hold at once); (b) a bare handle only alerts, and only a page address holds that page; (c) (b) for guests, (a) for signed-in reporters. C leans (c). Nothing changed meanwhile.

## Done

| Date | Task | Who | Commit |
|---|---|---|---|
| 11-28 | Row 35, Stage 0 Open in desktop app: every Craft, LibreOffice and Krita type; a per-device "I have the desktop apps" preference orders Drive's menu and /files. Browser-checked in a harness; Drive's order with a real member not checked | C (small; done directly) | `de1fabb` |
| 11-27 | Row 33, the first weekly Craft bump: 11 apps to their newest releases for 12-02, each checksum-verified; bridge contract unchanged; browser-checked locally under the office CSP (OFFICE.md). The bump is now runbook "Before" step 5. Not checked: a Drive save on the new WordCraft/DeckCraft/PdfCraft | C (fetches and checks) | `55dc9bc` |
| 11-27 | RS-117 the arena: Contest for checkers, placing games and Collection Deck; first/random/engine players; threads; Elo ladder and report; `examples/arena.rs`. Review: the spec's `engine` player was missing, added via `Contest::engine_move`. 10k experiment in ARENA.md §7: 3,741 checkers games/s on 12 threads | O; reviewed and fixed by C | `f95a4cd` |
| 11-27 | Row 39 (D-52): abuse reports slow a member's sends to one a minute after 3 signed-in reporters with week-old accounts, within 30 days; admin clears or upholds on `/admin/members`; operator alert names no one. Reports now also name members by mail address. Defaults are the agent's (`docs/design/ABUSE-SLOWDOWN.md` §9) | C | (this commit) |
| 11-27 | Row 34: `office.mjs` opens with Drive only for a known `craft-web-host` contract major ("1"); any other stays open unlinked, says why, offers a decrypted download. Browser-checked with a two-origin harness and fake builds | C (small; done directly) | `92066a8` |
| 11-27 | Row 36: upstream drafts 0005–0008. They found CONNECTORS.md wrong: LightCraft 0.21.1 has its own bridge (lightcraft#2270); PhotoCraft's is in progress upstream. Docs corrected. Next for us: try pinning LightCraft 0.21.1 | Sonnet; C checked | `eced282` |
| 11-27 | RS-112 downloads stream from the store (files, mail objects, portal media without Range), Content-Length from the size (D-47). Review: a media object vanishing mid-request now answers 404, not a length with no body. Gate 617/617 | O (run cut off); finished and reviewed by C | `bf743b2` |
| 11-27 | Charter §6 ruling 3, the Eightfold audit of the nine standards documents: only declutter-system exits (8/8); the apparatus as a whole holds 1/8 (overlapping definitions, mutual governance, `class-check.sh` cited in 9 docs and never built). Two contradictions fixed on the spot (standards-system's stage, the meta-layer's "unbuilt"); the rest are each doc's next Nigredo | Sonnet; C checked the four main findings | Vault `00-core/reports/eightfold-audit-apparatus-2026-11-27.md` |
| 11-27 | RS-111 uploads refused before they're read (declared size, quota, disk), one at a time per owner, four bodies in memory, 10,000 files per member and per group (D-47). Review: group uploads were buffered by the `Bytes` extractor before every check; now `Body` unread. OpenCode's 11-18 run had stalled; rerun 11-26 | O; reviewed and fixed by C | `f93bd0e` |
| 11-26 | Row 38: MailCraft 0.15.0 pinned (signature checked) and on `/apps` (D-51 step 1) | C | this commit |
| 11-26 | MailCraft survey (D-51): `docs/design/MAILCRAFT.md` | C | this commit |
| 11-28 | WebCraft WC-16a: review marks (fill, ask, note, slot) and edit roles (free, content, locked) with a handover switch in the core crates; only the designer's own code path sets roles or handover (`designer` is never read from JSON, so MCP and the CLI can't unlock a design); while handed over the theme, fonts, breakpoints and code are the designer's; plain refusal sentences. Review: a new page or a copy could still bring code in. Gate passes, goldens unchanged (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `5c0a335` |
| 11-28 | WebCraft WC-14e3: pages with both a layout and code: Astro, Eleventy, Jekyll, Hugo and askama write the page's own content at the marker inside their layout (Astro wraps the code's markup in `<Base>`), and the importer follows the layout to match. Checked: gate, 30 real checks; built home pages read: one header, title, stylesheet in Astro, Eleventy, Hugo, Jekyll. Pushed from the worktree (the main checkout holds WC-15a's uncommitted work) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `f1ec9e4` |
| 11-28 | WebCraft WC-14e2: Hugo sites and askama templates open (Go templates and Jinja as dialects of the one reader; Hugo's baseof, partials and `define "main"`; a page with its own template is page code; askama pages are templates that extend and aren't extended or included); Hugo export writes `locale`. Review: the no-pages message named React folders for every site kind. Checked: gate, 26 real checks, 13 hostile files ≤0.22 s release; fixture opened through the CLI, not the desktop editor. Follow-up: coded Hugo pages show the base's parts twice (older export behaviour, same design call as Astro and Jekyll) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `ea67405` |
| 11-27 | WebCraft WC-14e1: Eleventy and Jekyll sites open (Nunjucks and Liquid dialects in the one template reader: regions lexed once, blocks paired by stack, unbalanced blocks make their element code; layouts and includes followed; front matter title/layout/permalink, the rest reported); Eleventy pages with code no longer build empty (`{% block content %}` in base.njk). Checked: gate, 24 real checks, 14 hostile files ≤0.35 s release under load; fixture opened through the CLI, not the desktop editor (another window had focus) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `35c9b98` |
| 11-27 | WebCraft WC-14d2: Astro projects open (front matter; expressions with markup through the brace scanner; layouts with a title prop read as the shell; `_`, Markdown, endpoints, dynamic routes reported). Built twice by mistake: the other session's version landed, the WebCraft session's unfinished copy stays on `oc/WC-14d2` for Nova. Checked after landing: 12 hostile 120 KiB files open or are refused in ≤0.54 s release; tricky valid spans exact. Follow-up in gaps: a page with a layout and code of its own loses the layout on export. Not opened in the desktop editor (`WebDev/webcraft`, gitea only) | Opus session; C reviewed | webcraft `6e01d7e` |
| 11-26 | WebCraft WC-14d1: Vue and Svelte projects open (own template reader into the JSX tree; Vite, Nuxt, SvelteKit, `src/App.*`); Vue `v-pre` only on elements holding no island. Review: a followed component's unreadable `<style>` (scss, `:deep`) was lost, now it stays an island. Real checks pass; opened in the desktop editor 11-26; dedent no longer quadratic on one long line (`2f3a9f0`) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `6e9c09e` |
| 11-25 | AutoCraft: code read (writes, sandbox, config) and install, pipeline off | C, S | DevOps `4974d1e`, `73799b5` |
| 11-25 | WebCraft WC-14c1: TSX as a code syntax; React and Solid write TypeScript projects (tsc-checked) when the site holds TSX code (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `0340016` |
| 11-25 | WebCraft WC-14c2: opening React, Preact and Solid projects (JSX and TSX) with `oxc` through the HTML importer; islands and page code for the rest; review fix: parse on a stack sized to the file, since oxc recurses unbounded (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `9932d1d` |
| 11-25 | WebCraft WC-14b2: islands and page code in the editor; export report (kept code, unmapped Tailwind) shown in editor and CLI. Review: typing group on SetIsland/SetPageCode (one undo per stay) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `0f2d1e7` |
| 11-25 | WebCraft WC-14b1: code islands (9 syntaxes) and page code through model, edit, export, check; verbatim in own target, comment and report elsewhere; page code wraps the whole body (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed | webcraft `dabaf29` |
| 11-20 | WebCraft WC-14a: export into an existing project (manifest of hashes; edited and project files kept, new version beside; no links, no deletes) (`WebDev/webcraft`, gitea only). Review: identical project files not claimed | Sonnet; C reviewed | webcraft `73190e1` |
| 11-20 | WebCraft WC-12d: Tailwind 4 utility classes out (any target) and in (importer), one table both ways; computed styles equal in headless Chromium at every width, light and dark (`WebDev/webcraft`, gitea only). Review: label names the format | Sonnet; C reviewed the table and importer | webcraft `3b1e54a` |
| 11-20 | WebCraft WC-12c: component targets (React, Solid, Vue, Svelte, Web Components), each page rendered by its framework's own server renderer and matching the plain export (`WebDev/webcraft`, gitea only). Mutation-checked | Sonnet; C reviewed | webcraft `7e59681` |
| 11-20 | WebCraft WC-12b built with the real tools (Eleventy, Hugo, Jekyll via podman, Astro, askama; installed in `~/.cache/webcraft-tools` with Nova's go). Fixed: both braces inert, Hugo generator meta off, test isolation (`WebDev/webcraft`, gitea only) | C | — | webcraft `c76298d` |
| 11-20 | WebCraft WC-12b: template targets (Eleventy, Hugo, Jekyll, Astro, askama), `export --target`, Export dialog format (`WebDev/webcraft`, gitea only). Golden folders read; real builds wait for tools (Nova's go to install). Review: labels name the format, per naming.md | Sonnet; C reviewed | webcraft `3c1be26` |
| 11-20 | WebCraft WC-12a: the site IR (HTML is one renderer of it) and shared parts (`WebDev/webcraft`, gitea only). Golden files untouched; property test vs the old writer | Sonnet; C read every line outside tests | webcraft `881e231` |
| 11-20 | WebCraft WC-11b: `webcraft-cli mcp` to the open editor on craft-control (document tools; files and headless wait for craft-libs `confine`, WC-11c) (`WebDev/webcraft`, gitea only). Review: agents opt-in, app's own consent works without the suite flag. Driven by hand over MCP | Sonnet; C reviewed the control channel and token | webcraft `2541fd5` |
| 11-19 | WebCraft WC-11a: commands as JSON, published schemas, `webcraft-cli` check/apply/import/schema, suite binary names (`WebDev/webcraft`, gitea only). Review: one folder reader in webcraft-import for editor and CLI | Sonnet; C reviewed | webcraft `2cf578b` |
| 11-19 | WebCraft WC-10b: the editor offers only what fits (trial commands; Insert inside an empty container; moves and Tag box with reasons) (`WebDev/webcraft`, gitea only). Review: main must be hierarchically correct, one per page | Sonnet; C reviewed | webcraft `a2b8d73` |
| 11-19 | WebCraft WC-08d: File → Open Site Folder… (`WebDev/webcraft`, gitea only). Real editor via the KDE picker: exported site opens with everything kept; hand-written page lists what wasn't. WC-08 complete; RFC still unposted | Sonnet; C reviewed | webcraft `e921fdd` |
| 11-19 | WebCraft WC-10a: content rules (what each element may hold) in model, file, edit, export, importer (`WebDev/webcraft`, gitea only). Review: strays in lists/rows wrapped, not moved out; left-out text kept as a paragraph. Editor refuses a box moved into a paragraph | Sonnet; C read every line outside tests | webcraft `3f58b15` |
| 11-19 | WebCraft WC-08c: the importer, `export::read_decls`, `style::unresolve`, export-then-import property test (`WebDev/webcraft`, gitea only). Found: `p` holding blocks writes invalid HTML; font-size rounding; empty titles (in gaps.md) | Sonnet; C read every line outside tests | webcraft `83bc703` |
| 11-19 | WebCraft WC-08b: stylesheets and the cascade in `webcraft-htmlread` (selectors, media, `var()`), shaped for craft-html (`WebDev/webcraft`, gitea only; RFC updated, not posted). Review: invalid custom properties fall back as CSS does | Sonnet; C reviewed as a craft-libs maintainer | webcraft `3ab357d` |
| 11-19 | WebCraft WC-08a: `webcraft-htmlread`, a model-free element tree from HTML, shaped to move into craft-html (`WebDev/webcraft`, gitea only; RFC not posted) | Sonnet; C reviewed as a craft-libs maintainer would | webcraft `ffeeaec` |
| 11-19 | WebCraft WC-05b: colours in the editor (one paint picker, Colours table, new-site tokens, Light/Dark canvas) (`WebDev/webcraft`, gitea only). Real editor: Brand with a dark value on the header, Dark canvas, export checked in light and dark browsers. WC-05 complete | Sonnet; C reviewed | webcraft `9b43bbb` |
| 11-19 | WebCraft WC-05a: typed colours (craft-color), colour tokens with dark values, theme on every page, contrast check (`WebDev/webcraft`, gitea only). Golden diff only `:root`/`body`; exported page white in a dark-mode browser. Review: `light dark` only when a used token has a dark value | Sonnet; C read every line outside tests | webcraft `888168e` |
| 11-19 | WebCraft export: one class for identical rules whatever the names (was name and rules; three drawn boxes wrote three classes). Nova chose it (`WebDev/webcraft`, gitea only). Golden files unchanged | C | — | webcraft `b535018` |
| 11-19 | WebCraft WC-07l: sizes after Lay out (empty boxes keep drawn size) and one meaning for "Fill up to" (`RowMax` = `flex: 0 1 Npx` along a row; full width up to the cap for images and unstretched columns) (`WebDev/webcraft`, gitea only). Real editor: three boxes laid out at 100 × 48, image 375 wide. Review replaced `flex: 1 1 0`, which left boxes 0 wide | Sonnet; C read every line outside tests | webcraft `66ff70b` |
| 11-19 | WebCraft WC-07k: drawing and Lay out in the editor (make a drawing, draw/move/resize boxes by pointer, keys and fields, Lay out dialog with the proposal previewed; SetDrawn undo groups) (`WebDev/webcraft`, gitea only). Real editor: About made a drawing, three boxes drawn, one moved by keys, laid out, accepted, undone. Review fixed click-to-focus on the canvas, faint edges on drawn boxes, an unnamed element in the export sentence. WC-07 is complete | Sonnet; C read the edit change line by line | webcraft `17baed7` |
| 11-19 | WebCraft WC-07j: drawn elements in the core crates (`Layout::Free`, `drawn`, one drawing rule in model and file; Unlayout, SetDrawn, Draw, ApplyProposal in edit; export refuses NotLaidOut; preview places drawn boxes) (`WebDev/webcraft`, gitea only). A drawn site opened, saved and reopened in the editor; the CLI refuses it and a broken drawing | Sonnet; C read every line outside tests | webcraft `877ad09` |
| 11-19 | WebCraft WC-07i: pages list and Site menu, Problems that open their element, Site settings dialog, area sizes by keyboard and remembered; EditSite in edit, element paths on check problems (`WebDev/webcraft`, gitea only). Looked at in the real editor: add, rename (link followed), refused remove, bad language, new breakpoint, sizes kept across a restart | Sonnet; C read the edit and export changes line by line | webcraft `370a89b` |
| 11-18 | WebCraft WC-07h: the code view (HTML and CSS, selection highlighted, from export's line map; looked at with the h1 selected) (`WebDev/webcraft`, gitea only) | Sonnet; C read the export change line by line | webcraft `639e99a` |
| 11-18 | RS-116 four-in-a-row and reversi (`/games/four`, `/games/reversi`), one placing-games module; looked at in a browser, dark and light | O stalled twice; written by C | `19f2a5c` |
| 11-18 | Games designs: rating standard (three Elo levels), arena (RS-117 briefed), map and deck-building games, achievements; games-only release branch for 11-25 | C | `7376899` `7d67654` `119bf53` |
| 11-18 | WebCraft WC-07g: the canvas (page at a width, live width slider, breakpoint marks, selection, a node per element; looked at at 375 and 1024) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed (preview now places text; canvas opens at 375 so edits start at all widths) | webcraft `0b025ea` |
| 11-18 | WebCraft WC-07f: the properties panel (element, layout, size, style, per-breakpoint layout and width, one undo step per drag; looked at with the h1 and header selected) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed (removed copied style and link rules: one shared function each) | webcraft `d2ff27c` |
| 11-18 | WebCraft WC-07e: the layer tree (WAI-ARIA tree view, keyboard moves, Insert menu, Image asks alt first; opened on X11 and looked at) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed (added AccessKit Click/Expand/Collapse on rows) | webcraft `befd384` |
| 11-18 | WebCraft WC-07d: the editor window (shell crates, F6 regions, menus, files, undo; looked at on X11) (`WebDev/webcraft`, gitea only) | Sonnet; C reviewed (edit gains can_undo/can_redo, save split so a failed write stays edited) | webcraft `f17d2da` |
| 11-18 | WebCraft WC-07a `edit`, 07b `style`, 07c `preview` with taffy and export's base rules (`WebDev/webcraft`, gitea only). Preview matched a browser to 0.1 px on every non-text box | Haiku built each; C reviewed (page links on rename/remove, one MAX_DEPTH) | webcraft `e9ebdee`, `330a787`, `b0e42c8` |
| 11-18 | WebCraft WC-06 reflow: design (`docs/reflow.md`), then 06a rows and columns, 06b grids, 06c cuts, 06d property tests (`WebDev/webcraft`, gitea only) | C designed; Haiku built each; C reviewed (two rule fixes, one gap fix) | webcraft `57c5299`, `28da106`, `15d78f2`, `43ec0c5` |
| 11-18 | WebCraft WC-01 to WC-04: page check, figure/quote/table elements, `.webcraft` save and open, `webcraft export` (`WebDev/webcraft`, gitea only) | O stalled on WC-01; all four by Haiku, reviewed by C | webcraft `4e3826b`, `ed69d90`, `e399201`, `c6fb11c` |
| 11-18 | RS-115 caps: 50 groups, 200 posts a day, disk guard on each (D-48) | O stalled; written by C | `f711520` |
| 11-18 | RS-110 one Markdown renderer (D-42); review closed `/\\host` page links | O; reviewed by C | `fb67aed` |
| 11-18 | RS-109 one JSON reply helper (D-43); `chat.rs` keeps its own (CORS header) | O; reviewed by C | `413be6b` |
| 11-18 | Native sign-in's loopback wait (audit 11-12, 15): only a `/callback` with the right `state` ends it; strays answered and ignored; 5 s per connection, 8 KiB line, 10 min overall; cancel needs the Canceller's secret; an IdP `error` ends it | C | `438b784` |
| 11-18 | Core critique ruling 21: `scripts/review-check.sh` in the gate; WORKFLOW §3 commits carry `Reviewed-by:` | C | `1c57548` |
| 11-18 | Core critique rulings 6 and 8: SD-14 warns below 1.0.0 (all ten 0.x standards now show it); `--report` has an "enforced by" column; 32 tests pass | H; rerun and read by C | Vault (not in git) |
| 11-18 | D-40 MythOS `LICENSE` (GPL-3.0-or-later) and `package.json` licence field; pushed to gitea only | C | MythOS `62554d8` |
| 11-18 | RS-114 nine small fixes from the 11-12 audit | O; reviewed by C | `2c8696f` |
| 11-18 | Pin the newer Craft apps (7 bridged; DeckCraft, FigCraft and FilmCraft open from Drive); DeckCraft and GridCraft checked in a browser | S; reviewed and browser-checked by C | `e83c31e` |
| 11-18 | RS-108 the audit's last small bounds; review trimmed `to` | O; reviewed by C | `b5eedd6` |
| 11-12 | RS-113 Collection Deck at `/games/collection` (played in a browser by C; your own solves now said aloud) · `oidc-rp` transport: timeout, no redirects, 256 KiB cap · audit of `apps/` (15 findings, 9 briefed as RS-114) · plan to 12-30 (PLAN §7) | S, C; reviewed by C | `dca70c6` `c943e12` `ac583c5` `b4b5175` `62cc944` |
| 11-12 | All 14 standards conform to `n3xu5.standard-document` (10 converted today, each check given one function per rule, identical results on real records); the core critique ruled | H x10, S; reviewed by C | Vault (not in git); DevOps `6ccc8be` |
| 11-12 | D-44 step 1 (sealed secrets read AES-GCM too) · D-38 tree record in the gate · D-36/D-46 runbook checks | C | `5a31c16` `1af6e84` `409540f` |
| 11-12 | RS-107 Matrix client discovery (OpenCode stalled on its first shell call; written by C) | C | `af70cf2` |
| 11-12 | Content policy CP-11 in n3xu5d: hold (451, kept unchanged), alert (event number only), log (no content), `/admin/safety` draft; migration 0030 | C | `0ef857a` |
| 11-12 | TelevisionTimeMachine fixture tools in Rust, byte-identical output (D-33 wave 1) | H; reviewed by C | TTM `21f8cc2` |
| 11-12 | The 29 "listed, not found" routes sorted: 8 retired, 18 served another way, 3 owed | S; checked by C | `4a1527b` |
| 11-12 | `n3xu5.standard-document` 0.1.0 (18 formal rules, check, 27 tests, compliance report); media-record 0.2.1 and script-transcript-record 0.3.1 check paths fixed | C, reviews S/H/S | Vault (not in git) |
| 11-12 | Learn courses 2 to 6 (keys, sign-in and sites, standards, how work gets done, forum and Lemmy) | S x5; reviewed by C | `7f3fd3c` |
| 11-12 | `/learn` (Docs + OpenCampus charter), course 1 "How n3xu5 works", publishing-rules test | C, S; reviewed by C | `01f2023` |
| 11-12 | OpenCampus server in Rust on `n3xu5-site`; enrollments keyed on `sub` (decision 0009); charter draft | S, C; reviewed by C | opencampus `c084100` `90f58f1` `c475392` `2a0054d` |
| 11-12 | S2: `crates/site` and `docs/design/SITES.md`, one way to run a site; n3xu5d shares its headers and cookie reader | C | `cc68338` |
| 11-12 | S1: `crates/oidc-rp`, Rust sign-in for ported sites; n3xu5d's `rp.rs` verifies with it | C | `e1432f2` |
| 11-12 | forge CLI and LicenseInjector CLI in Rust (D-33 wave 1) · TelevisionTimeMachine docs onto the Rust stack | H, C; reviewed by C | forge `aa5d9cc` · LicenseInjector `6fb7233` · TTM `65f5d52` `d9f20a7` |
| 11-12 | One constant-time compare (`n3xu5_auth::ct_eq`), one RNG path (`getrandom`) | C | `f075b1b` |
| 11-12 | `just check` gates: opencampus (C), forge (H), s-ide (H) | H, C; reviewed by C | opencampus `558604a` · forge `fd0d870` `ab0472b` · s-ide `5d52c1d` |
| 11-12 | OpenCampus sign-in onto OIDC (in `WebDev/opencampus`) | H, reviewed by C | `adcad43` |
| 11-12 | RS-103 one copy of each helper (`util.rs`) · RS-106 text size | O, reviewed by C | `cd1aa8a` `dd55942` |
| 11-11 | RS-97 attachments in the app · RS-98 audit bounds · RS-99 accessible shell · RS-100 routes list · RS-101 looks | O | `5ab13f4` `d670fae` `62568c2` `75777a7` `8d482f1` |
