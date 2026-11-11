# More choices for how n3xu5 looks and behaves (plan, 2026-11-11)

Nova: the current interface "has been a great super simple test space, let's flesh it out." This
orders the work. It builds on `THEMES.md`, which is still the design; this file says what exists,
what blocks it, and the slices. From a read-only survey of the code on 11-11 (not a browser test).

## What a member can change today

Only time and number display, all on `/settings` (`crates/web/src/apps/settings.rs`): week start,
12/24-hour clock, date format, time zone, calendar system, numerals, plus the JavaScript switch at
`/account/js`. Nothing for colour, contrast, text size, spacing, motion or language.

## What's already in place to build on

- **Ten colour tokens** in two places: `templates/app/style.css:2` and `templates/idp/base.html:10`
  (`--bg --bg2 --border --fg --dim --accent --accent2 --glow --ok --bad`), and two font tokens.
- **One dark palette.** No light variant, no `prefers-color-scheme`.
- **The settings form is plain HTML**, so every new choice can work without JavaScript.
- **59 hard-coded colours** outside the tokens (mail HTML, member pages, the QR code, a few hovers)
  and 7 inline styles. The mail and QR ones are right to stay fixed; the rest should use tokens.

## What blocks it

1. **Page parity.** `style.css` is inlined into every app page, and the parity test compares those
   pages byte for byte with the old JavaScript site. Any change to shared CSS breaks parity for
   `/account`, `/mail`, `/board`, `/cal`, `/files`, `/finances`, `/admin`, `/support`, the project
   pages and the member pages. `/settings`, `/hub`, `/drive`, `/apps`, `/chat`, `/games` and
   `/credits` aren't under parity and can change freely.
   **Decision for Nova (also decision 1 in `docs/ARCHIVE-JS.md`):** retire parity for *appearance*
   when slice 1 lands. *Recommended:* keep comparing status, redirects and content type, and stop
   comparing bodies, so the port stays checked but the look is free.
2. **The CSP allows inline styles** (`style-src 'self' 'unsafe-inline'`, `headers.rs:19`), which is
   looser than `THEMES.md` assumes. Serving the theme as `/theme.css` lets that be tightened later.
3. **Accessibility gaps found by reading:** no skip link, no `<main>` in the app shell, settings
   labels not tied to their controls, and `input:focus{outline:none}` (style.css:8). The house
   standard (a11y practice) says these come first.

## Slices, in order

| # | What a member gets | Work | Owner |
|---|---|---|---|
| 1 | **Light, dark, high-contrast, or follow my system.** One choice on `/settings`, no JavaScript | A `users.theme` column; presets as token sets; `GET /theme.css` per member (THEMES §3, §4); the hard-coded colours moved onto tokens; the parity change above | C designs the presets and contrast pairs; O does the token sweep from a brief |
| 2 | **The shell is accessible:** skip link, `<main>`, real labels, visible focus | Template edits; a check in the gate that every preset's text pairs meet WCAG AA (THEMES §5) | O, from a brief; C writes the contrast check |
| 3 | **Text size and spacing:** small, normal, large; compact or roomy | Two more columns, two more tokens (`--scale`, `--gap`); the 560 px column widens with it | O |
| 4 | **Less motion, and a readable font option** beside Obel Mono | `prefers-reduced-motion` honoured everywhere plus an explicit switch; a second bundled face (licence checked first) | O; N picks the face |
| 5 | **A home page you arrange:** choose and order the hub's tiles, pick the start page | A small JSON preference; `/hub` reads it | C designs, O builds |
| 6 | **Make your own theme**, checked for contrast on save; export and import as JSON (THEMES §5, §6) | The picker form, validation, JSON | C |
| 7 | **Site and project themes** (`[tenant.theme]`, a project's look; the 5DW preset once N points at its source) | Config, layering (THEMES §2) | C, N |
| 8 | **The desktop app follows the same choice** (`bins/n3xu5-app` hard-codes `Theme::Dark`) | Read the member's theme through the API | O |
| 9 | **Language** | Not started and the biggest: every string is inline in Rust and templates. Needs its own design | C, later |

Slices 1 and 2 are the first week's work and make every later one cheap. Each slice is a brief in
`tasks/TASKS.md` before it starts, with a browser check by Nova as its "done when".

## Questions for Nova

1. Parity: stop comparing page bodies when slice 1 lands (recommended), or keep the look frozen?
2. Which presets beyond light, dark and high-contrast do you want at the start (a 5DW look, a paper look)?
3. Should the sign-in pages (`sso.`) follow the member's theme, or stay one fixed look so they're recognisable?
4. Is a second typeface wanted, and is there one you already like?
