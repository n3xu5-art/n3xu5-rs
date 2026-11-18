# 0004: a visual web design app, offered as a community project  (project: storytold/artcraft, shape: comment on existing app requests, then a candidate app)

**State:** posted on #2220 (https://github.com/storytold/artcraft/issues/2220#issuecomment-6984019614) and #2133 (https://github.com/storytold/artcraft/issues/2133#issuecomment-6984036736); waiting for the maintainers' answers. One community reply so far (#2220, stevel4857, 11-18 17:46, not a maintainer): in favour, and asks for a web version that can be pointed at a live site and used as a temporary CMS while editing from the app.
**Noticed:** 2026-11-07, Nova wants a visual web design tool in the spirit of Macaw (PLAN-2026-11
row 0.7). On 11-18 the survey (`docs/design/WEBCRAFT.md`) found ArtCraft's community already asking
for one.

## What happens
ArtCraft has no app for making websites. Three requests are open and nobody has started one:

- artcraft#2220, "Adobe Dreamweaver Alternative" (15 comments; artcraft-services#170, titled
  "WebCraft", was folded into it). Users ask for visual and code views side by side, a live preview,
  click-to-add components, and file/FTP management. One commenter argues the category is obsolete.
  No maintainer has weighed in.
- artcraft#2133, "SiteCraft": drag blocks, get plain HTML/CSS you own and can host anywhere,
  pulling media from the other Craft apps. Its market note ranks it "Tier 3, needs the core apps
  first".
- figcraft#260 asks for a free path from FigCraft toward sites.

## What we propose
Not a new request: a concrete offer to build what these ask for, their way.

**FigCraft already said no to semantic elements in its own export.** figcraft#1344 (element roles
and attributes for components, emitted as semantic HTML) was closed as not planned on 10-29:
*"go beyond the reference tool"*. FigCraft's scope is matching the app it reimplements. Semantic,
web-first output therefore belongs in a web app of its own, which supports Nova's 11-07 choice of
a separate app. The web app would reuse FigCraft's crates rather than change FigCraft.

