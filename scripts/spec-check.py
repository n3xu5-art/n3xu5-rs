#!/usr/bin/env python3
"""Validate n3xu5's standards written in logical notation (spec/README.md).

1. Every JSON Schema in spec/schema/ is itself valid (draft 2020-12).
2. Every file a schema governs satisfies it (spec/INDEX.json, spec/machines/*.json,
   scenarios/**/*.toml, docs/routes.json, static/learn/COURSES.json, the two static manifests).
3. Cross-references hold: a standard's check is a real recipe, its files and sources exist, a
   decision it names is in tasks/00-RESTACK.md, each decision row since D-35 says who decided,
   member crates take dependencies only from the workspace, every ignored advisory has a reason,
   a manifest's hashes match the bytes, and so on.
4. Every behaviour model in spec/machines/ is explored state by state: each invariant holds in
   every reachable state, each action fires somewhere, each `reachable` target is reached, and a
   state with no way forward is one the model allows to be terminal.
5. The logic copy of a page (spec/pages/*.json) quotes each word of the page, so a change of the
   page without a change of the copy fails.

Prints one line per check and ends with `SPEC PASS` or `SPEC FAIL`; exits 0 or 1.
Needs Python 3.11+ and the `jsonschema` package (pinned in .github/workflows/spec.yml).
"""

from __future__ import annotations

import copy
import glob
import hashlib
import json
import re
import sys
import tomllib
from collections import deque
from html.parser import HTMLParser
from pathlib import Path

try:
    from jsonschema import Draft202012Validator
except ImportError:  # pragma: no cover
    print("spec-check needs the jsonschema package: python3 -m pip install 'jsonschema==4.26.0'")
    print("SPEC FAIL")
    sys.exit(1)

ROOT = Path(__file__).resolve().parent.parent
SPEC = ROOT / "spec"
failures: list[str] = []


def ok(msg: str) -> None:
    print(f"  ok   {msg}")


def fail(msg: str) -> None:
    failures.append(msg)
    print(f"  FAIL {msg}")


def rel(p: Path) -> str:
    return str(p.relative_to(ROOT))


def load_json(p: Path):
    with p.open(encoding="utf-8") as f:
        return json.load(f)


# ── 1 and 2: schemas and the files they govern ──────────────────────────────────────────────

def schema(name: str) -> Draft202012Validator:
    return VALIDATORS[name]


def check_schemas() -> None:
    print("schemas")
    for p in sorted((SPEC / "schema").glob("*.schema.json")):
        try:
            s = load_json(p)
            Draft202012Validator.check_schema(s)
            VALIDATORS[p.name.removesuffix(".schema.json")] = Draft202012Validator(s)
            ok(rel(p))
        except Exception as e:  # noqa: BLE001
            fail(f"{rel(p)}: {e}")


VALIDATORS: dict[str, Draft202012Validator] = {}


def validate(name: str, path: Path, data) -> bool:
    v = VALIDATORS.get(name)
    if v is None:
        fail(f"{rel(path)}: no schema {name}")
        return False
    errs = sorted(v.iter_errors(data), key=lambda e: list(e.absolute_path))
    if errs:
        for e in errs[:5]:
            # For a oneOf, report the deepest reason inside the branch that got furthest.
            while e.context:
                e = max(e.context, key=lambda c: len(c.absolute_path))
            where = "/".join(str(x) for x in e.absolute_path) or "(top)"
            fail(f"{rel(path)} at {where}: {e.message[:200]}")
        return False
    return True


def decisions() -> set[str]:
    text = (ROOT / "tasks/00-RESTACK.md").read_text(encoding="utf-8")
    return set(re.findall(r"^\| \*\*(D-\d+[a-z]?)\*\*", text, flags=re.M))


def recipes() -> set[str]:
    text = (ROOT / "justfile").read_text(encoding="utf-8")
    return set(re.findall(r"^([a-z][a-z0-9-]*)(?:\s[^:\n]*)?:(?!=)", text, flags=re.M))


