#!/usr/bin/env python3
"""Build the 0003 ODS fixtures in LibreOffice Calc itself, then write down what Calc shows.

    python3 make.py            # writes NN-name.ods and NN-name.md beside this script

Each fixture is made through LibreOffice's own API (UNO), recalculated, and saved by Calc as
.ods, so the files are real Calc output with Calc's cached results. The notes file for each one
lists every non-empty cell as Calc has it: the formula (if any) and the text Calc displays.
That is the expected result a spreadsheet importing the file can be checked against.

All content is original and released CC0 (see README.md). Needs `soffice` and Python's `uno`
module (Debian: libreoffice-calc, python3-uno). Runs LibreOffice headless with a throwaway
profile; nothing outside this folder and that profile is touched.
"""
import os
import pathlib
import subprocess
import sys
import tempfile
import time

import uno
from com.sun.star.beans import PropertyValue
from com.sun.star.lang import Locale
from com.sun.star.table import BorderLine2, CellAddress, CellRangeAddress
from com.sun.star.awt import Rectangle, Size, Point

HERE = pathlib.Path(__file__).resolve().parent
EN = Locale("en", "US", "")


def prop(name, value):
    p = PropertyValue()
    p.Name, p.Value = name, value
    return p


# ── LibreOffice ────────────────────────────────────────────────────────────────────────────

