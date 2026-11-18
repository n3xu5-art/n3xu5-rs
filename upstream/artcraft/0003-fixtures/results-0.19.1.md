# Results: gridcraft-cli 0.19.1

16 problems across the fixtures.

## 01-formulas

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- `Formulas`: 11 of 11 formulas came in as plain values (D2, D3, D4, D6, D7, D8, D9, D10…)

## 02-cross-sheet

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- `Bob's Totals`: 3 of 3 formulas came in as plain values (B1, B2, B3)
- `Summary`: 2 of 2 formulas came in as plain values (B1, B2)
- `Summary`: 1 of 4 cells display differently: B2 `39.3%` → `39.34%`

## 03-array

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- `Arrays`: 5 of 5 formulas came in as plain values (C2, C3, C4, C6, C7)

## 04-names

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- `Inputs`: 2 of 2 formulas came in as plain values (B4, B5)
- `Local`: 1 of 1 formulas came in as plain values (B2)
- names: 4 expected, 0 imported

## 05-styles

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- merges: 1 (expected 1); distinct cell styles on the sheet: 0 (13 styled cells in the file; 0 means formatting was dropped)

## 06-number-formats

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- `Numbers`: 13 of 32 cells display differently: B2 `$1,234.50` → `1234.5`; B3 `-$42.25` → `-42.25`; B4 `12.5%` → `12.50%`; B5 `9,876,543` → `9876543`; B6 `1.23E-04` → `0.000123`; B7 `1 3/4` → `1.75`; B9 `Wednesday, November 18, 2026` → `2026-11-18`; B10 `13:30` → `13:30:00.000`…

## 07-hidden

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- `Visible`: hidden rows ['3'] → none
- `Visible`: hidden cols ['C'] → none
- `Hidden`: should be hidden, is visible
- `Uses hidden`: 1 of 1 formulas came in as plain values (A1)

## 08-active-sheet

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- active sheet should be `Third` (index 2), is index 0

## 09-errors

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
Warning: Some ODS values or formula caches were unsupported or missing; their displayed text (or raw value) was kept as text. A formula without either is marked [Unavailable ODS formula result].
- `Errors`: 5 of 5 error results aren't error values (B2 is Text, B3 is Text, B4 is Text, B5 is Text, B6 is Text)
- `Errors`: 7 of 7 formulas came in as plain values (B2, B3, B4, B5, B6, B7, B8)

## 10-warn-only

- warning shown: Warning: ODS data-only import: formulas become their saved results and will not recalculate. Source formatting, charts, images and other features are not imported. Save a new .xlsx file; ODS saving is not supported.
- extras kept: none (the file has a chart, a shape, a comment, a conditional format and validation)

