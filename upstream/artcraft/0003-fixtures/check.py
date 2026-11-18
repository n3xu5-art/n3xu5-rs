#!/usr/bin/env python3
"""Check a gridcraft-cli build against the fixtures' notes.

    python3 check.py <gridcraft-cli> [--roundtrip] [--out report.md]

For each NN-name.ods here, gridcraft-cli opens it (`convert` to JSON, `cat --csv` per sheet),
and this compares what GridCraft has with what the notes say Calc shows:
  - every cell's displayed text, and whether it's a live formula;
  - hidden sheets, hidden rows and columns, the active sheet, names, merges;
  - for 10-warn-only, whether the chart, shape, comment, conditional format and validation
    came through or at least produced a warning.

--roundtrip also saves each file back as .ods with gridcraft-cli and reopens that in LibreOffice
(through make.py), comparing what Calc then shows with the notes. Needs a build that writes ODS.

Read-only apart from a temporary folder. Prints a Markdown report.
"""
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import csv
import io

HERE = pathlib.Path(__file__).resolve().parent


def col_name(n):
    s = ""
    n += 1
    while n:
        n, r = divmod(n - 1, 26)
        s = chr(65 + r) + s
    return s


def parse_notes(md):
    """{'sheets': {name: {'flags': set, 'cells': {ref: (formula, shows)}, 'hidden_rows': set, 'hidden_cols': set}},
        'names': [(name, scope)]}"""
    out = {"sheets": {}, "names": [], "order": []}
    cur = None
    for line in md.splitlines():
        m = re.match(r"## Sheet `(.+)`(?: \((.+)\))?$", line)
        if m:
            cur = {"flags": set((m.group(2) or "").split(", ")) - {""}, "cells": {},
                   "hidden_rows": set(), "hidden_cols": set()}
            out["sheets"][m.group(1)] = cur
            out["order"].append(m.group(1))
            continue
        if line.startswith("## Names"):
            cur = None
            continue
        m = re.match(r"Hidden rows: (.+)\. Hidden columns: (.+)\.$", line)
        if m and cur is not None:
            cur["hidden_rows"] = set(m.group(1).split(", ")) - {"none"}
            cur["hidden_cols"] = set(m.group(2).split(", ")) - {"none"}
            continue
        if line.startswith("| ") and not line.startswith("| Cell") and not line.startswith("|---"):
            parts = [p.strip() for p in re.split(r"(?<!\\)\|", line)[1:-1]]
            if cur is not None and len(parts) == 3:
                ref, formula, shows = parts
                cur["cells"][ref] = (formula.strip("`").replace("\\|", "|"), shows.replace("\\|", "|"))
            elif cur is None and len(parts) == 3 and not parts[0].startswith("Name"):
                out["names"].append((parts[0], parts[1]))
    return out


def run(cli, *args):
    p = subprocess.run([cli, *args], capture_output=True, text=True)
    return p.returncode, p.stdout, p.stderr


def gridcraft_view(cli, ods, tmp):
    js = tmp / (ods.stem + ".json")
    code, _, err = run(cli, "convert", str(ods), str(js))
    if code != 0:
        return None, err.strip()
    j = json.loads(js.read_text())
    warnings = "\n".join(l for l in err.splitlines() if l.strip() and not l.startswith("wrote "))
    view = {"warnings": warnings, "sheets": {}, "order": [], "names": j.get("names") or [],
            "active": j.get("active_sheet")}
    for s in j["sheets"]:
        name = s["name"]
        view["order"].append(name)
        formulas, types, style_ids = {}, {}, set()
        for band in (s.get("cells", {}).get("bands") or {}).values():
            for r, row in (band.get("rows") or {}).items():
                for c, cell in row.items():
                    ref = f"{col_name(int(c))}{int(r) + 1}"
                    types[ref] = (cell.get("value") or {}).get("t")
                    style_ids.add(cell.get("style"))
                    f = cell.get("formula")
                    if f:
                        formulas[ref] = f
                        rng = f.get("array") if isinstance(f, dict) else None
                        if rng:  # the cells an array formula covers are part of it
                            for rr in range(rng["start"]["row"], rng["end"]["row"] + 1):
                                for cc in range(rng["start"]["col"], rng["end"]["col"] + 1):
                                    formulas.setdefault(f"{col_name(cc)}{rr + 1}", f)
        code, out, _ = run(cli, "cat", str(ods), "--sheet", name, "--csv")
        shows = {}
        if code == 0:
            for r, row in enumerate(csv.reader(io.StringIO(out))):
                for c, v in enumerate(row):
                    if v != "":
                        shows[f"{col_name(c)}{r + 1}"] = v
        hidden = lambda d: {k for k, v in (d or {}).items() if isinstance(v, dict) and v.get("hidden")}
        view["sheets"][name] = {
            "visibility": s.get("visibility"), "formulas": formulas, "types": types, "shows": shows,
            "hidden_rows": {str(int(k) + 1) for k in hidden(s.get("rows"))},
            "hidden_cols": {col_name(int(k)) for k in hidden(s.get("cols"))},
            "merges": len(s.get("merges") or []), "styles": len(style_ids - {None, 0}),
            "extras": {k: len(s.get(k) or []) for k in
                       ("charts", "shapes", "images", "comments", "cond_formats", "validations")},
        }
    styles = j.get("styles")
    view["styles"] = len(styles) if hasattr(styles, "__len__") else 0
    return view, None


