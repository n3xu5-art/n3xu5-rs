# Themes for members and admins (plan, 2026-10-30)

**Why:** Nova, 2026-10-30: *"I really like the styles we found in early-mid versions of Five
Dollar Wrench, and we should make it easier for users/admins to theme things."*

## 1. What we have

The port's pages already share **one small set of colour tokens**, defined in exactly two
places:
- `templates/app/style.css` (the co-op app);
- `templates/idp/base.html` (the sign-in pages at `sso.`).

The tokens are `--bg --bg2 --border --fg --dim --accent --accent2 --glow --ok --bad`, plus
`--font-display` and `--font-body`. Every page colours itself through them (about 120 uses).
So theming is a matter of **overriding the tokens**, not rewriting pages.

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
4. **Built-in presets:** the current violet (default; it stays byte-identical, so parity tests
   don't move), **a light theme**, **a high-contrast theme**, and **a Five Dollar Wrench theme**
   (§3). "Follow my system" picks light or dark from `prefers-color-scheme`.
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
