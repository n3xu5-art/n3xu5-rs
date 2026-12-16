# Themes for members and admins (plan, 2026-10-30)

**Why:** Nova, 2026-10-30: *"I really like the styles we found in early-mid versions of Five
Dollar Wrench, and we should make it easier for users/admins to theme things."*

## 1. What we have

The port's pages already share **one small set of colour tokens**, defined in exactly two
places:
- `templates/app/style.css` (the co-op app);
- `templates/idp/base.html` (the sign-in pages at `sso.`).

The tokens are `--bg --bg2 --border --fg --dim --accent --accent2 --glow --ok --bad`. Every page
colours itself through them (about 120 uses). The typeface is one token, `--font-body`, set in
`templates/font.css` (see below), with `--font-display` following it; only the landing page's
headings use the second one, so a theme can give them their own face. So theming
is a matter of **overriding the tokens**, not rewriting pages.

### The default typeface: Obel Mono

Nova, 2026-11-04: *"I just discovered Obel Mono and would like to use it across all of n3xu5 as
the default."* It's the body and UI face of every page n3xu5 draws.

- **What:** [Obel Mono](https://typographic.systems/obel-mono) 1.001, by Cody Collier
  (Typographic Systems). SIL OFL 1.1 with no Reserved Font Name, so self-hosting, subsetting
  and bundling in apps are all allowed; it can't be sold on its own, and the licence travels
  with it (`static/fonts/OFL.txt`, also served at `/fonts/OFL.txt`).
- **Self-hosted:** the variable roman and italic (100–900, 300 KB together) are built into the
  binary (`crates/web/src/fonts.rs`) and answer at `/fonts/…` on every host, so no page sends a
  visitor's address to a font CDN. Version in the file name, cached for a year: a new release
  means new names, in `fonts.rs` and `font.css`.
- **One source:** `templates/font.css` holds the `--font-body` token and fallback stack, the two
  `@font-face` rules (`font-display: swap`), and the rule that keeps `<code>` and `<pre>` from
  dropping to the browser's own monospace. Every page's stylesheet includes it, last. The
  stylesheets used to name `Inconsolata`, which was never loaded.
- **The masking build is not used.** Obel Mono can hide API keys on screen (`ss01`, or the
  separate Masked family). It's off here: members need to see what they type and read.
- **Parity:** the frozen reference keeps its old font, so `same_font()` in
  `crates/web/tests/parity.rs` excuses exactly the font declarations and nothing else.
- **Scripts it doesn't cover:** Latin and Cyrillic only. Greek, CJK, Arabic and emoji fall to
  the visitor's system fonts, so those characters aren't mono-width.
- **Headings too:** the landing page's named Cinzel, which was never shipped, so visitors got
  their browser's serif. Nova chose Obel Mono for them (2026-11-04).
- **Keep their own face:** members' own HTML pages, the ArtCraft apps inside their frames (`system-ui`), and outgoing HTML mail (web fonts don't
  reach a mail client).

## 2. The plan

1. **Themes are token sets.** A theme is a short list of token values: colours, two fonts, a
   corner radius and a density (compact or roomy). No custom CSS in the first version, so a
   theme can't break a page or hide a security prompt.
2. **Three layers, the most specific one wins:**
   - **the instance default** (an admin setting: `[tenant.theme]` in the config, or the admin
     page);
   - **a project's theme**, for its pages, set by its admins;
   - **the member's own choice**, which overrides both for them alone.
3. **Delivery without loosening the CSP:** a `GET /theme.css` route returns a `:root{…}` block
   for the current member and tenant, linked after the base stylesheet. No inline styles are
   added, so the CSP stays as strict as it is.
4. **Built-in presets:** the current violet (default; only the font differs from the reference,
   so parity tests don't move), **a light theme**, **a high-contrast theme**, and **a Five Dollar Wrench theme**
   (§3). Seasonal presets come and go the same way: **Winterfest** (Nova, 2026-12-16),
   opt-in only, removed after the season by deleting it (a stored choice falls back to the default). "Follow my system" picks light or dark from `prefers-color-scheme`.
5. **Accessibility is enforced:** a custom theme is refused if text and background fall below
   WCAG AA contrast (4.5:1 for body text), checked when it's saved (Vault
   `standards/accessibility.md`).
6. **Share themes:** export and import a theme as a small JSON file, so members and instances can
   trade them. A theme gallery on the co-op site can come later.
7. **The no-JS path works fully:** the theme picker is a plain form.
8. **Member pages are separate:** they're the member's own HTML and already unrestricted in
   style. The theme only covers n3xu5's own pages.

## 3. Five Dollar Wrench: what I could find

- **On the VPS:** only the current build, `/srv/5dw/alpha` (version `6db307f`). It's a canvas
  game: a black `#000` page, `18px monospace` text, and a "turn your phone" overlay. Its look
  lives in the game's own drawing code, not in CSS.
- **On the laptop:** `WebDev/5dw-alpha-worker` has only the small Worker (`index.js`,
  `wrangler.toml`). **I found no source or history** for the game itself, so the **early to mid
  versions you mean aren't anywhere I can see.**

**What I need from you:** where those versions live (another repo, a backup, an old Cloudflare
deployment, screenshots), or a few words or images on what you liked: the colours, the type, the
textures, the feel. With that, the 5DW preset is a token set, and anything beyond colours and
type (scanlines, pixel borders, a texture) becomes a scoped "theme extra" we'd review once and
ship to everyone.

## 4. Order of work

1. Move both token definitions into one shared stylesheet (no visual change; parity stays green).
2. `/theme.css` with the instance and member layers, plus the light and high-contrast presets,
   and the picker in Settings (`PARITY.md`: the settings hub).
3. The contrast check, export and import.
4. Project themes.
5. The 5DW preset, once you've pointed me at the versions you mean.

## 5. Theme-agnostic by rule (Nova, 2026-11-18)

*"Keep the NERVE sorta cyberpunk default feel, but everything should be theme agnostic."* The
default stays the dark neon violet the site has always had. **Nothing a page or game draws names a
colour of its own:** it uses a token from `crates/web/src/theme.rs`, and a theme sets every token.
A new kind of thing that needs its own colour (game pieces were the first, 11-18: `--piece-a`,
`--piece-a-edge`, `--piece-b`, `--piece-b-edge`) gets new tokens in every preset, with a
contrast test in `theme.rs`. Shadows (`rgba(0,0,0,…)`) are allowed as they are. Two places still
name colours and are known: `static-pages/home.html` (eight, its own look) and
`apps/mail_send.rs` (email HTML can't rely on CSS variables).
