# Upstream first (D-24, Nova 2026-10-30)

**The principle, in Nova's words:** n3xu5 is *"primarily about bridging upstream partners
instead of building new"*, and *"n3xu5 versions of things are our attempts at polish +
increases of freedom."* ArtCraft is the model case: *"Their existence has saved us months or
years of work and thousands of dollars of dev."*

## 1. What it means in practice

1. **Bridge before build.** Before writing a new app, look for a free project that already does
   it. If one exists, n3xu5's work is the **bridge**: sign-in through our IdP, keeping its
   data encrypted in our store, a host page, packaging, docs. We write new code only where
   nothing free fits, or where the bridge would need the upstream to give up a freedom.
2. **More than one answer is fine.** Two projects solving the same problem is not waste to
   remove; members pick. n3xu5 supports both and makes it **easy to move between them**
   (standard formats, no n3xu5-only fields).
3. **Make duplicated effort less attractive, not forbidden.** When n3xu5 or a partner is about
   to rebuild something that exists, the cheapest path should be contributing to the existing
   one. We do that by:
   - writing down what each partner already does (the surveys in `OFFICE.md` are the pattern);
   - sending fixes upstream first, and carrying a local patch only while it's under review;
   - sharing between partners: what we learn bridging one, we offer to the others.
4. **n3xu5 versions are polish and freedom, not forks.** When n3xu5 ships its own build of a
   partner's app, it's the upstream release plus our host bridge, our defaults and our docs.
   A change that only works in our copy is a bug in our process.
5. **Credit is visible.** Every bridged app names its upstream, its licence and a link to
   contribute, on the page where members use it.
6. **Never disparage.** We compare honestly (what each does, what each lacks) and we say what
   we've learned from each. We don't run anyone down, including proprietary products.

## 2. Office: ArtCraft and LibreOffice, side by side

D-23 chose ArtCraft's apps for **in-browser** editing because they keep documents encrypted
end to end. D-24 adds **LibreOffice** as the second answer to the same problem:

| | ArtCraft (WordCraft, GridCraft, DeckCraft, PdfCraft) | LibreOffice |
|---|---|---|
| Where it runs | in the member's browser (WebAssembly), from `office.<coop>` | on the member's own computer |
| What n3xu5 does | hosts the pinned build behind the relay (RS-70) | **"Open in LibreOffice"**: download decrypted in the tab, edit locally, upload the encrypted result (with `?replace=`), and docs for doing it in one step |
| Maturity | alpha, fast-moving | decades, very complete |
| Formats | DOCX, XLSX, PPTX, PDF | ODF natively, plus the OOXML set |

Built 2026-11-18: `OFFICE.md` §8 has what it does and the members' how-to.

Neither is the "real" one. The files page offers both whenever both fit the file, and it
never stores anything that only one of them can read.

**LibreOffice Online / Collabora stays out** (D-23 still holds): it renders documents on our
server, so the operator could read them.

**What we'd offer between the two:** ODF test files and round-trip bugs found in ArtCraft go to
both projects. LibreOffice's long format-compatibility experience (its import filter test
corpora, for example) is something ArtCraft can learn from, and we'd point to it in issues
rather than reimplement it.

## 3. Art: Krita and ArtCraft

ArtCraft also builds creative tools; Krita is the mature free painting app. Nova asked us to
*"bring ArtCraft insights to Krita and Krita insights to ArtCraft."* Concretely, n3xu5's part:

- **Hosting both:** `.kra` and ArtCraft's formats get previews and "open with" on the files
  page; Krita on the desktop follows the LibreOffice download-edit-upload flow.
- **Carrying insights:**
  - **ArtCraft → Krita:** one command registry behind the UI, the CLI, a JSON control channel
    and MCP (so agents and scripts drive the app the same way people do), and a
    WebAssembly build of the same code.
  - **Krita → ArtCraft:** brush engines, colour management, tablet and pressure handling,
    and a long-lived volunteer community with a clear contribution path.
  - This is offered as **issues and discussions in each project's own channels**, written
    to that project's norms. Nothing is posted without Nova's go-ahead on the text (it goes
    out under her account).
- **Not doing:** building a third painting app.

## 4. How we decide (for each new area)

1. **Survey:** what free projects exist, their licence, maturity, how they accept
   contributions, and whether they can keep member data encrypted.
2. **Bridge** the best fit, and a second one where members' needs genuinely differ.
3. **List what's missing**, and open it upstream (an issue, an RFC, a PR), before writing a
   local fix.
4. **Write it down** in this folder: the survey, the bridge, what went upstream and its state.

## 5. Open questions for Nova

- Which other areas get this treatment first? The obvious ones: **chat** (Matrix/Element,
  already bridged), **media** (Jellyfin, already planned), **maps**, **forms**, **git**
  (Gitea now, a Rust forge later).
- Do we want a public **"partners" page** on n3xu5.art that lists each upstream, what we use
  it for, and how to contribute to it? (Recommended: yes, it's §1.5 in one place.)
