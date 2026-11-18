# LibreOffice Calc test files for GridCraft's ODS import

Ten small spreadsheets made in LibreOffice Calc 25.2.3.2 by `make.py`. Each one tests one area of
ODS support. Beside each `.ods` is a `.md` listing every non-empty cell as Calc shows it after
recalculating: the formula (if any) and the displayed text. That's the expected result to compare
an import against.

| File | Tests | Related upstream |
|---|---|---|
| `01-formulas` | arithmetic, `SUM`, `AVERAGE`, `IF`, `VLOOKUP`, `CONCATENATE`, `ROUND`, `COUNTIF`, a dated formula | #711 |
| `02-cross-sheet` | references to other sheets, including `Bob's Totals` (a space and an apostrophe) | #711, #754 |
| `03-array` | an array formula over three cells, and a single-cell array formula | #711 |
| `04-names` | workbook names, a named expression, and a sheet-scoped name that shadows a workbook one | #1575 |
| `05-styles` | merged cells, bold, italic, underline, strikethrough, colours, fills, borders, wrapping, rotation, alignment, indent | #1575 |
| `06-number-formats` | currency, red negatives, percent, thousands, scientific, fraction, dates, times, date and time, midnight, durations, text, three-part formats | #4358, #4359 |
| `07-hidden` | a hidden row, a hidden column, a hidden sheet, and a formula reading the hidden sheet | #4442 |
| `08-active-sheet` | three visible sheets saved with the third one active | #4441 |
| `09-errors` | `#DIV/0!`, `#N/A`, `#VALUE!`, `#REF!`, `#NAME?`, plus `IFERROR` and `ISERROR` | #4301 |
| `10-warn-only` | a chart, a drawn shape, a comment, a conditional format, validation | should warn, not vanish |

## How they're made
`python3 make.py` starts LibreOffice headless with a throwaway profile, builds each sheet through
LibreOffice's own API, recalculates, and saves it as `.ods`. Then it reopens the saved file and
**stops if anything Calc displays changed between the document in memory and the reloaded one**.
So each file reads back in Calc exactly as its notes say. Requires `soffice` and Python's `uno`
module (Debian: `libreoffice-calc`, `python3-uno`).

Two LibreOffice behaviours turned up on the way, both worked around in `make.py`:

- **A format set on a formula cell before the formula is entered is the one that sticks.** Set
  after, Calc keeps the date format it picked automatically for the result.
- **A currency format can be lost on reload.** The format `[$$-409]#,##0.00`, in a file that also
  uses the built-in `[$$-409]#,##0.00;[RED]-[$$-409]#,##0.00`, was saved into `styles.xml`, and Calc
  showed that cell as plain `1234.5` when it reopened its own file. Seen only through the API so
  far. Check it by hand in the Calc window before reporting it to LibreOffice. `06` uses the
  built-in two-part currency format instead.

## Checking a GridCraft build
`python3 check.py <path to gridcraft-cli> [--roundtrip] [--out results.md]` opens every file with
that build and reports, per file, where it differs from the notes: displayed text, live formulas,
error values, hidden rows, columns and sheets, the active sheet, names, merges and styles, and the
extras in `10`. `--roundtrip` also saves each file as `.ods` with GridCraft and reopens it in
LibreOffice, checking the displayed text and that formulas are still formulas. Results from
2026-11-18: `results-0.19.1.md` (the release) and `results-pr1575.md` (PR #1575 at `c6beff77`).

## Licence
Everything in this folder (the spreadsheets, the notes, the results, `make.py` and `check.py`) is original work by the
n3xu5 project, released under **CC0 1.0** (public domain dedication,
<https://creativecommons.org/publicdomain/zero/1.0/>). No other product's sample files, templates
or content are used. The numbers are made up.