def check_decisions() -> set[str]:
    print("decisions (tasks/00-RESTACK.md)")
    p = ROOT / "tasks/00-RESTACK.md"
    text = p.read_text(encoding="utf-8")
    rows = re.findall(r"^\| \*\*(D-(\d+)[a-z]?)\*\*([^|]*)\|", text, flags=re.M)
    ids = [r[0] for r in rows]
    dupes = sorted({d for d in ids if ids.count(d) > 1})
    if dupes:
        fail(f"decision ids used twice: {', '.join(dupes)}")
    good = all([validate("decision", p, {"id": i, "n": int(n), "header": h.strip()}) for i, n, h in rows])
    if good and not dupes:
        ok(f"{len(ids)} decisions, each id once; every row since D-35 says who decided and when")
    return set(ids)


def check_index(known_decisions: set[str]) -> None:
    print("standards index (spec/INDEX.json)")
    p = SPEC / "INDEX.json"
    data = load_json(p)
    if not validate("standard", p, data):
        return
    have = recipes()
    seen: set[str] = set()
    named: set[str] = set()
    for s in data["standards"]:
        sid = s["id"]
        if sid in seen:
            fail(f"{sid}: id used twice")
        seen.add(sid)
        enf = s["enforced_by"]
        if enf:
            if enf["recipe"] not in have:
                fail(f"{sid}: enforced_by recipe `{enf['recipe']}` is not in the justfile")
            for f in enf.get("files", []):
                if not (ROOT / f).exists():
                    fail(f"{sid}: enforced_by file {f} doesn't exist")
            if "ci" in enf and not (ROOT / enf["ci"]).exists():
                fail(f"{sid}: CI file {enf['ci']} doesn't exist")
        for key in ("model", "schema"):
            if key in s:
                named.add(s[key])
                if not (ROOT / s[key]).exists():
                    fail(f"{sid}: {key} {s[key]} doesn't exist")
        for src in s["sources"]:
            if src.startswith(("vault:", "devops:")):
                continue
            path = src.split("#", 1)[0].split(" (", 1)[0].strip()
            if not (ROOT / path).exists():
                fail(f"{sid}: source {path} doesn't exist")
        for d in s.get("decisions", []):
            if d not in known_decisions:
                fail(f"{sid}: decision {d} isn't in tasks/00-RESTACK.md")
    kinds = {k: sum(1 for s in data["standards"] if s["kind"] == k) for k in ("standard", "convention", "procedure", "pipeline")}
    ok(f"{len(seen)} entries: " + ", ".join(f"{n} {k}" for k, n in kinds.items()))
    for p2 in sorted((SPEC / "machines").glob("*.json")) + sorted((SPEC / "schema").glob("*.schema.json")):
        r = rel(p2)
        if r not in named and p2.name not in ("standard.schema.json", "machine.schema.json"):
            fail(f"{r} is in spec/ but no INDEX.json entry names it")


def check_dependencies() -> None:
    print("dependencies (AGENTS.md, deny.toml)")
    bad = 0
    files = sorted(ROOT.glob("crates/*/Cargo.toml")) + sorted(ROOT.glob("bins/*/Cargo.toml"))
    for p in files:
        d = tomllib.loads(p.read_text(encoding="utf-8"))
        tables = [(sec, d.get(sec, {})) for sec in ("dependencies", "dev-dependencies", "build-dependencies")]
        for target, tv in d.get("target", {}).items():
            tables += [(f"target.{target}.{sec}", tv.get(sec, {})) for sec in ("dependencies", "dev-dependencies", "build-dependencies")]
        for sec, deps in tables:
            for name, spec in deps.items():
                if not (isinstance(spec, dict) and (spec.get("workspace") is True or "path" in spec)):
                    fail(f"{rel(p)} [{sec}] {name}: use `{{ workspace = true }}`; versions are pinned once, in the root Cargo.toml")
                    bad += 1
    if not bad:
        ok(f"{len(files)} member crates take every dependency from the workspace")
    deny = tomllib.loads((ROOT / "deny.toml").read_text(encoding="utf-8"))
    ignores = deny.get("advisories", {}).get("ignore", [])
    missing = [i if isinstance(i, str) else i.get("id", "?") for i in ignores if not (isinstance(i, dict) and str(i.get("reason", "")).strip())]
    if missing:
        fail(f"deny.toml: ignored advisories with no written reason: {', '.join(missing)}")
    else:
        ok(f"deny.toml: {len(ignores)} ignored advisories, each with its reason")