def compare(name, notes, view):
    lines, problems = [], 0
    if view is None:
        return [f"- **didn't open**"], 1
    if view["warnings"]:
        lines.append(f"- warning shown: {view['warnings']}")
    for sheet in notes["order"]:
        want = notes["sheets"][sheet]
        got = view["sheets"].get(sheet)
        if got is None:
            lines.append(f"- sheet `{sheet}`: **missing** (GridCraft has {view['order']})")
            problems += 1
            continue
        bad_value, not_live = [], []
        for ref, (formula, shows) in want["cells"].items():
            have = got["shows"].get(ref, "")
            if have != shows:
                bad_value.append(f"{ref} `{shows}` → `{have}`")
            if formula and ref not in got["formulas"]:
                not_live.append(ref)
        nf = sum(1 for f, _ in want["cells"].values() if f)
        errs = [ref for ref, (_, shows) in want["cells"].items()
                if re.fullmatch(r"#(DIV/0!|N/A|VALUE!|REF!|NAME\?|NUM!|NULL!)", shows)]
        as_text = [ref for ref in errs if got["types"].get(ref) != "Error"]
        if as_text:
            lines.append(f"- `{sheet}`: {len(as_text)} of {len(errs)} error results aren't error values "
                         f"({', '.join(f'{r} is {got['types'].get(r)}' for r in as_text)})")
            problems += 1
        elif errs:
            lines.append(f"- `{sheet}`: all {len(errs)} error results are error values")
        if not_live:
            lines.append(f"- `{sheet}`: {len(not_live)} of {nf} formulas came in as plain values "
                         f"({', '.join(not_live[:8])}{'…' if len(not_live) > 8 else ''})")
            problems += 1
        elif nf:
            lines.append(f"- `{sheet}`: all {nf} formulas live")
        if bad_value:
            lines.append(f"- `{sheet}`: {len(bad_value)} of {len(want['cells'])} cells display differently: "
                         + "; ".join(bad_value[:8]) + ("…" if len(bad_value) > 8 else ""))
            problems += 1
        if "hidden" in want["flags"] and got["visibility"] == "Visible":
            lines.append(f"- `{sheet}`: should be hidden, is visible")
            problems += 1
        for kind in ("hidden_rows", "hidden_cols"):
            if want[kind] != got[kind]:
                lines.append(f"- `{sheet}`: {kind.replace('_', ' ')} {sorted(want[kind]) or 'none'} → "
                             f"{sorted(got[kind]) or 'none'}")
                problems += 1
        if "active" in want["flags"]:
            idx = notes["order"].index(sheet)
            if view["active"] != idx:
                lines.append(f"- active sheet should be `{sheet}` (index {idx}), is index {view['active']}")
                problems += 1
    if notes["names"]:
        got_names = len(view["names"])
        if got_names != len(notes["names"]):
            lines.append(f"- names: {len(notes['names'])} expected, {got_names} imported")
            problems += 1
    if name == "05-styles":
        s = view["sheets"].get("Styles", {})
        lines.append(f"- merges: {s.get('merges')} (expected 1); distinct cell styles on the sheet: "
                     f"{s.get('styles')} (13 styled cells in the file; 0 means formatting was dropped)")
    if name == "10-warn-only":
        ex = view["sheets"].get("Extras", {}).get("extras", {})
        kept = {k: v for k, v in ex.items() if v}
        lines.append(f"- extras kept: {kept or 'none'} (the file has a chart, a shape, a comment, "
                     f"a conditional format and validation)")
    if not lines:
        lines.append("- matches")
    return lines, problems


