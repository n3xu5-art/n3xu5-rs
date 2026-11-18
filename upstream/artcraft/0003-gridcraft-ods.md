# 0003: LibreOffice Calc files in GridCraft  (project: storytold/gridcraft, shape: test report on an open PR, then fixture PRs)

**State:** drafted; fixtures made (2026-11-18, `0003-fixtures/`). Nothing posted.
**Noticed:** 2026-11-18, by Nova: GridCraft handles LibreOffice Calc files poorly. Drive sends every
`.ods` to GridCraft (`office.mjs`, `EXTENSIONS.gridcraft`).

## What happens
GridCraft 0.19.1 imports `.ods` as data only (its own `docs/ods-import.md` and
`docs/file-format-parity.md`, row `.ods`):

- formulas come in as their last saved results, so changing an input recalculates nothing;
- formatting, number formats, charts, images, names and comments are dropped;
- it can't write `.ods`. Save becomes Save As with an `.xlsx` name.

For a member that means opening a Calc file from Drive and getting a flat copy. Saving makes a new
`.xlsx` beside the original. The `.ods` itself isn't overwritten, but the work happens in a file that
has lost its formulas and formatting.

## How to see it
Make a sheet in LibreOffice Calc with an input cell, `=B2*2`, a currency format and a bold header,
and save it as `.ods`. Open it from n3xu5's Drive in GridCraft (or run `gridcraft-cli info x.ods`):
the warning names the limits, the formula cell is a plain number, and the formatting is gone.

## Already known upstream (checked 2026-11-18)
This is well covered, so we shouldn't open a new issue:

- **#16** ".ods support?" (open) is the tracking issue for ODS, including saving. **#3722** (save as
  .ods) and **#3525** (formulas) were closed as duplicates of #16 and #711.
- **#711** (open): import formulas, not cached values. **#754** (open): sheet renames break
  translated formulas.
- **PR #1575** "ODS: formulas, formatting and export", by alex-ctms: +3313/−118, opened 10-15, last
  touched 11-01, **no reviews or comments yet**. It covers live formulas (OpenFormula translated to
  Excel syntax), named ranges, cell styles, number formats, layout, hidden sheets, and `.ods` output.
- **PR #765**, by edurbs: formula import (#711).
- **A groundwork series by alehel**, opened 11-13 and 11-14 (#4104, #4135, #4136, #4139, #4140,
  #4142–#4145): model changes ODS needs (printer dialects for formulas, padding, outlined fonts,
  protection, text defaults). This looks like #1575 being split into reviewable pieces.
