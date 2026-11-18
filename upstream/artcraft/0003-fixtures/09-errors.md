# 09-errors.ods

Error results (#4301): each should import as that error value, not as text. B7 and B8 are formulas that handle an error.

Made by `make.py` in LibreOffice 25.2.3.2. Each row is a non-empty cell as Calc shows it after recalculating: the formula (if any) and the displayed text.

## Sheet `Errors` (active)

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | case |
| B1 |  | result |
| A2 |  | divide by zero |
| B2 | `=1/0` | #DIV/0! |
| A3 |  | not available |
| B3 | `=NA()` | #N/A |
| A4 |  | wrong type |
| B4 | `="text"+1` | #VALUE! |
| A5 |  | bad reference |
| B5 | `=INDIRECT("nowhere")` | #REF! |
| A6 |  | unknown name |
| B6 | `=nosuchname*2` | #NAME? |
| A7 |  | caught |
| B7 | `=IFERROR(1/0;"caught")` | caught |
| A8 |  | error test |
| B8 | `=ISERROR(B2)` | TRUE |