SLIM_VERDICT = re.compile(r"^\*\*(keep|kept|merge|merged|cut|upstream)\b")


def check_slim() -> None:
    print("slimming ledger (docs/design/SLIM.md)")
    p = ROOT / "docs/design/SLIM.md"
    cols = verdict = None
    rows = 0
    open_rows: list[str] = []
    for n, line in enumerate(p.read_text(encoding="utf-8").splitlines(), 1):
        if not line.startswith("|"):
            cols = verdict = None
            continue
        cells = [c.strip() for c in re.split(r"(?<!\\)\|", line.strip())[1:-1]]
        if cols is None:
            cols, verdict = len(cells), (cells.index("Verdict") if "Verdict" in cells else None)
            continue
        if verdict is None or set(line) <= set("|-: "):
            continue
        rows += 1
        if len(cells) != cols:
            fail(f"SLIM.md line {n}: {len(cells)} cells under a {cols}-column header")
            continue
        v = cells[verdict]
        if v.startswith("**weigh"):
            open_rows.append(f"line {n} ({cells[0]})")
        elif not (SLIM_VERDICT.match(v) or v == "covered by the row above"):
            fail(f"SLIM.md line {n} ({cells[0]}): verdict must be keep, merge, cut or upstream, not {v[:30]!r}")
    ok(f"{rows} ledger rows, each with a verdict")
    if open_rows:
        print(f"  note still being weighed, no verdict yet: {', '.join(open_rows)}")


TENANT = re.compile(r"(?<![A-Za-z0-9-])n3xu5\.art\b")


def check_tenant() -> None:
    """AGENTS.md: code never assumes n3xu5.art. Test code is skipped: everything from a
    file's first `#[cfg(test)]` on, and the tests/ folders. Comments are skipped too."""
    print("no hardcoded tenant (AGENTS.md)")
    p = SPEC / "known/tenant.json"
    known = load_json(p)
    if not validate("known", p, known):
        return
    used = [False] * len(known["entries"])
    hits = bad = 0
    files = sorted(f for top in ("crates", "bins") for f in (ROOT / top).glob("*/src/**/*.rs"))
    for f in files:
        r = rel(f)
        for n, line in enumerate(f.read_text(encoding="utf-8").splitlines(), 1):
            code = line.strip()
            if code.startswith("#[cfg(test)]"):
                break
            if code.startswith("//") or not TENANT.search(code):
                continue
            hits += 1
            match = [i for i, e in enumerate(known["entries"]) if e["file"] == r and e["contains"] in line]
            if not match:
                bad += 1
                fail(f"{r}:{n} names n3xu5.art; take the tenant from the Host header and config, or list it in {rel(p)} with a reason")
            for i in match:
                used[i] = True
    for e, u in zip(known["entries"], used):
        if not u:
            bad += 1
            fail(f"{rel(p)}: {e['file']} no longer has {e['contains']!r}; delete the entry")
    counts = {w: sum(1 for e in known["entries"] if e["why"] == w) for w in ("default", "parity", "open")}
    if not bad:
        ok(f"{len(files)} source files; {hits} lines name n3xu5.art, each listed with a reason")
    if counts["open"]:
        print(f"  note {counts['open']} listed as open, still to fix; {counts['default']} operator defaults; {counts['parity']} kept for parity")