- **Import bug fixes by Hamza0101**, opened 11-16 (#4371–#4373), plus open bugs #4301, #4358,
  #4359 and #4441–#4443.
- **#1977** asks for Calc macros (BASIC and Python), which nobody has picked up.

Several people are already writing this code. Code of ours would compete with them.

## What we propose
Help the work that exists land, by testing it with real Calc files. No code of our own.

1. **A small fixture set, made by us in LibreOffice Calc, released CC0.** Their asset rule forbids
   other vendors' sample files, so LibreOffice's own test files can't go in; files we write
   ourselves can. About ten small `.ods` files, each testing one thing:
   - formulas: arithmetic, `SUM` over ranges, `IF`, `VLOOKUP`, references to another sheet, a
     sheet name with spaces and quotes, and an array formula;
   - named ranges at workbook and sheet scope;
   - cell styles: bold, colours, borders, wrapping, merged cells;
   - number formats: currency, percentage, dates (including 24:00, see #4359), durations
     (#4358), and conditional `[Red]` formats;
   - hidden rows, columns and sheets, and the saved active sheet (#4441, #4442);
   - error values (#4301);
   - things that should only produce a warning: a chart, an image, a comment, a conditional format.

   For each file, a short note says what Calc shows (the values, and how the cells look), so a test
   can compare against it.
2. **A test report on PR #1575**, as a comment: build the branch, open each fixture, save it back
   as `.ods`, reopen the result in LibreOffice, and list what survives and what doesn't, per file.
   That's the review the PR hasn't had. After that, the same for alehel's split PRs as they land.
3. **If they want the fixtures in the tree**, a pull request adding them under
   `crates/xlsx/src/tests/` (wherever `ods_tests.rs` keeps its files), with `ATTRIBUTION.md` rows
   (author Nova, CC0). Only if a maintainer asks: rule 7 in their `AGENTS.md` is "check, then claim",
   so the comment comes first.
4. **Not now:** Calc macros (#1977). That's a large design question for them, not a gap we can fill
   by testing.

### Draft comment for #1575 (for Nova to edit and post)

> Hi, I host GridCraft's web build for a small co-op, and our members mostly have LibreOffice Calc
> files, so this PR is the one we're watching. I'd like to help it land by testing it against real
> Calc files. I've made ten small `.ods` files in LibreOffice 25.2 (my own content, CC0), each
> covering one area: formulas, named ranges, styles, number formats, hidden sheets, error values,
> and what should only warn. My plan is to build this branch, open each file, save it back as
> `.ods`, reopen it in Calc, and post per-file results here. Would that be useful, and is there a
> branch I should test instead now that the groundwork PRs (#4104, #4135, …) are splitting it up?
> If you'd like the files as fixtures in the tree, I can open a PR with `ATTRIBUTION.md` rows.
>
> (An AI agent helped me prepare the files and this test plan.)

The files and their expected results are in `0003-fixtures/`. Run step 2 below before posting, so the comment can link results instead of a plan.

## Our side (n3xu5), meanwhile
- **"Open in LibreOffice" for `.ods`.** UPSTREAM.md §2 promises the desktop path (decrypt in the
  browser, edit locally, upload the result with `?replace=`), but it isn't built: nothing in
  `crates/web` mentions LibreOffice. Until GridCraft handles Calc files well, the files page should
  offer it first for `.ods` and keep GridCraft as the second choice. This is a separate n3xu5 task,
  not part of this entry.
- **Say what GridCraft does to `.ods`** where Drive offers it: "opens the data; formulas and
  formatting stay in the original file; saving makes an .xlsx copy". One line in `office.mjs`'s
  list, so nobody is surprised.
- When #1575 (or its pieces) ships in a release, pin it with `scripts/fetch-office.sh`, rerun the
  fixtures through Drive, and drop the warning.

## Fits their rules because
- **No duplicate issue:** #16 and #711 already track this, so we comment instead of opening one.
- **No competing code:** we test and supply fixtures for the PRs that exist.
- **Clean room and assets:** the fixtures are original, CC0, recorded in `ATTRIBUTION.md`, and
  contain no vendor sample files or templates.
- **Check, then claim:** we comment before doing anything in their tree.
- **No CI changes.**

## Proof (their gate; n3xu5 check)
To do:
1. ✅ 2026-11-18: ten fixtures in `0003-fixtures/`, made by `make.py` in LibreOffice 25.2.3.2,
   each with a notes file of what Calc shows. They're checked to read back in Calc unchanged.
2. Build PR #1575's branch in `DevOps/OSS/forks/gridcraft/` and run `gridcraft-cli convert` both
   ways on each fixture. Then run `cargo xtask ci` there if we add anything.
3. Through n3xu5: open each fixture from Drive in GridCraft 0.19.1 now (the baseline), and again on
   the release that carries the work.

## Log
- 2026-11-18: noticed (Nova). Upstream state surveyed: #16, #711, #754, #1977, PR #1575, PR #765,
  alehel's groundwork series and the import-bug PRs. Drafted; shape chosen: a test report and
  fixtures, not an issue or code.
- 2026-11-18: fixtures made (`0003-fixtures/`, CC0). Along the way, a possible LibreOffice
  round-trip bug: a custom currency format saved into `styles.xml` and shown as General on reload.
  Seen only through the API; check it in the Calc window before reporting (fixtures README).
