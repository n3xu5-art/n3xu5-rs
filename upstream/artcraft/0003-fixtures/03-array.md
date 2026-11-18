# 03-array.ods

C2:C4 is one array formula spanning three cells; C7 is a single-cell array formula. Both should import as array formulas, not three constants.

Made by `make.py` in LibreOffice 25.2.3.2. Each row is a non-empty cell as Calc shows it after recalculating: the formula (if any) and the displayed text.

## Sheet `Arrays` (active)

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | qty |
| B1 |  | price |
| C1 |  | array: qty*price |
| A2 |  | 2 |
| B2 |  | 10 |
| C2 | `{=A2:A4*B2:B4}` | 20 |
| A3 |  | 3 |
| B3 |  | 20 |
| C3 | `{=A2:A4*B2:B4}` | 60 |
| A4 |  | 4 |
| B4 |  | 30 |
| C4 | `{=A2:A4*B2:B4}` | 120 |
| A6 |  | sumproduct |
| C6 | `=SUMPRODUCT(A2:A4;B2:B4)` | 200 |
| A7 |  | array sum |
| C7 | `{=SUM(A2:A4*B2:B4)}` | 200 |

