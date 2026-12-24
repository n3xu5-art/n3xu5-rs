# WebCraft: what ArtCraft already has (PLAN-2026-11 row 0.7)

**State:** survey done 2026-11-18. **Repo started 11-18:** `~/DevOps/WebDev/webcraft` (Gitea
`n0v4p4x/webcraft`, private; nothing on GitHub). **Now** its pull requests and CI are on GitHub at
`n3xu5-art/webcraft` (`docs/deploys/2026-12-16.md`); its visibility there isn't checked here. Its MVP design is `docs/design.md` there, its
briefs `docs/gaps.md`. First slice: own site model plus HTML/CSS export, gate green. The two
ArtCraft comments are posted; the maintainers haven't answered.

**The idea (Nova, 11-07, decided):** a WYSIWYG web design app in the spirit of Macaw. You draw a
page visually and get clean, semantic HTML and CSS you own. It should open any kind of web design
file and later grow a Blender-style node graph for the backend. It's a separate app (not a mode of
another app), built mostly from ArtCraft's parts, and offered to ArtCraft as a community project
following their rules. Clean room means Macaw's public videos and docs only, never its code or
assets.

## 1. The headline: ArtCraft's community already asked for this

Three open requests, none started:

- **storytold/artcraft#2133**, "[App Request] SiteCraft – an open-source Webflow/Framer alternative"
  (matbrgz, 10-11): drag blocks to make a site, get plain HTML/CSS. Its market note ranks it
  "Tier 3, needs the core apps first".
- **storytold/artcraft#2220**, "[App Request] Adobe Dreamweaver Alternative" (10-12, 15 comments):
  people want visual and code editing side by side, a local preview, and file/FTP management.
- **storytold/artcraft-services#170**, "WebCraft – an open-source Dreamweaver alternative" (10-20).
  A maintainer folded it into #2220 as a duplicate. **The name "WebCraft" has already been used
  there**, for the same kind of app.

Also relevant: **#2183** proposes folding apps into fewer apps with modes; **figcraft#260** asks
for a free Framer/Webflow-like path from FigCraft.

**Found by the AutoCraft pilot (11-26, `~/DevOps/docs/AUTOCRAFT-PILOT.md`):**

- **Four requests, one answer.** Besides #2133 and #2220, **artcraft#2637 "DreamCraft"** (10-28)
  asks for the same Dreamweaver version in one line, and **figcraft#260** is the closest match to
  #2133 in either repo. None of them has been joined as a duplicate yet. Our comment should name
  all four, so one WebCraft plan answers them together.
- **How AutoCraft sees them today:** #2133 and #2220 are both labelled "plugin candidate" at
  priority P4; #2133 also carries "needs decision". ArtCraft's roadmap index (**#2174**) lists
  #2133 with Singlelink and Upptime as parts to borrow.
- **A second use of the name:** **artcraft#2439, "WebCraft Analytics"** (10-17, no body) asks
  for an SEO, heatmap and session-recording app. With artcraft-services#170 above, that makes two
  earlier uses of "WebCraft". Settle the name with ArtCraft before announcing; session recording
  also falls short of our privacy bar, so we wouldn't want to be mistaken for it.
