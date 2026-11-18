# Results: gridcraft-cli 0.7.0

2 problems across the fixtures.

## 01-formulas

- `Formulas`: all 11 formulas live
- round trip into Calc: all 32 cells display the same
- round trip into Calc: all 11 formulas are still formulas

## 02-cross-sheet

- `Bob's Totals`: all 3 formulas live
- `Summary`: all 2 formulas live
- round trip into Calc: all 18 cells display the same
- round trip into Calc: all 5 formulas are still formulas

## 03-array

- `Arrays`: all 5 formulas live
- `Arrays`: 1 of 16 cells display differently: C2 `20` → `#SPILL!`
- round trip into Calc: all 16 cells display the same
- round trip into Calc: all 5 formulas are still formulas

## 04-names

- `Inputs`: all 2 formulas live
- `Local`: all 1 formulas live
- round trip into Calc: all 12 cells display the same
- round trip into Calc: all 3 formulas are still formulas

## 05-styles

- merges: 1 (expected 1); distinct cell styles on the sheet: 13 (13 styled cells in the file; 0 means formatting was dropped)
- round trip into Calc: all 13 cells display the same

## 06-number-formats

- matches
- round trip into Calc: all 32 cells display the same

## 07-hidden

- `Uses hidden`: all 1 formulas live
- round trip into Calc: all 23 cells display the same
- round trip into Calc: all 1 formulas are still formulas

## 08-active-sheet

- active sheet should be `Third` (index 2), is index 0
- round trip into Calc: all 3 cells display the same

## 09-errors

- `Errors`: all 5 error results are error values
- `Errors`: all 7 formulas live
- round trip into Calc: all 16 cells display the same
- round trip into Calc: all 7 formulas are still formulas

## 10-warn-only

- warning shown: Warning: ODS conditional formatting and data validation are not imported.
Warning: ODS charts, images and shapes are not imported.
Warning: ODS cell comments are not imported.
- extras kept: none (the file has a chart, a shape, a comment, a conditional format and validation)
- round trip into Calc: all 10 cells display the same