def check_scenarios() -> None:
    print("scenarios (scenarios/**/*.toml)")
    files = sorted(Path(p) for p in glob.glob(str(ROOT / "scenarios/**/*.toml"), recursive=True))
    good = 0
    for p in files:
        try:
            data = tomllib.loads(p.read_text(encoding="utf-8"))
        except tomllib.TOMLDecodeError as e:
            fail(f"{rel(p)}: not TOML: {e}")
            continue
        if validate("scenario", p, data):
            good += 1
    if good == len(files):
        ok(f"{good} scenario files")


def check_routes(known_decisions: set[str]) -> None:
    print("route contract (docs/routes.json)")
    p = ROOT / "docs/routes.json"
    data = load_json(p)
    if not validate("routes", p, data):
        return
    seen: set[tuple[str, str, str]] = set()
    for r in data:
        key = (r["worker"], r["method"], r["path"])
        if key in seen:
            fail(f"routes.json: {' '.join(key)} listed twice")
        seen.add(key)
        if r["port"].startswith("no:") and r["port"][3:] not in known_decisions:
            fail(f"routes.json: {r['method']} {r['path']} cites {r['port'][3:]}, which isn't a decision")
    ok(f"{len(data)} routes, each once, every dropped one citing a real decision")


def check_courses() -> None:
    print("learn courses (static/learn/COURSES.json)")
    p = ROOT / "static/learn/COURSES.json"
    data = load_json(p)
    if not validate("courses", p, data):
        return
    slugs = [c["slug"] for c in data["courses"]]
    if len(slugs) != len(set(slugs)):
        fail("COURSES.json: a slug is listed twice")
    for c in data["courses"]:
        d = ROOT / "static/learn" / c["slug"]
        for f in ["index.html", *c["files"]]:
            if not (d / f).is_file():
                fail(f"COURSES.json: {c['slug']}/{f} doesn't exist")
    ok(f"{len(slugs)} courses, every file present")


def check_manifests() -> None:
    print("static manifests")
    p = ROOT / "static/MANIFEST.json"
    data = load_json(p)
    if validate("static-manifest", p, data):
        bad = 0
        drift: list[str] = []
        for url, e in data["files"].items():
            f = ROOT / "static" / e["file"]
            if not f.is_file():
                fail(f"MANIFEST.json {url}: {e['file']} doesn't exist")
                bad += 1
            elif "sha256" in e and hashlib.sha256(f.read_bytes()).hexdigest() != e["sha256"]:
                if e["source"].startswith("vendor:"):
                    fail(f"MANIFEST.json {url}: vendored {e['file']} doesn't match its pinned sha256")
                    bad += 1
                else:
                    drift.append(url)
        if not bad:
            ok(f"static/MANIFEST.json: {len(data['files'])} files present, vendored pins match")
        if drift:
            print(f"  note {len(drift)} n3xu5-edited files differ from the hash they started from: {', '.join(drift)}")
    p = ROOT / "static/office/MANIFEST.json"
    data = load_json(p)
    if validate("office-manifest", p, data):
        bad = 0
        for app, e in data["apps"].items():
            v = e["version"]
            if not e["zip"].startswith(f"{app}-web-{v}.") or not re.search(rf"/v?{re.escape(v)}$", e["source"]):
                fail(f"office/MANIFEST.json {app}: zip, tag and version {v} disagree")
                bad += 1
        if not bad:
            ok(f"static/office/MANIFEST.json: {len(data['apps'])} apps, zip, tag and version agree")


# ── 4: behaviour models ──────────────────────────────────────────────────────────────────────

class LogicError(Exception):
    pass