def start_office(profile):
    pipe = f"n3xu5fixtures{os.getpid()}"
    proc = subprocess.Popen(
        ["soffice", f"-env:UserInstallation=file://{profile}", "--headless", "--invisible",
         "--nologo", "--norestore", f"--accept=pipe,name={pipe};urp;"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    local = uno.getComponentContext()
    resolver = local.ServiceManager.createInstanceWithContext(
        "com.sun.star.bridge.UnoUrlResolver", local)
    for _ in range(60):
        try:
            ctx = resolver.resolve(f"uno:pipe,name={pipe};urp;StarOffice.ComponentContext")
            desktop = ctx.ServiceManager.createInstanceWithContext("com.sun.star.frame.Desktop", ctx)
            return proc, desktop
        except Exception:
            time.sleep(1)
    proc.kill()
    sys.exit("LibreOffice didn't start")


def new_doc(desktop):
    # Not Hidden: a hidden document has no view, so its active sheet is never saved (headless
    # LibreOffice opens no window either way).
    doc = desktop.loadComponentFromURL("private:factory/scalc", "_blank", 0, (prop("Hidden", False),))
    # LibreOffice 25.2 saves the first number format a new document uses into styles.xml's
    # common styles, and then doesn't apply it when it reloads its own file (seen 2026-11-18:
    # a currency cell came back as General). Spend that first slot on a scratch cell and reset
    # it, so every real format lands in content.xml like the rest.
    scratch = doc.Sheets.getByIndex(0).getCellRangeByName("A1")
    scratch.NumberFormat = doc.NumberFormats.addNew("0.000\" scratch\"", EN)
    scratch.setPropertyToDefault("NumberFormat")
    return doc


def fmt(doc, code):
    nf = doc.NumberFormats
    key = nf.queryKey(code, EN, False)
    return key if key != -1 else nf.addNew(code, EN)


def put(sheet, ref, v):
    """A number, a string, or a formula (a string starting with '=')."""
    c = sheet.getCellRangeByName(ref)
    if isinstance(v, (int, float)):
        c.setValue(v)
    elif isinstance(v, str) and v.startswith("="):
        c.setFormula(v)
    else:
        c.setString(v)
    return c


def line(width=50, color=0x000000):
    b = BorderLine2()
    b.Color, b.OuterLineWidth, b.LineWidth = color, width, width
    return b


# ── the fixtures ───────────────────────────────────────────────────────────────────────────
# Each returns (doc, what-to-check text). Values are made up for the purpose.

def f01_formulas(desktop):
    doc = new_doc(desktop)
    s = doc.Sheets.getByIndex(0)
    s.Name = "Formulas"
    rows = [("item", "qty", "price"), ("zines", 12, 3.5), ("stickers", 40, 0.75), ("posters", 5, 8)]
    for r, row in enumerate(rows, start=1):
        for c, v in zip("ABC", row):
            put(s, f"{c}{r}", v)
    put(s, "D1", "line total")
    for r in (2, 3, 4):
        put(s, f"D{r}", f"=B{r}*C{r}")
    put(s, "A6", "total"); put(s, "D6", "=SUM(D2:D4)")
    put(s, "A7", "average qty"); put(s, "D7", "=AVERAGE(B2:B4)")
    put(s, "A8", "big order?"); put(s, "D8", '=IF(D6>50;"yes";"no")')
    put(s, "A9", "price of stickers"); put(s, "D9", '=VLOOKUP("stickers";A2:C4;3;0)')
    put(s, "A10", "label"); put(s, "D10", '=CONCATENATE(A2;" x";B2)')
    put(s, "A11", "rounded"); put(s, "D11", "=ROUND(D6/7;2)")
    put(s, "A12", "count over 10"); put(s, "D12", '=COUNTIF(B2:B4;">10")')
    put(s, "A13", "a date 30 days on"); s.getCellRangeByName("D13").NumberFormat = fmt(doc, "YYYY-MM-DD")
    put(s, "D13", "=DATE(2026;11;18)+30")
    return doc, ("Formulas should import as live formulas: change B2 and D2, D6, D8, D10, D11 "
                 "should recalculate. D13 is a formula with a date format.")


def f02_cross_sheet(desktop):
    doc = new_doc(desktop)
    data = doc.Sheets.getByIndex(0)
    data.Name = "Data"
    for r, (k, v) in enumerate([("north", 120), ("south", 80), ("east", 45), ("west", 60)], start=1):
        put(data, f"A{r}", k); put(data, f"B{r}", v)
    doc.Sheets.insertNewByName("Bob's Totals", 1)
    tot = doc.Sheets.getByName("Bob's Totals")
    put(tot, "A1", "sum"); put(tot, "B1", "=SUM($Data.B1:B4)")
    put(tot, "A2", "north"); put(tot, "B2", "=$Data.B1")
    put(tot, "A3", "max"); put(tot, "B3", "=MAX($Data.B1:B4)")
    doc.Sheets.insertNewByName("Summary", 2)
    summ = doc.Sheets.getByName("Summary")
    put(summ, "A1", "from totals"); put(summ, "B1", "=$'Bob''s Totals'.B1*2")
    put(summ, "A2", "share of north"); put(summ, "B2", "=$Data.B1/$'Bob''s Totals'.B1")
    summ.getCellRangeByName("B2").NumberFormat = fmt(doc, "0.0%")
    return doc, ("References to other sheets, including a sheet name with a space and an "
                 "apostrophe (Bob's Totals). Summary.B1 and B2 should stay live.")


def f03_array(desktop):
    doc = new_doc(desktop)
    s = doc.Sheets.getByIndex(0)
    s.Name = "Arrays"
    put(s, "A1", "qty"); put(s, "B1", "price"); put(s, "C1", "array: qty*price")
    for r, (q, p) in enumerate([(2, 10), (3, 20), (4, 30)], start=2):
        put(s, f"A{r}", q); put(s, f"B{r}", p)
    s.getCellRangeByName("C2:C4").setArrayFormula("=A2:A4*B2:B4")
    put(s, "A6", "sumproduct"); put(s, "C6", "=SUMPRODUCT(A2:A4;B2:B4)")
    put(s, "A7", "array sum"); s.getCellRangeByName("C7").setArrayFormula("=SUM(A2:A4*B2:B4)")
    return doc, ("C2:C4 is one array formula spanning three cells; C7 is a single-cell array "
                 "formula. Both should import as array formulas, not three constants.")


def f04_names(desktop):
    doc = new_doc(desktop)
    s = doc.Sheets.getByIndex(0)
    s.Name = "Inputs"
    put(s, "A1", "rate"); put(s, "B1", 0.07)
    put(s, "A2", "base"); put(s, "B2", 250)
    names = doc.NamedRanges
    names.addNewByName("Rate", "$Inputs.$B$1", CellAddress(0, 0, 0), 0)
    names.addNewByName("Base", "$Inputs.$B$2", CellAddress(0, 0, 0), 0)
    names.addNewByName("Taxed", "Base*(1+Rate)", CellAddress(0, 0, 0), 0)  # a named expression
    put(s, "A4", "tax"); put(s, "B4", "=Base*Rate")
    put(s, "A5", "taxed (named expr)"); put(s, "B5", "=Taxed")
    doc.Sheets.insertNewByName("Local", 1)
    loc = doc.Sheets.getByName("Local")
    put(loc, "A1", "local rate"); put(loc, "B1", 0.2)
    loc.NamedRanges.addNewByName("Rate", "$Local.$B$1", CellAddress(1, 0, 0), 0)  # sheet scope
    put(loc, "A2", "base * local Rate"); put(loc, "B2", "=Base*Rate")
    return doc, ("Workbook names Rate, Base and the named expression Taxed; sheet Local has its "
                 "own Rate that shadows the workbook one, so Local.B2 = 250*0.2 = 50, not 17.5.")


def f05_styles(desktop):
    doc = new_doc(desktop)
    s = doc.Sheets.getByIndex(0)
    s.Name = "Styles"
    h = s.getCellRangeByName("A1:C1")
    h.merge(True)
    put(s, "A1", "Merged, bold, centred header on a dark fill")
    h.CharWeight = 150.0  # bold
    h.CharColor = 0xFFFFFF
    h.CellBackColor = 0x2A2140
    h.HoriJustify = uno.Enum("com.sun.star.table.CellHoriJustify", "CENTER")
    put(s, "A3", "italic red"); c = s.getCellRangeByName("A3"); c.CharPosture = uno.Enum("com.sun.star.awt.FontSlant", "ITALIC"); c.CharColor = 0xC00000
    put(s, "A4", "underlined"); s.getCellRangeByName("A4").CharUnderline = 1
    put(s, "A5", "struck"); s.getCellRangeByName("A5").CharStrikeout = 1
    put(s, "A6", "18 pt"); s.getCellRangeByName("A6").CharHeight = 18.0
    put(s, "B3", "boxed"); b = s.getCellRangeByName("B3")
    b.TopBorder = b.BottomBorder = b.LeftBorder = b.RightBorder = line(35)
    put(s, "B4", "thick blue bottom"); s.getCellRangeByName("B4").BottomBorder = line(100, 0x1F4E9A)
    put(s, "B5", "a long sentence that wraps inside its cell instead of spilling over")
    w = s.getCellRangeByName("B5"); w.IsTextWrapped = True
    s.Columns.getByIndex(1).Width = 3500
    put(s, "C3", "rotated 45"); s.getCellRangeByName("C3").RotateAngle = 4500
    put(s, "C4", "right"); s.getCellRangeByName("C4").HoriJustify = uno.Enum("com.sun.star.table.CellHoriJustify", "RIGHT")
    put(s, "C5", "top"); s.getCellRangeByName("C5").VertJustify = 1  # TOP
    s.Rows.getByIndex(4).Height = 1500
    put(s, "C6", "yellow fill"); s.getCellRangeByName("C6").CellBackColor = 0xFFF2A8
    put(s, "A8", "indented"); s.getCellRangeByName("A8").ParaIndent = 500
    return doc, ("Formatting only: merged header A1:C1, font styles in column A, borders in B3/B4, "
                 "wrapping in B5 (column B is wider, row 5 taller), rotation and alignment in "
                 "column C, an indent in A8. Compare against how Calc shows it.")


def f06_numbers(desktop):
    doc = new_doc(desktop)
    s = doc.Sheets.getByIndex(0)
    s.Name = "Numbers"
    rows = [
        ("currency", 1234.5, "[$$-409]#,##0.00;-[$$-409]#,##0.00"),
        ("negative currency in red", -42.25, "[$$-409]#,##0.00;[RED]-[$$-409]#,##0.00"),
        ("percent", 0.125, "0.0%"),
        ("thousands", 9876543, "#,##0"),
        ("scientific", 0.000123, "0.00E+00"),
        ("fraction", 1.75, "# ?/?"),
        ("date", 46344, "YYYY-MM-DD"),  # 2026-11-18
        ("long date", 46344, "DDDD, MMMM D, YYYY"),
        ("time", 0.5625, "HH:MM"),  # 13:30
        ("date and time", 46344.75, "YYYY-MM-DD HH:MM:SS"),
        ("midnight at the end of a day", 46345, "YYYY-MM-DD HH:MM:SS"),
        ("duration over a day", 1.5, "[HH]:MM:SS"),  # 36:00:00
        ("duration of zero days", 0.25, "[HH]:MM:SS"),  # 06:00:00
        ("text that looks like a number", "00123", "@"),
        ("positive;negative;zero sections", 0, '0.00;(0.00);"zero"'),
    ]
    put(s, "A1", "kind"); put(s, "B1", "value")
    for r, (label, v, code) in enumerate(rows, start=2):
        put(s, f"A{r}", label)
        c = s.getCellRangeByName(f"B{r}")
        if isinstance(v, str):
            c.NumberFormat = fmt(doc, code)  # text format first, so "00123" stays text
            c.setString(v)
        else:
            c.setValue(v)
            c.NumberFormat = fmt(doc, code)
    s.Columns.getByIndex(0).Width = 7000
    s.Columns.getByIndex(1).Width = 6000
    return doc, ("Number formats from ODF data styles. Each B cell should display exactly as "
                 "listed below. Row 12 is midnight at the start of 2026-11-19 (Calc can't save a "
                 "literal 24:00, see #4359). Rows 13 and 14 are durations (#4358).")


def f07_hidden(desktop):
    doc = new_doc(desktop)
    s = doc.Sheets.getByIndex(0)
    s.Name = "Visible"
    for r in range(1, 6):
        for c in "ABCD":
            put(s, f"{c}{r}", f"{c}{r}")
    s.Rows.getByIndex(2).IsVisible = False      # row 3
    s.Columns.getByIndex(2).IsVisible = False   # column C
    doc.Sheets.insertNewByName("Hidden", 1)
    hid = doc.Sheets.getByName("Hidden")
    put(hid, "A1", "this sheet is hidden"); put(hid, "A2", 99)
    hid.IsVisible = False
    doc.Sheets.insertNewByName("Uses hidden", 2)
    u = doc.Sheets.getByName("Uses hidden")
    put(u, "A1", "=$Hidden.A2+1")
    return doc, ("Row 3 and column C of Visible are hidden; the sheet Hidden is hidden (#4442) "
                 "and should stay hidden, and out of a whole-workbook PDF. 'Uses hidden'.A1 reads it.")


def f08_active_sheet(desktop):
    doc = new_doc(desktop)
    for i, name in enumerate(["First", "Second", "Third"]):
        if i:
            doc.Sheets.insertNewByName(name, i)
        sh = doc.Sheets.getByIndex(i)
        sh.Name = name
        put(sh, "A1", f"this is {name}")
    doc.CurrentController.setActiveSheet(doc.Sheets.getByName("Third"))
    return doc, ("Three visible sheets, saved with Third active (#4441): it should open on Third.")


def f09_errors(desktop):
    doc = new_doc(desktop)
    s = doc.Sheets.getByIndex(0)
    s.Name = "Errors"
    cases = [
        ("divide by zero", "=1/0"),
        ("not available", "=NA()"),
        ("wrong type", '="text"+1'),
        ("bad reference", '=INDIRECT("nowhere")'),
        ("unknown name", "=NoSuchName*2"),
        ("caught", '=IFERROR(1/0;"caught")'),
        ("error test", "=ISERROR(B2)"),
    ]
    put(s, "A1", "case"); put(s, "B1", "result")
    for r, (label, f) in enumerate(cases, start=2):
        put(s, f"A{r}", label); put(s, f"B{r}", f)
    s.Columns.getByIndex(0).Width = 4500
    return doc, ("Error results (#4301): each should import as that error value, not as text. "
                 "B7 and B8 are formulas that handle an error.")


def f10_warn_only(desktop):
    doc = new_doc(desktop)
    s = doc.Sheets.getByIndex(0)
    s.Name = "Extras"
    put(s, "A1", "month"); put(s, "B1", "sales")
    for r, (m, v) in enumerate([("Jan", 5), ("Feb", 9), ("Mar", 14), ("Apr", 7)], start=2):
        put(s, f"A{r}", m); put(s, f"B{r}", v)
    s.Annotations.insertNew(CellAddress(0, 1, 3), "Comment: March had the zine fair.")
    rng = s.getCellRangeByName("B2:B5")
    cf = rng.ConditionalFormat
    cf.addNew((prop("Operator", uno.Enum("com.sun.star.sheet.ConditionOperator", "GREATER")),
               prop("Formula1", "10"), prop("StyleName", "Good")))
    rng.ConditionalFormat = cf
    v = rng.Validation
    v.Type = uno.Enum("com.sun.star.sheet.ValidationType", "WHOLE")
    v.setOperator(uno.Enum("com.sun.star.sheet.ConditionOperator", "BETWEEN"))
    v.setFormula1("0"); v.setFormula2("100")
    rng.Validation = v
    area = CellRangeAddress(0, 0, 0, 1, 4)
    s.Charts.addNewByName("Sales", Rectangle(5000, 500, 10000, 7000), (area,), True, True)
    shape = doc.createInstance("com.sun.star.drawing.RectangleShape")
    s.DrawPage.add(shape)
    shape.Size = Size(3000, 1500)
    shape.Position = Point(5000, 8000)
    shape.FillColor = 0x7B5CC4
    return doc, ("Things GridCraft may not import yet, which should at least warn rather than "
                 "vanish silently: a chart, a drawn shape, a comment on B4, a conditional format "
                 "(B over 10 uses the Good style), and validation (whole numbers 0 to 100) on B2:B5. "
                 "The data itself must come through.")


FIXTURES = [
    ("01-formulas", f01_formulas), ("02-cross-sheet", f02_cross_sheet), ("03-array", f03_array),
    ("04-names", f04_names), ("05-styles", f05_styles), ("06-number-formats", f06_numbers),
    ("07-hidden", f07_hidden), ("08-active-sheet", f08_active_sheet), ("09-errors", f09_errors),
    ("10-warn-only", f10_warn_only),
]


# ── reading back what Calc shows ───────────────────────────────────────────────────────────

def shown(doc):
    """Every non-empty cell's displayed text, keyed by sheet and position."""
    seen = {}
    for i in range(doc.Sheets.Count):
        sh = doc.Sheets.getByIndex(i)
        cur = sh.createCursor()
        cur.gotoEndOfUsedArea(False)
        end = cur.RangeAddress
        for r in range(end.EndRow + 1):
            for c in range(end.EndColumn + 1):
                t = sh.getCellByPosition(c, r).String
                if t:
                    seen[(sh.Name, r, c)] = t
    return seen


def describe(doc, name, check, version):
    out = [f"# {name}.ods", "", check, "",
           f"Made by `make.py` in LibreOffice {version}. Each row is a non-empty cell as Calc "
           "shows it after recalculating: the formula (if any) and the displayed text.", ""]
    sheets = doc.Sheets
    for i in range(sheets.Count):
        sh = sheets.getByIndex(i)
        flags = [] if sh.IsVisible else ["hidden"]
        if doc.CurrentController.ActiveSheet.Name == sh.Name:
            flags.append("active")
        out += [f"## Sheet `{sh.Name}`" + (f" ({', '.join(flags)})" if flags else ""), "",
                "| Cell | Formula | Shows |", "|---|---|---|"]
        cur = sh.createCursor()
        cur.gotoEndOfUsedArea(False)
        end = cur.RangeAddress
        for r in range(end.EndRow + 1):
            for c in range(end.EndColumn + 1):
                cell = sh.getCellByPosition(c, r)
                shows = cell.String
                formula = cell.Formula if cell.Type.value == "FORMULA" else ""
                if not shows and not formula:
                    continue
                ref = cell.AbsoluteName.split(".")[-1].replace("$", "")
                esc = lambda t: t.replace("|", "\\|")
                out.append(f"| {ref} | {('`' + esc(formula) + '`') if formula else ''} | {esc(shows)} |")
        hidden_rows = [str(r + 1) for r in range(end.EndRow + 1) if not sh.Rows.getByIndex(r).IsVisible]
        hidden_cols = [sh.Columns.getByIndex(c).Name for c in range(end.EndColumn + 1)
                       if not sh.Columns.getByIndex(c).IsVisible]
        if hidden_rows or hidden_cols:
            out += ["", f"Hidden rows: {', '.join(hidden_rows) or 'none'}. "
                        f"Hidden columns: {', '.join(hidden_cols) or 'none'}."]
        out.append("")
    names = doc.NamedRanges
    if names.Count:
        out += ["## Names", "", "| Name | Scope | Refers to |", "|---|---|---|"]
        for n in names.ElementNames:
            out.append(f"| {n} | workbook | `{names.getByName(n).Content}` |")
        for i in range(sheets.Count):
            sh = sheets.getByIndex(i)
            for n in sh.NamedRanges.ElementNames:
                out.append(f"| {n} | sheet `{sh.Name}` | `{sh.NamedRanges.getByName(n).Content}` |")
        out.append("")
    return "\n".join(out)


def main():
    version = subprocess.run(["soffice", "--version"], capture_output=True, text=True).stdout.split()[1]
    with tempfile.TemporaryDirectory(prefix="lo-profile-") as profile:
        proc, desktop = start_office(profile)
        try:
            for name, build in FIXTURES:
                doc, check = build(desktop)
                doc.calculateAll()
                before = shown(doc)
                url = uno.systemPathToFileUrl(str(HERE / f"{name}.ods"))
                doc.storeToURL(url, (prop("FilterName", "calc8"),))
                doc.close(True)
                # Describe the saved file, not the one in memory: this is what Calc reads back.
                saved = desktop.loadComponentFromURL(url, "_blank", 0, (prop("Hidden", False),))
                saved.calculateAll()
                after = shown(saved)
                lost = [k for k in before if before[k] != after.get(k)]
                if lost:
                    saved.close(True)
                    sys.exit(f"{name}: Calc reads its own file back differently at {lost[:5]}: "
                             f"{[(before[k], after.get(k)) for k in lost[:5]]}")
                (HERE / f"{name}.md").write_text(describe(saved, name, check, version) + "\n")
                saved.close(True)
                print(f"{name}.ods")
        finally:
            try:
                desktop.terminate()
            except Exception:
                pass
            proc.wait(timeout=30)


if __name__ == "__main__":
    main()