def roundtrip(cli, ods, notes, tmp):
    """Save as .ods with GridCraft, reopen in LibreOffice, compare displayed text with the notes."""
    sys.path.insert(0, str(HERE))
    import make  # noqa: E402
    import uno  # noqa: E402
    out = tmp / (ods.stem + "-gridcraft.ods")
    code, _, err = run(cli, "convert", str(ods), str(out))
    if code != 0:
        return [f"- round trip: GridCraft can't save .ods: {err.strip()[:200]}"], 1
    lines, problems = [], 0
    with tempfile.TemporaryDirectory(prefix="lo-profile-") as profile:
        proc, desktop = make.start_office(profile)
        try:
            doc = desktop.loadComponentFromURL(uno.systemPathToFileUrl(str(out)), "_blank", 0,
                                               (make.prop("Hidden", False),))
            if doc is None:
                return ["- round trip: **LibreOffice couldn't open GridCraft's .ods**"], 1
            doc.calculateAll()
            got = make.shown(doc)
            live = set()
            for i in range(doc.Sheets.Count):
                sh = doc.Sheets.getByIndex(i)
                cur = sh.createCursor()
                cur.gotoEndOfUsedArea(False)
                end = cur.RangeAddress
                for r in range(end.EndRow + 1):
                    for c in range(end.EndColumn + 1):
                        if sh.getCellByPosition(c, r).Type.value == "FORMULA":
                            live.add((sh.Name, r, c))
            doc.close(True)
        finally:
            try:
                desktop.terminate()
            except Exception:
                pass
            proc.wait(timeout=30)
    bad, dead = [], []
    for sheet in notes["order"]:
        for ref, (formula, shows) in notes["sheets"][sheet]["cells"].items():
            m = re.match(r"([A-Z]+)(\d+)", ref)
            c = sum((ord(ch) - 64) * 26 ** i for i, ch in enumerate(reversed(m.group(1)))) - 1
            key = (sheet, int(m.group(2)) - 1, c)
            if formula and key not in live:
                dead.append(f"{sheet}!{ref}")
            have = got.get(key, "")
            if have != shows:
                bad.append(f"{sheet}!{ref} `{shows}` → `{have}`")
    total = sum(len(s["cells"]) for s in notes["sheets"].values())
    if bad:
        lines.append(f"- round trip into Calc: {len(bad)} of {total} cells differ: " + "; ".join(bad[:8])
                     + ("…" if len(bad) > 8 else ""))
        problems += 1
    else:
        lines.append(f"- round trip into Calc: all {total} cells display the same")
    nf = sum(1 for s_ in notes["sheets"].values() for f, _ in s_["cells"].values() if f)
    if dead:
        lines.append(f"- round trip into Calc: {len(dead)} of {nf} formulas came back as plain values "
                     f"({', '.join(dead[:8])})")
        problems += 1
    elif nf:
        lines.append(f"- round trip into Calc: all {nf} formulas are still formulas")
    return lines, problems


def main():
    args = sys.argv[1:]
    if not args:
        sys.exit(__doc__)
    cli = str(pathlib.Path(args[0]).resolve())
    do_rt = "--roundtrip" in args
    _, ver, _ = run(cli, "--version")
    report = [f"# Results: {ver.strip()}", ""]
    total = 0
    with tempfile.TemporaryDirectory(prefix="gc-check-") as t:
        tmp = pathlib.Path(t)
        for ods in sorted(HERE.glob("[0-9][0-9]-*.ods")):
            notes = parse_notes((HERE / (ods.stem + ".md")).read_text())
            view, err = gridcraft_view(cli, ods, tmp)
            lines, n = compare(ods.stem, notes, view) if view else ([f"- **didn't open**: {err[:300]}"], 1)
            if do_rt and view:
                rl, rn = roundtrip(cli, ods, notes, tmp)
                lines += rl
                n += rn
            total += n
            report += [f"## {ods.stem}", ""] + lines + [""]
    report.insert(2, f"{total} problems across the fixtures.\n")
    text = "\n".join(report)
    if "--out" in args:
        pathlib.Path(args[args.index("--out") + 1]).write_text(text + "\n")
    print(text)


if __name__ == "__main__":
    main()