def ev(rule, s: dict):
    """A strict subset of JsonLogic (jsonlogic.com): no truthiness tricks beyond its own."""
    if isinstance(rule, list):
        return [ev(r, s) for r in rule]
    if not isinstance(rule, dict):
        return rule
    if len(rule) != 1:
        raise LogicError(f"a rule has exactly one operator: {rule}")
    (op, args), = rule.items()
    if op == "var":
        name = args[0] if isinstance(args, list) else args
        if name not in s:
            raise LogicError(f"unknown var {name}")
        return s[name]
    if not isinstance(args, list):
        args = [args]
    if op == "and":
        return all(bool(ev(a, s)) for a in args)
    if op == "or":
        return any(bool(ev(a, s)) for a in args)
    if op == "!":
        return not bool(ev(args[0], s))
    if op == "if":
        for i in range(0, len(args) - 1, 2):
            if ev(args[i], s):
                return ev(args[i + 1], s)
        return ev(args[-1], s) if len(args) % 2 else None
    vals = [ev(a, s) for a in args]
    if op == "==":
        return vals[0] == vals[1]
    if op == "!=":
        return vals[0] != vals[1]
    if op in ("<", "<=", ">", ">="):
        a, b = vals
        return {"<": a < b, "<=": a <= b, ">": a > b, ">=": a >= b}[op]
    if op == "in":
        return vals[0] in vals[1]
    if op == "+":
        return sum(vals)
    if op == "-":
        return vals[0] - vals[1] if len(vals) == 2 else -vals[0]
    raise LogicError(f"operator {op} isn't in the allowed subset")


def domain(spec: dict) -> dict[str, list]:
    out = {}
    for name, v in spec.items():
        if "enum" in v:
            out[name] = list(v["enum"])
        elif "range" in v:
            lo, hi = v["range"]
            out[name] = list(range(lo, hi + 1))
        else:
            out[name] = [False, True]
    return out


def show(s: dict) -> str:
    return " ".join(f"{k}={v}" for k, v in s.items())


def trace(parents: dict, key) -> list[str]:
    steps = []
    while parents[key] is not None:
        key, action = parents[key]
        steps.append(action)
    return list(reversed(steps))


def check_machine(p: Path, m: dict) -> None:
    dom = domain(m["vars"])
    names = list(m["vars"])
    inits = m["init"] if isinstance(m["init"], list) else [m["init"]]
    label = m["id"]
    try:
        queue: deque[dict] = deque()
        parents: dict[tuple, tuple | None] = {}
        for s in inits:
            if set(s) != set(names):
                fail(f"{label}: init state must give exactly {names}")
                return
            for k, v in s.items():
                if v not in dom[k]:
                    fail(f"{label}: init {k}={v!r} is outside its domain")
                    return
            key = tuple(s[n] for n in names)
            if key not in parents:
                parents[key] = None
                queue.append(dict(s))
        fired: set[str] = set()
        reached = {r["name"]: False for r in m.get("reachable", [])}
        broken: list[str] = []
        while queue:
            s = queue.popleft()
            key = tuple(s[n] for n in names)
            for inv in m["invariants"]:
                if not ev(inv["holds"], s):
                    path = " → ".join(trace(parents, key)) or "(initial state)"
                    broken.append(f"{label}: invariant \"{inv['name']}\" fails in [{show(s)}] after: {path}")
            for r in m.get("reachable", []):
                if not reached[r["name"]] and ev(r["state"], s):
                    reached[r["name"]] = True
            enabled = 0
            for a in m["actions"]:
                if not ev(a["when"], s):
                    continue
                enabled += 1
                fired.add(a["name"])
                t = dict(s)
                for var, expr in a["then"].items():
                    if var not in dom:
                        raise LogicError(f"action {a['name']} sets unknown var {var}")
                    val = ev(expr, s)
                    if val not in dom[var]:
                        raise LogicError(f"action {a['name']} sets {var}={val!r}, outside its domain, from [{show(s)}]")
                    t[var] = val
                tkey = tuple(t[n] for n in names)
                if tkey not in parents:
                    parents[tkey] = (key, a["name"])
                    queue.append(t)
            if not enabled and not ev(m["terminal"], s):
                path = " → ".join(trace(parents, key)) or "(initial state)"
                broken.append(f"{label}: stuck in [{show(s)}], which isn't terminal, after: {path}")
        for b in broken[:5]:
            fail(b)
        for a in m["actions"]:
            if a["name"] not in fired:
                fail(f"{label}: action {a['name']} never fires (a dead rule)")
        for name, hit in reached.items():
            if not hit:
                fail(f"{label}: \"{name}\" is never reached")
        if not broken and fired == {a["name"] for a in m["actions"]} and all(reached.values()):
            ok(f"{label}: {len(parents)} states, {len(m['invariants'])} invariants hold, "
               f"{len(m['actions'])} actions all fire, {len(reached)} targets reached, no deadlock")
    except (LogicError, KeyError, TypeError, IndexError) as e:
        fail(f"{label}: {e}")


