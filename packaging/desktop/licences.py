#!/usr/bin/env python3
"""Write the licence texts of every library and font inside the desktop app: licences.py <file> [other programs]

The texts come from the packages that Cargo.lock names. The licences ask that their texts go with each copy."""
import collections
import json
import pathlib
import re
import subprocess
import sys

TARGETS = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "x86_64-pc-windows-msvc",
           "x86_64-apple-darwin", "aarch64-apple-darwin"]
programs = [word for name in sys.argv[2:] or ["n3xu5-app"] for word in ("-p", name)]
used = set()
for target in TARGETS:
    tree = subprocess.run(["cargo", "tree", "--locked", *programs, "-e", "normal", "--target", target,
                           "--prefix", "none", "--no-dedupe", "-f", "{p}"],
                          check=True, capture_output=True, encoding="utf-8").stdout
    used |= {tuple(re.match(r"(\S+) v(\S+)", l).groups()) for l in tree.splitlines() if l}
meta = json.loads(subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1"],
                                 check=True, capture_output=True, encoding="utf-8").stdout)
texts, bare, n = collections.defaultdict(list), [], 0
for p in sorted(meta["packages"], key=lambda p: (p["name"], p["version"])):
    if (p["name"], p["version"]) not in used or not p["source"]:
        continue
    n += 1
    root = pathlib.Path(p["manifest_path"]).parent
    found = [f for f in sorted(root.rglob("*")) if f.is_file() and
             re.match(r"(?i)(licen[cs]e|copying|copyright|notice|unlicense|ofl|ufl)|.*licen[cs]e.*\.(txt|md)$", f.name)
             and f.suffix not in (".rs", ".html", ".json", ".toml", ".py")]
    name = f"{p['name']} {p['version']} ({p['license'] or 'see its text'}) {p['repository'] or ''}".strip()
    if not found:
        bare.append(name)
    for f in found:
        texts["\n".join(l.rstrip() for l in f.read_text("utf-8", "replace").strip().splitlines())].append(name)
out = ["This program of n3xu5 is under MIT OR Apache-2.0. It has these libraries and fonts of other people in it.", ""]
for text, names in sorted(texts.items(), key=lambda t: (-len(t[1]), t[1])):
    out += ["=" * 100, *dict.fromkeys(names), "-" * 100, text, ""]
if bare:
    out += ["=" * 100, "These come with no file for their licence. Each one is under the licence that its line names.", ""]
    out += bare
pathlib.Path(sys.argv[1]).write_text("\n".join(out) + "\n", encoding="utf-8", newline="\n")
assert n > 100 and any("SIL OPEN FONT" in text for text in texts), "libraries or fonts are missing"
print(n, "libraries,", len(texts), "texts,", len(bare), "libraries with no text of their own")
