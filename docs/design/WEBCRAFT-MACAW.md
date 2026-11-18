# WebCraft: clean-room notes on Macaw

**State:** written 2026-11-18 from public web pages only, and fact-checked the same day against the cited pages (press, interviews, a review, a tutorial). No code, binaries, assets or screenshots were looked at or kept. Everything below is behaviour in our own words, with a source after each claim. "Inferred" marks our reading, not a source's statement. Context: `WEBCRAFT.md` §3.

Macaw was made by Tom Giannattasio, its founder and CEO ([TechCrunch](https://techcrunch.com/?p=1267716)), and Adam Christ ([SND interview](https://snd.org/?p=28147)).

## 1. The core idea and the audience

Macaw was a visual web design app that felt like an image editor but produced HTML and CSS as you worked. It was aimed at web designers and developers, with the pitch that designers could place things without handling floats and margins, while developers received a usable starting point ([TNW, Oct 2013](https://thenextweb.com/news/macaw-web-design-tool-programmers-hits-kickstarter); [Creative Bloq](https://creativebloq.com/design/macaw-code-savvy-web-design-tool-7135512)). Its Kickstarter began on 2 October 2013 and met its $75,000 goal inside a day ([TNW](https://thenextweb.com/news/macaw-web-design-tool-programmers-hits-kickstarter)); it raised about $300,000 in all ([TechCrunch](https://techcrunch.com/?p=1267716)). Its co-founder said people would use it from basic wireframes through full site designs ([SND interview](https://snd.org/?p=28147)). The creators admitted the output was not ideal for every case, for example content management systems ([TNW](https://thenextweb.com/news/macaw-web-design-tool-programmers-hits-kickstarter)).

## 2. Canvas, drawing and the code generator

You placed containers, buttons, text and inputs on a canvas, styled them with simplified CSS-like controls, and could choose static, relative or absolute positioning, with a grid and snapping ([Macworld review, 2015](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)). A tutorial describes a fluid, column-based grid (the example used twelve columns at full width with percentage gutters) and keyboard nudging of an element to the nearest column ([Creative Bloq tutorial](https://creativebloq.com/rwd/code-free-responsive-design-macaw-121413450)). The same tutorial says the app turned canvas actions into HTML and CSS as you worked, working out margins, floats and clears so elements sat correctly in normal document flow, and that it rendered with the same engine family as a mainstream browser.

Two engines did the work. According to Adam Christ, **Stream** was the layout engine: designers draw and move elements freely, and Stream writes the CSS that puts them where they were placed. A separate **Alchemy** engine was the design-to-code step: it analysed the design and produced compact code, with HTML containing only the elements the designer made, consolidated CSS and sensibly named classes ([SND interview](https://snd.org/?p=28147)). He contrasted this with other tools that add unneeded markup, name classes oddly and do not consolidate CSS (same source). Creative Bloq describes Alchemy as imitating a developer's logic rather than emitting random IDs and per-element CSS ([search summary of Creative Bloq](https://creativebloq.com/design/macaw-code-savvy-web-design-tool-7135512); the visible text itself was truncated, so treat this as secondhand). The team said it rewrote the layout engine after user feedback ([SND interview](https://snd.org/?p=28147)).

How well it delivered is disputed. The Macworld reviewer disliked extra, seemingly needless classes on nearly every tag, which undercut the clean-code promise ([Macworld](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)). Whether output used inline styles is not stated in any source we read.

## 3. Responsive design

Breakpoints were the reviewer's standout feature. You dragged the canvas edge to a width, added a breakpoint, changed styles for that size, and watched the layout shift as you resized. Breakpoints had to be at least 40 pixels apart ([Macworld](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)). A Breakpoints Inspector listed and switched between them ([Tuts+](https://webdesign.tutsplus.com/how-macaw-helps-you-build-responsive-websites--cms-20481t)). A tutorial says most positioning controls were breakpoint-aware ([Peachpit, via search summary](https://www.peachpit.com/articles/article.aspx?p=2300566); the page itself did not load as an article, so unverified). The founder discussed sizing units (pixels, percentages, ems, rems) in a podcast ([Big Web Show 117](https://zeldman.com/2014/04/24/big-web-show-№-117-the-real-macaw-stop-writing-code-start-drawing-it/)).

## 4. Global styles, reusable parts, typography

Users could make global classes from scratch or by copying an element's styles ([Macworld](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)). The creators also described components, where editing shared properties once updated every instance ([Creative Bloq](https://creativebloq.com/design/macaw-code-savvy-web-design-tool-7135512)). Rich typography was listed as a feature (same source). Missing: global styles per tag type, such as all links, and adding your own web fonts; extra fonts came only through a paid subscription to a font service ([Macworld](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)).

## 5. Semantic elements and naming

At launch the TNW report says users named each element before export, and a forum poster noted from the demo video that the user controls the HTML semantics, so output could be sloppy or semantic depending on the designer ([TNW](https://thenextweb.com/news/macaw-web-design-tool-programmers-hits-kickstarter); [SitePoint forum](https://www.sitepoint.com/community/t/macaw-web-design-software-worth-getting/39400)). The founder's interview asked directly whether a visual workflow can yield semantic markup ([Big Web Show 117](https://zeldman.com/2014/04/24/big-web-show-№-117-the-real-macaw-stop-writing-code-start-drawing-it/)). Details of the tag picker are not in the sources we could read. The Macworld review found no lists, tables or columns.

## 6. Interactions and states

Hover and active states were announced as planned for later, along with rich text editing ([SND interview](https://snd.org/?p=28147)). The 2015 review mentions only scripting help: you could drag tracked elements and colour swatches into your own script, but you wrote the script yourself ([Macworld](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)). No built-in interaction designer is documented.

## 7. Pages, assets, preview, publishing, import

A Publish preview let you view the site on other devices on the local network, and the reviewer praised it. Custom code went into an embed block that showed only in preview. There was no direct code editing (custom code went only into embed blocks; a code editor was promised for the successor, Scarlet). The app always opened a blank file, and the review describes no HTML import ([Macworld](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)). Multi-page site management and code-editor integration are not covered by anything we read.

## 8. Praise and criticism

Praised: the polished image-editor interface, simplified CSS controls, breakpoint tools, preview and scripting help. Criticised: needless classes, thin documentation with contradictions, no lists, tables or columns, no code editing, limited fonts, no tag-level global styles, and a reviewer who gave up after rebuilding one test page four times. The verdict was that it "needs more meat on its bones" ([Macworld](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)). Forum sceptics thought it still required HTML and CSS knowledge and might be slower than hand-coding ([SitePoint forum](https://www.sitepoint.com/community/t/macaw-web-design-software-worth-getting/39400)).

## 9. What happened

InVision announced it was acquiring Macaw on 26 January 2016, its first acquisition, and said Macaw had about 125,000 active users. TechCrunch reported the current version would stay available indefinitely, and described a new product, Scarlet, as a live, real-time design environment to be bundled into InVision's products ([TechCrunch](https://techcrunch.com/?p=1267716)). Macworld said Scarlet promised advanced CSS and a code editor, with no release date ([Macworld](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)). A mirror of the founders' announcement says development, sales and support would stop, with downloads still possible ([mirror](https://4casta.netlify.app/2016/01/invision-acquires-web-design-tool-maker-macaw)). These accounts differ; a directory listing says macaw.co is defunct ([Dealroom, via search](https://app.dealroom.co/companies/macaw)).

## What WebCraft should take from this

Numbers refer to the gaps in `WEBCRAFT.md` §3.

- **Free drawing in, flowing code out (gap 2).** Macaw's draw-anywhere promise is the target. Aim for output that reflows by default, and show the user which rule produced each piece.
- **Clean output you can verify (gaps 1, 2).** The main complaint was needless classes. Make "no per-element classes, no inline styles" a tested property of exports.
- **Per-breakpoint editing with live resize (gap 3).** Match this, without a minimum gap between breakpoints.
- **Real semantics (gap 1).** Offer element choice, landmarks, lists, tables and columns, which Macaw lacked.
- **Global styles for element types and classes, and your own fonts.** Not in §3's list yet; the global-style side maps onto FigCraft's styles and variables.
- **Code view and HTML/CSS import (gaps 6, 5).** Macaw had neither; this is where WebCraft should clearly do better.
- **Multi-page sites, hover and focus states, preview on other devices (gap 4).**

## Sources

1. [Macworld review](https://www.macworld.com/article/225721/macaw-1-5-15-review-promising-web-design-program-falls-short-of-its-goals.html)
2. [TechCrunch, InVision acquires Macaw](https://techcrunch.com/?p=1267716)
3. [TNW, Kickstarter launch](https://thenextweb.com/news/macaw-web-design-tool-programmers-hits-kickstarter)
4. [TNW deal piece, Oct 2015](https://thenextweb.com/news/macaws-code-savvy-web-design-tool-will-help-make-your-site-shine)
5. [SND interview with Adam Christ](https://snd.org/?p=28147)
6. [Creative Bloq, creators interview](https://creativebloq.com/design/macaw-code-savvy-web-design-tool-7135512)
7. [Creative Bloq, responsive tutorial](https://creativebloq.com/rwd/code-free-responsive-design-macaw-121413450)
8. [Tuts+, responsive](https://webdesign.tutsplus.com/how-macaw-helps-you-build-responsive-websites--cms-20481t)
9. [Big Web Show 117](https://zeldman.com/2014/04/24/big-web-show-№-117-the-real-macaw-stop-writing-code-start-drawing-it/)
10. [SitePoint forum](https://www.sitepoint.com/community/t/macaw-web-design-software-worth-getting/39400)
11. [Announcement mirror](https://4casta.netlify.app/2016/01/invision-acquires-web-design-tool-maker-macaw)
12. [Dealroom listing](https://app.dealroom.co/companies/macaw) and [Peachpit](https://www.peachpit.com/articles/article.aspx?p=2300566) (search summaries only)

## Not found / couldn't verify

- The Wayback Machine was blocked for our fetch tool, so macaw.co's own pages, docs, FAQ and blog were not read.
- Smashing Magazine and Webdesigner Depot pieces were not found. The O'Reilly book pages and Medium founder post returned errors.
- The actual HTML/CSS output (class naming scheme, inline styles, structure) was not seen in any source.
- How tags were chosen, how components worked, multi-page handling and editor integration are undocumented in what we read.
- The post-acquisition fate conflicts between sources, and "Scarlet" details are thin.
