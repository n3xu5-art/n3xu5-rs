# 0002: a host bridge for DeckCraft  (project: storytold/deckcraft, shape: PR)

**State:** closed: done upstream. DeckCraft has `apps/deckcraft-web/src/host.rs`, built on the shared
`craft-web-host` crate (checked 2026-11-05, v0.15.1). Nothing for us to send.
**Noticed:** 2026-10-30; re-checked 2026-11-04: DeckCraft v0.15.0 still has no `?host=parent`
bridge, while WordCraft (`apps/wordcraft-web/src/host.rs`), GridCraft
(`apps/gridcraft-web/src/host.rs`) and PdfCraft (`apps/pdfcraft-web/src/main.rs`) do.

## What happens
A host can embed the other three apps and keep the files itself (`<app>:ready/open/save/dirty/
failed`); DeckCraft can only open and download, so n3xu5 can't offer slides in the files page.

## How to see it
Open `deckcraft/<v>/index.html?host=parent` in a frame: no `deckcraft:ready`.

## What we propose
Port GridCraft's `host.rs` to `apps/deckcraft-web/` with the same five messages and the same
same-origin rule, wired to DeckCraft's open and save paths, with tests like the siblings'. One
app, so a plain PR, not an RFC.

## Fits their rules because
It matches an existing pattern in three sibling apps; no CI change, no assets, no panics
(`host.rs` in GridCraft already follows their rules).

## Proof (their gate; n3xu5 check)
To do: `cargo xtask ci` in DeckCraft; on n3xu5, pin the release and open/save a `.pptx` from the
files page.

## Log
- 2026-11-04: noticed and written up.
