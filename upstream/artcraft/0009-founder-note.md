# 0009: a note to ArtCraft's founder about WebCraft

Drafted 2026-12-02 by C. Not sent. **Nova sends it, from her own Discord account**, after reading.

**Who and where.** `echelon` (Brandon Thomas, GitHub bio "Founder: ArtCraft, Storyteller.ai,
FakeYou") comments on craft-contrib RFCs. ArtCraft publishes no email, scheduling link or office
hours; its published channels are the Discord (discord.gg/artcraft) and X (@get_artcraft)
(`CHECK-2026-12-02.md`). So: a short message in the Discord, in whichever channel they use for
contributors, or a direct message there if that's welcome. Not a public @-mention on GitHub: that
reads as pressure on an issue no maintainer has answered yet.

**Why now.** artcraft#2220 has had our three questions since 11-18 with no maintainer reply, and
WebCraft is now public. storytold's rules (RFC-0019) say adding an app is a cross-app decision made
by an RFC with a 7-day comment period, so the formal route is an RFC PR in craft-contrib. A short
conversation first tells us whether they want that RFC, and in which shape (separate app, or a
FigCraft mode).

## The message

> Hi Brandon, I'm Nova (n3xu5-art on GitHub). On artcraft#2220 (the Dreamweaver alternative) we
> offered to build a visual web editor as a candidate ArtCraft app. It's now working and public:
> https://github.com/n3xu5-art/webcraft. It writes plain, semantic, accessible HTML and CSS, opens
> existing sites (plain HTML and the main static-site and component frameworks), and publishes
> to the usual hosts. It follows your house rules, and it doesn't depend on FigCraft's crates.
>
> Before we write a formal RFC for craft-contrib, I'd value 20 minutes of your time, here or on a
> call, on three things: a separate app or a FigCraft mode, the name (WebCraft or SiteCraft), and
> whether you'd want FigCraft's model in craft-libs eventually so the two can share documents.
> Whatever suits you, and no pressure if now's not the time.
>
> (An AI agent helped me draft this.)

## After it

- If they want an RFC: C drafts "WebCraft as a candidate app" in the RFC template (Problem,
  Proposal, Affects, Open questions), for Nova to open as a PR.
- If no answer in two weeks: open the RFC PR anyway, since that is the process their rules name.