- **Requests a site builder could also serve:** PortfolioCraft (#2173), ShopCraft (#2153),
  PostCraft (#2146), and figcraft#2539 (a view-only web build that opens a file from a URL).

What it means for us: WebCraft isn't a new idea we'd pitch cold. It's an answer to open requests,
so the upstream-first move (UPSTREAM.md, D-24) is to **join #2220 and #2133** with a concrete
plan, rather than start a repo and announce it later.

## 2. How a community app gets in (craft-contrib, artcraft)

- **Incubator:** the `artcraft-candidates` GitHub org (12 repos: FireCraft, DiagramCraft,
  mailcraft, ScreenCraft, BeamCraft and others). MaterialCraft started there and now lives at
  `storytold/materialcraft`. The way in is an "[App Request]" or "[Candidate App]" issue in
  `storytold/artcraft` (artcraft#2341 was MaterialCraft's; #2174 is the index).
- **Decisions:** `craft-contrib/rfcs/0000-decision-process.md`. Adding or removing an app is an RFC
  with a 7-day comment period, merged with a non-author maintainer's approval and no unresolved
  objection. RFC-0006 welcomes AI-assisted work; RFC-0003 covers claiming issues.
- **House rules** (`craft-contrib/standards/`, copied into each repo's `AGENTS.md`): pure Rust, no
  handwritten JS/TS in a native app (its web build is the same Rust as WASM), shared libraries
  first (rule 16), clean room, original or licensed assets only. Licence MIT OR Apache-2.0.
- **Naming** (`standards/naming.md`, RFC-0029): no other company's product names in anything users
  see, and no "X-class" comparisons. "Macaw", "Dreamweaver" and "Webflow" can't appear in the UI.
  Factual format statements ("opens .html files") are fine. Our internal notes can name them.

## 3. What to build on: FigCraft, not DesignCraft

| | FigCraft (interface design and prototypes) | DesignCraft (page layout) |
|---|---|---|
| Model | frames, groups, sections, components and instances, variables as design tokens, styles (`crates/doc`) | spreads, pages, frames, threaded stories, styles, swatches |
| Layout | **auto layout** (horizontal, vertical, wrap, grid; hug, fill or fixed) and constraints, in its own crate `figcraft-layout` | a CSS-flexbox-like Flex Layout (`flex.rs`), and text flow through threaded frames |
| HTML/CSS out | **Developer Mode code export** (`crates/engine/src/dev/codegen/`): HTML, CSS (px/rem, Tailwind), React, Vue, Leptos and native targets. Auto layout becomes flexbox; free children become `position: absolute` | `file.exportHtml`: one self-contained page in reading order (EPUB-style), not a layout |
| Prototyping | 10 triggers, 11 actions (navigate, overlays, variables, conditions), transitions, a presenter | none |
| Renders with | tiny-skia (CPU), one pixel source for canvas, export and web | vello_cpu |
| Text | `crates/text` (harfrust, skrifa, bidi) | its own composer (Knuth–Plass, hyphenation, columns, CJK) |
| Web build | `figcraft-web`, with the shared host bridge (`craft-web-host`, `craft-web-api`) | `designcraft-web`; no host bridge dependency seen |

FigCraft's model already maps onto CSS (frames with auto layout are flex and grid containers,
variables are custom properties, components are reusable blocks). Its code export is the closest
thing in ArtCraft to "design in, HTML/CSS out".

**The gap is exactly what Macaw was known for.** FigCraft's `html.rs` (432 lines, checked) writes
`<p>` for text and `<div>` for everything else, and positions anything outside auto layout
absolutely. What a web designer needs on top:

1. **Semantic elements:** choosing `header`, `nav`, `main`, `section`, `article`, `button`, `a`, `img`,
   `h1`–`h6` and lists per node, plus alt text and landmarks. That's also an accessibility
   requirement (their RFC-0014, and our own STANDARDS.md).
2. **Flow instead of absolute positioning:** turning a freely drawn layout into normal-flow, flex
   or grid CSS that reflows. This is the hard, valuable part.
3. **Responsive breakpoints:** none found in FigCraft's model. Needs per-breakpoint overrides on
   layout and sizing.
4. **A site, not a frame:** several pages, links between them (the prototype links are a start),
   shared header and footer as components, assets, and a publish step.
5. **Opening existing web files:** `craft-html` (craft-libs) is a tokenizer only, with no DOM or CSS
   parser. "Open any kind of web design file" needs an HTML and CSS reader, the largest new piece.
   FigCraft already reads `.fig`, `.penpot`, `.sketch` and SVG, so design files are covered.
6. **Code view beside the canvas,** which the Dreamweaver request (#2220) asks for most.

## 4. Shared parts to reuse (craft-libs)

- **App shell:** `craft-ui` (egui controls, docking), `craft-window`, `craft-menu`, `craft-keymap`,
  `craft-dialogs`, `craft-settings`, `craft-update`.
- **Control:** `craft-control`, `craft-control-protocol`, `craft-mcp-server`, `craft-jsonrpc`. Each app
  keeps its own command registry (`spec!`/`cmd!`, about 450 commands in each of FigCraft and
  DesignCraft) behind one path for the UI, CLI, JSON control channel and MCP. WebCraft would copy
  that pattern.
- **Web:** `craft-web-host` (the bridge n3xu5's Drive uses) and `craft-web-api`.
- **Formats:** `craft-html` (tokenizer, escaping), `craft-svg`, `craft-xml`, `craft-zip`, plus the
  design-file crates `craft-fig`, `craft-penpot`, `craft-sketch` and `craft-figma-rest`.
- **Text:** `craft-text` (line breaking, bidi, hyphenation), `craft-flow`, `craft-markdown`.
- **Node graph:** none shared. MaterialCraft's node editor lives inside that app
  (`materialcraft/crates/ui-egui/src/graph/`). Sharing it would mean extracting it into
  craft-libs, which needs an RFC, and DiagramCraft (candidates) might want it too.

## 5. Where n3xu5 fits

- **Hosting the result:** WebCraft's output is plain files, which is what `n3xu5-site`
  (SITES.md) and members' public pages serve. Publishing straight to a member's n3xu5 site is our
  part of the bridge, the way the host bridge was for Drive.
- **In the browser:** like the other Craft apps, WebCraft would run from the office host with
  files kept encrypted in Drive.
- **The node-graph backend** (later) would generate routes and data for `n3xu5-site`, or for any
  host, through a plain export rather than anything n3xu5-only (UPSTREAM.md §1.4).

## 6. Next steps (in order)

1. ✅ **Clean-room notes on Macaw** (11-18, `WEBCRAFT-MACAW.md`): from public reviews, interviews
   and tutorials, fact-checked. Its best-liked feature was per-breakpoint editing with live
   resize. The main complaints were needless classes in the output, no code editing, no HTML
   import, and no lists or tables, which is where WebCraft can do better.
2. **Join the existing requests (Nova posts).** Comment on artcraft#2220 and #2133 with a
   concrete plan: an app built on FigCraft's document model and code export, focused on semantic,
   reflowing, responsive output and multi-page sites, starting in `artcraft-candidates`. Ask
   whether they'd rather it be a FigCraft mode (#2183) or a separate candidate app, and whether
   "WebCraft" or "SiteCraft" fits their naming. Drafted: `upstream/artcraft/0004-webcraft.md`.
3. **Not a FigCraft PR:** figcraft#1344 (semantic element roles in its export) was declined on
   10-29 as going beyond the app FigCraft matches. Semantic, web-first output belongs in WebCraft
   itself, which supports the separate-app choice. The comment asks instead whether a candidate
   app may depend on FigCraft's crates directly or should wait for them to move into craft-libs.
4. **Then the candidate app:** a repo in `artcraft-candidates` that depends on FigCraft's crates
   (doc, layout, render, text) and adds the site model, flow conversion, breakpoints and an
   HTML/CSS reader.

5. **11-18, started regardless (Nova's call), and question 3 is mostly answered by the house rules:**
   FigCraft's `AGENTS.md` says "do not depend on sibling application crates", DiagramCraft's says
   code may be "copied (not depended on)", core rule 16 doesn't authorise it, and no candidate app
   depends on another app's crates. So WebCraft has its own small model (which export needs
   anyway; FigCraft's codegen is crate-private inside its engine), escapes with `craft-html`, and a
   FigCraft adapter waits for the maintainers: model moved into craft-libs (best; an RFC), a copy,
   or WebCraft's own format. Element choices can ride in FigCraft's `Node.plugin_data` meanwhile.

**For Nova to decide:** whether the 11-07 decision (a separate app) still holds now that ArtCraft
has #2183 open on folding apps into modes. figcraft#1344 points the same way as her decision
(web-first output doesn't fit FigCraft), but the comment still asks ArtCraft rather than
presenting it as settled.

## 7. AutoCraft: what our issues and PRs go through upstream (added 11-25)

ArtCraft maintains its repos with **AutoCraft** (`storytold/autocraft`, public, MIT OR Apache-2.0,
TypeScript on Node, started 11-05). It mirrors every issue and PR of the tracked repos and runs
Claude models over them: classification, priority and duplicate search (Haiku, with Sonnet or Opus
settling disagreements), an Opus review of every wanted PR, small fix-ups, verification through CI,
batched merges, and a second, adversarial Opus review of each PR's head before it merges. People
still decide anything outside its rules, and every write to GitHub needs an operator's approval
for that repo. ArtCraft announced it on their Discord around 11-25.

What this means for WebCraft and anything else we send upstream:

1. **Every PR gets an Opus review that reads the repo.** Small, single-topic PRs with tests and a
   clear description fare best; the house rules in each repo's `AGENTS.md` are what it checks
   against. A "take with fixes" verdict can be applied to our branch for us, so the branch should
   allow maintainer pushes.
2. **Issues are classified and may be closed as duplicates.** The #2220 and #2133 comment
   (`upstream/artcraft/0004-webcraft.md`) answers existing items, which suits it; a new issue
   should link those first so it isn't merged into them unread.
3. **Contributors' agents have a door.** A maintainer (or operator) can connect their own Claude
   Code to AutoCraft's Inbox through its MCP server (`/mcp`, with a token from the dashboard's
   Connect menu) and work open decisions and fix-ups, sending answers back as feedback. Answering
   decisions over MCP is switched off for now. A "Task Runner" lets maintainers run queued model
   calls on their own subscription. Both need a maintainer role on ArtCraft's dashboard, which we
   don't have; it's something to ask for once WebCraft is a candidate app, not before.
4. **Their Discord bot** drafts issues (`/autocraft report`) and searches them (`/autocraft search`).
   It counts mentions of tracked items without storing message text or names.
5. **Running our own copy is allowed** (D-50: a second way is fine when it helps an upstream we
   like), but not free. It works with GitHub only, so it could only track the repos we already
   mirror to GitHub (`bin/gitea-mirrors.py`), and it's a Node service, so it would live beside
   the Rust stack rather than in it. Using it ourselves would give ArtCraft a second, outside
   operator to learn from, and Gitea support would be a natural upstream contribution (a second
   forge is exactly the "support every standard" half of D-50). Running it on `n3xu5-box` is a
   production change (AGENTS.md rule 3). Nova chose to pilot it (11-25): read-only over two ArtCraft repos first,
   `~/DevOps/docs/AUTOCRAFT-PILOT.md`.
   Ideas worth borrowing either way: one module that makes every outside write, an audit table for
   those writes, untrusted code built only in a separate sandbox, and write approval per repo.

Source: the AutoCraft README and CONTRIBUTING, read 11-25. The pipeline docs
(`docs/pipeline.md`, `docs/operations.md`) were not read.

## Not verified
Read through the API, not built or run. The survey didn't read FigCraft's `Node` fields in full,
the rest of the code export beyond `html.rs`, DesignCraft's component support, or the GPU,
shared-vector and library-first RFCs (0022, 0030, 0040). Whether `designcraft-web` has the host
bridge through another crate is unconfirmed.
