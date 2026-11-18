# 02-cross-sheet.ods

References to other sheets, including a sheet name with a space and an apostrophe (Bob's Totals). Summary.B1 and B2 should stay live.

Made by `make.py` in LibreOffice 25.2.3.2. Each row is a non-empty cell as Calc shows it after recalculating: the formula (if any) and the displayed text.

## Sheet `Data` (active)

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | north |
| B1 |  | 120 |
| A2 |  | south |
| B2 |  | 80 |
| A3 |  | east |
| B3 |  | 45 |
| A4 |  | west |
| B4 |  | 60 |

## Sheet `Bob's Totals`

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | sum |
| B1 | `=SUM($Data.B1:B4)` | 305 |
| A2 |  | north |
| B2 | `=$Data.B1` | 120 |
| A3 |  | max |
| B3 | `=MAX($Data.B1:B4)` | 120 |

## Sheet `Summary`

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | from totals |
| B1 | `=$'Bob''s Totals'.B1*2` | 610 |
| A2 |  | share of north |
| B2 | `=$Data.B1/$'Bob''s Totals'.B1` | 39.3% |

