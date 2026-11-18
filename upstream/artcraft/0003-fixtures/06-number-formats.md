# 06-number-formats.ods

Number formats from ODF data styles. Each B cell should display exactly as listed below. Row 12 is midnight at the start of 2026-11-19 (Calc can't save a literal 24:00, see #4359). Rows 13 and 14 are durations (#4358).

Made by `make.py` in LibreOffice 25.2.3.2. Each row is a non-empty cell as Calc shows it after recalculating: the formula (if any) and the displayed text.

## Sheet `Numbers` (active)

| Cell | Formula | Shows |
|---|---|---|
| A1 |  | kind |
| B1 |  | value |
| A2 |  | currency |
| B2 |  | $1,234.50 |
| A3 |  | negative currency in red |
| B3 |  | -$42.25 |
| A4 |  | percent |
| B4 |  | 12.5% |
| A5 |  | thousands |
| B5 |  | 9,876,543 |
| A6 |  | scientific |
| B6 |  | 1.23E-04 |
| A7 |  | fraction |
| B7 |  | 1 3/4 |
| A8 |  | date |
| B8 |  | 2026-11-18 |
| A9 |  | long date |
| B9 |  | Wednesday, November 18, 2026 |
| A10 |  | time |
| B10 |  | 13:30 |
| A11 |  | date and time |
| B11 |  | 2026-11-18 18:00:00 |
| A12 |  | midnight at the end of a day |
| B12 |  | 2026-11-19 00:00:00 |
| A13 |  | duration over a day |
| B13 |  | 36:00:00 |
| A14 |  | duration of zero days |
| B14 |  | 06:00:00 |
| A15 |  | text that looks like a number |
| B15 |  | 00123 |
| A16 |  | positive;negative;zero sections |
| B16 |  | zero |