**Shape:** built on FigCraft's crates (its document model, auto layout, rendering, text, and its
Developer Mode HTML/CSS export), adding what web pages need: semantic elements, layout that flows
and reflows instead of fixed positions, breakpoints, multi-page sites with links, a code view, and
reading existing HTML and CSS. Plain files out. It starts in `artcraft-candidates` unless they'd
rather it be a FigCraft mode (#2183).

**Questions for the maintainers** (the reason to comment before writing code):
1. A separate candidate app, or a mode in FigCraft? Nova's preference is a separate app, because
   it should later grow a node-based backend builder that doesn't belong in FigCraft. Their call.
2. A name: "WebCraft" was used in artcraft-services#170, "SiteCraft" in #2133. Either is fine.
3. Can a candidate app depend on FigCraft's crates (`doc`, `layout`, `render`, `text`) as git
   dependencies, or should the shared parts move into craft-libs first? That decides how the
   first code is laid out.

### Draft comment for artcraft#2220 (for Nova to edit and post)

> Hi all. I'd like to help make this happen, and I think the pieces are mostly already in
> ArtCraft.
>
> I run a small co-op that hosts the Craft apps' web builds for its members, and a visual web
> editor that writes plain files is the thing we're missing too. On the "isn't this obsolete"
> question: what people liked about this kind of tool was drawing a page and getting clean files
> they own. Static files are also what today's hosts and static-site setups deploy, so that part
> has aged well. What needs to be new is the output: semantic, responsive and accessible, rather
> than absolutely positioned boxes.
>
> Looking through the repos, FigCraft is most of the way there. Its frames with auto layout are
> already flexbox and grid, its variables are design tokens, components are reusable blocks, and
> Developer Mode already exports HTML and CSS. What a site editor would add on top:
>
> - **real elements** per layer (header, nav, main, section, button, link, image, headings, lists)
>   with alt text and landmarks, so the output is accessible by default;
> - **layout that reflows:** turning what you drew into normal flow, flex or grid instead of fixed
>   positions;
> - **breakpoints** for different screen widths;
> - **sites, not frames:** several pages, links between them, a shared header and footer, assets,
>   and publishing (including the FTP/SFTP upload people here asked for);
> - **a code view** beside the canvas that stays in sync, and a live preview;
> - **opening existing HTML and CSS,** which would need an HTML/CSS reader in craft-libs (there's a
>   tokenizer today).
>
> I'd like to start this as a candidate app in `artcraft-candidates`, built on FigCraft's crates and
> the shared craft-libs ones, following your house rules. I saw figcraft#1344 (semantic element
> roles) was closed because it goes beyond what FigCraft matches, which makes sense, so this would
> be the place for that kind of web-first output rather than FigCraft. Before writing anything,
> three questions for the maintainers:
>
> 1. Separate candidate app, or a mode somewhere (as #2183 suggests)? I lean towards a separate app,
>    since I'd also like it to grow a node-based backend builder later, but I'm happy either way.
> 2. Name: artcraft-services#170 called it WebCraft and #2133 SiteCraft. Any preference?
> 3. Can a candidate app depend on FigCraft's crates (document model, layout, rendering, text)
>    directly, or would you rather the shared parts move into craft-libs first?
>
> (An AI agent helped me survey the repos and draft this.)

### Draft comment for artcraft#2133 (shorter, posted after the one above)

> This overlaps a lot with #2220. I've put a concrete plan there for a visual site editor built on
> FigCraft's model and code export, writing plain HTML/CSS you own, as this request describes:
> https://github.com/storytold/artcraft/issues/2220#issuecomment-6984019614. Happy to take the discussion wherever the maintainers prefer.

**Before posting:**
- Read both threads again for anything new since 11-18.
- Nova posts both from her account (UPSTREAM.md: AI help disclosed, as RFC-0006 welcomes).
- Checked 11-18: figcraft#1344 (semantic roles in export) was declined, so no FigCraft PR is
  offered.

## Fits their rules because
- **Comments on existing requests** instead of opening a fourth.
- **Asks before claiming** (RFC-0003, "check, then claim").
- **Shared libraries first** (house rule 16): the plan reuses FigCraft's crates and craft-libs.
- **Naming:** the comments name other products only in discussion, as the threads already do. The
  app itself would use none (`standards/naming.md`).
- **New apps go through `artcraft-candidates`** and an RFC with a 7-day comment period if it's ever
  promoted (RFC-0000).

## Proof
Nothing to prove until there's code. The first code would be in the candidate repo, under their
house rules and gate (`cargo xtask ci`).

## Log
- 2026-11-18: drafted from the survey (`docs/design/WEBCRAFT.md`). Found figcraft#1344 declined
  (semantic roles in FigCraft's export), so the draft offers no FigCraft PR and asks about
  depending on FigCraft's crates instead. Not posted.
- 2026-11-18: #2220 comment posted on Nova's go (https://github.com/storytold/artcraft/issues/2220#issuecomment-6984019614). Changes from the draft: paragraphs
  unwrapped, cross-repo links given in full, "I run a small co-op" softened to "I'm building a
  small co-operative platform". The #2133 follow-up now links it; not posted.
- 2026-11-18: #2133 follow-up posted on Nova's go (https://github.com/storytold/artcraft/issues/2133#issuecomment-6984036736), as drafted.
- 2026-11-18 17:46: first reply on #2220, from a community member (stevel4857, no maintainer role).
  Positive. Idea worth keeping for the plan, not answered: a web version you point at a live site
  and use as a temporary CMS while editing from the app (they see it as safer than a CMS now that
  AI tools probe CMS vulnerabilities). It fits "open existing HTML and CSS" plus publishing.
  Nothing posted in reply; the three questions still wait on the maintainers.
