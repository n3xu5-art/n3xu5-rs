# 07-hidden.ods

Row 3 and column C of Visible are hidden; the sheet Hidden is hidden (#4442) and should stay hidden, and out of a whole-workbook PDF. 'Uses hidden'.A1 reads it.

Made by `make.py` in LibreOffice 25.2.3.2. Each row is a non-empty cell as Calc shows it after recalculating: the formula (if any) and the displayed text.

## Sheet `Visible` (active)

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | A1 |
| B1 |  | B1 |
| C1 |  | C1 |
| D1 |  | D1 |
| A2 |  | A2 |
| B2 |  | B2 |
| C2 |  | C2 |
| D2 |  | D2 |
| A3 |  | A3 |
| B3 |  | B3 |
| C3 |  | C3 |
| D3 |  | D3 |
| A4 |  | A4 |
| B4 |  | B4 |
| C4 |  | C4 |
| D4 |  | D4 |
| A5 |  | A5 |
| B5 |  | B5 |
| C5 |  | C5 |
| D5 |  | D5 |

Hidden rows: 3. Hidden columns: C.

## Sheet `Hidden` (hidden)

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | this sheet is hidden |
| A2 |  | 99 |

## Sheet `Uses hidden`

| Cell | Formula | Shows |
|---|---|---|
| A1 | `=$Hidden.A2+1` | 100 |

