# 04-names.ods

Workbook names Rate, Base and the named expression Taxed; sheet Local has its own Rate that shadows the workbook one, so Local.B2 = 250*0.2 = 50, not 17.5.

Made by `make.py` in LibreOffice 25.2.3.2. Each row is a non-empty cell as Calc shows it after recalculating: the formula (if any) and the displayed text.

## Sheet `Inputs` (active)

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | rate |
| B1 |  | 0.07 |
| A2 |  | base |
| B2 |  | 250 |
| A4 |  | tax |
| B4 | `=Base*Rate` | 17.5 |
| A5 |  | taxed (named expr) |
| B5 | `=Taxed` | 267.5 |

## Sheet `Local`

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | local rate |
| B1 |  | 0.2 |
| A2 |  | base * local Rate |
| B2 | `=Base*Rate` | 50 |

## Names

| Name | Scope | Refers to |
|---|---|---|
| Base | workbook | `$Inputs.$B$2` |
| Rate | workbook | `$Inputs.$B$1` |
| Taxed | workbook | `Base*(1+Rate)` |
| Rate | sheet `Local` | `$Local.$B$1` |