def check_machines() -> None:
    print("behaviour models (spec/machines/*.json)")
    for p in sorted((SPEC / "machines").glob("*.json")):
        m = load_json(p)
        if validate("machine", p, m):
            if m["id"] != p.stem:
                fail(f"{rel(p)}: id {m['id']} doesn't match the file name")
            check_machine(p, m)


# ── 5: the logic copies of pages ─────────────────────────────────────────────────────────────

class PageText(HTMLParser):
    """The words of a page as a person reads them, and where its links go.

    An important page has only the tags and attributes that are here. Others can hide words, or show words that are not in
    the text.
    """

    TAGS = {
        "h1": {}, "h2": {"id"}, "p": {"class"}, "ul": {}, "li": {},
        "a": {"href"}, "strong": {}, "em": {}, "code": {},
    }
    INLINE = {"a", "strong", "em", "code"}

    def __init__(self, page: str) -> None:
        super().__init__()
        self.text, self.links, self.refused = "", [], []
        self.feed(page)
        self.close()
        self.text = " ".join(self.text.split())

    def handle_starttag(self, tag, attrs):
        for name, value in attrs:
            if name not in self.TAGS.get(tag, {}) or (name == "class" and value != "hint"):
                self.refused.append(f"{name}={value!r} on <{tag}>")
            if name == "href":
                self.links.append(value)
        if tag not in self.TAGS:
            self.refused.append(f"<{tag}>")
        # A new block starts a new word. A link or a bold word does not.
        if tag not in self.INLINE:
            self.text += " "

    def handle_data(self, data):
        self.text += data


def page_problems(copy_: dict, page: str) -> list[str]:
    """What is wrong with a logic copy that obeys its schema."""
    read = PageText(page)
    out = [f"an important page cannot have {r}" for r in read.refused]
    if read.links != copy_["links"]:
        out.append(f"the links of the page go to {read.links}")
    left, used, says = read.text, set(), {}
    for part in copy_["parts"]:
        before, quote, after = left.partition(part["quote"])
        if quote:
            left = after
            if before.strip():
                out.append(f"no part has these words of the page: {before.strip()!r}")
        else:
            out.append(f"the page does not have these words in this place: {part['quote']!r}")
        for s in part.get("says", []):
            conditions = s.get("if", []) + s.get("unless", [])
            used |= {s["who"], s["does"], *s.get("what", []), *([s["to"]] if "to" in s else [])}
            used |= {c["left"] if isinstance(c, dict) else c for c in conditions}
            same = json.dumps([sorted(v, key=str) if isinstance(v, list) else v
                               for v in map(s.get, ("who", "does", "what", "to", "if", "unless"))])
            kinds = says.setdefault(same, set())
            kinds.add("no fact" if "not" in s else s["kind"])
            if {"fact", "no fact"} <= kinds or ("prohibition" in kinds and kinds & {"permission", "obligation"}):
                out.append(f"two statements are opposites: {same}")
    if left.strip():
        out.append(f"no part has these words of the page: {left.strip()!r}")
    words = copy_["words"]
    out += [f"{w} is not in the words" for w in sorted(used - set(words))]
    out += [f"no statement uses the word {w}" for w in sorted(set(words) - used)]
    english = [w["en"] for w in words.values()]
    out += [f"two words have the same English: {e!r}" for e in sorted(set(english)) if english.count(e) > 1]
    return out


