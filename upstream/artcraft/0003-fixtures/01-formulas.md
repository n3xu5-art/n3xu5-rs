# 01-formulas.ods

Formulas should import as live formulas: change B2 and D2, D6, D8, D10, D11 should recalculate. D13 is a formula with a date format.

Made by `make.py` in LibreOffice 25.2.3.2. Each row is a non-empty cell as Calc shows it after recalculating: the formula (if any) and the displayed text.

## Sheet `Formulas` (active)

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | item |
| B1 |  | qty |
| C1 |  | price |
| D1 |  | line total |
| A2 |  | zines |
| B2 |  | 12 |
| C2 |  | 3.5 |
| D2 | `=B2*C2` | 42 |
| A3 |  | stickers |
| B3 |  | 40 |
| C3 |  | 0.75 |
| D3 | `=B3*C3` | 30 |
| A4 |  | posters |
| B4 |  | 5 |
| C4 |  | 8 |
| D4 | `=B4*C4` | 40 |
| A6 |  | total |
| D6 | `=SUM(D2:D4)` | 112 |
| A7 |  | average qty |
| D7 | `=AVERAGE(B2:B4)` | 19 |
| A8 |  | big order? |
| D8 | `=IF(D6>50;"yes";"no")` | yes |
| A9 |  | price of stickers |
| D9 | `=VLOOKUP("stickers";A2:C4;3;0)` | 0.75 |
| A10 |  | label |
| D10 | `=CONCATENATE(A2;" x";B2)` | zines x12 |
| A11 |  | rounded |
| D11 | `=ROUND(D6/7;2)` | 16 |
| A12 |  | count over 10 |
| D12 | `=COUNTIF(B2:B4;">10")` | 2 |
| A13 |  | a date 30 days on |
| D13 | `=DATE(2026;11;18)+30` | 2026-12-18 |