def check_page_check() -> None:
    """The check itself, on small samples: each must give this number of problems."""
    page = '<h1>rules</h1><p>We keep <strong>mail</strong>.\nWe do not read it.</p><p><a href="/a">Thanks</a>.</p>'
    good = {
        "links": ["/a"],
        "words": {k: {"en": k} for k in ("we", "keep", "read", "mail")},
        "parts": [
            {"quote": "rules", "no_logic": "It is a heading."},
            {"quote": "We keep mail.", "says": [{"kind": "fact", "who": "we", "does": "keep", "what": ["mail"]}]},
            {"quote": "We do not read it.", "says": [{"kind": "fact", "not": True, "who": "we", "does": "read", "what": ["mail"]}]},
            {"quote": "Thanks.", "no_logic": "It is polite."},
        ],
    }

    def broken(change) -> dict:
        c = copy.deepcopy(good)
        change(c)
        return c

    opposite = {"kind": "fact", "who": "we", "does": "read", "what": ["mail"]}
    rules = [{"kind": k, "who": "we", "does": "keep", "what": w} for k, w in
             (("fact", ["mail", "we"]), ("obligation", ["mail", "we"]), ("prohibition", ["we", "mail"]))]
    cases = [
        ("a good copy", good, page, 0),
        ("the page says more", good, page.replace("</a>.", "</a>. We sell it."), 1),
        ("the page says something in the middle", good, page.replace("We do", "Usually, we do"), 2),
        ("one word of the page changed", good, page.replace("mail", "files"), 2),
        ("a heading changed", good, page.replace("rules", "jokes"), 2),
        ("only the lines and the tags changed", good,
         '<h2>rules</h2><ul><li>We keep\nmail.</li><li>We do not <em>read</em> it.</li></ul><p><a href="/a">Thanks.</a></p>', 0),
        ("a link goes to a different place", good, page.replace("/a", "/b"), 1),
        ("words that nobody sees", good, page.replace("<p>We", "<p hidden>We"), 1),
        ("words with a line through them", good, page.replace("strong>", "del>"), 1),
        ("words that are not text", good, page.replace("<strong>", '<strong title="no">'), 1),
        ("a part is missing", broken(lambda c: c["parts"].pop()), page, 1),
        ("the sequence is different", broken(lambda c: c["parts"].reverse()), page, 4),
        ("a word is not in the list", broken(lambda c: c["words"].pop("mail")), page, 1),
        ("a word that nothing uses", broken(lambda c: c["words"].update(x={"en": "x"})), page, 1),
        ("two words with the same English", broken(lambda c: c["words"]["read"].update(en="keep")), page, 1),
        ("a yes and a no", broken(lambda c: c["parts"][2]["says"].append(opposite)), page, 1),
        ("must and must not", broken(lambda c: c["parts"][1]["says"].extend(rules)), page, 1),
    ]
    for name, c, text, count in cases:
        got = page_problems(c, text)
        if len(got) != count:
            fail(f"the check of the logic copies, {name}: expected {count} problems, got {got}")
    ok(f"the check of the logic copies: {len(cases)} samples")


def check_pages() -> None:
    print("logic copies of pages (spec/pages/*.json)")
    check_page_check()
    for p in sorted((SPEC / "pages").glob("*.json")):
        c = load_json(p)
        if not validate("page", p, c):
            continue
        if c["page"] != p.stem:
            fail(f"{rel(p)}: page {c['page']} doesn't match the file name")
        problems = page_problems(c, (ROOT / c["source"]).read_text(encoding="utf-8"))
        for problem in problems:
            fail(f"{rel(p)}: {problem[:300]}")
        if not problems:
            says = sum(len(part.get("says", [])) for part in c["parts"])
            ok(f"{rel(p)}: {says} statements, {len(c['words'])} words, all of the page")


def main() -> int:
    check_schemas()
    known = check_decisions()
    check_index(known)
    check_machines()
    check_dependencies()
    check_slim()
    check_tenant()
    check_scenarios()
    check_routes(known)
    check_courses()
    check_manifests()
    check_pages()
    if failures:
        print(f"SPEC FAIL ({len(failures)} problem{'s' if len(failures) != 1 else ''})")
        return 1
    print("SPEC PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
